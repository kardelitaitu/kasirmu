//! Product DTO mapping: `ProductWithDetails` rows to the wire
//! [`ProductDto`] shape, with tax-rate assignments resolved.
//!
//! Extracted from `kasirmu_bridge::products` and its tablet-native
//! duplicate in `apps/mobile-tauri/src/commands/products.rs`
//! (bridge/mobile ceiling bank, 2026-12-28): both shells carried the same
//! two mappers field-for-field, differing only in the error type
//! they wrapped the tax-rate read in. The mapping is inventory
//! domain logic, so it lives in the inventory module; the bridge
//! and the tablet shell keep their session-scoped doors and call
//! these bodies, converting the untouched
//! [`CoreError`](kasirmu_core::CoreError) through their existing
//! `From` impls (`BridgeError::Core` / `AppError::Core`), so the
//! wire error never moves.
//!
//! The DTO types themselves stay in `foundation::products_dto`
//! (specta derives live there); this module only maps onto them.

use foundation::products_dto::{MoneyDto, ProductDto, ProductImageDto};
use kasirmu_core::CoreError;
use kasirmu_core::db::{ProductWithDetails, Store};

/// Map a vec of `ProductWithDetails` to a `ProductDto` vec,
/// batch-loading tax assignments in ONE query instead of one
/// `get_product_tax_rates` call per product (N+1 catalog-load
/// pattern, PROD-12).
///
/// # Errors
///
/// Returns the store's [`CoreError`] when the tax-assignment batch
/// read fails; a failed read must not degrade into empty
/// `tax_rate_ids`, or checkout would price the items untaxed.
/// Also refuses a product whose price currency is not a valid
/// code rather than relabelling the price, an overlong SKU,
/// and a blank, overlong, or control-bearing name, a negative or
/// over-ceiling price or a negative or over-ceiling cost, a
/// non-finite/negative popularity score, or an image slot
/// outside 1..=5 / claimed twice / carrying a hash outside
/// the 16-lowercase-hex grammar, or an `image_hash` mirror
/// disagreeing with the slot-1 image, rather than laundering
/// any of them onto the wire (see `product_dto`), and a list
/// carrying two products under one id, one SKU, or one barcode
/// rather than forwarding an ambiguous catalog identity, and a
/// product carrying one tax rate assigned twice or under a
/// blank/padded/control-bearing/invisible-only id rather than
/// forwarding a catalog that would charge that tax twice or
/// silently fall
/// through to the category/default rate, and a product under a
/// blank/padded/control-bearing id rather than forwarding an
/// identity no exact-match door can resolve, and a product
/// under a blank/padded/control-bearing/invisible-only
/// `category_id` or
/// `default_supplier_id` reference rather than forwarding a
/// sellable entry whose category tax / supplier silently
/// resolve to nothing, a barcode that equals a different
/// product's SKU rather than forwarding one code that resolves
/// to different products at the scanner and typed-code doors,
/// a garbled `created_at` /
/// `price_updated_at` stamp, and a `category_id` whose joined
/// category name disagrees (one present, the other absent)
/// rather than forwarding an entry whose displayed category
/// and charged category tax diverge.
pub fn map_products_to_dtos(
    store: &Store<'_>,
    products: Vec<ProductWithDetails>,
) -> Result<Vec<ProductDto>, CoreError> {
    // Duplicate-identity guard, twin of the single-product door
    // (`InventoryRepository::get_product` refuses two stored rows
    // sharing one id): a restored/imported table rebuilt without
    // the primary key / tenant-SKU uniqueness, or a
    // caller-constructed list, can carry two sellable entries
    // under one id at different prices, one SKU under two ids, or
    // one barcode under two ids (`uq_products_barcode` is the
    // stored uniqueness the rebuilt table lost). Forwarding both
    // lets the operator pick the entry they see while checkout
    // resolves identity to whichever row its own lookup finds
    // first — for a barcode, the scanner doors' `query_row` — so
    // the charged price (and the stock deducted) can differ from
    // the displayed one. Refuse by field name before any tax
    // read; distinct identities stay legitimate, and an absent
    // barcode is not an identity many products share. The
    // duplicated identity itself is not echoed: this guard runs
    // before the per-product guards, so a duplicated
    // control-bearing id would otherwise reach logs and the
    // wire verbatim (forging log lines / terminal output), and
    // a duplicated overlong SKU/barcode would echo unbounded --
    // the same no-echo rule every other refusal here follows.
    let mut seen_ids = std::collections::HashSet::with_capacity(products.len());
    let mut sku_owners = std::collections::HashMap::with_capacity(products.len());
    let mut seen_barcodes = std::collections::HashSet::with_capacity(products.len());
    for pwd in &products {
        if !seen_ids.insert(pwd.product.id.as_str()) {
            return Err(CoreError::Validation {
                field: "id",
                message: "multiple products share one id; refusing to forward an ambiguous catalog"
                    .to_string(),
            });
        }
        if sku_owners
            .insert(pwd.product.sku.as_str(), pwd.product.id.as_str())
            .is_some()
        {
            return Err(CoreError::Validation {
                field: "sku",
                message:
                    "multiple products share one SKU; refusing to forward an ambiguous catalog"
                        .to_string(),
            });
        }
        if let Some(barcode) = &pwd.product.barcode
            && !seen_barcodes.insert(barcode.as_str())
        {
            return Err(CoreError::Validation {
                field: "barcode",
                message:
                    "multiple products share one barcode; refusing to forward an ambiguous catalog"
                        .to_string(),
            });
        }
    }
    // Cross-identity guard, twin of the duplicate guard above:
    // per-kind uniqueness does not stop one product's barcode
    // from equalling a different product's SKU, and no producer
    // door cross-checks the two kinds (create/update rely on the
    // per-kind unique indexes), so a restored/imported table or
    // a caller-constructed list can carry the collision. The
    // code-entry doors then resolve that one code to different
    // products depending on how it arrives: the scanner door
    // matches barcode only, while typed code entry matches
    // `sku == code || barcode == code` first-in-list, so the
    // same code can ring up either product's price and deduct
    // either product's stock. Refuse by field name before any
    // tax read, in either list order (hence the second pass);
    // the code itself is not echoed, as it is caller-controlled.
    // A barcode equalling its OWN product's SKU (the
    // internal-label convention) resolves to itself at every
    // door and stays legitimate.
    for pwd in &products {
        if let Some(barcode) = &pwd.product.barcode
            && let Some(owner_id) = sku_owners.get(barcode.as_str())
            && *owner_id != pwd.product.id.as_str()
        {
            return Err(CoreError::Validation {
                field: "barcode",
                message: "a product barcode equals a different product's SKU; refusing to forward a code that resolves to different products at the scanner and typed-code doors".to_string(),
            });
        }
    }
    let skus: Vec<String> = products
        .iter()
        .map(|pwd| pwd.product.sku.to_string())
        .collect();
    // Chunked tax read: the batch query binds one placeholder per
    // SKU, and SQLite caps bound variables (32,766 on the bundled
    // 3.4x, 999 before 3.32), so one unchunked read fails the
    // WHOLE catalog load once the catalog crosses the cap. 900
    // stays under even the pre-3.32 cap (the same conservative
    // bound the image-refs IN-list uses). Duplicate SKUs were
    // refused above, so each SKU lands in exactly one chunk and
    // merging the per-chunk maps cannot split one product's
    // assignments across chunks; per-SKU order is the query
    // ORDER BY within its single chunk.
    let mut tax_rates_by_sku: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for chunk in skus.chunks(900) {
        // Merge, never overwrite: `extend` would silently drop an
        // earlier chunk's assignments if a SKU ever repeated across
        // chunks (duplicate SKUs are refused above, so this is the
        // belt to that brace -- RS-A1009).
        for (sku, mut rate_ids) in store.get_product_tax_rates_batch(chunk)? {
            tax_rates_by_sku
                .entry(sku)
                .or_default()
                .append(&mut rate_ids);
        }
    }
    products
        .into_iter()
        .map(|pwd| {
            let sku = pwd.product.sku.to_string();
            let tax_rate_ids = tax_rates_by_sku.get(&sku).cloned().unwrap_or_default();
            product_dto(pwd, tax_rate_ids)
        })
        .collect()
}

/// Map one optional `ProductWithDetails` to an optional
/// `ProductDto`, resolving its tax-rate assignments.
///
/// # Errors
///
/// Returns the store's [`CoreError`] when the tax-assignment read
/// fails (see [`map_products_to_dtos`]), and refuses an invalid
/// price currency, an overlong SKU, a blank, overlong, or
/// control-bearing name,
/// a negative or over-ceiling price, a
/// negative or over-ceiling cost, a non-finite/negative
/// popularity score, an out-of-range /
/// duplicate image slot or an out-of-grammar image hash, an
/// `image_hash` mirror disagreeing
/// with the slot-1 image, one tax rate assigned twice
/// or under a noncanonical id, a blank/padded/control-bearing
/// product id, a noncanonical `category_id` /
/// `default_supplier_id` reference, or a `category_id` whose
/// joined category name disagrees the same way.
pub fn map_pwd_to_dto(
    store: &Store<'_>,
    pwd: Option<ProductWithDetails>,
) -> Result<Option<ProductDto>, CoreError> {
    let tax_rate_ids = match pwd {
        Some(ref p) => store.get_product_tax_rates(p.product.sku.as_str())?,
        None => vec![],
    };
    pwd.map(|pwd| product_dto(pwd, tax_rate_ids)).transpose()
}

/// Build the wire DTO for one product with pre-resolved tax-rate
/// assignment ids.
///
/// # Errors
///
/// Refuses with [`CoreError::Validation`] naming `id` when the
/// product id is blank, padded, control-bearing, or only
/// invisible characters, naming `sku` when it is over 50 chars
/// or only invisible characters, naming `barcode` when it is
/// only invisible characters, naming `name` when it is blank, over
/// 255 chars, control-bearing, or only invisible characters, naming `price` when it is
/// negative or over the money ceiling, naming `cost_minor`
/// when it is negative or over the money ceiling, naming
/// `popularity_score` when it is non-finite or negative, naming
/// `images` when an image slot is outside 1..=5, claimed
/// twice, or carrying a hash outside the 16-lowercase-hex
/// grammar, naming `image_hash` when the mirror disagrees with
/// the slot-1 image assignment, naming `tax_rate_ids` when one
/// tax rate is assigned more than once or under a
/// blank/padded/control-bearing/invisible-only id, naming
/// `category_id` / `default_supplier_id` when either reference
/// is blank, padded, control-bearing, or only invisible
/// characters, naming `category` when the
/// category id and joined category name disagree or the joined
/// name is blank, control-bearing, or only invisible
/// characters, naming `brand` / `rack_location` / `unit` when a
/// single-line display field is control-bearing, and naming
/// `currency`
/// when the price currency bytes are not a valid currency code,
/// and naming `created_at` / `price_updated_at` when either
/// stamp is not a real RFC 3339 instant.
/// The
/// store read path parses currency fail-closed, so this shape
/// arrives only through a caller-constructed
/// `ProductWithDetails`; the previous `unwrap_or("USD")` silently
/// relabelled such a price as USD, which misprices the product in
/// whatever currency it actually carried
/// (INVENTORY-DTO-CURRENCY-FALLBACK-01).
fn product_dto(
    pwd: ProductWithDetails,
    tax_rate_ids: Vec<String>,
) -> Result<ProductDto, CoreError> {
    // Noncanonical-identity guard, twin of the repository lookup
    // door (`InventoryRepository::get_product` refuses the same
    // spellings): product ids are minted unpadded with no controls
    // and matched exactly downstream, but `products.id` is
    // unconstrained TEXT, so a restored/imported row (or a
    // caller-constructed input) can carry a blank, padded, or
    // control-bearing id. Forwarding it puts a sellable tile on the
    // wire whose identity no exact-match door can resolve — and a
    // padded twin (`" p1 "`) evades the batch duplicate guard,
    // which compares ids verbatim, so one catalog can carry two
    // entries for one identity at different prices. The id itself
    // is not echoed: it is caller-controlled and may carry control
    // characters into logs and the wire. A legacy interior-space id
    // stays legitimate, as at the repository door. The
    // invisible-only supplement (`is_blank_identity`, twin of the
    // CRM/terminal/loyalty doors) covers format characters
    // (zero-width space, BOM, soft hyphen, word joiner), which are
    // neither whitespace nor controls: an id built only from them
    // renders blank and visually duplicates every other
    // invisible-only spelling at a different price, while the
    // batch duplicate guard compares verbatim and cannot see the
    // collision. A visible character alongside format characters
    // stays a real, byte-exact identity.
    if foundation::validate_identity_exact("id", &pwd.product.id).is_err()
        || foundation::identity::is_blank_identity(&pwd.product.id)
    {
        return Err(CoreError::Validation {
            field: "id",
            message: "product id must not be blank, padded, control-bearing, or only invisible characters; refusing to forward a catalog identity no exact-match door can resolve".to_string(),
        });
    }
    // Noncanonical-reference guard, twin of the repository
    // door's stored-reference guard: `category_id` and
    // `default_supplier_id` are matched exactly downstream --
    // the category-tax resolver keys on `category_id` verbatim
    // (a miss silently falls through to the default tax rate
    // and drops KDS category routing), and supplier lookup keys
    // on `default_supplier_id` verbatim, which this mapper also
    // puts on the wire. Both columns are FKs, so a blank,
    // padded, or control-bearing spelling arrives only via a
    // restored/imported row (or a caller-constructed input);
    // forwarding it puts a sellable entry on the wire whose
    // category tax and supplier silently resolve to nothing.
    // The values themselves are not echoed: they are
    // caller-controlled and may carry control characters into
    // logs and the wire. Absent references and a legacy
    // interior-space spelling stay legitimate. The
    // invisible-only supplement (`is_blank_identity`, twin of
    // the id guard above) covers format characters (zero-width
    // space, BOM, soft hyphen, word joiner), which are neither
    // whitespace nor controls: a reference built only from them
    // renders blank, names no category/supplier any exact-match
    // lookup can find, and visually duplicates every other
    // invisible-only spelling while the category tax silently
    // falls through to the default rate. A visible character
    // alongside format characters stays a real, byte-exact
    // reference.
    if foundation::validate_optional_identity_exact(
        "category_id",
        pwd.product.category_id.as_deref(),
    )
    .is_err()
        || pwd
            .product
            .category_id
            .as_deref()
            .is_some_and(foundation::identity::is_blank_identity)
    {
        return Err(CoreError::Validation {
            field: "category_id",
            message: "product category id must not be blank, padded, control-bearing, or only invisible characters; refusing to forward a catalog entry whose category tax cannot resolve".to_string(),
        });
    }
    if foundation::validate_optional_identity_exact(
        "default_supplier_id",
        pwd.product.default_supplier_id.as_deref(),
    )
    .is_err()
        || pwd
            .product
            .default_supplier_id
            .as_deref()
            .is_some_and(foundation::identity::is_blank_identity)
    {
        return Err(CoreError::Validation {
            field: "default_supplier_id",
            message: "product default supplier id must not be blank, padded, control-bearing, or only invisible characters; refusing to forward a catalog entry whose supplier cannot resolve".to_string(),
        });
    }
    // Category mirror-agreement guard, twin of the image_hash
    // mirror guard below: `category_name` is the LEFT JOIN display
    // twin of `category_id`, and this mapper forwards only the
    // name, while checkout resolves category tax from the id
    // alone (`resolve_best_tax_rates_for_sku_at` reads
    // `products.category_id` and `category_taxes` without touching
    // the `categories` row). A restored/imported row whose
    // category was deleted with FKs off (id present, joined name
    // absent) would render uncategorised on the grid while the
    // till still charges the deleted category's tax; the reverse
    // shape (name present, id absent, caller-constructed only)
    // displays a category whose tax can never resolve and
    // silently falls through to the default rate. Refuse by field
    // name; linked (both present) and unlinked (both absent)
    // products stay legitimate.
    if pwd.product.category_id.is_some() != pwd.category_name.is_some() {
        return Err(CoreError::Validation {
            field: "category",
            message: "product category id and category name must agree; refusing to forward a catalog entry whose displayed category and charged category tax can diverge".to_string(),
        });
    }
    // Category-name content guard, companion to the agreement
    // guard above: presence agreement alone forwards a joined
    // name that is blank, built only from invisible format
    // characters (zero-width space, BOM, soft hyphen, word
    // joiner -- neither whitespace nor controls, so no trim or
    // control check sees them), or control-bearing. The wire
    // category is what the grid renders while checkout charges
    // tax by `category_id`, so a blank-rendering name displays
    // uncategorised under a charged category, and an ESC or
    // newline in it reaches display/receipt surfaces verbatim.
    // A restored/imported categories row (or a caller-constructed
    // input) can carry any of these; refuse by field name
    // without echoing the value. A visible character alongside
    // format characters stays legitimate.
    if let Some(category_name) = &pwd.category_name
        && (foundation::identity::is_blank_identity(category_name)
            || category_name.chars().any(char::is_control))
    {
        return Err(CoreError::Validation {
                field: "category",
                message: "product category name must not be blank, control-bearing, or only invisible characters; refusing to forward a catalog entry whose displayed category renders blank or forged".to_string(),
            });
    }
    // Control-bearing display-field guard, twin of the
    // category-name guard above: `brand`, `rack_location`, and
    // `unit` are single-line display text forwarded to the wire
    // verbatim (grid brand cell, rack code, unit of measure). No
    // producer door mints a control character in them -- the UI
    // inputs are single-line -- but a restored/imported row, a
    // sync-pulled payload written verbatim, or a caller-constructed
    // input can carry an ESC or newline that forges grid rows and
    // reaches display surfaces verbatim. Refuse by field name
    // without echoing the value. `notes` is free text where
    // newlines are legitimate and is deliberately not guarded;
    // absent and ordinary values stay legitimate.
    for (field, value) in [
        ("brand", pwd.product.brand.as_deref()),
        ("rack_location", pwd.product.rack_location.as_deref()),
        ("unit", pwd.product.unit.as_deref()),
    ] {
        if value.is_some_and(|v| v.chars().any(char::is_control)) {
            return Err(CoreError::Validation {
                field,
                message: format!(
                    "product {field} must not contain control characters; refusing to forward a forged display field"
                ),
            });
        }
    }
    // Stored-SKU guard, twin of the stored-name guard below:
    // every producer door caps the SKU at 50 chars (core create,
    // PG create, snapshot sync-apply in both engines), but
    // `products.sku` is unconstrained TEXT with no CHECK and the
    // `Sku` newtype carries no length cap, so a restored or
    // imported row (or a caller-constructed input) can still
    // carry a longer identity. Forwarding it puts a sellable
    // catalog entry on the wire whose sales and stock deductions
    // can never propagate: the snapshot door on every other
    // terminal refuses the same SKU, so money and stock diverge
    // between terminals. The 50-char boundary (chars, not bytes,
    // like the write doors) stays legitimate. The SKU itself is
    // not echoed: it is caller-controlled and the error reaches
    // logs and the wire.
    if pwd.product.sku.as_str().chars().count() > 50 {
        return Err(CoreError::Validation {
            field: "sku",
            message: format!(
                "product SKU must not exceed 50 characters, got {}",
                pwd.product.sku.as_str().chars().count()
            ),
        });
    }
    // Invisible-only SKU/barcode guard, twin of the id guard
    // above: the `Sku`/`Barcode` constructors trim whitespace and
    // refuse controls, but format characters are neither, so a
    // stored SKU or barcode built only from them (zero-width
    // space, BOM, soft hyphen, word joiner) forwards as a
    // blank-rendering stock/tax/scanner identity that visually
    // duplicates every other invisible-only spelling while
    // resolving by its exact invisible spelling. Refuse by field
    // name without echoing the value; a visible character
    // alongside format characters stays legitimate, and an absent
    // barcode is not an identity.
    if foundation::identity::is_blank_identity(pwd.product.sku.as_str()) {
        return Err(CoreError::Validation {
            field: "sku",
            message: "product SKU must not contain only invisible characters; refusing to forward a blank-rendering stock identity".to_string(),
        });
    }
    if let Some(barcode) = &pwd.product.barcode
        && foundation::identity::is_blank_identity(barcode.as_str())
    {
        return Err(CoreError::Validation {
                field: "barcode",
                message: "product barcode must not contain only invisible characters; refusing to forward a blank-rendering scanner identity".to_string(),
            });
    }
    // Stored-name guard, same fail-closed shape as the money
    // guards below: every producer door (create, update,
    // snapshot sync-apply, PG create) refuses a blank name and
    // caps it at 255 chars, but `products.name` is
    // unconstrained TEXT with no CHECK, so a restored or
    // imported row (or a caller-constructed input) can still
    // carry either shape. Forwarding a blank name puts a
    // sellable but unidentifiable tile/receipt line on the
    // wire — the wrong item, price, and stock can be rung up
    // under it — and an overlong name breaks the receipt/grid
    // layout every producer already bounds. The 255-char
    // boundary (chars, not bytes, like the write doors) stays
    // legitimate.
    if pwd.product.name.trim().is_empty() {
        return Err(CoreError::Validation {
            field: "name",
            message: "product name must not be empty".to_string(),
        });
    }
    if pwd.product.name.chars().count() > 255 {
        return Err(CoreError::Validation {
            field: "name",
            message: format!(
                "product name must not exceed 255 characters, got {}",
                pwd.product.name.chars().count()
            ),
        });
    }
    // Control-bearing-name guard, twin of the repository door's
    // stored-name guard: the wire name is what the grid renders
    // and the receipt prints verbatim, so an ESC byte in it is a
    // printer command (ESC p kicks the cash drawer) and a newline
    // forges an extra receipt line. No legitimate catalog name
    // carries a control character, but a restored/imported row
    // (or a caller-constructed input) can. Refuse by field name
    // without echoing the stored value; non-ASCII letters and
    // interior plain space stay legitimate.
    if pwd.product.name.chars().any(char::is_control) {
        return Err(CoreError::Validation {
            field: "name",
            message: "product name must not contain control characters; refusing to forward a name receipts print verbatim".to_string(),
        });
    }
    // Invisible-only name guard, twin of the SKU/barcode guard
    // above: format characters are neither whitespace nor
    // controls, so the blank and control checks pass a name
    // built only from them, forwarding a sellable tile/receipt
    // line that renders blank -- visually identical to every
    // other invisible-only spelling, so the wrong item, price,
    // and stock can be rung up under it. A visible character
    // alongside format characters stays legitimate.
    if foundation::identity::is_blank_identity(&pwd.product.name) {
        return Err(CoreError::Validation {
            field: "name",
            message: "product name must not contain only invisible characters; refusing to forward a blank-rendering catalog name".to_string(),
        });
    }
    // Money-sign guard, same fail-closed shape as the currency
    // refusal below: every write door refuses a negative price and
    // a negative cost (COST-SIGN-01), but `products.cost_minor`
    // carries no CHECK, so a pre-fix, restored, or imported row can
    // still hold one. Forwarding it would let margin display read
    // revenue minus a negative cost as inflated profit; a negative
    // price is the same laundering through the caller-constructed
    // input. Zero stays legitimate (free item / unknown cost).
    if pwd.product.price.minor_units < 0 {
        return Err(CoreError::Validation {
            field: "price",
            message: format!(
                "product price must be non-negative, got {}",
                pwd.product.price.minor_units
            ),
        });
    }
    // Ceiling twin of the sign guard above: every write door
    // refuses a price above `MAX_MINOR_UNITS` (MONEY-BOUNDS)
    // because a crafted catalog price at i64::MAX poisons every
    // later qty multiplication and report, but the column CHECK
    // is only `price_minor >= 0`, so a restored/imported row (or
    // a caller-constructed input) can still carry one. The
    // boundary stays legitimate.
    if pwd.product.price.minor_units > foundation::money::MAX_MINOR_UNITS {
        return Err(CoreError::Validation {
            field: "price",
            message: format!(
                "product price {} exceeds the maximum of {} minor units",
                pwd.product.price.minor_units,
                foundation::money::MAX_MINOR_UNITS
            ),
        });
    }
    if pwd.product.cost_minor < 0 {
        return Err(CoreError::Validation {
            field: "cost_minor",
            message: format!(
                "product cost must be non-negative, got {}",
                pwd.product.cost_minor
            ),
        });
    }
    // Ceiling twin of the cost sign guard, mirroring the price
    // ceiling above: no write door applies `MAX_MINOR_UNITS` to
    // cost and the column has no CHECK, so a crafted/restored row
    // (or a caller-constructed input) can carry a cost at
    // i64::MAX. Checkout freezes cost into
    // `sale_lines.cost_minor`, where COGS/margin
    // `SUM(cost * qty)` overflows. The boundary stays legitimate.
    if pwd.product.cost_minor > foundation::money::MAX_MINOR_UNITS {
        return Err(CoreError::Validation {
            field: "cost_minor",
            message: format!(
                "product cost {} exceeds the maximum of {} minor units",
                pwd.product.cost_minor,
                foundation::money::MAX_MINOR_UNITS
            ),
        });
    }
    // Popularity-score guard, same fail-closed shape: the ADR #37
    // blend of decayed counts and catalog means is finite and
    // non-negative by construction, but the column is an
    // unconstrained REAL with no CHECK, so a restored or imported
    // row can hold infinity or a negative value. Forwarding infinity
    // would serialize as JSON null against the DTO number contract;
    // a negative score ranks below every zero-evidence product.
    // Zero (cold start) stays legitimate.
    if !pwd.popularity_score.is_finite() || pwd.popularity_score < 0.0 {
        return Err(CoreError::Validation {
            field: "popularity_score",
            message: format!(
                "popularity score must be finite and non-negative, got {}",
                pwd.popularity_score
            ),
        });
    }
    // Image-slot guard, same fail-closed shape: slots are 1..=5
    // by schema CHECK in both engines and by the write door, and
    // the UI renders exactly those slots (1 primary, 2..=5
    // alternatives), but a restored/imported table rebuilt
    // without the CHECK, or a caller-constructed input, can carry
    // slot 0/6 or two images claiming one slot. Forwarding an
    // out-of-range slot makes the image silently invisible;
    // forwarding a duplicate shadows whichever image the UI
    // lookup does not pick first, so the catalog primary differs
    // from the stored assignments. Boundary slots 1 and 5 stay
    // legitimate.
    let mut seen_slots = [false; 6];
    for image in &pwd.images {
        if !(1..=5).contains(&image.slot) || seen_slots[image.slot as usize] {
            return Err(CoreError::Validation {
                field: "images",
                message: format!(
                    "product image slots must be unique and within 1..=5, got slot {}",
                    image.slot
                ),
            });
        }
        seen_slots[image.slot as usize] = true;
        // Hash-grammar guard, twin of the slot guard above: the
        // only writer parses every hash through `Hash16` (exactly
        // 16 lowercase hex) because consumers interpolate it into
        // `{hash}.webp` filesystem paths and image URLs -- the POS
        // grid builds its tile path from the DTO `image_hash` and
        // the detail view from each slot hash. `product_images.hash`
        // is unconstrained TEXT with no CHECK, so a restored or
        // imported row (or a caller-constructed input) can carry a
        // traversal-shaped, uppercase, or truncated hash; forwarding
        // it puts a path outside the image cache on the wire. The
        // mirror needs no separate check: it must equal the slot-1
        // hash (guard below) or be absent. The hash itself is not
        // echoed: it is caller-controlled and may carry control
        // characters into logs and the wire.
        if !kasirmu_core::db::Hash16::is_valid(&image.hash) {
            return Err(CoreError::Validation {
                field: "images",
                message: "product image hash must be 16 lowercase hex characters; refusing to forward a hash consumers interpolate into image paths"
                    .to_string(),
            });
        }
    }
    // Mirror-agreement guard, twin of the slot guard above:
    // `products.image_hash` is a denormalized mirror of the slot-1
    // `product_images` row, kept in the same transaction by the
    // only writer (`set_product_image` / clear-with-promotion in
    // kasirmu-core), because the POS grid reads the product row
    // only while the detail view reads the slot assignments. A
    // restored/imported row, or a caller-constructed input, whose
    // mirror names a different primary than slot 1 — or claims a
    // primary no assignment backs, or never landed for an assigned
    // slot 1 — shows one primary image on the grid and another in
    // detail for the same sellable product, so the operator can
    // ring up the item they saw rather than the one whose price
    // and stock checkout resolves. Alternatives without a primary
    // and no images at all claim no mirror and stay legitimate.
    // The hashes themselves are not echoed: they are
    // caller-controlled and the error reaches logs and the wire.
    let slot_one_hash = pwd
        .images
        .iter()
        .find(|image| image.slot == 1)
        .map(|image| image.hash.as_str());
    if pwd.product.image_hash.as_deref() != slot_one_hash {
        return Err(CoreError::Validation {
            field: "image_hash",
            message: "product image_hash must mirror the slot-1 image assignment".to_string(),
        });
    }
    // Duplicate tax-assignment guard, same fail-closed shape as
    // the image-slot guard above: `product_taxes` carries
    // `PRIMARY KEY (product_sku, tax_rate_id)`, so an intact table
    // cannot assign one rate twice, but a restored/imported table
    // rebuilt without the PK can. The sale-tax resolver pushes one
    // resolved rate per junction row and the sale tax sums every
    // rate, so a duplicated assignment charges that tax twice;
    // forwarding it lets the double-taxed catalog reach the till
    // unremarked. Distinct assigned rates stay legitimate.
    let mut seen_tax_rate_ids = std::collections::HashSet::with_capacity(tax_rate_ids.len());
    for tax_rate_id in &tax_rate_ids {
        // Noncanonical-assignment twin of the duplicate guard
        // below: every assignment write door resolves each id
        // against active `tax_rates` by exact match, so a blank,
        // padded, or control-bearing stored id (restored/imported
        // `product_taxes` rebuilt without its FK) names no rate
        // the sale-tax resolver can find. The resolver silently
        // skips the miss and falls through to the category/default
        // rate, so the till charges a different tax than the
        // product assignment claims. The invisible-only
        // supplement (`is_blank_identity`) covers format
        // characters, neither whitespace nor controls: an
        // assignment built only from them renders blank and
        // names no rate, yet passed the exact-identity check.
        // Refuse by field name; the id itself is not echoed, as
        // it is caller-controlled and may carry control
        // characters into logs and the wire. A visible character
        // alongside format characters stays legitimate.
        if foundation::validate_identity_exact("tax_rate_ids", tax_rate_id).is_err()
            || foundation::identity::is_blank_identity(tax_rate_id)
        {
            return Err(CoreError::Validation {
                field: "tax_rate_ids",
                message: "tax rate assignment id must not be blank, padded, control-bearing, or only invisible characters; refusing to forward a catalog whose assigned tax cannot resolve".to_string(),
            });
        }
        if !seen_tax_rate_ids.insert(tax_rate_id.as_str()) {
            return Err(CoreError::Validation {
                field: "tax_rate_ids",
                message: format!(
                    "tax rate {tax_rate_id} is assigned to this product more than once; refusing to forward a catalog that would charge it twice"
                ),
            });
        }
    }
    // Stamp guard, twin of the repository door: `created_at` and
    // `price_updated_at` forward to the wire verbatim below, so a
    // garbled or control-bearing spelling (restored/imported row
    // or caller-constructed input) reaches the POS as a sellable
    // tile whose price-age maths parses NaN -- the stale-price
    // warning silently never fires. Canonicalise real instants
    // to the UTC-millisecond form every writer stamps and refuse
    // the rest by field name without echoing the value; the
    // legacy blank `price_updated_at` stays absent.
    let created_at = crate::repository::canonical_product_stamp(
        "created_at",
        &pwd.product.created_at,
    )
    .map_err(|field| CoreError::Validation {
        field,
        message: format!(
            "product {field} must be an RFC 3339 timestamp; refusing to forward a garbled stamp"
        ),
    })?;
    let price_updated_at = crate::repository::canonical_product_stamp(
        "price_updated_at",
        &pwd.product.price_updated_at,
    )
    .map_err(|field| CoreError::Validation {
        field,
        message: format!(
            "product {field} must be an RFC 3339 timestamp; refusing to forward a garbled stamp"
        ),
    })?;
    let cur_str = std::str::from_utf8(&pwd.product.price.currency.0)
        .ok()
        .and_then(|code| code.parse::<foundation::Currency>().ok())
        .map(|currency| currency.to_string())
        .ok_or_else(|| CoreError::Validation {
            field: "currency",
            message: "product price currency is not a valid currency code".to_string(),
        })?;
    let in_stock = pwd.is_in_stock();
    Ok(ProductDto {
        id: pwd.product.id.clone(),
        sku: pwd.product.sku.to_string(),
        name: pwd.product.name,
        category: pwd.category_name,
        price: MoneyDto {
            minor_units: pwd.product.price.minor_units,
            currency: cur_str,
        },
        barcode: pwd.product.barcode.as_ref().map(|b| b.to_string()),
        in_stock,
        stock_qty: pwd.stock_qty,
        created_at,
        price_updated_at,
        product_type: pwd.product.product_type.as_str().to_owned(),
        tax_rate_ids,
        cost_minor: pwd.product.cost_minor,
        brand: pwd.product.brand.clone(),
        rack_location: pwd.product.rack_location.clone(),
        notes: pwd.product.notes.clone(),
        unit: pwd.product.unit.clone(),
        is_active: pwd.product.is_active,
        default_supplier_id: pwd.product.default_supplier_id.clone(),
        popularity_score: pwd.popularity_score,
        image_hash: pwd.product.image_hash.clone(),
        images: Some(
            pwd.images
                .iter()
                .map(|img| ProductImageDto {
                    slot: img.slot,
                    hash: img.hash.clone(),
                    position: img.position,
                })
                .collect(),
        ),
    })
}

#[cfg(test)]
#[path = "product_dto_tests.rs"]
mod tests;
