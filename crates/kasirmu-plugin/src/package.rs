/*
last audited 25-07-26 by RSA-Agent (kasirmu-plugin slice A: package verified)
crate: kasirmu-plugin | status: SAFE | lint: CLEAN
findings: clean — PLG-01 entry-name sanitization (rejects absolute, drive/UNC prefixes, empty/dot/dotdot components), PLG-06 zip-bomb defenses (entry count 512, per-entry compressed 8 MiB and uncompressed 16 MiB caps, 64 MiB total, 100x compression-ratio cap)
next: none | perf: N/A
*/
//! `.kasirpkg` archive reader.
//!
//! An `.kasirpkg` file is a zip archive containing:
//!
//! - `manifest.json` — required, validates against module manifest schema
//! - `*.lua` files — Lua scripts (extension matched in any ASCII
//!   case, as the Lua loader matches it: `Main.LUA` is a script,
//!   never a silently-skipped other file)
//! - `*.sql` files — SQLite migration scripts (same case rule)
//!
//! # Example
//!
//! ```no_run
//! # use kasirmu_plugin::package::KasirpkArchive;
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let archive = KasirpkArchive::open("path/to/plugin.kasirpkg")?;
//! let manifest = archive.manifest();
//! let scripts = archive.scripts();
//! # Ok(())
//! # }

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::error::PluginError;
use crate::manifest::open_without_blocking;

/// Maximum number of entries allowed in an `.kasirpkg` archive (PLG-06).
const MAX_ARCHIVE_ENTRIES: usize = 512;
/// Maximum archive file size, in bytes (128 MiB). Refused from metadata
/// (or buffer length) BEFORE `ZipArchive::new` parses a central directory
/// out of the file. Twice the total-uncompressed cap leaves room for
/// incompressible entries plus zip overhead.
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum compressed size of a single entry, in bytes (PLG-06).
const MAX_ENTRY_COMPRESSED_SIZE: u64 = 8 * 1024 * 1024; // 8 MiB
/// Maximum uncompressed size of a single entry, in bytes (PLG-06).
const MAX_ENTRY_UNCOMPRESSED_SIZE: u64 = 16 * 1024 * 1024; // 16 MiB
/// Maximum total uncompressed size across all entries, in bytes (PLG-06).
const MAX_TOTAL_UNCOMPRESSED_SIZE: u64 = 64 * 1024 * 1024; // 64 MiB
/// Maximum acceptable compression ratio (uncompressed ÷ compressed) —
/// defends against zip-bomb archives (PLG-06).
const MAX_COMPRESSION_RATIO: u64 = 100;

/// `true` for a character that only appears in the decomposed (NFD)
/// spelling of a name: a generic combining mark, or a conjoining
/// Hangul jamo. The composed (NFC) spelling of the same name uses a
/// single precomposed character instead and contains none of these.
fn is_decomposed_form_char(c: char) -> bool {
    matches!(c,
        // Combining diacritical marks and their supplements — the
        // marks Latin/Greek/Cyrillic/Vietnamese precomposed letters
        // decompose into.
        '\u{300}'..='\u{36f}'
        | '\u{1ab0}'..='\u{1aff}'
        | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}'
        | '\u{fe20}'..='\u{fe2f}'
        // Conjoining Hangul jamo: a syllable name decomposed.
        | '\u{1100}'..='\u{11ff}'
        | '\u{a960}'..='\u{a97f}'
        | '\u{d7b0}'..='\u{d7ff}')
}

/// Validate an archive entry name and return its forward-slash normalised form.
///
/// Rejects absolute paths, Windows drive/UNC prefixes, empty or `.` components,
/// and any `..` component so an untrusted archive can never write outside the
/// destination directory during extraction (PLG-01).
pub(crate) fn sanitise_entry_name(name: &str) -> Result<String, PluginError> {
    let normalised = name.replace('\\', "/");
    // Check UNC before the single-slash absolute check: `//server/share/...`
    // must be reported as a UNC path, not just an absolute one.
    if normalised.starts_with("//") {
        return Err(PluginError::Archive(format!(
            "entry name '{name}' is a UNC path — rejected"
        )));
    }
    if normalised.starts_with('/') {
        return Err(PluginError::Archive(format!(
            "entry name '{name}' is an absolute path — rejected"
        )));
    }
    // Windows drive prefix, e.g. `C:` or `C:/...`.
    if normalised.len() >= 2 && normalised.as_bytes()[1] == b':' {
        return Err(PluginError::Archive(format!(
            "entry name '{name}' contains a drive prefix — rejected"
        )));
    }
    // Decomposed (NFD) names are refused, composed (NFC) names stay
    // legal: in-memory identity is byte-exact, but APFS lookup is
    // normalisation-insensitive, so a composed entry beside its
    // decomposed twin (`caf\u{e9}.lua` / `cafe\u{301}.lua`) is two
    // keys here and one file on disk, where `extract_to` iterates a
    // HashMap and the surviving copy is run-dependent while
    // `read_entry` answers each name with its own bytes. Refusing
    // the decomposed spelling outright means no such twin can exist;
    // the author recomposes the name and the archive is unambiguous
    // on every filesystem.
    if normalised.chars().any(is_decomposed_form_char) {
        return Err(PluginError::Archive(format!(
            "entry name '{name}' is in decomposed (NFD) form with combining \
             marks — rejected; use the composed (NFC) name"
        )));
    }
    // Characters no extraction target can create or display honestly
    // are refused for the same reason: `< > " | ? *` cannot be created
    // on Windows at all, so an archive carrying one validates here and
    // `extract_to` then fails part-way through on Windows, leaving a
    // run-dependent half-extracted plugin; control characters (C0,
    // DEL, C1) in a name are log/terminal injection the moment the
    // name is printed; bidi formatting overrides make the displayed
    // name differ from the stored identity, so a script can spoof
    // another file's name in every listing. The colon is refused per
    // component below (alternate data streams).
    if normalised.chars().any(|c| {
        c.is_control()
            || matches!(c, '<' | '>' | '"' | '|' | '?' | '*')
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return Err(PluginError::Archive(format!(
            "entry name '{name}' contains a Windows-illegal, control, or \
             bidi-formatting character — rejected"
        )));
    }
    for component in normalised.split('/') {
        match component {
            "" | "." => {
                return Err(PluginError::Archive(format!(
                    "entry name '{name}' contains an empty or '.' component — rejected"
                )));
            }
            ".." => {
                return Err(PluginError::Archive(format!(
                    "entry name '{name}' contains a '..' component — rejected"
                )));
            }
            _ => {}
        }
        // A component over 255 bytes cannot be created on APFS, ext4,
        // or NTFS at all, so an archive carrying one validates here
        // and then fails part-way through extraction, leaving a
        // run-dependent half-extracted plugin — the same hole the
        // Windows-illegal refusal above closes. The cap is on UTF-8
        // bytes, not chars: the filesystems count bytes (or UTF-16
        // units, never more), so a multibyte component under 255
        // chars can still be uncreatable.
        if component.len() > 255 {
            return Err(PluginError::Archive(format!(
                "entry name '{name}' has a component over 255 bytes — rejected"
            )));
        }
        // Windows silently rewrites these, so the extracted name would not
        // be the validated name: trailing dot/space are stripped, a colon
        // opens an alternate data stream, and the reserved device names
        // (with or without an extension) address devices, not files.
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(PluginError::Archive(format!(
                "entry name '{name}' has a component ending in a dot or space — rejected"
            )));
        }
        if component.contains(':') {
            return Err(PluginError::Archive(format!(
                "entry name '{name}' contains a colon — rejected"
            )));
        }
        let stem = component
            .split('.')
            .next()
            .unwrap_or(component)
            .to_ascii_uppercase();
        // CONIN$/CONOUT$ are the console input/output devices, and
        // COM0/LPT0 are refused with the numbered ports: a component
        // that addresses a device on any Windows variant must not
        // validate here and then fail (or worse, write to the
        // device) at extraction time. Windows also reserves the
        // superscript-digit spellings COM\u{b9}/COM\u{b2}/COM\u{b3}
        // and LPT\u{b9}/LPT\u{b2}/LPT\u{b3}, which an ASCII-digit
        // check alone misses.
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
            return Err(PluginError::Archive(format!(
                "entry name '{name}' uses a reserved device name — rejected"
            )));
        }
    }
    Ok(normalised)
}

/// The last `/`-separated component of `path`, or `path` itself if it holds no
/// separator.
///
/// A bare `s.rsplit('/').next()` also compiles, but it returns `Some("")` for a
/// name ending in `/` and hides that the empty case is "the whole name"; this
/// helper keeps both call sites (index build and index lookup) using the one
/// rule. Splitting on a substring returns char-boundary slices, so this is
/// Unicode-safe without a guard; and `from_reader` rejects any archive whose
/// names carry an empty component, so an on-disk name never ends in `/`.
///
/// Declared before its first caller below so it is compiled on every path —
/// `cargo check --all-targets` and `cargo test` both see it in use.
fn last_component(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((_, last)) => last,
        None => path,
    }
}

/// Whether `filename` carries `extension` (spelled with its dot, e.g.
/// `.lua`) in any ASCII case.
///
/// Classification must not depend on extension case: the Lua loader
/// treats `.LUA`/`.Lua` as scripts because merchants copy plugin
/// folders from case-insensitive filesystems, so a package entry
/// classified `Other` here for its uppercase extension would install
/// with its rule silently absent -- `scripts()` would not list it
/// and the flattening extractor would not write it, behind a
/// successful open. One helper feeds both the entry classification
/// and the flattened-collision tracking below, so the two doors
/// cannot drift: a case-variant pair (`a/Run.LUA` beside `b/run.lua`)
/// is tracked as two scripts flattening to one file and refused,
/// exactly like the lowercase pair. Byte comparison, so a multibyte
/// filename cannot split a character at the extension boundary.
fn has_extension_ignore_ascii_case(filename: &str, extension: &str) -> bool {
    let name = filename.as_bytes();
    let ext = extension.as_bytes();
    name.len() >= ext.len() && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
}

/// Parse `manifest.json` refusing duplicate object keys at any depth
/// and any shape without a usable plugin identity.
///
/// `serde_json::Value` keeps only the last copy of a repeated key, so
/// a manifest carrying two `id` (or nested permission) fields would
/// validate as one plugin here while a reviewer, signer, or
/// first-wins JSON reader sees another — the same ambiguous-identity
/// hole the entry-name refusals close, reopened inside the manifest
/// body. The same key name in different objects stays legal.
fn parse_manifest(data: &[u8]) -> Result<Value, String> {
    struct StrictValue(Value);

    impl<'de> serde::Deserialize<'de> for StrictValue {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            struct StrictVisitor;

            impl<'de> serde::de::Visitor<'de> for StrictVisitor {
                type Value = StrictValue;

                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("a JSON value without duplicate object keys")
                }

                fn visit_bool<E>(self, v: bool) -> Result<StrictValue, E> {
                    Ok(StrictValue(Value::Bool(v)))
                }

                fn visit_i64<E>(self, v: i64) -> Result<StrictValue, E> {
                    Ok(StrictValue(Value::Number(v.into())))
                }

                fn visit_u64<E>(self, v: u64) -> Result<StrictValue, E> {
                    Ok(StrictValue(Value::Number(v.into())))
                }

                fn visit_f64<E>(self, v: f64) -> Result<StrictValue, E>
                where
                    E: serde::de::Error,
                {
                    serde_json::Number::from_f64(v)
                        .map(|n| StrictValue(Value::Number(n)))
                        .ok_or_else(|| E::custom("invalid manifest number"))
                }

                fn visit_str<E>(self, v: &str) -> Result<StrictValue, E> {
                    Ok(StrictValue(Value::String(v.to_owned())))
                }

                fn visit_string<E>(self, v: String) -> Result<StrictValue, E> {
                    Ok(StrictValue(Value::String(v)))
                }

                fn visit_none<E>(self) -> Result<StrictValue, E> {
                    Ok(StrictValue(Value::Null))
                }

                fn visit_unit<E>(self) -> Result<StrictValue, E> {
                    Ok(StrictValue(Value::Null))
                }

                fn visit_seq<A>(self, mut seq: A) -> Result<StrictValue, A::Error>
                where
                    A: serde::de::SeqAccess<'de>,
                {
                    let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                    while let Some(item) = seq.next_element::<StrictValue>()? {
                        items.push(item.0);
                    }
                    Ok(StrictValue(Value::Array(items)))
                }

                fn visit_map<A>(self, mut map: A) -> Result<StrictValue, A::Error>
                where
                    A: serde::de::MapAccess<'de>,
                {
                    let mut object = serde_json::Map::with_capacity(map.size_hint().unwrap_or(0));
                    while let Some(key) = map.next_key::<String>()? {
                        if object.contains_key(&key) {
                            return Err(serde::de::Error::custom(format!(
                                "duplicate key '{key}' in manifest.json"
                            )));
                        }
                        let value = map.next_value::<StrictValue>()?;
                        object.insert(key, value.0);
                    }
                    Ok(StrictValue(Value::Object(object)))
                }
            }

            deserializer.deserialize_any(StrictVisitor)
        }
    }

    let value = serde_json::from_slice::<StrictValue>(data)
        .map(|v| v.0)
        .map_err(|e| e.to_string())?;
    // Identity shape: the module manifest schema requires `id`,
    // `name`, and `version` as strings, but any JSON value used to
    // open cleanly here — `null`, an array wrapping a manifest, or a
    // numeric `id` validated as a plugin while an installer or
    // reviewer extracting identity would default, coerce, or refuse
    // differently per reader. Extra sections stay legal; this door
    // pins identity, not the full schema (field formats belong to
    // the schema check at install time).
    let object = value
        .as_object()
        .ok_or_else(|| "manifest must be a JSON object".to_string())?;
    for field in ["id", "name", "version"] {
        match object.get(field) {
            Some(Value::String(text)) if !text.trim().is_empty() => {}
            Some(Value::String(_)) => {
                return Err(format!("manifest field '{field}' must not be blank"));
            }
            Some(_) => {
                return Err(format!("manifest field '{field}' must be a string"));
            }
            None => {
                return Err(format!("manifest is missing required field '{field}'"));
            }
        }
    }
    Ok(value)
}

/// The recognised entry types inside an `.kasirpkg` archive.
#[derive(Debug, Clone, PartialEq)]
pub enum KasirpkEntry {
    /// The parsed `manifest.json` value.
    Manifest(Value),
    /// A Lua script — filename stored as canonical path inside archive.
    Script(String),
    /// A SQL migration script.
    Migration(String),
    /// Any other file not recognised as script or migration.
    Other(String),
}

impl KasirpkEntry {
    /// The filename (last component) of this entry.
    pub fn filename(&self) -> &str {
        match self {
            KasirpkEntry::Manifest(_) => "manifest.json",
            KasirpkEntry::Script(name)
            | KasirpkEntry::Migration(name)
            | KasirpkEntry::Other(name) => name,
        }
    }

    /// Returns `true` if this entry is a Lua script.
    pub fn is_script(&self) -> bool {
        matches!(self, KasirpkEntry::Script(_))
    }

    /// Returns `true` if this entry is a migration.
    pub fn is_migration(&self) -> bool {
        matches!(self, KasirpkEntry::Migration(_))
    }
}

/// An opened `.kasirpkg` archive.
///
/// # Lookup invariants (O-M52)
///
/// `filename_index` stores a NAME that is already a key of `entry_contents`,
/// never a second copy of the bytes:
///
/// - `entry_contents` is the exact-name map consulted first by `read_entry` and
///   solely by `read_entry_exact`. `from_reader` already normalises every stored
///   name it inserts (see below), so this map and `read_entry_exact` agree.
/// - `filename_index` is the last-path-component index consulted by
///   `read_entry` when the exact lookup misses. Built once during parse, so a
///   lookup is O(1) instead of a full scan.
///
/// The indexes' recorded winner follows the stored name, not the map's
/// iteration order: a `HashMap` re-shuffles between runs (`RandomState`), and the
/// old scan's answer for a duplicated filename therefore depended on the run.
/// Picking the winner at parse time makes that answer stable.
///
/// Duplicate handling: an EXACT name match always beats a same-filename entry
/// stored under a different path, and among entries that share a filename the
/// FIRST one inserted (in archive read order) wins. `entry_contents` keeps the
/// last exact name inserted, as it always did.
#[derive(Debug, Clone)]
pub struct KasirpkArchive {
    path: PathBuf,
    parsed_manifest: Option<Value>,
    entries: Vec<(String, KasirpkEntry)>,
    entry_contents: HashMap<String, Vec<u8>>,
    /// Last path component, forward-slash normalised → the exact stored name
    /// that answers it. The value is a key of `entry_contents`, not a copy of
    /// the bytes.
    filename_index: HashMap<String, String>,
}

impl KasirpkArchive {
    /// Open and parse an `.kasirpkg` archive from a file path.
    ///
    /// Reads the entire archive into memory, validates that `manifest.json`
    /// exists and is valid JSON, and classifies all entries by extension.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, PluginError> {
        let path = path.as_ref().to_path_buf();
        // Non-blocking open plus a regular-file check on the opened
        // handle, mirroring the plugin sidecar/script doors: a FIFO
        // at the archive path reports size 0, so a plain `File::open`
        // would block forever waiting for a writer, and sizing from
        // the handle also closes the stat-then-swap window.
        let file = open_without_blocking(&path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(PluginError::Archive(format!(
                "archive {path:?} is not a regular file"
            )));
        }
        let size = meta.len();
        if size > MAX_ARCHIVE_BYTES {
            return Err(PluginError::Archive(format!(
                "archive is {size} bytes, which exceeds the maximum archive size \
                 ({MAX_ARCHIVE_BYTES} bytes) — rejected before parsing"
            )));
        }
        let mut reader = std::io::BufReader::new(file);
        Self::from_reader(&mut reader, path)
    }

    /// Open an `.kasirpkg` archive from an in-memory byte buffer.
    ///
    /// Used primarily in tests and when loading from a network source.
    pub fn from_bytes(bytes: &[u8], name: impl Into<PathBuf>) -> Result<Self, PluginError> {
        if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
            return Err(PluginError::Archive(format!(
                "archive is {} bytes, which exceeds the maximum archive size \
                 ({MAX_ARCHIVE_BYTES} bytes) — rejected before parsing",
                bytes.len()
            )));
        }
        let path: PathBuf = name.into();
        let mut reader = std::io::Cursor::new(bytes);
        Self::from_reader(&mut reader, path)
    }

    /// Shared constructor from any `Read + Seek` source.
    fn from_reader<R>(reader: &mut R, path: PathBuf) -> Result<Self, PluginError>
    where
        R: std::io::Read + std::io::Seek,
    {
        let mut archive =
            zip::ZipArchive::new(reader).map_err(|e| PluginError::Archive(e.to_string()))?;

        let mut parsed_manifest: Option<Value> = None;
        let mut entries: Vec<(String, KasirpkEntry)> = Vec::new();
        let mut entry_contents: HashMap<String, Vec<u8>> = HashMap::new();
        let mut filename_index: HashMap<String, String> = HashMap::new();
        let mut manifest_found = false;
        let mut total_uncompressed: u64 = 0;
        // Case-folded identity tracking (see the refusal below):
        // folded full paths, plus the first exact basename seen per
        // folded flattened script/migration basename.
        let mut folded_paths: HashSet<String> = HashSet::new();
        let mut flattened_scripts: HashMap<String, String> = HashMap::new();
        let mut flattened_migrations: HashMap<String, String> = HashMap::new();

        for i in 0..archive.len() {
            if i >= MAX_ARCHIVE_ENTRIES {
                return Err(PluginError::Archive(format!(
                    "archive exceeds maximum entry count ({MAX_ARCHIVE_ENTRIES})"
                )));
            }

            let file = archive
                .by_index(i)
                .map_err(|e| PluginError::Archive(e.to_string()))?;

            // zip 9: `name()` is fallible — a name that is not valid
            // UTF-8 refuses. Resolve it once, before the unix-type
            // and directory checks below, so every refusal can name
            // the entry; an unreadable name is refused by index,
            // since the name itself cannot be shown honestly.
            let raw_name = file.name().map_err(|e| {
                PluginError::Archive(format!("entry {i} has an unreadable name ({e}) — rejected"))
            })?;

            // A recorded unix file type must be a regular file or a
            // directory. A symlink (or fifo/device/socket) entry is
            // refused even though this extractor would write it as a
            // regular file: the archive declares a link, and any
            // consumer honouring the mode would create one and let a
            // later entry write through it. Writers recording only
            // permission bits (type bits zero) stay legal.
            if let Some(mode) = file.unix_mode() {
                let file_type = mode & 0o170000;
                if file_type != 0 && file_type != 0o100000 && file_type != 0o040000 {
                    return Err(PluginError::Archive(format!(
                        "entry '{raw_name}' has a non-regular unix file type — rejected"
                    )));
                }
            }

            // Skip directories — but sanitise the name first (one
            // trailing slash stripped): a traversal, absolute, or
            // reserved directory name is the same PLG-01 violation
            // as the file form, and skipping it unchecked would let
            // an archive validate here while another extractor
            // creates the directory it names.
            if file.is_dir() {
                sanitise_entry_name(raw_name.strip_suffix('/').unwrap_or(&raw_name))?;
                continue;
            }

            // Reject traversal / absolute / drive-prefixed entry names at parse
            // time so a malicious archive fails closed (PLG-01).
            let name = sanitise_entry_name(&raw_name)?;

            // Ambiguous identity is refused, not resolved per door: a
            // second entry whose normalised name repeats an earlier one
            // (e.g. `scripts\\a.lua` after `scripts/a.lua`) would list
            // twice in `entries` while `entry_contents` kept only the
            // last copy, and a second `manifest.json` anywhere would
            // make `manifest()` answer with the last copy while
            // `read_entry("manifest.json")` can answer with the first.
            // (Exact central-directory duplicates never reach here:
            // the zip reader collapses them last-wins, so every door
            // already agrees on the surviving copy.)
            if entry_contents.contains_key(&name) {
                return Err(PluginError::Archive(format!(
                    "duplicate entry name '{name}' — rejected"
                )));
            }
            if manifest_found && last_component(&name) == "manifest.json" {
                return Err(PluginError::Archive(format!(
                    "duplicate manifest.json entry '{name}' — rejected"
                )));
            }

            // Case-folded identity is refused for the same reason:
            // in-memory identity is byte-exact, but extraction targets
            // case-insensitive filesystems (default APFS/NTFS), where
            // `Manifest.json` beside `manifest.json` (or
            // `scripts/A.lua` beside `scripts/a.lua`) is one file on
            // disk and `extract_to` iterates a HashMap, so which copy
            // survives extraction is run-dependent while `manifest()`
            // and `read_entry` keep answering with their own copy.
            // Manifest identity is basename-based in this parser, so
            // a nested lookalike basename is a second manifest under
            // the same folding. Flattened scripts/migrations get the
            // basename form: exact duplicate basenames keep the
            // documented first-wins rule (every door agrees on the
            // winner), but a case-variant pair resolves to different
            // bytes per name yet flattens to one file on disk, the
            // second write silently overwriting the first.
            let folded = name.to_lowercase();
            if folded_paths.contains(&folded) {
                return Err(PluginError::Archive(format!(
                    "duplicate entry name '{name}' under case folding — rejected"
                )));
            }
            // A file/directory ancestor collision (`scripts` beside
            // `scripts/a.lua`) is refused for the same reason: one
            // path cannot be a regular file and a directory at once,
            // so `extract_to` — HashMap-ordered — leaves a
            // run-dependent half-extracted plugin when the second
            // write fails, while the flattening extractor succeeds.
            // Checked on the folded path, so `Scripts` beside
            // `scripts/a.lua` (one collision on a case-insensitive
            // filesystem) is refused too. A mere string prefix
            // (`scripts.lua`) is not an ancestor and stays legal.
            let ancestor_collision = folded
                .match_indices('/')
                .any(|(i, _)| folded_paths.contains(&folded[..i]))
                || folded_paths.iter().any(|seen| {
                    seen.len() > folded.len()
                        && seen.starts_with(folded.as_str())
                        && seen.as_bytes()[folded.len()] == b'/'
                });
            if ancestor_collision {
                return Err(PluginError::Archive(format!(
                    "entry name '{name}' has a file/directory ancestor \
                     collision with another entry — rejected"
                )));
            }
            folded_paths.insert(folded);
            let filename = last_component(&name);
            if filename != "manifest.json" && filename.eq_ignore_ascii_case("manifest.json") {
                return Err(PluginError::Archive(format!(
                    "manifest lookalike entry '{name}' — rejected"
                )));
            }
            let flattened = if has_extension_ignore_ascii_case(filename, ".lua") {
                Some(&mut flattened_scripts)
            } else if has_extension_ignore_ascii_case(filename, ".sql") {
                Some(&mut flattened_migrations)
            } else {
                None
            };
            if let Some(seen) = flattened {
                let folded_filename = filename.to_lowercase();
                match seen.get(&folded_filename).cloned() {
                    Some(first) if first != filename => {
                        return Err(PluginError::Archive(format!(
                            "duplicate flattened entry name '{name}' under case folding — rejected"
                        )));
                    }
                    Some(_) => {}
                    None => {
                        seen.insert(folded_filename, filename.to_string());
                    }
                }
            }

            // Resource limits (PLG-06): compressed size, uncompressed size, and
            // compression ratio are all checked BEFORE buffering, so a zip-bomb
            // archive cannot exhaust memory or disk during decompression.
            if file.compressed_size() > MAX_ENTRY_COMPRESSED_SIZE {
                return Err(PluginError::Archive(format!(
                    "entry '{name}' exceeds maximum compressed size ({MAX_ENTRY_COMPRESSED_SIZE} bytes)"
                )));
            }
            if file.size() > MAX_ENTRY_UNCOMPRESSED_SIZE {
                return Err(PluginError::Archive(format!(
                    "entry '{name}' exceeds maximum uncompressed size ({MAX_ENTRY_UNCOMPRESSED_SIZE} bytes)"
                )));
            }
            // Exact ratio, not integer division: 100.9x must refuse under a
            // 100x cap, where integer division floors to
            // 100 and admits it.
            if file.size()
                > file
                    .compressed_size()
                    .max(1)
                    .saturating_mul(MAX_COMPRESSION_RATIO)
            {
                return Err(PluginError::Archive(format!(
                    "entry '{name}' has an excessive compression ratio (possible zip bomb)"
                )));
            }

            // Read at most MAX_ENTRY_UNCOMPRESSED_SIZE + 1 bytes, then verify
            // the cap was not exceeded (defense in depth against a size mismatch
            // between the central-directory header and the actual stream).
            let mut data = Vec::new();
            file.take(MAX_ENTRY_UNCOMPRESSED_SIZE + 1)
                .read_to_end(&mut data)
                .map_err(|e| {
                    // zip 9 refuses a stream expanding past its declared
                    // size during the read itself; surface that as the
                    // same named cap refusal the post-read check gives.
                    if e.to_string().contains("larger than its declared") {
                        PluginError::Archive(format!(
                            "entry {name} exceeds maximum uncompressed size ({MAX_ENTRY_UNCOMPRESSED_SIZE} bytes)"
                        ))
                    } else {
                        PluginError::Archive(e.to_string())
                    }
                })?;
            if data.len() as u64 > MAX_ENTRY_UNCOMPRESSED_SIZE {
                return Err(PluginError::Archive(format!(
                    "entry '{name}' exceeds maximum uncompressed size ({MAX_ENTRY_UNCOMPRESSED_SIZE} bytes)"
                )));
            }
            total_uncompressed = total_uncompressed
                .checked_add(data.len() as u64)
                .ok_or_else(|| PluginError::Archive("uncompressed size overflow".into()))?;
            if total_uncompressed > MAX_TOTAL_UNCOMPRESSED_SIZE {
                return Err(PluginError::Archive(format!(
                    "archive total uncompressed size exceeds limit ({MAX_TOTAL_UNCOMPRESSED_SIZE} bytes)"
                )));
            }

            // Normalise path separators to forward-slash for consistent matching.
            // `sanitise_entry_name` has already rewritten every `\` to `/`, so
            // this is the valid char-boundary slice and a no-op copy of `name`.
            let normalised = name.replace('\\', "/");
            let filename = last_component(&normalised).to_string();

            let entry = if filename == "manifest.json" {
                manifest_found = true;
                let value: Value = parse_manifest(&data)
                    .map_err(|e| PluginError::Archive(format!("invalid manifest.json: {e}")))?;
                parsed_manifest = Some(value.clone());
                KasirpkEntry::Manifest(value)
            } else if has_extension_ignore_ascii_case(&filename, ".lua") {
                KasirpkEntry::Script(filename.clone())
            } else if has_extension_ignore_ascii_case(&filename, ".sql") {
                KasirpkEntry::Migration(filename.clone())
            } else {
                KasirpkEntry::Other(filename.clone())
            };

            entries.push((name.clone(), entry));
            // The exact-name map keeps the LAST entry for a repeated name (the
            // pre-existing `HashMap::insert` behaviour); the filename index keeps
            // the FIRST, matching the linear scan it replaces. The index stores
            // the stored NAME, so every value it holds is a live key of
            // `entry_contents` and a lookup can never reach another entry's
            // bytes.
            filename_index
                .entry(filename)
                .or_insert_with(|| name.clone());
            entry_contents.insert(name, data);
        }

        if !manifest_found {
            return Err(PluginError::Archive(
                "missing manifest.json in .kasirpkg archive".into(),
            ));
        }

        Ok(Self {
            path,
            parsed_manifest,
            entries,
            entry_contents,
            filename_index,
        })
    }

    /// The file path this archive was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns a reference to the parsed `manifest.json`, if it was found.
    pub fn manifest(&self) -> Option<&Value> {
        self.parsed_manifest.as_ref()
    }

    /// Returns the names of all Lua script entries in the archive.
    pub fn scripts(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter_map(|(_, e)| match e {
                KasirpkEntry::Script(name) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Returns the names of all SQL migration entries in the archive.
    pub fn migrations(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter_map(|(_, e)| match e {
                KasirpkEntry::Migration(name) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Returns all entries in insertion order.
    pub fn entries(&self) -> &[(String, KasirpkEntry)] {
        &self.entries
    }

    /// The total number of entries in the archive.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the archive is empty (no entries at all).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Read the raw bytes of an entry by its filename (last path component).
    ///
    /// Returns `None` if no entry matches exactly.
    pub fn read_entry(&self, filename: &str) -> Option<&[u8]> {
        // Try exact match first
        if let Some(data) = self.entry_contents.get(filename) {
            return Some(data.as_slice());
        }
        // Fall back to matching on the last path component, via the index built
        // during parse. The scan is gone — but its answer is not: see
        // `filename_index` for the duplicate rule.
        //
        // The backslash rewrite is not decorative. Stored names are already
        // forward-slash only, but a `\`-separated QUERY must still resolve — the
        // old fallback compared last components AFTER rewriting `\` to `/`, so
        // `"scripts\\a.lua"` found `scripts/a.lua`. `last_component` alone
        // treats the backslash as an ordinary character, which would quietly
        // narrow what is findable.
        if filename.contains('\\') {
            let normalised = filename.replace('\\', "/");
            return self.lookup_filename(last_component(&normalised));
        }
        self.lookup_filename(last_component(filename))
    }

    /// Resolve a last-path-component name through `filename_index`.
    ///
    /// The index is built for every archive `from_reader` returns and records
    /// the FIRST entry per filename, so this lookup is deterministic. (An
    /// earlier length check fell back to a HashMap scan whenever the index was
    /// shorter than the content map — which is exactly the duplicate-filename
    /// case, so the documented first-wins rule was decided by hash order.)
    fn lookup_filename(&self, target: &str) -> Option<&[u8]> {
        if self.filename_index.is_empty() {
            // No index at all (an archive assembled by a path other than
            // from_reader): fall back to the pre-index scan so such a value
            // stays answerable. A non-empty index is authoritative even when
            // shorter than the content map — that is the duplicate case.
            return self
                .entry_contents
                .iter()
                .find(|(stored, _)| stored.rsplit(['/', '\\']).next() == Some(target))
                .map(|(_, data)| data.as_slice());
        }
        self.filename_index
            .get(target)
            .and_then(|stored| self.entry_contents.get(stored))
            .map(Vec::as_slice)
    }

    /// Read the raw bytes of an entry by its exact path inside the archive.
    ///
    /// Unlike `read_entry`, this does not fall back to filename matching.
    pub fn read_entry_exact(&self, exact_path: &str) -> Option<&[u8]> {
        self.entry_contents.get(exact_path).map(Vec::as_slice)
    }

    /// Extract all entries from the archive into a destination directory.
    ///
    /// Creates the destination directory if it doesn't exist. Maintains the
    /// directory structure from inside the archive for paths with `/` or `\`.
    pub fn extract_to(&self, dest: impl AsRef<Path>) -> Result<(), PluginError> {
        let dest = dest.as_ref();
        std::fs::create_dir_all(dest)?;
        // Canonicalise the destination so every written file can be verified to
        // remain inside it (PLG-01). Entry names are already sanitised at parse
        // time; this containment check is defense in depth for any future code
        // path that constructs an `KasirpkArchive` with raw names.
        let canonical_dest = std::fs::canonicalize(dest)?;

        for (name, data) in &self.entry_contents {
            let safe_name = sanitise_entry_name(name)?;
            let target_path = canonical_dest.join(&safe_name);
            if !target_path.starts_with(&canonical_dest) {
                return Err(PluginError::Archive(format!(
                    "entry '{name}' resolves outside the destination directory — rejected"
                )));
            }
            write_contained(&canonical_dest, &target_path, name, data)?;
        }

        Ok(())
    }

    /// Extract only the Lua scripts and SQL migrations (not other files) into
    /// subdirectories under `dest`.
    ///
    /// Creates `dest/scripts/` and `dest/migrations/` and writes the respective
    /// files there, flattening any directory structure.
    pub fn extract_scripts_and_migrations(
        &self,
        dest: impl AsRef<Path>,
    ) -> Result<(), PluginError> {
        let dest = dest.as_ref();
        std::fs::create_dir_all(dest)?;
        // Same PLG-01 boundary as `extract_to`: writes are verified
        // against the canonical destination, so a pre-existing
        // symlinked `scripts/` or `migrations/` cannot redirect the
        // extracted bytes outside `dest`.
        let canonical_dest = std::fs::canonicalize(dest)?;

        for (_, entry) in &self.entries {
            let (subdir, name) = match entry {
                KasirpkEntry::Script(name) => ("scripts", name),
                KasirpkEntry::Migration(name) => ("migrations", name),
                _ => continue,
            };
            if let Some(data) = self.read_entry(name) {
                let safe = sanitise_entry_name(name)?;
                let target_path = canonical_dest.join(subdir).join(safe);
                write_contained(&canonical_dest, &target_path, name, data)?;
            }
        }

        Ok(())
    }
}

/// Write one extracted entry under `canonical_dest`, refusing to
/// follow symlinks already inside the destination (PLG-01).
///
/// Entry names are sanitised at parse time, so the lexical target
/// path is inside `canonical_dest` — but that check cannot see a
/// pre-existing `link/` component (or a symlinked output directory)
/// pointing outside, which would make the write land outside while
/// the lexical path still starts with the destination. The
/// canonical parent is the authoritative boundary, and a symlink at
/// the target itself, dangling or not, is refused outright:
/// extraction creates regular files, it never follows links.
fn write_contained(
    canonical_dest: &Path,
    target_path: &Path,
    name: &str,
    data: &[u8],
) -> Result<(), PluginError> {
    if let Some(parent) = target_path.parent() {
        // Create the parent one component at a time, judging each
        // pre-existing component before creating anything beneath
        // it. `create_dir_all(parent)` first and canonicalising
        // afterwards refused correctly but too late: for
        // `link/sub/evil.lua` with `link` pointing outside, it had
        // already created `outside/sub` before the check ran.
        // A symlink component is resolved and must stay inside
        // `canonical_dest` (and name a directory) before the walk
        // continues from its target; a missing component is created
        // with `create_dir`, which fails rather than following if
        // the name was swapped in after the metadata check.
        let relative = parent.strip_prefix(canonical_dest).map_err(|_| {
            PluginError::Archive(format!(
                "entry '{name}' resolves outside the destination directory — rejected"
            ))
        })?;
        let mut current = canonical_dest.to_path_buf();
        for component in relative.components() {
            let std::path::Component::Normal(part) = component else {
                return Err(PluginError::Archive(format!(
                    "entry '{name}' resolves outside the destination directory — rejected"
                )));
            };
            current.push(part);
            match std::fs::symlink_metadata(&current) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    let resolved = std::fs::canonicalize(&current).map_err(|_| {
                        PluginError::Archive(format!(
                            "entry '{name}' resolves outside the destination directory — rejected"
                        ))
                    })?;
                    if !resolved.starts_with(canonical_dest) || !resolved.is_dir() {
                        return Err(PluginError::Archive(format!(
                            "entry '{name}' resolves outside the destination directory — rejected"
                        )));
                    }
                    current = resolved;
                }
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => {
                    return Err(PluginError::Archive(format!(
                        "entry '{name}' would extract through a non-directory in the destination — rejected"
                    )));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    std::fs::create_dir(&current)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        let canonical_parent = std::fs::canonicalize(parent)?;
        if !canonical_parent.starts_with(canonical_dest) {
            return Err(PluginError::Archive(format!(
                "entry '{name}' resolves outside the destination directory — rejected"
            )));
        }
    }
    // A pre-existing entry at the target must be a regular file:
    // a symlink would redirect the write outside the destination,
    // and a FIFO would block plain `fs::write` in `open` waiting
    // for a reader, hanging extraction on one planted pipe. Only
    // `NotFound` means "create it"; any other metadata failure is
    // surfaced, never read as absence.
    match std::fs::symlink_metadata(target_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(PluginError::Archive(format!(
                "entry '{name}' would overwrite a symlink in the destination — rejected"
            )));
        }
        Ok(meta) if !meta.is_file() => {
            return Err(PluginError::Archive(format!(
                "entry '{name}' would overwrite a non-regular file in the destination — rejected"
            )));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    // Open without following or blocking, closing the swap window
    // between the check above and the write: a target swapped for
    // a symlink after the check fails `O_NOFOLLOW` instead of
    // redirecting the bytes outside, and one swapped for a FIFO
    // fails `O_NONBLOCK` instead of hanging. Flag values are
    // spelled per-OS (no `libc` dependency in this crate, as in
    // `open_without_blocking`); unlisted Unixes fall back to the
    // pre-check plus the handle check below.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        const O_NOFOLLOW_NONBLOCK: i32 = 0x0100 | 0x0004;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NOFOLLOW_NONBLOCK: i32 = 0o400000 | 0o4000;
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly",
            target_os = "linux",
            target_os = "android"
        )))]
        const O_NOFOLLOW_NONBLOCK: i32 = 0;
        options.custom_flags(O_NOFOLLOW_NONBLOCK);
    }
    let mut file = options.open(target_path).map_err(|e| {
        PluginError::Archive(format!(
            "entry '{name}' cannot be written in the destination: {e}"
        ))
    })?;
    // Re-check on the opened handle before truncating: whatever
    // the path named by open time, only a regular file is written.
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(PluginError::Archive(format!(
            "entry '{name}' would overwrite a non-regular file in the destination — rejected"
        )));
    }
    // A multi-link regular file is the symlink escape without a
    // symlink: every lexical/canonical check sees a file inside
    // the destination, but truncating it in place rewrites the
    // same inode under any outside name it is hard-linked to.
    // Judged on the opened handle, so a target swapped for a hard
    // link after the pre-check above is refused before truncation
    // too. Extraction creates single-link files, so a legitimate
    // prior extraction never trips this. (Unix-only: std exposes
    // no stable link count on Windows, where the pre-check plus
    // `O_NOFOLLOW`-equivalent behaviour is the residual.)
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if opened.nlink() > 1 {
            return Err(PluginError::Archive(format!(
                "entry '{name}' would overwrite a hard-linked file in the destination — rejected"
            )));
        }
    }
    file.set_len(0)?;
    use std::io::Write as _;
    file.write_all(data)?;
    Ok(())
}

impl KasirpkArchive {
    /// Returns `true` if the archive contains any Lua script entries.
    pub fn has_scripts(&self) -> bool {
        self.entries.iter().any(|(_, e)| e.is_script())
    }

    /// Returns `true` if the archive contains any SQL migration entries.
    pub fn has_migrations(&self) -> bool {
        self.entries.iter().any(|(_, e)| e.is_migration())
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
