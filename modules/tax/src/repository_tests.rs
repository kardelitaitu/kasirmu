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

/// Stored `is_default`/`is_inclusive` outside {0, 1} (the 20261229
/// CHECK refuses such a row at write, so this is tampered/restored
/// material) must refuse, never project as true via `!= 0`:
/// `is_inclusive` decides whether tax is extracted from or added
/// to the price, and `is_default` disagrees with the SQL
/// `is_default = 1` selectors elsewhere, so a corrupt 2/-1 would
/// silently reprice sales through this door.
#[test]
fn non_boolean_tax_flags_refuse_on_get_and_list() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "VAT", 1100, false, true);
    let repo = TaxRepository::new(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for field in ["is_default", "is_inclusive"] {
        for bad in [2_i64, -1] {
            conn.execute(
                &format!(
                    "UPDATE tax_rates SET is_default = 0, is_inclusive = 0, \
                     {field} = ?1 WHERE id = 't-1'"
                ),
                rusqlite::params![bad],
            )
            .unwrap();
            let err = repo.get_tax_rate("t-1").unwrap_err();
            assert!(
                matches!(&err, TaxError::Validation { field: f, .. } if *f == field),
                "stored {field}={bad} must refuse on get, got {err:?}"
            );
            let err = repo.list_tax_rates().unwrap_err();
            assert!(
                matches!(&err, TaxError::Validation { field: f, .. } if *f == field),
                "stored {field}={bad} must refuse on list, got {err:?}"
            );
        }
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    conn.execute(
        "UPDATE tax_rates SET is_default = 1, is_inclusive = 0 WHERE id = 't-1'",
        [],
    )
    .unwrap();
    let rate = repo.get_tax_rate("t-1").unwrap().unwrap();
    assert!(rate.is_default && !rate.is_inclusive);
}

/// Stored `rate_bps` outside the authoring bound `0..=1_000_000`
/// (TAX-04) must refuse on both repository doors, never vend a rate
/// the authoring door would reject: the schema CHECK only floors
/// the column at 0, so a foreign/sync writer can store an extreme
/// positive rate without tripping any constraint, and a negative
/// rate arrives via tampered/restored material. A consumer pricing
/// from such a row would charge tax at a rate nobody authored
/// (or negate it), the same repricing class `exact_bool` refuses
/// for the flag columns. The bound endpoints themselves are legal
/// rates and must still read back.
#[test]
fn out_of_bound_stored_rate_bps_refuses_on_get_and_list() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "VAT", 1100, false, true);
    let repo = TaxRepository::new(&conn);
    // The schema CHECK (rate_bps >= 0) refuses planting a negative
    // row; bypass it to prove the door still refuses a tampered one.
    // The over-ceiling values need no bypass: no CHECK caps them.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [-1_i64, 1_000_001, i64::MAX] {
        conn.execute(
            "UPDATE tax_rates SET rate_bps = ?1 WHERE id = 't-1'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo.get_tax_rate("t-1").unwrap_err();
        assert!(
            matches!(&err, TaxError::Validation { field: f, .. } if *f == "rate_bps"),
            "stored rate_bps={bad} must refuse on get, got {err:?}"
        );
        let err = repo.list_tax_rates().unwrap_err();
        assert!(
            matches!(&err, TaxError::Validation { field: f, .. } if *f == "rate_bps"),
            "stored rate_bps={bad} must refuse on list, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    for legal in [0_i64, 1_000_000] {
        conn.execute(
            "UPDATE tax_rates SET rate_bps = ?1 WHERE id = 't-1'",
            rusqlite::params![legal],
        )
        .unwrap();
        assert_eq!(repo.get_tax_rate("t-1").unwrap().unwrap().rate_bps, legal);
        assert_eq!(repo.list_tax_rates().unwrap()[0].rate_bps, legal);
    }
}

/// The repository resolves a rate id exactly, like the core store
/// door it mirrors: a padded spelling of a real id is a different
/// identity and reads as missing, never trimmed into the row it
/// almost names (resolving it would hand a caller a tax rate under
/// an identity nobody authored). Mutation round 2026-12-31
/// (agent3 slice B): trimming the id before the lookup survived.
#[test]
fn get_tax_rate_does_not_trim_a_padded_id_into_the_row() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "VAT", 1100, true, true);
    let repo = TaxRepository::new(&conn);

    assert!(repo.get_tax_rate("t-1").unwrap().is_some());
    assert!(repo.get_tax_rate(" t-1").unwrap().is_none());
    assert!(repo.get_tax_rate("t-1 ").unwrap().is_none());
}

/// `list_tax_rates` projects `is_default` and `is_inclusive` onto
/// their own fields, in both polarities: `is_inclusive` decides
/// whether tax is extracted from or added to the price and
/// `is_default` decides which rate a sale falls back to, so a
/// swapped projection reprices sales through the list door.
/// Mutation round 2026-12-31 (agent3 slice B): swapping the two
/// flag projections in the list query survived — every earlier
/// list fixture carried equal flags per row (the get door was
/// already pinned by the corrupt-flag test's closing read).
#[test]
fn list_tax_rates_projects_default_and_inclusive_unswapped() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO tax_rates
             (id, name, rate_bps, is_default, is_inclusive, is_active)
         VALUES ('t-def', 'Alpha Default', 1100, 1, 0, 1),
                ('t-inc', 'Beta Inclusive', 900, 0, 1, 1)",
        [],
    )
    .unwrap();
    let repo = TaxRepository::new(&conn);

    let rates = repo.list_tax_rates().unwrap();
    assert_eq!(rates.len(), 2);
    assert_eq!(rates[0].id, "t-def");
    assert!(
        rates[0].is_default && !rates[0].is_inclusive,
        "default-only row must list as default, not inclusive"
    );
    assert_eq!(rates[1].id, "t-inc");
    assert!(
        !rates[1].is_default && rates[1].is_inclusive,
        "inclusive-only row must list as inclusive, not default"
    );
}

/// Stored `is_active` outside {0, 1} must refuse on both repository
/// doors, never silently hide the rate: the SQL `is_active = 1`
/// filter treats a tampered/restored 2 or -1 exactly like an
/// archived row, so a corrupt DEFAULT rate would vanish from every
/// read and sales would fall back untaxed with no error anywhere —
/// while the sibling flags `is_default`/`is_inclusive` already
/// refuse the same corruption via `exact_bool`. A genuinely
/// archived row (0) stays hidden, and its other columns are not
/// projected, so garbage parked on a retired row cannot block the
/// live listing either.
#[test]
fn non_boolean_is_active_refuses_on_get_and_list_instead_of_hiding_rate() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "VAT", 1100, true, true);
    seed_tax_rate(&conn, "t-arch", "Old VAT", 500, false, false);
    // Garbage on the archived row only: hidden rows are not
    // projected, so this must not refuse the live reads below.
    conn.execute(
        "UPDATE tax_rates SET rate_bps = 9999999 WHERE id = 't-arch'",
        [],
    )
    .unwrap();
    let repo = TaxRepository::new(&conn);
    assert_eq!(repo.list_tax_rates().unwrap().len(), 1);

    // The 20261229 boolean CHECK refuses planting a corrupt row;
    // bypass it to prove the door still refuses a tampered one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE tax_rates SET is_active = ?1 WHERE id = 't-1'",
            rusqlite::params![bad],
        )
        .unwrap();
        let err = repo.get_tax_rate("t-1").unwrap_err();
        assert!(
            matches!(&err, TaxError::Validation { field, .. } if *field == "is_active"),
            "stored is_active={bad} must refuse on get, got {err:?}"
        );
        let err = repo.list_tax_rates().unwrap_err();
        assert!(
            matches!(&err, TaxError::Validation { field, .. } if *field == "is_active"),
            "stored is_active={bad} must refuse on list, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    conn.execute("UPDATE tax_rates SET is_active = 1 WHERE id = 't-1'", [])
        .unwrap();
    let rate = repo.get_tax_rate("t-1").unwrap().unwrap();
    assert!(rate.is_default);
    let rates = repo.list_tax_rates().unwrap();
    assert_eq!(rates.len(), 1, "archived row stays hidden");
    assert_eq!(rates[0].id, "t-1");
}

/// Duplicate display names are legal (scoped/windowed variants of
/// one rate share a name), so name alone cannot order the list:
/// ties break by id, making the listing deterministic instead of
/// depending on insertion/rowid order the query never promised.
/// Seeded in reverse id order so insertion order and the pinned
/// order disagree; an archived same-name row stays hidden.
#[test]
fn list_tax_rates_breaks_name_ties_by_id() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-b", "VAT", 1100, false, true);
    seed_tax_rate(&conn, "t-a", "VAT", 1000, false, true);
    seed_tax_rate(&conn, "t-c", "VAT", 1200, false, false);
    seed_tax_rate(&conn, "t-z", "Alpha", 500, false, true);
    let repo = TaxRepository::new(&conn);

    let ids: Vec<String> = repo
        .list_tax_rates()
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, vec!["t-z", "t-a", "t-b"]);
}

/// Type-variant stored `is_active` refuses as the same typed
/// `Validation` the integer spellings (2/-1) get, on both
/// repository doors: a TEXT `'active'`, a REAL 1.5, or a BLOB
/// survives the column affinity unnormalised, and projecting it
/// through an `i64` read used to surface an opaque `Db`
/// conversion error naming neither the field nor the rate —
/// while the SQL `is_active = 1` doors elsewhere hide the row
/// entirely, so this refusal is the operator's only signal that
/// the rate vanished rather than never existed.
#[test]
fn type_variant_is_active_refuses_as_validation_on_get_and_list() {
    let conn = fresh();
    seed_tax_rate(&conn, "t-1", "VAT", 1100, true, true);
    let repo = TaxRepository::new(&conn);
    assert!(repo.get_tax_rate("t-1").unwrap().is_some());

    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in ["'active'", "1.5", "x'01'"] {
        conn.execute(
            &format!("UPDATE tax_rates SET is_active = {bad} WHERE id = 't-1'"),
            [],
        )
        .unwrap();
        let err = repo.get_tax_rate("t-1").unwrap_err();
        assert!(
            matches!(&err, TaxError::Validation { field, .. } if *field == "is_active"),
            "stored is_active={bad} must refuse on get naming the field, got {err:?}"
        );
        let err = repo.list_tax_rates().unwrap_err();
        assert!(
            matches!(&err, TaxError::Validation { field, .. } if *field == "is_active"),
            "stored is_active={bad} must refuse on list naming the field, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    conn.execute("UPDATE tax_rates SET is_active = 1 WHERE id = 't-1'", [])
        .unwrap();
    assert!(
        repo.get_tax_rate("t-1").unwrap().is_some(),
        "restored boolean reads again"
    );
}
