//! Tests for the tablet image download manager (spec 0046b §3.7).

use super::*;

/// Set a file's mtime. `File::set_modified` needs write access, and the file has
/// to exist first.
fn set_mtime(path: &std::path::Path, t: std::time::SystemTime) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(t).unwrap();
}

/// A file's mtime in milliseconds since the epoch.
fn mtime_ms(path: &std::path::Path) -> u128 {
    std::fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

// ── LRU tracker ──────────────────────────────────────────────────────

#[test]
fn lru_touch_and_evict_respects_budget() {
    let mut lru = LruTracker::new(100); // 100-byte budget
    lru.touch("aaaaaaaaaaaaaaaa", 60);
    lru.touch("bbbbbbbbbbbbbbbb", 60);
    assert_eq!(lru.total_bytes(), 120);
    let evicted = lru.evict();
    // Total 120 > 100 → must evict at least one entry (LRU = a).
    assert_eq!(evicted, vec![("aaaaaaaaaaaaaaaa".to_owned(), 60)]);
    assert_eq!(lru.total_bytes(), 60);
    assert_eq!(lru.len(), 1);
}

#[test]
fn lru_touch_refreshes_most_recently_used() {
    let mut lru = LruTracker::new(200);
    lru.touch("aaaaaaaaaaaaaaaa", 80);
    lru.touch("bbbbbbbbbbbbbbbb", 80);
    // Touch a again → it becomes most-recently-used.
    lru.touch("aaaaaaaaaaaaaaaa", 80);
    assert_eq!(lru.total_bytes(), 160);
    // Now total = 160 < 200 → nothing evicted yet. Add more to force eviction.
    lru.touch("cccccccccccccccc", 60);
    assert_eq!(lru.total_bytes(), 220);
    let evicted = lru.evict();
    // b is now the LRU (a was refreshed).
    assert_eq!(evicted, vec![("bbbbbbbbbbbbbbbb".to_owned(), 80)]);
}

#[test]
fn lru_remove_frees_bytes() {
    let mut lru = LruTracker::new(1000);
    lru.touch("aaaaaaaaaaaaaaaa", 100);
    lru.touch("bbbbbbbbbbbbbbbb", 200);
    let freed = lru.remove("aaaaaaaaaaaaaaaa");
    assert_eq!(freed, 100);
    assert_eq!(lru.total_bytes(), 200);
    assert_eq!(lru.len(), 1);
}

/// Restoring failed evictions preserves LRU order and bytes: the
/// oldest victim is retried first, and a failed delete never
/// promotes its file ahead of entries that were newer than it.
#[test]
fn lru_restore_failed_evictions_preserves_order_and_bytes() {
    let mut lru = LruTracker::new(100);
    lru.touch("aaaaaaaaaaaaaaaa", 60);
    lru.touch("bbbbbbbbbbbbbbbb", 60);
    lru.touch("cccccccccccccccc", 60);
    let evicted = lru.evict();
    assert_eq!(
        evicted,
        vec![
            ("aaaaaaaaaaaaaaaa".to_owned(), 60),
            ("bbbbbbbbbbbbbbbb".to_owned(), 60)
        ]
    );
    assert_eq!(lru.total_bytes(), 60);

    lru.restore_failed_evictions(evicted);
    assert_eq!(lru.len(), 3);
    assert_eq!(lru.total_bytes(), 180);
    // The retry evicts in the original order, oldest first.
    assert_eq!(
        lru.evict(),
        vec![
            ("aaaaaaaaaaaaaaaa".to_owned(), 60),
            ("bbbbbbbbbbbbbbbb".to_owned(), 60)
        ]
    );
}

/// A failed eviction restored after the same hash was touched must not
/// double-count the old size or demote the newer cache entry.
#[test]
fn lru_restore_skips_a_hash_tracked_again_while_delete_was_pending() {
    let mut lru = LruTracker::new(100);
    lru.touch("aaaaaaaaaaaaaaaa", 30);
    lru.touch("bbbbbbbbbbbbbbbb", 40);

    lru.restore_failed_evictions(vec![("aaaaaaaaaaaaaaaa".to_owned(), 90)]);

    assert_eq!(lru.len(), 2, "the existing hash must not be duplicated");
    assert_eq!(lru.total_bytes(), 70, "the fresh tracked size wins");
    assert!(
        lru.evict().is_empty(),
        "a duplicate must not inflate the budget"
    );
}

#[test]
fn lru_default_budget_is_256mb() {
    let lru = LruTracker::with_default_budget();
    assert_eq!(lru.budget_bytes(), 256 * 1024 * 1024);
}

/// A file whose mtime cannot be read must be SKIPPED, not ranked as the oldest.
///
/// `seed_lru` read the mtime with `.unwrap_or(0)`, so an unreadable mtime became
/// 1970 — the smallest possible. The sort below orders ASCENDING and `touch`es in
/// that order, and `LruTracker::evict` pops the FRONT, so the fabricated entry was
/// the first thing discarded. For an image the cache had very likely just
/// downloaded, that throws the download away over a metadata read.
///
/// It was also the odd one out in its own loop: a file whose NAME or whose
/// METADATA cannot be read is skipped with `continue`, and only a failed mtime
/// fabricated a value. Skipping keeps the LRU ignorant of the file instead of
/// ranking it last.
///
/// HONEST SCOPE: this pin covers the RANKING, not the fabrication. The unreadable-
/// mtime branch is not constructible here -- a test cannot make `modified()` fail
/// for a file it just created -- and restoring `.unwrap_or(0)` leaves this test
/// GREEN, verified, because both fixture files have readable mtimes and the
/// default never fires. So it guards the ordering the fix depends on (older file
/// is the eviction victim, newer survives) rather than the branch itself, and it
/// would catch a regression that reordered the sort or the `touch` loop. The
/// branch's correctness rests on reading, not on this test.
#[test]
fn seed_lru_ranks_a_file_by_its_real_mtime_and_keeps_it() {
    let tmp =
        crate::state::test_scratch_root().join(format!("oz-imgseed-{}", uuid::Uuid::new_v4()));
    let img_dir = tmp.join("images");
    // Fresh dir every run: a panic above skips the cleanup below, and reusing a
    // pid-derived name let a previous failed run's leftovers decide the result.
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&img_dir).unwrap();

    // Two files, so the older one is the legitimate LRU victim and the newer one
    // must survive: that is what proves the ranking uses real mtimes.
    let older = img_dir.join("aaaaaaaaaaaaaaaa.webp");
    let newer = img_dir.join("bbbbbbbbbbbbbbbb.webp");
    std::fs::write(&older, vec![0u8; 80]).unwrap();
    std::fs::write(&newer, vec![0u8; 80]).unwrap();
    // PIN the mtimes rather than hoping two back-to-back writes land in
    // different ticks. They do not always: where the filesystem's timestamps are
    // coarse both files got the SAME mtime, `sort_by_key` is stable so the order
    // fell through to `read_dir`, and the file this test calls "newer" was then
    // touched first and evicted first. That is why it failed 3/3 retries in CI
    // while passing locally -- a fixture that never proved the property its own
    // assertion depends on.
    let base = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_mtime(&older, base);
    set_mtime(&newer, base + std::time::Duration::from_secs(60));
    // Prove the fixture before testing the behaviour: both files must exist, and
    // the newer one must actually BE newer -- otherwise the ranking below has
    // nothing to rank and this test grades the filesystem, not the code.
    assert!(
        older.exists() && newer.exists(),
        "fixture: both files must be written"
    );
    assert!(
        mtime_ms(&newer) > mtime_ms(&older),
        "fixture: the two mtimes must differ"
    );

    let mut mgr = ImageDownloadManager::new();
    // A budget that FITS both (160 bytes), so `seed_lru`'s own internal `evict()`
    // has nothing to discard and the LRU ends up holding exactly the two files.
    mgr.lru = LruTracker::new(1000);
    mgr.seed_lru(&tmp, &std::collections::HashSet::new());
    assert_eq!(mgr.lru.len(), 2, "both readable files must be seeded");

    // `seed_lru` ranks ASCENDING by mtime and touches in that order, and
    // `evict()` pops the FRONT. So tightening the budget must discard the OLDER
    // file and leave the newer one -- which is exactly the ordering a fabricated
    // 1970 mtime would corrupt by putting the newer file at the front.
    mgr.lru = {
        let mut lru = LruTracker::new(1000);
        lru.touch("aaaaaaaaaaaaaaaa", 80);
        lru.touch("bbbbbbbbbbbbbbbb", 80);
        lru
    };
    // Re-seed into a budget that cannot hold both.
    let mut tight = ImageDownloadManager::new();
    tight.lru = LruTracker::new(100);
    tight.seed_lru(&tmp, &std::collections::HashSet::new());
    assert_eq!(
        tight.lru.len(),
        1,
        "a 100-byte budget keeps one of the 160 bytes"
    );

    // The survivor must be the NEWER file: the older one is the legitimate LRU
    // victim. On the old code a file whose mtime could not be read was stamped
    // 1970 and took that victim slot instead.
    let survivor = img_dir.join("bbbbbbbbbbbbbbbb.webp");
    assert!(
        survivor.exists(),
        "the newer file must survive eviction: it is not the LRU while its mtime is readable"
    );
    assert!(
        !img_dir.join("aaaaaaaaaaaaaaaa.webp").exists(),
        "the older file is the one seed_lru discards"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A pre-epoch mtime is proven oldest, not unreadable.
///
/// `seed_lru` collapsed both failures into one skip:
/// `modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok())`.
/// An unreadable mtime proves nothing and must skip (see the ranking
/// pin above), but a readable pre-epoch mtime -- clock skew, a
/// restored backup -- proves the file is the oldest in the cache.
/// Skipping it left its bytes outside the LRU for the process's
/// life: seeded read true, the budget never counted it, and
/// eviction could never reclaim it.
#[test]
fn seed_lru_counts_a_pre_epoch_mtime_as_oldest_not_unreadable() {
    let tmp =
        crate::state::test_scratch_root().join(format!("oz-imgseed-{}", uuid::Uuid::new_v4()));
    let img_dir = tmp.join("images");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&img_dir).unwrap();

    let ancient = img_dir.join("aaaaaaaaaaaaaaaa.webp");
    let newer = img_dir.join("bbbbbbbbbbbbbbbb.webp");
    std::fs::write(&ancient, vec![0u8; 80]).unwrap();
    std::fs::write(&newer, vec![0u8; 80]).unwrap();
    set_mtime(
        &ancient,
        std::time::SystemTime::UNIX_EPOCH - std::time::Duration::from_secs(31_536_000),
    );
    set_mtime(
        &newer,
        std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
    );
    assert!(
        std::fs::metadata(&ancient).unwrap().modified().unwrap()
            < std::time::SystemTime::UNIX_EPOCH,
        "fixture: the ancient file must carry a pre-epoch mtime"
    );

    // A budget that fits both: the pre-epoch file must be counted.
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(1000);
    assert!(mgr.seed_lru(&tmp, &std::collections::HashSet::new()));
    assert_eq!(mgr.lru.len(), 2, "both files must enter the LRU");
    assert_eq!(mgr.lru.total_bytes(), 160);

    // A budget that cannot hold both: the pre-epoch file is the
    // legitimate LRU victim and the newer file survives.
    let mut tight = ImageDownloadManager::new();
    tight.lru = LruTracker::new(100);
    assert!(tight.seed_lru(&tmp, &std::collections::HashSet::new()));
    assert_eq!(tight.lru.len(), 1);
    assert!(
        !ancient.exists(),
        "the pre-epoch file must be evicted first, not skipped forever"
    );
    assert!(newer.exists(), "the newer file must survive eviction");

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A crash between the temp write and the rename (or a failed temp
/// write) leaves `.{hash}.dl-tmp` behind. Nothing ever retired it: the
/// seed scan skips non-`.webp` names, the present scan skips it too,
/// and the LRU never counts it, so each abandoned hash leaked up to
/// 48 KiB outside the cache budget for the life of the install.
/// Seeding runs before the first download of the process, so no live
/// writer owns these files; retire exactly the module's own temp
/// grammar and nothing else.
#[test]
fn seed_lru_retires_crash_leftover_download_temps_and_nothing_else() {
    let tmp = crate::state::test_scratch_root().join(format!("oz-imgtmp-{}", uuid::Uuid::new_v4()));
    let img_dir = tmp.join("images");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&img_dir).unwrap();

    let leftover = img_dir.join(".aaaaaaaaaaaaaaaa.dl-tmp");
    let uppercase = img_dir.join(".BBBBBBBBBBBBBBBB.dl-tmp");
    let foreign_tmp = img_dir.join(".not-a-hash.dl-tmp");
    let notes = img_dir.join("notes.txt");
    let cached = img_dir.join("bbbbbbbbbbbbbbbb.webp");
    for path in [&leftover, &uppercase, &foreign_tmp, &notes, &cached] {
        std::fs::write(path, vec![0u8; 16]).unwrap();
    }

    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(1000);
    mgr.seed_lru(&tmp, &std::collections::HashSet::new());

    assert!(
        !leftover.exists(),
        "a crash-leftover download temp must be retired at seed time"
    );
    assert!(
        uppercase.exists() && foreign_tmp.exists() && notes.exists(),
        "only the module's own lowercase hash16 temp grammar may be deleted"
    );
    assert!(cached.exists(), "a cached image must survive seeding");
    assert_eq!(mgr.lru.len(), 1, "only the cached image enters the LRU");

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A `{hash}.webp` symlink is not a cached image: the present scan
/// already refuses it (`file_type` does not follow links), but
/// `seed_lru` measured it with `fs::metadata`, which DOES follow --
/// so the link entered the LRU at its target's size and mtime. A
/// link to a large file outside the cache therefore inflated the
/// tracked total by bytes the cache does not hold, and seed-time
/// eviction deleted real cached images to compensate, while the
/// link itself (newest, by its target's mtime) survived. Seeding
/// must judge the entry itself, not what it points at.
#[cfg(unix)]
#[test]
fn seed_lru_does_not_count_a_symlinked_image_at_its_targets_size() {
    let tmp = crate::state::test_scratch_root().join(format!("oz-imgsym-{}", uuid::Uuid::new_v4()));
    let img_dir = tmp.join("images");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&img_dir).unwrap();

    // A real cached image, older, and a symlink under a hash name
    // pointing at a large file outside the cache, newer.
    let cached = img_dir.join("bbbbbbbbbbbbbbbb.webp");
    std::fs::write(&cached, vec![0u8; 80]).unwrap();
    let outside = tmp.join("outside.bin");
    std::fs::write(&outside, vec![0u8; 1000]).unwrap();
    let link = img_dir.join("aaaaaaaaaaaaaaaa.webp");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let base = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_mtime(&cached, base);
    set_mtime(&outside, base + std::time::Duration::from_secs(60));
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "fixture: the hash-named entry must be a symlink"
    );

    // Budget holds the real image many times over, but not the
    // symlink target's 1000 bytes plus the image.
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(1000);
    assert!(mgr.seed_lru(&tmp, &std::collections::HashSet::new()));

    assert!(
        cached.exists(),
        "a real cached image must not be evicted for bytes held only by a symlink target"
    );
    assert_eq!(
        mgr.lru.len(),
        1,
        "only the real cached image enters the LRU"
    );
    assert_eq!(
        mgr.lru.total_bytes(),
        80,
        "the symlink target's size must not count against the cache budget"
    );
    assert!(link.exists(), "seeding leaves the foreign entry alone");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn cached_image_verifies_missing_and_non_regular_entries_as_absent() {
    let tmp =
        crate::state::test_scratch_root().join(format!("oz-imgverify-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    let missing = tmp.join("missing.webp");
    assert!(
        !cached_image_verifies(&missing, "aaaaaaaaaaaaaaaa")
            .await
            .unwrap()
    );
    let directory = tmp.join("directory.webp");
    std::fs::create_dir_all(&directory).unwrap();
    assert!(
        !cached_image_verifies(&directory, "aaaaaaaaaaaaaaaa")
            .await
            .unwrap()
    );
    let _ = std::fs::remove_dir_all(tmp);
}

#[cfg(unix)]
#[tokio::test]
async fn cached_image_verifies_propagates_a_symlink_loop_error() {
    let tmp = crate::state::test_scratch_root()
        .join(format!("oz-imgverify-loop-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    let loop_path = tmp.join("loop.webp");
    std::os::unix::fs::symlink(&loop_path, &loop_path).unwrap();
    let err = cached_image_verifies(&loop_path, "aaaaaaaaaaaaaaaa")
        .await
        .expect_err("a symlink loop is unreadable, not an absent cache entry");
    assert!(
        err.kind() != std::io::ErrorKind::NotFound,
        "unexpected symlink-loop error: {:?}",
        err
    );
    let _ = std::fs::remove_dir_all(tmp);
}

// ── Missing-set / run_cycle ──────────────────────────────────────────

/// Insert a minimal product row so `set_product_image` finds it.
fn seed_product(conn: &rusqlite::Connection, product_id: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version)
         VALUES (?1, ?2, ?3, 1000, 'USD', 'retail', 1)",
        rusqlite::params![product_id, format!("SKU-{product_id}"), "Test Product"],
    )
    .unwrap();
}

#[tokio::test]
async fn run_cycle_aborts_housekeeping_when_referenced_images_cannot_be_read() {
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE product_images;").unwrap();
    }
    let tmp = crate::state::test_scratch_root()
        .join(format!("oz-img-read-fail-{}", uuid::Uuid::new_v4()));
    let images = tmp.join("images");
    std::fs::create_dir_all(&images).unwrap();
    let stale = images.join("aaaaaaaaaaaaaaaa.webp");
    std::fs::write(&stale, vec![0u8; 80]).unwrap();

    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(10);
    mgr.run_cycle(&db, &tmp).await;

    assert!(
        !mgr.seeded,
        "failed catalog proof must abort before marking the cache seeded"
    );
    assert_eq!(
        mgr.lru.len(),
        0,
        "failed catalog proof must not partially apply cache state"
    );
    assert!(
        stale.exists(),
        "failed catalog proof must not evict unclassified cache files"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_noop_when_sync_disabled() {
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let mut mgr = ImageDownloadManager::new();
    // Sync disabled in fresh DB → config None → no-op.
    mgr.run_cycle(&db, &tmp).await;
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_downloads_missing_images_from_dead_server() {
    // A dead server (127.0.0.1:1) means the GETs fail → hashes stay
    // missing; nothing panics and the cache dir is untouched.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    {
        let guard = db.lock().await;
        let store = kasirmu_core::Store::new(&guard);
        kasirmu_core::settings::Settings::set_sync_enabled(&guard, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&guard, "http://127.0.0.1:1")
            .unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&guard, "sk-test").unwrap();
        // Assign a primary image to a product.
        let product_id = uuid::Uuid::new_v4().to_string();
        seed_product(&guard, &product_id);
        store
            .set_product_image(&product_id, 1, "aaaaaaaaaaaaaaaa")
            .unwrap();
    }
    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    // No file downloaded (server unreachable).
    let img_dir = tmp.join("images");
    let count = std::fs::read_dir(&img_dir).map_or(0, |d| d.count());
    assert_eq!(count, 0, "no files should be downloaded from a dead server");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_seeds_lru_from_existing_cache() {
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    // Pre-existing cached file whose bytes verify under its name —
    // an unverified file is poisoned cache and is re-downloaded.
    let cached_body = valid_webp_body();
    let cached_hash = hash16_of(&cached_body);
    std::fs::write(
        tmp.join("images").join(format!("{cached_hash}.webp")),
        &cached_body,
    )
    .unwrap();
    let mut mgr = ImageDownloadManager::new();
    {
        let guard = db.lock().await;
        let store = kasirmu_core::Store::new(&guard);
        kasirmu_core::settings::Settings::set_sync_enabled(&guard, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&guard, "http://127.0.0.1:1")
            .unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&guard, "sk-test").unwrap();
        // Reference a hash that IS present and one that is not.
        let product_id = uuid::Uuid::new_v4().to_string();
        seed_product(&guard, &product_id);
        store
            .set_product_image(&product_id, 1, &cached_hash)
            .unwrap();
        store
            .set_product_image(&product_id, 2, "dddddddddddddddd")
            .unwrap();
    }
    mgr.run_cycle(&db, &tmp).await;
    // The seeded LRU should contain the pre-existing file.
    assert!(mgr.seeded, "LRU should be seeded after the first cycle");
    assert_eq!(mgr.lru.len(), 1, "only the pre-existing file is tracked");
    // ddddd is missing → attempted download from dead server → still missing.
    assert!(mgr.lru.len() == 1, "missing hash not downloaded");
    let _ = std::fs::remove_dir_all(&tmp);
}

// ── Empty / truncated response bodies ────────────────────────────────
//
// `run_cycle` used to read the body with `unwrap_or_default()`, so a
// mid-body disconnect wrote a 0-byte `<hash>.webp` and the missing set
// ("referenced minus files present on disk") never retried it. Both cases
// below serve a 200 whose body is empty or shorter than Content-Length and
// require NO file to be cached, so the next cycle still sees the hash as
// missing. Both are RED against the old `unwrap_or_default` body read.

/// A minimal one-shot HTTP server. `response` is the raw bytes written after
/// the request headers arrive; `close_early` lets a truncated body end the
/// connection before Content-Length is satisfied.
async fn one_shot_server(response: &'static [u8]) -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let mut seen = Vec::new();
        loop {
            let n = socket.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            seen.extend_from_slice(&buf[..n]);
            if seen.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let _ = socket.write_all(response).await;
        let _ = socket.shutdown().await;
    });
    (url, handle)
}

async fn configure_sync_and_one_image(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
    server_url: &str,
) {
    configure_sync_and_image(db, server_url, "eeeeeeeeeeeeeeee").await;
}

async fn configure_sync_and_image(
    db: &tokio::sync::Mutex<rusqlite::Connection>,
    server_url: &str,
    hash: &str,
) {
    let guard = db.lock().await;
    let store = kasirmu_core::Store::new(&guard);
    kasirmu_core::settings::Settings::set_sync_enabled(&guard, true).unwrap();
    kasirmu_core::settings::Settings::set_sync_server_url(&guard, server_url).unwrap();
    kasirmu_core::settings::Settings::set_sync_api_key(&guard, "sk-test").unwrap();
    let product_id = uuid::Uuid::new_v4().to_string();
    seed_product(&guard, &product_id);
    store.set_product_image(&product_id, 1, hash).unwrap();
}

/// The content hash a body must carry to be cached under its own name:
/// first 16 hex chars of sha-256, as the ingest pipeline computes it.
fn hash16_of(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(&sha2::Sha256::digest(bytes)[..8])
}

/// Serve `body` once with a 200 and a correct Content-Length.
async fn serve_body(body: Vec<u8>) -> (String, tokio::task::JoinHandle<()>) {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: image/webp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let response: &'static [u8] = Box::leak(
        [response.as_bytes().to_vec(), body]
            .concat()
            .into_boxed_slice(),
    );
    one_shot_server(response).await
}

#[tokio::test]
async fn run_cycle_does_not_cache_an_empty_body() {
    let (url, server) = one_shot_server(
        b"HTTP/1.1 200 OK\r\nContent-Type: image/webp\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_one_image(&db, &url).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    server.await.unwrap();

    let path = tmp.join("images").join("eeeeeeeeeeeeeeee.webp");
    assert!(
        !path.exists(),
        "an empty 200 body must not be cached as a valid image"
    );
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_does_not_cache_a_truncated_body() {
    // Content-Length promises 1000 bytes; only 4 arrive before the server
    // closes. reqwest's body read fails — the image must stay missing.
    let (url, server) = one_shot_server(
        b"HTTP/1.1 200 OK\r\nContent-Type: image/webp\r\nContent-Length: 1000\r\nConnection: close\r\n\r\nRIFF",
    )
    .await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_one_image(&db, &url).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    server.await.unwrap();

    let path = tmp.join("images").join("eeeeeeeeeeeeeeee.webp");
    assert!(
        !path.exists(),
        "a truncated body must not be cached as a valid image"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_retries_a_zero_byte_cached_file() {
    // A 0-byte file left by an older build must not count as present: the
    // cycle must still attempt the download (served here with a real body)
    // and replace it.
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body.clone()).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let path = tmp.join("images").join(format!("{hash}.webp"));
    std::fs::write(&path, b"").unwrap();
    configure_sync_and_image(&db, &url, &hash).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    // A pre-fix cycle treats the 0-byte file as present and never contacts
    // the server; bound the wait so that case fails fast instead of hanging.
    let served = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
    assert!(
        served.is_ok(),
        "the cycle never asked the server for the zero-byte hash"
    );

    assert_eq!(
        std::fs::read(&path).unwrap(),
        body,
        "a zero-byte cache file must be re-downloaded, not treated as present"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

// ── Download verification: size cap, bounded WebP, content hash ────
//
// The cache is content-addressed: `{hash16}.webp` is served by name, so
// bytes that do not hash to that name (or are not WebP, or exceed the
// 48 KiB ingest hard-reject) must never be written under it — and a
// poisoned file already sitting there must be re-downloaded, not
// counted as present forever.

/// Run one cycle serving `body` for referenced `hash`; return the cache
/// path for that hash and the manager (for LRU assertions).
async fn cycle_serving(
    hash: &str,
    body: Vec<u8>,
) -> (std::path::PathBuf, std::path::PathBuf, ImageDownloadManager) {
    let (url, server) = serve_body(body).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_image(&db, &url, hash).await;
    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
    let path = tmp.join("images").join(format!("{hash}.webp"));
    (tmp, path, mgr)
}

#[tokio::test]
async fn run_cycle_does_not_cache_a_body_over_the_48kib_cap() {
    // Valid WebP magic and a hash that matches the body — only the size
    // is wrong. The streaming read must stop at the cap, not buffer the
    // whole (server-controlled) body and cache it.
    let mut body = valid_webp_body();
    body.resize(48 * 1024 + 1, 0);
    let hash = hash16_of(&body);
    let (tmp, path, mgr) = cycle_serving(&hash, body).await;
    assert!(!path.exists(), "an over-cap body must not be cached");
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_does_not_cache_a_body_whose_hash_does_not_match() {
    // The server (or a MITM / corrupt peer) returns a different image
    // than the catalog references: caching it under the referenced name
    // would serve the wrong product photo forever.
    let (tmp, path, mgr) = cycle_serving("eeeeeeeeeeeeeeee", valid_webp_body()).await;
    assert!(!path.exists(), "a hash-mismatched body must not be cached");
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_does_not_cache_a_non_webp_body() {
    // Hash matches the bytes, but the bytes are not WebP.
    let body = b"not-a-webp-image!".to_vec();
    let hash = hash16_of(&body);
    let (tmp, path, mgr) = cycle_serving(&hash, body).await;
    assert!(!path.exists(), "a non-WebP body must not be cached");
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_redownloads_a_poisoned_cache_file() {
    // A non-empty garbage file under the referenced name (earlier bug,
    // disk corruption, tampering) must not count as present: the cycle
    // re-downloads and replaces it with bytes that verify.
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body.clone()).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let path = tmp.join("images").join(format!("{hash}.webp"));
    std::fs::write(&path, b"poisoned-not-webp").unwrap();
    configure_sync_and_image(&db, &url, &hash).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    let served = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
    assert!(
        served.is_ok(),
        "the cycle never asked the server for the poisoned hash"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        body,
        "a poisoned cache file must be replaced by verified bytes"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

// ── WebP dimension bounds (mirror of the cloud upload door) ──────────
//
// The cloud refuses WebP bodies declaring more than 512 px per side
// (the transcode pipeline target) because a tiny header can declare a
// 16383x16383 canvas a decoder would try to allocate. The tablet is
// the decoder that pays that cost, and it cannot trust that every
// body it is offered passed the cloud door (legacy stored bodies, a
// compromised or misconfigured server), so `verified_image_bytes`
// must apply the same bound before anything is cached — even when
// the body hashes to the referenced name.

/// Wrap `chunks` (FourCC, payload) in a RIFF/WEBP container with
/// correct RIFF and chunk sizes and even-alignment padding.
fn webp_container(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&0u32.to_le_bytes()); // patched below
    data.extend_from_slice(b"WEBP");
    for (tag, payload) in chunks {
        data.extend_from_slice(*tag);
        data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        data.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            data.push(0);
        }
    }
    let riff_size = (data.len() - 8) as u32;
    data[4..8].copy_from_slice(&riff_size.to_le_bytes());
    data
}

/// A VP8L (lossless) header declaring `width`x`height` (stored minus
/// one in 14-bit fields after the 0x2f signature).
fn webp_vp8l(width: u32, height: u32) -> Vec<u8> {
    let packed = (width - 1) | ((height - 1) << 14);
    let mut payload = vec![0x2f];
    payload.extend_from_slice(&packed.to_le_bytes());
    webp_container(&[(b"VP8L", payload)])
}

/// A VP8 (lossy) header declaring `width`x`height`: 3-byte frame tag
/// (keyframe, show_frame), the 9d 01 2a start code, then the two
/// 14-bit dimension fields (scale bits zero).
fn webp_vp8(width: u32, height: u32) -> Vec<u8> {
    let mut payload = vec![0x10, 0x00, 0x00, 0x9d, 0x01, 0x2a];
    payload.extend_from_slice(&((width & 0x3fff) as u16).to_le_bytes());
    payload.extend_from_slice(&((height & 0x3fff) as u16).to_le_bytes());
    webp_container(&[(b"VP8 ", payload)])
}

/// A header-valid 1x1 WebP — the smallest body the cache may hold.
fn valid_webp_body() -> Vec<u8> {
    webp_vp8l(1, 1)
}

#[test]
fn verified_image_bytes_refuses_oversize_declared_dimensions() {
    // Valid magic, valid hash shape, and the hash actually matches
    // the body — only the declared canvas is a decompression bomb.
    for (name, body) in [
        ("vp8l huge", webp_vp8l(16384, 16384)),
        ("vp8 huge", webp_vp8(16383, 16383)),
        ("one side over", webp_vp8l(513, 1)),
        ("other side over", webp_vp8(1, 513)),
    ] {
        let hash = hash16_of(&body);
        assert!(
            !verified_image_bytes(&hash, &body),
            "{name}: a WebP declaring dimensions past the 512 px ceiling must not be cached"
        );
    }
}

#[test]
fn verified_image_bytes_accepts_normal_dimensions() {
    // 512x512 is exactly what the transcode pipeline emits for a
    // square source; the boundary itself must pass.
    for body in [valid_webp_body(), webp_vp8l(512, 512), webp_vp8(512, 256)] {
        let hash = hash16_of(&body);
        assert!(
            verified_image_bytes(&hash, &body),
            "a bounded WebP hashing to its name must verify"
        );
    }
}

#[test]
fn verified_image_bytes_refuses_magic_only_bodies() {
    // Fail-closed, like the cloud door: RIFF/WEBP magic with no
    // parseable dimension header is refused, never waved through.
    let body = b"RIFFxxxxWEBP";
    let hash = hash16_of(body);
    assert!(
        !verified_image_bytes(&hash, body),
        "a magic-only body with no dimension header must not be cached"
    );
}

#[tokio::test]
async fn run_cycle_does_not_cache_an_oversize_dimension_body() {
    // End to end: the server offers a hash-matching bomb; nothing
    // may be written under the referenced name or enter the LRU.
    let body = webp_vp8l(16384, 16384);
    let hash = hash16_of(&body);
    let (tmp, path, mgr) = cycle_serving(&hash, body).await;
    assert!(
        !path.exists(),
        "an oversize-dimension body must not be cached"
    );
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn hash16_grammar_is_strict() {
    assert!(is_valid_hash16("0123456789abcdef"));
    assert!(!is_valid_hash16("0123456789ABCDEF"), "uppercase");
    assert!(!is_valid_hash16("../escape"), "traversal");
    assert!(!is_valid_hash16("0123456789abcde"), "too short");
    assert!(!is_valid_hash16("0123456789abcdef0"), "too long");
    assert!(!is_valid_hash16("0123456789abcdeg"), "non-hex");
    assert!(!is_valid_hash16(""));
}

#[tokio::test]
async fn run_cycle_skips_a_referenced_hash_outside_the_hash16_grammar() {
    // A referenced hash comes from synced/imported rows, so it is not
    // trusted: `../escape` must never reach a URL path or a filesystem
    // path. The server must not even be contacted for it.
    let (url, server) = serve_body(valid_webp_body()).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    {
        let guard = db.lock().await;
        kasirmu_core::settings::Settings::set_sync_enabled(&guard, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&guard, &url).unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&guard, "sk-test").unwrap();
        let product_id = uuid::Uuid::new_v4().to_string();
        seed_product(&guard, &product_id);
        // Direct row insert, bypassing `set_product_image` (which now
        // refuses this hash): a synced/imported row is how a traversal
        // hash could still reach the download manager.
        guard
            .execute(
                "INSERT INTO product_images (product_id, slot, hash, position, updated_at)
                 VALUES (?1, 1, '../escape', 0, '2026-01-01T00:00:00.000Z')",
                rusqlite::params![product_id],
            )
            .unwrap();
    }

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    server.abort();
    assert!(
        !tmp.join("escape.webp").exists(),
        "a traversal hash must not write outside images/"
    );
    assert_eq!(
        std::fs::read_dir(tmp.join("images")).unwrap().count(),
        0,
        "nothing may be cached for an invalid hash"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

// ── Pull knob bounds (mirror of the image-push knob fix) ─────────────

#[test]
fn pull_knobs_are_bounded_and_inverted_jitter_does_not_panic() {
    // Cycle cap: 0 downloads nothing every cycle (cache never fills);
    // an unbounded value queues the whole catalog in one cycle.
    assert_eq!(parse_bounded_knob(Some("0"), 40, 1, 1024), 40);
    assert_eq!(parse_bounded_knob(Some("1025"), 40, 1, 1024), 40);
    assert_eq!(parse_bounded_knob(Some("1"), 40, 1, 1024), 1);
    assert_eq!(parse_bounded_knob(Some(" 80 "), 40, 1, 1024), 80);
    // Jitter: 0/0 is a busy loop; a millisecond typo sleeps for days.
    assert_eq!(parse_bounded_knob(Some("0"), 60, 1, 3600), 60);
    assert_eq!(parse_bounded_knob(Some("300000"), 300, 1, 3600), 300);
    // In-flight: 0 stalls the cycle semaphore forever.
    assert_eq!(parse_bounded_knob(Some("0"), 2, 1, 32), 2);
    assert_eq!(parse_bounded_knob(Some("999"), 2, 1, 32), 2);
    // Budget: 0 evicts the whole cache every cycle.
    assert_eq!(
        parse_bounded_knob(
            Some("0"),
            256 * 1024 * 1024,
            1024 * 1024,
            16 * 1024 * 1024 * 1024
        ),
        256 * 1024 * 1024
    );
    // Absent / unparseable keep the long-standing default fallback.
    assert_eq!(parse_bounded_knob(None, 40, 1, 1024), 40);
    assert_eq!(parse_bounded_knob(Some("forty"), 40, 1, 1024), 40);
    // A misconfigured MIN > MAX pair must not panic the scheduler task
    // (random_range on an empty range panics); the pair is swapped.
    let d = rand_jitter(300, 60);
    assert!((60..=300).contains(&d.as_secs()), "got {d:?}");
}

#[tokio::test]
async fn silent_server_does_not_stall_a_download_forever() {
    // A server that accepts and then says nothing: the download must
    // fail on its own timeout budget, not hang the cycle (and its
    // in-flight slot) until the process dies.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (_stream, _) = listener.accept().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    });
    let client = build_image_client(
        std::time::Duration::from_millis(200),
        std::time::Duration::from_millis(200),
        std::time::Duration::from_millis(500),
    )
    .expect("timed client must build");
    let outcome = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        client
            .get(format!("http://{addr}/api/v1/images/aaaaaaaaaaaaaaaa"))
            .send(),
    )
    .await;
    server.abort();
    let err = outcome
        .expect("the request must end on its own budget, not the test's")
        .expect_err("a silent server must fail the download");
    assert!(err.is_timeout(), "expected a timeout, got {err:?}");
}

#[test]
fn image_download_timeouts_are_bounded_and_ordered() {
    assert!(IMAGE_CONNECT_TIMEOUT <= IMAGE_READ_TIMEOUT);
    assert!(IMAGE_READ_TIMEOUT <= IMAGE_TOTAL_TIMEOUT);
    assert!(IMAGE_TOTAL_TIMEOUT <= std::time::Duration::from_secs(30));
}

#[test]
fn client_builder_failure_is_fail_closed_not_an_untimed_default() {
    // The fallback this pins against: `unwrap_or_default()` substituted
    // a timeout-free `reqwest::Client::default()` when the timed builder
    // failed, silently dropping every ceiling above.
    let failed: Option<reqwest::Client> =
        finish_client_build(Err::<reqwest::Client, _>("tls init failed"));
    assert!(
        failed.is_none(),
        "a builder failure must disable downloads, not fall back untimed"
    );
    assert!(
        build_image_client(
            IMAGE_CONNECT_TIMEOUT,
            IMAGE_READ_TIMEOUT,
            IMAGE_TOTAL_TIMEOUT
        )
        .is_some(),
        "the production budgets must build a timed client"
    );
}

#[tokio::test]
async fn run_cycle_without_a_timed_client_downloads_nothing() {
    // Manager whose timed client failed to build: the cycle must not
    // contact the server at all (no untimed fallback client exists).
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_image(&db, &url, &hash).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.client = None;
    mgr.run_cycle(&db, &tmp).await;
    server.abort();

    assert!(
        !tmp.join("images").join(format!("{hash}.webp")).exists(),
        "nothing may be downloaded without the timed client"
    );
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_evicts_lru_after_downloads_exceed_the_budget() {
    // Eviction ran only inside `seed_lru` (first cycle). Downloads after
    // that `touch`ed the LRU but nothing ever evicted again, so a
    // long-lived tablet process grew the cache past its 256 MB budget
    // for the life of the process — the budget was a boot-time trim,
    // not a bound. A cycle that downloads past the budget must evict
    // the least-recently-used file from disk in the same cycle.
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body.clone()).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_image(&db, &url, &hash).await;

    // An already-cached, already-seeded entry filling the whole budget:
    // `seeded` is set so the seed-time eviction cannot be what saves us.
    let old_hash = "aaaaaaaaaaaaaaaa";
    let old_path = tmp.join("images").join(format!("{old_hash}.webp"));
    std::fs::write(&old_path, vec![0u8; body.len()]).unwrap();
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(body.len() as u64);
    mgr.lru.touch(old_hash, body.len() as u64);
    mgr.seeded = true;

    mgr.run_cycle(&db, &tmp).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;

    let new_path = tmp.join("images").join(format!("{hash}.webp"));
    assert_eq!(
        std::fs::read(&new_path).unwrap(),
        body,
        "the downloaded image must be cached"
    );
    assert!(
        !old_path.exists(),
        "the LRU file must be evicted from disk once downloads exceed the budget"
    );
    assert!(
        mgr.lru.total_bytes() <= mgr.lru.budget_bytes(),
        "tracked bytes {} must be within the {}-byte budget after the cycle",
        mgr.lru.total_bytes(),
        mgr.lru.budget_bytes()
    );
    assert_eq!(mgr.lru.len(), 1, "only the new image remains tracked");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The cycle-end twin of the seed eviction failure: a victim whose
/// delete fails must stay tracked, or its bytes leave the budget
/// while the file stays on disk. A non-empty directory squatting
/// on the unreferenced victim name makes `remove_file` fail
/// deterministically without blocking the download that triggers
/// the eviction (the present scan only retires squatters on
/// referenced names).
#[tokio::test]
async fn run_cycle_eviction_delete_failure_keeps_the_victim_tracked() {
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body.clone()).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_image(&db, &url, &hash).await;

    // The tracked LRU victim, undeletable by `remove_file`.
    let old_hash = "aaaaaaaaaaaaaaaa";
    let old_path = tmp.join("images").join(format!("{old_hash}.webp"));
    std::fs::create_dir_all(old_path.join("squatter")).unwrap();
    assert!(
        std::fs::remove_file(&old_path).is_err(),
        "fixture: the victim name must refuse remove_file"
    );
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(body.len() as u64);
    mgr.lru.touch(old_hash, body.len() as u64);
    mgr.seeded = true;

    mgr.run_cycle(&db, &tmp).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;

    assert!(
        tmp.join("images").join(format!("{hash}.webp")).exists(),
        "the downloaded image must be cached"
    );
    assert!(
        old_path.exists(),
        "fixture: the failed delete left the victim"
    );
    assert_eq!(
        mgr.lru.len(),
        2,
        "a victim whose delete failed must stay tracked for a later retry"
    );
    assert_eq!(
        mgr.lru.total_bytes(),
        2 * body.len() as u64,
        "bytes still on disk must still count against the budget"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_cache_hit_refreshes_lru_recency() {
    // A verified present file is a cache hit, and a hit must refresh
    // recency: `LruTracker::touch` documents itself as recording "a
    // cache hit / download", but only downloads (and seed) called it.
    // A frequently referenced image therefore kept its seed-time rank
    // for the life of the process and was evicted ahead of a newer
    // entry nothing had referenced since seed — then re-downloaded
    // next cycle, churning the budget it was supposed to save.
    let hit_body = valid_webp_body();
    let hit_hash = hash16_of(&hit_body);
    let new_body = webp_vp8l(2, 2);
    let new_hash = hash16_of(&new_body);
    assert_ne!(hit_hash, new_hash, "fixture: distinct images");
    assert_eq!(hit_body.len(), new_body.len(), "fixture: equal sizes");
    let (url, server) = serve_body(new_body.clone()).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    // The hit: referenced and already cached with verifying bytes.
    let hit_path = tmp.join("images").join(format!("{hit_hash}.webp"));
    std::fs::write(&hit_path, &hit_body).unwrap();
    // The untouched entry: cached and tracked, but referenced by
    // nothing, so no cycle ever hits it.
    let untouched_hash = "aaaaaaaaaaaaaaaa";
    let untouched_path = tmp.join("images").join(format!("{untouched_hash}.webp"));
    std::fs::write(&untouched_path, vec![0u8; hit_body.len()]).unwrap();
    configure_sync_and_image(&db, &url, &new_hash).await;
    {
        let guard = db.lock().await;
        let store = kasirmu_core::Store::new(&guard);
        let product_id = uuid::Uuid::new_v4().to_string();
        seed_product(&guard, &product_id);
        store.set_product_image(&product_id, 1, &hit_hash).unwrap();
    }

    // Budget fits exactly two images. Seed order makes the hit the
    // least-recently-used entry and the untouched one newer; only a
    // hit-refresh during the cycle can save the hit when the new
    // download pushes the cache over budget.
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(2 * hit_body.len() as u64);
    mgr.lru.touch(&hit_hash, hit_body.len() as u64);
    mgr.lru.touch(untouched_hash, hit_body.len() as u64);
    mgr.seeded = true;

    mgr.run_cycle(&db, &tmp).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;

    assert_eq!(
        std::fs::read(&hit_path).unwrap(),
        hit_body,
        "a cache hit must refresh recency: the hit image survives eviction"
    );
    assert!(
        !untouched_path.exists(),
        "the untouched entry is the LRU victim once the hit is refreshed"
    );
    assert_eq!(
        std::fs::read(tmp.join("images").join(format!("{new_hash}.webp"))).unwrap(),
        new_body,
        "the downloaded image must be cached"
    );
    assert_eq!(mgr.lru.len(), 2, "hit + new remain tracked");
    assert!(
        mgr.lru.total_bytes() <= mgr.lru.budget_bytes(),
        "tracked bytes {} must be within the {}-byte budget after the cycle",
        mgr.lru.total_bytes(),
        mgr.lru.budget_bytes()
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

// ── Config gates: base URL + api key (mirror of image-push) ──────────
//
// The sync transport and the image-push drain both refuse a configured
// server URL that is not an absolute http(s) base URL (credential-
// bearing, non-http, query/fragment) and an api key carrying
// whitespace/control characters, before any bearer token is sent.
// The tablet image download read `SyncConfig` directly with only an
// `is_empty` token check and `trim_end_matches('/')` on the URL, so a
// credential-bearing URL was fetched (basic-auth credentials plus the
// bearer token) and a whitespace-only key rode as a blank bearer.

#[tokio::test]
async fn run_cycle_refuses_a_credential_bearing_server_url() {
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body).await;
    let credential_url = url.replacen("http://", "http://user:pass@", 1);
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_image(&db, &credential_url, &hash).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;

    let path = tmp.join("images").join(format!("{hash}.webp"));
    assert!(
        !path.exists(),
        "a credential-bearing server URL must be refused before any download"
    );
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    // The refusal happens before the network: the server is never hit.
    let contacted = tokio::time::timeout(std::time::Duration::from_millis(300), server).await;
    assert!(
        contacted.is_err(),
        "the cycle must not contact a credential-bearing server URL"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_refuses_a_whitespace_only_api_key() {
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_image(&db, &url, &hash).await;
    {
        let guard = db.lock().await;
        kasirmu_core::settings::Settings::set_sync_api_key(&guard, "   ").unwrap();
    }

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;

    let path = tmp.join("images").join(format!("{hash}.webp"));
    assert!(
        !path.exists(),
        "a whitespace-only api key is not a credential; the cycle must skip"
    );
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let contacted = tokio::time::timeout(std::time::Duration::from_millis(300), server).await;
    assert!(
        contacted.is_err(),
        "the cycle must not send a blank bearer token to the server"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn validated_download_config_refuses_non_base_urls_and_unusable_keys() {
    let cfg = |server_url: &str, api_key: Option<&str>| SyncConfig {
        server_url: server_url.to_owned(),
        api_key: api_key.map(str::to_owned),
    };
    // Padded / trailing-slash spellings of a real base canonicalise;
    // a reverse-proxy path prefix stays legitimate.
    assert_eq!(
        validated_download_config(&cfg(" https://pos.example/ ", Some("sk-test"))),
        Some(("https://pos.example".to_owned(), "sk-test".to_owned()))
    );
    assert_eq!(
        validated_download_config(&cfg("http://127.0.0.1:3099/kasir/", Some("sk-test"))),
        Some((
            "http://127.0.0.1:3099/kasir".to_owned(),
            "sk-test".to_owned()
        ))
    );
    // Not absolute http(s) base URLs: refused before the bearer token
    // is sent to whatever the string names.
    for bad in [
        "",
        "   ",
        "pos.example",
        "/api/v1",
        "ftp://pos.example",
        "https://user@pos.example",
        "https://user:pass@pos.example",
        "https://pos.example?tenant=1",
        "https://pos.example#frag",
    ] {
        assert_eq!(
            validated_download_config(&cfg(bad, Some("sk-test"))),
            None,
            "{bad:?} must be refused"
        );
    }
    // No usable key: absent, empty, whitespace/control-bearing.
    for bad_key in [
        None,
        Some(""),
        Some("   "),
        Some("sk test"),
        Some("sk\ttest"),
    ] {
        assert_eq!(
            validated_download_config(&cfg("https://pos.example", bad_key)),
            None,
            "{bad_key:?} must be refused"
        );
    }
}

#[tokio::test]
async fn run_cycle_does_not_follow_a_redirect_to_another_origin() {
    // The base URL is validated before the bearer token is sent, but a
    // redirect re-aims the request afterwards: reqwest's default policy
    // follows up to 10 hops to any target — a private/LAN address, a
    // cleartext downgrade, an attacker origin — turning the tablet into
    // a confused deputy that GETs whatever a compromised or
    // misconfigured server (both in scope for this module) names. The
    // image endpoint serves bytes directly and server migration is a
    // 421 JSON signal, never an HTTP redirect, so a 3xx is a refusal:
    // retry next cycle, cache nothing, and never contact the target —
    // even when the target would serve a body that verifies.
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (target_url, target) = serve_body(body).await;
    let redirect: &'static [u8] = Box::leak(
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {target_url}/api/v1/images/{hash}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .into_bytes()
        .into_boxed_slice(),
    );
    let (url, server) = one_shot_server(redirect).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    configure_sync_and_image(&db, &url, &hash).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
    let contacted = tokio::time::timeout(std::time::Duration::from_millis(200), target).await;

    assert!(
        contacted.is_err(),
        "the redirect target must never be contacted"
    );
    assert!(
        !tmp.join("images").join(format!("{hash}.webp")).exists(),
        "a redirected body must not be cached"
    );
    assert_eq!(mgr.lru.len(), 0, "nothing may enter the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn image_client_does_not_honour_env_proxy() {
    // Behavioural proof would need mutating process env (HTTP_PROXY),
    // which races parallel tests building clients; and reqwest does not
    // expose its proxy config at runtime. The property is therefore
    // pinned on the source, as the sync conflict-client bound is: the
    // builder must disable env/system proxies so the bearer token can
    // never be handed to a proxy the validated base URL never named.
    let src = include_str!("image_download.rs");
    assert!(
        src.contains(".no_proxy()"),
        "the image client must not honour env/system proxies"
    );
}

// ── Cache-dir resolution (desktop image-push twin) ───────────────────

#[test]
fn image_download_cache_dir_missing_handle_skips_cycle() {
    // No AppHandle means no app cache dir was ever resolved. Falling
    // back to "." downloads into, and LRU-evicts from, `./images`
    // relative to the launch CWD instead of skipping the cycle.
    assert_eq!(
        resolve_image_download_cache_dir::<&str>(None),
        None,
        "no app handle must skip the image-download cycle"
    );
}

#[test]
fn image_download_cache_dir_resolution_failure_skips_cycle() {
    assert_eq!(
        resolve_image_download_cache_dir::<&str>(Some(Err("no cache dir"))),
        None,
        "a failed app_cache_dir() must skip the image-download cycle"
    );
}

#[test]
fn image_download_cache_dir_relative_path_skips_cycle() {
    for dir in [".", "", "images"] {
        assert_eq!(
            resolve_image_download_cache_dir::<&str>(Some(Ok(std::path::PathBuf::from(dir)))),
            None,
            "relative cache dir {dir:?} must not run image download"
        );
    }
}

#[test]
fn image_download_cache_dir_absolute_path_runs_cycle() {
    let dir = std::env::temp_dir().join("kasirmu-image-download-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_image_download_cache_dir::<&str>(Some(Ok(dir.clone()))),
        Some(dir)
    );
}

#[tokio::test]
async fn run_cycle_seed_eviction_never_deletes_a_referenced_image() {
    // Seed-time eviction runs before the present scan and knew nothing
    // about the referenced set: on the first cycle of a process whose
    // cache was already over budget, it evicted by mtime alone, so a
    // still-referenced primary with an old mtime was deleted while a
    // newer file nothing references survived. The present scan then
    // found the primary missing and, with the server unreachable,
    // the tablet lost an image it already held. Referenced hashes
    // are protected at seed time; the unreferenced entry is the
    // victim, and the cycle-end eviction still enforces the budget.
    let hit_body = valid_webp_body();
    let hit_hash = hash16_of(&hit_body);
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let hit_path = tmp.join("images").join(format!("{hit_hash}.webp"));
    std::fs::write(&hit_path, &hit_body).unwrap();
    let untouched_hash = "aaaaaaaaaaaaaaaa";
    let untouched_path = tmp.join("images").join(format!("{untouched_hash}.webp"));
    std::fs::write(&untouched_path, vec![0u8; hit_body.len()]).unwrap();
    // The referenced image is the older file, so mtime-only seed
    // eviction would pick it; the unreferenced file is newer.
    let base = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_mtime(&hit_path, base);
    set_mtime(&untouched_path, base + std::time::Duration::from_secs(60));
    assert!(
        mtime_ms(&untouched_path) > mtime_ms(&hit_path),
        "fixture: the unreferenced file must be newer"
    );
    // Dead server: if the seed deletes the referenced image, nothing
    // can bring it back this cycle.
    configure_sync_and_image(&db, "http://127.0.0.1:1", &hit_hash).await;

    // Budget fits exactly one image; first cycle, so seeding runs.
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(hit_body.len() as u64);
    assert!(!mgr.seeded, "fixture: seeding must run this cycle");

    mgr.run_cycle(&db, &tmp).await;

    assert_eq!(
        std::fs::read(&hit_path).unwrap(),
        hit_body,
        "a referenced image must survive seed-time eviction"
    );
    assert!(
        !untouched_path.exists(),
        "the unreferenced entry is the seed-time eviction victim"
    );
    assert_eq!(
        mgr.lru.len(),
        1,
        "only the referenced image remains tracked"
    );
    assert!(
        mgr.lru.total_bytes() <= mgr.lru.budget_bytes(),
        "tracked bytes {} must be within the {}-byte budget after the cycle",
        mgr.lru.total_bytes(),
        mgr.lru.budget_bytes()
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_retries_lru_seeding_after_a_failed_seed_scan() {
    // Seeding marked itself done even when the seed scan could not read
    // the images directory at all: `seed_lru` swallowed the `read_dir`
    // error and the caller set `seeded = true` unconditionally. One
    // transient failure (or an `images` path that is not a directory)
    // therefore left every pre-existing cache file outside the LRU for
    // the life of the process -- never counted against the budget and
    // never evicted, so the cache could grow past its budget forever.
    // A failed scan must be retried next cycle; only a scan that
    // actually ran (or proved the cache empty, below) may mark seeded.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    // `images` as a regular file: read_dir fails NotADirectory, which is
    // not proof of an empty cache.
    std::fs::write(tmp.join("images"), b"not a directory").unwrap();
    configure_sync_and_one_image(&db, "http://127.0.0.1:1").await;

    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(10);
    mgr.run_cycle(&db, &tmp).await;
    assert!(
        !mgr.seeded,
        "a failed seed scan must be retried next cycle, not marked seeded"
    );

    // Repair the path and plant an unreferenced over-budget cache file:
    // the retried seed must actually run and evict it.
    std::fs::remove_file(tmp.join("images")).unwrap();
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let stale = tmp.join("images").join("aaaaaaaaaaaaaaaa.webp");
    std::fs::write(&stale, vec![0u8; 80]).unwrap();

    mgr.run_cycle(&db, &tmp).await;

    assert!(mgr.seeded, "a seed scan that ran marks the LRU seeded");
    assert!(
        !stale.exists(),
        "the retried seed must count and evict the pre-existing cache file"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_missing_images_dir_seeds_as_empty_cache() {
    // The other side of the retry rule: a missing images directory is
    // a fresh install's empty cache, proven empty by the scan itself.
    // It must mark seeded, or every cycle would re-seed and re-rank
    // the LRU by mtime over the recency downloads had established.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    configure_sync_and_one_image(&db, "http://127.0.0.1:1").await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;

    assert!(
        mgr.seeded,
        "a missing images dir is an empty cache and must seed as such"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_present_scan_failure_neither_downloads_nor_evicts() {
    // The present scan swallowed every `read_dir` error as "nothing
    // present": `if let Ok(dir) = read_dir(..)` left `present` empty,
    // so every referenced image looked missing. The cycle then
    // re-downloaded images it already held and, worse, reached the
    // cycle-end eviction -- which is unprotected precisely because
    // the present scan is supposed to have refreshed referenced
    // recency first -- with no refresh having happened, so a
    // still-referenced image at the LRU front was evicted while a
    // newer unreferenced entry survived. A scan that cannot run
    // proves nothing about what is present (only NotFound proves an
    // empty cache, as in the seed scan): the cycle must abort and
    // retry next cycle, downloading and evicting nothing.
    let hit_body = valid_webp_body();
    let hit_hash = hash16_of(&hit_body);
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).unwrap();
    // `images` as a regular file: read_dir fails NotADirectory, which
    // is not proof that nothing is present.
    std::fs::write(tmp.join("images"), b"not a directory").unwrap();
    // Dead server: nothing can be re-downloaded this cycle either.
    configure_sync_and_image(&db, "http://127.0.0.1:1", &hit_hash).await;

    // Already seeded, over budget, referenced image least-recently
    // used: only the present scan's hit-refresh (or aborting the
    // cycle) can save it from the cycle-end eviction.
    let untouched_hash = "aaaaaaaaaaaaaaaa";
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(hit_body.len() as u64);
    mgr.lru.touch(&hit_hash, hit_body.len() as u64);
    mgr.lru.touch(untouched_hash, hit_body.len() as u64);
    mgr.seeded = true;

    mgr.run_cycle(&db, &tmp).await;

    assert_eq!(
        mgr.lru.len(),
        2,
        "a failed present scan must not evict: it proved nothing present or missing"
    );
    assert_eq!(
        mgr.lru.total_bytes(),
        2 * hit_body.len() as u64,
        "both entries stay tracked until a scan actually runs"
    );

    // Repair the path and plant both files: the retried cycle's scan
    // refreshes the referenced image, so the budget is then enforced
    // against the unreferenced entry instead.
    std::fs::remove_file(tmp.join("images")).unwrap();
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let hit_path = tmp.join("images").join(format!("{hit_hash}.webp"));
    std::fs::write(&hit_path, &hit_body).unwrap();
    let untouched_path = tmp.join("images").join(format!("{untouched_hash}.webp"));
    std::fs::write(&untouched_path, vec![0u8; hit_body.len()]).unwrap();

    mgr.run_cycle(&db, &tmp).await;

    assert_eq!(
        std::fs::read(&hit_path).unwrap(),
        hit_body,
        "the referenced image survives once the scan can run"
    );
    assert!(
        !untouched_path.exists(),
        "the unreferenced entry is the eviction victim after the retry"
    );
    assert_eq!(
        mgr.lru.len(),
        1,
        "only the referenced image remains tracked"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_retires_a_directory_squatting_on_a_referenced_hash() {
    // A directory named `{hash}.webp` wedged the cache forever: the
    // seed scan skips non-files, the present scan skipped it too, so
    // the hash read as missing and was downloaded -- but the atomic
    // rename of the temp file onto a directory fails, the temp was
    // deleted, and every later cycle repeated the same doomed GET,
    // burning a cycle-cap slot while the image never landed. A
    // non-regular entry squatting on a referenced content-addressed
    // name is poison (nothing legitimate lives there): retire it in
    // the present scan so the download can land in the same cycle.
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let (url, server) = serve_body(body.clone()).await;
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    let path = tmp.join("images").join(format!("{hash}.webp"));
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("junk"), b"not an image").unwrap();
    configure_sync_and_image(&db, &url, &hash).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.run_cycle(&db, &tmp).await;
    let served = tokio::time::timeout(std::time::Duration::from_secs(5), server).await;
    assert!(
        served.is_ok(),
        "the cycle never asked the server for the squatted hash"
    );

    assert_eq!(
        std::fs::read(&path).unwrap(),
        body,
        "the squatting directory must be retired and the image cached in its place"
    );
    assert_eq!(mgr.lru.len(), 1, "the landed image enters the LRU");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[cfg(unix)]
#[tokio::test]
async fn run_cycle_does_not_delete_an_unreadable_cached_image() {
    // A cached file that cannot be READ (permission error here; a
    // transient storage error in the field) is not a corrupt file:
    // `cached_image_verifies` collapsed every metadata/open/read
    // failure into the same `false` as a hash mismatch, and the
    // present scan deleted the file as poisoned. With the server
    // unreachable the tablet then lost an image it already held,
    // over an error that proved nothing about the bytes. An
    // unreadable entry is partial proof, like a failed present
    // scan: abort the cycle, delete and evict nothing, retry next
    // cycle. Only bytes that were actually read and failed
    // verification are retired as corrupt.
    use std::os::unix::fs::PermissionsExt;
    let body = valid_webp_body();
    let hash = hash16_of(&body);
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    let path = tmp.join("images").join(format!("{hash}.webp"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Dead server: a deleted image cannot be re-downloaded either.
    configure_sync_and_image(&db, "http://127.0.0.1:1", &hash).await;

    let mut mgr = ImageDownloadManager::new();
    mgr.seeded = true;
    mgr.lru.touch(&hash, body.len() as u64);
    mgr.run_cycle(&db, &tmp).await;

    let survived = path.exists();
    // Restore permissions before asserting so cleanup and the read
    // below work either way.
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
    assert!(
        survived,
        "an unreadable cached image must not be deleted as corrupt"
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        body,
        "the held image bytes survive an unreadable cycle"
    );
    assert_eq!(mgr.lru.len(), 1, "the entry stays tracked for the retry");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cycle_inputs_distinguish_a_failed_read_from_an_unconfigured_tablet() {
    // Phase 1 flattened both reads: a failed sync-config read became
    // `None` (byte-identical to sync disabled/unconfigured) and a
    // failed referenced-images read became an empty catalog, so a
    // broken store silently stalled every download cycle forever
    // with nothing in the log naming the failure. The reads gate
    // different work now: housekeeping needs only the referenced
    // set, downloads additionally need a config. A failed
    // referenced read aborts everything (eviction cannot protect
    // what it cannot read); an absent or unreadable config still
    // yields housekeeping inputs with downloads gated off; an
    // empty-but-read catalog stays a readable empty set.
    let config = || SyncConfig {
        server_url: "https://example.invalid".to_string(),
        api_key: Some("sk-test".to_string()),
    };
    let referenced = vec![("aaaaaaaaaaaaaaaa".to_string(), 1)];

    let (got_config, got_referenced) =
        cycle_inputs::<&str, &str>(Err("settings unreadable"), Ok(referenced.clone()))
            .expect("a failed config read still yields housekeeping inputs");
    assert!(
        got_config.is_none(),
        "a failed config read gates downloads off, not the whole cycle"
    );
    assert_eq!(got_referenced, referenced);
    assert!(
        cycle_inputs::<&str, &str>(Ok(Some(config())), Err("product_images unreadable")).is_none(),
        "a failed referenced-images read must abort, not read as an empty catalog"
    );
    let (got_config, got_referenced) = cycle_inputs::<&str, &str>(Ok(None), Ok(referenced.clone()))
        .expect("sync disabled still yields housekeeping inputs");
    assert!(
        got_config.is_none(),
        "sync disabled/unconfigured gates downloads off only"
    );
    assert_eq!(got_referenced, referenced);
    let (got_config, got_referenced) =
        cycle_inputs::<&str, &str>(Ok(Some(config())), Ok(referenced.clone()))
            .expect("readable inputs run the cycle");
    assert_eq!(
        got_config.expect("config present").server_url,
        "https://example.invalid"
    );
    assert_eq!(got_referenced, referenced);
    let (_, empty) = cycle_inputs::<&str, &str>(Ok(Some(config())), Ok(Vec::new()))
        .expect("an empty catalog that was actually read is not a failure");
    assert!(empty.is_empty());
}

/// A partial seed scan must not mark the LRU seeded.
///
/// The top-level `read_dir` failure already retries, but failures
/// *inside* the scan were flattened: `entries.flatten()` dropped
/// mid-scan entry errors, and a hash-named file whose metadata (or
/// mtime) could not be read was skipped with `continue` -- then
/// `seed_lru` still returned `true`. One transient storage error
/// therefore seeded an incomplete LRU for the life of the process:
/// the unscanned files were never counted against the budget and
/// never evicted, while seed-time eviction ran on the partial set
/// as if it were the whole cache. Partial proof is not proof (the
/// present scan's rule): apply nothing, warn, and retry next cycle.
/// Only entries proven foreign (non-hash names, non-regular files)
/// or proven absent may be skipped in a scan that marks seeded.
#[cfg(unix)]
#[test]
fn seed_lru_partial_scan_is_retried_not_seeded() {
    use std::os::unix::fs::PermissionsExt;
    let tmp =
        crate::state::test_scratch_root().join(format!("oz-imgpartial-{}", uuid::Uuid::new_v4()));
    let img_dir = tmp.join("images");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&img_dir).unwrap();

    let older = img_dir.join("aaaaaaaaaaaaaaaa.webp");
    let newer = img_dir.join("bbbbbbbbbbbbbbbb.webp");
    std::fs::write(&older, vec![0u8; 80]).unwrap();
    std::fs::write(&newer, vec![0u8; 80]).unwrap();
    let base = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_mtime(&older, base);
    set_mtime(&newer, base + std::time::Duration::from_secs(60));

    // Read without execute: `read_dir` still lists the names, but
    // every per-entry metadata read fails -- a partial scan, not an
    // empty cache and not a failed top-level scan.
    std::fs::set_permissions(&img_dir, std::fs::Permissions::from_mode(0o444)).unwrap();
    let fixture_partial = std::fs::read_dir(&img_dir).is_ok()
        && std::fs::symlink_metadata(&older).is_err()
        && std::fs::symlink_metadata(&newer).is_err();

    // Budget cannot hold both files: a scan that wrongly seeded (or
    // evicted) on partial proof is visible either way.
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(100);
    let seeded = mgr.seed_lru(&tmp, &std::collections::HashSet::new());

    // Restore before asserting so cleanup works either way.
    let _ = std::fs::set_permissions(&img_dir, std::fs::Permissions::from_mode(0o755));
    assert!(
        fixture_partial,
        "fixture: names must list while metadata reads fail"
    );
    assert!(
        !seeded,
        "a partial seed scan must be retried next cycle, not marked seeded"
    );
    assert_eq!(
        mgr.lru.len(),
        0,
        "nothing from a partial scan may enter the LRU"
    );
    assert!(
        older.exists() && newer.exists(),
        "seed-time eviction must not run on a partial set"
    );

    // The retry, once the scan can actually run, seeds the whole
    // cache and enforces the budget against the older file.
    assert!(
        mgr.seed_lru(&tmp, &std::collections::HashSet::new()),
        "a complete seed scan marks the LRU seeded"
    );
    assert_eq!(mgr.lru.len(), 1, "a 100-byte budget keeps one of 160 bytes");
    assert!(!older.exists(), "the older file is the eviction victim");
    assert!(newer.exists(), "the newer file survives the retried seed");

    let _ = std::fs::remove_dir_all(&tmp);
}

/// A failed eviction delete must not drop the victim from the LRU.
///
/// `evict_except` removed the victim from tracking and the caller
/// discarded the `remove_file` result (`let _ =`). One failed
/// unlink -- a read-only cache directory, a transient storage
/// error -- therefore left the file on disk with its bytes outside
/// the LRU: uncounted against the budget and unevictable for the
/// life of the process, the same leak the partial-seed fix closed
/// for unscanned files. Only a delete that succeeded, or a file
/// proven absent, may retire the tracking; any other failure keeps
/// the entry (at its LRU rank) so a later cycle retries it.
#[cfg(unix)]
#[test]
fn seed_lru_eviction_delete_failure_keeps_the_victim_tracked() {
    use std::os::unix::fs::PermissionsExt;
    let tmp =
        crate::state::test_scratch_root().join(format!("oz-imgevict-{}", uuid::Uuid::new_v4()));
    let img_dir = tmp.join("images");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&img_dir).unwrap();

    let older = img_dir.join("aaaaaaaaaaaaaaaa.webp");
    let newer = img_dir.join("bbbbbbbbbbbbbbbb.webp");
    std::fs::write(&older, vec![0u8; 80]).unwrap();
    std::fs::write(&newer, vec![0u8; 80]).unwrap();
    let base = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_mtime(&older, base);
    set_mtime(&newer, base + std::time::Duration::from_secs(60));

    // Read + execute without write: the scan can list and stat
    // every file, but no unlink inside the directory can succeed.
    std::fs::set_permissions(&img_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let fixture_undeletable = std::fs::symlink_metadata(&older).is_ok()
        && std::fs::remove_file(&older).is_err()
        && older.exists();

    // Budget cannot hold both: seed-time eviction must pick the
    // older file, fail to delete it, and keep tracking it.
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(100);
    let seeded = mgr.seed_lru(&tmp, &std::collections::HashSet::new());

    // Restore before asserting so cleanup works either way.
    let _ = std::fs::set_permissions(&img_dir, std::fs::Permissions::from_mode(0o755));
    assert!(
        fixture_undeletable,
        "fixture: files must stat while unlink fails"
    );
    assert!(seeded, "the scan itself was complete");
    assert!(
        older.exists() && newer.exists(),
        "fixture: the failed delete left both files on disk"
    );
    assert_eq!(
        mgr.lru.len(),
        2,
        "a victim whose delete failed must stay tracked for a later retry"
    );
    assert_eq!(
        mgr.lru.total_bytes(),
        160,
        "bytes still on disk must still count against the budget"
    );

    // Once deletion can succeed, the retained entry is evictable:
    // re-seeding enforces the budget against the older file.
    assert!(mgr.seed_lru(&tmp, &std::collections::HashSet::new()));
    assert_eq!(mgr.lru.len(), 1, "a 100-byte budget keeps one of 160 bytes");
    assert!(!older.exists(), "the older file is the eviction victim");
    assert!(newer.exists(), "the newer file survives eviction");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_evicts_over_budget_cache_when_no_images_are_referenced() {
    // Cache housekeeping is local: seeding and budget eviction need
    // no server and no catalog. But `run_cycle` returned early on an
    // empty referenced set -- before seeding -- so a tablet whose
    // product images were all removed (or whose catalog synced
    // empty) never seeded the LRU, never retired crash-leftover
    // temps, and kept an over-budget cache on disk forever, cycle
    // after cycle. The budget bound must hold even when there is
    // nothing to download.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let older = tmp.join("images").join("aaaaaaaaaaaaaaaa.webp");
    let newer = tmp.join("images").join("bbbbbbbbbbbbbbbb.webp");
    std::fs::write(&older, vec![0u8; 80]).unwrap();
    std::fs::write(&newer, vec![0u8; 80]).unwrap();
    let base = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_mtime(&older, base);
    set_mtime(&newer, base + std::time::Duration::from_secs(60));
    {
        // Sync configured and valid; only the catalog is empty.
        let guard = db.lock().await;
        kasirmu_core::settings::Settings::set_sync_enabled(&guard, true).unwrap();
        kasirmu_core::settings::Settings::set_sync_server_url(&guard, "http://127.0.0.1:1")
            .unwrap();
        kasirmu_core::settings::Settings::set_sync_api_key(&guard, "sk-test").unwrap();
    }

    // Budget cannot hold both cached files; first cycle, so the
    // seed scan is what must count and evict them.
    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(100);
    assert!(!mgr.seeded, "fixture: seeding must run this cycle");

    mgr.run_cycle(&db, &tmp).await;

    assert!(mgr.seeded, "an empty catalog must not skip LRU seeding");
    assert!(
        !older.exists(),
        "the older cached file must be evicted to the budget"
    );
    assert!(newer.exists(), "the newer cached file survives eviction");
    assert_eq!(mgr.lru.len(), 1, "only the surviving file remains tracked");
    assert!(
        mgr.lru.total_bytes() <= mgr.lru.budget_bytes(),
        "tracked bytes {} must be within the {}-byte budget after the cycle",
        mgr.lru.total_bytes(),
        mgr.lru.budget_bytes()
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn run_cycle_housekeeping_runs_when_sync_disabled() {
    // Seeding/eviction are local housekeeping, but `cycle_inputs`
    // returned `None` for an absent config (sync disabled /
    // unconfigured) and `run_cycle` returned before seeding: a
    // tablet that never enables sync kept an over-budget cache
    // (and crash-leftover temps) forever, and a later cycle never
    // retried a tracked over-budget entry either. Housekeeping
    // must run whenever the referenced set was actually read --
    // protecting referenced hashes, since with downloads gated
    // off a referenced image deleted here cannot be re-fetched --
    // while downloads stay off.
    let db = tokio::sync::Mutex::new(kasirmu_core::migrations::fresh_db());
    let tmp = crate::state::test_scratch_root().join(format!("oz-id-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join("images")).unwrap();
    let referenced = tmp.join("images").join("aaaaaaaaaaaaaaaa.webp");
    let unreferenced = tmp.join("images").join("bbbbbbbbbbbbbbbb.webp");
    std::fs::write(&referenced, vec![0u8; 80]).unwrap();
    std::fs::write(&unreferenced, vec![0u8; 80]).unwrap();
    let base = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    set_mtime(&referenced, base);
    set_mtime(&unreferenced, base + std::time::Duration::from_secs(60));
    {
        // Fresh DB: sync disabled/unconfigured. Only a catalog
        // assignment referencing the older cached file.
        let guard = db.lock().await;
        let store = kasirmu_core::Store::new(&guard);
        let product_id = uuid::Uuid::new_v4().to_string();
        seed_product(&guard, &product_id);
        store
            .set_product_image(&product_id, 1, "aaaaaaaaaaaaaaaa")
            .unwrap();
    }

    let mut mgr = ImageDownloadManager::new();
    mgr.lru = LruTracker::new(100);
    assert!(!mgr.seeded, "fixture: seeding must run this cycle");

    mgr.run_cycle(&db, &tmp).await;

    assert!(mgr.seeded, "sync disabled must not skip LRU seeding");
    assert!(
        referenced.exists(),
        "a referenced image must survive housekeeping eviction"
    );
    assert!(
        !unreferenced.exists(),
        "the unreferenced over-budget file must be evicted"
    );
    assert_eq!(mgr.lru.len(), 1, "only the referenced file stays tracked");

    // A later cycle, still sync-disabled, with a tracked entry
    // pushing the cache over budget again (e.g. an earlier
    // eviction delete failed and was retained for retry): the
    // housekeeping eviction must retry, not only seed once.
    let later = tmp.join("images").join("cccccccccccccccc.webp");
    std::fs::write(&later, vec![0u8; 80]).unwrap();
    mgr.lru.touch("cccccccccccccccc", 80);
    mgr.run_cycle(&db, &tmp).await;

    assert!(referenced.exists(), "referenced image still protected");
    assert!(
        !later.exists(),
        "later-cycle housekeeping must evict the over-budget entry"
    );
    assert!(
        mgr.lru.total_bytes() <= mgr.lru.budget_bytes(),
        "tracked bytes {} must be within the {}-byte budget",
        mgr.lru.total_bytes(),
        mgr.lru.budget_bytes()
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
