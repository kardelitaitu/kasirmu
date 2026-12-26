//! Encrypted kasir.mu data export/import format (`.kasirpkg`).
//!
//! # Format
//!
//! An `.kasirpkg` file is a binary envelope:
//!
//! 1. **JSON header** (`HEADER_LEN` = 512 bytes, space-padded) — format
//!    version, store name, app version, creation timestamp, feature-flag
//!    metadata, data types, and the encryption parameters (salt, nonce).
//!    No key material or row data lives here. Export FAILS if this
//!    metadata does not fit the block rather than truncating it into an
//!    archive that can never be opened (B46).
//! 2. **Compressed + encrypted payload** — the actual data rows are
//!    serialized to JSON, compressed with zstd, then encrypted with
//!    AES-256-GCM using a key derived from the user's password via
//!    Argon2id.
//!
//! # Security properties
//!
//! - Password is never stored — only the Argon2id salt is in the header.
//!   Because that salt is public, an empty password is not a weak key but
//!   no key: the file's own header lets anyone derive it. Export therefore
//!   REFUSES an empty or whitespace-only password (B50). Import
//!   deliberately still accepts one — archives written before that check
//!   must stay restorable.
//! - AES-256-GCM provides authenticated encryption (integrity +
//!   secrecy). Since format v2 the header block is bound in as
//!   additional authenticated data, so its fields cannot be rewritten
//!   undetected (B47). v1 archives predate that and remain readable,
//!   but their header is NOT authenticated: the parsed header therefore
//!   carries `header_authenticated`, derived from the format version, so a
//!   caller can label v1 metadata as unverified instead of presenting it as
//!   fact (M10b).
//! - zstd compression runs before encryption (optimal compression ratio).
//! - Each export uses a fresh random salt and random nonce.
//! - Import is BOUNDED (H4): the file size is capped before it is read,
//!   the payload is decoded through a zstd stream wrapped in a
//!   byte-limited reader, and every collection is row-capped. A crafted
//!   package therefore cannot expand without bound into memory.

use std::collections::HashMap;

use aead::{Aead, KeyInit, OsRng, Payload};
use aes_gcm::Aes256Gcm;
use aes_gcm::Nonce;
use argon2::Argon2;
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::CoreError;

// ── Constants ──────────────────────────────────────────────────────────

/// Current `.kasirpkg` format version.
///
/// v2 binds the plaintext header block into the AES-GCM tag as
/// additional authenticated data (B47); v1 left it unauthenticated.
/// Import still accepts v1 so backups taken before the fix stay
/// readable — export only ever writes v2.
const FORMAT_VERSION: u32 = 2;

/// Length of the plaintext header in bytes (space-padded).
const HEADER_LEN: usize = 512;

/// Argon2id parameters (tuned for < 1s on modern hardware).
const ARGON_MEMORY: u32 = 19456; // 19 MB
const ARGON_ITERATIONS: u32 = 2;
const ARGON_PARALLELISM: u32 = 1;

/// Salt length in bytes (16 = 128 bits).
const SALT_LEN: usize = 16;

/// AES-GCM nonce length (96 bits = 12 bytes).
const NONCE_LEN: usize = 12;

/// AES-256 key length (256 bits = 32 bytes).
const KEY_LEN: usize = 32;

// ── Import bounds (H4) ────────────────────────────────────────────────

/// Largest `.kasirpkg` file accepted on import: the 512-byte header block
/// plus the AES-GCM ciphertext, which is the compressed payload plus its
/// tag.
///
/// 64 MiB is two orders of magnitude above a real store's backup (a large
/// catalogue compresses to a few MiB) while keeping the ciphertext, its
/// decrypted copy and the decompression buffer inside a sane memory
/// envelope on a tablet. The check runs on the file's metadata, BEFORE
/// `fs::read` — a refused package costs no allocation of its own body.
pub const MAX_COMPRESSED_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Largest decompressed JSON payload accepted on import.
///
/// The zstd stream is decoded through `Read::take`, so a package whose
/// frames expand past this is refused WITHOUT ever materialising the
/// expansion — this is the zip-bomb defence, not a post-hoc length check.
pub const MAX_DECOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;

/// Largest number of rows accepted in any one collection.
///
/// The decompressed cap above already bounds the JSON text, but a payload
/// built from minimal rows (`null`, `{}`) still buys tens of millions of
/// `serde_json::Value` entries out of 256 MiB, each costing far more in
/// memory than its bytes in the file, and the import arms then walk them
/// row by row. One million rows per collection is far past any real store
/// and keeps the insertion phase bounded too.
pub const MAX_ROWS_PER_COLLECTION: usize = 1_000_000;

// ── Header types ──────────────────────────────────────────────────────

/// Metadata written at the start of every `.kasirpkg` file. It stays
/// plaintext (it carries no secrets) but from format v2 it is bound into
/// the AES-GCM tag, so it is authenticated rather than merely readable.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KasirpkgHeader {
    /// Format version: 1 = header unauthenticated, 2 = header bound as
    /// additional authenticated data. Export writes 2; import reads both.
    pub version: u32,
    /// Store name (from settings).
    pub store_name: String,
    /// kasir.mu version that created this export.
    pub app_version: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// Data types included (e.g. `["products", "categories"]`).
    pub data_types: Vec<String>,
    /// Argon2id salt (hex-encoded, 32 hex chars).
    pub salt: String,
    /// AES-GCM nonce (hex-encoded, 24 hex chars).
    pub nonce: String,
    /// Feature flags embedded as plaintext metadata.
    pub features: HashMap<String, String>,
    /// Whether this header block is authenticated, as opposed to merely
    /// readable.
    ///
    /// `true` only from format v2 on, where the padded header block is bound
    /// into the AES-GCM tag as additional authenticated data, so any edit to
    /// it fails decryption. `false` for a v1 archive: nothing protects
    /// `store_name`, `app_version`, `created_at`, `data_types` or
    /// `features`, so all of them may have been rewritten between export and
    /// import.
    ///
    /// A separate field on purpose — never inferred from [`Self::version`] by
    /// callers. The two answer different questions ("which layout?" vs "is
    /// this metadata trustworthy?"), and a same-named `bool` cannot be
    /// mistaken for the version number.
    ///
    /// DERIVED, never read from the file: exported headers omit it
    /// (`skip_serializing`) and [`import_kasirpkg`] overwrites whatever a
    /// hand-edited header JSON claims, so a v1 archive cannot promote itself
    /// by carrying `"header_authenticated": true`. `default` keeps header
    /// JSON written before this field existed deserialisable.
    #[serde(default, skip_serializing)]
    pub header_authenticated: bool,
}

// ── Payload types ─────────────────────────────────────────────────────

/// All data that can be exported from a kasir.mu store.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KasirpkgPayload {
    /// Product records.
    pub products: Vec<serde_json::Value>,
    /// Category records.
    pub categories: Vec<serde_json::Value>,
    /// Sale records. The CLI export loads each sale through `get_sale` so
    /// the payload carries its `lines`; other callers may supply headers with
    /// an empty `lines` array. Optional.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sales: Option<Vec<serde_json::Value>>,
    /// Customer records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub customers: Option<Vec<serde_json::Value>>,
    /// User records, exactly as the caller serialized them.
    ///
    /// This field is an opaque pass-through — `kasirmu-core` neither projects nor
    /// strips it. Both callers serialize `Store::list_users()` wholesale, whose
    /// SELECT includes `pin_hash` (`db/staff.rs:219`), so a package written by
    /// either lane DOES carry the staff PIN hashes. A previous comment here read
    /// "User records (no PIN hashes)"; that was false. Only the columns added by
    /// migration 130 (`national_id`, `national_id_hash`, `monthly_take_home_minor`,
    /// `tax_id`) are absent, because `list_users` never selects them — the pin is
    /// NOT in that group. Both import arms ignore the field and write `''`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub users: Option<Vec<serde_json::Value>>,
    /// Settings rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Vec<serde_json::Value>>,
}

/// The three bounds every import runs under.
///
/// Production always uses [`ImportLimits::default`], which is exactly the
/// public constants above. Tests build smaller ones so a zip bomb can be
/// proven with a megabyte instead of a gibibyte, and so the row cap can be
/// crossed with two rows instead of a million.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ImportLimits {
    /// Cap on the whole file (header + ciphertext), in bytes.
    pub compressed_bytes: u64,
    /// Cap on the decompressed JSON, in bytes.
    pub decompressed_bytes: u64,
    /// Cap on the rows of any one collection.
    pub rows_per_collection: usize,
}

impl Default for ImportLimits {
    fn default() -> Self {
        Self {
            compressed_bytes: MAX_COMPRESSED_PACKAGE_BYTES,
            decompressed_bytes: MAX_DECOMPRESSED_BYTES,
            rows_per_collection: MAX_ROWS_PER_COLLECTION,
        }
    }
}

/// Build the typed refusal for a crossed bound.
fn limit_error(limit: &str, actual: u64, cap: u64) -> CoreError {
    CoreError::PackageLimitExceeded {
        limit: limit.to_owned(),
        actual,
        cap,
    }
}

/// Refuse a package whose size is past [`MAX_COMPRESSED_PACKAGE_BYTES`].
///
/// A caller that reads a package off disk should call this with
/// `fs::metadata(path).len()` BEFORE `fs::read`: the parser can only refuse
/// an oversized buffer once the allocation has already happened, so the
/// cheap stat is the part that keeps a 4 GiB file from being loaded at all.
///
/// # Errors
///
/// [`CoreError::PackageLimitExceeded`] naming the compressed-size bound.
pub fn check_package_size(size: u64) -> Result<(), CoreError> {
    check_package_size_against(size, MAX_COMPRESSED_PACKAGE_BYTES)
}

fn check_package_size_against(size: u64, cap: u64) -> Result<(), CoreError> {
    if size > cap {
        return Err(limit_error("compressed package size (bytes)", size, cap));
    }
    Ok(())
}

/// Decode a zstd stream, refusing to produce more than `cap` bytes.
///
/// The decoder is wrapped in `Read::take(cap + 1)`, so libzstd itself is
/// never asked for more than one byte past the cap; the extra byte is what
/// tells a payload of exactly `cap` bytes apart from a larger one. Nothing
/// is appended to `out` once the cap would be crossed, so its length never
/// exceeds `cap` (its capacity only doubles up to the first power of two
/// above `cap`) — the bomb is refused instead of expanded.
fn decompress_bounded(compressed: &[u8], cap: u64) -> Result<Vec<u8>, CoreError> {
    use std::io::{ErrorKind, Read};

    let decoder = zstd::stream::read::Decoder::new(std::io::Cursor::new(compressed))
        .map_err(|e| CoreError::Internal(format!("zstd decompress: {e}")))?;
    let mut limited = decoder.take(cap.saturating_add(1));

    let mut out: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        match limited.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                let produced = out.len() as u64 + n as u64;
                if produced > cap {
                    return Err(limit_error(
                        "decompressed payload size (bytes)",
                        produced,
                        cap,
                    ));
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(CoreError::Internal(format!("zstd decompress: {e}"))),
        }
    }
    Ok(out)
}

/// Refuse a parsed payload whose collections are past the row cap.
///
/// Runs after the JSON is bounded by [`decompress_bounded`]; this second
/// gate exists because minimal rows cost far more as `serde_json::Value`
/// than as bytes, so a payload inside the byte cap can still be enormous
/// as a row set.
fn check_row_counts(payload: &KasirpkgPayload, cap: usize) -> Result<(), CoreError> {
    let collections: [(&str, usize); 6] = [
        ("products", payload.products.len()),
        ("categories", payload.categories.len()),
        ("sales", payload.sales.as_ref().map_or(0, Vec::len)),
        ("customers", payload.customers.as_ref().map_or(0, Vec::len)),
        ("users", payload.users.as_ref().map_or(0, Vec::len)),
        ("settings", payload.settings.as_ref().map_or(0, Vec::len)),
    ];
    for (name, rows) in collections {
        if rows > cap {
            return Err(limit_error(
                &format!("rows in the {name} collection"),
                rows as u64,
                cap as u64,
            ));
        }
    }
    Ok(())
}

// ── Export / Import functions ─────────────────────────────────────────

/// Export data into an encrypted `.kasirpkg` byte vector.
///
/// `password` is the user-chosen encryption password. `data_types` lists
/// the types of data included (for the plaintext header). `payload` is
/// the actual data to encrypt.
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
    // B50: an empty password is not a weak key, it is NO key. The key is
    // Argon2id(password, salt) and the salt is written into the plaintext
    // header, so anyone holding the file can derive the same empty-password
    // key without guessing anything. The desktop UI already refuses this
    // (the data-management screen requires >= 8 chars) but `kasirmu-cli
    // export-kasirpkg --password ""` passes clap — the arg must be present,
    // not non-empty — and reached here unchecked, as would any future
    // caller. A crypto-critical precondition belongs at the choke point
    // every caller must pass through, not in one screen's validation.
    //
    // import_kasirpkg deliberately keeps no such check: backups already
    // written with an empty password must stay restorable.
    if password.trim().is_empty() {
        return Err(CoreError::Validation {
            field: "password",
            message: "an encryption password is required; an empty password would leave the \
                      backup readable by anyone holding the file, because the Argon2id salt is \
                      stored in the header in the clear"
                .into(),
        });
    }

    // 1. Generate random salt and nonce.
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce_bytes);

    // 2. Derive AES-256 key via Argon2id.
    let mut key = [0u8; KEY_LEN];
    Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(
            ARGON_MEMORY,
            ARGON_ITERATIONS,
            ARGON_PARALLELISM,
            Some(KEY_LEN),
        )
        .map_err(|e| CoreError::Internal(format!("Argon2 params: {e}")))?,
    )
    .hash_password_into(password.as_bytes(), &salt, &mut key)
    .map_err(|e| CoreError::Internal(format!("Argon2 key derivation: {e}")))?;

    // 3. Serialize payload to JSON.
    let payload_json = serde_json::to_vec(payload)
        .map_err(|e| CoreError::Internal(format!("JSON serialize: {e}")))?;

    // 4. Compress with zstd.
    let compressed = zstd::encode_all(std::io::Cursor::new(&payload_json), 3)
        .map_err(|e| CoreError::Internal(format!("zstd compress: {e}")))?;

    // 5. Build the plaintext header BEFORE encrypting (B47): it is bound
    //    into the AES-GCM tag as additional authenticated data, so the
    //    metadata can no longer be rewritten undetected.
    let header = KasirpkgHeader {
        version: FORMAT_VERSION,
        store_name: store_name.to_owned(),
        app_version: app_version.to_owned(),
        created_at: chrono::Utc::now().to_rfc3339(),
        data_types,
        salt: hex::encode(salt),
        nonce: hex::encode(nonce_bytes),
        features,
        // This build only ever writes FORMAT_VERSION, whose step 6 below
        // binds the header into the tag, so its own header is authenticated.
        // The value is documentation, not file content: `skip_serializing`
        // keeps it out of the bytes, and import re-derives it anyway.
        header_authenticated: true,
    };

    let header_json = serde_json::to_vec(&header)
        .map_err(|e| CoreError::Internal(format!("header JSON: {e}")))?;

    // B46: the header is written into a fixed HEADER_LEN block. The old
    // code truncated header_json with `min(HEADER_LEN)` to fit, which
    // produced a file whose header block was invalid JSON — export()
    // returned Ok and the archive was permanently unopenable (silent
    // backup loss; ~12 enabled feature flags is enough to trip it).
    // Fail loudly instead: the CLI propagates this and writes no file.
    if header_json.len() > HEADER_LEN {
        return Err(CoreError::Internal(format!(
            "kasirpkg header is {} bytes, which exceeds the {HEADER_LEN}-byte limit; \
             shorten the store name or disable feature flags before exporting",
            header_json.len()
        )));
    }

    // Pad header to HEADER_LEN bytes.
    let mut header_padded = vec![b' '; HEADER_LEN];
    header_padded[..header_json.len()].copy_from_slice(&header_json);

    // 6. Encrypt with AES-256-GCM, authenticating the padded header block.
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| CoreError::Internal(format!("AES-GCM init: {e}")))?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            nonce,
            Payload {
                msg: compressed.as_ref(),
                aad: &header_padded,
            },
        )
        .map_err(|e| CoreError::Internal(format!("AES-GCM encrypt: {e}")))?;

    // 7. Concatenate header + ciphertext.
    let mut result = header_padded;
    result.extend_from_slice(&ciphertext);

    Ok(result)
}

/// Import data from an encrypted `.kasirpkg` byte slice.
///
/// Returns the header (plaintext metadata) and the decrypted payload.
///
/// The returned header carries [`KasirpkgHeader::header_authenticated`]:
/// `true` for a v2 package, whose header is bound into the tag, and `false`
/// for a v1 one, whose metadata nothing protects (M10b). Decryption proves
/// the payload is intact; it never proves the header is.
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
    import_kasirpkg_with_limits(data, password, ImportLimits::default())
}

/// [`import_kasirpkg`] with explicit bounds.
///
/// `pub(crate)` rather than public: the only reason it takes parameters is
/// that the sibling tests must prove the refusals with megabyte-scale
/// fixtures instead of gibibyte ones. Every production caller goes through
/// [`import_kasirpkg`] and therefore through the documented constants.
pub(crate) fn import_kasirpkg_with_limits(
    data: &[u8],
    password: &str,
    limits: ImportLimits,
) -> Result<(KasirpkgHeader, KasirpkgPayload), CoreError> {
    import_kasirpkg_inner(data, limits, |salt| {
        // Derive the AES-256 key via Argon2id (step 3 of the inner
        // import, after the header and salt have been validated).
        let mut key = [0u8; KEY_LEN];
        Argon2::new(
            argon2::Algorithm::Argon2id,
            argon2::Version::V0x13,
            argon2::Params::new(
                ARGON_MEMORY,
                ARGON_ITERATIONS,
                ARGON_PARALLELISM,
                Some(KEY_LEN),
            )
            .map_err(|e| CoreError::Internal(format!("Argon2 params: {e}")))?,
        )
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| CoreError::Internal(format!("Argon2 key derivation: {e}")))?;
        Ok(key)
    })
}

/// Fixed key the `fuzz` seam decrypts with. Public only so the fuzz
/// harness can build envelopes the seam will open; it is NOT a
/// production key (production keys are Argon2id-derived per package)
/// and the seam below only exists under the `fuzz` feature, which no
/// production build enables.
#[cfg(feature = "fuzz")]
pub const FUZZ_KASIRPKG_KEY: [u8; KEY_LEN] = [0x4b; KEY_LEN];

/// Fuzz-only import entry: the exact [`import_kasirpkg`] code path
/// (header parse, version/AAD rule, salt/nonce validation, AES-GCM
/// decrypt, bounded zstd decode, payload JSON, row caps) with two
/// substitutions that keep a fuzzer fast and the bounds reachable:
///
/// * the key is [`FUZZ_KASIRPKG_KEY`] instead of an Argon2id
///   derivation (~19 MiB / 2 iterations per input would cap the
///   fuzzer at a handful of executions per second, and arbitrary
///   ciphertext would still fail the GCM tag before ever reaching
///   the zstd/row-cap code), and
/// * the limits are small (256 KiB compressed, 256 KiB decompressed,
///   4096 rows per collection) so seed-sized inputs can cross every
///   cap instead of needing 64 MiB / 256 MiB / 1M-row fixtures.
///
/// Only compiled under the `fuzz` feature; never enable that feature
/// in a shipped build — a package encrypted to the fixed key above
/// would import without a password.
///
/// # Errors
///
/// Exactly the errors [`import_kasirpkg`] returns.
#[cfg(feature = "fuzz")]
pub fn fuzz_import_kasirpkg(data: &[u8]) -> Result<(KasirpkgHeader, KasirpkgPayload), CoreError> {
    import_kasirpkg_inner(
        data,
        ImportLimits {
            compressed_bytes: 256 * 1024,
            decompressed_bytes: 256 * 1024,
            rows_per_collection: 4096,
        },
        |_salt| Ok(FUZZ_KASIRPKG_KEY),
    )
}

/// The import itself, with key derivation injected. Production passes
/// the Argon2id derivation; the `fuzz` seam passes a fixed key. The
/// closure runs only after the header, version and salt/nonce have
/// been validated, so a malformed package costs no derivation.
fn import_kasirpkg_inner(
    data: &[u8],
    limits: ImportLimits,
    derive_key: impl FnOnce(&[u8]) -> Result<[u8; KEY_LEN], CoreError>,
) -> Result<(KasirpkgHeader, KasirpkgPayload), CoreError> {
    // 0. Bound the file BEFORE touching the header or the ciphertext. The
    //    cheaper metadata check belongs to the caller (`check_package_size`,
    //    called on `fs::metadata` before `fs::read`); this one covers every
    //    other path into the parser, including an in-memory length.
    check_package_size_against(data.len() as u64, limits.compressed_bytes)?;

    if data.len() < HEADER_LEN {
        return Err(CoreError::Internal("file too short: missing header".into()));
    }

    // 1. Parse header from first HEADER_LEN bytes.
    // Trim trailing spaces (padding) while preserving spaces inside JSON.
    let header_bytes = &data[..HEADER_LEN];
    let trimmed_len = header_bytes
        .iter()
        .rposition(|&b| b != b' ')
        .map_or(0, |pos| pos + 1);
    let mut header: KasirpkgHeader = serde_json::from_slice(&header_bytes[..trimmed_len])
        .map_err(|e| CoreError::Internal(format!("invalid header: {e}")))?;

    // B47: v1 archives never authenticated the header block, so they are
    // decrypted with empty AAD (GCM treats "no AAD" and a zero-length AAD
    // identically) and still open — users already hold v1 backups from
    // both the CLI and the desktop UI. v2 binds the padded header into
    // the tag. Any other version is rejected.
    //
    // M10b: the version also decides whether the header is authenticated,
    // and that verdict is DERIVED HERE, from the version just matched —
    // never from the header JSON. A v1 file is unauthenticated no matter
    // what its own text claims; decryption succeeding later authenticates
    // the PAYLOAD only, and must not be allowed to upgrade the header.
    let (aad, header_authenticated): (&[u8], bool) = match header.version {
        1 => (&[], false),
        FORMAT_VERSION => (&data[..HEADER_LEN], true),
        other => {
            return Err(CoreError::Internal(format!(
                "unsupported format version: {other} (expected {FORMAT_VERSION})"
            )));
        }
    };
    header.header_authenticated = header_authenticated;

    // 2. Decode salt and nonce.
    let salt = hex::decode(&header.salt)
        .map_err(|e| CoreError::Internal(format!("invalid salt hex: {e}")))?;
    let nonce_bytes = hex::decode(&header.nonce)
        .map_err(|e| CoreError::Internal(format!("invalid nonce hex: {e}")))?;

    if salt.len() != SALT_LEN || nonce_bytes.len() != NONCE_LEN {
        return Err(CoreError::Internal("invalid salt or nonce length".into()));
    }

    // 3. Derive the AES-256 key (Argon2id in production; injected so
    //    the fuzz seam can skip the derivation cost).
    let key = derive_key(&salt)?;

    // 4. Decrypt with AES-256-GCM.
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| CoreError::Internal(format!("AES-GCM init: {e}")))?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let compressed = cipher
        .decrypt(
            nonce,
            Payload {
                msg: &data[HEADER_LEN..],
                aad,
            },
        )
        .map_err(|_| {
            CoreError::Internal("decryption failed: wrong password or corrupt data".into())
        })?;

    // 5. Decompress with zstd THROUGH a byte-limited reader (H4). The
    //    decompressed payload is never materialised past the cap: a
    //    crafted package is refused at the bound, not after expanding.
    let decompressed = decompress_bounded(&compressed, limits.decompressed_bytes)?;

    // 6. Deserialize payload.
    let payload: KasirpkgPayload = serde_json::from_slice(&decompressed)
        .map_err(|e| CoreError::Internal(format!("JSON deserialize: {e}")))?;

    // 7. Bound the row counts (H4). The JSON is already bounded by step 5;
    //    this keeps a payload made of minimal rows from exhausting memory
    //    during insertion.
    check_row_counts(&payload, limits.rows_per_collection)?;

    Ok((header, payload))
}

#[cfg(test)]
#[path = "kasirpkg_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "kasirpkg_password_tests.rs"]
mod password_tests;

#[cfg(test)]
#[path = "kasirpkg_bounds_tests.rs"]
mod bounds_tests;
