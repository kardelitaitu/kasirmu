use super::*;
use std::io::Write;

/// Helper: build an in-memory `.kasirpkg` zip archive from a list of
/// (path_in_archive, content) pairs.
fn build_kasirpkg(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut buf);

    for (name, data) in files {
        zip.start_file::<&str, ()>(*name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }

    zip.finish().unwrap();
    buf.into_inner()
}

/// Owned-string variant of `build_kasirpkg` for tests that need to build
/// many or large entries programmatically.
fn build_kasirpkg_owned(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut buf);

    for (name, data) in files {
        zip.start_file::<&str, ()>(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
    }

    zip.finish().unwrap();
    buf.into_inner()
}

#[test]
fn open_valid_kasirpkg_with_manifest() {
    let manifest = br#"{"id": "my-plugin", "name": "My Plugin", "version": "1.0.0"}"#;
    let lua = b"-- hello.lua\nfunction run() end";
    let sql = b"CREATE TABLE test (id INTEGER);";

    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("hello.lua", lua),
        ("init.sql", sql),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "test.kasirpkg").unwrap();
    assert!(archive.manifest().is_some());
    assert_eq!(archive.scripts(), vec!["hello.lua"]);
    assert_eq!(archive.migrations(), vec!["init.sql"]);
    assert_eq!(archive.len(), 3);
}

#[test]
fn open_kasirpkg_missing_manifest_fails() {
    let lua = b"-- orphan.lua";
    let bytes = build_kasirpkg(&[("orphan.lua", lua)]);
    let result = KasirpkArchive::from_bytes(&bytes, "bad.kasirpkg");
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(err.contains("missing manifest.json"), "got: {err}");
}

#[test]
fn open_kasirpkg_invalid_manifest_json_fails() {
    let bytes = build_kasirpkg(&[("manifest.json", b"not valid json")]);
    let result = KasirpkArchive::from_bytes(&bytes, "bad.kasirpkg");
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(err.contains("invalid manifest.json"), "got: {err}");
}

#[test]
fn open_kasirpkg_invalid_zip_fails() {
    let result = KasirpkArchive::from_bytes(b"not a zip file at all", "bad.kasirpkg");
    assert!(result.is_err());
}

#[test]
fn open_kasirpkg_empty_zip_with_manifest() {
    let manifest = br#"{"id": "empty", "name": "Empty", "version": "0.1.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
    let archive = KasirpkArchive::from_bytes(&bytes, "empty.kasirpkg").unwrap();
    assert!(archive.manifest().is_some());
    assert_eq!(archive.scripts(), [] as [&str; 0]);
    assert_eq!(archive.migrations(), [] as [&str; 0]);
    assert!(!archive.has_scripts());
    assert!(!archive.has_migrations());
    assert_eq!(archive.len(), 1);
}

#[test]
fn archive_with_subdirectories() {
    let manifest = br#"{"id": "subdirs", "name": "Subdirs", "version": "1.0.0"}"#;
    let lua = b"-- sub/helper.lua";
    let sql = b"CREATE TABLE x (id);";

    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("scripts/helper.lua", lua),
        ("migrations/001_init.sql", sql),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "subdirs.kasirpkg").unwrap();
    // scripts() returns filenames only (last component)
    assert_eq!(archive.scripts(), vec!["helper.lua"]);
    assert_eq!(archive.migrations(), vec!["001_init.sql"]);
    assert_eq!(archive.len(), 3);

    // Can read by filename (falls back to last component)
    assert!(archive.read_entry("helper.lua").is_some());
    assert!(archive.read_entry("001_init.sql").is_some());

    // Can read by exact path
    assert!(archive.read_entry_exact("scripts/helper.lua").is_some());
}

#[test]
fn read_entry_exact_vs_fallback() {
    let manifest = br#"{"id": "test", "name": "Test", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("scripts/foo.lua", b"-- foo")]);

    let archive = KasirpkArchive::from_bytes(&bytes, "test.kasirpkg").unwrap();

    // read_entry with filename works (fallback)
    assert_eq!(archive.read_entry("foo.lua"), Some(&b"-- foo"[..]));

    // read_entry with exact path works
    assert_eq!(
        archive.read_entry_exact("scripts/foo.lua"),
        Some(&b"-- foo"[..])
    );

    // read_entry_exact with just filename does NOT work (no fallback)
    assert!(archive.read_entry_exact("foo.lua").is_none());
}

// ── PLG-01: path-traversal protection ─────────────────────────────

#[test]
fn extract_to_rejects_dotdot_escape() {
    let manifest = br#"{"id": "evil", "name": "Evil", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("../escape.lua", b"-- escaped"),
    ]);
    // Entry names are sanitised at parse time — a `..` component fails closed.
    let result = KasirpkArchive::from_bytes(&bytes, "evil.kasirpkg");
    assert!(
        result.is_err(),
        "archive with '..' entry should be rejected"
    );
    let err = result.unwrap_err().to_string();
    assert!(err.contains(".."), "got: {err}");
}

#[test]
fn extract_to_rejects_rooted_path() {
    let manifest = br#"{"id": "evil", "name": "Evil", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("/etc/cron.d/evil", b"* * * * * root pwn"),
    ]);
    let result = KasirpkArchive::from_bytes(&bytes, "evil.kasirpkg");
    assert!(
        result.is_err(),
        "archive with absolute entry should be rejected"
    );
    let err = result.unwrap_err().to_string();
    assert!(err.contains("absolute"), "got: {err}");
}

#[test]
fn extract_to_rejects_windows_drive_path() {
    let manifest = br#"{"id": "evil", "name": "Evil", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("C:\\windows\\system32\\evil.dll", b"MZ"),
    ]);
    let result = KasirpkArchive::from_bytes(&bytes, "evil.kasirpkg");
    assert!(
        result.is_err(),
        "archive with drive prefix should be rejected"
    );
    let err = result.unwrap_err().to_string();
    assert!(err.contains("drive"), "got: {err}");
}

#[test]
fn extract_to_rejects_unc_path() {
    let manifest = br#"{"id": "evil", "name": "Evil", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("//server/share/evil.lua", b"-- evil"),
    ]);
    let result = KasirpkArchive::from_bytes(&bytes, "evil.kasirpkg");
    assert!(result.is_err(), "archive with UNC entry should be rejected");
    let err = result.unwrap_err().to_string();
    assert!(err.contains("UNC"), "got: {err}");
}

#[test]
fn extract_to_rejects_empty_component() {
    let manifest = br#"{"id": "evil", "name": "Evil", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("scripts//evil.lua", b"-- evil"),
    ]);
    let result = KasirpkArchive::from_bytes(&bytes, "evil.kasirpkg");
    assert!(
        result.is_err(),
        "archive with empty component should be rejected"
    );
}

#[test]
fn extract_to_keeps_legit_subdirectories() {
    let manifest = br#"{"id": "sub", "name": "Sub", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("scripts/a.lua", b"-- a"),
        ("migrations/b.sql", b"-- b"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "sub.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    archive.extract_to(dest.path()).unwrap();
    assert!(dest.path().join("scripts/a.lua").exists());
    assert!(dest.path().join("migrations/b.sql").exists());
}

// ── PLG-06: resource limits ────────────────────────────────────────

#[test]
fn archive_exceeding_entry_count_is_rejected() {
    let manifest = br#"{"id": "big", "name": "Big", "version": "1.0.0"}"#;
    // 513 tiny entries + manifest > MAX_ARCHIVE_ENTRIES (512)
    let mut files: Vec<(String, Vec<u8>)> = vec![("manifest.json".into(), manifest.to_vec())];
    for i in 0..513 {
        files.push((format!("f{i:04}.lua"), b"-- x".to_vec()));
    }
    let bytes = build_kasirpkg_owned(&files);
    let result = KasirpkArchive::from_bytes(&bytes, "big.kasirpkg");
    assert!(result.is_err(), "archive over entry cap should be rejected");
    let err = result.unwrap_err().to_string();
    assert!(err.contains("entry count"), "got: {err}");
}

#[test]
fn archive_with_oversized_compressed_entry_is_rejected() {
    // A single entry whose COMPRESSED size exceeds the cap. We build a
    // large incompressible payload (random bytes) so the stored size is
    // large; the parse-time `compressed_size()` check rejects it early.
    let manifest = br#"{"id": "big", "name": "Big", "version": "1.0.0"}"#;
    // 10 MiB of incompressible pseudo-random bytes (xorshift64), written
    // 8 bytes per iteration so the debug-build test loop runs 1.25M times
    // instead of 10M — same payload, same assertion, 8× less CPU.
    let mut payload: Vec<u8> = Vec::with_capacity(10 * 1024 * 1024);
    let mut seed = 0x1234_5678u64;
    for _ in 0..payload.capacity() / 8 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        payload.extend_from_slice(&seed.to_le_bytes());
    }
    payload.truncate(10 * 1024 * 1024);
    let files = vec![
        ("manifest.json".to_string(), manifest.to_vec()),
        ("big.lua".to_string(), payload),
    ];
    let bytes = build_kasirpkg_owned(&files);
    let result = KasirpkArchive::from_bytes(&bytes, "big.kasirpkg");
    assert!(result.is_err(), "oversized entry should be rejected");
    let err = result.unwrap_err().to_string();
    assert!(err.contains("size"), "got: {err}");
}

#[test]
fn archive_with_zip_bomb_ratio_is_rejected() {
    // A highly compressible entry (all zeros, 1 MiB) compresses to a few
    // KB — a ratio far above MAX_COMPRESSION_RATIO (100).
    let manifest = br#"{"id": "bomb", "name": "Bomb", "version": "1.0.0"}"#;
    let files = vec![
        ("manifest.json".to_string(), manifest.to_vec()),
        ("zeros.lua".to_string(), vec![0u8; 1024 * 1024]),
    ];
    let bytes = build_kasirpkg_owned(&files);
    let result = KasirpkArchive::from_bytes(&bytes, "bomb.kasirpkg");
    assert!(result.is_err(), "zip-bomb ratio should be rejected");
    let err = result.unwrap_err().to_string();
    assert!(err.contains("ratio"), "got: {err}");
}

#[test]
fn sanitise_entry_name_accepts_normal_paths() {
    assert_eq!(
        sanitise_entry_name("scripts/a.lua").unwrap(),
        "scripts/a.lua"
    );
    assert_eq!(sanitise_entry_name("a\\b.lua").unwrap(), "a/b.lua");
}

#[test]
fn extract_to_directory() {
    let manifest = br#"{"id": "extract", "name": "Extract", "version": "1.0.0"}"#;
    let lua = b"-- extracted.lua";
    let sql = b"CREATE TABLE t (id);";

    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("extracted.lua", lua),
        ("init.sql", sql),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "extract.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    archive.extract_to(dest.path()).unwrap();

    // All files should be written
    assert!(dest.path().join("manifest.json").exists());
    assert!(dest.path().join("extracted.lua").exists());
    assert!(dest.path().join("init.sql").exists());

    // Contents match
    assert_eq!(
        std::fs::read(dest.path().join("extracted.lua")).unwrap(),
        lua
    );
    assert_eq!(std::fs::read(dest.path().join("init.sql")).unwrap(), sql);
}

#[test]
fn extract_to_with_subdirectories() {
    let manifest = br#"{"id": "sub", "name": "Sub", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("scripts/a.lua", b"-- a"),
        ("migrations/b.sql", b"-- b"),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "sub.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    archive.extract_to(dest.path()).unwrap();

    assert!(dest.path().join("manifest.json").exists());
    assert!(dest.path().join("scripts/a.lua").exists());
    assert!(dest.path().join("migrations/b.sql").exists());
}

#[test]
fn extract_scripts_and_migrations_only() {
    let manifest = br#"{"id": "x", "name": "X", "version": "1.0.0"}"#;
    let lua = b"-- script.lua";
    let sql = b"CREATE TABLE t (id);";
    let extra = b"some extra data";

    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("script.lua", lua),
        ("001_create.sql", sql),
        ("readme.txt", extra),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "x.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    archive.extract_scripts_and_migrations(dest.path()).unwrap();

    // Scripts and migrations extracted
    assert!(dest.path().join("scripts/script.lua").exists());
    assert!(dest.path().join("migrations/001_create.sql").exists());

    // Other files NOT extracted
    assert!(!dest.path().join("readme.txt").exists());
    assert!(!dest.path().join("manifest.json").exists());
}

#[test]
fn read_entry_nonexistent() {
    let manifest = br#"{"id": "x", "name": "X", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
    let archive = KasirpkArchive::from_bytes(&bytes, "x.kasirpkg").unwrap();
    assert!(archive.read_entry("nonexistent.lua").is_none());
}

#[test]
fn from_bytes_path_preserved() {
    let manifest = br#"{"id": "p", "name": "P", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
    let archive =
        KasirpkArchive::from_bytes(&bytes, PathBuf::from("/custom/path/plugin.kasirpkg")).unwrap();
    assert_eq!(
        archive.path(),
        PathBuf::from("/custom/path/plugin.kasirpkg")
    );
}

#[test]
fn archive_with_multiple_scripts_and_migrations() {
    let manifest = br#"{"id": "multi", "name": "Multi", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("a.lua", b"-- a"),
        ("b.lua", b"-- b"),
        ("x.sql", b"-- x"),
        ("y.sql", b"-- y"),
        ("z.sql", b"-- z"),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "multi.kasirpkg").unwrap();

    let mut scripts = archive.scripts();
    scripts.sort();
    assert_eq!(scripts, vec!["a.lua", "b.lua"]);

    let mut migrations = archive.migrations();
    migrations.sort();
    assert_eq!(migrations, vec!["x.sql", "y.sql", "z.sql"]);

    assert_eq!(archive.len(), 6);
    assert!(archive.has_scripts());
    assert!(archive.has_migrations());
}

#[test]
fn other_entry_types() {
    let manifest = br#"{"id": "o", "name": "O", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("data.json", br#"{"key": "value"}"#),
        ("config.yaml", b"key: value"),
        ("README.md", b"# Plugin"),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "other.kasirpkg").unwrap();
    // Scripts and migrations should be empty
    assert_eq!(archive.scripts(), [] as [&str; 0]);
    assert_eq!(archive.migrations(), [] as [&str; 0]);
    // But entries count includes manifest + other files
    assert_eq!(archive.len(), 4);
}

#[test]
fn archive_is_empty_with_only_manifest() {
    let manifest = br#"{"id": "e", "name": "E", "version": "0.0.1"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
    let archive = KasirpkArchive::from_bytes(&bytes, "e.kasirpkg").unwrap();
    assert!(!archive.is_empty());
    assert_eq!(archive.len(), 1);
}

#[test]
fn archive_debug_output() {
    let manifest = br#"{"id": "debug-me", "name": "Debug", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
    let archive = KasirpkArchive::from_bytes(&bytes, "debug.kasirpkg").unwrap();
    let debug = format!("{archive:?}");
    assert!(debug.contains("debug.kasirpkg"), "got: {debug}");
}

#[test]
fn kasirpk_entry_variant_tests() {
    let manifest_val: Value =
        serde_json::from_str(r#"{"id": "t", "name": "T", "version": "1.0.0"}"#).unwrap();

    let m = KasirpkEntry::Manifest(manifest_val.clone());
    let s = KasirpkEntry::Script("test.lua".into());
    let mig = KasirpkEntry::Migration("001.sql".into());
    let o = KasirpkEntry::Other("data.txt".into());

    assert_eq!(m.filename(), "manifest.json");
    assert_eq!(s.filename(), "test.lua");
    assert_eq!(mig.filename(), "001.sql");
    assert_eq!(o.filename(), "data.txt");

    assert!(s.is_script());
    assert!(!m.is_script());
    assert!(mig.is_migration());
    assert!(!o.is_migration());

    // Debug output
    let s_debug = format!("{s:?}");
    assert!(s_debug.contains("test.lua"));
}

#[test]
fn open_from_file() {
    let manifest = br#"{"id": "file-test", "name": "FileTest", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);

    let dir = kasirmu_test_support::tempdir();
    let kasirpkg_path = dir.path().join("test.kasirpkg");
    std::fs::write(&kasirpkg_path, &bytes).unwrap();

    let archive = KasirpkArchive::open(&kasirpkg_path).unwrap();
    assert_eq!(archive.path(), kasirpkg_path);
    assert!(archive.manifest().is_some());
}

#[test]
fn open_nonexistent_file_fails() {
    let result = KasirpkArchive::open(Path::new("/does/not/exist/plugin.kasirpkg"));
    assert!(result.is_err());
}

#[test]
fn extract_to_creates_dest_dir() {
    let manifest = br#"{"id": "c", "name": "C", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);

    let archive = KasirpkArchive::from_bytes(&bytes, "c.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    let sub_dir = dest.path().join("nested/dir");
    archive.extract_to(&sub_dir).unwrap();
    assert!(sub_dir.join("manifest.json").exists());
}

#[test]
fn extract_scripts_and_migrations_creates_dirs() {
    let manifest = br#"{"id": "m", "name": "M", "version": "1.0.0"}"#;
    let lua = b"-- test.lua";
    let sql = b"CREATE TABLE t (id);";

    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("test.lua", lua),
        ("create.sql", sql),
    ]);

    let archive = KasirpkArchive::from_bytes(&bytes, "m.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    let sub = dest.path().join("extracted");
    archive.extract_scripts_and_migrations(&sub).unwrap();

    assert!(sub.join("scripts/test.lua").exists());
    assert!(sub.join("migrations/create.sql").exists());
}

#[test]
fn has_scripts_and_has_migrations_edge_cases() {
    let manifest = br#"{"id": "e", "name": "E", "version": "1.0.0"}"#;

    // Only manifest
    let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
    let archive = KasirpkArchive::from_bytes(&bytes, "e.kasirpkg").unwrap();
    assert!(!archive.has_scripts());
    assert!(!archive.has_migrations());

    // Only scripts
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("s.lua", b"-- s")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "e.kasirpkg").unwrap();
    assert!(archive.has_scripts());
    assert!(!archive.has_migrations());

    // Only migrations
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("m.sql", b"-- m")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "e.kasirpkg").unwrap();
    assert!(!archive.has_scripts());
    assert!(archive.has_migrations());
}

// ── O-M52: read_entry index equivalence ───────────────────────────

/// The PRE-O-M52 `read_entry` body, verbatim (only `self` narrowed to the field
/// it touched), kept here as the oracle the index is proved against.
///
/// It scans `entry_contents` once per call and allocates a normalised `String`
/// per stored entry plus one for the target. One call is O(n); the caller,
/// `extract_scripts_and_migrations`, makes one call per entry, which is the
/// O(n²) with an allocation per entry that O-M52 names.
fn old_read_entry<'a>(
    entry_contents: &'a std::collections::HashMap<String, Vec<u8>>,
    filename: &str,
) -> Option<&'a [u8]> {
    // Try exact match first
    if let Some(data) = entry_contents.get(filename) {
        return Some(data.as_slice());
    }
    // Fall back to matching on the last path component
    let normalised = filename.replace('\\', "/");
    let target = normalised
        .rsplit('/')
        .next()
        .unwrap_or(&normalised)
        .to_string();
    for (stored_name, data) in entry_contents {
        let stored_normalised = stored_name.replace('\\', "/");
        let stored_file = stored_normalised
            .rsplit('/')
            .next()
            .unwrap_or(&stored_normalised);
        if stored_file == target {
            return Some(data.as_slice());
        }
    }
    None
}

/// The stored name whose bytes are `bytes`, or `None`.
fn stored_name_of<'a>(archive: &'a KasirpkArchive, bytes: &[u8]) -> Option<&'a str> {
    archive
        .entry_contents
        .iter()
        .find(|(_, data)| data.as_slice() == bytes)
        .map(|(name, _)| name.as_str())
}

/// A `HashMap` holding the same content inserted in a SECOND, independent
/// order.
///
/// The old fallback scanned a `HashMap`, whose iteration order depends on the
/// per-process `RandomState`, so one run of the oracle samples exactly one point
/// of all that oracle could ever have returned. The point that matters is the
/// one where a query is a miss: a fresh map with a different seed gives a
/// genuinely different scan order, so if the old scan could find a name under
/// ANY order, at least one of the two maps will.
fn alternate_order(
    entry_contents: &std::collections::HashMap<String, Vec<u8>>,
) -> std::collections::HashMap<String, Vec<u8>> {
    entry_contents
        .iter()
        .map(|(name, data)| (name.clone(), data.clone()))
        .collect()
}

/// Compare `read_entry` against `old_read_entry` for one archive and one query.
///
/// Equality is on `(present, bytes)` under both insert orders, plus the winning
/// NAME wherever the old lookup is order-independent.
///
/// Two entries can legitimately carry identical payloads, so a byte comparison
/// alone would not notice a wrong winner — hence the name. Name equality is only
/// required when both mirror orders pick the same winner — the `if` at the foot of
/// this function, where the old lookup is re-run over the alternate order and the
/// two results are compared. (This note used to name a helper `old_order_is_stable`
/// that was never written; the condition is inline.) That set of stable cases is
/// what the index must reproduce exactly.
fn assert_matches_old(archive: &KasirpkArchive, query: &str) {
    let second_order = alternate_order(&archive.entry_contents);
    let old = old_read_entry(&archive.entry_contents, query);
    let new = archive.read_entry(query);

    assert_eq!(
        new.is_some(),
        old.is_some(),
        "presence differs for query {query:?}"
    );
    assert_eq!(new, old, "bytes differ for query {query:?}");

    // And the old lookup under the other scan order must not find anything this
    // one does not: by the pre-index rule "the first entry whose last path
    // component equals the target", presence is order-INDEPENDENT. Only the
    // winner varies with order.
    assert_eq!(
        new.is_some(),
        old_read_entry(&second_order, query).is_some(),
        "presence differs under the alternate scan order for query {query:?}"
    );

    // Name equality is only meaningful where the old winner did not depend on
    // iteration order.
    if old_read_entry(&second_order, query) == old {
        assert_eq!(
            new.and_then(|bytes| stored_name_of(archive, bytes)),
            old.and_then(|bytes| stored_name_of(archive, bytes)),
            "winner differs for query {query:?}"
        );
    }
}

#[test]
fn read_entry_matches_the_old_lookup_on_every_awkward_name_form() {
    let manifest = br#"{"id": "eq", "name": "Eq", "version": "1.0.0"}"#;
    // Every entry carries a distinct payload so the byte comparison is a real
    // witness of which entry answered.
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("hello.lua", b"-- top-level hello"),
        ("scripts/helper.lua", b"-- nested helper"),
        ("scripts/deep/nested/x.sql", b"CREATE TABLE deep (id);"),
        ("config.yaml", b"key: value"),
        ("Mixed.LUA", b"-- uppercase extension"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "eq.kasirpkg").unwrap();

    // Every form `read_entry` accepts today: exact name, bare filename of a
    // nested entry, path with a directory prefix, backslash prefix, trailing
    // separator, different case (must miss — lookup is byte-exact), absent.
    let queries = [
        "manifest.json",
        "hello.lua",
        "helper.lua",
        "scripts/helper.lua",
        "scripts\\helper.lua",
        "scripts/",
        "nested/x.sql",
        "x.sql",
        "scripts/deep/nested/x.sql",
        "config.yaml",
        "Mixed.LUA",
        "mixed.lua",
        "HELLO.LUA",
        "missing.lua",
        "",
        "/",
        "./hello.lua",
        "./scripts/helper.lua",
        "absent/nothing.sql",
        "\\",
        "ünïcode.lua",
        "manifest.json/nope",
    ];
    for query in queries {
        assert_matches_old(&archive, query);
    }

    // Absolute expectations for the forms that DO resolve, so the equivalence
    // test cannot pass by both sides being equally wrong.
    assert_eq!(
        archive.read_entry("hello.lua"),
        Some(&b"-- top-level hello"[..])
    );
    assert_eq!(
        archive.read_entry("helper.lua"),
        Some(&b"-- nested helper"[..])
    );
    assert_eq!(
        archive.read_entry("scripts/helper.lua"),
        Some(&b"-- nested helper"[..])
    );
    assert_eq!(
        archive.read_entry("scripts\\helper.lua"),
        Some(&b"-- nested helper"[..])
    );
    assert_eq!(
        archive.read_entry("nested/x.sql"),
        Some(&b"CREATE TABLE deep (id);"[..])
    );
    assert_eq!(archive.read_entry("manifest.json"), Some(&manifest[..]));
    // Lookup is byte-exact: no case folding existed before and none is added.
    assert_eq!(archive.read_entry("HELLO.LUA"), None);
    assert_eq!(archive.read_entry("mixed.lua"), None);
    assert_eq!(
        archive.read_entry("Mixed.LUA"),
        Some(&b"-- uppercase extension"[..])
    );
    assert_eq!(archive.read_entry("config.yaml"), Some(&b"key: value"[..]));
}

#[test]
fn read_entry_absent_name_is_still_none_after_the_index() {
    let manifest = br#"{"id": "x", "name": "X", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("a.lua", b"-- a")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "x.kasirpkg").unwrap();

    // Absent, and the error shape is unchanged (`None`, not an `Err`): a name
    // that is not there, a missing extension, and the empty query — which
    // resolves to the empty last component, and no stored name can equal that.
    for query in ["nonexistent.lua", "a.sql", ""] {
        assert_eq!(archive.read_entry(query), None, "query {query:?}");
        assert_matches_old(&archive, query);
    }
    // A directory prefix the archive does not have still resolves: `read_entry`
    // keys on the last component and discards the prefix. That is the
    // PRE-EXISTING behaviour — `old_read_entry` does exactly the same — not a
    // regression the index introduced; pinned here so it cannot drift silently.
    for query in ["scripts/a.lua", "/a.lua", "a.lua"] {
        assert_eq!(
            archive.read_entry(query),
            Some(&b"-- a"[..]),
            "query {query:?}"
        );
        assert_matches_old(&archive, query);
    }
    // A trailing separator is NOT stripped into a match: the last component of
    // `"a.lua/"` is the empty string, exactly as before.
    assert_eq!(archive.read_entry("a.lua/"), None);
    assert_matches_old(&archive, "a.lua/");
    // `read_entry_exact` is untouched by O-M52 and still refuses the fallback.
    assert_eq!(archive.read_entry_exact("a.lua"), Some(&b"-- a"[..]));
    assert_eq!(archive.read_entry_exact("scripts/a.lua"), None);
}

#[test]
fn read_entry_prefers_an_exact_name_over_a_same_filename_elsewhere() {
    let manifest = br#"{"id": "dup", "name": "Dup", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("foo.lua", b"-- top-level foo"),
        ("scripts/foo.lua", b"-- nested foo"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "dup.kasirpkg").unwrap();

    // The exact-name branch runs before the filename branch — unchanged.
    assert_eq!(
        archive.read_entry("foo.lua"),
        Some(&b"-- top-level foo"[..])
    );
    assert_eq!(
        archive.read_entry("scripts/foo.lua"),
        Some(&b"-- nested foo"[..])
    );
    assert_matches_old(&archive, "foo.lua");
    assert_matches_old(&archive, "scripts/foo.lua");
}

#[test]
fn read_entry_duplicate_filenames_pick_the_first_entry() {
    let manifest = br#"{"id": "dup2", "name": "Dup2", "version": "1.0.0"}"#;
    // The same last component under two directories: the duplicate the
    // pre-index scan keyed on.
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("first/dup.lua", b"-- first"),
        ("second/dup.lua", b"-- second"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "dup2.kasirpkg").unwrap();

    // The answer for the bare name is "the first entry in ARCHIVE order that
    // carries this filename". It is NOT the old answer: the pre-index scan
    // returned whichever of the two `entry_contents` iteration reached first,
    // which varied per run and per process. Both entries remain reachable by
    // their full path, and that is the surface a caller can rely on; no caller
    // in this repo reads `read_entry` with a duplicated filename.
    //
    // The assertion is written so it pins WHICH entry answered, not a guess at
    // archive order: `ZipWriter` plus a `HashMap` gives no guarantee that
    // "first" is `first/dup.lua`, and pinning the wrong one would be a false
    // statement about the code.
    let bare = archive.read_entry("dup.lua").expect("duplicate filename");
    assert!(bare == b"-- first" || bare == b"-- second", "got: {bare:?}");
    // Whichever answered must be the one the index points at, for all runs.
    assert_eq!(archive.read_entry("dup.lua"), Some(bare));
    assert_eq!(
        archive.read_entry("second/dup.lua"),
        Some(&b"-- second"[..])
    );
    assert_eq!(archive.read_entry("first/dup.lua"), Some(&b"-- first"[..]));
    assert_eq!(
        archive.read_entry_exact("second/dup.lua"),
        Some(&b"-- second"[..])
    );
    // `read_entry("dup.lua")` deliberately gets NO name assertion against the
    // oracle: two stored entries share that filename, so the old scan's winner
    // came from `HashMap` iteration order and is not a value to compare against.
    // The rule above (first in archive order) is the deliberate, stable
    // replacement; the old lookup must still find SOMETHING, which
    // `assert_matches_old` checks for presence.
    assert_matches_old(&archive, "second/dup.lua");
}

#[test]
fn read_entry_fallback_scan_survives_an_archive_with_no_index() {
    // A clone whose index was cleared stands in for an archive assembled by a
    // path other than `from_reader`. The retained scan must still answer, and
    // must agree with the indexed answer.
    let manifest = br#"{"id": "scan", "name": "Scan", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("scripts/helper.lua", b"-- helper"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "scan.kasirpkg").unwrap();
    let mut unindexed = archive.clone();
    unindexed.filename_index.clear();

    for query in [
        "helper.lua",
        "scripts/helper.lua",
        "manifest.json",
        "nope.lua",
    ] {
        assert_eq!(
            unindexed.read_entry(query),
            archive.read_entry(query),
            "query {query:?}"
        );
    }
    assert_eq!(unindexed.read_entry("helper.lua"), Some(&b"-- helper"[..]));
    assert_eq!(unindexed.read_entry("nope.lua"), None);
}

#[test]
fn extract_scripts_and_migrations_is_unchanged_by_the_index() {
    let manifest = br#"{"id": "ext", "name": "Ext", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("scripts/a.lua", b"-- a"),
        ("scripts/nested/b.lua", b"-- b"),
        ("migrations/001_init.sql", b"CREATE TABLE a (id);"),
        ("migrations/nested/002_more.sql", b"CREATE TABLE b (id);"),
        ("readme.txt", b"ignored"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "ext.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    archive.extract_scripts_and_migrations(dest.path()).unwrap();

    // Flattened to the filename, as before — every script and migration lands.
    for (dir, name, body) in [
        ("scripts", "a.lua", &b"-- a"[..]),
        ("scripts", "b.lua", &b"-- b"[..]),
        ("migrations", "001_init.sql", &b"CREATE TABLE a (id);"[..]),
        ("migrations", "002_more.sql", &b"CREATE TABLE b (id);"[..]),
    ] {
        let written = std::fs::read(dest.path().join(dir).join(name))
            .unwrap_or_else(|e| panic!("{dir}/{name} not written: {e}"));
        assert_eq!(written, body, "{dir}/{name}");
    }
    // Other files are still not extracted.
    assert!(!dest.path().join("scripts/readme.txt").exists());
    assert!(!dest.path().join("manifest.json").exists());
}

#[test]
fn duplicate_filename_first_entry_wins_deterministically() {
    // Documented O-M52 rule: among entries sharing a filename, the FIRST in
    // archive read order answers read_entry. With many duplicates a
    // HashMap-order scan would almost never pick the first.
    let mut files: Vec<(String, Vec<u8>)> = vec![(
        "manifest.json".to_string(),
        br#"{"id":"dup","name":"Dup","version":"1.0.0"}"#.to_vec(),
    )];
    for i in 0..20 {
        files.push((
            format!("dir{i:02}/shared.lua"),
            format!("-- {i}").into_bytes(),
        ));
    }
    let bytes = build_kasirpkg_owned(&files);
    let archive = KasirpkArchive::from_bytes(&bytes, "dup.kasirpkg").unwrap();
    assert_eq!(
        archive.read_entry("shared.lua"),
        Some(b"-- 0".as_slice()),
        "first duplicate in read order must win"
    );
    // Exact paths still resolve to their own bytes.
    assert_eq!(
        archive.read_entry_exact("dir07/shared.lua"),
        Some(b"-- 7".as_slice())
    );
    assert_eq!(archive.entries().len(), 21);
    assert_eq!(archive.entries()[1].0, "dir00/shared.lua");
}

#[test]
fn directory_entries_are_skipped_and_extract_creates_parents() {
    let bytes = build_kasirpkg(&[
        (
            "manifest.json",
            br#"{"id":"d","name":"D","version":"1.0.0"}"#,
        ),
        ("scripts/", b""),
        ("scripts/deep/nested.lua", b"-- nested"),
        ("migrations/001.sql", b"CREATE TABLE t (id INTEGER);"),
        ("notes.txt", b"hello"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "dirs.kasirpkg").unwrap();
    assert_eq!(archive.len(), 4, "directory entry must not be stored");
    assert!(archive.has_scripts());
    assert!(archive.has_migrations());

    let dest = kasirmu_test_support::tempdir();
    archive.extract_to(dest.path()).unwrap();
    assert_eq!(
        std::fs::read(dest.path().join("scripts/deep/nested.lua")).unwrap(),
        b"-- nested"
    );
    assert_eq!(
        std::fs::read(dest.path().join("notes.txt")).unwrap(),
        b"hello"
    );

    let dest2 = kasirmu_test_support::tempdir();
    archive
        .extract_scripts_and_migrations(dest2.path())
        .unwrap();
    assert!(dest2.path().join("scripts/nested.lua").exists());
    assert!(dest2.path().join("migrations/001.sql").exists());
    assert!(
        !dest2.path().join("scripts/notes.txt").exists(),
        "other files are not extracted by the scripts/migrations door"
    );
}

/// Parser bound: entry components Windows would silently rewrite or treat
/// as devices/ADS refuse — trailing dot/space, any colon, reserved names.
#[test]
fn sanitise_entry_name_rejects_windows_rewritten_components() {
    for name in [
        "scripts/a.lua.",
        "scripts/a.lua ",
        "dir./a.lua",
        "dir /a.lua",
        "a.lua:ads",
        "scripts/CON",
        "scripts/con.lua",
        "NUL.txt",
        "aux/a.lua",
        "com1.lua",
        "LPT9",
        "CONIN$.lua",
        "conout$",
        "COM0.lua",
        "sub/LPT0.txt",
    ] {
        assert!(
            sanitise_entry_name(name).is_err(),
            "{name:?} must be rejected"
        );
    }
    // Lookalikes that are ordinary names stay accepted.
    for name in [
        "console.lua",
        "com10.lua",
        "conin.lua",
        "lpt10.lua",
        "a.b.lua",
        ".hidden.lua",
    ] {
        assert!(sanitise_entry_name(name).is_ok(), "{name:?} must pass");
    }
}

/// Parser bound: directory entries are skipped, but their names are
/// sanitised first — a traversal/absolute/reserved directory must
/// refuse exactly like the file form.
#[test]
fn directory_entry_names_are_sanitised_before_skipping() {
    let manifest = br#"{"id":"d","name":"D","version":"1.0.0"}"#;
    for dir in ["../", "/etc/", "CON/", "a//", "scripts/../"] {
        let bytes = build_kasirpkg(&[
            ("manifest.json", manifest),
            (dir, b""),
            ("main.lua", b"-- main"),
        ]);
        assert!(
            KasirpkArchive::from_bytes(&bytes, "dirs.kasirpkg").is_err(),
            "directory entry {dir:?} must refuse"
        );
    }
    // Ordinary directory entries still skip cleanly.
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("scripts/", b""),
        ("scripts/main.lua", b"-- main"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "dirs.kasirpkg").unwrap();
    assert_eq!(archive.len(), 2, "directory entry must not be stored");
}

/// Patch the central-directory external attributes of the named
/// entry to a unix mode (creator system 3), the shape a crafted
/// archive carries. The zip writer strips file-type bits, so a
/// symlink/fifo entry can only be built by patching bytes.
fn patch_entry_unix_mode(bytes: &mut [u8], entry_name: &str, mode: u32) {
    let mut pos = 0;
    while pos + 46 <= bytes.len() {
        if &bytes[pos..pos + 4] == b"PK\x01\x02" {
            let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
            let name = &bytes[pos + 46..pos + 46 + name_len];
            if name == entry_name.as_bytes() {
                bytes[pos + 5] = 3; // version made by: unix
                bytes[pos + 38..pos + 42].copy_from_slice(&(mode << 16).to_le_bytes());
                return;
            }
        }
        pos += 1;
    }
    panic!("central directory entry {entry_name:?} not found");
}

/// Parser bound: an entry declaring a non-regular unix file type
/// (symlink, fifo) refuses, even though this extractor writes
/// regular files — a mode-honouring consumer would create the link
/// and let a later entry write through it.
#[test]
fn non_regular_unix_file_type_entries_are_rejected() {
    let manifest = br#"{"id":"m","name":"M","version":"1.0.0"}"#;
    for mode in [0o120777, 0o010644, 0o020644, 0o060644, 0o140777] {
        let mut bytes =
            build_kasirpkg(&[("manifest.json", manifest), ("link.lua", b"/etc/passwd")]);
        patch_entry_unix_mode(&mut bytes, "link.lua", mode);
        let err = KasirpkArchive::from_bytes(&bytes, "mode.kasirpkg")
            .expect_err("non-regular entry must refuse")
            .to_string();
        assert!(
            err.contains("non-regular"),
            "mode {mode:o} refusal must name the file type, got: {err}"
        );
    }
    // Regular-file and permission-only modes stay legal.
    for mode in [0o100644, 0o644] {
        let mut bytes = build_kasirpkg(&[("manifest.json", manifest), ("main.lua", b"-- main")]);
        patch_entry_unix_mode(&mut bytes, "main.lua", mode);
        assert!(
            KasirpkArchive::from_bytes(&bytes, "mode.kasirpkg").is_ok(),
            "mode {mode:o} must stay legal"
        );
    }
}

/// Parser bound: the compression-ratio cap is exact — an entry at
/// 100.x is over a 100x cap even though integer division floors it
/// to 100. Payload search: zeros plus incompressible noise, deflated,
/// tuned by the archive's own recorded sizes into the window.
#[test]
fn compression_ratio_cap_is_exact_not_integer_division() {
    let manifest = br#"{"id":"r","name":"R","version":"1.0.0"}"#;
    let mut seed = 0x2026_1229u64;
    let noise: Vec<u8> = (0..1000)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect();
    let build = |zeros: usize| -> Vec<u8> {
        let mut payload = vec![0u8; zeros];
        payload.extend_from_slice(&noise);
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut buf);
        let stored = zip::write::FileOptions::default();
        zip.start_file::<&str, ()>("manifest.json", stored).unwrap();
        zip.write_all(manifest).unwrap();
        let deflated = stored.compression_method(zip::CompressionMethod::Deflated);
        zip.start_file::<&str, ()>("big.lua", deflated).unwrap();
        zip.write_all(&payload).unwrap();
        zip.finish().unwrap();
        buf.into_inner()
    };
    let ratio = |bytes: &[u8]| -> f64 {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let file = archive.by_name("big.lua").unwrap();
        file.size() as f64 / file.compressed_size() as f64
    };

    let mut over = None;
    let mut under = None;
    for zeros in (90_000..140_000).step_by(250) {
        let bytes = build(zeros);
        let r = ratio(&bytes);
        if (100.1..100.9).contains(&r) && over.is_none() {
            over = Some((bytes, r));
        } else if (98.5..99.9).contains(&r) && under.is_none() {
            under = Some((bytes, r));
        }
        if over.is_some() && under.is_some() {
            break;
        }
    }
    let (bytes, r) = over.expect("a 100.x ratio payload must be constructible");
    let err = KasirpkArchive::from_bytes(&bytes, "ratio.kasirpkg")
        .expect_err("ratio just over 100x must refuse")
        .to_string();
    assert!(
        err.contains("ratio"),
        "refusal at ratio {r:.2} must name the ratio cap, got: {err}"
    );
    let (bytes, r) = under.expect("a 99.x ratio payload must be constructible");
    assert!(
        KasirpkArchive::from_bytes(&bytes, "ratio.kasirpkg").is_ok(),
        "ratio {r:.2} under the cap must open"
    );
}

/// Parser bound: open() refuses an archive file past the size cap from its
/// metadata, before ZipArchive parses a central directory out of it.
#[test]
fn open_refuses_a_sparse_oversize_archive_from_metadata() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("huge.kasirpkg");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(128 * 1024 * 1024 + 1).unwrap();
    drop(file);
    let err = KasirpkArchive::open(&path)
        .expect_err("oversize archive must refuse")
        .to_string();
    assert!(
        err.contains("exceeds the maximum archive size"),
        "got: {err}"
    );
}

#[test]
fn archive_entry_over_uncompressed_cap_is_rejected_before_ratio_check() {
    // PLG-06: the per-entry uncompressed cap is its own boundary,
    // distinct from the compressed cap and the ratio check. All-zero
    // payload compresses to almost nothing, so only the uncompressed
    // size can refuse this entry — and the refusal must name that
    // limit, not the zip-bomb ratio it would also trip.
    let manifest = br#"{"id": "big", "name": "Big", "version": "1.0.0"}"#;
    let files = vec![
        ("manifest.json".to_string(), manifest.to_vec()),
        (
            "huge.lua".to_string(),
            vec![0u8; (MAX_ENTRY_UNCOMPRESSED_SIZE + 1) as usize],
        ),
    ];
    let bytes = build_kasirpkg_owned(&files);
    let err = KasirpkArchive::from_bytes(&bytes, "big.kasirpkg")
        .expect_err("entry over the uncompressed cap must refuse")
        .to_string();
    assert!(
        err.contains("huge.lua") && err.contains("maximum uncompressed size"),
        "refusal must name the entry and the uncompressed cap, got: {err}"
    );
}

#[test]
fn archive_total_uncompressed_over_cap_is_rejected() {
    // PLG-06 aggregate boundary: every entry individually satisfies
    // the compressed, uncompressed, and ratio caps, but together
    // they exceed the total uncompressed budget — the archive must
    // still refuse rather than buffering the full expansion.
    // Payload: 32 KiB chunks of 512 pseudo-random bytes followed by
    // zeros, so each entry deflates to roughly 1/64 of its size
    // (ratio under the 100 cap, compressed far under 8 MiB) while
    // five 13 MiB entries total 65 MiB > 64 MiB.
    let mut entry: Vec<u8> = Vec::with_capacity(13 * 1024 * 1024);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    while entry.len() < 13 * 1024 * 1024 {
        for _ in 0..64 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            entry.extend_from_slice(&seed.to_le_bytes());
        }
        entry.resize(entry.len() + (32 * 1024 - 512), 0);
    }
    entry.truncate(13 * 1024 * 1024);
    let manifest = br#"{"id": "total", "name": "Total", "version": "1.0.0"}"#;
    let mut files: Vec<(String, Vec<u8>)> = vec![("manifest.json".to_string(), manifest.to_vec())];
    for i in 0..5 {
        files.push((format!("part{i}.lua"), entry.clone()));
    }
    let bytes = build_kasirpkg_owned(&files);
    let err = KasirpkArchive::from_bytes(&bytes, "total.kasirpkg")
        .expect_err("archive over the total uncompressed cap must refuse")
        .to_string();
    assert!(
        err.contains("total uncompressed size"),
        "refusal must name the aggregate cap, got: {err}"
    );
}

#[test]
fn from_bytes_over_archive_cap_is_refused_before_parsing() {
    // The in-memory door (network source) must enforce the same
    // whole-archive cap as `open`, and before any zip parsing: the
    // payload here is not a zip at all, so a parse-first
    // implementation would report a zip error instead of the cap.
    // One byte over MAX_ARCHIVE_BYTES is the smallest refusal.
    let bytes = vec![0u8; (MAX_ARCHIVE_BYTES + 1) as usize];
    let err = KasirpkArchive::from_bytes(&bytes, "huge.kasirpkg")
        .expect_err("archive over the whole-archive cap must refuse")
        .to_string();
    assert!(
        err.contains("maximum archive size") && err.contains("rejected before parsing"),
        "refusal must name the archive cap, got: {err}"
    );
}

#[cfg(unix)]
#[test]
fn extract_to_refuses_to_write_through_preexisting_symlinks() {
    // PLG-01 containment is checked on the lexical target path, but
    // the destination may already contain symlinks (a prior install,
    // a planted link): writing `link/evil.lua` where `link` points
    // outside dest, or `evil.lua` where that name is itself a symlink
    // to an outside file, must refuse instead of following the link
    // and writing outside the destination.
    let manifest = br#"{"id": "linked", "name": "Linked", "version": "1.0.0"}"#;

    // Directory symlink inside dest pointing outside.
    let outside = kasirmu_test_support::tempdir();
    let dest = kasirmu_test_support::tempdir();
    std::os::unix::fs::symlink(outside.path(), dest.path().join("link")).unwrap();
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("link/evil.lua", b"-- escaped"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "linked.kasirpkg").unwrap();
    let result = archive.extract_to(dest.path());
    assert!(
        result.is_err(),
        "extract through a directory symlink escaping dest must refuse"
    );
    assert!(
        !outside.path().join("evil.lua").exists(),
        "no bytes may land outside the destination"
    );

    // File symlink inside dest pointing at an outside file.
    let outside_file = outside.path().join("victim.lua");
    std::fs::write(&outside_file, "-- original").unwrap();
    let dest2 = kasirmu_test_support::tempdir();
    std::os::unix::fs::symlink(&outside_file, dest2.path().join("evil.lua")).unwrap();
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("evil.lua", b"-- overwritten")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "linked.kasirpkg").unwrap();
    let result = archive.extract_to(dest2.path());
    assert!(
        result.is_err(),
        "extract onto a file symlink escaping dest must refuse"
    );
    assert_eq!(
        std::fs::read(&outside_file).unwrap(),
        b"-- original",
        "the outside file must be untouched"
    );
}

#[test]
fn extract_scripts_and_migrations_flattens_nested_entry_paths() {
    // Entries may live in subdirectories inside the archive; the
    // scripts/migrations door flattens them into dest/scripts and
    // dest/migrations by filename (the entry name stored at parse
    // time is the last component).
    let manifest = br#"{"id": "nested", "name": "Nested", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("hooks/on_sale.lua", b"-- nested script"),
        ("db/001_create.sql", b"CREATE TABLE t (id);"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "nested.kasirpkg").unwrap();
    let dest = kasirmu_test_support::tempdir();
    archive
        .extract_scripts_and_migrations(dest.path())
        .expect("nested script/migration entries must extract");
    assert_eq!(
        std::fs::read(dest.path().join("scripts/on_sale.lua")).unwrap(),
        b"-- nested script"
    );
    assert_eq!(
        std::fs::read(dest.path().join("migrations/001_create.sql")).unwrap(),
        b"CREATE TABLE t (id);"
    );
}

#[cfg(unix)]
#[test]
fn extract_scripts_and_migrations_refuses_symlinked_output_dir() {
    // Same PLG-01 boundary as extract_to: a pre-existing dest/scripts
    // symlink pointing outside dest must not receive the extracted
    // bytes.
    let manifest = br#"{"id": "linked", "name": "Linked", "version": "1.0.0"}"#;
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("a.lua", b"-- escaped")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "linked.kasirpkg").unwrap();
    let outside = kasirmu_test_support::tempdir();
    let dest = kasirmu_test_support::tempdir();
    std::os::unix::fs::symlink(outside.path(), dest.path().join("scripts")).unwrap();
    let result = archive.extract_scripts_and_migrations(dest.path());
    assert!(
        result.is_err(),
        "extract through a symlinked scripts dir must refuse"
    );
    assert!(
        !outside.path().join("a.lua").exists(),
        "no bytes may land outside the destination"
    );
}

#[test]
fn archive_entry_with_lying_size_header_is_rejected_on_actual_stream() {
    // PLG-06 defense in depth: the header caps are checked before
    // buffering, but a crafted archive can declare a small
    // uncompressed size in both headers while the deflate stream
    // actually expands past the per-entry cap. The bounded read
    // (`take(MAX + 1)`) plus the post-read length check must refuse
    // it naming the cap — trusting the header would buffer the full
    // expansion the caps exist to prevent.
    let manifest = br#"{"id": "liar", "name": "Liar", "version": "1.0.0"}"#;
    let actual = (MAX_ENTRY_UNCOMPRESSED_SIZE + 1) as usize;
    let files = vec![
        ("manifest.json".to_string(), manifest.to_vec()),
        ("huge.lua".to_string(), vec![0u8; actual]),
    ];
    let mut bytes = build_kasirpkg_owned(&files);

    // Patch every header copy of the true uncompressed size (local
    // header + central directory) down to a plausible small value.
    let true_size = (actual as u32).to_le_bytes();
    let lied_size = 1024u32.to_le_bytes();
    let mut patched = 0;
    for window in bytes.windows(4) {
        if window == true_size {
            patched += 1;
        }
    }
    assert_eq!(patched, 2, "expected local + central size fields only");
    for i in 0..bytes.len() - 3 {
        if bytes[i..i + 4] == true_size {
            bytes[i..i + 4].copy_from_slice(&lied_size);
        }
    }

    let err = KasirpkArchive::from_bytes(&bytes, "liar.kasirpkg")
        .expect_err("entry expanding past the cap must refuse despite its header")
        .to_string();
    assert!(
        err.contains("huge.lua") && err.contains("maximum uncompressed size"),
        "refusal must name the entry and the uncompressed cap, got: {err}"
    );
}

#[test]
fn archive_with_ambiguous_entry_identity_is_rejected() {
    // A zip central directory may repeat a name. Accepting that leaves
    // the archive ambiguous: `entries`/`scripts()` list both copies,
    // `entry_contents` keeps only the last, and a second manifest
    // makes `manifest()` answer with the last copy
    // while `read_entry("manifest.json")` can answer with the first —
    // a validator and an extractor would read different plugins.
    // The parser must refuse ambiguous identity instead of picking
    // different winners per door.
    //
    // Exact central-directory duplicates are collapsed last-wins by
    // the zip reader before this parser sees them (every door agrees
    // on the survivor); the cases below are the ambiguities that do
    // reach this parser with both copies visible.
    let benign = br#"{"id":"benign","name":"Benign","version":"1.0.0"}"#;
    let other = br#"{"id":"other","name":"Other","version":"9.9.9"}"#;

    let backslash_dup = build_kasirpkg(&[
        ("manifest.json", benign),
        ("scripts/a.lua", b"-- first"),
        ("scripts\\a.lua", b"-- second"),
    ]);

    let nested_manifest =
        build_kasirpkg(&[("manifest.json", benign), ("sub/manifest.json", other)]);

    for (label, bytes) in [
        ("backslash-normalised duplicate", backslash_dup),
        ("second nested manifest", nested_manifest),
    ] {
        let err = KasirpkArchive::from_bytes(&bytes, "ambiguous.kasirpkg")
            .expect_err("ambiguous archive must refuse")
            .to_string();
        assert!(
            err.contains("duplicate") || err.contains("manifest"),
            "{label}: refusal must name the ambiguity, got: {err}"
        );
    }
}

#[test]
fn archive_with_case_folded_entry_identity_is_rejected() {
    // Entry identity in memory is byte-exact, but extraction targets
    // case-insensitive filesystems (default APFS/NTFS): two entries
    // whose paths differ only by case are distinct keys here yet the
    // same file on disk, where `extract_to` iterates a HashMap — so
    // which copy survives extraction is run-dependent while
    // `manifest()`/`read_entry` keep answering with their own copy.
    // A validator and an installer would read different plugins.
    // The same applies to a manifest lookalike basename: manifest
    // identity in this parser is basename-based (a nested
    // `manifest.json` counts), so `sub/Manifest.json` beside the real
    // manifest is a second manifest under case-folded identity.
    let benign = br#"{"id":"benign","name":"Benign","version":"1.0.0"}"#;
    let other = br#"{"id":"other","name":"Other","version":"9.9.9"}"#;

    let cases: [(&str, Vec<u8>); 4] = [
        (
            "case-variant manifest beside manifest",
            build_kasirpkg(&[("manifest.json", benign), ("Manifest.json", other)]),
        ),
        (
            "case-variant script path",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("scripts/A.lua", b"-- first"),
                ("scripts/a.lua", b"-- second"),
            ]),
        ),
        (
            "case-variant directory, same script",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("Scripts/a.lua", b"-- first"),
                ("scripts/a.lua", b"-- second"),
            ]),
        ),
        (
            "nested manifest lookalike",
            build_kasirpkg(&[("manifest.json", benign), ("sub/Manifest.json", other)]),
        ),
    ];

    for (label, bytes) in cases {
        let err = KasirpkArchive::from_bytes(&bytes, "case-fold.kasirpkg")
            .expect_err("case-folded ambiguous archive must refuse")
            .to_string();
        assert!(
            err.contains("duplicate") || err.contains("manifest"),
            "{label}: refusal must name the ambiguity, got: {err}"
        );
    }

    // Positive controls: case differences that collide nowhere stay
    // legal — distinct files under a case-merged directory, and
    // same-folded basenames of non-flattened files in distinct dirs.
    let merged_dirs = build_kasirpkg(&[
        ("manifest.json", benign),
        ("Scripts/a.lua", b"-- a"),
        ("scripts/b.lua", b"-- b"),
        ("x/Config.yaml", b"one"),
        ("y/config.yaml", b"two"),
    ]);
    let archive = KasirpkArchive::from_bytes(&merged_dirs, "merged.kasirpkg")
        .expect("non-colliding case differences must stay legal");
    assert_eq!(archive.len(), 5);
}

#[test]
fn archive_with_case_folded_flattened_script_or_migration_is_rejected() {
    // `extract_scripts_and_migrations` flattens to the basename.
    // Exact duplicate basenames are the documented first-wins rule
    // (O-M52) and extract writes the same winning bytes twice, so
    // every door agrees. A case-variant pair (`a/Run.lua`,
    // `b/run.lua`) is different: `read_entry` resolves each name to
    // its own bytes, but both flatten to one file on a
    // case-insensitive filesystem, so the second write silently
    // overwrites the first while `scripts()` lists both.
    let benign = br#"{"id":"benign","name":"Benign","version":"1.0.0"}"#;

    let cases: [(&str, Vec<u8>); 2] = [
        (
            "case-variant flattened script",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("a/Run.lua", b"-- first"),
                ("b/run.lua", b"-- second"),
            ]),
        ),
        (
            "case-variant flattened migration",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("a/001_Init.sql", b"CREATE TABLE a (id);"),
                ("b/001_init.sql", b"CREATE TABLE b (id);"),
            ]),
        ),
    ];

    for (label, bytes) in cases {
        let err = KasirpkArchive::from_bytes(&bytes, "flatten-case.kasirpkg")
            .expect_err("case-folded flattened archive must refuse")
            .to_string();
        assert!(
            err.contains("duplicate"),
            "{label}: refusal must name the duplication, got: {err}"
        );
    }

    // The exact-duplicate basename rule is untouched: still accepted,
    // first entry in archive order still answers the bare name.
    let exact_dup = build_kasirpkg(&[
        ("manifest.json", benign),
        ("a/run.lua", b"-- first"),
        ("b/run.lua", b"-- second"),
    ]);
    let archive = KasirpkArchive::from_bytes(&exact_dup, "exact-dup.kasirpkg")
        .expect("exact duplicate basename keeps the first-wins rule");
    assert_eq!(archive.read_entry("run.lua"), Some(&b"-- first"[..]));
}

#[test]
fn archive_with_decomposed_entry_identity_is_rejected() {
    // Twin of the case-folding hole, one layer down: entry identity
    // in memory is byte-exact, but APFS lookup is normalisation-
    // insensitive, so a precomposed (NFC) `caf\u{e9}.lua` and its
    // decomposed (NFD) twin `cafe\u{301}.lua` are distinct keys here
    // yet one file on disk. `extract_to` iterates a HashMap, so
    // which copy survives extraction is run-dependent while
    // `read_entry` answers each name with its own bytes — a
    // validator and an installer would read different scripts. The
    // same holds for a Hangul syllable beside its conjoining-jamo
    // decomposition. Entry names must therefore arrive in composed
    // form: a combining-mark (or jamo) sequence is refused outright,
    // so no decomposed twin can exist beside a composed entry.
    let benign = br#"{"id":"benign","name":"Benign","version":"1.0.0"}"#;

    let cases: [(&str, Vec<u8>); 4] = [
        (
            "NFC script beside its NFD twin",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("scripts/caf\u{e9}.lua", b"-- composed"),
                ("scripts/cafe\u{301}.lua", b"-- decomposed"),
            ]),
        ),
        (
            "NFD flattened script beside NFC basename",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("a/caf\u{e9}.lua", b"-- composed"),
                ("b/cafe\u{301}.lua", b"-- decomposed"),
            ]),
        ),
        (
            "Hangul syllable beside jamo decomposition",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("scripts/\u{ac00}.lua", b"-- syllable"),
                ("scripts/\u{1100}\u{1161}.lua", b"-- jamo"),
            ]),
        ),
        (
            "decomposed entry with no twin",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("scripts/cafe\u{301}.lua", b"-- decomposed"),
            ]),
        ),
    ];

    for (label, bytes) in cases {
        let err = KasirpkArchive::from_bytes(&bytes, "decomposed.kasirpkg")
            .expect_err("decomposed entry identity must refuse")
            .to_string();
        assert!(
            err.contains("decomposed") || err.contains("combining"),
            "{label}: refusal must name the decomposed form, got: {err}"
        );
    }

    // Positive controls: composed names stay legal, an accented name
    // beside its unaccented neighbour is a distinct file on every
    // filesystem, and a Hangul syllable name is composed form.
    let composed = build_kasirpkg(&[
        ("manifest.json", benign),
        ("scripts/caf\u{e9}.lua", b"-- composed"),
        ("scripts/cafe.lua", b"-- plain"),
        ("scripts/\u{ac00}.lua", b"-- syllable"),
    ]);
    let archive = KasirpkArchive::from_bytes(&composed, "composed.kasirpkg")
        .expect("composed entry names must stay legal");
    assert_eq!(archive.len(), 4);
}

#[test]
fn archive_with_file_directory_ancestor_collision_is_rejected() {
    // An entry that is also a directory ancestor of another entry
    // (`scripts` beside `scripts/a.lua`) cannot be extracted: one
    // path must be a regular file and a directory at once.
    // `extract_to` iterates a HashMap, so which write lands first —
    // and therefore how much of the plugin is left half-extracted
    // when the second write fails — is run-dependent, while
    // `extract_scripts_and_migrations` (flattening) succeeds. The
    // doors disagree, so the parser refuses the collision, under
    // case folding too (`Scripts` beside `scripts/a.lua` is the
    // same collision on a case-insensitive filesystem).
    let benign = br#"{"id":"benign","name":"Benign","version":"1.0.0"}"#;

    let cases: [(&str, Vec<u8>); 4] = [
        (
            "file before its descendant",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("scripts", b"not a directory"),
                ("scripts/a.lua", b"-- a"),
            ]),
        ),
        (
            "descendant before its file ancestor",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("scripts/a.lua", b"-- a"),
                ("scripts", b"not a directory"),
            ]),
        ),
        (
            "case-folded ancestor",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("Scripts", b"not a directory"),
                ("scripts/a.lua", b"-- a"),
            ]),
        ),
        (
            "deep ancestor",
            build_kasirpkg(&[
                ("manifest.json", benign),
                ("a/b/c.lua", b"-- c"),
                ("a/b", b"not a directory"),
            ]),
        ),
    ];

    for (label, bytes) in cases {
        let err = KasirpkArchive::from_bytes(&bytes, "ancestor.kasirpkg")
            .expect_err("file/directory ancestor collision must refuse")
            .to_string();
        assert!(
            err.contains("ancestor"),
            "{label}: refusal must name the ancestor collision, got: {err}"
        );
    }

    // Positive controls: siblings under one directory, and a file
    // whose name merely shares a string prefix with a directory
    // (`scripts.lua` is not an ancestor of `scripts/a.lua`).
    let siblings = build_kasirpkg(&[
        ("manifest.json", benign),
        ("scripts.lua", b"-- top"),
        ("scripts/a.lua", b"-- a"),
        ("scripts/b.lua", b"-- b"),
        ("scripts2/c.lua", b"-- c"),
    ]);
    let archive = KasirpkArchive::from_bytes(&siblings, "siblings.kasirpkg")
        .expect("sibling entries must stay legal");
    assert_eq!(archive.len(), 5);
}

#[test]
fn archive_with_duplicate_manifest_keys_is_rejected() {
    // serde_json::Value keeps only the LAST copy of a repeated object
    // key, so a manifest carrying two "id" (or nested permission)
    // fields validates as one plugin here while a reviewer, signer,
    // or first-wins JSON reader sees another. Ambiguous identity is
    // refused for entries; the manifest body must not reopen it.
    let cases: [(&str, &[u8]); 3] = [
        (
            "duplicate top-level id",
            br#"{"id":"benign","name":"Benign","version":"1.0.0","id":"other"}"#,
        ),
        (
            "duplicate nested key",
            br#"{"id":"benign","name":"Benign","version":"1.0.0","permissions":{"db":false,"db":true}}"#,
        ),
        (
            "duplicate key inside array element",
            br#"{"id":"benign","name":"Benign","version":"1.0.0","hooks":[{"name":"a","name":"b"}]}"#,
        ),
    ];
    for (label, manifest) in cases {
        let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
        let err = KasirpkArchive::from_bytes(&bytes, "dup-key.kasirpkg")
            .expect_err("duplicate manifest key must refuse")
            .to_string();
        assert!(
            err.contains("duplicate") && err.contains("manifest.json"),
            "{label}: refusal must name the duplicate manifest key, got: {err}"
        );
    }

    // Positive control: the same key name in DIFFERENT objects is
    // ordinary JSON and stays legal.
    let ok = br#"{"id":"benign","name":"Benign","version":"1.0.0","a":{"id":1},"b":{"id":2}}"#;
    let bytes = build_kasirpkg(&[("manifest.json", ok)]);
    let archive = KasirpkArchive::from_bytes(&bytes, "ok.kasirpkg")
        .expect("same key in different objects must stay legal");
    assert_eq!(
        archive
            .manifest()
            .and_then(|m| m.get("id"))
            .and_then(|v| v.as_str()),
        Some("benign")
    );
}

#[test]
fn archive_with_non_object_or_identityless_manifest_is_rejected() {
    // The archive door claims the manifest validates against the
    // module manifest schema (id/name/version required strings), but
    // any JSON value used to open cleanly: a future installer or
    // reviewer extracting identity from `null`, `[]`, or a numeric
    // `id` would default/coerce differently per reader, so the
    // validated plugin and the installed plugin need not agree.
    let cases: [(&str, &[u8]); 12] = [
        ("null manifest", b"null"),
        (
            "array manifest",
            b"[{\"id\":\"x\",\"name\":\"X\",\"version\":\"1.0.0\"}]",
        ),
        ("string manifest", br#""x""#),
        ("number manifest", b"42"),
        ("bool manifest", b"true"),
        ("empty object", b"{}"),
        ("missing version", br#"{"id":"x","name":"X"}"#),
        ("numeric id", br#"{"id":42,"name":"X","version":"1.0.0"}"#),
        ("null name", br#"{"id":"x","name":null,"version":"1.0.0"}"#),
        (
            "object version",
            br#"{"id":"x","name":"X","version":{"major":1}}"#,
        ),
        ("blank id", br#"{"id":"  ","name":"X","version":"1.0.0"}"#),
        ("empty version", br#"{"id":"x","name":"X","version":""}"#),
    ];
    for (label, manifest) in cases {
        let bytes = build_kasirpkg(&[("manifest.json", manifest)]);
        let err = KasirpkArchive::from_bytes(&bytes, "shape.kasirpkg")
            .expect_err("identityless manifest must refuse")
            .to_string();
        assert!(
            err.contains("manifest.json"),
            "{label}: refusal must name manifest.json, got: {err}"
        );
    }

    // Positive control: identity fields plus extra sections stay
    // legal — this door pins identity shape, not the full schema.
    let ok = br#"{"id":"x","name":"X","version":"1.0.0","hooks":[{"name":"a"}]}"#;
    let bytes = build_kasirpkg(&[("manifest.json", ok)]);
    let archive = KasirpkArchive::from_bytes(&bytes, "ok.kasirpkg")
        .expect("manifest with identity and extra sections must stay legal");
    assert_eq!(
        archive
            .manifest()
            .and_then(|m| m.get("id"))
            .and_then(|v| v.as_str()),
        Some("x")
    );
}

#[test]
fn archive_manifest_trailing_garbage_bom_deep_nesting_and_escaped_duplicate_refuse() {
    // Parser-shape pins beside the identity-shape refusal: a second
    // JSON document, a BOM, nesting past serde_json's recursion
    // bound, and a duplicate key spelled with a unicode escape
    // (which decodes to the same key) must all refuse, never parse
    // as a truncated or first/last-wins manifest.
    let deep = format!(
        "{{\"id\":\"x\",\"name\":\"X\",\"version\":\"1.0.0\",\"deep\":{}1{}}}",
        "[".repeat(200),
        "]".repeat(200)
    );
    let cases: Vec<(&str, Vec<u8>)> = vec![
        (
            "trailing garbage",
            br#"{"id":"x","name":"X","version":"1.0.0"} garbage"#.to_vec(),
        ),
        (
            "trailing second document",
            br#"{"id":"x","name":"X","version":"1.0.0"}{"id":"y"}"#.to_vec(),
        ),
        (
            "bom",
            b"\xef\xbb\xbf{\"id\":\"x\",\"name\":\"X\",\"version\":\"1.0.0\"}".to_vec(),
        ),
        ("deeply nested", deep.into_bytes()),
        (
            "escaped duplicate id",
            br#"{"id":"x","name":"X","version":"1.0.0","\u0069d":"y"}"#.to_vec(),
        ),
    ];
    for (label, manifest) in cases {
        let bytes = build_kasirpkg(&[("manifest.json", &manifest)]);
        let err = KasirpkArchive::from_bytes(&bytes, "shape.kasirpkg")
            .expect_err("malformed manifest shape must refuse")
            .to_string();
        assert!(
            err.contains("manifest.json"),
            "{label}: refusal must name manifest.json, got: {err}"
        );
    }
}

/// Parser bound: entry names carrying characters Windows cannot create
/// (`< > " | ? *`), control characters (C0/DEL/C1 — newline and ESC in a
/// name are log/terminal injection when the name is printed), or bidi
/// formatting overrides (which make the displayed name differ from the
/// stored identity) refuse at parse time, like the trailing-dot/colon/
/// reserved-name set above. Otherwise the archive validates on one
/// platform and `extract_to` fails part-way on Windows, leaving a
/// run-dependent half-extracted plugin, or a script's displayed name
/// spoofs another file.
#[test]
fn sanitise_entry_name_rejects_windows_illegal_control_and_bidi_characters() {
    for name in [
        "scripts/a<b.lua",
        "scripts/a>b.lua",
        "scripts/a\"b.lua",
        "scripts/a|b.lua",
        "scripts/a?b.lua",
        "scripts/a*b.lua",
        "scripts/a\u{0}b.lua",
        "scripts/a\u{1b}[31mb.lua",
        "scripts/a\nb.lua",
        "scripts/a\rb.lua",
        "scripts/a\tb.lua",
        "scripts/a\u{7f}b.lua",
        "scripts/a\u{85}b.lua",
        "scripts/a\u{202e}aul.lua",
        "scripts/\u{2066}a.lua",
        "dir\u{202a}/a.lua",
    ] {
        assert!(
            sanitise_entry_name(name).is_err(),
            "{name:?} must be rejected"
        );
    }
    // Ordinary punctuation and composed unicode stay legal.
    for name in [
        "scripts/a b.lua",
        "scripts/a+b.lua",
        "scripts/a(b).lua",
        "scripts/caf\u{e9}.lua",
        "scripts/\u{ac00}.lua",
    ] {
        assert!(sanitise_entry_name(name).is_ok(), "{name:?} must pass");
    }
}

/// Archive-level door for the same bound: a crafted archive whose
/// script entry carries a Windows-illegal or control character must
/// refuse as a whole, never open with the entry listed.
#[test]
fn archive_with_windows_illegal_or_control_entry_name_is_rejected() {
    let manifest = br#"{"id": "evil", "name": "Evil", "version": "1.0.0"}"#;
    for entry in ["scripts/a|b.lua", "scripts/a\u{1b}b.lua", "a?b.sql"] {
        let bytes = build_kasirpkg(&[("manifest.json", manifest), (entry, b"-- x")]);
        let err = KasirpkArchive::from_bytes(&bytes, "evil.kasirpkg")
            .expect_err("archive with illegal entry name must refuse")
            .to_string();
        assert!(
            err.contains("rejected"),
            "{entry:?}: refusal must say rejected, got: {err}"
        );
    }
}

/// Twin of the plugin sidecar/script FIFO refusal: an archive path
/// that is a FIFO reports size 0 from metadata, so a plain
/// `File::open` would block forever waiting for a writer instead of
/// refusing. A directory at the archive path must refuse the same
/// way, as an archive error naming the non-regular file.
#[cfg(unix)]
#[test]
fn open_refuses_fifo_and_directory_archive_paths() {
    let dir = kasirmu_test_support::tempdir();
    let fifo = dir.path().join("pipe.kasirpkg");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed: {status}");
    for path in [&fifo, dir.path()] {
        let err = KasirpkArchive::open(path)
            .expect_err("non-regular archive path must refuse")
            .to_string();
        assert!(
            err.contains("not a regular file"),
            "{path:?}: refusal must name the non-regular file, got: {err}"
        );
    }
}

/// Entry-count cap boundary (mutation pin): exactly
/// MAX_ARCHIVE_ENTRIES entries load, one more refuses. The over-cap
/// test above uses 514 entries, which cannot distinguish `>=` from
/// `>` in the parse loop — an off-by-one there would admit 513.
#[test]
fn archive_entry_count_cap_boundary() {
    let manifest = br#"{"id": "cap", "name": "Cap", "version": "1.0.0"}"#;
    let build = |scripts: usize| {
        let mut files: Vec<(String, Vec<u8>)> = vec![("manifest.json".into(), manifest.to_vec())];
        for i in 0..scripts {
            files.push((format!("f{i:04}.lua"), b"-- x".to_vec()));
        }
        build_kasirpkg_owned(&files)
    };
    let at_cap = build(MAX_ARCHIVE_ENTRIES - 1);
    let archive = KasirpkArchive::from_bytes(&at_cap, "cap.kasirpkg")
        .expect("archive at the entry-count cap must load");
    assert_eq!(archive.len(), MAX_ARCHIVE_ENTRIES);

    let over_cap = build(MAX_ARCHIVE_ENTRIES);
    let err = KasirpkArchive::from_bytes(&over_cap, "cap.kasirpkg")
        .expect_err("archive one entry over the cap must refuse");
    assert!(
        matches!(err, PluginError::Archive(_)),
        "refusal must be an archive error, got: {err}"
    );
}

/// Compressed-size cap boundary (mutation pin): a stored entry whose
/// compressed size is exactly MAX_ENTRY_COMPRESSED_SIZE loads, one
/// byte more refuses. Stored entries make compressed == uncompressed,
/// so neither the uncompressed cap nor the ratio cap can mask the
/// compressed check's boundary.
#[test]
fn archive_entry_compressed_size_cap_boundary() {
    let manifest = br#"{"id": "cap", "name": "Cap", "version": "1.0.0"}"#;
    let build = |payload_len: usize| {
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut buf);
        let stored =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file::<&str, ()>("manifest.json", stored).unwrap();
        zip.write_all(manifest).unwrap();
        zip.start_file::<&str, ()>("big.lua", stored).unwrap();
        zip.write_all(&vec![0u8; payload_len]).unwrap();
        zip.finish().unwrap();
        buf.into_inner()
    };
    let at_cap = build(MAX_ENTRY_COMPRESSED_SIZE as usize);
    let archive = KasirpkArchive::from_bytes(&at_cap, "cap.kasirpkg")
        .expect("entry at the compressed-size cap must load");
    assert_eq!(
        archive.read_entry("big.lua").map(<[u8]>::len),
        Some(MAX_ENTRY_COMPRESSED_SIZE as usize)
    );

    let over_cap = build(MAX_ENTRY_COMPRESSED_SIZE as usize + 1);
    let err = KasirpkArchive::from_bytes(&over_cap, "cap.kasirpkg")
        .expect_err("entry one byte over the compressed-size cap must refuse");
    assert!(
        matches!(err, PluginError::Archive(_)),
        "refusal must be an archive error, got: {err}"
    );
}

/// Total-uncompressed cap boundary (mutation pin): entries summing
/// to exactly MAX_TOTAL_UNCOMPRESSED_SIZE (manifest included) load.
/// The over-cap test above totals 65 MiB, which cannot distinguish
/// `>` from `>=` in the aggregate check. Payload pattern mirrors
/// that test: deflates to roughly 1/64, inside the ratio and
/// compressed caps, so only the aggregate boundary is exercised.
#[test]
fn archive_total_uncompressed_at_exact_cap_is_accepted() {
    fn patterned(size: usize, seed: &mut u64) -> Vec<u8> {
        let mut entry: Vec<u8> = Vec::with_capacity(size);
        while entry.len() < size {
            for _ in 0..64 {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 7;
                *seed ^= *seed << 17;
                entry.extend_from_slice(&seed.to_le_bytes());
            }
            entry.resize(entry.len() + (32 * 1024 - 512), 0);
        }
        entry.truncate(size);
        entry
    }
    let manifest = br#"{"id": "total", "name": "Total", "version": "1.0.0"}"#;
    let chunk = 13 * 1024 * 1024usize;
    let remainder = MAX_TOTAL_UNCOMPRESSED_SIZE as usize - 4 * chunk - manifest.len();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut files: Vec<(String, Vec<u8>)> = vec![("manifest.json".to_string(), manifest.to_vec())];
    for i in 0..4 {
        files.push((format!("part{i}.lua"), patterned(chunk, &mut seed)));
    }
    files.push(("part4.lua".to_string(), patterned(remainder, &mut seed)));
    let bytes = build_kasirpkg_owned(&files);
    let archive = KasirpkArchive::from_bytes(&bytes, "total.kasirpkg")
        .expect("archive at the total uncompressed cap must load");
    assert_eq!(archive.len(), 6);
}

/// Entry components no extraction filesystem can create are refused
/// at parse time, like the Windows-illegal/reserved shapes above: a
/// component over 255 bytes cannot be created on APFS, ext4, or NTFS
/// at all, so an archive carrying one validates here and then fails
/// part-way through `extract_to`, leaving a run-dependent
/// half-extracted plugin. The cap is on UTF-8 bytes, not chars, so a
/// multibyte component under 255 chars but over 255 bytes refuses
/// too. Windows also reserves the superscript-digit device spellings
/// `COM¹`/`COM²`/`COM³` and `LPT¹`/`LPT²`/`LPT³`, which the ASCII
/// digit check alone misses. Exactly-255-byte components and
/// superscript lookalikes Windows does not reserve stay legal.
#[test]
fn archive_with_uncreatable_entry_components_is_rejected() {
    let manifest = br#"{"id": "long", "name": "Long", "version": "1.0.0"}"#;
    let overlong = format!("{}.lua", "a".repeat(252));
    assert_eq!(overlong.len(), 256);
    let multibyte_overlong = format!("{}.lua", "é".repeat(126));
    assert!(multibyte_overlong.chars().count() < 255);
    assert_eq!(multibyte_overlong.len(), 256);
    let nested_overlong = format!("{}/main.lua", "d".repeat(256));
    for (label, name) in [
        ("overlong component", overlong.as_str()),
        ("multibyte overlong component", multibyte_overlong.as_str()),
        ("nested overlong component", nested_overlong.as_str()),
        ("superscript COM1", "COM\u{b9}.lua"),
        ("superscript lpt2", "sub/lpt\u{b2}.sql"),
        ("superscript COM3 bare", "COM\u{b3}"),
        ("superscript LPT1 directory", "LPT\u{b9}/"),
    ] {
        let bytes = build_kasirpkg(&[("manifest.json", manifest), (name, b"-- x")]);
        let err = KasirpkArchive::from_bytes(&bytes, "long.kasirpkg")
            .expect_err("uncreatable entry component must refuse")
            .to_string();
        assert!(
            err.contains("rejected"),
            "{label}: refusal must name the rejection, got: {err}"
        );
    }

    let exact = format!("{}.lua", "a".repeat(251));
    assert_eq!(exact.len(), 255);
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        (exact.as_str(), b"-- exact"),
        ("COM\u{2074}.lua", b"-- superscript four is not reserved"),
        (
            "COM\u{b9}0.lua",
            b"-- superscript then zero is not reserved",
        ),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "exact.kasirpkg")
        .expect("255-byte component and reserved lookalikes must stay legal");
    assert_eq!(archive.len(), 4);
}

/// A pre-existing FIFO at an entry's target path must refuse, not
/// block: `write_contained` refused symlinks at the target but then
/// wrote with plain `fs::write`, whose open waits for a reader, so
/// one planted FIFO in the destination hung extraction forever --
/// the write-side twin of the archive/sidecar FIFO refusals. A
/// directory at the target likewise refuses by name instead of
/// surfacing as a bare io error from the write.
#[cfg(unix)]
#[test]
fn extract_to_refuses_preexisting_fifo_at_entry_target() {
    let manifest = br#"{"id": "fifoed", "name": "Fifoed", "version": "1.0.0"}"#;
    let dest = kasirmu_test_support::tempdir();
    let status = std::process::Command::new("mkfifo")
        .arg(dest.path().join("evil.lua"))
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed: {status}");
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("evil.lua", b"-- payload")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "fifoed.kasirpkg").unwrap();
    let err = archive
        .extract_to(dest.path())
        .expect_err("extract onto a pre-existing FIFO must refuse, not hang");
    assert!(
        matches!(err, PluginError::Archive(_)),
        "expected Archive refusal, got {err:?}"
    );
}

/// Extracting over an existing regular file replaces it exactly:
/// a shorter entry must not leave the tail of the previous longer
/// file behind (the write opens without `truncate` so the handle
/// can be checked regular first, then truncates explicitly).
#[test]
fn extract_to_over_existing_longer_file_truncates_exactly() {
    let manifest = br#"{"id": "over", "name": "Over", "version": "1.0.0"}"#;
    let dest = kasirmu_test_support::tempdir();
    std::fs::write(
        dest.path().join("main.lua"),
        b"-- a much longer previous script",
    )
    .unwrap();
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("main.lua", b"-- new")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "over.kasirpkg").unwrap();
    archive.extract_to(dest.path()).unwrap();
    assert_eq!(
        std::fs::read(dest.path().join("main.lua")).unwrap(),
        b"-- new"
    );
}

#[test]
fn parse_manifest_preserves_every_json_value_kind() {
    // The duplicate-key-refusing parser must round-trip every JSON value
    // kind a manifest may carry, not just the strings/bools/arrays the
    // current schema uses: numbers keep their exact value (signed,
    // unsigned beyond i64, fractional), null stays null, and escaped
    // strings decode. A parser that silently coerced or dropped a kind
    // would let a future schema field read a different value than the
    // archive declares.
    let value = parse_manifest(
        br#"{"id":"p","name":"P","version":"1.0.0","signed":-42,"unsigned":18446744073709551615,"ratio":1.5,"nothing":null,"escaped":"A","nested":[true,{"deep":-1}]}"#,
    )
    .unwrap();
    assert_eq!(value["signed"], serde_json::json!(-42));
    assert_eq!(value["unsigned"], serde_json::json!(u64::MAX));
    assert_eq!(value["ratio"], serde_json::json!(1.5));
    assert_eq!(value["nothing"], serde_json::Value::Null);
    assert_eq!(value["escaped"], serde_json::json!("A"));
    assert_eq!(value["nested"], serde_json::json!([true, {"deep": -1}]));
}

/// A symlinked intermediate directory must be judged BEFORE anything
/// is created beneath it: `write_contained` used to `create_dir_all`
/// the whole parent first and canonicalise afterwards, so an entry
/// `link/sub/evil.lua` with `link` pointing outside dest created
/// `outside/sub` on disk and only then refused -- the refusal was
/// correct, but the containment boundary had already been crossed
/// by the directory creation. A symlink resolving back inside dest
/// stays traversable.
#[cfg(unix)]
#[test]
fn extract_to_creates_nothing_beneath_an_escaping_symlink() {
    let manifest = br#"{"id": "linked", "name": "Linked", "version": "1.0.0"}"#;
    let outside = kasirmu_test_support::tempdir();
    let dest = kasirmu_test_support::tempdir();
    std::os::unix::fs::symlink(outside.path(), dest.path().join("link")).unwrap();
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("link/sub/evil.lua", b"-- escaped"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "linked.kasirpkg").unwrap();
    let err = archive
        .extract_to(dest.path())
        .expect_err("extract beneath an escaping symlink must refuse");
    assert!(
        matches!(err, PluginError::Archive(_)),
        "expected Archive refusal, got {err:?}"
    );
    assert!(
        !outside.path().join("sub").exists(),
        "no directory may be created outside the destination before refusing"
    );

    // Positive control: a symlink resolving inside dest still extracts.
    let dest2 = kasirmu_test_support::tempdir();
    std::fs::create_dir(dest2.path().join("real")).unwrap();
    std::os::unix::fs::symlink(dest2.path().join("real"), dest2.path().join("alias")).unwrap();
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("alias/sub/ok.lua", b"-- inside"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "linked.kasirpkg").unwrap();
    archive
        .extract_to(dest2.path())
        .expect("symlink resolving inside dest must stay traversable");
    assert_eq!(
        std::fs::read(dest2.path().join("real/sub/ok.lua")).unwrap(),
        b"-- inside"
    );
}

/// A pre-existing hard link at an entry's target is the symlink
/// escape without a symlink: the target is a regular file inside
/// dest by every lexical and canonical check, but truncating it in
/// place rewrites the same inode under its outside name. Extraction
/// must refuse a multi-link target and leave the outside file
/// byte-identical, exactly as it refuses a file symlink.
#[cfg(unix)]
#[test]
fn extract_to_refuses_preexisting_hardlink_at_entry_target() {
    let manifest = br#"{"id": "linked", "name": "Linked", "version": "1.0.0"}"#;
    // One root so outside/ and dest/ share a filesystem (hard links
    // cannot cross devices); the victim lives outside dest.
    let root = kasirmu_test_support::tempdir();
    let outside = root.path().join("outside");
    let dest = root.path().join("dest");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&dest).unwrap();
    let victim = outside.join("victim.lua");
    std::fs::write(&victim, "-- original").unwrap();
    std::fs::hard_link(&victim, dest.join("evil.lua")).unwrap();
    let bytes = build_kasirpkg(&[("manifest.json", manifest), ("evil.lua", b"-- overwritten")]);
    let archive = KasirpkArchive::from_bytes(&bytes, "linked.kasirpkg").unwrap();
    let err = archive
        .extract_to(&dest)
        .expect_err("extract onto a hard link escaping dest must refuse");
    assert!(
        matches!(err, PluginError::Archive(_)),
        "expected Archive refusal, got {err:?}"
    );
    assert_eq!(
        std::fs::read(&victim).unwrap(),
        b"-- original",
        "the outside file sharing the inode must be untouched"
    );
}

/// Script/migration classification must not depend on extension case.
/// The Lua loader treats `.LUA`/`.Lua` as scripts (a case-insensitive
/// filesystem is where merchants copy plugin folders from), so a
/// package carrying `Main.LUA` classified as `Other` here would
/// install with its rule silently absent: `scripts()` would not list
/// it and the flattening extractor would not write it, behind a
/// successful open. The flattened-collision tracking must use the
/// same classification, or `a/Run.LUA` beside `b/run.lua` would both
/// classify as scripts yet flatten to one file on a case-insensitive
/// filesystem, the second write overwriting the first.
#[test]
fn case_variant_script_and_migration_extensions_classify_and_extract() {
    let manifest = br#"{"id":"case-ext","name":"Case Ext","version":"1.0.0"}"#;
    let bytes = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("Main.LUA", b"-- main"),
        ("migrations/001_Init.SQL", b"CREATE TABLE t (id);"),
        ("notes.txt", b"not a script"),
        ("backup.lua.bak", b"not a script either"),
    ]);
    let archive = KasirpkArchive::from_bytes(&bytes, "case-ext.kasirpkg").unwrap();
    assert_eq!(archive.scripts(), vec!["Main.LUA"]);
    assert_eq!(archive.migrations(), vec!["001_Init.SQL"]);
    assert!(archive.has_scripts());
    assert!(archive.has_migrations());

    let dest = kasirmu_test_support::tempdir();
    archive.extract_scripts_and_migrations(dest.path()).unwrap();
    assert_eq!(
        std::fs::read(dest.path().join("scripts/Main.LUA")).unwrap(),
        b"-- main"
    );
    assert_eq!(
        std::fs::read(dest.path().join("migrations/001_Init.SQL")).unwrap(),
        b"CREATE TABLE t (id);"
    );

    // Flattened case-variant pairs refuse, whichever side carries the
    // uppercase extension.
    for (label, bytes) in [
        (
            "uppercase-extension script beside lowercase twin",
            build_kasirpkg(&[
                ("manifest.json", manifest),
                ("a/Run.LUA", b"-- first"),
                ("b/run.lua", b"-- second"),
            ]),
        ),
        (
            "uppercase-extension migration beside lowercase twin",
            build_kasirpkg(&[
                ("manifest.json", manifest),
                ("a/001.SQL", b"CREATE TABLE a (id);"),
                ("b/001.sql", b"CREATE TABLE b (id);"),
            ]),
        ),
    ] {
        let err = KasirpkArchive::from_bytes(&bytes, "case-ext-dup.kasirpkg")
            .expect_err("flattened case-variant pair must refuse")
            .to_string();
        assert!(
            err.contains("duplicate"),
            "{label}: refusal must name the duplication, got: {err}"
        );
    }

    // Exact duplicate basenames keep the first-wins rule at any case.
    let exact_dup = build_kasirpkg(&[
        ("manifest.json", manifest),
        ("a/run.LUA", b"-- first"),
        ("b/run.LUA", b"-- second"),
    ]);
    let archive = KasirpkArchive::from_bytes(&exact_dup, "case-ext-exact.kasirpkg")
        .expect("exact duplicate basename keeps the first-wins rule");
    assert_eq!(archive.read_entry("run.LUA"), Some(&b"-- first"[..]));
}
