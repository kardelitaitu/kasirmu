//! Fuzz target for encrypted `.kasirpkg` import
//! (`kasirmu_core::kasirpkg::import_kasirpkg`).
//!
//! The import path is: 512-byte JSON header -> version/AAD rule ->
//! salt/nonce hex -> Argon2id -> AES-256-GCM decrypt -> bounded zstd
//! decode -> payload JSON -> per-collection row caps. Fuzzing the raw
//! file bytes alone can only reach the header: arbitrary ciphertext
//! fails the GCM tag, so the zstd decoder and row caps — the bounds
//! that stop a crafted package expanding without limit — would never
//! execute, and every header-valid input would pay a full Argon2id
//! derivation (~19 MiB, 2 iterations).
//!
//! So this target drives the feature-gated seam
//! `kasirmu_core::kasirpkg::fuzz_import_kasirpkg` (the same import
//! code with a fixed key and small limits: 256 KiB compressed /
//! 256 KiB decompressed / 4096 rows) and builds envelopes around
//! arbitrary inner bytes, the same trick the bounded-import tests
//! use. Input grammar:
//!
//! * mode 0: the rest is a raw package, fed to the seam as-is
//!   (header parse, version, salt/nonce, tag failure, size cap).
//! * mode 1: the rest is plaintext; the harness zstd-compresses and
//!   encrypts it into a valid envelope (payload JSON + row caps).
//! * mode 2: the rest is already the compressed form; the harness
//!   encrypts it as-is (arbitrary zstd frames, expansion bombs).
//! * mode 3 (first byte exactly 3, so existing 0/1/2 seeds keep
//!   their meaning): the harness synthesises an otherwise-valid
//!   envelope of an exact total length at the seam's compressed
//!   cap, or just past it. The 128 KiB input cap below can never
//!   cross the seam's 256 KiB compressed cap, so without this mode
//!   the size bound that refuses an oversized package before the
//!   header or ciphertext is touched was the one import bound no
//!   fuzz input could reach. Byte 1 bit 0 picks at-cap (must
//!   import: the cap is inclusive) vs over-cap (must refuse with
//!   the typed limit error naming the compressed bound, exact cap
//!   and actual size); bit 1 picks format version 1 vs 2; byte 2
//!   (mod 64) is how far past the cap the over-cap package sits.
//!
//! Byte 1 picks the format version written into the header (1 = no
//! AAD, 2 = header bound as AAD, anything else = unsupported-version
//! refusal). The header the harness writes is otherwise well-formed;
//! mode 0 is where header mutations live.
//!
//! Oracle (strengthened 2026-12-29): the previous target only ran
//! assertions on `Ok` (row caps, `header_authenticated` derived from
//! the version) and discarded every `Err`. That passes a parser that
//! refuses valid packages, accepts an unsupported version, defaults
//! or swaps header fields, drops/truncates/swaps payload rows under
//! the caps, or turns a crossed cap into a generic error — as long
//! as nothing panics and the caps hold on the inputs it does accept.
//! The verdict is now checked exactly, both ways, against an
//! independent reference computed in the harness:
//!
//! * Unsupported version (any mode) must refuse.
//! * Mode 0: the header block is re-parsed independently (field
//!   types, duplicate known fields, salt/nonce hex shape and length,
//!   version in {1, 2}); a bad header must refuse. A good header is
//!   decrypted with the seam's fixed key in the harness — a tag
//!   failure must refuse, and a tag success feeds the plaintext
//!   oracle below. On `Ok` every header field must equal the file's
//!   header exactly, with `header_authenticated` derived from the
//!   version, never from a claim inside the header JSON.
//! * Modes 1/2 on `Ok`: every header field must equal the harness
//!   header exactly (no defaulting, no swapping).
//! * Plaintext oracle (mode 1 directly, mode 2 after the harness
//!   zstd-decodes under the same 256 KiB cap, mode 0 after harness
//!   decrypt + decode): the payload reference requires a JSON object
//!   with no duplicate known fields, `products`/`categories` present
//!   as arrays, `sales`/`customers`/`users`/`settings` absent, null,
//!   or arrays, every collection within the 4096-row cap and the
//!   materialised (last-wins) sale-lines count within 4096. A
//!   reference-invalid payload must refuse. Budget verdicts are
//!   exact too: a second counting parse in the harness charges
//!   every node the format spec charges (payload object,
//!   top-level keys, collection
//!   arrays or an optional arm's `null`, every row value and
//!   object key — duplicate keys per occurrence, so a repeated
//!   `lines` array charges the sale-lines budget again even
//!   though the materialised row keeps only the last one — while
//!   an unknown top-level arm is skipped uncharged beyond its
//!   key). A reference-valid payload whose exact node count
//!   crosses 16384 (the seam decompressed cap / 16) or whose
//!   exact sale-lines count crosses 4096 must refuse with the
//!   typed `PackageLimitExceeded` at cap + 1; which of the two
//!   caps is named depends on which crossing the document reaches
//!   first, so either cap is accepted. A reference-valid payload
//!   within both exact budgets must import at any size (a huge
//!   unknown arm, exactly 16384 nodes, exactly 4096 sale lines),
//!   and on any `Ok` each collection must equal the
//!   raw JSON field byte-for-value (absent/null optional = `None`,
//!   present array = `Some` of exactly those rows, order included).
//! * Mode 2: a zstd stream the harness cannot decode within the cap
//!   must refuse; one that decodes past the cap must refuse with
//!   `PackageLimitExceeded` at cap 262144.
//! * Mode 3: a valid envelope of exactly 262144 bytes must import
//!   with header/payload fidelity; the same envelope one or more
//!   bytes longer must refuse with `PackageLimitExceeded` naming
//!   the compressed bound at cap 262144 and the exact package
//!   length — size is judged before decryption, so a package that
//!   would otherwise import still refuses whole.
//!
//! Number boundaries are exact too: a number inside a known
//! collection that overflows `f64` (`1e999`, a 400-digit integer)
//! must refuse — probed 2026-12-29, the production bounded parser
//! refuses both rather than mapping a non-finite value to `Null`.
//!
//! Unknown arms are the mirror image (fixed 2026-12-30): production
//! skips an unknown payload/header field unmaterialised through
//! `IgnoredAny`, and that skip accepts what a `Value` parse refuses
//! — numbers outside `f64` range, invalid UTF-8 inside a string,
//! lone-surrogate escapes, deep nesting — so a newer writer's
//! extra arm does not brick an older reader. The reference below
//! therefore materialises only known fields and skips unknown
//! ones the same way; a whole-payload `Value` re-parse judged the
//! crash input of run 52735058408 (invalid UTF-8 under an unknown
//! arm) reference-invalid and panicked on a package production
//! rightly imports: a false crash masking real findings.
//!
//! Requires the `kasirmu-core-fuzz` feature (which enables
//! kasirmu-core's `fuzz` seam):
//!   `cargo fuzz run --features kasirmu-core-fuzz kasirpkg_import`
//! Seed corpus: `corpus/kasirpkg_import/`.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-core-fuzz")]
use aead::{Aead, KeyInit, Payload};
#[cfg(feature = "kasirmu-core-fuzz")]
use aes_gcm::Aes256Gcm;
#[cfg(feature = "kasirmu-core-fuzz")]
use kasirmu_core::CoreError;
#[cfg(feature = "kasirmu-core-fuzz")]
use kasirmu_core::kasirpkg::{
    FUZZ_KASIRPKG_KEY, KasirpkgHeader, KasirpkgPayload, fuzz_import_kasirpkg,
};
#[cfg(feature = "kasirmu-core-fuzz")]
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// The fixed 512-byte header block length of the format.
#[cfg(feature = "kasirmu-core-fuzz")]
const HEADER_LEN: usize = 512;
/// The seam's per-collection row cap (and shared sale-lines budget).
#[cfg(feature = "kasirmu-core-fuzz")]
const ROW_CAP: usize = 4096;
/// The seam's decompressed-size cap.
#[cfg(feature = "kasirmu-core-fuzz")]
const DECOMPRESSED_CAP: usize = 256 * 1024;
/// The seam's compressed-size cap: the whole package length
/// (header block + ciphertext), judged before the header parse.
#[cfg(feature = "kasirmu-core-fuzz")]
const COMPRESSED_CAP: usize = 256 * 1024;
/// The seam node budget: decompressed cap / 16 bytes per node.
#[cfg(feature = "kasirmu-core-fuzz")]
const NODE_CAP: u64 = 16_384;
/// Fallback must-import bound if the counting parse ever fails on
/// a reference-valid payload: at this size the node budget (16384)
/// and sale-lines budget (4096) cannot trip.
#[cfg(feature = "kasirmu-core-fuzz")]
const MUST_OK_MAX_PLAIN: usize = 8000;
/// Payload fields the bounded parser knows; duplicates of these are
/// refused, unknown fields are skipped.
#[cfg(feature = "kasirmu-core-fuzz")]
const PAYLOAD_FIELDS: [&str; 6] = [
    "products",
    "categories",
    "sales",
    "customers",
    "users",
    "settings",
];
/// Header fields the derived header parser knows (including the
/// derived `header_authenticated`, whose duplicate is also refused).
#[cfg(feature = "kasirmu-core-fuzz")]
const HEADER_FIELDS: [&str; 9] = [
    "version",
    "store_name",
    "app_version",
    "created_at",
    "data_types",
    "salt",
    "nonce",
    "features",
    "header_authenticated",
];

/// Wrap `compressed` in a well-formed envelope of the given format
/// version, encrypted to the seam's fixed key.
#[cfg(feature = "kasirmu-core-fuzz")]
fn envelope(version: u32, compressed: &[u8]) -> Vec<u8> {
    let header = serde_json::json!({
        "version": version,
        "store_name": "Fuzz Store",
        "app_version": "0.0.43",
        "created_at": "2026-12-26T00:00:00Z",
        "data_types": ["products"],
        // 16-byte salt / 12-byte nonce, hex — the lengths import demands.
        "salt": "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
        "nonce": "050505050505050505050505",
        "features": {},
    });
    let header_json = serde_json::to_vec(&header).expect("fixture header serializes");
    assert!(header_json.len() <= HEADER_LEN, "fixture header must fit");
    let mut padded = vec![b' '; HEADER_LEN];
    padded[..header_json.len()].copy_from_slice(&header_json);

    let cipher = Aes256Gcm::new_from_slice(&FUZZ_KASIRPKG_KEY).expect("fixed key length");
    let aad: &[u8] = if version == 1 { &[] } else { &padded };
    let nonce = aes_gcm::aead::array::Array::from([5u8; 12]);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: compressed,
                aad,
            },
        )
        .expect("encrypt fixture");
    let mut out = padded;
    out.extend_from_slice(&ciphertext);
    out
}

/// A valid envelope of exactly `total_len` bytes: the minimal
/// payload's zstd frame padded to size with a zstd skippable frame
/// (magic 0x184D2A50, which decoders step over), so the package
/// would import cleanly at any length the size bound admits and
/// length alone decides the verdict.
#[cfg(feature = "kasirmu-core-fuzz")]
fn envelope_of_exact_len(version: u32, total_len: usize) -> Vec<u8> {
    let plain = br#"{"products":[],"categories":[]}"#;
    let frame = zstd::encode_all(std::io::Cursor::new(&plain[..]), 3).expect("compress fixture");
    // Total = header block + compressed + 16-byte GCM tag.
    let compressed_len = total_len - HEADER_LEN - 16;
    assert!(compressed_len >= frame.len() + 8, "fixture must fit");
    let mut compressed = frame;
    let pad_len = compressed_len - compressed.len() - 8;
    compressed.extend_from_slice(&0x184D_2A50u32.to_le_bytes());
    compressed.extend_from_slice(&u32::try_from(pad_len).expect("pad fits u32").to_le_bytes());
    compressed.resize(compressed_len, 0);
    let package = envelope(version, &compressed);
    assert_eq!(package.len(), total_len, "exact-length fixture");
    package
}

/// The known top-level fields of a JSON object, materialised as
/// `Value`s, plus whether any known field was declared twice.
/// Unknown fields are skipped unmaterialised through `IgnoredAny`
/// — exactly production's skip, with its exact strictness (see
/// module docs): materialising an unknown arm would refuse
/// numbers, strings, and nesting production accepts, and the
/// reference would demand refusal of importable packages.
/// `None` when the bytes are not exactly one JSON object, a known
/// field's value is not a readable `Value` (production refuses
/// those too: known collections/rows are materialised, header
/// fields are typed), or trailing content follows the object.
#[cfg(feature = "kasirmu-core-fuzz")]
fn known_fields(
    bytes: &[u8],
    known: &[&str],
) -> Option<(serde_json::Map<String, serde_json::Value>, bool)> {
    use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, Visitor};

    struct KnownFields<'a> {
        known: &'a [&'a str],
    }
    struct FieldsVisitor<'a> {
        known: &'a [&'a str],
    }
    impl<'de> Visitor<'de> for FieldsVisitor<'_> {
        type Value = (serde_json::Map<String, serde_json::Value>, bool);
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a JSON object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut object = serde_json::Map::new();
            let mut duplicate_known = false;
            while let Some(key) = map.next_key::<String>()? {
                if self.known.contains(&key.as_str()) {
                    let value = map.next_value::<serde_json::Value>()?;
                    duplicate_known |= object.insert(key, value).is_some();
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok((object, duplicate_known))
        }
    }
    impl<'de> DeserializeSeed<'de> for KnownFields<'_> {
        type Value = (serde_json::Map<String, serde_json::Value>, bool);
        fn deserialize<D: serde::Deserializer<'de>>(
            self,
            deserializer: D,
        ) -> Result<Self::Value, D::Error> {
            deserializer.deserialize_map(FieldsVisitor { known: self.known })
        }
    }

    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let fields = KnownFields { known }.deserialize(&mut deserializer).ok()?;
    deserializer.end().ok()?;
    Some(fields)
}

/// The harness reference verdict for one decompressed payload.
#[cfg(feature = "kasirmu-core-fuzz")]
enum PayloadRef {
    /// Shape-valid and within the row and last-wins sale-lines
    /// caps; carries the raw JSON. Exact budget charges are
    /// counted separately before the verdict is checked.
    Valid(serde_json::Value),
    /// Must refuse (any error; a budget crossing reached before
    /// the invalidity is a typed refusal, also accepted).
    Invalid,
    /// A row or last-wins sale-lines cap is crossed; must refuse
    /// with the typed limit error (see the budget-refusal check
    /// for which cap may be named).
    CapCrossed,
}

#[cfg(feature = "kasirmu-core-fuzz")]
fn payload_reference(plain: &[u8]) -> PayloadRef {
    let Some((object, duplicate_known)) = known_fields(plain, &PAYLOAD_FIELDS) else {
        return PayloadRef::Invalid;
    };
    if duplicate_known {
        return PayloadRef::Invalid;
    }
    let object = &object;
    for required in ["products", "categories"] {
        match object.get(required) {
            Some(serde_json::Value::Array(rows)) => {
                if rows.len() > ROW_CAP {
                    return PayloadRef::CapCrossed;
                }
            }
            _ => return PayloadRef::Invalid,
        }
    }
    let mut sale_lines = 0usize;
    for optional in ["sales", "customers", "users", "settings"] {
        match object.get(optional) {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::Array(rows)) => {
                if rows.len() > ROW_CAP {
                    return PayloadRef::CapCrossed;
                }
                if optional == "sales" {
                    for sale in rows {
                        if let Some(lines) = sale.get("lines").and_then(serde_json::Value::as_array)
                        {
                            sale_lines += lines.len();
                        }
                    }
                }
            }
            Some(_) => return PayloadRef::Invalid,
        }
    }
    if sale_lines > ROW_CAP {
        return PayloadRef::CapCrossed;
    }
    PayloadRef::Valid(serde_json::Value::Object(object.clone()))
}

/// Exact budget charges for one payload, from a second parse that
/// charges what the format spec charges: the payload object and
/// every top-level key are nodes, a known collection array (or an
/// optional arm's `null`) is a node, every row value and object
/// key inside a known collection is a node — duplicate keys per
/// occurrence, so a repeated `lines` array charges the sale-lines
/// budget again even though the materialised row keeps only the
/// last one — and an unknown top-level arm is skipped uncharged
/// beyond its key. `None` when the counting parse itself fails
/// (wrong shape, overflow number, excess depth): the shape
/// reference already refuses those, and no budget verdict is
/// derived from a failed count.
#[cfg(feature = "kasirmu-core-fuzz")]
struct BudgetCounts {
    nodes: u64,
    sale_lines: usize,
}

#[cfg(feature = "kasirmu-core-fuzz")]
#[derive(Default)]
struct BudgetCounter {
    nodes: std::cell::Cell<u64>,
    sale_lines: std::cell::Cell<usize>,
}

#[cfg(feature = "kasirmu-core-fuzz")]
impl BudgetCounter {
    fn charge(&self) {
        self.nodes.set(self.nodes.get() + 1);
    }
}

/// What a counted value represents, for the sale-lines budget.
#[cfg(feature = "kasirmu-core-fuzz")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum CountContext {
    Generic,
    SaleRow,
    SaleLines,
}

#[cfg(feature = "kasirmu-core-fuzz")]
struct CountSeed {
    counter: std::rc::Rc<BudgetCounter>,
    context: CountContext,
}

#[cfg(feature = "kasirmu-core-fuzz")]
impl<'de> DeserializeSeed<'de> for CountSeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(CountVisitor {
            counter: self.counter,
            context: self.context,
        })
    }
}

#[cfg(feature = "kasirmu-core-fuzz")]
struct CountVisitor {
    counter: std::rc::Rc<BudgetCounter>,
    context: CountContext,
}

#[cfg(feature = "kasirmu-core-fuzz")]
impl<'de> Visitor<'de> for CountVisitor {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E: serde::de::Error>(self, _v: bool) -> Result<Self::Value, E> {
        self.counter.charge();
        Ok(())
    }

    fn visit_i64<E: serde::de::Error>(self, _v: i64) -> Result<Self::Value, E> {
        self.counter.charge();
        Ok(())
    }

    fn visit_u64<E: serde::de::Error>(self, _v: u64) -> Result<Self::Value, E> {
        self.counter.charge();
        Ok(())
    }

    fn visit_f64<E: serde::de::Error>(self, _v: f64) -> Result<Self::Value, E> {
        self.counter.charge();
        Ok(())
    }

    fn visit_str<E: serde::de::Error>(self, _v: &str) -> Result<Self::Value, E> {
        self.counter.charge();
        Ok(())
    }

    fn visit_string<E: serde::de::Error>(self, _v: String) -> Result<Self::Value, E> {
        self.counter.charge();
        Ok(())
    }

    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        self.counter.charge();
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        self.counter.charge();
        while seq
            .next_element_seed(CountSeed {
                counter: std::rc::Rc::clone(&self.counter),
                context: CountContext::Generic,
            })?
            .is_some()
        {
            if self.context == CountContext::SaleLines {
                self.counter
                    .sale_lines
                    .set(self.counter.sale_lines.get() + 1);
            }
        }
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        self.counter.charge();
        while let Some(key) = map.next_key::<String>()? {
            self.counter.charge();
            let context = if self.context == CountContext::SaleRow && key == "lines" {
                CountContext::SaleLines
            } else {
                CountContext::Generic
            };
            map.next_value_seed(CountSeed {
                counter: std::rc::Rc::clone(&self.counter),
                context,
            })?;
        }
        Ok(())
    }
}

/// One known collection: the array is a node, each row counts in
/// full (sale rows carry the `lines` context).
#[cfg(feature = "kasirmu-core-fuzz")]
struct CollectionCountSeed {
    counter: std::rc::Rc<BudgetCounter>,
    sales: bool,
}

#[cfg(feature = "kasirmu-core-fuzz")]
impl<'de> DeserializeSeed<'de> for CollectionCountSeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct CollectionCountVisitor {
            counter: std::rc::Rc<BudgetCounter>,
            sales: bool,
        }
        impl<'de> Visitor<'de> for CollectionCountVisitor {
            type Value = ();

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a collection of rows")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                self.counter.charge();
                while seq
                    .next_element_seed(CountSeed {
                        counter: std::rc::Rc::clone(&self.counter),
                        context: if self.sales {
                            CountContext::SaleRow
                        } else {
                            CountContext::Generic
                        },
                    })?
                    .is_some()
                {}
                Ok(())
            }
        }
        deserializer.deserialize_seq(CollectionCountVisitor {
            counter: self.counter,
            sales: self.sales,
        })
    }
}

/// An optional collection: `null` is one node, an array counts as
/// a collection.
#[cfg(feature = "kasirmu-core-fuzz")]
struct OptionalCollectionCountSeed {
    counter: std::rc::Rc<BudgetCounter>,
    sales: bool,
}

#[cfg(feature = "kasirmu-core-fuzz")]
impl<'de> DeserializeSeed<'de> for OptionalCollectionCountSeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct OptionalCollectionCountVisitor {
            counter: std::rc::Rc<BudgetCounter>,
            sales: bool,
        }
        impl<'de> Visitor<'de> for OptionalCollectionCountVisitor {
            type Value = ();

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an optional collection of rows")
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                self.counter.charge();
                Ok(())
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                self.counter.charge();
                Ok(())
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                CollectionCountSeed {
                    counter: self.counter,
                    sales: self.sales,
                }
                .deserialize(deserializer)
            }
        }
        deserializer.deserialize_option(OptionalCollectionCountVisitor {
            counter: self.counter,
            sales: self.sales,
        })
    }
}

/// Count the exact budget charges of one decompressed payload.
#[cfg(feature = "kasirmu-core-fuzz")]
fn count_payload_budgets(plain: &[u8]) -> Option<BudgetCounts> {
    struct PayloadCountSeed {
        counter: std::rc::Rc<BudgetCounter>,
    }
    impl<'de> DeserializeSeed<'de> for PayloadCountSeed {
        type Value = ();

        fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            struct PayloadCountVisitor {
                counter: std::rc::Rc<BudgetCounter>,
            }
            impl<'de> Visitor<'de> for PayloadCountVisitor {
                type Value = ();

                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("a kasirpkg payload object")
                }

                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                    self.counter.charge();
                    while let Some(key) = map.next_key::<String>()? {
                        self.counter.charge();
                        let counter = std::rc::Rc::clone(&self.counter);
                        match key.as_str() {
                            "products" | "categories" => {
                                map.next_value_seed(CollectionCountSeed {
                                    counter,
                                    sales: false,
                                })?;
                            }
                            "sales" => {
                                map.next_value_seed(OptionalCollectionCountSeed {
                                    counter,
                                    sales: true,
                                })?;
                            }
                            "customers" | "users" | "settings" => {
                                map.next_value_seed(OptionalCollectionCountSeed {
                                    counter,
                                    sales: false,
                                })?;
                            }
                            // Unknown arm: skipped uncharged beyond
                            // its key, as the format spec charges it.
                            _ => {
                                map.next_value::<IgnoredAny>()?;
                            }
                        }
                    }
                    Ok(())
                }
            }
            deserializer.deserialize_map(PayloadCountVisitor {
                counter: self.counter,
            })
        }
    }

    let counter = std::rc::Rc::new(BudgetCounter::default());
    let mut deserializer = serde_json::Deserializer::from_slice(plain);
    PayloadCountSeed {
        counter: std::rc::Rc::clone(&counter),
    }
    .deserialize(&mut deserializer)
    .ok()?;
    deserializer.end().ok()?;
    Some(BudgetCounts {
        nodes: counter.nodes.get(),
        sale_lines: counter.sale_lines.get(),
    })
}

/// A crossed row, sale-lines, or node budget must refuse with the
/// typed limit error at cap + 1. Which cap is named depends on
/// which crossing the document reaches first (a payload can cross
/// the node budget long before its 4097th row), so either the
/// 4096 row/sale-lines cap or the 16384 node cap is accepted —
/// but never a generic error, and never an `Ok`.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_typed_budget_refusal(
    result: &Result<(KasirpkgHeader, KasirpkgPayload), CoreError>,
    what: &str,
) {
    match result {
        Err(CoreError::PackageLimitExceeded { cap, actual, .. }) => {
            assert!(
                *cap == ROW_CAP as u64 || *cap == NODE_CAP,
                "{what} must name the 4096 or 16384 budget cap, got {cap}"
            );
            assert_eq!(*actual, cap + 1, "{what} must refuse at cap + 1");
        }
        other => panic!(
            "{what} must refuse with PackageLimitExceeded, got {:?}",
            other.as_ref().map(|_| "Ok").map_err(|e| e.to_string())
        ),
    }
}

/// On `Ok`, every collection must equal the raw JSON field exactly:
/// no dropped, truncated, swapped, defaulted, or reordered rows.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_payload_fidelity(payload: &KasirpkgPayload, raw: &serde_json::Value) {
    let object = raw.as_object().expect("reference payload is an object");
    for (name, rows) in [
        ("products", &payload.products),
        ("categories", &payload.categories),
    ] {
        assert_eq!(
            serde_json::Value::Array(rows.clone()),
            object[name],
            "{name} must equal the raw field exactly"
        );
    }
    for (name, rows) in [
        ("sales", &payload.sales),
        ("customers", &payload.customers),
        ("users", &payload.users),
        ("settings", &payload.settings),
    ] {
        match object.get(name) {
            None | Some(serde_json::Value::Null) => {
                assert!(rows.is_none(), "absent/null {name} must import as None")
            }
            Some(raw_rows) => assert_eq!(
                rows.as_ref()
                    .map(|rows| serde_json::Value::Array(rows.clone())),
                Some(raw_rows.clone()),
                "{name} must equal the raw field exactly"
            ),
        }
    }
}

/// The seam's small limits are part of its contract on any `Ok`,
/// whichever mode produced it.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_caps(payload: &KasirpkgPayload) {
    assert!(payload.products.len() <= ROW_CAP, "row cap crossed on Ok");
    assert!(payload.categories.len() <= ROW_CAP, "row cap crossed on Ok");
    for (collection, rows) in [
        ("sales", &payload.sales),
        ("customers", &payload.customers),
        ("users", &payload.users),
        ("settings", &payload.settings),
    ] {
        assert!(
            rows.as_ref().map_or(0, Vec::len) <= ROW_CAP,
            "{collection} row cap crossed on Ok"
        );
    }
    let sale_lines: usize = payload
        .sales
        .iter()
        .flatten()
        .filter_map(|sale| sale.get("lines").and_then(|lines| lines.as_array()))
        .map(Vec::len)
        .sum();
    assert!(sale_lines <= ROW_CAP, "sale-lines budget crossed on Ok");
}

/// Check one import result against the plaintext reference verdict.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_against_plaintext(
    result: &Result<(KasirpkgHeader, KasirpkgPayload), CoreError>,
    plain: &[u8],
) {
    match payload_reference(plain) {
        PayloadRef::Valid(raw) => {
            match count_payload_budgets(plain) {
                // Exact charges past a budget must refuse typed,
                // even when the materialised shape looks innocent
                // (duplicate `lines`/`a` keys collapse last-wins).
                Some(counts) if counts.nodes > NODE_CAP || counts.sale_lines > ROW_CAP => {
                    assert_typed_budget_refusal(result, "budget-crossed reference-valid payload");
                }
                // Within both exact budgets it must import at any
                // size: refusing a valid package is a lost restore.
                Some(_) => assert!(
                    result.is_ok(),
                    "reference-valid payload within exact budgets must import, got {:?}",
                    result.as_ref().err()
                ),
                None if plain.len() <= MUST_OK_MAX_PLAIN => assert!(
                    result.is_ok(),
                    "reference-valid payload of {} bytes must import, got {:?}",
                    plain.len(),
                    result.as_ref().err()
                ),
                None => {}
            }
            if let Ok((_, payload)) = result {
                assert_payload_fidelity(payload, &raw);
            }
        }
        PayloadRef::Invalid => {
            assert!(
                result.is_err(),
                "reference-invalid payload must refuse: {:?}",
                String::from_utf8_lossy(&plain[..plain.len().min(200)])
            );
        }
        PayloadRef::CapCrossed => {
            assert_typed_budget_refusal(result, "cap-crossed payload");
        }
    }
}

/// Harness zstd decode under the seam cap. `Err(true)` = decoded
/// past the cap (typed limit refusal), `Err(false)` = undecodable
/// stream (generic refusal).
#[cfg(feature = "kasirmu-core-fuzz")]
fn decode_bounded(compressed: &[u8]) -> Result<Vec<u8>, bool> {
    use std::io::Read;
    let decoder =
        zstd::stream::read::Decoder::new(std::io::Cursor::new(compressed)).map_err(|_| false)?;
    let mut out = Vec::new();
    decoder
        .take(DECOMPRESSED_CAP as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|_| false)?;
    if out.len() > DECOMPRESSED_CAP {
        return Err(true);
    }
    Ok(out)
}

/// Check one import result against the compressed-form reference:
/// undecodable or over-cap streams must refuse (over-cap with the
/// typed limit error), decodable ones defer to the plaintext oracle.
#[cfg(feature = "kasirmu-core-fuzz")]
fn check_against_compressed(
    result: &Result<(KasirpkgHeader, KasirpkgPayload), CoreError>,
    compressed: &[u8],
) {
    match decode_bounded(compressed) {
        Ok(plain) => check_against_plaintext(result, &plain),
        Err(true) => match result {
            Err(CoreError::PackageLimitExceeded { cap, .. }) => assert_eq!(
                *cap, DECOMPRESSED_CAP as u64,
                "decompressed cap must name 262144"
            ),
            other => panic!(
                "over-cap decompression must refuse with PackageLimitExceeded, got {:?}",
                other.as_ref().map(|_| "Ok").map_err(|e| e.to_string())
            ),
        },
        Err(false) => assert!(
            result.is_err(),
            "undecodable zstd stream must refuse, got Ok"
        ),
    }
}

/// On `Ok` in modes 1/2 the header must be the harness header
/// exactly — every field, no defaulting or swapping.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_harness_header(header: &KasirpkgHeader, version: u32) {
    assert_eq!(header.version, version, "header version fidelity");
    assert_eq!(header.store_name, "Fuzz Store", "store_name fidelity");
    assert_eq!(header.app_version, "0.0.43", "app_version fidelity");
    assert_eq!(
        header.created_at, "2026-12-26T00:00:00Z",
        "created_at fidelity"
    );
    assert_eq!(header.data_types, ["products"], "data_types fidelity");
    assert_eq!(
        header.salt, "0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b",
        "salt fidelity"
    );
    assert_eq!(header.nonce, "050505050505050505050505", "nonce fidelity");
    assert!(header.features.is_empty(), "features fidelity");
    assert_eq!(
        header.header_authenticated,
        version == 2,
        "header_authenticated must derive from the format version"
    );
}

/// Mode 0 reference: re-parse the raw header independently. `None`
/// means the package must refuse before decryption. `Some` carries
/// the raw header JSON plus the nonce bytes for harness decryption.
#[cfg(feature = "kasirmu-core-fuzz")]
fn raw_header_reference(package: &[u8]) -> Option<(serde_json::Value, Vec<u8>)> {
    if package.len() < HEADER_LEN {
        return None;
    }
    let header_block = &package[..HEADER_LEN];
    let trimmed_len = header_block
        .iter()
        .rposition(|&b| b != b' ')
        .map_or(0, |pos| pos + 1);
    let header_bytes = &header_block[..trimmed_len];
    let (object, duplicate_known) = known_fields(header_bytes, &HEADER_FIELDS)?;
    if duplicate_known {
        return None;
    }
    let value = serde_json::Value::Object(object);
    let object = value.as_object()?;
    // version: a u32, and only 1 or 2 are readable formats.
    let version = object.get("version")?.as_u64()?;
    if version > u64::from(u32::MAX) || !matches!(version, 1 | 2) {
        return None;
    }
    for field in ["store_name", "app_version", "created_at", "salt", "nonce"] {
        object.get(field)?.as_str()?;
    }
    let data_types = object.get("data_types")?.as_array()?;
    if !data_types.iter().all(|v| v.is_string()) {
        return None;
    }
    let features = object.get("features")?.as_object()?;
    if !features.values().all(|v| v.is_string()) {
        return None;
    }
    // header_authenticated, when claimed in the file, must still be
    // a bool for the header to parse; its value is never believed.
    if let Some(claimed) = object.get("header_authenticated") {
        claimed.as_bool()?;
    }
    let hex_bytes = |field: &str, hex_len: usize| -> Option<Vec<u8>> {
        let text = object.get(field)?.as_str()?;
        if text.len() != hex_len || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        (0..hex_len)
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
            .collect()
    };
    hex_bytes("salt", 32)?;
    let nonce = hex_bytes("nonce", 24)?;
    Some((value, nonce))
}

/// On `Ok` in mode 0 every header field must equal the file's
/// header exactly, with authentication derived from the version.
#[cfg(feature = "kasirmu-core-fuzz")]
fn assert_raw_header_fidelity(header: &KasirpkgHeader, raw: &serde_json::Value) {
    let object = raw.as_object().expect("reference header is an object");
    assert_eq!(
        u64::from(header.version),
        object["version"].as_u64().expect("version is a number"),
        "header version fidelity"
    );
    for (field, stored) in [
        ("store_name", &header.store_name),
        ("app_version", &header.app_version),
        ("created_at", &header.created_at),
        ("salt", &header.salt),
        ("nonce", &header.nonce),
    ] {
        assert_eq!(
            stored,
            object[field].as_str().expect("header field is a string"),
            "{field} fidelity"
        );
    }
    let raw_types: Vec<&str> = object["data_types"]
        .as_array()
        .expect("data_types is an array")
        .iter()
        .map(|v| v.as_str().expect("data_types entries are strings"))
        .collect();
    assert_eq!(header.data_types, raw_types, "data_types fidelity");
    let raw_features = object["features"]
        .as_object()
        .expect("features is an object");
    assert_eq!(header.features.len(), raw_features.len(), "features size");
    for (key, value) in raw_features {
        assert_eq!(
            header.features.get(key).map(String::as_str),
            value.as_str(),
            "features[{key}] fidelity"
        );
    }
    assert_eq!(
        header.header_authenticated,
        header.version == 2,
        "header_authenticated must derive from the version, never the file's claim"
    );
}

#[cfg(feature = "kasirmu-core-fuzz")]
fuzz_target!(|data: &[u8]| {
    if data.len() < 2 {
        return;
    }
    // Mode 3: compressed-cap boundary. The package is synthesised
    // at an exact length around the seam's 256 KiB cap, which no
    // admissible mode 0/1/2 input can reach (see the input cap
    // below), so the size bound itself is what is judged here.
    if data[0] == 3 {
        let over_cap = data[1] & 1 == 1;
        let version = if data[1] & 2 == 2 { 1 } else { 2 };
        let extra = usize::from(data.get(2).copied().unwrap_or(0) % 64);
        let total_len = if over_cap {
            COMPRESSED_CAP + 1 + extra
        } else {
            COMPRESSED_CAP
        };
        let package = envelope_of_exact_len(version, total_len);
        let result = fuzz_import_kasirpkg(&package);
        if over_cap {
            match &result {
                Err(CoreError::PackageLimitExceeded { limit, actual, cap }) => {
                    assert!(
                        limit.contains("compressed"),
                        "over-cap refusal must name the compressed bound, got {limit:?}"
                    );
                    assert_eq!(*cap, COMPRESSED_CAP as u64, "compressed cap value");
                    assert_eq!(
                        *actual, total_len as u64,
                        "compressed refusal must report the exact package length"
                    );
                }
                other => panic!(
                    "valid envelope of {total_len} bytes past the compressed cap must                      refuse with PackageLimitExceeded, got {:?}",
                    other.as_ref().map(|_| "Ok").map_err(|e| e.to_string())
                ),
            }
        } else {
            let (header, payload) = result.unwrap_or_else(|e| {
                panic!("valid envelope of exactly the compressed cap must import: {e}")
            });
            assert_harness_header(&header, version);
            assert_caps(&payload);
            assert!(
                payload.products.is_empty() && payload.categories.is_empty(),
                "at-cap fixture payload must import exactly"
            );
        }
        return;
    }
    // The seam's compressed cap is 256 KiB; cap the harness input
    // below it so mode 1/2 envelopes stay admissible and the inner
    // bounds (decompressed size, row count) are what refuse.
    if data.len() > 128 * 1024 {
        return;
    }
    let (mode, version_byte, rest) = (data[0] % 3, data[1], &data[2..]);
    let version = match version_byte % 4 {
        0 => 1,
        1 => 2,
        2 => 0,
        _ => u32::from(version_byte),
    };
    let package = match mode {
        0 => rest.to_vec(),
        1 => {
            let compressed = match zstd::encode_all(std::io::Cursor::new(rest), 3) {
                Ok(c) => c,
                Err(_) => return,
            };
            envelope(version, &compressed)
        }
        _ => envelope(version, rest),
    };

    let result = fuzz_import_kasirpkg(&package);
    if let Ok((_, payload)) = &result {
        assert_caps(payload);
    }

    match mode {
        0 => match raw_header_reference(&package) {
            None => assert!(
                result.is_err(),
                "raw package with an unreadable/unsupported header must refuse"
            ),
            Some((raw_header, nonce_bytes)) => {
                if let Ok((header, _)) = &result {
                    assert_raw_header_fidelity(header, &raw_header);
                }
                // Decrypt in the harness with the seam's fixed key:
                // a tag failure must refuse, a success defers to
                // the compressed-form oracle.
                let cipher =
                    Aes256Gcm::new_from_slice(&FUZZ_KASIRPKG_KEY).expect("fixed key length");
                let aad: &[u8] = if raw_header["version"] == 1 {
                    &[]
                } else {
                    &package[..HEADER_LEN]
                };
                let nonce = aes_gcm::aead::array::Array::try_from(&nonce_bytes[..])
                    .expect("reference nonce is 12 bytes");
                match cipher.decrypt(
                    &nonce,
                    Payload {
                        msg: &package[HEADER_LEN..],
                        aad,
                    },
                ) {
                    Ok(compressed) => check_against_compressed(&result, &compressed),
                    Err(_) => assert!(
                        result.is_err(),
                        "package whose tag fails under the seam key must refuse"
                    ),
                }
            }
        },
        _ if !matches!(version, 1 | 2) => assert!(
            result.is_err(),
            "unsupported format version {version} must refuse"
        ),
        1 => {
            if let Ok((header, _)) = &result {
                assert_harness_header(header, version);
            }
            check_against_plaintext(&result, rest);
        }
        _ => {
            if let Ok((header, _)) = &result {
                assert_harness_header(header, version);
            }
            check_against_compressed(&result, rest);
        }
    }
});

#[cfg(not(feature = "kasirmu-core-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-core-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-core-fuzz kasirpkg_import
});
