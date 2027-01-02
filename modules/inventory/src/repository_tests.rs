use super::*;

use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_product(conn: &Connection, id: &str, sku: &str, name: &str, price: i64, currency: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'retail', 1, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params![id, sku, name, price, currency],
    )
    .unwrap();
}

/// A failed `is_active` read must REFUSE, not report the product as active.
///
/// `is_active: row.get::<_, i64>(18).unwrap_or(1) != 0` made a failed column read
/// mean "active" — the permissive direction, and the opposite of `track_serial` one
/// field up, which defaults to `0`. The mapper's own note at `image_hash` records the
/// general hazard: a failed read returns a silently wrong answer either way, so the
/// default must be one that cannot claim the product is sellable.
///
/// Dropping the column is the discriminating input: `products` loses `is_active` while
/// the rest of the row stays valid, so the assertion is about THIS read rather than
/// about a broken database. The table is rebuilt rather than altered because SQLite
/// cannot drop a column here, preserving every other column's position.
#[test]
fn a_failed_is_active_read_refuses_rather_than_reporting_active() {
    let conn = fresh();
    seed_product(&conn, "p-inactive", "SKU-INACT", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    // Sanity first, so a failure below is caused by the removed column rather than
    // by a fixture that never worked.
    assert!(repo.get_product("p-inactive").unwrap().unwrap().is_active);

    conn.execute_batch(
        r#"ALTER TABLE products RENAME TO products_full;
CREATE TABLE products AS SELECT id, sku, name, price_minor, currency, category_id,
    barcode, created_at, updated_at, price_updated_at, track_serial, product_type,
    version, cost_minor, brand, rack_location, notes, unit, default_supplier_id,
    popularity_score, image_hash FROM products_full;"#,
    )
    .expect("rebuild products without is_active");

    let err = repo
        .get_product("p-inactive")
        .expect_err("a failed is_active read must not be reported as active");
    let msg = format!("{err:?}");
    assert!(
        msg.contains("is_active") || msg.contains("no such column"),
        "the refusal must name the real cause, got: {msg}"
    );
}

#[test]
fn get_product_returns_none_for_missing_id() {
    let conn = fresh();
    let repo = InventoryRepository::new(&conn);
    assert!(repo.get_product("does-not-exist").unwrap().is_none());
}

#[test]
fn get_product_roundtrip() {
    let conn = fresh();
    seed_product(&conn, "p-1", "SKU-001", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    let p = repo.get_product("p-1").unwrap().unwrap();
    assert_eq!(p.id, "p-1");
    assert_eq!(p.sku.as_str(), "SKU-001");
    assert_eq!(p.name, "Widget");
    assert_eq!(p.price.minor_units, 1500);
    assert_eq!(p.price.currency.to_string(), "USD");
    assert!(p.is_active);
}

#[test]
fn get_product_with_optional_fields() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at, cost_minor, brand, rack_location, notes, unit)
         VALUES ('p-opt', 'OPT-SKU', 'Optional', 100, 'USD', 'retail', 1, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 750, 'BrandX', 'A-01', 'Some notes', 'pcs')",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-opt").unwrap().unwrap();
    assert_eq!(p.cost_minor, 750);
    assert_eq!(p.brand.as_deref(), Some("BrandX"));
    assert_eq!(p.rack_location.as_deref(), Some("A-01"));
    assert_eq!(p.notes.as_deref(), Some("Some notes"));
    assert_eq!(p.unit.as_deref(), Some("pcs"));
}

/// `image_hash` is read from index 21, the column the SELECT actually lists there.
///
/// The mapper is positional and the SELECT is 22 columns, with `popularity_score`
/// at 20 and `image_hash` LAST at 21. The pre-fix code read `row.get(20)` for
/// `image_hash`, so the DTO carried the product's popularity SCORE and the real
/// column was never read at all.
///
/// This survived because the two spellings agree on the existing fixtures:
/// `seed_product` sets neither column, so both return `None`, and nothing else in
/// this file asserts `image_hash`. The pin sets BOTH to distinct non-null values,
/// which is the only way the swap is observable, and asserts each lands on its own
/// field.
#[test]
fn get_product_reads_image_hash_from_its_own_column_not_the_popularity_score() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at, popularity_score, image_hash)
         VALUES ('p-img', 'IMG-SKU', 'Imaged', 100, 'USD', 'retail', 1, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 42.5, 'deadbeefdeadbeef')
         ",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-img").unwrap().unwrap();
    assert_eq!(
        p.image_hash.as_deref(),
        Some("deadbeefdeadbeef"),
        "image_hash must come from the image_hash column, not from popularity_score"
    );
}

#[test]
fn get_product_with_barcode() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at, barcode)
         VALUES ('p-bc', 'BC-SKU', 'Barcode', 100, 'USD', 'retail', 1, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '1234567890128')",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-bc").unwrap().unwrap();
    assert!(p.barcode.is_some());
}

#[test]
fn get_product_inactive() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at)
         VALUES ('p-inact', 'INACT', 'Inactive', 100, 'USD', 'retail', 1, 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-inact").unwrap().unwrap();
    assert!(!p.is_active);
}

#[test]
fn get_product_restaurant_type() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at)
         VALUES ('p-rest', 'REST-1', 'Meal', 5000, 'IDR', 'restaurant', 1, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-rest").unwrap().unwrap();
    assert_eq!(p.product_type, ProductType::Restaurant);
}

#[test]
fn get_product_service_type() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at)
         VALUES ('p-svc', 'SVC-1', 'Service', 0, 'USD', 'service', 1, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-svc").unwrap().unwrap();
    assert_eq!(p.product_type, ProductType::Service);
}

#[test]
fn get_product_unknown_type_defaults_to_retail() {
    let conn = fresh();
    // The 20261020 migration constrains product_type to
    // ('retail', 'restaurant', 'service'), so an unknown value cannot be written
    // through ordinary SQL any more. Forge the row with SQLite's own escape
    // hatch — which is what a value written outside the constraint (external
    // edit, restored database file) actually looks like — so the reader's
    // coercion is still pinned. The write-side invariant is pinned by
    // products_tests.rs; the legacy backfill by migrations_tests.rs.
    conn.execute("PRAGMA ignore_check_constraints = ON", [])
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, is_active, created_at, updated_at)
         VALUES ('p-unk', 'UNK-1', 'Unknown', 100, 'USD', 'nonexistent', 1, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute("PRAGMA ignore_check_constraints = OFF", [])
        .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-unk").unwrap().unwrap();
    // Unknown product type defaults to Retail
    assert_eq!(p.product_type, ProductType::Retail);
}

#[test]
fn get_product_default_optional_fields_are_none() {
    let conn = fresh();
    seed_product(&conn, "p-min", "MIN-1", "Minimal", 50, "USD");
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-min").unwrap().unwrap();
    assert!(p.barcode.is_none());
    assert!(p.brand.is_none());
    assert!(p.rack_location.is_none());
    assert!(p.notes.is_none());
    assert!(p.unit.is_none());
    assert!(p.default_supplier_id.is_none());
}

// ── P3.2/P3.5: the repository is namespace-checked ──────────────────────

/// The wrap must not have widened the module's reach: its own table passes the
/// ownership check, a foreign table through the same handle is refused.
#[test]
fn the_repository_is_scoped_to_its_own_namespace() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    let ns = NamespacedStore::new(Store::new(&conn), ModuleId("inventory"), Grants::none());

    ns.own()
        .query("SELECT 1 FROM products", [], |row| row.get::<_, i64>(0))
        .expect("inventory must be allowed to read its own table");

    let err = ns
        .own()
        .query("SELECT 1 FROM sales", [], |row| row.get::<_, i64>(0))
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "expected Foreign on sales, got {err:?}"
    );
}

// NOTE: the get_stock/adjust_stock_tx pair
// `inventory.sku` and `inventory.low_stock_threshold`, columns the migrations do not
// carry, and had no caller left once InventoryService's wrappers went.

/// A stored row whose currency does not parse must refuse, naming the field:
/// silently defaulting the currency would misprice every sale of the product.
#[test]
fn get_product_refuses_an_unparseable_currency() {
    let conn = fresh();
    seed_product(&conn, "p-bad-cur", "SKU-BADCUR", "Widget", 1500, "US");
    let repo = InventoryRepository::new(&conn);
    let err = repo
        .get_product("p-bad-cur")
        .expect_err("an unparseable currency must refuse");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "currency"),
        "the refusal must be a typed Validation naming the currency field, got: {err:?}"
    );
}

/// Same fail-closed rule for the SKU: an invalid stored SKU is a data
/// integrity problem to surface, not a product to sell under a repaired code.
#[test]
fn get_product_refuses_an_invalid_sku() {
    let conn = fresh();
    seed_product(&conn, "p-bad-sku", "   ", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);
    let err = repo
        .get_product("p-bad-sku")
        .expect_err("an invalid SKU must refuse");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "sku"),
        "the refusal must be a typed Validation naming the sku field, got: {err:?}"
    );
}

/// An unreadable (non-text) `product_type` is distinct from both a
/// stored 'retail' and a NULL: the mapper warns and treats it as
/// NULL, so the product still reads back with the default type
/// rather than failing the whole lookup or inventing a type. The
/// CHECK on the column must be bypassed to forge the row.
#[test]
fn get_product_warns_and_defaults_when_product_type_is_unreadable() {
    let conn = fresh();
    seed_product(&conn, "p-blob", "BLOB-1", "Widget", 1500, "USD");
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE products SET product_type = x'00ff' WHERE id = 'p-blob'",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo
        .get_product("p-blob")
        .expect("an unreadable product_type must not fail the lookup")
        .expect("the product row exists");
    assert_eq!(p.product_type, ProductType::Retail);
    assert_eq!(p.sku.as_str(), "BLOB-1");
}

/// Every `unwrap_or` default in `map_product_row` must REFUSE on an
/// unreadable stored value instead of inventing a plausible one.
///
/// The schema declares `track_serial`, `version` and `cost_minor`
/// NOT NULL with defaults, and the text columns nullable — so a NULL
/// already reads as `None` through `Option<String>` and the defaults
/// never fired for absence. They fired only on real corruption (a
/// TEXT value in an INTEGER column, a BLOB in a TEXT column), and
/// each replacement was a silent wrong answer: `cost_minor: 0`
/// (money: margin computed against a free product), `version: 1`
/// (the optimistic-concurrency token rewound, so a stale writer
/// passes the CAS), `track_serial: false` (serial capture silently
/// off), and `None` for supplier/brand/rack/notes/unit/image (the
/// stored value silently dropped). `kasirmu-core`'s `row_to_product`
/// already ruled this exact family: propagate with `?`. This pins
/// the inventory mapper to the same ruling, column by column, so
/// reverting any single default fails here.
#[test]
fn get_product_refuses_unreadable_stored_values_instead_of_defaulting() {
    let conn = fresh();
    seed_product(&conn, "p-corrupt", "CORRUPT-1", "Widget", 1500, "USD");
    // Forging corruption is the point: FK enforcement would refuse
    // the BLOB supplier id at write time, which is not the read
    // path under test.
    // CHECK constraints are part of the same story: `track_serial`
    // carries the Boolean B `CHECK (track_serial IN (0, 1))`, so a
    // forged text value would be refused at WRITE time unless the
    // constraint is bypassed for the duration of the forgery. FK
    // and CHECK both off, then the read path is what is under test.
    conn.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    let repo = InventoryRepository::new(&conn);
    assert!(repo.get_product("p-corrupt").unwrap().is_some());

    // (column, corrupt literal, restore literal)
    // Mutation pins (2026-12-30, Coding Agent #3): the first nine
    // columns were pinned, but swallowing an unreadable name,
    // category, barcode, timestamp, price, currency, or SKU into a
    // default (empty name, no category, price 0) survived. Every
    // column the mapper reads is now in the matrix.
    let cases: [(&str, &str, &str); 18] = [
        ("name", "x'00ff'", "'Widget'"),
        ("category_id", "x'00ff'", "NULL"),
        ("barcode", "x'00ff'", "NULL"),
        ("created_at", "x'00ff'", "'2025-01-01T00:00:00.000Z'"),
        ("updated_at", "x'00ff'", "'2025-01-01T00:00:00.000Z'"),
        ("price_updated_at", "x'00ff'", "''"),
        ("price_minor", "'not-a-price'", "1500"),
        ("currency", "x'00ff'", "'USD'"),
        ("sku", "x'00ff'", "'CORRUPT-1'"),
        ("track_serial", "'not-a-flag'", "0"),
        ("version", "'not-a-version'", "1"),
        ("cost_minor", "'not-a-cost'", "0"),
        ("brand", "x'00ff'", "NULL"),
        ("rack_location", "x'00ff'", "NULL"),
        ("notes", "x'00ff'", "NULL"),
        ("unit", "x'00ff'", "NULL"),
        ("default_supplier_id", "x'00ff'", "NULL"),
        ("image_hash", "x'00ff'", "NULL"),
    ];
    for (column, corrupt, restore) in cases {
        conn.execute(
            &format!("UPDATE products SET {column} = {corrupt} WHERE id = 'p-corrupt'"),
            [],
        )
        .unwrap();
        let result = repo.get_product("p-corrupt");
        conn.execute(
            &format!("UPDATE products SET {column} = {restore} WHERE id = 'p-corrupt'"),
            [],
        )
        .unwrap();
        assert!(
            result.is_err(),
            "an unreadable {column} must refuse, not default; got {result:?}"
        );
    }
    // The row is intact again once every column is restored.
    assert!(repo.get_product("p-corrupt").unwrap().is_some());
}

/// A whitespace-only stored barcode reads as absent, not as an
/// identity and not as a refusal: `Barcode::new` rejects only
/// empty/whitespace, and the write path normalises the same value
/// to absent, so the reader agreeing keeps one meaning for the
/// stored shape. Pinned so the fail-closed sweep above does not
/// later turn this display/identity-optional field into a lookup
/// failure for a value the catalog itself can carry.
#[test]
fn get_product_reads_a_whitespace_barcode_as_absent() {
    let conn = fresh();
    seed_product(&conn, "p-ws-bc", "WS-BC-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET barcode = '   ' WHERE id = 'p-ws-bc'",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo
        .get_product("p-ws-bc")
        .expect("a whitespace barcode must not fail the lookup")
        .expect("the product row exists");
    assert!(p.barcode.is_none());
    assert_eq!(p.sku.as_str(), "WS-BC-1");
}

/// A control-bearing stored barcode must refuse, not read as absent
/// (AGENT3-2138-INVENTORY-BARCODE-LOSS-01): the barcode is the
/// scanner identity, so silently dropping it reports a product as
/// barcode-less while the stored row claims an identity no scanner
/// can match -- the barcode can then be re-assigned to another
/// product and a scan rings up the wrong item, price, and stock.
/// Whitespace-only stays absent (pinned above: the write path
/// normalises it to absent) and padded spellings still trim (pinned
/// below); only a value `Barcode::new` rejects for control
/// characters -- a shape no write door stores -- refuses, by field
/// name like the currency/SKU arms in the same mapper.
#[test]
fn get_product_refuses_a_control_bearing_stored_barcode() {
    let conn = fresh();
    seed_product(&conn, "p-ctl-bc", "CTL-BC-1", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);
    for bad in ["123\u{7}456", "\u{1b}[31m123456", "123456\u{0}"] {
        conn.execute(
            "UPDATE products SET barcode = ?1 WHERE id = 'p-ctl-bc'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo
            .get_product("p-ctl-bc")
            .expect_err("a control-bearing stored barcode must refuse, not read as absent");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "barcode"),
            "refusal must name the barcode field, got {err:?}"
        );
    }
}

/// A blank, padded, or control-bearing id is an incoherent identity,
/// not an unknown one: product ids are minted unpadded with no
/// controls, so `" p-1 "` can never exact-match the stored `p-1` row.
/// Before this guard such a lookup returned `Ok(None)` — the same
/// answer as a genuinely unknown id — so a caller holding a garbled
/// spelling of an existing product was told it does not exist, with
/// no signal that the identity itself was malformed. Refuse with a
/// typed Validation naming the id field (never trim into the row it
/// almost names), while a well-formed unknown id keeps returning
/// `Ok(None)` and the exact id still resolves. Interior plain space
/// is deliberately NOT refused, mirroring the sale-line SKU guard: a
/// stored legacy id carrying one can still exact-match.
#[test]
fn get_product_refuses_a_blank_padded_or_control_bearing_id() {
    let conn = fresh();
    seed_product(&conn, "p-1", "SKU-001", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    for bad_id in [
        "", "   ", " p-1", "p-1 ", " p-1 ", "\tp-1", "p-\t1", "p-\u{7}1",
    ] {
        let err = repo
            .get_product(bad_id)
            .expect_err("a blank/padded/control product id must refuse, not read as absent");
        assert!(
            matches!(err, InventoryError::Validation { field: "id", .. }),
            "the refusal must be a typed Validation naming the id field for {bad_id:?}, got: {err:?}"
        );
    }

    // The preserved contract: exact id resolves, well-formed unknown
    // id is still Ok(None), not an error.
    assert_eq!(repo.get_product("p-1").unwrap().unwrap().id, "p-1");
    assert!(repo.get_product("no-such-id").unwrap().is_none());

    // Interior plain space is deliberately allowed (see the guard's
    // doc): a stored legacy id carrying one must still exact-match.
    // Mutation pin (2026-12-30, Coding Agent #3): adding a blanket
    // `id.contains(' ')` refusal survived the suite because no
    // fixture ever stored such an id.
    seed_product(&conn, "p 1", "SKU-SPACE", "Spaced", 100, "USD");
    assert_eq!(repo.get_product("p 1").unwrap().unwrap().id, "p 1");
}

/// Mutation pin (2026-12-28, Coding Agent #3): the positional row mapper
/// survived track_serial inversion, category_id reading the supplier
/// column, and a created_at/updated_at swap because no fixture set those
/// columns to distinct values and asserted them. Seed EVERY column with a
/// distinct value and assert every field, so any index swap or boolean
/// inversion in `map_product_row` is observable.
#[test]
fn get_product_maps_every_column_to_its_own_field() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES ('cat-9', 'Cat Nine', '#000000', '');
         INSERT INTO suppliers (id, code, name, created_at, updated_at)
             VALUES ('sup-9', 'SUP-9', 'Supplier Nine', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode,
             created_at, updated_at, price_updated_at, track_serial, product_type, version,
             cost_minor, brand, rack_location, notes, unit, is_active, default_supplier_id,
             popularity_score, image_hash)
         VALUES ('p-full', 'FULL-1', 'Full Row', 1500, 'IDR', 'cat-9', '1234567890128',
             '2025-01-02T03:04:05.000Z', '2025-02-03T04:05:06.000Z', '2025-03-04T05:06:07.000Z',
             1, 'restaurant', 7, 750, 'BrandX', 'A-01', 'Some notes', 'pcs', 1, 'sup-9',
             42.5, 'deadbeefdeadbeef')",
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-full").unwrap().unwrap();
    assert_eq!(p.id, "p-full");
    assert_eq!(p.sku.as_str(), "FULL-1");
    assert_eq!(p.name, "Full Row");
    assert_eq!(p.price.minor_units, 1500);
    assert_eq!(p.price.currency.to_string(), "IDR");
    assert_eq!(p.category_id.as_deref(), Some("cat-9"));
    assert_eq!(
        p.barcode.as_ref().map(ToString::to_string).as_deref(),
        Some("1234567890128")
    );
    assert_eq!(p.created_at, "2025-01-02T03:04:05.000Z");
    assert_eq!(p.updated_at, "2025-02-03T04:05:06.000Z");
    assert_eq!(p.price_updated_at, "2025-03-04T05:06:07.000Z");
    assert!(p.track_serial, "track_serial=1 must read as true");
    assert_eq!(p.product_type, ProductType::Restaurant);
    assert_eq!(p.version, 7);
    assert_eq!(p.cost_minor, 750);
    assert_eq!(p.brand.as_deref(), Some("BrandX"));
    assert_eq!(p.rack_location.as_deref(), Some("A-01"));
    assert_eq!(p.notes.as_deref(), Some("Some notes"));
    assert_eq!(p.unit.as_deref(), Some("pcs"));
    assert!(p.is_active);
    assert_eq!(p.default_supplier_id.as_deref(), Some("sup-9"));
    assert_eq!(p.image_hash.as_deref(), Some("deadbeefdeadbeef"));
}

/// Stored `track_serial` outside {0, 1} (the 20261229 CHECK refuses
/// such a row at write, so this is tampered/restored material) must refuse,
/// never project as serial-tracking via `!= 0`: core checkout lookups
/// already refuse it, so this mapper disagreeing would enable serial
/// behaviour the checkout door rejects as corrupt.
#[test]
fn non_boolean_track_serial_refuses_on_get_product() {
    let conn = fresh();
    seed_product(&conn, "p-serial", "SKU-SERIAL", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE products SET track_serial = ?1 WHERE id = 'p-serial'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo.get_product("p-serial").unwrap_err();
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "track_serial"),
            "stored track_serial={bad} must refuse, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    for (stored, tracking) in [(1_i64, true), (0, false)] {
        conn.execute(
            "UPDATE products SET track_serial = ?1 WHERE id = 'p-serial'",
            rusqlite::params![stored],
        )
        .unwrap();
        assert_eq!(
            repo.get_product("p-serial").unwrap().unwrap().track_serial,
            tracking
        );
    }
}

/// Stored `is_active` outside {0, 1} (the 20261229 CHECK refuses
/// such a row at write, so this is tampered/restored material) must refuse,
/// never project as active/sellable via `!= 0`: core product
/// projections already refuse it (exact_bool), so this mapper
/// disagreeing would report sellable a row core rejects as corrupt.
#[test]
fn non_boolean_is_active_refuses_on_get_product() {
    let conn = fresh();
    seed_product(&conn, "p-active", "SKU-ACTIVE", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE products SET is_active = ?1 WHERE id = 'p-active'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo.get_product("p-active").unwrap_err();
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "is_active"),
            "stored is_active={bad} must refuse, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    for (stored, active) in [(1_i64, true), (0, false)] {
        conn.execute(
            "UPDATE products SET is_active = ?1 WHERE id = 'p-active'",
            rusqlite::params![stored],
        )
        .unwrap();
        assert_eq!(
            repo.get_product("p-active").unwrap().unwrap().is_active,
            active
        );
    }
}

/// Mutation pin (2026-12-30, Coding Agent #3): dropping a
/// whitespace-padded stored barcode survived because no fixture
/// stored one. `Barcode::new` trims, and the core row mapper reads
/// the same column through the same constructor, so the padded
/// spelling reads as its trimmed identity here too — one meaning
/// for the stored shape across both mappers.
#[test]
fn get_product_reads_a_padded_barcode_as_its_trimmed_identity() {
    let conn = fresh();
    seed_product(&conn, "p-pad-bc", "PAD-BC-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET barcode = ' 1234567890128 ' WHERE id = 'p-pad-bc'",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let p = repo.get_product("p-pad-bc").unwrap().unwrap();
    assert_eq!(
        p.barcode.as_ref().map(ToString::to_string).as_deref(),
        Some("1234567890128")
    );
}

/// Twin of the DTO money-sign refusal: `products.cost_minor` has
/// no CHECK and every write door refuses a negative cost
/// (COST-SIGN-01), so a stored negative is corrupt data (pre-fix,
/// restored, or imported row). This mapper already refuses corrupt
/// currency/SKU/boolean spellings by field name; forwarding a
/// negative cost would hand callers a product whose margin reads
/// as inflated profit. Zero cost (unknown cost) stays legitimate.
#[test]
fn get_product_refuses_a_negative_stored_cost() {
    let conn = fresh();
    seed_product(&conn, "p-neg-cost", "NEG-COST-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET cost_minor = -500 WHERE id = 'p-neg-cost'",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);
    let err = repo
        .get_product("p-neg-cost")
        .expect_err("a negative stored cost must refuse, not read back");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "cost_minor"),
        "the refusal must be a typed Validation naming cost_minor, got: {err:?}"
    );

    conn.execute(
        "UPDATE products SET cost_minor = 0 WHERE id = 'p-neg-cost'",
        [],
    )
    .unwrap();
    let p = repo
        .get_product("p-neg-cost")
        .unwrap()
        .expect("zero cost must still read back");
    assert_eq!(p.cost_minor, 0);
}

/// `products.version` is the optimistic-concurrency token: minted
/// at 1 (schema DEFAULT 1, `default_version`) and only ever
/// incremented by write doors, with no CHECK on the column. A
/// stored 0 or negative is therefore corrupt data (restored or
/// imported row). Forwarding it hands callers a CAS token from
/// before the product existed: a writer holding that rewound
/// version can match the row and overwrite a newer price, and the
/// next increment lands back on a version a stale holder may
/// already carry. Same fail-closed shape as the negative-cost
/// refusal above; version 1 (fresh product) stays legitimate.
#[test]
fn get_product_refuses_a_non_positive_stored_version() {
    let conn = fresh();
    seed_product(&conn, "p-ver", "VER-1", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    for bad in [0_i64, -3] {
        conn.execute(
            "UPDATE products SET version = ?1 WHERE id = 'p-ver'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo
            .get_product("p-ver")
            .expect_err("a non-positive stored version must refuse, not read back");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "version"),
            "version {bad}: refusal must be a typed Validation naming version, got: {err:?}"
        );
    }

    conn.execute("UPDATE products SET version = 1 WHERE id = 'p-ver'", [])
        .unwrap();
    let p = repo
        .get_product("p-ver")
        .unwrap()
        .expect("version 1 must still read back");
    assert_eq!(p.version, 1);
}

/// Ceiling twin of the non-positive version refusal above: a stored
/// `version` at `i64::MAX` is corrupt data (restored or imported
/// row; no write door mints it, the token only increments from 1).
/// Forwarding it hands callers a CAS token that can never advance:
/// every write door computes `version + 1` (SQL increment on
/// update/image doors, the delete door's tombstone version in
/// Rust), which overflows at the ceiling -- the update fails as a
/// storage fault and a wrapped tombstone version loses conflict
/// resolution to the last update, resurrecting a deleted product
/// at its old price and stock. Refuse by field name like the
/// non-positive arm; `i64::MAX - 1` (one increment still
/// representable) stays legitimate.
#[test]
fn get_product_refuses_a_stored_version_at_the_i64_ceiling() {
    let conn = fresh();
    seed_product(&conn, "p-ver-max", "VER-MAX", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    conn.execute(
        "UPDATE products SET version = ?1 WHERE id = 'p-ver-max'",
        rusqlite::params![i64::MAX],
    )
    .unwrap();
    let err = repo
        .get_product("p-ver-max")
        .expect_err("a stored version at i64::MAX must refuse, not read back");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "version"),
        "refusal must be a typed Validation naming version, got: {err:?}"
    );

    conn.execute(
        "UPDATE products SET version = ?1 WHERE id = 'p-ver-max'",
        rusqlite::params![i64::MAX - 1],
    )
    .unwrap();
    let p = repo
        .get_product("p-ver-max")
        .unwrap()
        .expect("version i64::MAX - 1 must still read back");
    assert_eq!(p.version, i64::MAX - 1);
}

/// A stored negative `price_minor` must refuse, not read back as a
/// negative shelf price. The column carries
/// `CHECK (price_minor >= 0)`, but so do the boolean flags this
/// mapper already guards (`track_serial` / `is_active`
/// `IN (0, 1)`), and a restored or imported database whose
/// `products` table was rebuilt without the CHECK can still
/// carry the row. Every twin already refuses this shape: the
/// DTO mapper in this crate refuses a negative price by field
/// name, and this mapper refuses a negative `cost_minor` the
/// same way. Forwarding it hands the caller a sellable product
/// priced below zero. Zero (free item) stays legitimate.
#[test]
fn get_product_refuses_a_negative_stored_price() {
    let conn = fresh();
    seed_product(&conn, "p-neg-price", "NEG-PRICE-1", "Widget", 1500, "USD");
    // Forging the corrupt row is the point: the CHECK would refuse
    // it at write time, which is not the read path under test.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE products SET price_minor = -1 WHERE id = 'p-neg-price'",
        [],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);

    let err = repo
        .get_product("p-neg-price")
        .expect_err("a negative stored price must refuse, not read back");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "price_minor"),
        "the refusal must be a typed Validation naming price_minor, got: {err:?}"
    );

    conn.execute(
        "UPDATE products SET price_minor = 0 WHERE id = 'p-neg-price'",
        [],
    )
    .unwrap();
    let p = repo
        .get_product("p-neg-price")
        .unwrap()
        .expect("zero price must still read back");
    assert_eq!(p.price.minor_units, 0);
}

/// Identity-uniqueness invariant: `get_product` must never pick one
/// of two rows sharing an id. The schema mints `id` as the primary
/// key, but a restored/imported table rebuilt without constraints
/// (the `CREATE TABLE AS SELECT` shape the is_active test above
/// simulates) carries neither the PK nor the SKU unique index, so
/// two rows can share one id with different prices. The mapper took
/// `rows.into_iter().next()` over an unordered SELECT, silently
/// returning whichever price SQLite scanned first — an ambiguous
/// sellable price with no signal. Refuse with a typed Validation
/// naming the id field; a single row in the same rebuilt table and
/// a distinct neighbouring id keep resolving.
#[test]
fn get_product_refuses_two_rows_sharing_one_id() {
    let conn = fresh();
    seed_product(&conn, "p-dup", "SKU-DUP", "Widget", 1500, "USD");
    seed_product(&conn, "p-other", "SKU-OTHER", "Gadget", 700, "USD");
    conn.execute_batch(
        "ALTER TABLE products RENAME TO products_full;
         CREATE TABLE products AS SELECT * FROM products_full;",
    )
    .expect("rebuild products without constraints");
    let repo = InventoryRepository::new(&conn);

    // Sanity: the rebuilt table with one row still resolves, so the
    // refusal below is about duplication, not the rebuild shape.
    assert_eq!(
        repo.get_product("p-dup")
            .unwrap()
            .unwrap()
            .price
            .minor_units,
        1500
    );

    // A second row claiming the same id at a different price:
    // copy the stored row (every column populated) and reprice the
    // copy, so the only incoherence is the shared identity.
    conn.execute_batch(
        "INSERT INTO products SELECT * FROM products WHERE id = 'p-dup';
         UPDATE products SET sku = 'SKU-DUP-2', price_minor = 999
          WHERE rowid = (SELECT MAX(rowid) FROM products);",
    )
    .unwrap();
    let err = repo
        .get_product("p-dup")
        .expect_err("two rows sharing one id must refuse, not pick a price");
    assert!(
        matches!(err, InventoryError::Validation { field: "id", .. }),
        "the refusal must be a typed Validation naming the id field, got: {err:?}"
    );

    // A distinct neighbouring id is unaffected by the duplicate.
    assert_eq!(
        repo.get_product("p-other")
            .unwrap()
            .unwrap()
            .price
            .minor_units,
        700
    );
}

/// Money-ceiling twin of the negative-price refusal above: every
/// product write door (create, update, snapshot sync-apply) refuses
/// a price above `MAX_MINOR_UNITS` because a crafted catalog price
/// at i64::MAX poisons every later qty multiplication and report
/// (MONEY-BOUNDS / MONEY-AMOUNT-CEILING-01), but the column CHECK
/// is only `price_minor >= 0`, so a restored/imported row can still
/// carry an over-ceiling price. This mapper sign-checked only and
/// forwarded it as a sellable product. The ceiling boundary itself
/// stays legitimate.
#[test]
fn get_product_refuses_an_over_ceiling_stored_price() {
    let conn = fresh();
    seed_product(&conn, "p-big-price", "BIG-PRICE-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET price_minor = ?1 WHERE id = 'p-big-price'",
        rusqlite::params![foundation::money::MAX_MINOR_UNITS + 1],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);

    let err = repo
        .get_product("p-big-price")
        .expect_err("an over-ceiling stored price must refuse, not read back");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "price_minor"),
        "the refusal must be a typed Validation naming price_minor, got: {err:?}"
    );

    conn.execute(
        "UPDATE products SET price_minor = ?1 WHERE id = 'p-big-price'",
        rusqlite::params![foundation::money::MAX_MINOR_UNITS],
    )
    .unwrap();
    let p = repo
        .get_product("p-big-price")
        .unwrap()
        .expect("the ceiling boundary price must still read back");
    assert_eq!(p.price.minor_units, foundation::money::MAX_MINOR_UNITS);
}

/// Money-ceiling twin of the negative-cost refusal above: price
/// carries both a sign guard and a `MAX_MINOR_UNITS` ceiling on
/// this mapper, but cost was sign-checked only. `cost_minor` has
/// no schema CHECK and no write door applies the ceiling to it,
/// so a crafted/restored row (or a cost typed past the ceiling
/// through a write door) at i64::MAX reads back as a legitimate
/// product; checkout then freezes that cost into
/// `sale_lines.cost_minor`, where COGS/margin `SUM(cost * qty)`
/// overflows. Refuse by field name; the ceiling boundary itself
/// stays legitimate.
#[test]
fn get_product_refuses_an_over_ceiling_stored_cost() {
    let conn = fresh();
    seed_product(&conn, "p-big-cost", "BIG-COST-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET cost_minor = ?1 WHERE id = 'p-big-cost'",
        rusqlite::params![foundation::money::MAX_MINOR_UNITS + 1],
    )
    .unwrap();
    let repo = InventoryRepository::new(&conn);

    let err = repo
        .get_product("p-big-cost")
        .expect_err("an over-ceiling stored cost must refuse, not read back");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "cost_minor"),
        "the refusal must be a typed Validation naming cost_minor, got: {err:?}"
    );

    conn.execute(
        "UPDATE products SET cost_minor = ?1 WHERE id = 'p-big-cost'",
        rusqlite::params![foundation::money::MAX_MINOR_UNITS],
    )
    .unwrap();
    let p = repo
        .get_product("p-big-cost")
        .unwrap()
        .expect("the ceiling boundary cost must still read back");
    assert_eq!(p.cost_minor, foundation::money::MAX_MINOR_UNITS);
}

/// Stored-name twin of the price/cost refusals above: every
/// producer door (create, update, snapshot sync-apply, PG create)
/// refuses a blank product name and caps it at 255 chars, but
/// `products.name` is unconstrained TEXT with no CHECK, so a
/// restored/imported row can still carry either shape. Forwarding
/// a blank name hands the operator a sellable but unidentifiable
/// tile/receipt line (the wrong item, price, and stock can be
/// rung up under it); forwarding an overlong name breaks the
/// receipt/grid layout every producer already bounds. Refuse by
/// field name; the 255-char boundary (counted in chars, not
/// bytes, like the write doors) stays legitimate.
#[test]
fn get_product_refuses_a_blank_or_overlong_stored_name() {
    let conn = fresh();
    seed_product(&conn, "p-name", "NAME-1", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    for bad in ["", "   ", "\t"] {
        conn.execute(
            "UPDATE products SET name = ?1 WHERE id = 'p-name'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo
            .get_product("p-name")
            .expect_err("a blank stored name must refuse, not read back");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "name"),
            "the refusal must be a typed Validation naming name, got: {err:?}"
        );
    }

    let overlong = "\u{00E9}".repeat(256);
    conn.execute(
        "UPDATE products SET name = ?1 WHERE id = 'p-name'",
        rusqlite::params![overlong],
    )
    .unwrap();
    let err = repo
        .get_product("p-name")
        .expect_err("an overlong stored name must refuse, not read back");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "name"),
        "the refusal must be a typed Validation naming name, got: {err:?}"
    );

    let at_limit = "\u{00E9}".repeat(255);
    conn.execute(
        "UPDATE products SET name = ?1 WHERE id = 'p-name'",
        rusqlite::params![at_limit],
    )
    .unwrap();
    let p = repo
        .get_product("p-name")
        .unwrap()
        .expect("a 255-char name must still read back");
    assert_eq!(p.name.chars().count(), 255);
}

/// Stored-SKU twin of the stored-name refusal above: every
/// producer door caps the SKU at 50 chars (core create, PG
/// create, snapshot sync-apply in both engines), but
/// `products.sku` is unconstrained TEXT with no CHECK and the
/// `Sku` newtype carries no length cap, so a restored/imported
/// row can still carry a longer identity. Forwarding it hands
/// back a sellable product whose sales and stock deductions
/// can never propagate: the snapshot door on every other
/// terminal refuses the same SKU, so money and stock diverge
/// between terminals. Refuse by field name; the 50-char
/// boundary (counted in chars, not bytes, like the write
/// doors) stays legitimate.
#[test]
fn get_product_refuses_an_overlong_stored_sku() {
    let conn = fresh();
    seed_product(&conn, "p-sku", "SKU-1", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    let overlong = "\u{00E9}".repeat(51);
    conn.execute(
        "UPDATE products SET sku = ?1 WHERE id = 'p-sku'",
        rusqlite::params![overlong],
    )
    .unwrap();
    let err = repo
        .get_product("p-sku")
        .expect_err("an overlong stored SKU must refuse, not read back");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "sku"),
        "the refusal must be a typed Validation naming sku, got: {err:?}"
    );

    let at_limit = "\u{00E9}".repeat(50);
    conn.execute(
        "UPDATE products SET sku = ?1 WHERE id = 'p-sku'",
        rusqlite::params![at_limit],
    )
    .unwrap();
    let p = repo
        .get_product("p-sku")
        .unwrap()
        .expect("a 50-char SKU must still read back");
    assert_eq!(p.sku.as_str().chars().count(), 50);
}

/// Stored `image_hash` outside the Hash16 grammar must refuse at
/// this door too: the DTO door already refuses slot hashes
/// outside the 16-lowercase-hex grammar because consumers
/// interpolate the hash into `{hash}.webp` filesystem paths and
/// image URLs, and the only writer parses every hash through
/// `Hash16` before mirroring it into `products.image_hash`.
/// This repository door forwarded the raw column, so a
/// restored/imported row carrying a traversal-shaped,
/// uppercase, truncated, or blank hash handed the caller a
/// product whose image path escapes the image cache. Refuse by
/// field name without echoing the stored value; a valid hash
/// and an absent (NULL) hash stay legitimate.
#[test]
fn get_product_refuses_a_stored_image_hash_outside_the_hash16_grammar() {
    let conn = fresh();
    seed_product(&conn, "p-hash", "SKU-HASH", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    for bad in [
        "../../secret",
        "0123456789ABCDEF",
        "deadbeef",
        "0123456789abcdef0",
        "",
    ] {
        conn.execute(
            "UPDATE products SET image_hash = ?1 WHERE id = 'p-hash'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo
            .get_product("p-hash")
            .expect_err("a stored image_hash outside the Hash16 grammar must refuse");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "image_hash"),
            "the refusal must be a typed Validation naming image_hash, got: {err:?}"
        );
        assert!(
            !format!("{err:?}").contains("secret"),
            "the refusal must not echo the stored hash, got: {err:?}"
        );
    }

    conn.execute(
        "UPDATE products SET image_hash = '0123456789abcdef' WHERE id = 'p-hash'",
        [],
    )
    .unwrap();
    let p = repo
        .get_product("p-hash")
        .unwrap()
        .expect("a valid Hash16 image_hash must still read back");
    assert_eq!(p.image_hash.as_deref(), Some("0123456789abcdef"));

    conn.execute(
        "UPDATE products SET image_hash = NULL WHERE id = 'p-hash'",
        [],
    )
    .unwrap();
    let p = repo
        .get_product("p-hash")
        .unwrap()
        .expect("an absent image_hash must still read back");
    assert_eq!(p.image_hash, None);
}

/// Stored reference identities (`category_id`,
/// `default_supplier_id`) are matched exactly downstream: the
/// category join and category-tax resolver key on `category_id`
/// verbatim (a miss silently falls through to the default tax
/// rate and drops KDS category routing), and supplier lookup keys
/// on `default_supplier_id` verbatim. Both columns are FKs, so a
/// blank, padded, control-bearing, or invisible-only spelling
/// can only arrive via a restored/imported row written with FKs
/// off — but this door
/// forwarded it as a sellable product whose category tax and
/// supplier silently resolve to nothing. Refuse by field name
/// without echoing the stored value; absent (NULL) and canonical
/// references (including a legacy interior-space spelling) stay
/// legitimate.
#[test]
fn get_product_refuses_noncanonical_stored_reference_ids() {
    let conn = fresh();
    seed_product(&conn, "p-ref", "REF-1", "Widget", 1500, "USD");
    // Forging the corrupt row is the point: the FKs would refuse
    // these spellings at write time, which is not the read path
    // under test.
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    let repo = InventoryRepository::new(&conn);

    for field in ["category_id", "default_supplier_id"] {
        for bad in [
            "",
            "   ",
            " ref-9 ",
            "ref\u{7}9",
            "\u{200b}",
            "\u{feff}\u{00ad}",
        ] {
            conn.execute(
                &format!("UPDATE products SET {field} = ?1 WHERE id = 'p-ref'"),
                rusqlite::params![bad],
            )
            .unwrap();
            let err = repo
                .get_product("p-ref")
                .expect_err("a noncanonical stored reference id must refuse");
            assert!(
                matches!(&err, InventoryError::Validation { field: f, .. } if *f == field),
                "{field}={bad:?}: refusal must be a typed Validation naming {field}, got: {err:?}"
            );
            assert!(
                !format!("{err:?}").contains('\u{7}'),
                "the refusal must not echo the stored value, got: {err:?}"
            );
        }
        conn.execute(
            &format!("UPDATE products SET {field} = NULL WHERE id = 'p-ref'"),
            [],
        )
        .unwrap();
    }

    // Canonical and legacy interior-space references read back
    // verbatim; absent references stay absent.
    conn.execute(
        "UPDATE products SET category_id = 'cat 9', default_supplier_id = 'sup-9' WHERE id = 'p-ref'",
        [],
    )
    .unwrap();
    let p = repo
        .get_product("p-ref")
        .unwrap()
        .expect("canonical reference ids must still read back");
    assert_eq!(p.category_id.as_deref(), Some("cat 9"));
    assert_eq!(p.default_supplier_id.as_deref(), Some("sup-9"));

    // A visible character alongside format characters is a real,
    // byte-exact reference and still reads back verbatim.
    conn.execute(
        "UPDATE products SET category_id = ?1, default_supplier_id = ?2 WHERE id = 'p-ref'",
        rusqlite::params!["cat\u{200b}9", "sup\u{2060}9"],
    )
    .unwrap();
    let p = repo
        .get_product("p-ref")
        .unwrap()
        .expect("visible-plus-format reference ids must still read back");
    assert_eq!(p.category_id.as_deref(), Some("cat\u{200b}9"));
    assert_eq!(p.default_supplier_id.as_deref(), Some("sup\u{2060}9"));

    conn.execute(
        "UPDATE products SET category_id = NULL, default_supplier_id = NULL WHERE id = 'p-ref'",
        [],
    )
    .unwrap();
    let p = repo
        .get_product("p-ref")
        .unwrap()
        .expect("absent reference ids must still read back");
    assert_eq!(p.category_id, None);
    assert_eq!(p.default_supplier_id, None);
}

/// Control-bearing stored name: the name is printed verbatim on
/// receipts and the POS grid, so an ESC byte in it is a printer
/// command (ESC p kicks the cash drawer) and a newline forges an
/// extra receipt line. Every producer door trims the name and no
/// legitimate catalog name carries a control character, but
/// `products.name` is unconstrained TEXT, so a restored/imported
/// row can. Refuse by field name without echoing the value; a
/// non-ASCII name with interior plain space stays legitimate.
#[test]
fn get_product_refuses_a_control_bearing_stored_name() {
    let conn = fresh();
    seed_product(&conn, "p-ctl-name", "CTL-NAME-1", "Widget", 1500, "USD");
    let repo = InventoryRepository::new(&conn);

    for bad in ["Wid\u{1b}get", "Wid\nget", "Wid\u{7}get", "Wid\tget"] {
        conn.execute(
            "UPDATE products SET name = ?1 WHERE id = 'p-ctl-name'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo
            .get_product("p-ctl-name")
            .expect_err("a control-bearing stored name must refuse, not read back");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "name"),
            "name={bad:?}: refusal must name name, got: {err:?}"
        );
        assert!(
            !format!("{err:?}").contains('\u{1b}'),
            "the refusal must not echo the stored value, got: {err:?}"
        );
    }

    conn.execute(
        "UPDATE products SET name = ?1 WHERE id = 'p-ctl-name'",
        rusqlite::params!["Caff\u{00E9} Latte"],
    )
    .unwrap();
    let p = repo
        .get_product("p-ctl-name")
        .unwrap()
        .expect("a non-ASCII name with interior space must still read back");
    assert_eq!(p.name, "Caff\u{00E9} Latte");
}

/// The exact-id match must not depend on the column collation a
/// rebuilt/restored table happens to declare, the twin of the CRM
/// customer lookup pin: under `COLLATE NOCASE` a case-variant
/// spelling would otherwise resolve the row, price included, and
/// under `COLLATE RTRIM` a canonical query would resolve a stored
/// padded id — both spellings the exact-id guard above says name
/// nothing. The exact spelling still resolves on the same rebuilt
/// schema, so the refusal is the spelling, not the schema.
#[test]
fn get_product_exact_match_ignores_column_collation() {
    for (collation, stored_id, variant_id) in
        [("NOCASE", "p-case", "P-CASE"), ("RTRIM", "p-pad ", "p-pad")]
    {
        let conn = fresh();
        conn.execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE products;
             CREATE TABLE products (
                 id TEXT PRIMARY KEY COLLATE {collation}, sku TEXT NOT NULL,
                 name TEXT NOT NULL, price_minor INTEGER NOT NULL,
                 currency TEXT NOT NULL, category_id TEXT, barcode TEXT,
                 created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                 price_updated_at TEXT NOT NULL DEFAULT '2025-01-01T00:00:00.000Z',
                 track_serial INTEGER NOT NULL DEFAULT 0, product_type TEXT,
                 version INTEGER NOT NULL DEFAULT 1,
                 cost_minor INTEGER NOT NULL DEFAULT 0,
                 brand TEXT, rack_location TEXT, notes TEXT, unit TEXT,
                 is_active INTEGER NOT NULL DEFAULT 1,
                 default_supplier_id TEXT,
                 popularity_score REAL NOT NULL DEFAULT 0, image_hash TEXT
             );"
        ))
        .unwrap();
        seed_product(&conn, stored_id, "COL-SKU", "Widget", 1500, "USD");
        let repo = InventoryRepository::new(&conn);

        assert!(
            repo.get_product(variant_id).unwrap().is_none(),
            "variant id {variant_id:?} must resolve nothing under COLLATE {collation}"
        );
        if collation == "NOCASE" {
            let exact = repo.get_product(stored_id).unwrap().unwrap();
            assert_eq!(exact.id, stored_id);
            assert_eq!(exact.price.minor_units, 1500);
        }
    }
}

/// Invisible-only identity guard, twin of the DTO mapper and the
/// CRM/terminal/loyalty doors: format characters (zero-width
/// space, BOM, soft hyphen, word joiner) are neither whitespace
/// nor controls in Rust, so the trim/control id check and the
/// `Sku`/`Barcode` constructors all pass a spelling built only
/// from them. An invisible-only lookup id must refuse rather
/// than resolve (or report absent for) a blank-rendering
/// identity, and a stored invisible-only SKU/barcode must refuse
/// rather than read back as a sellable product whose stock/tax
/// identity renders blank and visually duplicates every other
/// invisible-only spelling. A visible character alongside
/// format characters stays a real, byte-exact identity.
#[test]
fn get_product_refuses_invisible_only_id_sku_and_barcode() {
    let conn = fresh();
    let repo = InventoryRepository::new(&conn);

    for bad in ["\u{200b}", "\u{feff}", "\u{00ad}\u{2060}"] {
        let err = repo
            .get_product(bad)
            .expect_err("an invisible-only lookup id must refuse, not read as absent");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "id"),
            "id={bad:?}: refusal must name id, got: {err:?}"
        );
    }

    seed_product(&conn, "p-inv-sku", "\u{200b}", "Widget", 1500, "USD");
    let err = repo
        .get_product("p-inv-sku")
        .expect_err("a stored invisible-only SKU must refuse");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "sku"),
        "refusal must name sku, got: {err:?}"
    );

    seed_product(&conn, "p-inv-bc", "INV-BC-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET barcode = ?1 WHERE id = 'p-inv-bc'",
        rusqlite::params!["\u{feff}"],
    )
    .unwrap();
    let err = repo
        .get_product("p-inv-bc")
        .expect_err("a stored invisible-only barcode must refuse, not read as absent");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "barcode"),
        "refusal must name barcode, got: {err:?}"
    );

    // A visible character alongside format characters is a real,
    // byte-exact identity and resolves verbatim.
    seed_product(
        &conn,
        "p\u{200b}vis",
        "VIS\u{200b}-1",
        "Widget",
        1500,
        "USD",
    );
    let p = repo
        .get_product("p\u{200b}vis")
        .unwrap()
        .expect("an id with a visible character must still resolve");
    assert_eq!(p.sku.as_str(), "VIS\u{200b}-1");
}

/// Invisible-only stored-name guard, twin of the DTO mapper:
/// format characters are neither whitespace nor controls in
/// Rust, so the trim-empty and control name checks pass a stored
/// name built only from them. Forwarding it hands back a sellable
/// product whose tile/receipt line renders blank -- the wrong
/// item, price, and stock can be rung up under it. A visible
/// character alongside format characters stays legitimate.
#[test]
fn get_product_refuses_invisible_only_stored_name() {
    let conn = fresh();
    let repo = InventoryRepository::new(&conn);

    seed_product(
        &conn,
        "p-inv-name",
        "INV-NAME-1",
        "\u{200b}\u{feff}",
        1500,
        "USD",
    );
    let err = repo
        .get_product("p-inv-name")
        .expect_err("a stored invisible-only name must refuse");
    assert!(
        matches!(&err, InventoryError::Validation { field, .. } if *field == "name"),
        "refusal must name name, got: {err:?}"
    );

    seed_product(
        &conn,
        "p-vis-name",
        "VIS-NAME-1",
        "Wid\u{200b}get",
        1500,
        "USD",
    );
    let p = repo
        .get_product("p-vis-name")
        .unwrap()
        .expect("a name with a visible character must still resolve");
    assert_eq!(p.name, "Wid\u{200b}get");
}

/// Control-bearing display fields laundered through the repository
/// door, twin of the DTO guard: `brand`, `rack_location`, and
/// `unit` are single-line display text stored in unconstrained
/// TEXT columns. A restored/imported row (or a sync-pulled payload
/// written verbatim) can carry an ESC or newline no single-line UI
/// input mints, and forwarding it hands the caller a sellable
/// product whose grid/rack/unit display is forged. Refuse by
/// field name without echoing the stored value; `notes` is free
/// text where newlines stay legitimate.
#[test]
fn get_product_refuses_control_bearing_stored_brand_rack_location_and_unit() {
    let conn = fresh();
    let repo = InventoryRepository::new(&conn);

    for (field, bad) in [
        ("brand", "Acme\u{1b}p"),
        ("brand", "Acme\nForged"),
        ("rack_location", "A-01\u{1b}p"),
        ("rack_location", "A-01\nForged"),
        ("unit", "pcs\u{7}"),
        ("unit", "kg\nForged"),
    ] {
        let id = format!("p-ctl-{field}-{}", bad.len());
        seed_product(
            &conn,
            &id,
            &format!("CTL-{field}-{}", bad.len()),
            "Widget",
            1500,
            "USD",
        );
        conn.execute(
            &format!("UPDATE products SET {field} = ?1 WHERE id = ?2"),
            rusqlite::params![bad, id],
        )
        .unwrap();
        let err = repo
            .get_product(&id)
            .expect_err("a stored control-bearing display field must refuse");
        assert!(
            matches!(&err, InventoryError::Validation { field: f, .. } if *f == field),
            "{field}={bad:?}: refusal must name {field}, got: {err:?}"
        );
    }

    seed_product(&conn, "p-display-ok", "DISPLAY-OK-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET brand = 'Café', rack_location = 'A-01-03', unit = 'kg', notes = ?1 WHERE id = 'p-display-ok'",
        rusqlite::params!["line one\nline two"],
    )
    .unwrap();
    let p = repo
        .get_product("p-display-ok")
        .unwrap()
        .expect("ordinary display fields and multiline notes must still resolve");
    assert_eq!(p.brand.as_deref(), Some("Café"));
    assert_eq!(p.rack_location.as_deref(), Some("A-01-03"));
    assert_eq!(p.unit.as_deref(), Some("kg"));
    assert_eq!(p.notes.as_deref(), Some("line one\nline two"));
}

/// Stored product stamps forwarded verbatim: `created_at`,
/// `updated_at`, and `price_updated_at` are TEXT with no CHECK, so a
/// restored/imported row can carry a garbled or control-bearing
/// spelling no producer door mints (every writer stamps UTC
/// millisecond RFC 3339, and the sync snapshot door bounds and
/// canonicalises). Forwarding it hands back a sellable product
/// whose stamps sort lexicographically among real instants, parse
/// as NaN in date consumers (the stale-price warning reads
/// `price_updated_at`), and can forge log lines. Refuse by field
/// name without echoing the stored value; an offset spelling of a
/// real instant canonicalises to the UTC-millisecond form, and
/// the legacy blank `price_updated_at` stays absent.
#[test]
fn get_product_refuses_garbled_stored_stamps_and_canonicalises_offsets() {
    let conn = fresh();
    let repo = InventoryRepository::new(&conn);

    for (field, bad) in [
        ("created_at", "not-a-timestamp"),
        ("created_at", "2025-01-01 00:00:00"),
        ("updated_at", "2025-13-01T00:00:00.000Z"),
        ("price_updated_at", "garbage\u{1b}p"),
        ("price_updated_at", "2016-12-31T23:59:60Z"),
        ("created_at", "9999-12-31T23:00:00-02:00"),
    ] {
        let id = format!("p-stamp-{field}-{}", bad.len());
        seed_product(
            &conn,
            &id,
            &format!("STAMP-{field}-{}", bad.len()),
            "Widget",
            1500,
            "USD",
        );
        conn.execute(
            &format!("UPDATE products SET {field} = ?1 WHERE id = ?2"),
            rusqlite::params![bad, id],
        )
        .unwrap();
        let err = repo
            .get_product(&id)
            .expect_err("a garbled stored stamp must refuse");
        assert!(
            matches!(&err, InventoryError::Validation { field: f, message } if *f == field && !message.contains(bad)),
            "{field}={bad:?}: refusal must name {field} without echoing it, got: {err:?}"
        );
    }

    seed_product(&conn, "p-stamp-ok", "STAMP-OK-1", "Widget", 1500, "USD");
    conn.execute(
        "UPDATE products SET created_at = '2025-01-01T07:00:00+07:00',
             updated_at = '2025-01-02T03:04:05Z', price_updated_at = ''
         WHERE id = 'p-stamp-ok'",
        [],
    )
    .unwrap();
    let p = repo
        .get_product("p-stamp-ok")
        .unwrap()
        .expect("offset and second-precision stamps are real instants");
    assert_eq!(p.created_at, "2025-01-01T00:00:00.000Z");
    assert_eq!(p.updated_at, "2025-01-02T03:04:05.000Z");
    assert_eq!(p.price_updated_at, "");
}

/// Type-variant twin of the duplicate-id refusal above: the
/// duplicate check only sees rows the text equality returns, so a
/// second row claiming the same id under another SQLite storage
/// type — a BLOB carrying the id bytes, or an integer/real whose
/// cast spelling is the id — sat beside the text row unseen in a
/// restored/imported table rebuilt without column affinity, and
/// the lookup presented the text row's price while its twin
/// claimed the same identity at a different price (the terminal
/// and CRM exact-id doors already refuse this shape). Refuse as
/// ambiguous identity; a type-variant row with no text twin still
/// resolves for no spelling, and a singly-claimed product on the
/// same rebuilt schema still resolves.
#[test]
fn get_product_refuses_type_variant_id_rows() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE products;
         CREATE TABLE products (
             id, sku TEXT NOT NULL,
             name TEXT NOT NULL, price_minor INTEGER NOT NULL,
             currency TEXT NOT NULL, category_id TEXT, barcode TEXT,
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             price_updated_at TEXT NOT NULL DEFAULT '2025-01-01T00:00:00.000Z',
             track_serial INTEGER NOT NULL DEFAULT 0, product_type TEXT,
             version INTEGER NOT NULL DEFAULT 1,
             cost_minor INTEGER NOT NULL DEFAULT 0,
             brand TEXT, rack_location TEXT, notes TEXT, unit TEXT,
             is_active INTEGER NOT NULL DEFAULT 1,
             default_supplier_id TEXT,
             popularity_score REAL NOT NULL DEFAULT 0, image_hash TEXT
         );",
    )
    .unwrap();
    // `id_literal` is a SQL literal fragment so each twin is stored
    // under its own storage type; every other column is identical
    // except the SKU and the price the twin would sell at.
    let insert = |id_literal: &str, sku: &str, price: i64| {
        conn.execute_batch(&format!(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at)
             VALUES ({id_literal}, '{sku}', 'Widget', {price}, 'USD', 'retail',
                     '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
        ))
        .unwrap();
    };
    insert("'p-blob'", "BLOB-LIVE", 1500);
    insert("x'702d626c6f62'", "BLOB-TWIN", 9999);
    insert("'12345'", "NUM-LIVE", 1500);
    insert("12345", "NUM-TWIN", 9999);
    insert("'678.0'", "REAL-LIVE", 1500);
    insert("678.0", "REAL-TWIN", 9999);
    insert("'p-single'", "SINGLE-1", 700);
    insert("x'702d6465636f79'", "DECOY-BLOB", 9999);
    insert("99999", "DECOY-NUM", 9999);
    insert("555.0", "DECOY-REAL", 9999);

    // Setup proof, so the test cannot pass vacuously: the twins
    // really are stored under other types, and plain text equality
    // really does return only the text row for each claimed id.
    for (sku, stored_type) in [
        ("BLOB-TWIN", "blob"),
        ("NUM-TWIN", "integer"),
        ("REAL-TWIN", "real"),
    ] {
        let got: String = conn
            .query_row(
                "SELECT typeof(id) FROM products WHERE sku = ?1",
                rusqlite::params![sku],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(got, stored_type, "{sku} must be stored as {stored_type}");
    }
    for id in ["p-blob", "12345", "678.0"] {
        let text_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM products WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(text_rows, 1, "text equality must miss the {id} twin");
    }

    let repo = InventoryRepository::new(&conn);
    for id in ["p-blob", "12345", "678.0"] {
        let err = repo
            .get_product(id)
            .expect_err("a type-variant second id row must refuse, not pick a price");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "id"),
            "{id}: the refusal must be a typed Validation naming id, got: {err:?}"
        );
    }

    let single = repo.get_product("p-single").unwrap().unwrap();
    assert_eq!(single.price.minor_units, 700);
    for spelling in ["p-decoy", "99999", "555.0"] {
        assert!(
            repo.get_product(spelling).unwrap().is_none(),
            "a lone type-variant id must resolve for no spelling: {spelling}"
        );
    }
}

/// Barcode-claimant twin of the duplicate-id refusal above:
/// `uq_products_barcode` makes the barcode a global scanner
/// identity, and the catalog batch door
/// (`map_products_to_dtos`) already refuses two entries sharing
/// one barcode, but this single-product door forwarded its row
/// even when a second row claimed the same barcode at a
/// different price. A restored/imported table rebuilt without
/// the unique index can carry that pair; the scanner lookup
/// (`query_row` on `barcode = ?`) then resolves whichever row
/// it scans first, so the charged price and the stock deducted
/// can differ from the product this door presented. A padded
/// twin spelling collides the same way once this mapper trims
/// it through `Barcode::new`. Refuse by field name; a distinct
/// neighbouring barcode and absent barcodes (which many
/// products legitimately share) keep resolving.
#[test]
fn get_product_refuses_a_barcode_claimed_by_another_row() {
    let conn = fresh();
    seed_product(&conn, "p-bar", "SKU-BAR-1", "Widget", 1500, "USD");
    seed_product(&conn, "p-bar-twin", "SKU-BAR-2", "Widget Twin", 9999, "USD");
    seed_product(&conn, "p-bar-neighbour", "SKU-BAR-3", "Gadget", 700, "USD");
    seed_product(&conn, "p-no-bar", "SKU-NO-BAR", "Plain", 300, "USD");
    seed_product(&conn, "p-no-bar-2", "SKU-NO-BAR-2", "Plain Two", 400, "USD");
    conn.execute_batch(
        "UPDATE products SET barcode = 'BAR-1' WHERE id = 'p-bar';
         UPDATE products SET barcode = 'BAR-2' WHERE id = 'p-bar-twin';
         UPDATE products SET barcode = 'BAR-3' WHERE id = 'p-bar-neighbour';
         ALTER TABLE products RENAME TO products_full;
         CREATE TABLE products AS SELECT * FROM products_full;",
    )
    .expect("rebuild products without the barcode unique index");
    let repo = InventoryRepository::new(&conn);

    // Sanity: singly-claimed and absent barcodes resolve in the
    // rebuilt table, so the refusal below is about the second
    // claimant, not the rebuild shape.
    assert_eq!(
        repo.get_product("p-bar")
            .unwrap()
            .unwrap()
            .price
            .minor_units,
        1500
    );
    assert!(repo.get_product("p-no-bar").unwrap().is_some());
    assert!(repo.get_product("p-no-bar-2").unwrap().is_some());

    for twin_barcode in ["BAR-1", " BAR-1 "] {
        conn.execute(
            "UPDATE products SET barcode = ?1 WHERE id = 'p-bar-twin'",
            rusqlite::params![twin_barcode],
        )
        .unwrap();
        let err = repo
            .get_product("p-bar")
            .expect_err("a barcode claimed by another row must refuse, not pick a price");
        assert!(
            matches!(&err, InventoryError::Validation { field, .. } if *field == "barcode"),
            "twin barcode {twin_barcode:?}: the refusal must be a typed Validation naming barcode, got: {err:?}"
        );
    }

    // A distinct neighbouring barcode is unaffected.
    assert_eq!(
        repo.get_product("p-bar-neighbour")
            .unwrap()
            .unwrap()
            .price
            .minor_units,
        700
    );
}
