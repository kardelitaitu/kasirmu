use super::*;

use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES
            ('cat-drinks', 'Drinks', '#06b6d4', '');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE', 'Caffè Latte', 450, 'USD', 'cat-drinks', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p2', 'BAGEL', 'Plain Bagel', 250, 'USD', NULL, NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty) VALUES ('p1', 50);",
    )
    .unwrap();
}

#[test]
fn map_products_to_dtos_maps_fields_and_stock() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let products = store.list_products().unwrap();
    let dtos = map_products_to_dtos(&store, products).unwrap();
    assert_eq!(dtos.len(), 2);

    let latte = dtos.iter().find(|p| p.sku == "LATTE").unwrap();
    assert_eq!(latte.id, "p1");
    assert_eq!(latte.name, "Caffè Latte");
    assert_eq!(latte.category.as_deref(), Some("Drinks"));
    assert_eq!(latte.price.minor_units, 450);
    assert_eq!(latte.price.currency, "USD");
    assert_eq!(latte.barcode.as_deref(), Some("4901234567890"));
    assert!(latte.in_stock);
    assert_eq!(latte.stock_qty, Some(50));
    assert!(latte.tax_rate_ids.is_empty());
    assert_eq!(latte.images.as_ref().map(Vec::len), Some(0));

    let bagel = dtos.iter().find(|p| p.sku == "BAGEL").unwrap();
    assert_eq!(bagel.category, None);
    assert_eq!(bagel.barcode, None);
    assert!(!bagel.in_stock);
}

#[test]
fn map_pwd_to_dto_none_stays_none() {
    let conn = fresh();
    let store = Store::new(&conn);
    assert!(map_pwd_to_dto(&store, None).unwrap().is_none());
}

#[test]
fn map_pwd_to_dto_maps_single_product() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let pwd = store.get_product("LATTE").unwrap();
    let dto = map_pwd_to_dto(&store, pwd).unwrap().unwrap();
    assert_eq!(dto.sku, "LATTE");
    assert_eq!(dto.price.minor_units, 450);
    assert!(dto.in_stock);
}

#[test]
fn map_products_to_dtos_propagates_tax_read_failure() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('p1', 'TEA', 'Green Tea', 275, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         DROP TABLE product_taxes;",
    )
    .unwrap();
    let store = Store::new(&conn);
    let products = store.list_products().unwrap();
    // A failed tax-assignment batch read must not degrade into an
    // empty `tax_rate_ids`: checkout would price the item untaxed.
    let err = map_products_to_dtos(&store, products).expect_err("failed tax read must propagate");
    let text = format!("{err:?}");
    assert!(text.contains("product_taxes"), "unexpected error: {text}");
}

#[test]
fn map_pwd_to_dto_propagates_tax_read_failure() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE', 'Caffè Latte', 450, 'USD', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         DROP TABLE product_taxes;",
    )
    .unwrap();
    let store = Store::new(&conn);
    let pwd = store
        .lookup_product_with_details_by_barcode("4901234567890")
        .unwrap();
    let err = map_pwd_to_dto(&store, pwd).expect_err("failed tax read must propagate on lookup");
    let text = format!("{err:?}");
    assert!(text.contains("product_taxes"), "unexpected error: {text}");
}

/// Mutation pin (2026-12-28, Coding Agent #3): the DTO mapper survived
/// dropping the batch tax lookup, swapping image slot/position and
/// brand/rack_location, zeroing cost_minor, inverting is_active, and
/// hard-coding product_type to "retail", because the fixtures asserted
/// none of those fields with distinct values (tax_rate_ids was only ever
/// asserted empty). Seed distinct values everywhere — including per-SKU
/// tax assignments, so a lookup keyed by anything but the product's own
/// SKU is observable — and assert every field on both mapping paths.
#[test]
fn map_products_to_dtos_maps_every_field_and_per_sku_tax_assignments() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch(
        "UPDATE products SET cost_minor = 321, brand = 'BrandX', rack_location = 'A-01',
             notes = 'Some notes', unit = 'pcs', is_active = 1, popularity_score = 42.5,
             image_hash = '0123456789abcdef', price_updated_at = '2025-03-04T05:06:07.000Z'
         WHERE id = 'p1';
         UPDATE products SET product_type = 'restaurant' WHERE id = 'p2';
         INSERT INTO tax_rates (id, name, rate_bps) VALUES
             ('r-vat', 'VAT', 1100), ('r-city', 'City', 500), ('r-other', 'Other', 250);
         INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES
             ('LATTE', 'r-vat'), ('LATTE', 'r-city'), ('BAGEL', 'r-other');
         INSERT INTO product_images (product_id, slot, hash, position) VALUES
             ('p1', 1, '0123456789abcdef', 7), ('p1', 2, 'fedcba9876543210', 3);",
    )
    .unwrap();
    let store = Store::new(&conn);
    let dtos = map_products_to_dtos(&store, store.list_products().unwrap()).unwrap();

    let latte = dtos.iter().find(|p| p.sku == "LATTE").unwrap();
    let mut latte_tax = latte.tax_rate_ids.clone();
    latte_tax.sort();
    assert_eq!(latte_tax, vec!["r-city".to_string(), "r-vat".to_string()]);
    assert_eq!(latte.cost_minor, 321);
    assert_eq!(latte.brand.as_deref(), Some("BrandX"));
    assert_eq!(latte.rack_location.as_deref(), Some("A-01"));
    assert_eq!(latte.notes.as_deref(), Some("Some notes"));
    assert_eq!(latte.unit.as_deref(), Some("pcs"));
    assert!(latte.is_active);
    assert_eq!(latte.popularity_score, 42.5);
    assert_eq!(latte.image_hash.as_deref(), Some("0123456789abcdef"));
    assert_eq!(latte.created_at, "2025-01-01T00:00:00.000Z");
    assert_eq!(latte.price_updated_at, "2025-03-04T05:06:07.000Z");
    assert_eq!(latte.product_type, "retail");
    let images = latte.images.as_ref().unwrap();
    assert_eq!(images.len(), 2);
    // Order is part of the contract (slot ASC, primary first): a
    // reversed vec would promote the alternative image to primary.
    let image_order: Vec<&str> = images.iter().map(|i| i.hash.as_str()).collect();
    assert_eq!(image_order, vec!["0123456789abcdef", "fedcba9876543210"]);
    let primary = images
        .iter()
        .find(|i| i.hash == "0123456789abcdef")
        .unwrap();
    assert_eq!((primary.slot, primary.position), (1, 7));
    let alt = images
        .iter()
        .find(|i| i.hash == "fedcba9876543210")
        .unwrap();
    assert_eq!((alt.slot, alt.position), (2, 3));

    let bagel = dtos.iter().find(|p| p.sku == "BAGEL").unwrap();
    assert_eq!(bagel.tax_rate_ids, vec!["r-other".to_string()]);
    assert_eq!(bagel.product_type, "restaurant");

    // The single-product path resolves the same assignments.
    let single = map_pwd_to_dto(&store, store.get_product("LATTE").unwrap())
        .unwrap()
        .unwrap();
    let mut single_tax = single.tax_rate_ids.clone();
    single_tax.sort();
    assert_eq!(single_tax, vec!["r-city".to_string(), "r-vat".to_string()]);
    assert_eq!(single.cost_minor, 321);
    assert_eq!(single.brand.as_deref(), Some("BrandX"));
    assert!(single.is_active);
}

/// Mutation pin (2026-12-30, Coding Agent #3): six DTO mutants
/// survived the suite because every fixture was an active USD retail
/// product with no supplier, looked up by SKU rather than by position:
/// hard-coding currency to "USD" (misprices every non-USD catalog),
/// hard-coding `is_active: true` (an inactive product reads sellable),
/// dropping `default_supplier_id`, reversing the batch order,
/// fabricating `stock_qty: Some(0)` where no stock row exists (an
/// untracked item then reads as tracked-at-zero), and deriving
/// `in_stock` from quantity alone (a restaurant/service item with no
/// stock row reads sold out). Seed distinct values for each and
/// assert them on both mapping paths.
#[test]
fn map_products_to_dtos_preserves_order_currency_activity_supplier_and_untracked_stock() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO suppliers (id, code, name, created_at, updated_at)
             VALUES ('sup-9', 'SUP-9', 'Supplier Nine', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO products (id, sku, name, price_minor, currency, product_type, version,
             is_active, default_supplier_id, created_at, updated_at) VALUES
            ('p-idr', 'IDR-1', 'Zulu Widget', 15000, 'IDR', 'retail', 1, 0, 'sup-9',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p-meal', 'MEAL-1', 'Alpha Meal', 5000, 'USD', 'restaurant', 1, 1, NULL,
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p-svc', 'SVC-1', 'Beta Service', 7000, 'USD', 'service', 1, 1, NULL,
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let products = store.list_products().unwrap();
    let input_order: Vec<String> = products
        .iter()
        .map(|pwd| pwd.product.sku.to_string())
        .collect();
    let dtos = map_products_to_dtos(&store, products).unwrap();
    let dto_order: Vec<&str> = dtos.iter().map(|dto| dto.sku.as_str()).collect();
    assert_eq!(
        dto_order,
        input_order.iter().map(String::as_str).collect::<Vec<_>>(),
        "the batch mapper must preserve the caller's product order"
    );

    let idr = dtos.iter().find(|p| p.sku == "IDR-1").unwrap();
    assert_eq!(idr.price.currency, "IDR");
    assert_eq!(idr.price.minor_units, 15000);
    assert!(!idr.is_active, "an inactive product must not read sellable");
    assert_eq!(idr.default_supplier_id.as_deref(), Some("sup-9"));
    assert_eq!(idr.stock_qty, None, "no stock row is not tracked-at-zero");
    assert!(!idr.in_stock);

    // Untracked types carry no stock row yet stay orderable.
    for sku in ["MEAL-1", "SVC-1"] {
        let dto = dtos.iter().find(|p| p.sku == sku).unwrap();
        assert_eq!(dto.stock_qty, None, "{sku} must not gain a fabricated qty");
        assert!(dto.in_stock, "{sku} with no stock row must stay in stock");
        assert!(dto.is_active);
        assert_eq!(dto.default_supplier_id, None);
    }

    // The single-product path carries the same fields.
    let single = map_pwd_to_dto(&store, store.get_product("IDR-1").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(single.price.currency, "IDR");
    assert!(!single.is_active);
    assert_eq!(single.default_supplier_id.as_deref(), Some("sup-9"));
    assert_eq!(single.stock_qty, None);
}

/// Mutation pins (2026-12-30, Coding Agent #3): a negative stock
/// quantity survived clamping to zero (hiding a stock deficit the
/// operator must see), and `created_at` survived reading
/// `updated_at` because every fixture set the two equal. Seed a
/// distinct `updated_at`, force a negative quantity, and assert
/// both fields verbatim.
#[test]
fn map_pwd_to_dto_preserves_negative_stock_and_created_at() {
    let conn = fresh();
    seed(&conn);
    conn.execute(
        "UPDATE products SET updated_at = '2025-06-07T08:09:10.000Z' WHERE id = 'p1'",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.stock_qty = Some(-3);
    let dto = map_pwd_to_dto(&store, Some(pwd)).unwrap().unwrap();
    assert_eq!(
        dto.stock_qty,
        Some(-3),
        "a stock deficit must not clamp to zero"
    );
    assert!(!dto.in_stock);
    assert_eq!(dto.created_at, "2025-01-01T00:00:00.000Z");
}

/// INVENTORY-DTO-CURRENCY-FALLBACK-01: a non-UTF-8 currency code
/// must refuse, never silently relabel the price as USD (or any
/// other currency). The store path parses currency fail-closed, so
/// this shape arrives only through a caller-constructed
/// `ProductWithDetails` — the mapper's public input — which is
/// exactly why the fallback must not invent a currency.
#[test]
fn map_dto_refuses_a_non_utf8_currency_instead_of_relabelling_it() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.price.currency = foundation::Currency([0xff, 0xfe, 0xfd]);

    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("a non-UTF-8 currency must refuse, not read as USD");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "currency"),
        "the refusal must be a typed Validation naming currency, got: {err:?}"
    );

    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse the same shape");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "currency"),
        "the batch refusal must name currency, got: {err:?}"
    );
}

/// Money-sign laundering through the DTO mapper: every product
/// write door refuses a negative price and a negative cost
/// (COST-SIGN-01), but `products.cost_minor` carries no CHECK, so a
/// pre-fix row, a restored backup, or a sync/import write can still
/// hold one — and the mapper forwarded it to the wire verbatim,
/// where margin display reads revenue minus a negative cost as
/// inflated profit. A caller-constructed negative price (the same
/// public-input shape as the currency refusal above) likewise
/// reached the wire. Both must refuse by field name, in the batch
/// and single mappers alike; zero stays legitimate (free item /
/// unknown cost).
#[test]
fn map_dto_refuses_negative_price_and_cost_instead_of_laundering_them() {
    let conn = fresh();
    seed(&conn);
    // Reachable stored shape: the column has no CHECK.
    conn.execute(
        "UPDATE products SET cost_minor = -100000 WHERE id = 'p1'",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let pwd = store.get_product("LATTE").unwrap().unwrap();
    assert_eq!(
        pwd.product.cost_minor, -100000,
        "fixture must store the negative cost"
    );

    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("a negative cost must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "cost_minor"),
        "the refusal must be a typed Validation naming cost_minor, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse the same stored shape");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "cost_minor"),
        "the batch refusal must name cost_minor, got: {err:?}"
    );

    // Caller-constructed negative price, cost repaired to zero.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.cost_minor = 0;
    pwd.product.price.minor_units = -1;
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("a negative price must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "price"),
        "the refusal must be a typed Validation naming price, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse a negative price too");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "price"),
        "the batch refusal must name price, got: {err:?}"
    );

    // Zero price and zero cost stay legitimate.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.cost_minor = 0;
    pwd.product.price.minor_units = 0;
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("zero money must still map");
    assert_eq!(dto.price.minor_units, 0);
    assert_eq!(dto.cost_minor, 0);
}

/// Popularity-score laundering through the DTO mapper: the score is a
/// finite, non-negative ranking blend (ADR #37; decayed counts and
/// catalog means), but `products.popularity_score` is an unconstrained
/// REAL with no CHECK, so a restored/imported row can hold infinity
/// or a negative value. The mapper forwarded both verbatim: infinity
/// serializes to JSON `null` against the DTO number contract (the
/// catalog grid then sorts on null), and a negative score ranks a
/// product below every zero-evidence product. Both must refuse by
/// field name in the batch and single mappers alike; zero (cold
/// start) stays legitimate. NaN cannot be stored (SQLite reads it
/// back as NULL) but arrives through the caller-constructed input,
/// the same public-input shape as the currency refusal above.
#[test]
fn map_dto_refuses_non_finite_or_negative_popularity_score() {
    let conn = fresh();
    seed(&conn);
    // Reachable stored shape: the column has no CHECK.
    conn.execute(
        "UPDATE products SET popularity_score = 9e999 WHERE id = 'p1'",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let pwd = store.get_product("LATTE").unwrap().unwrap();
    assert!(
        pwd.popularity_score.is_infinite(),
        "fixture must store an infinite score, got {}",
        pwd.popularity_score
    );

    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("an infinite popularity score must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "popularity_score"),
        "the refusal must be a typed Validation naming popularity_score, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse the same stored shape");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "popularity_score"),
        "the batch refusal must name popularity_score, got: {err:?}"
    );

    // Stored negative and caller-constructed NaN refuse the same way.
    conn.execute(
        "UPDATE products SET popularity_score = -1.5 WHERE id = 'p1'",
        [],
    )
    .unwrap();
    let pwd = store.get_product("LATTE").unwrap().unwrap();
    assert_eq!(
        pwd.popularity_score, -1.5,
        "fixture must store the negative"
    );
    let err =
        map_pwd_to_dto(&store, Some(pwd)).expect_err("a negative popularity score must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "popularity_score"),
        "the negative refusal must name popularity_score, got: {err:?}"
    );

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.popularity_score = f64::NAN;
    let err = map_pwd_to_dto(&store, Some(pwd)).expect_err("a NaN popularity score must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "popularity_score"),
        "the NaN refusal must name popularity_score, got: {err:?}"
    );

    // Zero stays legitimate (cold start).
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.popularity_score = 0.0;
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("a zero score must still map");
    assert_eq!(dto.popularity_score, 0.0);
}

/// Mutation pin (2026-12-31, Coding Agent #3): bypassing the
/// currency parse and forwarding the raw UTF-8 bytes survived the
/// suite, because the only invalid-currency fixture was non-UTF-8
/// (which the bypass still refuses). A caller-constructed code with
/// a digit would then reach the wire as a price currency, and a
/// lowercase code would cross un-normalised, splitting one currency
/// into two spellings downstream. The parse must refuse the digit
/// code by field name on both paths and canonicalise lowercase.
#[test]
fn map_dto_refuses_a_digit_currency_and_canonicalises_lowercase() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.price.currency = foundation::Currency(*b"US1");
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("a digit-bearing currency code must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "currency"),
        "the refusal must be a typed Validation naming currency, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse the same shape");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "currency"),
        "the batch refusal must name currency, got: {err:?}"
    );

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.price.currency = foundation::Currency(*b"usd");
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("a lowercase currency code must still map");
    assert_eq!(
        dto.price.currency, "USD",
        "the wire currency must be the canonical uppercase code"
    );
}

/// Mutation pin (2026-12-31, Coding Agent #3): deriving `in_stock`
/// as "untracked type OR qty > 0" (the foundation twin's shape)
/// survived the suite, because every untracked fixture carried no
/// stock row. The core `ProductWithDetails::is_in_stock` this mapper
/// must agree with treats an explicit stock row on an untracked item
/// as authoritative: a meal tracked at zero is sold out, not
/// orderable. A tracked item at exactly zero is likewise out of
/// stock with the zero preserved.
#[test]
fn map_dto_in_stock_follows_an_explicit_stock_row_on_untracked_items() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    // Tracked at exactly zero: out of stock, zero not fabricated away.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.stock_qty = Some(0);
    let dto = map_pwd_to_dto(&store, Some(pwd)).unwrap().unwrap();
    assert_eq!(dto.stock_qty, Some(0));
    assert!(!dto.in_stock, "tracked at zero must read out of stock");

    // Untracked type with an explicit zero row: sold out.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.product_type = crate::models::ProductType::Restaurant;
    pwd.stock_qty = Some(0);
    let dto = map_pwd_to_dto(&store, Some(pwd)).unwrap().unwrap();
    assert_eq!(dto.stock_qty, Some(0));
    assert!(
        !dto.in_stock,
        "an untracked item with an explicit zero stock row must read sold out"
    );

    // The same untracked item with stock on hand stays orderable,
    // and with no stock row at all it stays orderable too.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.product_type = crate::models::ProductType::Restaurant;
    pwd.stock_qty = Some(2);
    let dto = map_pwd_to_dto(&store, Some(pwd)).unwrap().unwrap();
    assert!(dto.in_stock);

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.product_type = crate::models::ProductType::Restaurant;
    pwd.stock_qty = None;
    let dto = map_pwd_to_dto(&store, Some(pwd)).unwrap().unwrap();
    assert_eq!(dto.stock_qty, None);
    assert!(dto.in_stock);
}

/// Image-slot laundering through the DTO mapper: slots are 1..=5 by
/// schema CHECK in both engines, by the write door
/// (`set_product_image` refuses outside 1..=5), and by the DTO
/// contract itself (slot 1 primary, 2..=5 alternatives; the UI
/// renders exactly those). A restored/imported table rebuilt
/// without the CHECK, or a caller-constructed `ProductWithDetails`,
/// can still carry slot 0, slot 6, or two images claiming the same
/// slot. The mapper forwarded all three verbatim: an out-of-range
/// image is silently invisible in every slot the UI renders, and a
/// duplicate slot shadows whichever image the UI `find` does not
/// pick first, so the catalog shows a different primary than the
/// stored assignments name. Refuse by field name in both mappers,
/// same fail-closed shape as the price/cost/popularity guards;
/// slots 1 and 5 (the boundaries) stay legitimate.
#[test]
fn map_dto_refuses_out_of_range_or_duplicate_image_slots() {
    let conn = fresh();
    seed(&conn);
    // One stored image to clone: the CHECK forbids seeding the bad
    // slots directly, so mutate the loaded assignment the way a
    // restored-without-CHECK row or caller construction presents it.
    conn.execute(
        "INSERT INTO product_images (product_id, slot, hash, position) VALUES (?1, 1, ?2, 0)",
        rusqlite::params!["p1", "aaaaaaaaaaaaaaaa"],
    )
    .unwrap();
    let store = Store::new(&conn);
    let template = store.get_product("LATTE").unwrap().unwrap().images[0].clone();
    let img = |slot: i32, hash: &str| {
        let mut image = template.clone();
        image.slot = slot;
        image.hash = hash.to_string();
        image
    };

    for bad in [
        vec![img(0, "0000000000000000")],
        vec![img(6, "6666666666666666")],
        vec![img(-1, "eeeeeeeeeeeeeeee")],
    ] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.images = bad;
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("an out-of-range image slot must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "images"),
            "the refusal must be a typed Validation naming images, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse the same slot shape");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "images"),
            "the batch refusal must name images, got: {err:?}"
        );
    }

    // Two images claiming the primary slot: one shadows the other.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.images = vec![img(1, "1111111111111111"), img(1, "2222222222222222")];
    let err = map_pwd_to_dto(&store, Some(pwd))
        .expect_err("a duplicate image slot must refuse, not shadow an image");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "images"),
        "the duplicate refusal must name images, got: {err:?}"
    );

    // Boundary slots 1 and 5 stay legitimate and map verbatim.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.image_hash = Some("0123456789abcdef".to_string());
    pwd.images = vec![img(1, "0123456789abcdef"), img(5, "5555555555555555")];
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("boundary slots must still map");
    let slots: Vec<i32> = dto.images.unwrap().iter().map(|i| i.slot).collect();
    assert_eq!(slots, vec![1, 5]);
}

/// Money-ceiling twin of the negative-price refusal above: every
/// product write door refuses a price above `MAX_MINOR_UNITS`
/// (MONEY-BOUNDS), but this mapper sign-checked only, so a
/// caller-constructed or restored-row price at i64::MAX reached
/// the wire as a sellable catalog price and would poison every
/// later qty multiplication. Both mappers must refuse by field
/// name; the ceiling boundary itself stays legitimate.
#[test]
fn map_dto_refuses_an_over_ceiling_price_instead_of_laundering_it() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.price.minor_units = foundation::money::MAX_MINOR_UNITS + 1;
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("an over-ceiling price must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "price"),
        "the refusal must be a typed Validation naming price, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse an over-ceiling price too");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "price"),
        "the batch refusal must name price, got: {err:?}"
    );

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.price.minor_units = foundation::money::MAX_MINOR_UNITS;
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("the ceiling boundary price must still map");
    assert_eq!(dto.price.minor_units, foundation::money::MAX_MINOR_UNITS);
}

/// Duplicate-identity laundering through the batch DTO mapper: the
/// single-product door in this crate (`InventoryRepository::
/// get_product`, a2fbece4f) refuses two stored rows sharing one id
/// rather than picking whichever price an unordered SELECT scanned
/// first, but the catalog list door forwarded both rows verbatim.
/// A restored/imported table rebuilt without the primary key /
/// tenant-SKU uniqueness, or a caller-constructed list, can carry
/// two sellable entries under one id at different prices, or one
/// SKU under two ids: the operator picks the entry they see, while
/// checkout resolves identity (id/SKU) to whichever row its own
/// lookup finds first, so the charged price can differ from the
/// displayed one. Refuse by field name, same fail-closed shape as
/// the price/cost/popularity/image-slot guards; distinct
/// identities (even sharing a display name) stay legitimate.
#[test]
fn map_products_to_dtos_refuses_duplicate_product_identity() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let latte = store.get_product("LATTE").unwrap().unwrap();

    // Same id, different SKU and price: ambiguous identity.
    let mut twin = latte.clone();
    twin.product.sku = foundation::Sku::new("LATTE-ALT");
    twin.product.price.minor_units = 999;
    let err = map_products_to_dtos(&store, vec![latte.clone(), twin])
        .expect_err("two products sharing one id must refuse, not both reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
        "the refusal must be a typed Validation naming id, got: {err:?}"
    );

    // Same SKU, different id and price: checkout resolves by SKU.
    let mut twin = latte.clone();
    twin.product.id = "p1-alt".to_string();
    twin.product.price.minor_units = 999;
    let err = map_products_to_dtos(&store, vec![latte.clone(), twin])
        .expect_err("two products sharing one SKU must refuse, not both reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "sku"),
        "the refusal must be a typed Validation naming sku, got: {err:?}"
    );

    // Distinct id, SKU, and barcode stay legitimate even under one name.
    let mut other = latte.clone();
    other.product.id = "p9".to_string();
    other.product.sku = foundation::Sku::new("LATTE-DECAF");
    other.product.barcode = None;
    let dtos = map_products_to_dtos(&store, vec![latte, other])
        .expect("distinct identities must still map");
    assert_eq!(dtos.len(), 2);
}

/// Money-ceiling twin of the negative-cost refusal above: price
/// carries both a sign guard and a `MAX_MINOR_UNITS` ceiling in
/// this mapper, but cost was sign-checked only, so a
/// caller-constructed or restored-row cost at i64::MAX reached
/// the wire as a legitimate catalog cost. Checkout freezes cost
/// into `sale_lines.cost_minor`, where COGS/margin
/// `SUM(cost * qty)` overflows. Both mappers must refuse by
/// field name; the ceiling boundary itself stays legitimate.
#[test]
fn map_dto_refuses_an_over_ceiling_cost_instead_of_laundering_it() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.cost_minor = foundation::money::MAX_MINOR_UNITS + 1;
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("an over-ceiling cost must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "cost_minor"),
        "the refusal must be a typed Validation naming cost_minor, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse an over-ceiling cost too");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "cost_minor"),
        "the batch refusal must name cost_minor, got: {err:?}"
    );

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.cost_minor = foundation::money::MAX_MINOR_UNITS;
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("the ceiling boundary cost must still map");
    assert_eq!(dto.cost_minor, foundation::money::MAX_MINOR_UNITS);
}

/// Scanner-identity twin of the duplicate id/SKU refusal above:
/// `uq_products_barcode` makes a present barcode unique and the
/// scanner doors (`get_product_by_barcode`,
/// `lookup_product_with_details_by_barcode`) resolve one barcode
/// with `query_row`, i.e. whichever matching row SQLite scans
/// first. A restored/imported table rebuilt without that index,
/// or a caller-constructed list, can carry two sellable entries
/// under one barcode at different prices: the operator sees both
/// in the catalog, but a scan silently sells (and deducts stock
/// from) only the first-scanned one. Refuse by field name;
/// absent barcodes and distinct barcodes stay legitimate.
#[test]
fn map_products_to_dtos_refuses_duplicate_barcode_identity() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let latte = store.get_product("LATTE").unwrap().unwrap();
    assert_eq!(
        latte.product.barcode.as_ref().map(|b| b.as_str()),
        Some("4901234567890")
    );

    // Same barcode, different id/SKU/price: ambiguous scan target.
    let mut twin = latte.clone();
    twin.product.id = "p1-alt".to_string();
    twin.product.sku = foundation::Sku::new("LATTE-ALT");
    twin.product.price.minor_units = 999;
    let err = map_products_to_dtos(&store, vec![latte.clone(), twin])
        .expect_err("two products sharing one barcode must refuse, not both reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "barcode"),
        "the refusal must be a typed Validation naming barcode, got: {err:?}"
    );

    // Absent barcodes are not an identity: many products carry none.
    let mut no_barcode = latte.clone();
    no_barcode.product.barcode = None;
    let mut other = no_barcode.clone();
    other.product.id = "p9".to_string();
    other.product.sku = foundation::Sku::new("LATTE-DECAF");
    let dtos = map_products_to_dtos(&store, vec![no_barcode, other])
        .expect("two barcode-less products must still map");
    assert_eq!(dtos.len(), 2);
    assert!(dtos.iter().all(|d| d.barcode.is_none()));
}

/// Stored-name twin of the price/cost refusals above: every
/// producer door (create, update, snapshot sync-apply, PG create)
/// refuses a blank product name and caps it at 255 chars, but
/// `products.name` is unconstrained TEXT with no CHECK, so a
/// restored/imported row (or a caller-constructed input) can
/// still carry either shape. Forwarding a blank name puts a
/// sellable but unidentifiable tile/receipt line on the wire
/// (the wrong item, price, and stock can be rung up under it);
/// an overlong name breaks the receipt/grid layout every
/// producer already bounds. Refuse by field name on both
/// mapping paths; the 255-char boundary (chars, not bytes,
/// like the write doors) stays legitimate.
#[test]
fn map_dto_refuses_a_blank_or_overlong_product_name() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    for bad in ["", "   ", "\t"] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.name = bad.to_string();
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a blank product name must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
            "the refusal must be a typed Validation naming name, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a blank name too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
            "the batch refusal must name name, got: {err:?}"
        );
    }

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.name = "\u{00E9}".repeat(256);
    let err = map_pwd_to_dto(&store, Some(pwd))
        .expect_err("an overlong product name must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
        "the refusal must be a typed Validation naming name, got: {err:?}"
    );

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.name = "\u{00E9}".repeat(255);
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("a 255-char name must still map");
    assert_eq!(dto.name.chars().count(), 255);
}

/// Duplicate tax-assignment laundering through the DTO mappers:
/// `product_taxes` carries `PRIMARY KEY (product_sku, tax_rate_id)`,
/// so an intact table cannot assign one rate to a product twice,
/// but a restored/imported table rebuilt without the PK can. The
/// sale-tax resolver (`resolve_best_tax_rates_for_sku_at`) pushes
/// one resolved rate per junction row and `compute_sale_tax` sums
/// every rate, so a duplicated assignment charges that tax twice.
/// The catalog DTO is the door the operator loads before selling:
/// forwarding the duplicate verbatim lets the double-taxed catalog
/// reach the till unremarked. Refuse by field name on both mapping
/// paths, same fail-closed shape as the duplicate-identity and
/// image-slot guards; distinct assigned rates stay legitimate.
#[test]
fn map_dto_refuses_a_duplicate_tax_rate_assignment() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch(
        "INSERT INTO tax_rates (id, name, rate_bps) VALUES
            ('r-vat', 'VAT', 1100), ('r-city', 'City', 500);
         DROP TABLE product_taxes;
         CREATE TABLE product_taxes (
            product_sku TEXT NOT NULL,
            tax_rate_id TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT '2025-01-01T00:00:00.000Z'
         );
         INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES
            ('LATTE', 'r-vat'), ('LATTE', 'r-vat');",
    )
    .unwrap();
    let store = Store::new(&conn);

    let pwd = store.get_product("LATTE").unwrap().unwrap();
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("a duplicated tax assignment must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "tax_rate_ids"),
        "the refusal must be a typed Validation naming tax_rate_ids, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse a duplicated tax assignment too");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "tax_rate_ids"),
        "the batch refusal must name tax_rate_ids, got: {err:?}"
    );

    // Distinct assigned rates stay legitimate and map verbatim.
    conn.execute_batch(
        "DELETE FROM product_taxes;
         INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES
            ('LATTE', 'r-vat'), ('LATTE', 'r-city');",
    )
    .unwrap();
    let pwd = store.get_product("LATTE").unwrap().unwrap();
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("distinct tax assignments must still map");
    let mut tax_rate_ids = dto.tax_rate_ids.clone();
    tax_rate_ids.sort();
    assert_eq!(
        tax_rate_ids,
        vec!["r-city".to_string(), "r-vat".to_string()]
    );
}

/// Mirror-agreement twin of the image-slot refusal above:
/// `products.image_hash` is a denormalized mirror of the slot-1
/// `product_images` row, maintained in the same transaction by the
/// only writer (`set_product_image` / clear-with-promotion), and the
/// two representations reach different surfaces — the POS grid reads
/// `image_hash`, the detail view reads the slot assignments. A
/// restored/imported row (or caller-constructed input) whose mirror
/// disagrees with slot 1 therefore shows one primary image on the
/// grid and another in detail for the same sellable product, so the
/// operator can ring up the item they saw rather than the one whose
/// price and stock checkout resolves. Refuse by field name on both
/// mapping paths, same fail-closed shape as the image-slot guard;
/// an agreeing pair, alternatives without a primary, and no images
/// at all stay legitimate.
#[test]
fn map_dto_refuses_an_image_hash_mirror_that_disagrees_with_slot_one() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch(
        "INSERT INTO product_images (product_id, slot, hash, position) VALUES
            ('p1', 1, '0123456789abcdef', 0), ('p1', 2, 'fedcba9876543210', 1);
         UPDATE products SET image_hash = '0123456789abcdef' WHERE id = 'p1';",
    )
    .unwrap();
    let store = Store::new(&conn);
    let template = store.get_product("LATTE").unwrap().unwrap().images[0].clone();
    let img = |slot: i32, hash: &str| {
        let mut image = template.clone();
        image.slot = slot;
        image.hash = hash.to_string();
        image
    };

    for (mirror, images) in [
        // Mirror names a different primary than slot 1.
        (
            Some("deadbeefdeadbeef"),
            vec![img(1, "0123456789abcdef"), img(2, "fedcba9876543210")],
        ),
        // Mirror claims a primary no slot-1 assignment backs.
        (Some("0123456789abcdef"), vec![img(2, "fedcba9876543210")]),
        // Slot 1 assigned but the grid mirror never landed.
        (None, vec![img(1, "0123456789abcdef")]),
    ] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.image_hash = mirror.map(str::to_string);
        pwd.images = images;
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a disagreeing image mirror must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "image_hash"),
            "the refusal must be a typed Validation naming image_hash, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a disagreeing image mirror too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "image_hash"),
            "the batch refusal must name image_hash, got: {err:?}"
        );
    }

    // An agreeing mirror/slot-1 pair maps verbatim.
    let pwd = store.get_product("LATTE").unwrap().unwrap();
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("an agreeing image mirror must still map");
    assert_eq!(dto.image_hash.as_deref(), Some("0123456789abcdef"));
    assert_eq!(dto.images.unwrap()[0].hash, "0123456789abcdef");

    // Alternatives without a primary, and no images at all, stay
    // legitimate: neither claims a slot-1 mirror.
    for images in [vec![img(2, "fedcba9876543210")], vec![]] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.image_hash = None;
        pwd.images = images;
        let dto = map_pwd_to_dto(&store, Some(pwd))
            .unwrap()
            .expect("no primary image must still map");
        assert_eq!(dto.image_hash, None);
    }
}

/// Stored-SKU twin of the stored-name refusal above: every
/// producer door caps the SKU at 50 chars (core create, PG
/// create, snapshot sync-apply in both engines), but
/// `products.sku` is unconstrained TEXT with no CHECK and the
/// `Sku` newtype carries no length cap, so a restored/imported
/// row (or a caller-constructed input) can still carry a longer
/// identity. Forwarding it puts a sellable catalog entry on the
/// wire whose sales and stock deductions can never propagate:
/// the snapshot door on every other terminal refuses the same
/// SKU, so money and stock diverge between terminals. Refuse
/// by field name on both mapping paths; the 50-char boundary
/// (chars, not bytes, like the write doors) stays legitimate.
#[test]
fn map_dto_refuses_an_overlong_product_sku() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.sku = foundation::Sku::new("\u{00E9}".repeat(51));
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("an overlong product SKU must refuse, not reach the wire");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "sku"),
        "the refusal must be a typed Validation naming sku, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse an overlong SKU too");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "sku"),
        "the batch refusal must name sku, got: {err:?}"
    );

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.sku = foundation::Sku::new("\u{00E9}".repeat(50));
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("a 50-char SKU must still map");
    assert_eq!(dto.sku.chars().count(), 50);
}

/// Noncanonical tax-assignment twin of the duplicate refusal above:
/// every assignment write door resolves each id against active
/// `tax_rates` by exact match (`ensure_active_tax_rate_ids`), so a
/// blank, padded, control-bearing, or invisible-only
/// `tax_rate_id` can only arrive
/// through a restored/imported `product_taxes` table. It names no
/// rate the sale-tax resolver can find — `get_tax_rate` exact-matches
/// and the resolver silently skips a miss, falling through to the
/// category/default rate — so forwarding it lets the catalog reach
/// the till charging a different tax than the product assignment
/// claims. Refuse by field name on both mapping paths; a canonical
/// id (interior whitespace included, matching the identity rule the
/// snapshot doors apply to reference ids) stays legitimate.
#[test]
fn map_dto_refuses_a_noncanonical_tax_rate_assignment() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch(
        "INSERT INTO tax_rates (id, name, rate_bps) VALUES
            ('r-vat', 'VAT', 1100);
         DROP TABLE product_taxes;
         CREATE TABLE product_taxes (
            product_sku TEXT NOT NULL,
            tax_rate_id TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT '2025-01-01T00:00:00.000Z'
         );",
    )
    .unwrap();
    let store = Store::new(&conn);

    for stored_id in [" r-vat ", "", "r-vat\u{7}", "\u{200b}", "\u{feff}\u{00ad}"] {
        conn.execute_batch("DELETE FROM product_taxes;").unwrap();
        conn.execute(
            "INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES ('LATTE', ?1)",
            rusqlite::params![stored_id],
        )
        .unwrap();
        let pwd = store.get_product("LATTE").unwrap().unwrap();
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a noncanonical tax assignment must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "tax_rate_ids"),
            "the refusal must be a typed Validation naming tax_rate_ids, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a noncanonical tax assignment too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "tax_rate_ids"),
            "the batch refusal must name tax_rate_ids, got: {err:?}"
        );
    }

    // The canonical spelling of the same assignment maps verbatim.
    conn.execute_batch(
        "DELETE FROM product_taxes;
         INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES ('LATTE', 'r-vat');",
    )
    .unwrap();
    let pwd = store.get_product("LATTE").unwrap().unwrap();
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("a canonical tax assignment must still map");
    assert_eq!(dto.tax_rate_ids, vec!["r-vat".to_string()]);
}

/// Image-hash grammar twin of the slot/mirror refusals above: the
/// only writer (`set_product_image`) parses every hash through
/// `Hash16` (exactly 16 lowercase hex) because consumers
/// interpolate it into `{hash}.webp` filesystem paths and image
/// URLs — the POS grid builds `${cacheDir}/images/${hash}.webp`
/// from the DTO `image_hash`, and the detail view does the same
/// per slot. But `product_images.hash` / `products.image_hash`
/// are unconstrained TEXT with no CHECK, so a restored/imported
/// row (or caller-constructed input) can carry a
/// traversal-shaped, uppercase, or truncated hash that this
/// mapper forwarded verbatim onto the wire, where it becomes a
/// path outside the image cache. Refuse by field name on both
/// mapping paths; a grammar-valid hash stays legitimate.
#[test]
fn map_dto_refuses_an_image_hash_outside_the_hash16_grammar() {
    let conn = fresh();
    seed(&conn);
    conn.execute(
        "INSERT INTO product_images (product_id, slot, hash, position) VALUES (?1, 1, ?2, 0)",
        rusqlite::params!["p1", "0123456789abcdef"],
    )
    .unwrap();
    let store = Store::new(&conn);
    let template = store.get_product("LATTE").unwrap().unwrap().images[0].clone();
    let img = |slot: i32, hash: &str| {
        let mut image = template.clone();
        image.slot = slot;
        image.hash = hash.to_string();
        image
    };

    // Traversal, uppercase, truncated, and blank primary hashes,
    // each with an agreeing mirror so only the grammar can refuse.
    for bad in [
        "../../secret",
        "0123456789ABCDEF",
        "0123456789abcde",
        "0123456789abcdef0",
        "",
    ] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.image_hash = Some(bad.to_string());
        pwd.images = vec![img(1, bad)];
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("an out-of-grammar image hash must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "images"),
            "the refusal must be a typed Validation naming images, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse an out-of-grammar image hash too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "images"),
            "the batch refusal must name images, got: {err:?}"
        );
    }

    // An alternative slot is interpolated into the same path shape.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.image_hash = Some("0123456789abcdef".to_string());
    pwd.images = vec![img(1, "0123456789abcdef"), img(2, "../escape")];
    let err = map_pwd_to_dto(&store, Some(pwd))
        .expect_err("an out-of-grammar alternative hash must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "images"),
        "the alternative refusal must name images, got: {err:?}"
    );

    // A grammar-valid primary/alternative pair maps verbatim.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.image_hash = Some("0123456789abcdef".to_string());
    pwd.images = vec![img(1, "0123456789abcdef"), img(5, "fedcba9876543210")];
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("grammar-valid image hashes must still map");
    assert_eq!(dto.image_hash.as_deref(), Some("0123456789abcdef"));
    let images = dto.images.unwrap();
    let hashes: Vec<&str> = images.iter().map(|image| image.hash.as_str()).collect();
    assert_eq!(hashes, vec!["0123456789abcdef", "fedcba9876543210"]);
}

/// Noncanonical-identity twin of the duplicate-identity guard above:
/// the repository lookup door refuses a blank, padded, or
/// control-bearing product id because ids are minted unpadded with
/// no controls and matched exactly, but this mapper forwarded the
/// same spelling onto the wire. Worse, a padded twin (`" p1 "`)
/// evades the batch duplicate guard, which compares ids verbatim,
/// so one catalog can carry two sellable entries for one identity
/// at different prices while every exact-match door downstream
/// refuses (or resolves) only the canonical spelling — the charged
/// price and stock deducted can differ from the tile picked.
/// Refuse by field name on both mapping paths; the canonical id and
/// a legacy interior-space id (which the repository door also
/// exact-matches) stay legitimate.
#[test]
fn map_dto_refuses_a_noncanonical_product_id() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    for bad_id in [" p1 ", "", "   ", "p1\u{7}"] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.id = bad_id.to_string();
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a noncanonical product id must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
            "the refusal must be a typed Validation naming id, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a noncanonical product id too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
            "the batch refusal must name id, got: {err:?}"
        );
    }

    // The padded twin that evades the verbatim duplicate guard:
    // same identity as the canonical entry, different SKU and price.
    let latte = store.get_product("LATTE").unwrap().unwrap();
    let mut twin = store.get_product("BAGEL").unwrap().unwrap();
    twin.product.id = " p1 ".to_string();
    let err = map_products_to_dtos(&store, vec![latte, twin])
        .expect_err("a padded twin of a listed id must refuse, not forward both entries");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
        "the padded-twin refusal must name id, got: {err:?}"
    );

    // Canonical and legacy interior-space ids map verbatim, matching
    // the repository door's exact-match spellings.
    for good_id in ["p1", "front register 1"] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.id = good_id.to_string();
        let dto = map_pwd_to_dto(&store, Some(pwd))
            .unwrap()
            .expect("a canonical product id must still map");
        assert_eq!(dto.id, good_id);
    }
}

/// Twin of the repository-door reference guard: a product whose
/// `category_id` or `default_supplier_id` is blank, padded,
/// control-bearing, or invisible-only names no stored
/// category/supplier under the
/// exact-match lookups downstream — the category-tax resolver
/// silently falls through to the default rate, KDS category
/// routing misses, and supplier lookup resolves to nothing — yet
/// the DTO mapper forwarded the product as sellable (and the
/// supplier spelling onto the wire). Refuse by field name on
/// both mapping paths without echoing the stored value; absent
/// and canonical references (including a legacy interior-space
/// spelling) stay legitimate.
#[test]
fn product_dto_refuses_noncanonical_reference_ids() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    for bad in [
        "",
        "   ",
        " ref-9 ",
        "ref\u{7}9",
        "\u{200b}",
        "\u{feff}\u{00ad}",
    ] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.category_id = Some(bad.to_string());
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a noncanonical category_id must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "category_id"),
            "category_id={bad:?}: refusal must name category_id, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a noncanonical category_id too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "category_id"),
            "batch category_id={bad:?}: refusal must name category_id, got: {err:?}"
        );

        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.default_supplier_id = Some(bad.to_string());
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a noncanonical default_supplier_id must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "default_supplier_id"),
            "default_supplier_id={bad:?}: refusal must name default_supplier_id, got: {err:?}"
        );
        assert!(
            !format!("{err:?}").contains('\u{7}'),
            "the refusal must not echo the stored value, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a noncanonical default_supplier_id too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "default_supplier_id"),
            "batch default_supplier_id={bad:?}: refusal must name default_supplier_id, got: {err:?}"
        );
    }

    // Canonical and legacy interior-space references map verbatim;
    // absent references stay absent.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.category_id = Some("cat 9".to_string());
    pwd.product.default_supplier_id = Some("sup\u{2060}9".to_string());
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("canonical reference ids must still map");
    assert_eq!(dto.default_supplier_id.as_deref(), Some("sup\u{2060}9"));

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.category_id = None;
    pwd.category_name = None;
    pwd.product.default_supplier_id = None;
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("absent reference ids must still map");
    assert_eq!(dto.default_supplier_id, None);
}

/// DTO twin of the repository control-bearing-name guard: the
/// wire name is what the grid renders and the receipt prints, so
/// an ESC/newline in it must refuse on both mapping paths rather
/// than reach the till as a printer command or forged receipt
/// line. A non-ASCII name with interior plain space stays
/// legitimate.
#[test]
fn map_dto_refuses_a_control_bearing_product_name() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    for bad in ["Wid\u{1b}get", "Wid\nget", "Wid\u{7}get", "Wid\tget"] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.name = bad.to_string();
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a control-bearing name must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
            "name={bad:?}: refusal must name name, got: {err:?}"
        );
        assert!(
            !format!("{err:?}").contains('\u{1b}'),
            "the refusal must not echo the stored value, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a control-bearing name too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
            "batch name={bad:?}: refusal must name name, got: {err:?}"
        );
    }

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.name = "Caff\u{00E9} Latte".to_string();
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("a non-ASCII name with interior space must still map");
    assert_eq!(dto.name, "Caff\u{00E9} Latte");
}

/// Category mirror-agreement guard, twin of the image_hash mirror
/// guard: `category_name` is the LEFT JOIN display twin of
/// `products.category_id`, but the DTO forwards only the name
/// while checkout resolves category tax from the id alone
/// (`resolve_best_tax_rates_for_sku_at` reads `products.category_id`
/// and `category_taxes` without touching the `categories` row).
/// A restored/imported row whose category was deleted with FKs
/// off (id present, join name absent) therefore renders as
/// uncategorised on the grid while the till still charges the
/// deleted category's tax; the reverse shape (name present, id
/// absent) displays a category whose tax can never resolve and
/// silently falls through to the default rate. Both must refuse
/// on both mapping paths; linked and unlinked products map.
#[test]
fn map_dto_refuses_a_category_id_and_name_that_disagree() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    // Id present, joined name absent: dangling category reference.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    assert_eq!(pwd.product.category_id.as_deref(), Some("cat-drinks"));
    pwd.category_name = None;
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("a dangling category_id must refuse, not render uncategorised");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "category"),
        "refusal must name category, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse a dangling category_id too");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "category"),
        "batch refusal must name category, got: {err:?}"
    );

    // Name present, id absent: displayed category tax cannot resolve.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.category_id = None;
    assert_eq!(pwd.category_name.as_deref(), Some("Drinks"));
    let err = map_pwd_to_dto(&store, Some(pwd.clone()))
        .expect_err("a category name without its id must refuse");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "category"),
        "refusal must name category, got: {err:?}"
    );
    let err = map_products_to_dtos(&store, vec![pwd])
        .expect_err("the batch mapper must refuse a name without its id too");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "category"),
        "batch refusal must name category, got: {err:?}"
    );

    // Linked (both present) and unlinked (both absent) map verbatim.
    let pwd = store.get_product("LATTE").unwrap().unwrap();
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("a linked category must still map");
    assert_eq!(dto.category.as_deref(), Some("Drinks"));

    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.category_id = None;
    pwd.category_name = None;
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("an unlinked product must still map");
    assert_eq!(dto.category, None);
}

/// Invisible-only identity guard, twin of the CRM/terminal/loyalty
/// doors: format characters (zero-width space, BOM, soft hyphen,
/// word joiner) are neither whitespace nor controls in Rust, so
/// `validate_identity_exact` and the `Sku`/`Barcode` constructors
/// all pass a spelling built only from them. Forwarding one puts
/// a sellable tile on the wire whose id/SKU/barcode renders blank
/// -- visually identical to every other invisible-only spelling
/// (the batch duplicate guard compares verbatim, so `\u{200b}`
/// and `\u{feff}` SKUs coexist at different prices) while stock
/// and tax resolve by the exact invisible spelling. Refuse by
/// field name on both mapping paths; a visible character
/// alongside format characters stays a real, byte-exact identity.
#[test]
fn map_dto_refuses_invisible_only_id_sku_and_barcode() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    for bad in ["\u{200b}", "\u{feff}", "\u{00ad}\u{2060}"] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.id = bad.to_string();
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("an invisible-only product id must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
            "id={bad:?}: refusal must name id, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse an invisible-only id too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
            "batch id={bad:?}: refusal must name id, got: {err:?}"
        );

        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.sku = foundation::Sku::new(bad);
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("an invisible-only SKU must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "sku"),
            "sku={bad:?}: refusal must name sku, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse an invisible-only SKU too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "sku"),
            "batch sku={bad:?}: refusal must name sku, got: {err:?}"
        );

        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.barcode = Some(foundation::Barcode::new(bad).unwrap());
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("an invisible-only barcode must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "barcode"),
            "barcode={bad:?}: refusal must name barcode, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse an invisible-only barcode too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "barcode"),
            "batch barcode={bad:?}: refusal must name barcode, got: {err:?}"
        );
    }

    // A visible character alongside format characters is a real,
    // byte-exact identity and maps verbatim.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.id = "p\u{200b}1".to_string();
    pwd.product.sku = foundation::Sku::new("LA\u{200b}TTE");
    pwd.product.barcode = Some(foundation::Barcode::new("4901\u{200b}234").unwrap());
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("identities with a visible character must still map");
    assert_eq!(dto.id, "p\u{200b}1");
    assert_eq!(dto.sku, "LA\u{200b}TTE");
    assert_eq!(dto.barcode.as_deref(), Some("4901\u{200b}234"));
}

/// Invisible-only name / category-name guard: format characters
/// (zero-width space, BOM, soft hyphen, word joiner) are neither
/// whitespace nor controls in Rust, so the trim-empty and control
/// name checks pass a name built only from them, and the joined
/// `category_name` had no content check at all beyond presence
/// agreement with `category_id`. Forwarding either puts a sellable
/// tile/receipt line (or its displayed category, while checkout
/// charges tax by the category id) rendering blank -- the wrong
/// item, price, and stock can be rung up under it -- and a
/// control-bearing category name (ESC, newline) reaches the wire
/// verbatim. Refuse by field name on both mapping paths; a
/// visible character alongside format characters stays legitimate.
#[test]
fn map_dto_refuses_invisible_only_name_and_blank_or_control_category_name() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    for bad in ["\u{200b}", "\u{feff}", "\u{00ad}\u{2060}"] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.product.name = bad.to_string();
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("an invisible-only product name must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
            "name={bad:?}: refusal must name name, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse an invisible-only name too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "name"),
            "batch name={bad:?}: refusal must name name, got: {err:?}"
        );
    }

    for bad in [
        "\u{200b}",
        "\u{feff}",
        "   ",
        "Drinks\u{1b}p",
        "Drinks\nForged",
    ] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        pwd.category_name = Some(bad.to_string());
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a blank/invisible/control category name must refuse");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "category"),
            "category={bad:?}: refusal must name category, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a bad category name too");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "category"),
            "batch category={bad:?}: refusal must name category, got: {err:?}"
        );
    }

    // Visible characters alongside format characters map verbatim.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.name = "Lat\u{200b}te".to_string();
    pwd.category_name = Some("Dri\u{200b}nks".to_string());
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("names with a visible character must still map");
    assert_eq!(dto.name, "Lat\u{200b}te");
    assert_eq!(dto.category.as_deref(), Some("Dri\u{200b}nks"));
}

/// Control-bearing display fields laundered through the DTO mapper:
/// `brand`, `rack_location`, and `unit` are single-line display
/// text (grid brand cell, rack code, unit of measure) forwarded to
/// the wire verbatim, twin of the name/category-name guards above.
/// No producer door mints a control character in them -- the UI
/// inputs are single-line -- but a restored/imported row, a
/// sync-pulled payload written verbatim, or a caller-constructed
/// `ProductWithDetails` can carry an ESC or newline that forges
/// grid rows and reaches display surfaces verbatim. Refuse by
/// field name on both mapping paths without echoing the value.
/// `notes` is free text where newlines are legitimate and stays
/// forwarded verbatim; absent and ordinary values stay legitimate.
#[test]
fn map_dto_refuses_control_bearing_brand_rack_location_and_unit() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);

    for (field, bad) in [
        ("brand", "Acme\u{1b}p"),
        ("brand", "Acme\nForged"),
        ("rack_location", "A-01\u{1b}p"),
        ("rack_location", "A-01\nForged"),
        ("unit", "pcs\u{7}"),
        ("unit", "kg\nForged"),
    ] {
        let mut pwd = store.get_product("LATTE").unwrap().unwrap();
        match field {
            "brand" => pwd.product.brand = Some(bad.to_string()),
            "rack_location" => pwd.product.rack_location = Some(bad.to_string()),
            _ => pwd.product.unit = Some(bad.to_string()),
        }
        let err = map_pwd_to_dto(&store, Some(pwd.clone()))
            .expect_err("a control-bearing display field must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "{field}={bad:?}: refusal must name {field}, got: {err:?}"
        );
        let err = map_products_to_dtos(&store, vec![pwd])
            .expect_err("the batch mapper must refuse a control-bearing display field too");
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "batch {field}={bad:?}: refusal must name {field}, got: {err:?}"
        );
    }

    // Ordinary display text maps verbatim, and multiline notes --
    // free text, not a single-line display field -- stay legitimate.
    let mut pwd = store.get_product("LATTE").unwrap().unwrap();
    pwd.product.brand = Some("Café".to_string());
    pwd.product.rack_location = Some("A-01-03".to_string());
    pwd.product.unit = Some("kg".to_string());
    pwd.product.notes = Some("line one\nline two".to_string());
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("ordinary display fields and multiline notes must still map");
    assert_eq!(dto.brand.as_deref(), Some("Café"));
    assert_eq!(dto.rack_location.as_deref(), Some("A-01-03"));
    assert_eq!(dto.unit.as_deref(), Some("kg"));
    assert_eq!(dto.notes.as_deref(), Some("line one\nline two"));
}

/// Cross-identity twin of the duplicate id/SKU/barcode refusal
/// above: uniqueness within each identity kind does not stop one
/// product's barcode from equalling a DIFFERENT product's SKU.
/// The code-entry doors then resolve that one code to different
/// products depending on how it arrives -- the scanner door
/// matches barcode only, while typed code entry matches
/// `sku == code || barcode == code` first-in-list -- so the same
/// code can ring up either product's price and deduct either
/// product's stock. No producer door cross-checks the two
/// identity kinds (create/update rely on the per-kind unique
/// indexes), so a restored/imported or caller-constructed catalog
/// can carry the collision. The batch mapper must refuse it in
/// either list order; a product whose barcode equals its OWN SKU
/// (the internal-label convention) resolves to itself at every
/// door and stays legitimate.
#[test]
fn map_products_to_dtos_refuses_barcode_that_is_another_products_sku() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let latte = store.get_product("LATTE").unwrap().unwrap();
    assert_eq!(
        latte.product.barcode.as_ref().unwrap().as_str(),
        "4901234567890"
    );

    // A second product whose SKU is the latte's barcode, at a
    // different price: one code, two sellable identities.
    let mut impostor = latte.clone();
    impostor.product.id = "p-impostor".to_string();
    impostor.product.sku = foundation::Sku::new("4901234567890");
    impostor.product.barcode = None;
    impostor.product.price.minor_units = 999;

    for products in [
        vec![latte.clone(), impostor.clone()],
        vec![impostor, latte.clone()],
    ] {
        let err = map_products_to_dtos(&store, products)
            .expect_err("a barcode that is another product's SKU must refuse, not reach the wire");
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "barcode"),
            "the refusal must be a typed Validation naming barcode, got: {err:?}"
        );
    }

    // Own barcode == own SKU stays legitimate.
    let mut own_label = latte.clone();
    own_label.product.barcode = Some(foundation::Barcode::new("LATTE").unwrap());
    let dtos = map_products_to_dtos(&store, vec![own_label])
        .expect("a product whose barcode equals its own SKU must still map");
    assert_eq!(dtos.len(), 1);
    assert_eq!(dtos[0].barcode.as_deref(), Some("LATTE"));
}

/// The duplicate-identity refusal must not echo the duplicated
/// identity: the batch guard runs before the per-product guards,
/// so a duplicated control-bearing id (ESC/newline from a
/// restored/imported row or caller-constructed list) reached the
/// error verbatim -- and from there logs and the wire, where it
/// forges log lines and terminal output -- while every other
/// refusal in this mapper deliberately withholds the
/// caller-controlled value. A duplicated overlong SKU/barcode
/// likewise echoed unbounded. Refuse by field name only.
#[test]
fn map_products_to_dtos_duplicate_identity_refusal_does_not_echo_the_identity() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let latte = store.get_product("LATTE").unwrap().unwrap();

    let message_of = |err: CoreError| match err {
        CoreError::Validation { field, message } => (field, message),
        other => panic!("expected a typed Validation refusal, got: {other:?}"),
    };

    // Duplicated control-bearing id.
    let forged_id = "p1\u{1b}[31mFORGED\nsecond line".to_string();
    let mut first = latte.clone();
    first.product.id = forged_id.clone();
    first.product.barcode = None;
    let mut twin = first.clone();
    twin.product.sku = foundation::Sku::new("LATTE-ALT");
    let (field, message) = message_of(
        map_products_to_dtos(&store, vec![first, twin])
            .expect_err("two products sharing one id must refuse"),
    );
    assert_eq!(field, "id");
    assert!(
        !message.contains('\u{1b}') && !message.contains('\n') && !message.contains("FORGED"),
        "the refusal must not echo the control-bearing id, got: {message:?}"
    );

    // Duplicated overlong SKU.
    let long_sku = "S".repeat(500);
    let mut first = latte.clone();
    first.product.sku = foundation::Sku::new(long_sku.clone());
    first.product.barcode = None;
    let mut twin = first.clone();
    twin.product.id = "p1-alt".to_string();
    let (field, message) = message_of(
        map_products_to_dtos(&store, vec![first, twin])
            .expect_err("two products sharing one SKU must refuse"),
    );
    assert_eq!(field, "sku");
    assert!(
        !message.contains(&"S".repeat(64)),
        "the refusal must not echo the overlong SKU, got {} chars",
        message.chars().count()
    );

    // Duplicated overlong barcode.
    let long_barcode = "9".repeat(500);
    let mut first = latte.clone();
    first.product.barcode = Some(foundation::Barcode::new(long_barcode).unwrap());
    let mut twin = first.clone();
    twin.product.id = "p1-alt".to_string();
    twin.product.sku = foundation::Sku::new("LATTE-ALT");
    let (field, message) = message_of(
        map_products_to_dtos(&store, vec![first, twin])
            .expect_err("two products sharing one barcode must refuse"),
    );
    assert_eq!(field, "barcode");
    assert!(
        !message.contains(&"9".repeat(64)),
        "the refusal must not echo the overlong barcode, got {} chars",
        message.chars().count()
    );
}

/// A catalog larger than SQLite's bound-variable limit
/// (`SQLITE_MAX_VARIABLE_NUMBER`, 32,766 on the bundled 3.4x) must
/// still map: the batch tax read builds one `?N` placeholder per
/// SKU, so an unchunked read fails the WHOLE catalog load with
/// "too many SQL variables" once the catalog crosses the limit --
/// the POS grid goes empty for exactly the large catalogs the
/// batch read exists to serve. Tax assignments at both ends of
/// the list must still resolve to their own SKUs.
#[test]
fn map_products_to_dtos_maps_a_catalog_beyond_the_sqlite_variable_limit() {
    let conn = fresh();
    seed(&conn);
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO tax_rates (id, name, rate_bps) VALUES ('r-vat', 'VAT', 1100);
         INSERT INTO product_taxes (product_sku, tax_rate_id) VALUES
            ('SKU-00000', 'r-vat'), ('SKU-32766', 'r-vat');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let mut base = store.get_product("LATTE").unwrap().unwrap();
    base.product.barcode = None;
    let products: Vec<_> = (0..=32_766)
        .map(|i| {
            let mut pwd = base.clone();
            pwd.product.id = format!("p-{i}");
            pwd.product.sku = foundation::Sku::new(format!("SKU-{i:05}"));
            pwd
        })
        .collect();

    let dtos = map_products_to_dtos(&store, products)
        .expect("a catalog beyond the SQLite variable limit must still map");
    assert_eq!(dtos.len(), 32_767);
    assert_eq!(dtos[0].tax_rate_ids, vec!["r-vat".to_string()]);
    assert_eq!(dtos[32_766].sku, "SKU-32766");
    assert_eq!(dtos[32_766].tax_rate_ids, vec!["r-vat".to_string()]);
    assert!(dtos[1].tax_rate_ids.is_empty());
}

/// Garbled product stamps laundered onto the wire, twin of the
/// repository door: the DTO forwards `created_at` and
/// `price_updated_at` verbatim, so a restored/imported row (or a
/// caller-constructed input) carrying a non-timestamp reaches the
/// POS as a sellable tile whose price-age maths parses NaN -- the
/// stale-price warning silently never fires -- and a
/// control-bearing spelling reaches display/log surfaces verbatim.
/// Refuse by field name without echoing the value; an offset
/// spelling of a real instant canonicalises to the
/// UTC-millisecond form every writer stamps, and the legacy blank
/// `price_updated_at` stays absent.
#[test]
fn product_dto_refuses_garbled_stamps_and_canonicalises_offsets() {
    let conn = fresh();
    seed(&conn);
    let store = Store::new(&conn);
    let base = store.get_product("LATTE").unwrap().unwrap();

    for (field, bad) in [
        ("created_at", "not-a-timestamp"),
        ("created_at", "2025-01-01 00:00:00"),
        ("price_updated_at", "garbage\u{1b}p"),
        ("price_updated_at", "2016-12-31T23:59:60Z"),
        ("created_at", "9999-12-31T23:00:00-02:00"),
    ] {
        let mut pwd = base.clone();
        match field {
            "created_at" => pwd.product.created_at = bad.to_string(),
            _ => pwd.product.price_updated_at = bad.to_string(),
        }
        let err = map_pwd_to_dto(&store, Some(pwd))
            .expect_err("a garbled stamp must refuse at the DTO door");
        assert!(
            matches!(&err, CoreError::Validation { field: f, message } if *f == field && !message.contains(bad)),
            "{field}={bad:?}: refusal must name {field} without echoing it, got: {err:?}"
        );
    }

    let mut pwd = base;
    pwd.product.created_at = "2025-01-01T07:00:00+07:00".to_string();
    pwd.product.price_updated_at = String::new();
    let dto = map_pwd_to_dto(&store, Some(pwd))
        .unwrap()
        .expect("an offset stamp is a real instant");
    assert_eq!(dto.created_at, "2025-01-01T00:00:00.000Z");
    assert_eq!(dto.price_updated_at, "");
}
