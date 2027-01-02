/*
last audited 25-07-26 by RSA-Agent (modules-inventory slice A: repository verified)
crate: modules-inventory | status: SAFE | lint: CLEAN
findings: clean — currency and Sku parse fail-closed into validation errors, parameterized SQL
next: none | perf: N/A
*/
//! Inventory Repository — database queries for products, categories, and stock levels.

use crate::error::InventoryError;
use crate::models::{Product, ProductType};
use foundation::{Barcode, Currency, Money, Sku};
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespacedStore};
use rusqlite::Connection;

/// The inventory module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("inventory");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Canonicalise one product stamp to the UTC-millisecond form
/// every producer door writes, refusing a spelling that is not a
/// real RFC 3339 instant inside the canonical stamp space.
/// Blank means absent (the legacy `price_updated_at` default) and
/// canonicalises to the empty spelling. Shared by the repository
/// and DTO doors so the twins cannot drift on what a stamp is;
/// the offending field name is the error, and the raw value is
/// never echoed -- it is caller-controlled and may carry control
/// characters into logs and the wire.
pub(crate) fn canonical_product_stamp(
    field: &'static str,
    raw: &str,
) -> Result<String, &'static str> {
    if raw.trim().is_empty() {
        return Ok(String::new());
    }
    let parsed = chrono::DateTime::parse_from_rfc3339(raw).map_err(|_| field)?;
    let instant = parsed.with_timezone(&chrono::Utc);
    // The canonical form must stay inside the stamp space every
    // other door writes: an offset can push the UTC instant into
    // an expanded year (10000, or before 0000) whose spelling
    // sorts before every digit-year stamp, and a leap second
    // canonicalises to `:60`, which downstream readers such
    // as JS `Date` reject. Refuse both by field name.
    use chrono::Datelike;
    if !(0..=9999).contains(&instant.year()) || instant.timestamp_subsec_nanos() >= 1_000_000_000 {
        return Err(field);
    }
    let canonical =
        chrono::DateTime::from_timestamp_millis(instant.timestamp_millis()).unwrap_or(instant);
    Ok(canonical.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

/// Repository for inventory and product database operations.
///
/// Phase 3 P3.2: reaches the database through a [`NamespacedStore`] scoped to the
/// `inventory` namespace rather than a bare `&Connection`, so `get_product` is
/// checked against `modules/ownership.json` before it runs. `inventory` owns
/// `products` and declares no foreign read, so its embedded manifest
/// (Phase 4 P4.1) yields no grant.
pub struct InventoryRepository<'a> {
    ns: NamespacedStore<'a>,
}

impl<'a> InventoryRepository<'a> {
    /// Create a new `InventoryRepository` borrowing a SQLite connection.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve a product by ID.
    ///
    /// A well-formed id naming no row returns `Ok(None)`. A blank,
    /// whitespace-padded, control-bearing, or invisible-only id is
    /// refused instead:
    /// product ids are minted unpadded with no controls, so such a
    /// spelling can never exact-match a stored row, and answering
    /// `Ok(None)` would tell a caller holding a garbled spelling of
    /// an existing product that it does not exist. Same refusal
    /// shape as the sale-line SKU guards in the core checkout; interior
    /// plain space stays allowed so a stored legacy id carrying one
    /// can still exact-match. A stored row whose fields fall outside
    /// every producer door's grammar (negative/over-ceiling price or
    /// cost, blank/overlong/control-bearing/invisible-only name, overlong or
    /// invisible-only SKU, control-bearing or invisible-only barcode, non-positive or ceiling version, non-boolean flags, an
    /// `image_hash` outside the 16-lowercase-hex Hash16 grammar,
    /// or a blank/padded/control-bearing/invisible-only
    /// `category_id` /
    /// `default_supplier_id` reference, a control-bearing
    /// `brand` / `rack_location` / `unit` display field, or a
    /// garbled `created_at` / `updated_at` / `price_updated_at`
    /// stamp)
    /// likewise refuses rather than reading back as a sellable
    /// product. The id comparison pins `COLLATE BINARY`
    /// explicitly, the twin of the CRM customer lookup: the match
    /// must not loosen to whatever collation a rebuilt/restored
    /// table declares, or a case-variant spelling (`COLLATE
    /// NOCASE`) or a stored padded id (`COLLATE RTRIM`) would
    /// resolve the row — price included — that the exact spelling
    /// alone may name. A second row claiming the same id under
    /// another SQLite storage type (a BLOB carrying the id bytes,
    /// an integer/real whose cast spelling is the id) likewise
    /// refuses beside the text row: text equality never returns
    /// that twin, so without the claimant check the lookup would
    /// present the text row's price while another row claims the
    /// identity at a different one. A type-variant row with no
    /// text twin still resolves for no spelling. A second row
    /// claiming the returned product's barcode (verbatim or
    /// space-padded, which this mapper trims to the same scanner
    /// identity) likewise refuses: `uq_products_barcode` makes
    /// the barcode a global identity and the catalog batch door
    /// already refuses the pair, so forwarding one row here
    /// would present a price the scanner lookup may not resolve
    /// to. An absent barcode is claimed by nobody.
    pub fn get_product(&self, id: &str) -> Result<Option<Product>, InventoryError> {
        if id.trim().is_empty()
            || id.trim() != id
            || id.chars().any(char::is_control)
            || foundation::identity::is_blank_identity(id)
        {
            return Err(InventoryError::validation(
                "id",
                "product id must not be empty, whitespace-padded, control-bearing, or only invisible characters",
            ));
        }
        let rows = self.ns.own().query_try(
            "SELECT id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at, price_updated_at, track_serial, product_type, version, cost_minor, brand, rack_location, notes, unit, is_active, default_supplier_id, popularity_score, image_hash
             FROM products WHERE id = ?1 COLLATE BINARY LIMIT 2",
            rusqlite::params![id],
            Self::map_product_row,
        )?;
        // Identity uniqueness: `id` is the primary key, but a
        // restored/imported table rebuilt without constraints can
        // carry two rows under one id at different prices. Taking
        // the first row of an unordered SELECT would silently pick
        // whichever price SQLite scanned first; an ambiguous
        // identity must refuse instead. LIMIT 2 bounds the check:
        // a second row is all the evidence ambiguity needs.
        if rows.len() > 1 {
            return Err(InventoryError::validation(
                "id",
                "multiple products share this id; refusing to pick one",
            ));
        }
        // Type-variant claimant check, twin of the duplicate
        // guard above: the text equality cannot see a second row
        // whose id is stored as a BLOB carrying the id bytes or
        // as an integer/real whose cast spelling is the id (a
        // restored/imported table rebuilt without column
        // affinity), so that twin would claim the identity at a
        // different price unseen. `CAST(id AS TEXT)` names all
        // three spellings; the `typeof` arm keeps the text row
        // itself out of the claimant set, and the check only
        // refuses beside a row the lookup would present, so a
        // lone type-variant row still resolves for no spelling.
        if !rows.is_empty() {
            let type_variant_claimants: Vec<()> = self.ns.own().query(
                "SELECT id FROM products
                 WHERE typeof(id) <> 'text'
                   AND CAST(id AS TEXT) = ?1 COLLATE BINARY
                 LIMIT 1",
                rusqlite::params![id],
                |_row| Ok(()),
            )?;
            if !type_variant_claimants.is_empty() {
                return Err(InventoryError::validation(
                    "id",
                    "multiple products share this id; refusing to pick one",
                ));
            }
        }
        // Barcode-claimant check, twin of the duplicate-id guard
        // above and of the catalog batch door's duplicate-barcode
        // refusal (`map_products_to_dtos`): `uq_products_barcode`
        // makes the barcode a global scanner identity, but a
        // restored/imported table rebuilt without the unique
        // index can carry a second row claiming the same barcode
        // at a different price. The scanner lookup resolves
        // `barcode = ?` with `query_row`, whichever row it scans
        // first, so forwarding this row would present a price
        // (and a stock identity) the scan may not ring up.
        // `TRIM` catches the space-padded twin spelling, which
        // this mapper trims through `Barcode::new` to the same
        // identity; the id arm keeps the presented row itself
        // out of the claimant set (duplicate ids already refused
        // above), and an absent barcode is claimed by nobody, so
        // barcode-less products never collide. The barcode
        // itself is not echoed in the refusal.
        if let Some(product) = rows.first() {
            if let Some(barcode) = &product.barcode {
                let barcode_claimants: Vec<()> = self.ns.own().query(
                    "SELECT id FROM products
                     WHERE TRIM(barcode) = ?1 COLLATE BINARY
                       AND NOT (id = ?2 COLLATE BINARY)
                     LIMIT 1",
                    rusqlite::params![barcode.as_str(), id],
                    |_row| Ok(()),
                )?;
                if !barcode_claimants.is_empty() {
                    return Err(InventoryError::validation(
                        "barcode",
                        "multiple products share this barcode; refusing to pick one",
                    ));
                }
            }
        }
        Ok(rows.into_iter().next())
    }

    /// Map a `products` row into a [`Product`].
    ///
    /// Kept as a named helper so the namespace-checked `query` closure stays a
    /// one-liner while the fail-closed parsing (currency/SKU validation, the
    /// `product_type` swallow the comment below explains) stays readable.
    fn map_product_row(row: &rusqlite::Row<'_>) -> Result<Product, InventoryError> {
        let currency_str: String = row.get(4)?;
        let currency: Currency = currency_str
            .parse()
            .map_err(|_| InventoryError::validation("currency", "invalid currency code"))?;
        // A stored negative price is corrupt data: every write door
        // refuses one and the column carries `CHECK (price_minor
        // >= 0)`, but a restored/imported table rebuilt without
        // the CHECK can still carry it — the same reason the
        // boolean flags below are guarded despite their own
        // CHECKs. Forwarding it would hand the caller a sellable
        // product priced below zero; the DTO mapper in this crate
        // already refuses this shape by field name. Zero (free
        // item) stays legitimate.
        let price_minor: i64 = match row.get::<_, i64>(3)? {
            price if price < 0 => {
                return Err(InventoryError::validation(
                    "price_minor",
                    format!("price must be non-negative, got {price}"),
                ));
            }
            // Ceiling twin of the sign guard above: every write door
            // (create, update, snapshot sync-apply) refuses a price
            // above `MAX_MINOR_UNITS` (MONEY-BOUNDS) because a
            // crafted catalog price at i64::MAX poisons every later
            // qty multiplication and report, but the column CHECK
            // is only `price_minor >= 0`, so a restored/imported
            // row can still carry one. The boundary stays legitimate.
            price if price > foundation::money::MAX_MINOR_UNITS => {
                return Err(InventoryError::validation(
                    "price_minor",
                    format!(
                        "price {price} exceeds the maximum of {} minor units",
                        foundation::money::MAX_MINOR_UNITS
                    ),
                ));
            }
            price => price,
        };
        let sku_str: String = row.get(1)?;
        let sku = Sku::try_new(sku_str)
            .ok_or_else(|| InventoryError::validation("sku", "invalid SKU"))?;
        // Stored-SKU guard, twin of the stored-name guard below:
        // every producer door caps the SKU at 50 chars (core
        // create, PG create, snapshot sync-apply in both
        // engines), but `products.sku` is unconstrained TEXT
        // with no CHECK and the `Sku` newtype carries no length
        // cap, so a restored or imported row can still carry a
        // longer identity. Forwarding it hands back a sellable
        // product whose sales and stock deductions can never
        // propagate: the snapshot door on every other terminal
        // refuses the same SKU, so money and stock diverge
        // between terminals. The 50-char boundary (chars, not
        // bytes, like the write doors) stays legitimate.
        if sku.as_str().chars().count() > 50 {
            return Err(InventoryError::validation(
                "sku",
                format!(
                    "SKU must not exceed 50 characters, got {}",
                    sku.as_str().chars().count()
                ),
            ));
        }
        // Invisible-only SKU guard, twin of the DTO door: format
        // characters (zero-width space, BOM, soft hyphen, word
        // joiner) are neither whitespace nor controls, so
        // `Sku::try_new` passes a SKU built only from them;
        // forwarding it hands back a sellable product whose
        // stock/tax identity renders blank and visually
        // duplicates every other invisible-only spelling. A
        // visible character alongside format characters stays a
        // real, byte-exact identity.
        if foundation::identity::is_blank_identity(sku.as_str()) {
            return Err(InventoryError::validation(
                "sku",
                "stored SKU must not contain only invisible characters; refusing to forward a blank-rendering stock identity",
            ));
        }
        // Stored-name guard, same fail-closed shape as the price
        // arms above: every producer door (create, update,
        // snapshot sync-apply, PG create) refuses a blank name
        // and caps it at 255 chars, but `products.name` is
        // unconstrained TEXT with no CHECK, so a restored or
        // imported row can still carry either shape. Forwarding
        // a blank name hands the operator a sellable but
        // unidentifiable tile/receipt line — the wrong item,
        // price, and stock can be rung up under it — and an
        // overlong name breaks the receipt/grid layout every
        // producer already bounds. The 255-char boundary (chars,
        // not bytes, like the write doors) stays legitimate.
        let name: String = row.get(2)?;
        if name.trim().is_empty() {
            return Err(InventoryError::validation(
                "name",
                "product name must not be empty",
            ));
        }
        if name.chars().count() > 255 {
            return Err(InventoryError::validation(
                "name",
                format!(
                    "product name must not exceed 255 characters, got {}",
                    name.chars().count()
                ),
            ));
        }
        // Control-bearing-name guard, twin of the stored-barcode
        // guard below: the name is printed verbatim on receipts
        // and rendered on the POS grid, so an ESC byte in it is a
        // printer command (ESC p kicks the cash drawer) and a
        // newline forges an extra receipt line. No legitimate
        // catalog name carries a control character -- every
        // producer door trims the name it stores -- but
        // `products.name` is unconstrained TEXT, so a restored or
        // imported row can. Refuse by field name without echoing
        // the stored value; non-ASCII letters and interior plain
        // space stay legitimate.
        if name.chars().any(char::is_control) {
            return Err(InventoryError::validation(
                "name",
                "stored product name must not contain control characters; refusing to forward a name receipts print verbatim",
            ));
        }
        // Invisible-only stored-name guard, twin of the DTO
        // door: format characters are neither whitespace nor
        // controls, so the blank and control checks pass a name
        // built only from them, handing back a sellable product
        // whose tile/receipt line renders blank -- visually
        // identical to every other invisible-only spelling, so
        // the wrong item, price, and stock can be rung up under
        // it. A visible character alongside format characters
        // stays legitimate.
        if foundation::identity::is_blank_identity(&name) {
            return Err(InventoryError::validation(
                "name",
                "stored product name must not contain only invisible characters; refusing to forward a blank-rendering catalog name",
            ));
        }

        // A stored barcode `Barcode::new` rejects for control
        // characters must refuse, not read as absent
        // (AGENT3-2138-INVENTORY-BARCODE-LOSS-01): the barcode is
        // the scanner identity, so silently dropping it reports the
        // product as barcode-less while the row claims an identity
        // no scanner can match -- it can then be re-assigned to
        // another product and a scan rings up the wrong item,
        // price, and stock. Whitespace-only is the one rejection
        // that stays absent: the write path normalises it to
        // absent, so reader and writer keep one meaning for that
        // stored shape (pinned in repository_tests.rs). Padded
        // spellings trim through the same constructor.
        let barcode_str: Option<String> = row.get(6)?;
        let barcode = match barcode_str {
            None => None,
            Some(raw) if raw.trim().is_empty() => None,
            Some(raw) => Some(Barcode::new(raw).map_err(|_| {
                InventoryError::validation(
                    "barcode",
                    "stored barcode must not contain control characters",
                )
            })?),
        };
        // Invisible-only barcode twin of the SKU guard above:
        // `Barcode::new` trims whitespace and refuses controls,
        // but a barcode built only from format characters passes
        // and forwards a blank-rendering scanner identity no
        // scanner can match, visually duplicating every other
        // invisible-only spelling. Whitespace-only already read
        // as absent above; a visible character alongside format
        // characters stays legitimate.
        if let Some(barcode) = &barcode {
            if foundation::identity::is_blank_identity(barcode.as_str()) {
                return Err(InventoryError::validation(
                    "barcode",
                    "stored barcode must not contain only invisible characters; refusing to forward a blank-rendering scanner identity",
                ));
            }
        }

        // Two swallows were stacked on this column: `row.get(11)
        // .unwrap_or_else(|_| "retail")` turned a missing or unreadable column
        // into the literal string `retail`, which parses cleanly — the helper
        // would then faithfully report nothing wrong. Read it as Option<String>
        // and warn at the get, so a missing column, a NULL and a real 'retail'
        // stay three different outcomes.
        let ptype_stored: Option<String> = match row.get::<_, Option<String>>(11) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(
                    sku = %sku.as_str(),
                    error = %e,
                    operation = "InventoryRepository::get_product",
                    "products row has no readable product_type column; treating it as NULL"
                );
                None
            }
        };
        let product_type = ProductType::parse_stored_or_default(
            ptype_stored.as_deref(),
            sku.as_str(),
            "InventoryRepository::get_product",
        );

        // Stored image-hash guard, twin of the DTO door's slot-hash
        // guard in `product_dto`: the only writer parses every hash
        // through `Hash16` (exactly 16 lowercase hex) before
        // mirroring it into `products.image_hash`, because consumers
        // interpolate the hash into `{hash}.webp` filesystem paths
        // and image URLs. The column is unconstrained TEXT with no
        // CHECK, so a restored or imported row can carry a
        // traversal-shaped, uppercase, truncated, or blank hash;
        // forwarding it hands the caller a product whose image path
        // escapes the image cache. An absent (NULL) hash stays
        // legitimate. The hash itself is not echoed: it is
        // caller-controlled and may carry control characters into
        // logs. `image_hash` is index 21 (see the note in the
        // struct literal below).
        let image_hash: Option<String> = row.get(21)?;
        if let Some(hash) = &image_hash {
            if !kasirmu_core::db::Hash16::is_valid(hash) {
                return Err(InventoryError::validation(
                    "image_hash",
                    "stored image hash must be 16 lowercase hex characters; refusing to forward a hash consumers interpolate into image paths",
                ));
            }
        }

        // Stored reference-identity guard: `category_id` and
        // `default_supplier_id` are matched exactly downstream --
        // the category join and the category-tax resolver key on
        // `category_id` verbatim (a miss silently falls through
        // to the default tax rate and drops KDS category
        // routing), and supplier lookup keys on
        // `default_supplier_id` verbatim. Both columns are FKs,
        // so a blank, padded, or control-bearing spelling can
        // only arrive via a restored/imported row written with
        // FKs off; forwarding it hands back a sellable product
        // whose category tax and supplier silently resolve to
        // nothing. Refuse by field name without echoing the
        // stored value; absent (NULL) and canonical references
        // (including a legacy interior-space spelling) stay
        // legitimate. The invisible-only supplement
        // (`is_blank_identity`, twin of the DTO door) covers
        // format characters (zero-width space, BOM, soft hyphen,
        // word joiner), neither whitespace nor controls: a
        // reference built only from them renders blank and names
        // no category/supplier, so the category tax silently
        // falls through to the default rate. A visible character
        // alongside format characters stays a real, byte-exact
        // reference.
        let category_id: Option<String> = row.get(5)?;
        if foundation::validate_optional_identity_exact("category_id", category_id.as_deref())
            .is_err()
            || category_id
                .as_deref()
                .is_some_and(foundation::identity::is_blank_identity)
        {
            return Err(InventoryError::validation(
                "category_id",
                "stored category id must not be blank, padded, control-bearing, or only invisible characters; refusing to forward a reference no exact-match lookup can resolve",
            ));
        }
        let default_supplier_id: Option<String> = row.get(19)?;
        if foundation::validate_optional_identity_exact(
            "default_supplier_id",
            default_supplier_id.as_deref(),
        )
        .is_err()
            || default_supplier_id
                .as_deref()
                .is_some_and(foundation::identity::is_blank_identity)
        {
            return Err(InventoryError::validation(
                "default_supplier_id",
                "stored default supplier id must not be blank, padded, control-bearing, or only invisible characters; refusing to forward a reference no exact-match lookup can resolve",
            ));
        }

        // Stored display-field guard, twin of the DTO door:
        // `brand`, `rack_location`, and `unit` are single-line
        // display text in unconstrained TEXT columns. No producer
        // door mints a control character in them -- the UI inputs
        // are single-line -- but a restored/imported row (or a
        // sync-pulled payload written verbatim) can carry an ESC
        // or newline, and forwarding it hands back a sellable
        // product whose grid/rack/unit display is forged. Refuse
        // by field name without echoing the stored value; `notes`
        // is free text where newlines stay legitimate, as do
        // absent and ordinary values.
        let brand: Option<String> = row.get(14)?;
        let rack_location: Option<String> = row.get(15)?;
        let unit: Option<String> = row.get(17)?;
        for (field, value) in [
            ("brand", brand.as_deref()),
            ("rack_location", rack_location.as_deref()),
            ("unit", unit.as_deref()),
        ] {
            if value.is_some_and(|v| v.chars().any(char::is_control)) {
                return Err(InventoryError::validation(
                    field,
                    format!(
                        "stored {field} must not contain control characters; refusing to forward a forged display field"
                    ),
                ));
            }
        }

        // Stored-stamp guard: the three stamps are unconstrained
        // TEXT, so a restored/imported row can carry a garbled or
        // control-bearing spelling no producer door mints.
        // Forwarding it hands back a sellable product whose
        // stamps sort lexicographically among real instants and
        // parse as NaN in date consumers; canonicalise real
        // instants and refuse the rest by field name.
        let stamp = |field: &'static str, index: usize| -> Result<String, InventoryError> {
            let raw: String = row.get(index)?;
            canonical_product_stamp(field, &raw).map_err(|field| {
                InventoryError::validation(
                    field,
                    format!(
                        "stored {field} must be an RFC 3339 timestamp; refusing to forward a garbled stamp"
                    ),
                )
            })
        };
        let created_at = stamp("created_at", 7)?;
        let updated_at = stamp("updated_at", 8)?;
        let price_updated_at = stamp("price_updated_at", 9)?;

        Ok(Product {
            id: row.get(0)?,
            sku,
            name,
            price: Money {
                minor_units: price_minor,
                currency,
            },
            category_id,
            barcode,
            created_at,
            updated_at,
            price_updated_at,
            // Every remaining column propagates its read with `?`, never
            // `unwrap_or`. `track_serial`/`version`/`cost_minor` are
            // NOT NULL with schema defaults and the text columns are
            // nullable (NULL already reads as `None` through
            // `Option<String>`), so the old defaults never fired for
            // absence — only for corruption, where each invented a
            // plausible wrong answer: cost 0 (margin against a free
            // product), version 1 (the CAS token rewound), serial
            // tracking off, supplier/brand/rack/notes/unit dropped.
            // Same ruling as kasirmu-core's `row_to_product`; pinned
            // column-by-column in repository_tests.rs.
            track_serial: match row.get::<_, i64>(10)? {
                0 => false,
                1 => true,
                bad => {
                    return Err(InventoryError::validation(
                        "track_serial",
                        format!("0 or 1, got {bad}"),
                    ));
                }
            },
            product_type,
            // `version` is the optimistic-concurrency token, minted
            // at 1 (schema DEFAULT 1) and only incremented by write
            // doors; the column has no CHECK, so a stored 0 or
            // negative is corrupt (restored/imported row). Forwarding
            // a rewound token lets a stale writer CAS-match and
            // overwrite a newer price, and the next increment lands
            // back on a version another holder may already carry.
            // Refuse by field name like `cost_minor` below.
            version: match row.get::<_, i64>(12)? {
                version if version < 1 => {
                    return Err(InventoryError::validation(
                        "version",
                        format!("version must be positive, got {version}"),
                    ));
                }
                // Ceiling twin of the sign guard above: at
                // `i64::MAX` the token can never advance, because
                // every write door computes `version + 1` (the SQL
                // increment on update/image doors overflows as a
                // storage fault; the delete door's tombstone
                // version, computed in Rust, wraps in release and
                // loses conflict resolution to the last update,
                // resurrecting a deleted product at its old price
                // and stock). No producer mints the ceiling -- the
                // token only increments from 1 -- so a stored
                // `i64::MAX` is a restored/imported row.
                // `i64::MAX - 1` still has one representable
                // increment and stays legitimate.
                version if version == i64::MAX => {
                    return Err(InventoryError::validation(
                        "version",
                        "version must leave room for the next increment, got i64::MAX".to_string(),
                    ));
                }
                version => version,
            },
            // `cost_minor` has no schema CHECK and every write door
            // refuses a negative cost (COST-SIGN-01), so a stored
            // negative is corrupt data; forwarding it would read as
            // inflated margin downstream. Refuse by field name like
            // the currency/SKU arms above. Zero (unknown cost) is
            // legitimate.
            cost_minor: match row.get::<_, i64>(13)? {
                cost if cost < 0 => {
                    return Err(InventoryError::validation(
                        "cost_minor",
                        format!("cost must be non-negative, got {cost}"),
                    ));
                }
                // Ceiling twin of the sign guard, mirroring the
                // `price_minor` ceiling above: no write door applies
                // `MAX_MINOR_UNITS` to cost and the column has no
                // CHECK, so a crafted/restored row can carry a cost
                // at i64::MAX. Checkout freezes cost into
                // `sale_lines.cost_minor`, where COGS/margin
                // `SUM(cost * qty)` overflows. The boundary stays
                // legitimate.
                cost if cost > foundation::money::MAX_MINOR_UNITS => {
                    return Err(InventoryError::validation(
                        "cost_minor",
                        format!(
                            "cost {cost} exceeds the maximum of {} minor units",
                            foundation::money::MAX_MINOR_UNITS
                        ),
                    ));
                }
                cost => cost,
            },
            brand,
            rack_location,
            notes: row.get(16)?,
            unit,
            // `image_hash` is index 21, NOT 20: the SELECT puts `popularity_score`
            // at 20 and `image_hash` LAST. The pre-fix `row.get(20)` therefore read
            // the popularity score into this field and never touched the real
            // column.
            //
            // MEASURED, and it corrected the reporter's first reading: because the
            // score is REAL and the target is `Option<String>`, that read FAILS and
            // `.unwrap_or(None)` swallows it, so the field came back `None` (verified
            // RED: left `None`, right `Some("deadbeef")`) rather than carrying the
            // score. Both are wrong answers delivered silently; the exact flavour is
            // None here because of the type mismatch.
            //
            // Nothing caught it: the mapper is positional, and every fixture in
            // repository_tests.rs leaves BOTH columns unset, so the correct and
            // incorrect indices returned the same None.
            // PROPAGATES the read rather than defaulting to `1`. `.unwrap_or(1)` made a
            // failed column read report the product as ACTIVE — the permissive direction,
            // and the opposite of `track_serial` one field up, which defaults to `0`. The
            // mapper's own note at `image_hash` below records the general hazard: a failed
            // read here returns a silently wrong answer either way, so the only safe
            // default is one that cannot claim the product is sellable.
            is_active: match row.get::<_, i64>(18)? {
                0 => false,
                1 => true,
                bad => {
                    return Err(InventoryError::validation(
                        "is_active",
                        format!("0 or 1, got {bad}"),
                    ));
                }
            },
            default_supplier_id,
            image_hash,
        })
    }

    // `get_stock` and `adjust_stock_tx` were REMOVED here on 2026-09-29. Both read or wrote
    // `inventory.sku` / `inventory.low_stock_threshold`, columns the migrations do not carry
    // -- `repository_tests.rs` said so in a note promising tests "once the migration is
    // applied" -- and after `InventoryService`'s wrappers went, they had no caller either.
    // SQL that cannot run is not a plan, and unreachable code cannot be covered: the pair was
    // holding `modules-inventory` at 75.2% against a 76.0% floor. They arrive with the
    // migration, tests included, or not at all.
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
