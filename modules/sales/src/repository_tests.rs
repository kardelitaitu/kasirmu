//! Sibling unit tests for `repository.rs` (AGENTS.md: no tests in production files).

use super::*;

use foundation::{Cart, CartLine, Sku};
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn sample_sale() -> Sale {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("COFFEE"),
        2,
        Money {
            minor_units: 350,
            currency: usd(),
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("CAKE"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    let mut sale = Sale::from_cart_with_user(&cart, Some("u-42".to_string())).unwrap();
    // `from_cart_with_user` leaves the header money zero for the
    // settlement doors to stamp; a sale this repository will persist
    // carries the coherent header its lines prove (700 + 500, no tax).
    sale.subtotal.minor_units = 1_200;
    sale
}

/// Seed one `sales` row through raw SQL with a status spelling the enum cannot
/// parse.
///
/// The spelling is `'refunded'`, not an arbitrary string: the schema's own CHECK
/// constraint (`crates/kasirmu-core/migrations/20260813_init.sql:604-605`)
/// permits `'active' | 'pending' | 'completed' | 'voided' | 'refunded'`, while
/// `SaleStatus` declares four variants and `from_stored_str` therefore returns
/// `None` for the fifth. Seeding `'garbage'` fails at the CHECK and cannot reach
/// the door at all.
fn seed_sale_with_raw_status(conn: &Connection, raw_status: &str) {
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, status, total_minor, line_count, currency, payment_method, \
         tendered_minor, user_id, created_at, updated_at, discount_percent, discount_label, \
         subtotal_minor, tax_total_minor) VALUES \
         ('corrupt-status', '{raw_status}', 700, 2, 'USD', 'cash', NULL, 'u-42', \
         '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 0, NULL, 700, 0);"
    ))
    .expect("raw seed must succeed");
}

#[test]
fn get_sale_missing_returns_none() {
    let conn = fresh();
    let repo = SalesRepository::new(&conn);
    assert!(repo.get_sale("does-not-exist").unwrap().is_none());
}

#[test]
fn create_sale_then_get_roundtrip() {
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.payment_method = Some("cash".to_string());
    sale.tendered_minor = Some(1500);

    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let repo = SalesRepository::new(&conn);
    let fetched = repo.get_sale(&sale.id).unwrap().expect("sale must exist");

    assert_eq!(fetched.id, sale.id);
    assert_eq!(fetched.status, sale.status);
    assert_eq!(fetched.total, sale.total);
    assert_eq!(fetched.currency, sale.currency);
    assert_eq!(fetched.line_count, 2);
    assert_eq!(fetched.payment_method.as_deref(), Some("cash"));
    assert_eq!(fetched.tendered_minor, Some(1500));
    assert_eq!(fetched.user_id.as_deref(), Some("u-42"));
    assert_eq!(fetched.version, 1);
    assert_eq!(fetched.lines.len(), 2);
    assert_eq!(fetched.lines[0].sku, "COFFEE");
    assert_eq!(fetched.lines[0].qty, 2);
    assert_eq!(fetched.lines[0].line_position, 1);
    assert_eq!(fetched.lines[0].unit_price.minor_units, 350);
    assert_eq!(fetched.lines[0].line_total.minor_units, 700);
    assert_eq!(fetched.lines[1].sku, "CAKE");
    assert_eq!(fetched.lines[1].line_position, 2);
    assert_eq!(fetched.lines[1].line_total.minor_units, 500);
}

#[test]
fn create_sale_persists_tax_and_breakdown_fields() {
    let mut conn = fresh();
    // tax_rate_id has a FK to tax_rates(id), so seed a matching row.
    conn.execute(
            "INSERT INTO tax_rates (id, name, rate_bps, is_default) VALUES ('rate-1', 'Sales Tax', 1000, 1)",
            [],
        )
        .unwrap();
    let mut sale = sample_sale();
    sale.lines[0].tax_amount = Money {
        minor_units: 35,
        currency: usd(),
    };
    sale.tax_total.minor_units = 35;
    sale.lines[0].tax_rate_id = Some("rate-1".to_string());
    sale.lines[0].tax_breakdown_json = Some(
        "[{\"rate_id\":\"rate-1\",\"rate_bps\":1000,\"is_inclusive\":false,\"tax_minor\":35}]"
            .to_string(),
    );
    sale.lines[0].serial_number = Some("SN-123".to_string());
    sale.lines[0].course = Some("main".to_string());
    sale.lines[0].modifiers_json = Some("[{\"name\":\"Temp\",\"choice\":\"Hot\"}]".to_string());

    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let repo = SalesRepository::new(&conn);
    let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(fetched.lines[0].tax_amount.minor_units, 35);
    assert_eq!(fetched.lines[0].tax_rate_id.as_deref(), Some("rate-1"));
    assert_eq!(
        fetched.lines[0].tax_breakdown_json.as_deref(),
        Some(
            "[{\"rate_id\":\"rate-1\",\"rate_bps\":1000,\"is_inclusive\":false,\"tax_minor\":35}]"
        )
    );
    assert_eq!(fetched.lines[0].serial_number.as_deref(), Some("SN-123"));
    assert_eq!(fetched.lines[0].course.as_deref(), Some("main"));
    assert_eq!(
        fetched.lines[0].modifiers_json.as_deref(),
        Some("[{\"name\":\"Temp\",\"choice\":\"Hot\"}]")
    );
}

#[test]
fn get_sale_orders_lines_by_position() {
    let mut conn = fresh();
    let mut sale = sample_sale();
    // Reverse positions in memory to prove the query orders on read.
    sale.lines.reverse();
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let repo = SalesRepository::new(&conn);
    let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(fetched.lines[0].sku, "COFFEE");
    assert_eq!(fetched.lines[0].line_position, 1);
    assert_eq!(fetched.lines[1].sku, "CAKE");
    assert_eq!(fetched.lines[1].line_position, 2);
}

#[test]
fn get_sale_rejects_invalid_currency() {
    let mut conn = fresh();
    let sale = sample_sale();
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    // Corrupt the currency code so parsing fails on read.
    conn.execute(
        "UPDATE sales SET currency = 'ZZ' WHERE id = ?1",
        params![sale.id],
    )
    .unwrap();

    let repo = SalesRepository::new(&conn);
    assert!(repo.get_sale(&sale.id).is_err());
}

#[test]
fn update_sale_status_changes_status_and_bumps_version() {
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.status = SaleStatus::Active;
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let repo = SalesRepository::new(&conn);
    repo.update_sale_status(&sale.id, SaleStatus::Voided)
        .unwrap();

    let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(fetched.status, SaleStatus::Voided);
    assert_eq!(fetched.version, 2);
}

// ── the silent zero-row write ─────────────────────────────────────────
//
// REJECTED-RED TRACE (SALES-VOID-01): the two tests below both fail before the fix.
// `update_sale_status_missing_id_is_noop` — the pin this one replaced — asserted
// the pre-fix defect as correct behaviour (`Ok(())` on an id no row matches),
// which is the same residue the core twin documents and repaired at
// `crates/kasirmu-core/src/db/sales_crud.rs:649-668`.

#[test]
fn update_sale_status_reports_not_found_for_a_missing_id() {
    let conn = fresh();
    let repo = SalesRepository::new(&conn);

    let err = repo
        .update_sale_status("missing", SaleStatus::Voided)
        .expect_err("an id no row matches must not answer Ok(())");

    assert!(
        matches!(err, SalesError::NotFound { ref id, .. } if id == "missing"),
        "expected NotFound for the missing sale, got {err:?}"
    );
}

/// A row whose stored status the reader cannot parse is refused, not blind-
/// overwritten.
///
/// The door now reads the column before it writes it (the CAS predicate needs
/// the observed value), and an unrecognised spelling fails closed — the same
/// standard `get_sale` applies (MSL-1). The pre-fix `UPDATE … WHERE id = ?`
/// never read the column at all, so this row was silently rewritten as `voided`
/// and the corruption was answered with `Ok(())`.
#[test]
fn update_sale_status_refuses_to_overwrite_an_unreadable_stored_status() {
    let conn = fresh();
    seed_sale_with_raw_status(&conn, "refunded");

    let repo = SalesRepository::new(&conn);
    let err = repo
        .update_sale_status("corrupt-status", SaleStatus::Voided)
        .expect_err("an unreadable stored status must be refused, not overwritten");

    assert!(
        matches!(err, SalesError::Validation { field, .. } if field == "status"),
        "expected a Validation error on `status`, got {err:?}"
    );

    let stored: String = conn
        .query_row(
            "SELECT status FROM sales WHERE id = 'corrupt-status'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored, "refunded",
        "a refused write must leave the corrupt column readable for inspection"
    );
}

// ── O-L22: the stored status string, and the cached INSERTs ─────────────

/// The pre-O-L22 write path: serialize the status as JSON, then strip the
/// surrounding quotes. Kept here — and reached through `serde_json::to_string`,
/// which the retired production code called earlier in this file's history — as
/// the oracle the new path must match byte for byte.
fn pre_ol22_status_string(status: SaleStatus) -> String {
    serde_json::to_string(&status)
        .expect("serde_json::to_string on a unit enum variant cannot fail")
        .trim_matches('"')
        .to_string()
}

/// Every `SaleStatus` variant, generated by an EXHAUSTIVE `match`: a new
/// variant of `foundation::SaleStatus` turns this into a non-exhaustive-match
/// compile error instead of silently going untested.
fn all_sale_statuses() -> Vec<SaleStatus> {
    fn variants(seen: &mut Vec<SaleStatus>, status: SaleStatus) {
        // No wildcard arm: adding a variant fails to compile here.
        match status {
            SaleStatus::Pending => seen.push(SaleStatus::Pending),
            SaleStatus::Active => seen.push(SaleStatus::Active),
            SaleStatus::Completed => seen.push(SaleStatus::Completed),
            SaleStatus::Voided => seen.push(SaleStatus::Voided),
        }
    }
    let mut seen = Vec::new();
    for status in [
        SaleStatus::Pending,
        SaleStatus::Active,
        SaleStatus::Completed,
        SaleStatus::Voided,
    ] {
        variants(&mut seen, status);
    }
    seen
}

#[test]
fn stored_status_string_matches_pre_ol22_serde_path() {
    for status in all_sale_statuses() {
        let old = pre_ol22_status_string(status);
        let new = status.as_stored_str();
        assert_eq!(
            old.as_bytes(),
            new.as_bytes(),
            "O-L22: as_stored_str() for {status:?} must be byte-identical to the retired serde_json path ({old:?} vs {new:?})"
        );
        // The column is read back through the parser, so the write spelling must
        // also be a spelling the read path accepts.
        assert_eq!(
            SaleStatus::from_stored_str(new),
            Some(status),
            "O-L22: {status:?} stores as {new:?}, which from_stored_str must accept"
        );
    }
}

/// Proves the value that actually lands in the `sales.status` column is the
/// canonical spelling for every variant — not merely that the helper agrees with
/// itself — and that it reads back as the same variant.
#[test]
fn create_sale_persists_canonical_status_for_every_variant() {
    let mut conn = fresh();
    for status in all_sale_statuses() {
        let mut sale = sample_sale();
        sale.status = status;
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();

        let stored: String = conn
            .query_row(
                "SELECT status FROM sales WHERE id = ?1",
                params![sale.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stored.as_bytes(),
            pre_ol22_status_string(status).as_bytes(),
            "O-L22: stored status for {status:?} diverged from the pre-fix bytes"
        );

        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .expect("sale must exist");
        assert_eq!(fetched.status, status);
    }
}

/// `update_sale_status` shares the write path; its stored value must match too.
/// Every variant is reached by a legal edge (Pending is the seeded start,
/// since no legal transition lands on it).
#[test]
fn update_sale_status_persists_canonical_status_for_every_variant() {
    let mut conn = fresh();
    for (seed, status) in [
        (SaleStatus::Pending, SaleStatus::Pending),
        (SaleStatus::Pending, SaleStatus::Active),
        (SaleStatus::Active, SaleStatus::Completed),
        (SaleStatus::Active, SaleStatus::Voided),
    ] {
        let mut sale = sample_sale();
        sale.status = seed;
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();

        if status != seed {
            SalesRepository::new(&conn)
                .update_sale_status(&sale.id, status)
                .unwrap();
        }

        let stored: String = conn
            .query_row(
                "SELECT status FROM sales WHERE id = ?1",
                params![sale.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stored.as_bytes(),
            pre_ol22_status_string(status).as_bytes(),
            "O-L22: update_sale_status stored {status:?} as {stored:?}"
        );
    }
}

/// Write-path counterpart of the read-scoping test below.
///
/// The read half proves `check_statement` runs for SELECTs. This one proves it
/// still runs for the INSERTs `create_sale_tx` issues — which is exactly the
/// guard a raw `tx.prepare_cached(...)` would bypass, because `prepare_cached`
/// is a `Connection` method that knows nothing about namespaces. It is
/// exercised through a handle that does NOT own `sales`, so a write that
/// skipped the check would simply succeed instead of failing.
#[test]
fn the_write_path_is_namespace_checked() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let mut conn = fresh();
    let sale = sample_sale();
    let tx = conn.transaction().unwrap();

    // A store whose owner is NOT the sales module, over the same transaction.
    let foreign = NamespacedStore::new(Store::new(&tx), ModuleId("inventory"), Grants::none());

    let err = foreign
        .own()
        .execute(
            INSERT_SALES_SQL,
            params![
                sale.id,
                sale.status.as_stored_str(),
                sale.total.minor_units,
                sale.line_count,
                sale.currency.to_string(),
                sale.payment_method,
                sale.tendered_minor,
                sale.user_id,
                sale.created_at,
                sale.updated_at,
                sale.discount_percent,
                sale.discount_label,
                sale.subtotal.minor_units,
                sale.tax_total.minor_units,
                sale.customer_id,
                sale.version,
                sale.base_currency,
                sale.base_total_minor,
                sale.tender_rate_millionths,
                sale.tip_minor,
                sale.service_charge_minor,
            ],
        )
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "the sales INSERT must be refused to a foreign namespace, got {err:?}"
    );

    let err = foreign
        .own()
        .execute(
            INSERT_SALE_LINES_SQL,
            params![
                "line-1",
                sale.id,
                "COFFEE",
                1,
                350,
                350,
                1,
                0,
                Option::<String>::None,
                Option::<String>::None,
                Option::<String>::None,
                Option::<String>::None,
                Option::<String>::None,
                "USD",
            ],
        )
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sale_lines"),
        "the sale_lines INSERT must be refused to a foreign namespace, got {err:?}"
    );

    tx.rollback().unwrap();
    // Both statements were refused before they ran, so nothing was written.
    assert_eq!(count_rows(&conn, "sales"), 0);
    assert_eq!(count_rows(&conn, "sale_lines"), 0);
}

/// The exact SQL `create_sale_tx` runs, duplicated here on purpose: if the
/// production statement stops naming a table the ownership map knows, the
/// guard below is what notices.
const INSERT_SALES_SQL: &str =
    "INSERT INTO sales (id, status, total_minor, line_count, currency, payment_method, tendered_minor, user_id, created_at, updated_at, discount_percent, discount_label, subtotal_minor, tax_total_minor, customer_id, version, base_currency, base_total_minor, tender_rate_millionths, tip_minor, service_charge_minor)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)";

/// The per-line INSERT from `create_sale_tx`.
const INSERT_SALE_LINES_SQL: &str =
    "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, line_position, tax_minor, tax_rate_id, tax_breakdown_json, serial_number, course, modifiers_json, currency)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)";

/// Count rows in a table. Test-fixture read on the bare connection, not a
/// module write.
fn count_rows(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

// ── P3.2/P3.5: the repository is namespace-checked ──────────────────────

/// The wrap must not have widened the module's reach: its own tables pass the
/// ownership check, a foreign table through the same handle is refused.
#[test]
fn the_repository_is_scoped_to_its_own_namespace() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    let ns = NamespacedStore::new(Store::new(&conn), ModuleId("sales"), Grants::none());

    for table in ["sales", "sale_lines"] {
        ns.own()
            .query_try::<i64, _, _, SalesError>(&format!("SELECT 1 FROM {table}"), [], |row| {
                Ok(row.get(0)?)
            })
            .unwrap_or_else(|e| panic!("sales must read its own {table}: {e:?}"));
    }

    let err = ns
        .own()
        .query_try::<i64, _, _, SalesError>("SELECT 1 FROM customers", [], |row| Ok(row.get(0)?))
        .unwrap_err();
    assert!(
        matches!(err, SalesError::Namespace(NamespaceError::Foreign { ref table, .. }) if table == "customers"),
        "expected Foreign on customers, got {err:?}"
    );
}

/// Pins that the warm prepared-statement cache cannot be used to bypass the
/// ownership check.
///
/// `Namespace::prepare_cached` runs `check_statement` on THIS call, before it
/// goes near the cache. Write the opposite order -- cache first, check only on a
/// miss -- and the sequence below stops being refused: the first, same-owner
/// call leaves the INSERT warm in the connection's cache, and the foreign
/// caller's identical SQL text would then be served out of it as a hit.
///
/// Observable scope, stated honestly: rusqlite 0.31.0 exposes no hit/miss flag
/// and no `Connection::cache_size()`, so this test does NOT assert that the warm
/// slot was actually hit. What it asserts is the property that matters -- a
/// foreign owner is refused on the exact SQL text that is already warm, and
/// nothing reaches the table. Row counts are how the "kept the slot" step is
/// proved real rather than assumed: the same-owner write that warms it commits.
#[test]
fn the_cache_does_not_skip_the_ownership_check_on_a_hit() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let mut conn = fresh();
    let sale = sample_sale();

    // STEP 1 -- warm the cache through a namespace that really does own
    // `sales`, using the production INSERT text. Committed, so the row is proof
    // the statement is not merely cached but live.
    {
        let tx = conn.transaction().unwrap();
        let owner = NamespacedStore::new(Store::new(&tx), ModuleId("sales"), Grants::none());
        owner
            .own()
            .execute_cached(
                INSERT_SALES_SQL,
                params![
                    sale.id,
                    sale.status.as_stored_str(),
                    sale.total.minor_units,
                    sale.line_count,
                    sale.currency.to_string(),
                    sale.payment_method,
                    sale.tendered_minor,
                    sale.user_id,
                    sale.created_at,
                    sale.updated_at,
                    sale.discount_percent,
                    sale.discount_label,
                    sale.subtotal.minor_units,
                    sale.tax_total.minor_units,
                    sale.customer_id,
                    sale.version,
                    sale.base_currency,
                    sale.base_total_minor,
                    sale.tender_rate_millionths,
                    sale.tip_minor,
                    sale.service_charge_minor,
                ],
            )
            .expect("the owning namespace must be allowed to insert a sale");
        tx.commit().unwrap();
    }
    assert_eq!(
        count_rows(&conn, "sales"),
        1,
        "the warm-up write must commit: a refused statement never reaches the table"
    );

    // STEP 2 -- hold the same SQL text in a CachedStatement from the owning
    // namespace, so the slot is occupied at the moment the foreign call
    // arrives (rusqlite keeps a statement in use out of the LRU until it drops).
    {
        let tx = conn.transaction().unwrap();
        let owner = NamespacedStore::new(Store::new(&tx), ModuleId("sales"), Grants::none());
        let owner_handle = owner.own();
        let _warm = owner_handle
            .prepare_cached(INSERT_SALES_SQL)
            .expect("the owning namespace must be able to prepare its own INSERT");

        // STEP 3 -- the same SQL text, a namespace that does not own `sales`.
        // Cache-first would return the warm statement and let the row through.
        let foreign = NamespacedStore::new(Store::new(&tx), ModuleId("inventory"), Grants::none());
        let err = foreign
            .own()
            .execute_cached(
                INSERT_SALES_SQL,
                params![
                    sale.id,
                    sale.status.as_stored_str(),
                    sale.total.minor_units,
                    sale.line_count,
                    sale.currency.to_string(),
                    sale.payment_method,
                    sale.tendered_minor,
                    sale.user_id,
                    sale.created_at,
                    sale.updated_at,
                    sale.discount_percent,
                    sale.discount_label,
                    sale.subtotal.minor_units,
                    sale.tax_total.minor_units,
                    sale.customer_id,
                    sale.version,
                    sale.base_currency,
                    sale.base_total_minor,
                    sale.tender_rate_millionths,
                    sale.tip_minor,
                    sale.service_charge_minor,
                ],
            )
            .unwrap_err();
        assert!(
            matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
            "a warm cache slot must not let a foreign namespace write: got {err:?}"
        );

        // The same must hold for the cached *prepare*, not just the one-shot
        // execute: this is the entry point `create_sale_tx` uses per line.
        let err = foreign
            .own()
            .prepare_cached(INSERT_SALES_SQL)
            .map(|_| ())
            .unwrap_err();
        assert!(
            matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
            "prepare_cached must refuse a foreign namespace on a warm slot: got {err:?}"
        );
        drop(_warm); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        tx.rollback().unwrap();
    }

    // Only the warm-up row exists; the foreign attempts wrote nothing.
    assert_eq!(count_rows(&conn, "sales"), 1);
    assert_eq!(count_rows(&conn, "sale_lines"), 0);
}

// ── read/write coherence refusals ─────────────────────────────────────

/// MSL-1 on the read door itself: a stored status the enum cannot parse
/// (`refunded`, permitted by the schema CHECK but not a `SaleStatus`) is a
/// Validation refusal, never a sale silently read back as editable Pending.
/// The update door already pins this; `get_sale` was the unpinned twin.
#[test]
fn get_sale_refuses_unreadable_stored_status() {
    let conn = fresh();
    seed_sale_with_raw_status(&conn, "refunded");

    let repo = SalesRepository::new(&conn);
    let err = repo
        .get_sale("corrupt-status")
        .expect_err("an unreadable stored status must be refused, not defaulted");

    assert!(
        matches!(err, SalesError::Validation { field, .. } if field == "status"),
        "expected a Validation error on `status`, got {err:?}"
    );
}

/// A line keyed to a different sale must be refused before anything is
/// written. Persisting it would strand the line under a foreign (or
/// nonexistent) header: `load_lines` reads by the header id, so the line
/// would vanish from its own sale while still occupying `sale_lines`.
/// Committing the caller's transaction after the refusal must therefore
/// leave both tables empty — validation precedes the first INSERT.
#[test]
fn create_sale_tx_refuses_line_keyed_to_another_sale() {
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.lines[0].sale_id = "some-other-sale".to_string();

    let tx = conn.transaction().unwrap();
    let err = SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect_err("a line keyed to another sale must be refused");
    tx.commit().unwrap();

    assert!(
        matches!(err, SalesError::Validation { field, .. } if field == "sale_id"),
        "expected a Validation error on `sale_id`, got {err:?}"
    );
    assert_eq!(count_rows(&conn, "sales"), 0);
    assert_eq!(count_rows(&conn, "sale_lines"), 0);
}

/// The foreign-parent evasion shape itself: the parent a line is keyed to
/// EXISTS, so no FK backstop can save the filing. Without the coherence
/// guard the line would land under the victim sale -- inflating its lines
/// past its own total/line_count while vanishing from the sale whose
/// header paid for it, so void/refund bounds computed from either header
/// would be wrong (the SALE-LINE-FOREIGN-PARENT-01 class the core and PG
/// twins repaired by stamping the header; this door refuses instead).
/// The refusal must leave the victim untouched and write no new header.
#[test]
fn create_sale_tx_refuses_line_keyed_to_an_existing_other_sale() {
    let mut conn = fresh();
    let victim = sample_sale();
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &victim)
        .unwrap();
    tx.commit().unwrap();

    let mut sale = sample_sale();
    assert_ne!(sale.id, victim.id);
    sale.lines[0].sale_id = victim.id.clone();
    // A position free under the victim, so the (sale_id, line_position)
    // UNIQUE index cannot masquerade as the guard: absent the guard this
    // filing would simply land.
    sale.lines[0].line_position = 99;

    let tx = conn.transaction().unwrap();
    let err = SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect_err("a line keyed to an existing other sale must be refused");
    tx.commit().unwrap();

    assert!(
        matches!(err, SalesError::Validation { field, .. } if field == "sale_id"),
        "expected a Validation error on `sale_id`, got {err:?}"
    );
    let repo = SalesRepository::new(&conn);
    assert!(
        repo.get_sale(&sale.id).unwrap().is_none(),
        "the refused sale header must not be written"
    );
    let fetched_victim = repo.get_sale(&victim.id).unwrap().unwrap();
    assert_eq!(
        fetched_victim.lines.len(),
        victim.lines.len(),
        "the victim sale must not gain the foreign line"
    );
    assert_eq!(count_rows(&conn, "sales"), 1);
    assert_eq!(count_rows(&conn, "sale_lines"), 2);
}

/// Money in a currency other than the sale's must be refused, wherever it
/// sits. The header stores only minor units beside `sale.currency`, and
/// `load_lines` re-denominates every line amount into the header currency,
/// so a foreign-currency amount would be read back silently converted at
/// par — a EUR total returning as the same number of USD.
#[test]
fn create_sale_tx_refuses_money_in_another_currency() {
    let eur: Currency = "EUR".parse().unwrap();
    type SaleMutation = Box<dyn Fn(&mut Sale)>;
    let mutations: Vec<(&str, SaleMutation)> = vec![
        (
            "total",
            Box::new(move |s: &mut Sale| s.total.currency = eur),
        ),
        (
            "subtotal",
            Box::new(move |s: &mut Sale| s.subtotal.currency = eur),
        ),
        (
            "tax_total",
            Box::new(move |s: &mut Sale| s.tax_total.currency = eur),
        ),
        (
            "line unit_price",
            Box::new(move |s: &mut Sale| s.lines[0].unit_price.currency = eur),
        ),
        (
            "line line_total",
            Box::new(move |s: &mut Sale| s.lines[0].line_total.currency = eur),
        ),
        (
            "line tax_amount",
            Box::new(move |s: &mut Sale| s.lines[0].tax_amount.currency = eur),
        ),
    ];

    for (seat, mutate) in mutations {
        let mut conn = fresh();
        let mut sale = sample_sale();
        mutate(&mut sale);

        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("foreign-currency money must be refused");
        tx.commit().unwrap();

        assert!(
            matches!(err, SalesError::Validation { field, .. } if field == "currency"),
            "{seat}: expected a Validation error on `currency`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{seat}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{seat}: lines written");
    }
}

/// The money/qty sign class every other sale door refuses must refuse
/// here too: this repository inserts the header and lines directly, and
/// its coherence guard checked only that the parts agree with each other,
/// so a hand-built sale with a negative total (or a non-positive line
/// qty) landed verbatim while `create_sale`, the settlement doors and the
/// cloud materializer all refuse the same shape.
#[test]
fn create_sale_tx_refuses_negative_money_and_non_positive_qty() {
    type SaleMutation = Box<dyn Fn(&mut Sale)>;
    let mutations: Vec<(&str, SaleMutation)> = vec![
        ("total", Box::new(|s: &mut Sale| s.total.minor_units = -1)),
        (
            "subtotal",
            Box::new(|s: &mut Sale| s.subtotal.minor_units = -1),
        ),
        (
            "line_total",
            Box::new(|s: &mut Sale| s.lines[0].line_total.minor_units = -1),
        ),
        ("qty", Box::new(|s: &mut Sale| s.lines[0].qty = 0)),
    ];

    for (field, mutate) in mutations {
        let mut conn = fresh();
        let mut sale = sample_sale();
        mutate(&mut sale);

        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("negative money / non-positive qty must be refused");
        tx.commit().unwrap();

        assert!(
            matches!(err, SalesError::Validation { field: got, .. } if got == field),
            "expected a Validation error on `{field}`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{field}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{field}: lines written");
    }
}

/// `line_count` is persisted verbatim and read back as the sale's own
/// count, so a count that disagrees with the lines actually inserted is a
/// stored lie every later reader trusts. Refuse it before writing.
#[test]
fn create_sale_tx_refuses_line_count_that_disagrees_with_lines() {
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.line_count = 7;

    let tx = conn.transaction().unwrap();
    let err = SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect_err("a line_count disagreeing with the lines must be refused");
    tx.commit().unwrap();

    assert!(
        matches!(err, SalesError::Validation { field, .. } if field == "line_count"),
        "expected a Validation error on `line_count`, got {err:?}"
    );
    assert_eq!(count_rows(&conn, "sales"), 0);
    assert_eq!(count_rows(&conn, "sale_lines"), 0);
}

/// The header money must be the lines' money: `subtotal` is documented
/// as the sum of line totals and `tax_total` as the total tax across
/// line items, and every reader (discount residual, refund proration,
/// the sync money block) trusts that identity. `Sale::from_cart_with_user`
/// leaves both zero until a settlement door stamps them, so a caller
/// persisting a hand-built or unstamped sale through this door stored
/// subtotal 0 against real lines -- the shape the checkout door was
/// repaired for, still open here. Refuse the disagreement pre-write,
/// in both directions, and keep the coherent sale writable.
#[test]
fn create_sale_tx_refuses_header_money_that_disagrees_with_lines() {
    type SaleMutation = Box<dyn Fn(&mut Sale)>;
    let mutations: Vec<(&str, &str, SaleMutation)> = vec![
        (
            "unstamped subtotal",
            "subtotal",
            Box::new(|s: &mut Sale| s.subtotal.minor_units = 0),
        ),
        (
            "subtotal above the line sum",
            "subtotal",
            Box::new(|s: &mut Sale| s.subtotal.minor_units = 1_201),
        ),
        (
            "tax_total with untaxed lines",
            "tax_total",
            Box::new(|s: &mut Sale| s.tax_total.minor_units = 222),
        ),
        (
            "taxed line under a zero tax_total",
            "tax_total",
            Box::new(|s: &mut Sale| s.lines[0].tax_amount.minor_units = 35),
        ),
    ];

    for (seat, field, mutate) in mutations {
        let mut conn = fresh();
        let mut sale = sample_sale();
        // Normalise to the coherent header the lines prove (700 + 500,
        // no line tax), then break exactly one side of one identity.
        sale.subtotal.minor_units = 1_200;
        sale.tax_total.minor_units = 0;
        mutate(&mut sale);

        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("header money disagreeing with the lines must be refused");
        tx.commit().unwrap();

        assert!(
            matches!(&err, SalesError::Validation { field: f, .. } if *f == field),
            "{seat}: expected a Validation error on `{field}`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{seat}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{seat}: lines written");
    }

    // Control: the coherent header (including a taxed line whose tax
    // the header carries) still writes and reads back.
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.subtotal.minor_units = 1_200;
    sale.lines[0].tax_amount.minor_units = 35;
    sale.lines[1].tax_amount.minor_units = 50;
    sale.tax_total.minor_units = 85;
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();
    let fetched = SalesRepository::new(&conn)
        .get_sale(&sale.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.subtotal.minor_units, 1_200);
    assert_eq!(fetched.tax_total.minor_units, 85);
}

/// Re-creating an existing sale id is a database refusal and leaves the
/// original header and lines exactly as they were — no partial overwrite,
/// no duplicated lines.
#[test]
fn create_sale_tx_duplicate_sale_id_refuses_and_keeps_original() {
    let mut conn = fresh();
    let sale = sample_sale();

    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let tx = conn.transaction().unwrap();
    let err = SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect_err("a duplicate sale id must be refused");
    tx.rollback().unwrap();

    assert!(
        matches!(
            err,
            SalesError::Namespace(kasirmu_core::db::namespaced::NamespaceError::Db(_))
        ),
        "expected a namespace Db refusal, got {err:?}"
    );
    assert_eq!(count_rows(&conn, "sales"), 1);
    assert_eq!(count_rows(&conn, "sale_lines"), 2);
}

/// A duplicate line id is refused before any row is written, so even
/// a caller that commits after the error leaves no orphan header or
/// partial lines behind: header and lines land together or not at
/// all. (This pin previously relied on rollback after a raw UNIQUE
/// Db error mid-insert.)
#[test]
fn create_sale_tx_duplicate_line_id_leaves_no_orphan_header() {
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.lines[1].id = sale.lines[0].id.clone();

    let tx = conn.transaction().unwrap();
    let err = SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect_err("a duplicate line id must be refused");
    tx.commit().unwrap();

    assert!(
        matches!(&err, SalesError::Validation { field: "id", .. }),
        "expected a Validation refusal on id, got {err:?}"
    );
    assert_eq!(count_rows(&conn, "sales"), 0);
    assert_eq!(count_rows(&conn, "sale_lines"), 0);
}

#[test]
fn create_sale_roundtrips_every_header_money_column_distinctly() {
    // Mutation pin: swapping the subtotal/tax, tip/service-charge, or
    // discount/tip column indices on read all survived — no test set
    // distinct header values and read them back. Each column carries
    // a different number so any transposition is visible.
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.discount_percent = 7;
    sale.discount_label = Some("Senior 7%".to_string());
    // Coherent with the lines (subtotal is their 700 + 500 sum; the
    // line tax below sums to the header tax) while every header
    // column still carries a distinguishable number.
    sale.subtotal = Money {
        minor_units: 1_200,
        currency: usd(),
    };
    sale.lines[0].tax_amount.minor_units = 111;
    sale.lines[1].tax_amount.minor_units = 111;
    sale.tax_total = Money {
        minor_units: 222,
        currency: usd(),
    };
    sale.tip_minor = 33;
    sale.service_charge_minor = 44;
    sale.base_currency = Some("EUR".to_string());
    sale.base_total_minor = Some(999);
    // Distinct from every other column, but a real conversion of the
    // 1200 total (1200 * 1e6 / 999): the door validates the tender
    // triple, so an arbitrary rate is a sale no door could produce.
    sale.tender_rate_millionths = Some(1_201_201);

    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let fetched = SalesRepository::new(&conn)
        .get_sale(&sale.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.discount_percent, 7);
    assert_eq!(fetched.discount_label.as_deref(), Some("Senior 7%"));
    assert_eq!(fetched.subtotal.minor_units, 1_200);
    assert_eq!(fetched.tax_total.minor_units, 222);
    assert_eq!(fetched.tip_minor, 33);
    assert_eq!(fetched.service_charge_minor, 44);
    assert_eq!(fetched.base_currency.as_deref(), Some("EUR"));
    assert_eq!(fetched.base_total_minor, Some(999));
    assert_eq!(fetched.tender_rate_millionths, Some(1_201_201));
}

#[test]
fn get_sale_maps_identity_and_timestamp_columns_distinctly() {
    // Mutation pin: reading customer_id from the payment_method
    // column, created_at from updated_at, and swapping a line's id
    // with its sale_id all survived — no fixture set those columns to
    // distinguishable values and read them back. Identity columns
    // read wrong misattribute the sale and its lines.
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.payment_method = Some("cash".to_string());
    sale.customer_id = None;
    sale.created_at = "2026-01-01T08:00:00.000Z".to_string();
    sale.updated_at = "2026-01-02T09:30:00.000Z".to_string();
    let line_ids: Vec<String> = sale.lines.iter().map(|l| l.id.clone()).collect();

    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let fetched = SalesRepository::new(&conn)
        .get_sale(&sale.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.payment_method.as_deref(), Some("cash"));
    assert_eq!(
        fetched.customer_id, None,
        "customer must not be read from the payment column"
    );
    assert_eq!(fetched.created_at, "2026-01-01T08:00:00.000Z");
    assert_eq!(fetched.updated_at, "2026-01-02T09:30:00.000Z");
    for (line, expected_id) in fetched.lines.iter().zip(&line_ids) {
        assert_eq!(&line.id, expected_id);
        assert_eq!(line.sale_id, sale.id);
    }
}

#[test]
fn get_sale_corrupt_legacy_money_columns_fall_back() {
    // Mutation pin: the legacy-column defaults (subtotal reads as
    // the total, tax/discount/tip/service as 0, version as 1) were
    // unpinned — changing any default survived. The columns are
    // NOT NULL, so the reachable corrupt shape is non-numeric TEXT
    // stored through SQLite type affinity; the reader must answer
    // the documented legacy defaults, never a transposed column.
    let mut conn = fresh();
    let sale = sample_sale();
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();
    conn.execute(
        "UPDATE sales SET subtotal_minor = 'corrupt', tax_total_minor = 'corrupt', \
         discount_percent = 'corrupt', tip_minor = 'corrupt', \
         service_charge_minor = 'corrupt', version = 'corrupt' WHERE id = ?1",
        params![sale.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE sale_lines SET tax_minor = 'corrupt' WHERE sale_id = ?1",
        params![sale.id],
    )
    .unwrap();

    let fetched = SalesRepository::new(&conn)
        .get_sale(&sale.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.total.minor_units, 1_200);
    assert_eq!(
        fetched.subtotal.minor_units, 1_200,
        "a corrupt subtotal reads as the total (pre-column legacy row)"
    );
    assert_eq!(fetched.tax_total.minor_units, 0);
    assert_eq!(fetched.discount_percent, 0);
    assert_eq!(fetched.tip_minor, 0);
    assert_eq!(fetched.service_charge_minor, 0);
    assert_eq!(fetched.version, 1);
    assert_eq!(fetched.lines.len(), 2);
    for line in &fetched.lines {
        assert_eq!(
            line.tax_amount.minor_units, 0,
            "a corrupt line tax reads as 0, never as the unit price"
        );
    }
}

#[test]
fn update_sale_status_zero_row_write_is_a_conflict_not_success() {
    // Mutation pin: the CAS zero-row branch (rows == 0 -> Conflict)
    // survived every single-threaded test, because the row cannot
    // move between the observed-status read and the UPDATE without
    // a second writer. A BEFORE UPDATE trigger raising IGNORE makes
    // the UPDATE match the predicate yet write zero rows — the same
    // rows-affected answer a lost race gives — deterministically.
    // Answering Ok here would report a void that never landed.
    let mut conn = fresh();
    let sale = sample_sale();
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();
    conn.execute_batch(
        "CREATE TRIGGER sales_status_write_swallowed \
         BEFORE UPDATE ON sales \
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();

    let repo = SalesRepository::new(&conn);
    let err = repo
        .update_sale_status(&sale.id, SaleStatus::Active)
        .expect_err("a zero-row status write must not answer success");
    assert!(
        matches!(
            err,
            SalesError::Conflict {
                entity: "sale",
                field: "status"
            }
        ),
        "expected Conflict on sale.status, got {err:?}"
    );
    let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(fetched.status, sale.status, "status must be unchanged");
    assert_eq!(fetched.version, sale.version, "version must be unchanged");
}

#[test]
fn get_sale_lines_carry_the_sale_currency() {
    // Mutation pin: loading lines in hardcoded USD survived — every
    // roundtrip fixture was USD and asserted only minor units. A
    // EUR sale's line money must read back in EUR, or refund and
    // receipt math re-denominates it at par into the wrong currency.
    let mut conn = fresh();
    let eur: Currency = "EUR".parse().unwrap();
    let mut sale = sample_sale();
    sale.currency = eur;
    sale.total.currency = eur;
    sale.subtotal.currency = eur;
    sale.tax_total.currency = eur;
    for line in &mut sale.lines {
        line.unit_price.currency = eur;
        line.line_total.currency = eur;
        line.tax_amount.currency = eur;
    }
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();

    let fetched = SalesRepository::new(&conn)
        .get_sale(&sale.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.currency, eur);
    assert_eq!(fetched.lines.len(), 2);
    for line in &fetched.lines {
        assert_eq!(line.unit_price.currency, eur);
        assert_eq!(line.line_total.currency, eur);
        assert_eq!(line.tax_amount.currency, eur);
    }
}

#[test]
fn update_sale_status_bumps_updated_at() {
    // Mutation pin: leaving updated_at untouched on a status write
    // survived — only status and version were asserted. The stamp
    // is the row's last-change evidence for sync and audit readers,
    // so a void must move it past the seeded old value.
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.status = SaleStatus::Active;
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();
    conn.execute(
        "UPDATE sales SET updated_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
        params![sale.id],
    )
    .unwrap();

    let repo = SalesRepository::new(&conn);
    repo.update_sale_status(&sale.id, SaleStatus::Voided)
        .unwrap();
    let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(fetched.status, SaleStatus::Voided);
    assert_eq!(fetched.version, 2);
    assert!(
        fetched.updated_at.as_str() > "2020-01-01T00:00:00.000Z",
        "updated_at must advance on a status write: {}",
        fetched.updated_at
    );
}

/// Money conservation at this door must match the core twin: every
/// settlement door in kasirmu-core runs `validate_sale_charges` (sign,
/// ceiling, discount range, tender-conversion coherence) and
/// `validate_sale_money` additionally refuses non-positive line
/// quantities, but this module's coherence guard checked only
/// line_count/currency/sale_id — so a negative total, a discount past
/// 100, an over-ceiling amount that poisons aggregates, or a partial
/// base-currency claim (which loyalty reads on its own) persisted
/// verbatim here, and a non-positive qty reached the schema CHECK only
/// after the header INSERT, leaving an orphan header if the caller
/// committed the transaction after the error. Each mutation below must
/// refuse as Validation on the named field before any row is written.
#[test]
fn create_sale_tx_refuses_money_the_core_twin_refuses() {
    type SaleMutation = Box<dyn Fn(&mut Sale)>;
    let mutations: Vec<(&str, &str, SaleMutation)> = vec![
        ("total", "total", Box::new(|s| s.total.minor_units = -1)),
        (
            "subtotal",
            "subtotal",
            Box::new(|s| s.subtotal.minor_units = -1),
        ),
        (
            "tax_total",
            "tax_total",
            Box::new(|s| s.tax_total.minor_units = -1),
        ),
        ("tip", "tip_minor", Box::new(|s| s.tip_minor = -1)),
        (
            "service charge",
            "service_charge_minor",
            Box::new(|s| s.service_charge_minor = -1),
        ),
        (
            "tendered",
            "tendered_minor",
            Box::new(|s| s.tendered_minor = Some(-1)),
        ),
        (
            "discount over 100",
            "discount_percent",
            Box::new(|s| s.discount_percent = 101),
        ),
        (
            "discount negative",
            "discount_percent",
            Box::new(|s| s.discount_percent = -1),
        ),
        (
            "line unit_price",
            "unit_price",
            Box::new(|s| s.lines[0].unit_price.minor_units = -1),
        ),
        (
            "line line_total",
            "line_total",
            Box::new(|s| s.lines[0].line_total.minor_units = -1),
        ),
        (
            "line tax_amount",
            "tax_amount",
            Box::new(|s| s.lines[0].tax_amount.minor_units = -1),
        ),
        (
            "total over ceiling",
            "total",
            Box::new(|s| s.total.minor_units = foundation::money::MAX_MINOR_UNITS + 1),
        ),
        ("qty zero", "qty", Box::new(|s| s.lines[0].qty = 0)),
        ("qty negative", "qty", Box::new(|s| s.lines[0].qty = -3)),
        (
            "partial base conversion",
            "tender_rate_millionths",
            Box::new(|s| s.base_total_minor = Some(999)),
        ),
        (
            "incoherent base conversion",
            "base_total_minor",
            Box::new(|s| {
                s.base_currency = Some("EUR".to_string());
                s.base_total_minor = Some(999);
                s.tender_rate_millionths = Some(123_456);
            }),
        ),
    ];

    for (seat, field, mutate) in mutations {
        let mut conn = fresh();
        let mut sale = sample_sale();
        mutate(&mut sale);

        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("money the core twin refuses must be refused here");
        // Committing after the refusal must leave nothing behind:
        // validation precedes the first INSERT.
        tx.commit().unwrap();

        assert!(
            matches!(&err, SalesError::Validation { field: got, .. } if *got == field),
            "{seat}: expected a Validation error on `{field}`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{seat}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{seat}: lines written");
    }

    // Boundary controls: the ceiling itself and a 100% discount
    // are legitimate, so the guard must not refuse at-or-inside
    // values. Each is carried coherently on its own sale — the
    // ceiling total with lines and subtotal scaled to it, the
    // 100% discount with the zero total it grants — so only the
    // boundary under test can refuse.
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.lines[0].line_total.minor_units = foundation::money::MAX_MINOR_UNITS - 500;
    sale.subtotal.minor_units = foundation::money::MAX_MINOR_UNITS;
    sale.total.minor_units = foundation::money::MAX_MINOR_UNITS;
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect("ceiling-exact total must persist");
    tx.commit().unwrap();
    assert_eq!(count_rows(&conn, "sales"), 1);
    assert_eq!(count_rows(&conn, "sale_lines"), 2);

    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.discount_percent = 100;
    sale.total.minor_units = 0;
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect("100% discount with its zero total must persist");
    tx.commit().unwrap();
    assert_eq!(count_rows(&conn, "sales"), 1);
    assert_eq!(count_rows(&conn, "sale_lines"), 2);
}

/// Line identity must be refused before any row is written, like the
/// qty guard: a duplicate `line_position` hits the schema
/// UNIQUE(sale_id, line_position) only after the header INSERT (and
/// the first line) have landed in the transaction, so a caller that
/// commits after the error keeps an orphan header with partial
/// lines. A non-positive position is not a 1-indexed ordinal at all
/// and silently reorders the sale every reader loads by position.
/// Each shape must refuse as Validation on `line_position` with
/// nothing written; distinct positions with gaps stay legitimate.
#[test]
fn create_sale_tx_refuses_duplicate_or_non_positive_line_position() {
    type SaleMutation = Box<dyn Fn(&mut Sale)>;
    let mutations: Vec<(&str, SaleMutation)> = vec![
        (
            "duplicate position",
            Box::new(|s| s.lines[1].line_position = s.lines[0].line_position),
        ),
        ("zero position", Box::new(|s| s.lines[0].line_position = 0)),
        (
            "negative position",
            Box::new(|s| s.lines[1].line_position = -2),
        ),
    ];

    for (seat, mutate) in mutations {
        let mut conn = fresh();
        let mut sale = sample_sale();
        mutate(&mut sale);

        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("duplicate or non-positive line_position must be refused");
        tx.commit().unwrap();

        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "line_position",
                    ..
                }
            ),
            "{seat}: expected Validation on line_position, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{seat}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{seat}: lines written");
    }

    // Control: distinct positions need not be contiguous.
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.lines[0].line_position = 2;
    sale.lines[1].line_position = 7;
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect("distinct gapped positions must persist");
    tx.commit().unwrap();
    assert_eq!(count_rows(&conn, "sales"), 1);
    assert_eq!(count_rows(&conn, "sale_lines"), 2);
}

/// Read-side twin of the write door's currency coherence: `sale_lines`
/// carries its own NOT NULL `currency` column and the core reader
/// (`row_to_sale_line`) denominates line money from that column, but
/// `load_lines` never selected it and stamped the header currency on
/// every line. A stored EUR line under a USD header therefore read
/// back as USD money converted at par — refund and receipt math
/// would spend it as dollars. A line whose stored currency is
/// foreign or unparseable must refuse as Validation on `currency`,
/// the same fail-closed standard `get_sale` applies to a corrupt
/// stored status; a matching line currency reads back unchanged.
#[test]
fn get_sale_refuses_line_currency_that_disagrees_with_header() {
    for stored in ["EUR", "EURO"] {
        let mut conn = fresh();
        let sale = sample_sale();
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();

        conn.execute(
            "UPDATE sale_lines SET currency = ?1 WHERE id = ?2",
            rusqlite::params![stored, sale.lines[0].id],
        )
        .unwrap();

        let err = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .expect_err("a line currency disagreeing with the header must be refused");
        assert!(
            matches!(err, SalesError::Validation { field, .. } if field == "currency"),
            "stored {stored}: expected a Validation error on `currency`, got {err:?}"
        );
    }

    // Control: the untouched sale reads back with its line money in
    // the header currency.
    let mut conn = fresh();
    let sale = sample_sale();
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();
    let fetched = SalesRepository::new(&conn)
        .get_sale(&sale.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.lines.len(), 2);
    for line in &fetched.lines {
        assert_eq!(line.unit_price.currency, usd());
        assert_eq!(line.line_total.currency, usd());
        assert_eq!(line.tax_amount.currency, usd());
    }
}

/// The header total must be explainable by the sale's own parts:
/// `total == subtotal + tax_total - discount + tip + service` with a
/// non-negative discount (the identity the sync money block
/// re-derives, foundation `Sale::complete_sale_sync_payload`).
/// Subtotal and tax now agree with the lines, but nothing bounded
/// the total itself, so this door persisted a total above every
/// part that could explain it -- a negative discount, i.e. an
/// overcharge no field accounts for, which then degrades the sync
/// payload to the thin shape and poisons refund proration keyed on
/// the header. One minor unit above the explainable sum must
/// refuse pre-write; exactly at the sum (zero discount, exclusive
/// tax) and below it (discount and/or inclusive tax) stay
/// legitimate.
#[test]
fn create_sale_tx_refuses_total_above_its_explainable_parts() {
    // Coherent parts: subtotal 700 + 500, line tax 35 + 50, tip 33,
    // service 44 -- the explainable ceiling is 1_362.
    let coherent = |sale: &mut Sale| {
        sale.subtotal.minor_units = 1_200;
        sale.lines[0].tax_amount.minor_units = 35;
        sale.lines[1].tax_amount.minor_units = 50;
        sale.tax_total.minor_units = 85;
        sale.tip_minor = 33;
        sale.service_charge_minor = 44;
    };

    let mut conn = fresh();
    let mut sale = sample_sale();
    coherent(&mut sale);
    sale.total.minor_units = 1_363;
    let tx = conn.transaction().unwrap();
    let err = SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect_err("a total above subtotal + tax + tip + service must be refused");
    tx.commit().unwrap();
    assert!(
        matches!(&err, SalesError::Validation { field: "total", .. }),
        "expected a Validation error on `total`, got {err:?}"
    );
    assert_eq!(count_rows(&conn, "sales"), 0, "header written");
    assert_eq!(count_rows(&conn, "sale_lines"), 0, "lines written");

    // Controls: exactly at the explainable sum, and below it by a
    // discount residual, both persist and read back.
    for total in [1_362, 1_200] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        coherent(&mut sale);
        sale.total.minor_units = total;
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("total {total} at/below its parts must persist: {e:?}"));
        tx.commit().unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .unwrap();
        assert_eq!(fetched.total.minor_units, total);
        assert_eq!(fetched.subtotal.minor_units, 1_200);
        assert_eq!(fetched.tax_total.minor_units, 85);
        assert_eq!(fetched.tip_minor, 33);
        assert_eq!(fetched.service_charge_minor, 44);
    }
}

/// Tax-allocation invariant: when a line carries a per-rate
/// `tax_breakdown_json`, its rows are the audit trail for the line
/// tax — the core producer stamps one row per rate and sets
/// `tax_amount` to their sum (empty breakdown stamps `None`).
/// This door enforced subtotal/tax header sums but persisted the
/// breakdown verbatim, so a breakdown summing to a different tax
/// (or malformed, or with a negative compensating row) stored an
/// audit trail that contradicts the tax it claims to allocate:
/// per-rate tax reporting then disagrees with the header tax the
/// customer was charged. A present breakdown must allocate the
/// line tax exactly; `None` stays the legacy no-breakdown shape.
#[test]
fn create_sale_tx_refuses_tax_breakdown_that_does_not_allocate_line_tax() {
    let taxed = |sale: &mut Sale, breakdown: Option<&str>| {
        sale.lines[0].tax_amount.minor_units = 35;
        sale.tax_total.minor_units = 35;
        sale.lines[0].tax_breakdown_json = breakdown.map(str::to_string);
    };
    for (label, breakdown) in [
        (
            "sum below line tax",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":30}]",
        ),
        (
            "sum above line tax",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":36}]",
        ),
        (
            "negative compensating row",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":50},{\"rate_id\":\"r2\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":-15}]",
        ),
        (
            "missing tax_minor",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false}]",
        ),
        (
            "fractional tax_minor",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35.5}]",
        ),
        ("empty breakdown under taxed line", "[]"),
        ("non-array breakdown", "{\"tax_minor\":35}"),
        ("malformed breakdown", "not json"),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        taxed(&mut sale, Some(breakdown));
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a breakdown that does not allocate the line tax must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "tax_breakdown_json",
                    ..
                }
            ),
            "{label}: expected a Validation error on `tax_breakdown_json`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // An untaxed line must not launder a malformed breakdown either:
    // defaulting an unparseable breakdown to zero rows would sum to
    // the zero line tax and persist the garbage verbatim.
    for (label, breakdown) in [
        ("malformed under untaxed line", "not json"),
        ("non-array under untaxed line", "{\"tax_minor\":0}"),
        (
            "missing tax_minor under untaxed line",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false}]",
        ),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].tax_breakdown_json = Some(breakdown.to_string());
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a malformed breakdown must be refused even at zero tax");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "tax_breakdown_json",
                    ..
                }
            ),
            "{label}: expected a Validation error on `tax_breakdown_json`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
    }

    // Controls: rows summing exactly to the line tax persist, and
    // the legacy no-breakdown taxed line stays legitimate.
    for breakdown in [
        Some(
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":20},{\"rate_id\":null,\"rate_bps\":300,\"is_inclusive\":true,\"tax_minor\":15}]",
        ),
        None,
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        taxed(&mut sale, breakdown);
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("breakdown {breakdown:?} must persist: {e:?}"));
        tx.commit().unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .unwrap();
        assert_eq!(fetched.lines[0].tax_amount.minor_units, 35);
        assert_eq!(fetched.lines[0].tax_breakdown_json.as_deref(), breakdown);
    }
}

/// Tax-breakdown rate-shape invariant: allocation alone does not
/// make a breakdown row an audit trail. The core producer stamps
/// every row with an integer `rate_bps` inside the authoring
/// ceiling `0..=MAX_TAX_RATE_BPS` and a boolean `is_inclusive`
/// (both the DB-rate and Lua-override arms), so a row allocating
/// the line tax exactly while claiming a negative, over-ceiling,
/// fractional, or non-boolean rate persists per-rate reporting
/// that no tax computation could have produced -- a rate a
/// filing consumer would read back as fact.
#[test]
fn create_sale_tx_refuses_tax_breakdown_rows_with_unproducible_rates() {
    for (label, breakdown) in [
        (
            "negative rate_bps",
            "[{\"rate_id\":\"r1\",\"rate_bps\":-500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "over-ceiling rate_bps",
            "[{\"rate_id\":\"r1\",\"rate_bps\":1000001,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "fractional rate_bps",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500.5,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "string rate_bps",
            "[{\"rate_id\":\"r1\",\"rate_bps\":\"500\",\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "missing rate_bps",
            "[{\"rate_id\":\"r1\",\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "non-boolean is_inclusive",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":\"false\",\"tax_minor\":35}]",
        ),
        (
            "missing is_inclusive",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"tax_minor\":35}]",
        ),
        (
            "second row unproducible",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":20},{\"rate_id\":null,\"rate_bps\":-1,\"is_inclusive\":true,\"tax_minor\":15}]",
        ),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].tax_amount.minor_units = 35;
        sale.tax_total.minor_units = 35;
        sale.lines[0].tax_breakdown_json = Some(breakdown.to_string());
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a breakdown row with an unproducible rate must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "tax_breakdown_json",
                    ..
                }
            ),
            "{label}: expected a Validation error on `tax_breakdown_json`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // Controls: boundary rates the producer can stamp persist --
    // 0 bps and the authoring ceiling itself, inclusive or not.
    for breakdown in [
        "[{\"rate_id\":null,\"rate_bps\":0,\"is_inclusive\":true,\"tax_minor\":35}]",
        "[{\"rate_id\":\"r1\",\"rate_bps\":1000000,\"is_inclusive\":false,\"tax_minor\":35}]",
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].tax_amount.minor_units = 35;
        sale.tax_total.minor_units = 35;
        sale.lines[0].tax_breakdown_json = Some(breakdown.to_string());
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("breakdown {breakdown:?} must persist: {e:?}"));
        tx.commit().unwrap();
        assert_eq!(count_rows(&conn, "sale_lines"), 2);
    }
}

/// Tax-breakdown rate-identity invariant: allocation and rate
/// shape still do not make a breakdown row an audit trail if the
/// row does not name the rate it allocates to. Both producer arms
/// stamp `rate_id` on every row -- the rate's id string on the
/// DB-rate arm, `null` on the Lua-override arm -- and the DB arm
/// also stamps the FIRST row's id into the line's `tax_rate_id`
/// column (the legacy single-id field rate-delete guards count).
/// A row with a missing or non-string/non-null `rate_id` allocates
/// tax to no rate a filing consumer can name, and a line whose
/// `tax_rate_id` names a different rate than its first breakdown
/// row stores two disagreeing answers to "which rate was charged
/// first". The converse stays legitimate: import nulls an unknown
/// `tax_rate_id` (FK reconciliation) while keeping the breakdown
/// as the historical record, so `None` beside a string first row
/// is not judged.
#[test]
fn create_sale_tx_refuses_tax_breakdown_rows_without_a_rate_identity() {
    for (label, breakdown) in [
        (
            "missing rate_id",
            "[{\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "numeric rate_id",
            "[{\"rate_id\":7,\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "boolean rate_id",
            "[{\"rate_id\":true,\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "object rate_id",
            "[{\"rate_id\":{\"id\":\"r1\"},\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "array rate_id",
            "[{\"rate_id\":[\"r1\"],\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            "second row numeric rate_id",
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":20},{\"rate_id\":7,\"rate_bps\":300,\"is_inclusive\":true,\"tax_minor\":15}]",
        ),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].tax_amount.minor_units = 35;
        sale.tax_total.minor_units = 35;
        sale.lines[0].tax_breakdown_json = Some(breakdown.to_string());
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a breakdown row without a rate identity must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "tax_breakdown_json",
                    ..
                }
            ),
            "{label}: expected a Validation error on `tax_breakdown_json`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // First-row coherence: a stamped `tax_rate_id` must be the
    // first breakdown row's rate. A different first rate, a null
    // (Lua-override) first row, and an empty breakdown under a
    // stamped id all contradict the column.
    for (label, breakdown, tax_minor) in [
        (
            "first row names another rate",
            "[{\"rate_id\":\"rate-2\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
            35,
        ),
        (
            "first row null under stamped id",
            "[{\"rate_id\":null,\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
            35,
        ),
        ("empty breakdown under stamped id", "[]", 0),
    ] {
        let mut conn = fresh();
        conn.execute(
            "INSERT INTO tax_rates (id, name, rate_bps, is_default) VALUES ('rate-1', 'Sales Tax', 1000, 1)",
            [],
        )
        .unwrap();
        let mut sale = sample_sale();
        sale.lines[0].tax_amount.minor_units = tax_minor;
        sale.tax_total.minor_units = tax_minor;
        sale.lines[0].tax_rate_id = Some("rate-1".to_string());
        sale.lines[0].tax_breakdown_json = Some(breakdown.to_string());
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a first breakdown row disagreeing with tax_rate_id must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "tax_breakdown_json",
                    ..
                }
            ),
            "{label}: expected a Validation error on `tax_breakdown_json`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // Controls: the producer shapes persist -- stamped id matching
    // the first row (a later null row stays admitted), the
    // import-nulled shape (`tax_rate_id` None beside a string
    // first row), and the Lua null-only row.
    for (tax_rate_id, breakdown) in [
        (
            Some("rate-1"),
            "[{\"rate_id\":\"rate-1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":20},{\"rate_id\":null,\"rate_bps\":300,\"is_inclusive\":true,\"tax_minor\":15}]",
        ),
        (
            None,
            "[{\"rate_id\":\"r1\",\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
        (
            None,
            "[{\"rate_id\":null,\"rate_bps\":500,\"is_inclusive\":false,\"tax_minor\":35}]",
        ),
    ] {
        let mut conn = fresh();
        conn.execute(
            "INSERT INTO tax_rates (id, name, rate_bps, is_default) VALUES ('rate-1', 'Sales Tax', 1000, 1)",
            [],
        )
        .unwrap();
        let mut sale = sample_sale();
        sale.lines[0].tax_amount.minor_units = 35;
        sale.tax_total.minor_units = 35;
        sale.lines[0].tax_rate_id = tax_rate_id.map(str::to_string);
        sale.lines[0].tax_breakdown_json = Some(breakdown.to_string());
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("breakdown {breakdown:?} must persist: {e:?}"));
        tx.commit().unwrap();
        assert_eq!(count_rows(&conn, "sale_lines"), 2);
    }
}

/// Modifier-blob invariant: a present, non-empty `modifiers_json`
/// must decode as the modifier list the KDS fanout reads
/// (`Vec<KdsModifier>`). That consumer refuses an unreadable blob
/// outright -- a plain ticket would silently drop the customer's
/// choices -- but it runs after the sale is persisted, so a blob
/// this door stores verbatim turns a completed, paid sale into a
/// kitchen ticket that can never be created. Refuse at write time,
/// with the consumer's own decode as the standard: `None` and the
/// empty string stay the legacy no-modifiers shapes.
#[test]
fn create_sale_tx_refuses_modifiers_json_the_kds_fanout_cannot_read() {
    for (label, modifiers) in [
        ("malformed", "not json"),
        ("whitespace only", "   "),
        ("non-array", "{\"name\":\"Temp\",\"choice\":\"Hot\"}"),
        ("missing choice", "[{\"name\":\"Temp\"}]"),
        ("missing name", "[{\"choice\":\"Hot\"}]"),
        ("non-string name", "[{\"name\":7,\"choice\":\"Hot\"}]"),
        (
            "fractional price_minor",
            "[{\"name\":\"Add-ons\",\"choice\":\"Extra Cheese\",\"price_minor\":1.5}]",
        ),
        (
            "string price_minor",
            "[{\"name\":\"Add-ons\",\"choice\":\"Extra Cheese\",\"price_minor\":\"100\"}]",
        ),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].modifiers_json = Some(modifiers.to_string());
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("modifiers the KDS fanout cannot read must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "modifiers_json",
                    ..
                }
            ),
            "{label}: expected a Validation error on `modifiers_json`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // Controls: the legacy no-modifiers shapes and readable modifier
    // lists (price_minor present or defaulted) persist verbatim.
    for modifiers in [
        None,
        Some(""),
        Some("[]"),
        Some("[{\"name\":\"Temp\",\"choice\":\"Hot\"}]"),
        Some("[{\"name\":\"Add-ons\",\"choice\":\"Extra Cheese\",\"price_minor\":250}]"),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].modifiers_json = modifiers.map(str::to_string);
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("modifiers {modifiers:?} must persist: {e:?}"));
        tx.commit().unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .unwrap();
        assert_eq!(
            fetched.lines[0].modifiers_json.as_deref(),
            modifiers,
            "modifiers must roundtrip verbatim"
        );
    }
}

#[test]
fn create_sale_tx_refuses_discount_percent_the_total_never_granted() {
    // `discount_percent` is documented as the discount percentage
    // APPLIED, and the cart producer applies it to the subtotal
    // (`Cart::total` complement-applies it to the sum of line
    // totals) before exclusive tax, tip and service are added.
    // The residual `subtotal + tax + tip + service - total` must
    // therefore cover at least that percentage of the subtotal
    // (inclusive tax and any further fixed/promotion reduction
    // only widen the residual). Persisting a sale that claims,
    // say, 50% off while charging the full subtotal stores a
    // receipt/reporting discount the customer never received.
    for (label, percent, total) in [
        ("half off claimed, full price charged", 50, 1_200),
        ("fully comped claimed, full price charged", 100, 1_200),
        // One minor unit short of the exact 10% of 1_200.
        ("one minor unit short of the discount", 10, 1_081),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.discount_percent = percent;
        sale.total.minor_units = total;
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a discount the total never granted must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "discount_percent",
                    ..
                }
            ),
            "{label}: expected a Validation error on `discount_percent`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // Controls: the exact discounted total, a further reduction
    // below it (fixed/promotion money on top of the percentage),
    // and the rounding edge — 10% off a 1_201 subtotal leaves
    // floor(90% of 1_201) = 1_080, a 121 discount, so 1_081 is
    // one short while 1_080 is exact.
    for (label, percent, subtotal, total) in [
        ("exact percentage discount", 10, 1_200, 1_080),
        ("further reduction below the percentage", 10, 1_200, 900),
        ("rounding edge, exact complement", 10, 1_201, 1_080),
        ("no discount claimed, full price", 0, 1_200, 1_200),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.discount_percent = percent;
        if subtotal != 1_200 {
            sale.lines[1].line_total.minor_units += subtotal - 1_200;
            sale.subtotal.minor_units = subtotal;
        }
        sale.total.minor_units = total;
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("{label} must persist: {e:?}"));
        tx.commit().unwrap();
        assert_eq!(count_rows(&conn, "sales"), 1, "{label}");
    }

    // The rounding-edge twin: one minor unit above the exact
    // complement of an odd subtotal is refused, pinning the
    // ceiling (not floor) of the percentage amount.
    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.discount_percent = 10;
    sale.lines[1].line_total.minor_units += 1;
    sale.subtotal.minor_units = 1_201;
    sale.total.minor_units = 1_081;
    let tx = conn.transaction().unwrap();
    let err = SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .expect_err("one minor unit above the exact complement must be refused");
    tx.commit().unwrap();
    assert!(
        matches!(
            &err,
            SalesError::Validation {
                field: "discount_percent",
                ..
            }
        ),
        "expected a Validation error on `discount_percent`, got {err:?}"
    );
    assert_eq!(count_rows(&conn, "sales"), 0);
}

/// Line-total allocation invariant: a sale line's `line_total` is an
/// effective unit price times `qty` -- the cart producer multiplies
/// the (possibly overridden) unit price by the quantity, so the
/// stored total always divides by `qty` exactly. That quotient is
/// load-bearing downstream: promotion reward pricing and refund
/// proration recover the per-unit price as `line_total / qty`, so
/// an indivisible total (701 over 2 units) silently truncates the
/// unit price every such consumer derives and the missing minor
/// unit is money no field accounts for. Refuse pre-write; an
/// override-shaped line whose total differs from
/// `unit_price * qty` but divides exactly stays legitimate,
/// because `unit_price` keeps the catalog price while the total
/// carries the overridden one.
#[test]
fn create_sale_tx_refuses_line_total_that_does_not_divide_by_qty() {
    for (label, qty, line_total, subtotal) in [
        ("one minor unit over two units", 2, 701, 1_201),
        ("one minor unit over three units", 3, 1_000, 1_500),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].qty = qty;
        sale.lines[0].line_total.minor_units = line_total;
        sale.subtotal.minor_units = subtotal;
        sale.total.minor_units = subtotal;
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("an indivisible line total must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "line_total",
                    ..
                }
            ),
            "{label}: expected a Validation error on `line_total`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // Control: the price-override shape -- catalog unit_price 350,
    // charged total 600 over 2 units (effective 300 each) -- divides
    // exactly and must persist, as must the plain exact total.
    for (label, line_total, subtotal) in [
        ("override-shaped divisible total", 600, 1_100),
        ("plain exact total", 700, 1_200),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].line_total.minor_units = line_total;
        sale.subtotal.minor_units = subtotal;
        sale.total.minor_units = subtotal;
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("{label} must persist: {e:?}"));
        tx.commit().unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .unwrap();
        assert_eq!(
            fetched.lines[0].line_total.minor_units, line_total,
            "{label}"
        );
        assert_eq!(fetched.lines[0].qty, 2, "{label}");
    }
}

/// Line-identity invariant: a sale line's `sku` is the cart
/// producer's `Sku` spelling -- trimmed, non-empty, control-free
/// (`Sku::try_new` refuses every other shape, and the preview door
/// refuses a blank SKU rather than previewing it). Every downstream
/// consumer matches the stored SKU verbatim: checkout stock
/// deduction looks the product up by exact SKU, and report
/// snapshots join `products.sku = sale_lines.sku`. A blank, padded
/// or control-bearing SKU persisted here therefore sells goods
/// whose stock never decrements and whose report row joins no
/// product -- the line reads as free-text forever. Refuse
/// pre-write; a SKU with an interior space is a spelling the
/// producer can carry and must persist.
#[test]
fn create_sale_tx_refuses_sku_the_cart_producer_cannot_carry() {
    for (label, sku) in [
        ("empty sku", ""),
        ("whitespace-only sku", "   "),
        ("padded sku", " COFFEE "),
        ("control-bearing sku", "COF\tFEE"),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].sku = sku.to_string();
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a sku the cart producer cannot carry must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(&err, SalesError::Validation { field: "sku", .. }),
            "{label}: expected a Validation error on `sku`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // Controls: the plain catalog spelling and an interior-space
    // spelling both roundtrip verbatim.
    for sku in ["COFFEE", "COF FEE"] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].sku = sku.to_string();
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("sku {sku:?} must persist: {e:?}"));
        tx.commit().unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .unwrap();
        assert_eq!(fetched.lines[0].sku, sku);
    }
}

/// Serial-identity invariant: a serial number names ONE physical
/// unit, so two lines carrying the same serial record that unit
/// sold twice -- the second line's goods leave with no tracked
/// identity of their own, and a later return/warranty claim on
/// that serial matches a sale that never held a second unit.
/// The checkout UI sends the serial exactly as typed (it filters
/// blank entries but never trims), and the bridge stamps it
/// verbatim, so a padded spelling is the same unit evading an
/// exact-match duplicate check and every later exact-match
/// lookup. A present serial must therefore be the canonical
/// trimmed, non-empty, control-free spelling and unique across
/// the sale's lines; `None` stays the no-capture shape.
#[test]
fn create_sale_tx_refuses_duplicate_or_noncanonical_serial_number() {
    for (label, first, second) in [
        ("duplicate serial", Some("SN-1"), Some("SN-1")),
        ("padded duplicate serial", Some("SN-1"), Some(" SN-1 ")),
        ("padded serial", Some(" SN-1 "), None),
        ("blank serial", Some("   "), None),
        ("empty serial", Some(""), None),
        ("control-bearing serial", Some("SN\t1"), None),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].serial_number = first.map(str::to_string);
        sale.lines[1].serial_number = second.map(str::to_string);
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a duplicate or non-canonical serial must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "serial_number",
                    ..
                }
            ),
            "{label}: expected a Validation error on `serial_number`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    // Controls: distinct serials (including an interior-space
    // spelling) and a single captured serial beside an uncaptured
    // line both persist verbatim.
    for (first, second) in [(Some("SN-1"), Some("SN 2")), (Some("SN-1"), None)] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.lines[0].serial_number = first.map(str::to_string);
        sale.lines[1].serial_number = second.map(str::to_string);
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("serials {first:?}/{second:?} must persist: {e:?}"));
        tx.commit().unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .unwrap();
        assert_eq!(fetched.lines[0].serial_number.as_deref(), first);
        assert_eq!(fetched.lines[1].serial_number.as_deref(), second);
    }
}

/// Canonical-stamp invariant at the write door itself: a present
/// `payment_method` must already be the trimmed, lowercased stamp
/// every checkout producer writes, because the shift drawer
/// buckets and cash-refund subtraction match it verbatim
/// (`tender = 'cash'`). Persisting " Cash ", "CARD", a blank, or a
/// control-bearing spelling here stored a completed sale whose
/// tender no bucket counted as cash/card. `None` stays the legacy
/// no-method shape, and canonical custom rails and the `split`
/// marker (whose legs live in `payments`) stay legitimate.
#[test]
fn create_sale_tx_refuses_non_canonical_payment_method() {
    for (label, method) in [
        ("padded cash", " cash "),
        ("cased card", "CARD"),
        ("blank", ""),
        ("whitespace only", "   "),
        ("control-bearing", "cash\u{7}"),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.payment_method = Some(method.to_string());
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a non-canonical payment method must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "payment_method",
                    ..
                }
            ),
            "{label}: expected a Validation error on `payment_method`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{label}: header written");
        assert_eq!(count_rows(&conn, "sale_lines"), 0, "{label}: lines written");
    }

    for method in [None, Some("cash"), Some("bank transfer"), Some("split")] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.payment_method = method.map(str::to_string);
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("method {method:?} must persist: {e:?}"));
        tx.commit().unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .unwrap();
        assert_eq!(fetched.payment_method.as_deref(), method);
    }
}

/// Status-aware tender coherence at the repository write doors: a
/// deferred tender (`open_bill` / `pay_later` / `credit`) is a promise
/// to pay and a gift-card tender is stored value, so a Completed sale
/// stamped with either is only honest beside the kasbon receivable /
/// card redemption the runtime settlement door writes in the sale
/// transaction. This repository owns `sales`/`sale_lines` only -- it
/// can neither write nor verify those companion rows -- and the
/// service door above it (`process_checkout`) already refuses both
/// tenders for exactly that reason. A hand-built Completed sale
/// persisted here therefore recorded goods handed over against a
/// debt nobody owed (absent from the kasbon screen, uncollectable)
/// or a card that kept its full balance to spend again. The same
/// stamps stay legitimate while the sale is not Completed (an open
/// bill in progress, a cancelled one), and completing an Active
/// deferred/gift-card sale through the status door is the same
/// bypass one step later, so both doors refuse on
/// `payment_method` before any row moves.
#[test]
fn repository_doors_refuse_completed_deferred_or_gift_card_tender() {
    for method in ["open_bill", "pay_later", "credit", "gift_card"] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.status = SaleStatus::Completed;
        sale.payment_method = Some(method.to_string());
        let tx = conn.transaction().unwrap();
        let err = SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .expect_err("a Completed deferred/gift-card sale must be refused");
        tx.commit().unwrap();
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "payment_method",
                    ..
                }
            ),
            "{method}: expected Validation on `payment_method`, got {err:?}"
        );
        assert_eq!(count_rows(&conn, "sales"), 0, "{method}: header written");
        assert_eq!(
            count_rows(&conn, "sale_lines"),
            0,
            "{method}: lines written"
        );
    }

    // Controls: the same stamps on a sale that has not completed,
    // and collected/split/legacy tenders on a Completed sale.
    for (status, method) in [
        (SaleStatus::Pending, Some("pay_later")),
        (SaleStatus::Active, Some("open_bill")),
        (SaleStatus::Active, Some("gift_card")),
        (SaleStatus::Voided, Some("credit")),
        (SaleStatus::Completed, Some("cash")),
        (SaleStatus::Completed, Some("split")),
        (SaleStatus::Completed, None),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.status = status;
        sale.payment_method = method.map(str::to_string);
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap_or_else(|e| panic!("{status:?}/{method:?} must persist: {e:?}"));
        tx.commit().unwrap();
        assert_eq!(count_rows(&conn, "sales"), 1, "{status:?}/{method:?}");
    }

    // The status door is the same bypass one step later: an Active
    // deferred/gift-card sale must not complete here, and the
    // refusal leaves status and version intact. Voiding the open
    // bill and completing a collected tender stay legal.
    for method in ["pay_later", "gift_card"] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.status = SaleStatus::Active;
        sale.payment_method = Some(method.to_string());
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();

        let repo = SalesRepository::new(&conn);
        let err = repo
            .update_sale_status(&sale.id, SaleStatus::Completed)
            .expect_err("completing a deferred/gift-card sale must be refused");
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "payment_method",
                    ..
                }
            ),
            "{method}: expected Validation on `payment_method`, got {err:?}"
        );
        let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
        assert_eq!(fetched.status, SaleStatus::Active, "{method}");
        assert_eq!(fetched.version, sale.version, "{method}: version moved");
    }

    let mut conn = fresh();
    let mut sale = sample_sale();
    sale.status = SaleStatus::Active;
    sale.payment_method = Some("pay_later".to_string());
    let tx = conn.transaction().unwrap();
    SalesRepository::new(&tx)
        .create_sale_tx(&tx, &sale)
        .unwrap();
    tx.commit().unwrap();
    SalesRepository::new(&conn)
        .update_sale_status(&sale.id, SaleStatus::Voided)
        .expect("voiding an open bill stays legal");
}

/// Twin parity with kasirmu-core `update_sale_status_for_tenant`: the
/// status write door itself enforces `SaleStatus::can_transition_to`.
/// This repository only CAS-guarded the observed spelling, so a direct
/// caller could void a Completed sale (erasing revenue with no refund
/// or stock reversal, the exact bypass `void_sale` refuses), resurrect
/// a Voided sale to Completed, or complete a Pending sale that never
/// went Active. Legal edges stay legal; every other edge is a
/// Validation refusal on `status` leaving status and version intact.
#[test]
fn update_sale_status_refuses_transitions_outside_the_dag() {
    for (from, to) in [
        (SaleStatus::Pending, SaleStatus::Completed),
        (SaleStatus::Pending, SaleStatus::Voided),
        (SaleStatus::Pending, SaleStatus::Pending),
        (SaleStatus::Active, SaleStatus::Pending),
        (SaleStatus::Active, SaleStatus::Active),
        (SaleStatus::Completed, SaleStatus::Voided),
        (SaleStatus::Completed, SaleStatus::Active),
        (SaleStatus::Completed, SaleStatus::Pending),
        (SaleStatus::Voided, SaleStatus::Completed),
        (SaleStatus::Voided, SaleStatus::Active),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.status = from;
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();

        let repo = SalesRepository::new(&conn);
        let err = repo
            .update_sale_status(&sale.id, to)
            .expect_err("a transition outside the DAG must be refused");
        assert!(
            matches!(
                err,
                SalesError::Validation {
                    field: "status",
                    ..
                }
            ),
            "{from:?} -> {to:?}: expected Validation on `status`, got {err:?}"
        );
        let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
        assert_eq!(fetched.status, from, "{from:?} -> {to:?} wrote status");
        assert_eq!(
            fetched.version, sale.version,
            "{from:?} -> {to:?} bumped version"
        );
    }

    for (from, to) in [
        (SaleStatus::Pending, SaleStatus::Active),
        (SaleStatus::Active, SaleStatus::Completed),
        (SaleStatus::Active, SaleStatus::Voided),
    ] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.status = from;
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();

        let repo = SalesRepository::new(&conn);
        repo.update_sale_status(&sale.id, to)
            .unwrap_or_else(|e| panic!("legal {from:?} -> {to:?} must persist: {e:?}"));
        let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
        assert_eq!(fetched.status, to);
        assert_eq!(fetched.version, sale.version + 1);
    }
}

/// Sale identity is exact and unique at both repository doors. A
/// rebuilt/restored `sales` table can lose the primary key or carry
/// a non-binary collation (the shape other module doors already
/// refuse): duplicate rows under one id then made `get_sale`
/// present whichever twin the scan hit first -- total, status and
/// all -- while `update_sale_status` judged the DAG on that same
/// first row and its `UPDATE` voided every same-status twin (or
/// one twin of a mixed pair) under a single `Ok`. A case-variant
/// spelling under `COLLATE NOCASE` likewise resolved (and could
/// void) a sale it does not name. Both doors must refuse the
/// ambiguous identity with no write, resolve no variant spelling,
/// and keep resolving the exact unique id.
#[test]
fn duplicate_or_variant_sale_identity_refuses_at_read_and_status_doors() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE sales;
         CREATE TABLE sales (
             id TEXT COLLATE NOCASE, status TEXT NOT NULL,
             total_minor INTEGER NOT NULL, line_count INTEGER NOT NULL,
             currency TEXT NOT NULL, payment_method TEXT,
             tendered_minor INTEGER, user_id TEXT,
             created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
             discount_percent INTEGER NOT NULL DEFAULT 0,
             discount_label TEXT,
             subtotal_minor INTEGER NOT NULL DEFAULT 0,
             tax_total_minor INTEGER NOT NULL DEFAULT 0,
             customer_id TEXT, version INTEGER NOT NULL DEFAULT 1,
             base_currency TEXT, base_total_minor INTEGER,
             tender_rate_millionths INTEGER,
             tip_minor INTEGER NOT NULL DEFAULT 0,
             service_charge_minor INTEGER NOT NULL DEFAULT 0
         );
         INSERT INTO sales
             (id, status, total_minor, line_count, currency, created_at, updated_at, subtotal_minor)
         VALUES
             ('sale-dup', 'active', 700, 1, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 700),
             ('sale-dup', 'completed', 9900, 1, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 9900),
             ('sale-pair', 'active', 100, 1, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 100),
             ('sale-pair', 'active', 200, 1, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 200),
             ('sale-solo', 'active', 500, 1, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 500);",
    )
    .unwrap();
    let repo = SalesRepository::new(&conn);

    // The exact unique id still resolves; a case variant names no sale.
    let solo = repo
        .get_sale("sale-solo")
        .unwrap()
        .expect("exact id resolves");
    assert_eq!(solo.total.minor_units, 500);
    assert!(
        repo.get_sale("SALE-SOLO").unwrap().is_none(),
        "case-variant id must resolve nothing even under COLLATE NOCASE"
    );

    // Duplicate identity refuses at the read door instead of
    // presenting the first twin's money.
    let err = repo
        .get_sale("sale-dup")
        .expect_err("duplicate sale identity must refuse");
    assert!(
        matches!(err, SalesError::Validation { field: "id", .. }),
        "expected Validation on `id`, got {err:?}"
    );

    // The status door refuses both duplicate shapes and the variant
    // spelling, writing nothing.
    for (id, to) in [
        ("sale-dup", SaleStatus::Voided),
        ("sale-pair", SaleStatus::Voided),
    ] {
        let err = repo
            .update_sale_status(id, to)
            .expect_err("duplicate sale identity must refuse the status write");
        assert!(
            matches!(err, SalesError::Validation { field: "id", .. }),
            "{id}: expected Validation on `id`, got {err:?}"
        );
    }
    let err = repo
        .update_sale_status("SALE-SOLO", SaleStatus::Voided)
        .expect_err("case-variant id must not void the sale it does not name");
    assert!(
        matches!(err, SalesError::NotFound { entity: "sale", .. }),
        "expected NotFound, got {err:?}"
    );

    let rows: Vec<(String, String, i64)> = {
        let mut stmt = conn
            .prepare("SELECT id, status, version FROM sales ORDER BY rowid")
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        rows,
        vec![
            ("sale-dup".to_string(), "active".to_string(), 1),
            ("sale-dup".to_string(), "completed".to_string(), 1),
            ("sale-pair".to_string(), "active".to_string(), 1),
            ("sale-pair".to_string(), "active".to_string(), 1),
            ("sale-solo".to_string(), "active".to_string(), 1),
        ],
        "no refused identity may write status or version"
    );
}

/// Stored line identity is unique at the read door, as sale identity
/// already is: a rebuilt/restored `sale_lines` table can lose its
/// primary key and the `(sale_id, line_position)` uniqueness, and
/// `get_sale` then presented both twins -- one line id carrying two
/// amounts, or two lines claiming one position -- so a consumer
/// iterating the lines (refund proration, stock reversal) credits
/// the duplicated goods twice while the header total counts them
/// once. The write door already refuses both shapes; the read door
/// must refuse them instead of presenting an ambiguous sale, while
/// unique lines keep resolving.
#[test]
fn duplicate_stored_line_identity_refuses_at_read_door() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE sale_lines;
         CREATE TABLE sale_lines (
             id TEXT, sale_id TEXT NOT NULL, sku TEXT NOT NULL,
             qty INTEGER NOT NULL, unit_minor INTEGER NOT NULL,
             line_minor INTEGER NOT NULL,
             line_position INTEGER NOT NULL,
             tax_minor INTEGER NOT NULL DEFAULT 0,
             tax_rate_id TEXT, tax_breakdown_json TEXT,
             serial_number TEXT, course TEXT, modifiers_json TEXT,
             currency TEXT NOT NULL
         );
         INSERT INTO sales
             (id, status, total_minor, line_count, currency, created_at, updated_at, subtotal_minor)
         VALUES
             ('sale-lines-dup-id', 'completed', 700, 1, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 700),
             ('sale-lines-dup-pos', 'completed', 1200, 2, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 1200),
             ('sale-lines-ok', 'completed', 1200, 2, 'USD',
              '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 1200);
         INSERT INTO sale_lines
             (id, sale_id, sku, qty, unit_minor, line_minor, line_position, currency)
         VALUES
             ('line-1', 'sale-lines-dup-id', 'COFFEE', 2, 350, 700, 1, 'USD'),
             ('line-1', 'sale-lines-dup-id', 'COFFEE', 2, 350, 700, 2, 'USD'),
             ('line-2', 'sale-lines-dup-pos', 'COFFEE', 2, 350, 700, 1, 'USD'),
             ('line-3', 'sale-lines-dup-pos', 'CAKE', 1, 500, 500, 1, 'USD'),
             ('line-4', 'sale-lines-ok', 'COFFEE', 2, 350, 700, 1, 'USD'),
             ('line-5', 'sale-lines-ok', 'CAKE', 1, 500, 500, 2, 'USD');",
    )
    .unwrap();
    let repo = SalesRepository::new(&conn);

    let ok = repo
        .get_sale("sale-lines-ok")
        .unwrap()
        .expect("unique lines resolve");
    assert_eq!(ok.lines.len(), 2);

    let err = repo
        .get_sale("sale-lines-dup-id")
        .expect_err("duplicate stored line id must refuse");
    assert!(
        matches!(err, SalesError::Validation { field: "id", .. }),
        "expected Validation on `id`, got {err:?}"
    );

    let err = repo
        .get_sale("sale-lines-dup-pos")
        .expect_err("duplicate stored line position must refuse");
    assert!(
        matches!(
            err,
            SalesError::Validation {
                field: "line_position",
                ..
            }
        ),
        "expected Validation on `line_position`, got {err:?}"
    );
}

/// Stored money bounds are unique to the write doors no longer:
/// the SQLite schema carries no CHECK on `total_minor`,
/// `unit_minor`, `line_minor`, `tendered_minor`, `discount_percent`
/// or the tip/service columns, so a row written by a raw import,
/// a restore, or a sync replay that bypassed settlement can hold
/// a negative or over-ceiling amount, and `get_sale` presented it
/// as a sale -- a negative completed total reads as money owed
/// back, an over-ceiling total poisons every aggregate that sums
/// it, and a partial base-currency triple is the unproven
/// conversion the write doors refuse because loyalty reads
/// `base_total_minor` on its own. The read door must refuse the
/// same bounds `validate_sale_coherence` delegates to
/// `validate_sale_charges` on write, while zero (a comped sale)
/// and the ceiling itself stay legitimate.
#[test]
fn get_sale_refuses_stored_money_the_write_doors_refuse() {
    let cases: [(&str, &str, &str); 13] = [
        (
            "negative total",
            "UPDATE sales SET total_minor = -500 WHERE id = ?1",
            "total",
        ),
        (
            "over-ceiling total",
            "UPDATE sales SET total_minor = 1000000000001 WHERE id = ?1",
            "total",
        ),
        (
            "negative subtotal",
            "UPDATE sales SET subtotal_minor = -1 WHERE id = ?1",
            "subtotal",
        ),
        (
            "negative tax total",
            "UPDATE sales SET tax_total_minor = -1 WHERE id = ?1",
            "tax_total",
        ),
        (
            "discount above 100",
            "UPDATE sales SET discount_percent = 101 WHERE id = ?1",
            "discount_percent",
        ),
        (
            "negative discount",
            "UPDATE sales SET discount_percent = -1 WHERE id = ?1",
            "discount_percent",
        ),
        (
            "negative tendered",
            "UPDATE sales SET tendered_minor = -1 WHERE id = ?1",
            "tendered_minor",
        ),
        (
            "negative tip",
            "UPDATE sales SET tip_minor = -1 WHERE id = ?1",
            "tip_minor",
        ),
        (
            "negative service charge",
            "UPDATE sales SET service_charge_minor = -1 WHERE id = ?1",
            "service_charge_minor",
        ),
        (
            "partial base-currency conversion",
            "UPDATE sales SET base_total_minor = 100 WHERE id = ?1",
            "tender_rate_millionths",
        ),
        (
            "negative unit price",
            "UPDATE sale_lines SET unit_minor = -350 WHERE sale_id = ?1",
            "unit_price",
        ),
        (
            "negative line total",
            "UPDATE sale_lines SET line_minor = -700 WHERE sale_id = ?1",
            "line_total",
        ),
        (
            "negative line tax",
            "UPDATE sale_lines SET tax_minor = -5 WHERE sale_id = ?1",
            "tax_amount",
        ),
    ];
    for (label, corrupt, expected_field) in cases {
        let mut conn = fresh();
        let sale = sample_sale();
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();
        conn.execute(corrupt, params![sale.id]).unwrap();

        let err = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .expect_err("stored money outside the write-door bounds must refuse");
        assert!(
            matches!(err, SalesError::Validation { field, .. } if field == expected_field),
            "{label}: expected Validation on `{expected_field}`, got {err:?}"
        );
    }

    // Controls: a zero-money (comped) sale and a total exactly at
    // the ceiling both stay readable.
    for total in [0, foundation::money::MAX_MINOR_UNITS] {
        let mut conn = fresh();
        let sale = sample_sale();
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();
        conn.execute(
            "UPDATE sales SET total_minor = ?2 WHERE id = ?1",
            params![sale.id, total],
        )
        .unwrap();
        let fetched = SalesRepository::new(&conn)
            .get_sale(&sale.id)
            .unwrap()
            .expect("in-bounds stored money resolves");
        assert_eq!(fetched.total.minor_units, total);
    }
}

/// The status door judges the stored tender spelling it reads, and a
/// stored row need not have arrived through this repository's create
/// door (which requires the canonical stamp): an imported, restored
/// or legacy Active sale can carry a padded or cased spelling of a
/// deferred/gift-card tender. Matching only the canonical spelling
/// let such a sale complete here with no kasbon receivable raised
/// and no gift card debited -- the bypass
/// `repository_doors_refuse_completed_deferred_or_gift_card_tender`
/// closed for the canonical spelling, one padding step later. The
/// service door already judges the canonical stamp for exactly this
/// reason; the status door must judge the same canonical form.
/// Voiding the same open bill stays legal: it hands over no goods.
#[test]
fn update_sale_status_refuses_padded_or_cased_uncollected_tender() {
    for stored in [" Pay_Later ", "GIFT_CARD", "\tcredit\n", "Open_Bill"] {
        let mut conn = fresh();
        let mut sale = sample_sale();
        sale.status = SaleStatus::Active;
        sale.payment_method = Some("cash".to_string());
        let tx = conn.transaction().unwrap();
        SalesRepository::new(&tx)
            .create_sale_tx(&tx, &sale)
            .unwrap();
        tx.commit().unwrap();
        // The non-canonical stamp a raw import/restore/legacy row
        // carries; the create door itself refuses this spelling.
        conn.execute(
            "UPDATE sales SET payment_method = ?2 WHERE id = ?1",
            params![sale.id, stored],
        )
        .unwrap();

        let repo = SalesRepository::new(&conn);
        let err = repo
            .update_sale_status(&sale.id, SaleStatus::Completed)
            .expect_err("completing a padded/cased deferred/gift-card sale must be refused");
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "payment_method",
                    ..
                }
            ),
            "{stored:?}: expected Validation on `payment_method`, got {err:?}"
        );
        let fetched = repo.get_sale(&sale.id).unwrap().unwrap();
        assert_eq!(fetched.status, SaleStatus::Active, "{stored:?}");
        assert_eq!(fetched.version, sale.version, "{stored:?}: version moved");

        repo.update_sale_status(&sale.id, SaleStatus::Voided)
            .unwrap_or_else(|e| panic!("{stored:?}: voiding the open bill stays legal: {e:?}"));
    }
}
