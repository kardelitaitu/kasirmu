use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

#[test]
fn get_tax_rate_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_active) VALUES ('t-1', 'VAT', 2100, 1, 1)",
        [],
    )
    .unwrap();
    let rate = TaxService::get_tax_rate(&conn, "t-1").unwrap().unwrap();
    assert_eq!(rate.name, "VAT");
}

#[test]
fn get_tax_rate_missing_returns_none() {
    let conn = fresh();
    assert!(TaxService::get_tax_rate(&conn, "nope").unwrap().is_none());
}

#[test]
fn list_tax_rates_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_active) VALUES ('t-1', 'Tax', 500, 0, 1)",
        [],
    )
    .unwrap();
    // A second active row with both money flags set: the service list
    // must carry every active rate (not a truncated prefix), in name
    // order, with the flags unswapped. Mutation-proven: truncating
    // the delegated list to one row previously survived.
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active) VALUES ('t-2', 'Zulu Tax', 1100, 1, 1, 1)",
        [],
    )
    .unwrap();
    let rates = TaxService::list_tax_rates(&conn).unwrap();
    assert_eq!(rates.len(), 2);
    assert_eq!(rates[0].name, "Tax");
    assert!(!rates[0].is_default && !rates[0].is_inclusive);
    assert_eq!(rates[1].name, "Zulu Tax");
    assert!(rates[1].is_default && rates[1].is_inclusive);
}

/// The service facade resolves a rate id exactly, like the
/// repository it delegates to: a padded spelling of a real id
/// reads as missing, never trimmed into the row it almost names
/// (resolving it would hand a caller the default/inclusive rate
/// under an identity nobody authored, repricing from it).
/// Mutation round 2026-12-31 (agent3 slice B): trimming the id
/// in the facade survived — the exactness pin sat only on the
/// repository door below it.
#[test]
fn get_tax_rate_does_not_trim_a_padded_id_into_the_row() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_active) VALUES ('t-1', 'VAT', 1100, 1, 1)",
        [],
    )
    .unwrap();

    assert!(TaxService::get_tax_rate(&conn, "t-1").unwrap().is_some());
    assert!(TaxService::get_tax_rate(&conn, " t-1").unwrap().is_none());
    assert!(TaxService::get_tax_rate(&conn, "t-1 ").unwrap().is_none());
}
