//! Fuzz target for `.kasirpkg` archive parsing (PLG-01/PLG-06 boundary).
//!
//! Feeds arbitrary bytes to `KasirpkArchive::from_bytes` — the same entry
//! classification, manifest validation, and resource-limit enforcement that
//! a future package installer would run over an untrusted archive.
//!
//! Oracle (strengthened 2026-12-29): the previous target only ran
//! invariants on `Ok` and discarded every `Err`. That passes a parser
//! that refuses valid archives, accepts a traversal/reserved/symlink
//! entry the invariants did not name, swaps or truncates entry bytes,
//! or misclassifies scripts — as long as nothing panics. The verdict
//! is now checked exactly, both ways, against an independent
//! reference computed in the harness:
//!
//! * The harness opens the same bytes with the `zip` crate (the
//!   container layer is shared; what is under test is the policy
//!   layer above it) and re-derives the verdict from the documented
//!   rules: at most 512 central-directory entries (directories
//!   included in the count, then skipped — but their names are
//!   sanitised like any other entry), unreadable (non-UTF-8) entry
//!   names refuse, entry-name sanitisation
//!   (absolute/UNC/drive prefixes, empty/dot/dotdot components,
//!   Windows-rewritten components, reserved device names including
//!   `CONIN$`/`CONOUT$` and `COM0`/`LPT0`, control/bidi/Windows-
//!   illegal characters, decomposed-form names), no duplicate entry
//!   under exact or case-folded identity, no file/directory ancestor
//!   collision, exactly one `manifest.json` basename and no
//!   case-variant lookalike, no case-variant flattened script or
//!   migration basename (script/migration extensions matched in any
//!   ASCII case, as the Lua loader matches them: `SCRIPT.LUA` is a
//!   script, `001_Init.SQL` a migration, never a silently-skipped
//!   other file), no non-regular unix file type (symlink,
//!   fifo, device, socket) when a mode is recorded, per-entry caps
//!   (8 MiB compressed, 16 MiB uncompressed, compression ratio at
//!   most exactly 100x), 64 MiB total uncompressed, and a manifest
//!   that is a JSON object without duplicate keys at any depth
//!   carrying non-blank string `id`/`name`/`version`.
//! * A reference-invalid archive must refuse with the `Archive`
//!   error variant specifically (not just any error); a
//!   reference-valid one must open, and on `Ok` every observable
//!   must match the reference exactly: entry names in archive
//!   order, classification, stored filename and the entry
//!   accessors, entry bytes by exact name, `scripts()`/
//!   `migrations()`, the parsed manifest value, and the archive
//!   path.
//! * The extraction doors and the `open(path)` twin are checked
//!   for reference-valid archives small enough to materialise
//!   (at most 64 entries, 256 KiB total, 512-byte names — the caps
//!   themselves are pinned by the reference verdict, and writing
//!   64 MiB per fuzz exec would only slow the search): the same
//!   bytes written to a file must open identically through
//!   `open`, `extract_to` must materialise exactly the reference
//!   entry tree (names and bytes, no extras, no symlinks), and
//!   `extract_scripts_and_migrations` must materialise exactly
//!   the flattened script/migration winners the lookup doors
//!   answer with. Both extraction doors are then re-run against
//!   destinations pre-planted with symlinks (a symlinked target
//!   file, a symlinked parent component, and symlinked flattened
//!   `scripts/`/`migrations/` subdirectories, all pointing at a
//!   sentinel outside the destination): extraction must refuse
//!   and the sentinel must survive byte-exact, so a destination
//!   an attacker prepared cannot redirect extracted script or
//!   migration bytes outside it. Entry-name rules therefore also
//!   refuse what no
//!   extraction filesystem can create: a component over 255
//!   bytes, and the Windows superscript-digit device spellings
//!   (`COM\u{b9}`, `LPT\u{b2}`, ...).
//! * Both lookup doors are checked against the documented
//!   semantics for a battery of queries per entry (exact name,
//!   bare filename, backslash form, foreign-prefixed filename,
//!   case-variant, `./` prefix, trailing slash): `read_entry`
//!   answers exact-name first, then first-wins by last path
//!   component after backslash normalisation; `read_entry_exact`
//!   never falls back. Reparsing the same bytes must answer
//!   identically, so a filename winner decided by hash-map order
//!   cannot hide behind one lucky parse.
//!
//! Known residual the reference deliberately mirrors rather than
//! widens: decomposed-form detection covers the combining-mark
//! ranges the parser names; a decomposed name built from marks
//! outside those ranges (some Hebrew/Arabic/Indic points) is
//! accepted by both. Widening that honestly needs a normalisation
//! table, not a longer range list that would refuse scripts whose
//! marks have no composed form.
//!
//! This target requires the `kasirmu-plugin-fuzz` feature:
//!   `cargo fuzz run --features kasirmu-plugin-fuzz kasirpkg_parse`
//! Seed corpus: `corpus/kasirpkg_parse/`.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-plugin-fuzz")]
use std::collections::{HashMap, HashSet};
#[cfg(feature = "kasirmu-plugin-fuzz")]
use std::io::Read;

#[cfg(feature = "kasirmu-plugin-fuzz")]
const MAX_ENTRIES: usize = 512;
#[cfg(feature = "kasirmu-plugin-fuzz")]
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
#[cfg(feature = "kasirmu-plugin-fuzz")]
const MAX_ENTRY_COMPRESSED: u64 = 8 * 1024 * 1024;
#[cfg(feature = "kasirmu-plugin-fuzz")]
const MAX_ENTRY_UNCOMPRESSED: u64 = 16 * 1024 * 1024;
#[cfg(feature = "kasirmu-plugin-fuzz")]
const MAX_TOTAL_UNCOMPRESSED: u64 = 64 * 1024 * 1024;
#[cfg(feature = "kasirmu-plugin-fuzz")]
const MAX_RATIO: u64 = 100;

/// Reference entry-name sanitisation, from the documented rules.
/// Returns the normalised (forward-slash) name when acceptable.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_sanitise(name: &str) -> Option<String> {
    let normalised = name.replace('\\', "/");
    if normalised.starts_with("//") || normalised.starts_with('/') {
        return None;
    }
    if normalised.len() >= 2 && normalised.as_bytes()[1] == b':' {
        return None;
    }
    if normalised.chars().any(|c| {
        matches!(c,
            '\u{300}'..='\u{36f}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{fe20}'..='\u{fe2f}'
            | '\u{1100}'..='\u{11ff}'
            | '\u{a960}'..='\u{a97f}'
            | '\u{d7b0}'..='\u{d7ff}')
            || c.is_control()
            || matches!(c, '<' | '>' | '"' | '|' | '?' | '*')
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    for component in normalised.split('/') {
        if matches!(component, "" | "." | "..")
            || component.len() > 255
            || component.ends_with('.')
            || component.ends_with(' ')
            || component.contains(':')
        {
            return None;
        }
        let stem = component
            .split('.')
            .next()
            .unwrap_or(component)
            .to_ascii_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
            || matches!(
                stem.as_str(),
                "COM\u{b9}" | "COM\u{b2}" | "COM\u{b3}" | "LPT\u{b9}" | "LPT\u{b2}" | "LPT\u{b3}"
            );
        if reserved {
            return None;
        }
    }
    Some(normalised)
}

/// Reference manifest parse: strict JSON (duplicate keys refused at
/// any depth, trailing content refused) plus usable identity.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_manifest(data: &[u8]) -> Option<serde_json::Value> {
    struct Strict(serde_json::Value);

    impl<'de> serde::Deserialize<'de> for Strict {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            struct Visitor;
            impl<'de> serde::de::Visitor<'de> for Visitor {
                type Value = Strict;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("a JSON value without duplicate object keys")
                }
                fn visit_bool<E>(self, v: bool) -> Result<Strict, E> {
                    Ok(Strict(serde_json::Value::Bool(v)))
                }
                fn visit_i64<E>(self, v: i64) -> Result<Strict, E> {
                    Ok(Strict(serde_json::Value::Number(v.into())))
                }
                fn visit_u64<E>(self, v: u64) -> Result<Strict, E> {
                    Ok(Strict(serde_json::Value::Number(v.into())))
                }
                fn visit_f64<E>(self, v: f64) -> Result<Strict, E>
                where
                    E: serde::de::Error,
                {
                    serde_json::Number::from_f64(v)
                        .map(|n| Strict(serde_json::Value::Number(n)))
                        .ok_or_else(|| E::custom("invalid manifest number"))
                }
                fn visit_str<E>(self, v: &str) -> Result<Strict, E> {
                    Ok(Strict(serde_json::Value::String(v.to_owned())))
                }
                fn visit_string<E>(self, v: String) -> Result<Strict, E> {
                    Ok(Strict(serde_json::Value::String(v)))
                }
                fn visit_none<E>(self) -> Result<Strict, E> {
                    Ok(Strict(serde_json::Value::Null))
                }
                fn visit_unit<E>(self) -> Result<Strict, E> {
                    Ok(Strict(serde_json::Value::Null))
                }
                fn visit_seq<A>(self, mut seq: A) -> Result<Strict, A::Error>
                where
                    A: serde::de::SeqAccess<'de>,
                {
                    let mut items = Vec::new();
                    while let Some(item) = seq.next_element::<Strict>()? {
                        items.push(item.0);
                    }
                    Ok(Strict(serde_json::Value::Array(items)))
                }
                fn visit_map<A>(self, mut map: A) -> Result<Strict, A::Error>
                where
                    A: serde::de::MapAccess<'de>,
                {
                    let mut object = serde_json::Map::new();
                    while let Some(key) = map.next_key::<String>()? {
                        if object.contains_key(&key) {
                            return Err(serde::de::Error::custom("duplicate manifest key"));
                        }
                        let value = map.next_value::<Strict>()?;
                        object.insert(key, value.0);
                    }
                    Ok(Strict(serde_json::Value::Object(object)))
                }
            }
            deserializer.deserialize_any(Visitor)
        }
    }

    let value = serde_json::from_slice::<Strict>(data).ok()?.0;
    let object = value.as_object()?;
    for field in ["id", "name", "version"] {
        match object.get(field) {
            Some(serde_json::Value::String(text)) if !text.trim().is_empty() => {}
            _ => return None,
        }
    }
    Some(value)
}

/// Whether `filename` carries `extension` (spelled with its dot) in
/// any ASCII case — the documented classification rule. Byte
/// comparison, so a multibyte filename cannot split a character at
/// the extension boundary.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_has_extension(filename: &str, extension: &str) -> bool {
    let name = filename.as_bytes();
    let ext = extension.as_bytes();
    name.len() >= ext.len() && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
}

#[cfg(feature = "kasirmu-plugin-fuzz")]
#[derive(Debug, PartialEq)]
enum RefKind {
    Manifest,
    Script,
    Migration,
    Other,
}

#[cfg(feature = "kasirmu-plugin-fuzz")]
struct RefEntry {
    name: String,
    filename: String,
    kind: RefKind,
    data: Vec<u8>,
}

#[cfg(feature = "kasirmu-plugin-fuzz")]
struct RefArchive {
    entries: Vec<RefEntry>,
    manifest: serde_json::Value,
}

/// The harness reference verdict: `None` must refuse, `Some` must
/// open with exactly these entries.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference(data: &[u8]) -> Option<RefArchive> {
    if data.len() as u64 > MAX_ARCHIVE_BYTES {
        return None;
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data)).ok()?;

    let mut entries: Vec<RefEntry> = Vec::new();
    let mut manifest: Option<serde_json::Value> = None;
    let mut total_uncompressed: u64 = 0;
    let mut folded_paths: HashSet<String> = HashSet::new();
    let mut flattened_scripts: HashMap<String, String> = HashMap::new();
    let mut flattened_migrations: HashMap<String, String> = HashMap::new();

    for i in 0..archive.len() {
        if i >= MAX_ENTRIES {
            return None;
        }
        let mut file = archive.by_index(i).ok()?;

        // zip 9: `name()` is fallible — a name that is not valid
        // UTF-8 refuses, mirroring the production parser.
        let raw_name = file.name().ok()?;

        // A recorded unix file type must be regular or directory;
        // symlink/fifo/device/socket entries refuse. Writers that
        // record only permission bits (type bits zero) stay legal.
        if let Some(mode) = file.unix_mode() {
            let file_type = mode & 0o170000;
            if file_type != 0 && file_type != 0o100000 && file_type != 0o040000 {
                return None;
            }
        }

        if file.is_dir() {
            // Directories are skipped, not stored — but the name is
            // still sanitised (one trailing slash stripped).
            reference_sanitise(raw_name.strip_suffix('/').unwrap_or(&raw_name))?;
            continue;
        }

        let name = reference_sanitise(&raw_name)?;
        let filename = name.rsplit('/').next().unwrap_or(&name).to_string();

        if entries.iter().any(|e| e.name == name) {
            return None;
        }
        if manifest.is_some() && filename == "manifest.json" {
            return None;
        }
        let folded = name.to_lowercase();
        if folded_paths.contains(&folded) {
            return None;
        }
        let ancestor_collision = folded
            .match_indices('/')
            .any(|(j, _)| folded_paths.contains(&folded[..j]))
            || folded_paths.iter().any(|seen| {
                seen.len() > folded.len()
                    && seen.starts_with(folded.as_str())
                    && seen.as_bytes()[folded.len()] == b'/'
            });
        if ancestor_collision {
            return None;
        }
        folded_paths.insert(folded);

        if filename != "manifest.json" && filename.eq_ignore_ascii_case("manifest.json") {
            return None;
        }
        let flattened = if reference_has_extension(&filename, ".lua") {
            Some(&mut flattened_scripts)
        } else if reference_has_extension(&filename, ".sql") {
            Some(&mut flattened_migrations)
        } else {
            None
        };
        if let Some(seen) = flattened {
            match seen.get(&filename.to_lowercase()) {
                Some(first) if *first != filename => return None,
                Some(_) => {}
                None => {
                    seen.insert(filename.to_lowercase(), filename.clone());
                }
            }
        }

        if file.compressed_size() > MAX_ENTRY_COMPRESSED
            || file.size() > MAX_ENTRY_UNCOMPRESSED
            || file.size() > file.compressed_size().max(1).saturating_mul(MAX_RATIO)
        {
            return None;
        }
        let mut contents = Vec::new();
        file.by_ref()
            .take(MAX_ENTRY_UNCOMPRESSED + 1)
            .read_to_end(&mut contents)
            .ok()?;
        if contents.len() as u64 > MAX_ENTRY_UNCOMPRESSED {
            return None;
        }
        total_uncompressed = total_uncompressed.checked_add(contents.len() as u64)?;
        if total_uncompressed > MAX_TOTAL_UNCOMPRESSED {
            return None;
        }

        let kind = if filename == "manifest.json" {
            manifest = Some(reference_manifest(&contents)?);
            RefKind::Manifest
        } else if reference_has_extension(&filename, ".lua") {
            RefKind::Script
        } else if reference_has_extension(&filename, ".sql") {
            RefKind::Migration
        } else {
            RefKind::Other
        };
        entries.push(RefEntry {
            name,
            filename,
            kind,
            data: contents,
        });
    }

    Some(RefArchive {
        entries,
        manifest: manifest?,
    })
}

#[cfg(feature = "kasirmu-plugin-fuzz")]
fuzz_target!(|data: &[u8]| {
    use kasirmu_plugin::package::{KasirpkArchive, KasirpkEntry};

    let expected = reference(data);
    let result = KasirpkArchive::from_bytes(data, "fuzz.kasirpkg");

    let Some(expected) = expected else {
        match result {
            Err(kasirmu_plugin::PluginError::Archive(_)) => {}
            Err(e) => {
                panic!("reference-invalid archive must refuse as an Archive error, got {e:?}")
            }
            Ok(archive) => panic!(
                "reference-invalid archive must refuse, got Ok with {} entries",
                archive.len()
            ),
        }
        return;
    };
    let archive = match result {
        Ok(archive) => archive,
        Err(e) => panic!("reference-valid archive must open, got {e}"),
    };

    assert_eq!(archive.path(), std::path::Path::new("fuzz.kasirpkg"));
    assert_eq!(archive.len(), expected.entries.len(), "entry count");
    assert_eq!(archive.is_empty(), expected.entries.is_empty());
    assert_eq!(
        archive.manifest(),
        Some(&expected.manifest),
        "manifest fidelity"
    );

    let mut scripts = Vec::new();
    let mut migrations = Vec::new();
    for (stored, (name, entry)) in expected.entries.iter().zip(archive.entries()) {
        assert_eq!(name, &stored.name, "entry name/order fidelity");
        match (&stored.kind, entry) {
            (RefKind::Manifest, KasirpkEntry::Manifest(value)) => {
                assert_eq!(value, &expected.manifest, "manifest entry fidelity");
            }
            (RefKind::Script, KasirpkEntry::Script(filename)) => {
                assert_eq!(filename, &stored.filename, "script filename fidelity");
                scripts.push(stored.filename.as_str());
            }
            (RefKind::Migration, KasirpkEntry::Migration(filename)) => {
                assert_eq!(filename, &stored.filename, "migration filename fidelity");
                migrations.push(stored.filename.as_str());
            }
            (RefKind::Other, KasirpkEntry::Other(filename)) => {
                assert_eq!(filename, &stored.filename, "other filename fidelity");
            }
            (kind, entry) => panic!("classification mismatch: reference {kind:?}, got {entry:?}"),
        }
        assert_eq!(entry.filename(), stored.filename, "entry filename()");
        assert_eq!(
            entry.is_script(),
            stored.kind == RefKind::Script,
            "entry is_script()"
        );
        assert_eq!(
            entry.is_migration(),
            stored.kind == RefKind::Migration,
            "entry is_migration()"
        );
        assert_eq!(
            archive.read_entry_exact(&stored.name),
            Some(stored.data.as_slice()),
            "entry bytes by exact name: {:?}",
            stored.name
        );
        assert_eq!(
            archive.read_entry(&stored.name),
            Some(stored.data.as_slice()),
            "entry bytes by exact-name lookup: {:?}",
            stored.name
        );
    }
    assert_eq!(archive.scripts(), scripts, "scripts() fidelity");
    assert_eq!(archive.migrations(), migrations, "migrations() fidelity");
    assert_eq!(archive.has_scripts(), !scripts.is_empty());
    assert_eq!(archive.has_migrations(), !migrations.is_empty());

    // Lookup doors, against the documented semantics: `read_entry`
    // answers an exact stored name first, otherwise the first entry
    // (archive order) whose filename equals the query's last path
    // component after backslash normalisation — so an exact-name
    // entry beats the filename index for a bare-filename query, but
    // a backslash query for the same basename resolves through the
    // index and can answer with the earlier duplicate.
    // `read_entry_exact` never falls back to the filename index.
    let ref_read_entry = |query: &str| -> Option<&[u8]> {
        if let Some(entry) = expected.entries.iter().find(|e| e.name == query) {
            return Some(entry.data.as_slice());
        }
        let normalised = query.replace('\\', "/");
        let target = normalised.rsplit('/').next().unwrap_or(&normalised);
        expected
            .entries
            .iter()
            .find(|e| e.filename == target)
            .map(|e| e.data.as_slice())
    };
    for stored in &expected.entries {
        for query in [
            stored.name.clone(),
            stored.filename.clone(),
            stored.name.replace('/', "\\"),
            format!("elsewhere/{}", stored.filename),
            format!("elsewhere\\{}", stored.filename),
            stored.filename.to_uppercase(),
            format!("./{}", stored.filename),
            format!("{}/", stored.filename),
        ] {
            assert_eq!(
                archive.read_entry(&query),
                ref_read_entry(&query),
                "read_entry door: {query:?}"
            );
        }
        assert_eq!(
            archive.read_entry_exact(&stored.filename),
            expected
                .entries
                .iter()
                .find(|e| e.name == stored.filename)
                .map(|e| e.data.as_slice()),
            "read_entry_exact must not fall back: {:?}",
            stored.filename
        );
        let backslash_name = stored.name.replace('/', "\\");
        assert_eq!(
            archive.read_entry_exact(&backslash_name),
            if stored.name.contains('/') {
                None
            } else {
                Some(stored.data.as_slice())
            },
            "read_entry_exact backslash form: {backslash_name:?}"
        );
    }
    assert_eq!(
        archive.read_entry("no-such-entry-zzz.lua"),
        ref_read_entry("no-such-entry-zzz.lua"),
        "read_entry missing name"
    );
    assert_eq!(archive.read_entry(""), None, "read_entry empty query");
    assert_eq!(
        archive.read_entry_exact(""),
        None,
        "read_entry_exact empty query"
    );

    // Reparsing the same bytes must answer identically: the
    // filename-index winner is chosen at parse time, and a winner
    // decided by hash-map iteration order would eventually flip
    // between parses of a duplicate-basename archive.
    for _ in 0..2 {
        let again = KasirpkArchive::from_bytes(data, "fuzz.kasirpkg")
            .expect("reparse of a reference-valid archive must open");
        assert_eq!(again.entries(), archive.entries(), "reparse entries");
        assert_eq!(again.manifest(), archive.manifest(), "reparse manifest");
        for stored in &expected.entries {
            assert_eq!(
                again.read_entry(&stored.filename),
                archive.read_entry(&stored.filename),
                "reparse filename lookup: {:?}",
                stored.filename
            );
        }
    }

    // A clone must answer every door identically to the original.
    let cloned = archive.clone();
    assert_eq!(cloned.entries(), archive.entries(), "clone entries");
    assert_eq!(cloned.manifest(), archive.manifest(), "clone manifest");
    assert_eq!(cloned.path(), archive.path(), "clone path");
    for stored in &expected.entries {
        assert_eq!(
            cloned.read_entry(&stored.filename),
            archive.read_entry(&stored.filename),
            "clone filename lookup: {:?}",
            stored.filename
        );
    }

    // Extraction and `open(path)` twin, gated to archives small
    // enough to materialise per exec. The reference verdict above
    // already pins the size caps; this door pins that a valid
    // archive actually lands on disk as exactly the reference
    // tree, and that the file door agrees with the bytes door.
    let total_bytes: usize = expected.entries.iter().map(|e| e.data.len()).sum();
    if expected.entries.len() > 64
        || total_bytes > 256 * 1024
        || expected.entries.iter().any(|e| e.name.len() > 512)
    {
        return;
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let root = std::env::temp_dir().join(format!(
        "kasirpkg-fuzz-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    std::fs::create_dir_all(&root).expect("create fuzz extraction root");

    // `open(path)` twin: same bytes through the file door.
    let input_path = root.join("input.kasirpkg");
    std::fs::write(&input_path, data).expect("write fuzz input archive");
    let opened = KasirpkArchive::open(&input_path)
        .expect("reference-valid archive must open through the file door");
    assert_eq!(opened.path(), input_path.as_path(), "open path fidelity");
    assert_eq!(opened.entries(), archive.entries(), "open entries fidelity");
    assert_eq!(
        opened.manifest(),
        archive.manifest(),
        "open manifest fidelity"
    );
    for stored in &expected.entries {
        assert_eq!(
            opened.read_entry_exact(&stored.name),
            Some(stored.data.as_slice()),
            "open entry bytes: {:?}",
            stored.name
        );
    }

    // Walk a materialised tree into relative-name -> bytes,
    // refusing symlinks outright: extraction creates regular
    // files only.
    fn walk(root: &std::path::Path) -> std::collections::BTreeMap<String, Vec<u8>> {
        fn visit(
            root: &std::path::Path,
            dir: &std::path::Path,
            out: &mut std::collections::BTreeMap<String, Vec<u8>>,
        ) {
            for item in std::fs::read_dir(dir).expect("read extracted dir") {
                let item = item.expect("extracted dir entry");
                let path = item.path();
                let meta = std::fs::symlink_metadata(&path).expect("extracted metadata");
                assert!(
                    !meta.file_type().is_symlink(),
                    "extraction must not create symlinks: {path:?}"
                );
                if meta.is_dir() {
                    visit(root, &path, out);
                } else {
                    let relative = path
                        .strip_prefix(root)
                        .expect("extracted file under root")
                        .to_string_lossy()
                        .replace('\\', "/");
                    let bytes = std::fs::read(&path).expect("read extracted file");
                    assert!(
                        out.insert(relative.clone(), bytes).is_none(),
                        "extracted tree has a duplicate file: {relative}"
                    );
                }
            }
        }
        let mut out = std::collections::BTreeMap::new();
        if root.exists() {
            visit(root, root, &mut out);
        }
        out
    }

    let extract_dest = root.join("extract");
    archive
        .extract_to(&extract_dest)
        .expect("reference-valid archive must extract");
    let expected_tree: std::collections::BTreeMap<String, Vec<u8>> = expected
        .entries
        .iter()
        .map(|e| (e.name.clone(), e.data.clone()))
        .collect();
    assert_eq!(
        walk(&extract_dest),
        expected_tree,
        "extract_to tree fidelity"
    );

    let flat_dest = root.join("flat");
    archive
        .extract_scripts_and_migrations(&flat_dest)
        .expect("reference-valid archive must extract scripts/migrations");
    let mut expected_flat: std::collections::BTreeMap<String, Vec<u8>> =
        std::collections::BTreeMap::new();
    for stored in &expected.entries {
        let subdir = match stored.kind {
            RefKind::Script => "scripts",
            RefKind::Migration => "migrations",
            _ => continue,
        };
        // The flattened winner is whatever the lookup door answers
        // for the bare filename — exact-name entry first, else the
        // first duplicate — never a later duplicate's bytes.
        let winner = ref_read_entry(&stored.filename)
            .expect("script/migration filename must resolve through read_entry");
        expected_flat.insert(format!("{subdir}/{}", stored.filename), winner.to_vec());
    }
    assert_eq!(
        walk(&flat_dest),
        expected_flat,
        "extract_scripts_and_migrations tree fidelity"
    );

    // Planted-symlink destinations: the fresh-tree checks above
    // cannot see a destination an attacker prepared first. A
    // symlinked target file, parent component, or flattened
    // subdir pointing outside the destination must refuse, and
    // the outside sentinel must survive byte-exact — extraction
    // creates regular files, it never follows links out of the
    // destination (PLG-01). Other entries may land inside the
    // destination before the refusal (iteration order is not
    // pinned); nothing may land outside it.
    #[cfg(unix)]
    {
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).expect("create outside dir");
        let sentinel = outside.join("sentinel");
        std::fs::write(&sentinel, b"sentinel").expect("write sentinel");
        let assert_sentinel = |what: &str| {
            assert_eq!(
                std::fs::read(&sentinel).expect("read sentinel"),
                b"sentinel",
                "{what}: extraction must not write through a planted symlink"
            );
            let outside_files = walk(&outside);
            assert_eq!(
                outside_files.len(),
                1,
                "{what}: no extracted file may land outside the destination: {outside_files:?}"
            );
        };

        if let Some(first) = expected.entries.first() {
            // Symlink at the exact target path of one entry.
            let dest = root.join("planted-file");
            let target = dest.join(&first.name);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).expect("create planted parent");
            }
            std::os::unix::fs::symlink(&sentinel, &target).expect("plant target symlink");
            assert!(
                archive.extract_to(&dest).is_err(),
                "extract_to must refuse a symlinked target file: {:?}",
                first.name
            );
            assert_sentinel("extract_to symlinked target");

            // Symlink as a parent component of a nested entry.
            if let Some((head, _)) = first.name.split_once('/') {
                let dest = root.join("planted-parent");
                std::fs::create_dir_all(&dest).expect("create planted-parent dest");
                std::os::unix::fs::symlink(&outside, dest.join(head))
                    .expect("plant parent symlink");
                assert!(
                    archive.extract_to(&dest).is_err(),
                    "extract_to must refuse a symlinked parent component: {:?}",
                    first.name
                );
                assert_sentinel("extract_to symlinked parent");
            }
        }

        // Symlinked flattened subdirectories: the classic
        // pre-planted `scripts/` redirect for plugin installs.
        if expected
            .entries
            .iter()
            .any(|e| matches!(e.kind, RefKind::Script | RefKind::Migration))
        {
            let dest = root.join("planted-flat");
            std::fs::create_dir_all(&dest).expect("create planted-flat dest");
            for subdir in ["scripts", "migrations"] {
                std::os::unix::fs::symlink(&outside, dest.join(subdir))
                    .expect("plant flattened subdir symlink");
            }
            assert!(
                archive.extract_scripts_and_migrations(&dest).is_err(),
                "extract_scripts_and_migrations must refuse symlinked subdirectories"
            );
            assert_sentinel("extract_scripts_and_migrations symlinked subdir");
        }
    }
});

#[cfg(not(feature = "kasirmu-plugin-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-plugin-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-plugin-fuzz kasirpkg_parse
});
