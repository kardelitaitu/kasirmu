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
//!   byte-limited reader, and the JSON is deserialised through a
//!   budgeted parser that refuses past the per-collection row cap,
//!   the nested sale-lines budget and a total node budget DURING the
//!   parse — minimal rows (`null`) cannot amplify a small package
//!   into tens of millions of materialised `Value`s first. A crafted
//!   package therefore cannot expand without bound into memory.
//!
//! Moved here from `kasirmu-core` on 2026-12-30 (core-ceiling extraction,
//! no behaviour change): the encrypted package format is export/import
//! machinery with no database access. `kasirmu_core::kasirpkg` keeps
//! `CoreError`-surface wrappers; errors here are [`ExportError`], whose
//! `PackageLimitExceeded` variant converts back to the identical
//! `CoreError` variant, so refusal kinds and messages are unchanged.

use std::collections::HashMap;

use aead::{Aead, KeyInit, Payload};
use aes_gcm::Aes256Gcm;
use argon2::Argon2;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::error::ExportError;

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
/// and keeps the insertion phase bounded too. The cap is enforced
/// DURING deserialisation (see `deserialize_payload_bounded`): the
/// parser refuses the row at cap + 1 without materialising it, and
/// the same budget covers the nested `lines` arrays of every sale in
/// the package combined.
pub const MAX_ROWS_PER_COLLECTION: usize = 1_000_000;

/// Decompressed bytes budgeted per JSON node (value or object key).
///
/// A minimal node (`null,`) is 5 bytes of JSON but a full
/// `serde_json::Value` in memory, so the byte cap alone permits
/// roughly 50M nodes out of 256 MiB. Budgeting one node per 16
/// decompressed bytes caps that amplification at a small multiple of
/// the decompressed size itself, while a real row — hundreds of
/// bytes carrying a couple of dozen nodes — stays far inside it.
const PAYLOAD_BYTES_PER_NODE: u64 = 16;

/// Largest number of JSON nodes accepted in one payload: the
/// decompressed cap divided by the per-node byte budget
/// (16,777,216 at the production caps). Enforced during
/// deserialisation, node by node, so a single row holding a huge
/// nested array is refused at the budget instead of after it has
/// been materialised.
pub const MAX_PAYLOAD_NODES: u64 = MAX_DECOMPRESSED_BYTES / PAYLOAD_BYTES_PER_NODE;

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
fn limit_error(limit: &str, actual: u64, cap: u64) -> ExportError {
    ExportError::PackageLimitExceeded {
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
/// [`ExportError::PackageLimitExceeded`] naming the compressed-size bound.
pub fn check_package_size(size: u64) -> Result<(), ExportError> {
    check_package_size_against(size, MAX_COMPRESSED_PACKAGE_BYTES)
}

fn check_package_size_against(size: u64, cap: u64) -> Result<(), ExportError> {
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
fn decompress_bounded(compressed: &[u8], cap: u64) -> Result<Vec<u8>, ExportError> {
    use std::io::{ErrorKind, Read};

    let decoder = zstd::stream::read::Decoder::new(std::io::Cursor::new(compressed))
        .map_err(|e| ExportError::Internal(format!("zstd decompress: {e}")))?;
    let mut limited = decoder.take(cap.saturating_add(1));

    let mut out: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024].into_boxed_slice();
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
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(ExportError::Internal(format!("zstd decompress: {e}"))),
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
fn check_row_counts(payload: &KasirpkgPayload, cap: usize) -> Result<(), ExportError> {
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

// ── Bounded payload deserialisation ───────────────────────────────────
//
// `serde_json::from_slice::<KasirpkgPayload>` materialises every
// `Value` in the payload before any row count can be checked, so a
// payload of minimal rows amplifies first and is refused afterwards
// — the memory has already been spent. The seeds below parse the
// same shape with three budgets enforced as the parser walks:
//
// * each top-level collection refuses the row at
//   `rows_per_collection + 1`, peeked with `IgnoredAny` so the
//   crossing row is never materialised;
// * the nested `lines` arrays of all sales share that same budget
//   (one sale inside the row cap could otherwise carry unbounded
//   lines);
// * every JSON node (value or object key) charges a total node
//   budget, so one row holding a huge nested array or object is
//   refused at the budget, node by node.
//
// A crossed budget is stored as the typed
// `ExportError::PackageLimitExceeded` and returned in place of the
// serde error, so callers keep the named-limit refusal shape.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// The three parse budgets and their running counts.
struct ParseBudget {
    /// Per-collection row cap; also the shared sale-lines budget.
    rows_cap: usize,
    /// Total JSON node cap.
    node_cap: u64,
    /// Nodes charged so far.
    nodes: Cell<u64>,
    /// Sale lines charged so far, across every sale.
    sale_lines: Cell<usize>,
    /// The first crossed bound, as the typed refusal to return.
    limit_error: RefCell<Option<ExportError>>,
}

impl ParseBudget {
    /// Record a crossed bound and return the serde error that stops
    /// the parse. The typed refusal is recovered by
    /// [`deserialize_payload_bounded`]; the serde message is only a
    /// carrier and is never shown when a limit was crossed.
    fn fail<E: de::Error>(&self, limit: String, actual: u64, cap: u64) -> E {
        let mut slot = self.limit_error.borrow_mut();
        if slot.is_none() {
            *slot = Some(limit_error(&limit, actual, cap));
        }
        E::custom("kasirpkg import limit exceeded")
    }

    /// Charge one JSON node against the total budget.
    fn charge_node<E: de::Error>(&self) -> Result<(), E> {
        let nodes = self.nodes.get() + 1;
        self.nodes.set(nodes);
        if nodes > self.node_cap {
            return Err(self.fail("payload JSON nodes".to_owned(), nodes, self.node_cap));
        }
        Ok(())
    }
}

/// What a `Value` being parsed represents, for the lines budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueContext {
    /// An ordinary value: only the node budget applies.
    Generic,
    /// A sale row: its `lines` array is budgeted.
    SaleRow,
    /// A sale's `lines` value: if it is an array, its elements
    /// charge the shared sale-lines budget.
    SaleLines,
}

/// A `serde_json::Value` parsed under the node (and lines) budget.
struct BoundedValueSeed {
    budget: Rc<ParseBudget>,
    context: ValueContext,
}

impl<'de> DeserializeSeed<'de> for BoundedValueSeed {
    type Value = serde_json::Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        deserializer.deserialize_any(BoundedValueVisitor {
            budget: self.budget,
            context: self.context,
        })
    }
}

struct BoundedValueVisitor {
    budget: Rc<ParseBudget>,
    context: ValueContext,
}

impl<'de> Visitor<'de> for BoundedValueVisitor {
    type Value = serde_json::Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(serde_json::Value::Bool(v))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(serde_json::Value::Number(v.into()))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(serde_json::Value::Number(v.into()))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(serde_json::Number::from_f64(v)
            .map_or(serde_json::Value::Null, serde_json::Value::Number))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(serde_json::Value::String(v.to_owned()))
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(serde_json::Value::String(v))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(serde_json::Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        self.budget.charge_node()?;
        let mut items = Vec::new();
        loop {
            if self.context == ValueContext::SaleLines
                && self.budget.sale_lines.get() >= self.budget.rows_cap
            {
                // Peek the crossing line without materialising it.
                if seq.next_element::<IgnoredAny>()?.is_some() {
                    let cap = self.budget.rows_cap;
                    return Err(self.budget.fail(
                        "rows in the sale lines collection".to_owned(),
                        cap as u64 + 1,
                        cap as u64,
                    ));
                }
                break;
            }
            let element = seq.next_element_seed(BoundedValueSeed {
                budget: Rc::clone(&self.budget),
                context: ValueContext::Generic,
            })?;
            match element {
                Some(value) => {
                    if self.context == ValueContext::SaleLines {
                        self.budget.sale_lines.set(self.budget.sale_lines.get() + 1);
                    }
                    items.push(value);
                }
                None => break,
            }
        }
        Ok(serde_json::Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        self.budget.charge_node()?;
        let mut object = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            // The key is a node too: many small keys amplify the
            // same way many small values do.
            self.budget.charge_node()?;
            let context = if self.context == ValueContext::SaleRow && key == "lines" {
                ValueContext::SaleLines
            } else {
                ValueContext::Generic
            };
            let value = map.next_value_seed(BoundedValueSeed {
                budget: Rc::clone(&self.budget),
                context,
            })?;
            object.insert(key, value);
        }
        Ok(serde_json::Value::Object(object))
    }
}

/// One top-level collection, row-capped during the parse.
struct CollectionSeed {
    budget: Rc<ParseBudget>,
    /// Collection name, for the refusal (`rows in the {name} collection`).
    name: &'static str,
    /// Whether rows are sales (their `lines` arrays are budgeted).
    sales: bool,
}

impl<'de> DeserializeSeed<'de> for CollectionSeed {
    type Value = Vec<serde_json::Value>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        deserializer.deserialize_seq(CollectionVisitor {
            budget: self.budget,
            name: self.name,
            sales: self.sales,
        })
    }
}

struct CollectionVisitor {
    budget: Rc<ParseBudget>,
    name: &'static str,
    sales: bool,
}

impl<'de> Visitor<'de> for CollectionVisitor {
    type Value = Vec<serde_json::Value>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a collection of rows")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        self.budget.charge_node()?;
        let mut rows = Vec::new();
        loop {
            if rows.len() >= self.budget.rows_cap {
                // Peek the crossing row without materialising it:
                // `IgnoredAny` skips its bytes, so the refusal costs
                // no allocation for the row it refuses.
                if seq.next_element::<IgnoredAny>()?.is_some() {
                    let cap = self.budget.rows_cap;
                    return Err(self.budget.fail(
                        format!("rows in the {} collection", self.name),
                        cap as u64 + 1,
                        cap as u64,
                    ));
                }
                break;
            }
            let row = seq.next_element_seed(BoundedValueSeed {
                budget: Rc::clone(&self.budget),
                context: if self.sales {
                    ValueContext::SaleRow
                } else {
                    ValueContext::Generic
                },
            })?;
            match row {
                Some(value) => rows.push(value),
                None => break,
            }
        }
        Ok(rows)
    }
}

/// An optional collection: absent and `null` both mean `None`, as
/// the derived `Option<Vec<_>>` field read them.
struct OptionalCollectionSeed {
    budget: Rc<ParseBudget>,
    name: &'static str,
    sales: bool,
}

impl<'de> DeserializeSeed<'de> for OptionalCollectionSeed {
    type Value = Option<Vec<serde_json::Value>>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        deserializer.deserialize_option(OptionalCollectionVisitor {
            budget: self.budget,
            name: self.name,
            sales: self.sales,
        })
    }
}

struct OptionalCollectionVisitor {
    budget: Rc<ParseBudget>,
    name: &'static str,
    sales: bool,
}

impl<'de> Visitor<'de> for OptionalCollectionVisitor {
    type Value = Option<Vec<serde_json::Value>>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("an optional collection of rows")
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        self.budget.charge_node()?;
        Ok(None)
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        CollectionSeed {
            budget: self.budget,
            name: self.name,
            sales: self.sales,
        }
        .deserialize(deserializer)
        .map(Some)
    }
}

/// The payload object itself, with the same field rules the derived
/// `Deserialize` applied: `products`/`categories` required, the
/// rest optional, duplicates refused, unknown fields skipped
/// (unmaterialised, through `IgnoredAny`).
struct PayloadSeed {
    budget: Rc<ParseBudget>,
}

impl<'de> DeserializeSeed<'de> for PayloadSeed {
    type Value = KasirpkgPayload;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        deserializer.deserialize_map(PayloadVisitor {
            budget: self.budget,
        })
    }
}

struct PayloadVisitor {
    budget: Rc<ParseBudget>,
}

impl<'de> Visitor<'de> for PayloadVisitor {
    type Value = KasirpkgPayload;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a kasirpkg payload object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        self.budget.charge_node()?;
        let mut products = None;
        let mut categories = None;
        let mut sales = None;
        let mut customers = None;
        let mut users = None;
        let mut settings = None;
        // Present-but-null optional arms are `Some(None)` here, so a
        // duplicate arm is still refused rather than overwritten.
        let mut seen: Vec<&'static str> = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            self.budget.charge_node()?;
            let budget = Rc::clone(&self.budget);
            match key.as_str() {
                "products" | "categories" => {
                    let name: &'static str = if key == "products" {
                        "products"
                    } else {
                        "categories"
                    };
                    if seen.contains(&name) {
                        return Err(de::Error::duplicate_field(name));
                    }
                    seen.push(name);
                    let rows = map.next_value_seed(CollectionSeed {
                        budget,
                        name,
                        sales: false,
                    })?;
                    if name == "products" {
                        products = Some(rows);
                    } else {
                        categories = Some(rows);
                    }
                }
                "sales" | "customers" | "users" | "settings" => {
                    let name: &'static str = match key.as_str() {
                        "sales" => "sales",
                        "customers" => "customers",
                        "users" => "users",
                        _ => "settings",
                    };
                    if seen.contains(&name) {
                        return Err(de::Error::duplicate_field(name));
                    }
                    seen.push(name);
                    let rows = map.next_value_seed(OptionalCollectionSeed {
                        budget,
                        name,
                        sales: name == "sales",
                    })?;
                    match name {
                        "sales" => sales = Some(rows),
                        "customers" => customers = Some(rows),
                        "users" => users = Some(rows),
                        _ => settings = Some(rows),
                    }
                }
                _ => {
                    // Unknown arm: skipped without materialising it.
                    // Its bytes are already bounded by the
                    // decompressed cap.
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(KasirpkgPayload {
            products: products.ok_or_else(|| de::Error::missing_field("products"))?,
            categories: categories.ok_or_else(|| de::Error::missing_field("categories"))?,
            sales: sales.flatten(),
            customers: customers.flatten(),
            users: users.flatten(),
            settings: settings.flatten(),
        })
    }
}

/// Deserialise the decompressed payload under the row, sale-lines
/// and node budgets. A crossed budget returns the typed
/// [`ExportError::PackageLimitExceeded`] naming the bound, with
/// `actual` at cap + 1 — the parse stopped at the bound instead of
/// materialising past it.
fn deserialize_payload_bounded(
    decompressed: &[u8],
    limits: ImportLimits,
) -> Result<KasirpkgPayload, ExportError> {
    let budget = Rc::new(ParseBudget {
        rows_cap: limits.rows_per_collection,
        node_cap: (limits.decompressed_bytes / PAYLOAD_BYTES_PER_NODE).max(1),
        nodes: Cell::new(0),
        sale_lines: Cell::new(0),
        limit_error: RefCell::new(None),
    });
    let mut deserializer = serde_json::Deserializer::from_slice(decompressed);
    let parsed = PayloadSeed {
        budget: Rc::clone(&budget),
    }
    .deserialize(&mut deserializer)
    .and_then(|payload| deserializer.end().map(|()| payload));
    match parsed {
        Ok(payload) => Ok(payload),
        Err(e) => Err(budget
            .limit_error
            .borrow_mut()
            .take()
            .unwrap_or_else(|| ExportError::Internal(format!("JSON deserialize: {e}")))),
    }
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
/// Returns [`ExportError::Validation`] if `password` is empty or all
/// whitespace, and `ExportError::Internal` if the header cannot fit or
/// encryption setup fails.
pub fn export_kasirpkg(
    password: &str,
    store_name: &str,
    app_version: &str,
    data_types: Vec<String>,
    features: HashMap<String, String>,
    payload: &KasirpkgPayload,
) -> Result<Vec<u8>, ExportError> {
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
        return Err(ExportError::Validation {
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
    rand::rng().fill_bytes(&mut salt);
    rand::rng().fill_bytes(&mut nonce_bytes);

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
        .map_err(|e| ExportError::Internal(format!("Argon2 params: {e}")))?,
    )
    .hash_password_into(password.as_bytes(), &salt, &mut key)
    .map_err(|e| ExportError::Internal(format!("Argon2 key derivation: {e}")))?;

    // 3. Serialize payload to JSON.
    let payload_json = serde_json::to_vec(payload)
        .map_err(|e| ExportError::Internal(format!("JSON serialize: {e}")))?;

    // 4. Compress with zstd.
    let compressed = zstd::encode_all(std::io::Cursor::new(&payload_json), 3)
        .map_err(|e| ExportError::Internal(format!("zstd compress: {e}")))?;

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
        .map_err(|e| ExportError::Internal(format!("header JSON: {e}")))?;

    // B46: the header is written into a fixed HEADER_LEN block. The old
    // code truncated header_json with `min(HEADER_LEN)` to fit, which
    // produced a file whose header block was invalid JSON — export()
    // returned Ok and the archive was permanently unopenable (silent
    // backup loss; ~12 enabled feature flags is enough to trip it).
    // Fail loudly instead: the CLI propagates this and writes no file.
    if header_json.len() > HEADER_LEN {
        return Err(ExportError::Internal(format!(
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
        .map_err(|e| ExportError::Internal(format!("AES-GCM init: {e}")))?;
    let nonce = aes_gcm::aead::array::Array::from(nonce_bytes);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: compressed.as_ref(),
                aad: &header_padded,
            },
        )
        .map_err(|e| ExportError::Internal(format!("AES-GCM encrypt: {e}")))?;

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
/// [`ExportError::PackageLimitExceeded`] when the package crosses one of
/// those bounds, and `ExportError::Internal` if decryption or decompression
/// fails (wrong password or corrupt data).
pub fn import_kasirpkg(
    data: &[u8],
    password: &str,
) -> Result<(KasirpkgHeader, KasirpkgPayload), ExportError> {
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
) -> Result<(KasirpkgHeader, KasirpkgPayload), ExportError> {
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
            .map_err(|e| ExportError::Internal(format!("Argon2 params: {e}")))?,
        )
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| ExportError::Internal(format!("Argon2 key derivation: {e}")))?;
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
pub fn fuzz_import_kasirpkg(data: &[u8]) -> Result<(KasirpkgHeader, KasirpkgPayload), ExportError> {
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
    derive_key: impl FnOnce(&[u8]) -> Result<[u8; KEY_LEN], ExportError>,
) -> Result<(KasirpkgHeader, KasirpkgPayload), ExportError> {
    // 0. Bound the file BEFORE touching the header or the ciphertext. The
    //    cheaper metadata check belongs to the caller (`check_package_size`,
    //    called on `fs::metadata` before `fs::read`); this one covers every
    //    other path into the parser, including an in-memory length.
    check_package_size_against(data.len() as u64, limits.compressed_bytes)?;

    if data.len() < HEADER_LEN {
        return Err(ExportError::Internal(
            "file too short: missing header".into(),
        ));
    }

    // 1. Parse header from first HEADER_LEN bytes.
    // Trim trailing spaces (padding) while preserving spaces inside JSON.
    let header_bytes = &data[..HEADER_LEN];
    let trimmed_len = header_bytes
        .iter()
        .rposition(|&b| b != b' ')
        .map_or(0, |pos| pos + 1);
    let mut header: KasirpkgHeader = serde_json::from_slice(&header_bytes[..trimmed_len])
        .map_err(|e| ExportError::Internal(format!("invalid header: {e}")))?;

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
            return Err(ExportError::Internal(format!(
                "unsupported format version: {other} (expected {FORMAT_VERSION})"
            )));
        }
    };
    header.header_authenticated = header_authenticated;

    // 2. Decode salt and nonce.
    let salt = hex::decode(&header.salt)
        .map_err(|e| ExportError::Internal(format!("invalid salt hex: {e}")))?;
    let nonce_bytes = hex::decode(&header.nonce)
        .map_err(|e| ExportError::Internal(format!("invalid nonce hex: {e}")))?;

    if salt.len() != SALT_LEN || nonce_bytes.len() != NONCE_LEN {
        return Err(ExportError::Internal("invalid salt or nonce length".into()));
    }

    // 3. Derive the AES-256 key (Argon2id in production; injected so
    //    the fuzz seam can skip the derivation cost).
    let key = derive_key(&salt)?;

    // 4. Decrypt with AES-256-GCM.
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|e| ExportError::Internal(format!("AES-GCM init: {e}")))?;
    let nonce = aes_gcm::aead::array::Array::try_from(&nonce_bytes[..])
        .map_err(|_| ExportError::Internal("invalid nonce length".into()))?;
    let compressed = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &data[HEADER_LEN..],
                aad,
            },
        )
        .map_err(|_| {
            ExportError::Internal("decryption failed: wrong password or corrupt data".into())
        })?;

    // 5. Decompress with zstd THROUGH a byte-limited reader (H4). The
    //    decompressed payload is never materialised past the cap: a
    //    crafted package is refused at the bound, not after expanding.
    let decompressed = decompress_bounded(&compressed, limits.decompressed_bytes)?;

    // 6. Deserialize payload through the budgeted parser: row caps,
    //    the nested sale-lines budget and the total node budget are
    //    refused DURING the parse, at cap + 1, so minimal rows cannot
    //    amplify into materialised `Value`s before a count runs.
    let payload = deserialize_payload_bounded(&decompressed, limits)?;

    // 7. Re-check the row counts as a belt-and-braces invariant on
    //    the parsed shape; the parser above is the refusal that
    //    bounds memory, this one can only fire if it regresses.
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
