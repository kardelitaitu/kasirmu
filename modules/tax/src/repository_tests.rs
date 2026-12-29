use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_tax_rate(
    conn: &Connection,
    id: &str,
    name: &str,
    rate_bps: i64,
    is_default: bool,
    is_active: bool,
) {
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_active) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![id, name, rate_bps, is_default as i64, is_active as i64],
    )
    .unwrap();
}

#[test]
fn get_tax_rate_returns_none_for_missing() {
    let conn = fresh();
    let repo = TaxRepository::new(&conn);
    assert!(repo.get_tax_rate("nope").unwrap().is_none());
}

#[test]
fn get_tax_rate_roundtrip() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "VAT", 2100, true, true);
    let repo = TaxRepository::new(&conn);

    let rate = repo.get_tax_rate("t-1").unwrap().unwrap();
    assert_eq!(rate.name, "VAT");
    assert_eq!(rate.rate_bps, 2100);
    assert!(rate.is_default);
    // is_inclusive parsed successfully (bool field roundtrips)
}

#[test]
fn get_tax_rate_filters_inactive() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "Archived", 1000, false, false);
    let repo = TaxRepository::new(&conn);
    // TAX-03: archived rates should be hidden
    assert!(repo.get_tax_rate("t-1").unwrap().is_none());
}

#[test]
fn list_tax_rates_empty() {
    let conn = fresh();
    let repo = TaxRepository::new(&conn);
    assert_eq!(
        repo.list_tax_rates().unwrap(),
        [] as [foundation::TaxRate; 0]
    );
}

#[test]
fn list_tax_rates_returns_only_active() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "Active Tax", 1000, false, true);
    seed_tax_rate(&conn, "t-2", "Archived Tax", 2000, false, false);
    let repo = TaxRepository::new(&conn);

    let rates = repo.list_tax_rates().unwrap();
    assert_eq!(rates.len(), 1);
    assert_eq!(rates[0].name, "Active Tax");
}

#[test]
fn list_tax_rates_ordered_by_name() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "Zebra Tax", 1000, false, true);
    seed_tax_rate(&conn, "t-2", "Alpha Tax", 2000, false, true);
    let repo = TaxRepository::new(&conn);

    let rates = repo.list_tax_rates().unwrap();
    assert_eq!(rates.len(), 2);
    assert_eq!(rates[0].name, "Alpha Tax");
    assert_eq!(rates[1].name, "Zebra Tax");
}

// ── P3.2/P3.5: the repository is namespace-checked ──────────────────────

/// The wrap must not have widened the module's reach: its own table passes the
/// ownership check, a foreign table through the same handle is refused.
#[test]
fn the_repository_is_scoped_to_its_own_namespace() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    let ns = NamespacedStore::new(Store::new(&conn), ModuleId("tax"), Grants::none());

    ns.own()
        .query("SELECT 1 FROM tax_rates", [], |row| row.get::<_, i64>(0))
        .expect("tax must be allowed to read tax_rates");

    let err = ns
        .own()
        .query("SELECT 1 FROM sales", [], |row| row.get::<_, i64>(0))
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "expected Foreign on sales, got {err:?}"
    );
}

/// `get_tax_rate` returns the row the id names, not merely the
/// first active row: with two active rates present, each id
/// resolves to its own row and an unknown id still reads as
/// `None`. Mutation-proven: dropping the id predicate from the
/// query previously survived (every earlier fixture held at
/// most one active row).
#[test]
fn get_tax_rate_resolves_the_named_row_among_active_rates() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "Alpha", 500, false, true);
    seed_tax_rate(&conn, "t-2", "Beta", 2100, true, true);
    let repo = TaxRepository::new(&conn);

    let beta = repo.get_tax_rate("t-2").unwrap().unwrap();
    assert_eq!(
        (beta.id.as_str(), beta.name.as_str(), beta.rate_bps),
        ("t-2", "Beta", 2100)
    );
    let alpha = repo.get_tax_rate("t-1").unwrap().unwrap();
    assert_eq!(
        (alpha.id.as_str(), alpha.name.as_str(), alpha.rate_bps),
        ("t-1", "Alpha", 500)
    );
    assert!(
        repo.get_tax_rate("t-ghost").unwrap().is_none(),
        "unknown id must not resolve to another active rate"
    );
}

/// `get_tax_rate` and `list_tax_rates` project every stored column
/// onto its own field: a row seeded with distinct created/updated
/// stamps and both flags set reads back exactly, through both
/// doors. Mutation-proven: swapping the created/updated column
/// indices in either query previously survived (every earlier
/// fixture carried equal or default stamps).
#[test]
fn get_and_list_project_every_column_unswapped() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO tax_rates
             (id, name, rate_bps, is_default, is_inclusive, is_active,
              created_at, updated_at)
         VALUES ('t-full', 'Full', 825, 1, 1, 1,
                 '2026-01-02T03:04:05Z', '2026-11-12T13:14:15Z')",
        [],
    )
    .unwrap();
    let repo = TaxRepository::new(&conn);

    let expected = (
        "t-full",
        "Full",
        825,
        true,
        true,
        "2026-01-02T03:04:05Z",
        "2026-11-12T13:14:15Z",
    );
    let got = repo.get_tax_rate("t-full").unwrap().unwrap();
    assert_eq!(
        (
            got.id.as_str(),
            got.name.as_str(),
            got.rate_bps,
            got.is_default,
            got.is_inclusive,
            got.created_at.as_str(),
            got.updated_at.as_str(),
        ),
        expected,
        "get_tax_rate must project every column unswapped"
    );

    let listed = repo.list_tax_rates().unwrap();
    assert_eq!(listed.len(), 1);
    let row = &listed[0];
    assert_eq!(
        (
            row.id.as_str(),
            row.name.as_str(),
            row.rate_bps,
            row.is_default,
            row.is_inclusive,
            row.created_at.as_str(),
            row.updated_at.as_str(),
        ),
        expected,
        "list_tax_rates must project every column unswapped"
    );
}
