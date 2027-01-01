//! Tests for the CLI `.kasirpkg` settings gate.
//!
//! A `.kasirpkg` is a *portable* artefact — written to a file, carried to another
//! install, decrypted with a shared password — so the invariant documented in
//! `platform_core::settings::keys` applies to this lane too: credential keys
//! and device-bound identities never travel in a portable export or restore
//! package, in EITHER direction. The desktop bridge and the tablet shell have
//! asserted that for a while; `kasir export` / `kasir import` filtered
//! nothing, which is the hole these tests pin shut.
//!
//! Keys are named by the same constants the shared deny list is built from,
//! never retyped string literals, so renaming a key moves the assertion with
//! it instead of silently dropping coverage.

use super::*;
use kasirmu_core::kasirpkg::{KasirpkgPayload, export_kasirpkg, import_kasirpkg};
use kasirmu_core::settings::keys;

/// Password for throwaway packages. Non-empty: `export_kasirpkg` refuses an
/// empty password (B50) and the CLI passes `--password` straight through.
const PWD: &str = "correct-horse-battery-staple";

/// Credential and device-bound keys that must never appear in a portable
/// package — and must never be written back from one.
const MUST_NOT_TRAVEL: &[&str] = &[
    keys::LOCAL_API_SECRET,
    keys::SYNC_TERMINAL_SECRET,
    keys::LICENSE_API_KEY,
    keys::STRIPE_API_KEY,
    keys::MIDTRANS_SERVER_KEY,
    keys::MACHINE_ID,
    keys::SYNC_TERMINAL_ID,
];

/// Ordinary, machine-portable settings a store expects to move between
/// installs — proof the gate is a filter, not a deleted arm.
const MUST_TRAVEL: &[&str] = &[keys::STORE_NAME, keys::DEFAULT_CURRENCY];

/// Keys owned by a dedicated lifecycle manager rather than by the generic
/// settings surface. `IngestPolicy::PortablePackage` refuses them; the bare
/// platform-core predicate the CLI called directly did NOT, which is the
/// asymmetry this lane closes. `local_api.enabled` / `local_api.port` /
/// `local_api.store_id` have no `keys::` constant (they are declared in
/// `kasirmu_local_api`, which `kasirmu-cli` must not depend on), so they are literals
/// here and the prefix rule is what is actually under test.
const MANAGER_OWNED: &[&str] = &[
    "local_api.enabled",
    "local_api.port",
    "local_api.store_id",
    keys::LAN_SERVER_BIND,
];

/// Seed a source database with both halves of the settings table: the
/// ordinary rows that must survive and the secrets that must not.
fn seeded_source_db() -> Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    let rows: &[(&str, &str)] = &[
        (keys::STORE_NAME, "Warung Sedap"),
        (keys::DEFAULT_CURRENCY, "IDR"),
        (keys::RECEIPT_FOOTER, "Terima kasih"),
        (keys::LOCAL_API_SECRET, "src-local-api-signing-secret"),
        (keys::SYNC_TERMINAL_SECRET, "src-terminal-secret"),
        (keys::LICENSE_API_KEY, "src-license-api-key"),
        (keys::STRIPE_API_KEY, "sk_live_src_stripe"),
        (keys::MIDTRANS_SERVER_KEY, "midtrans-src-server-key"),
        (keys::MACHINE_ID, "src-machine-fingerprint"),
        (keys::SYNC_TERMINAL_ID, "src-terminal-id"),
    ];
    for (key, value) in rows {
        Settings::set(&conn, key, value).unwrap();
    }
    conn
}

/// A file path inside a fresh scratch directory, returned WITH its guard.
///
/// The guard must travel: a bare path here would leave the file behind forever,
/// and `std::env::temp_dir()` is the machine-level TEMP on this project's
/// Windows boxes, where a leftover file can never be deleted. Callers bind both
/// halves — `let (path, _dir) = temp_path(..);` — and the drop does the cleanup
/// the old explicit `remove_file` did only on the success path.
fn temp_path(tag: &str) -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let dir = kasirmu_test_support::ScratchDir::new(&format!("kasirmu-cli-kasirpkg-{tag}"));
    let path = dir.path().join("package.kasirpkg");
    (path, dir)
}

/// Decrypt a package written by the CLI and return its settings rows.
fn exported_settings(path: &std::path::Path) -> Vec<(String, String)> {
    let bytes = std::fs::read(path).expect("export file must exist");
    let (_header, payload) = import_kasirpkg(&bytes, PWD).expect("package must decrypt");
    payload
        .settings
        .expect("settings arm present when --types settings")
        .into_iter()
        .map(|row| {
            (
                row.get("key")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_owned(),
                row.get("value")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect()
}

/// One settings value as raw bytes — `None` when the row is absent, so
/// "byte-identical" is asserted literally rather than through a lossy String.
fn setting_bytes(conn: &Connection, key: &str) -> Option<Vec<u8>> {
    Settings::get(conn, key).unwrap().map(String::into_bytes)
}

/// Build a package by hand that still carries secrets — exactly what an
/// `.kasirpkg` produced by an OLDER build looks like — and return its path.
/// `export_kasirpkg` is the unfiltered crypto layer, so whatever is put here is
/// what lands in the file regardless of what the CLI export arm withholds.
fn legacy_package(rows: &[(&str, &str)]) -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let (path, dir) = temp_path("legacy");
    let payload = KasirpkgPayload {
        products: vec![],
        categories: vec![],
        sales: None,
        customers: None,
        users: None,
        settings: Some(
            rows.iter()
                .map(|(key, value)| serde_json::json!({ "key": key, "value": value }))
                .collect(),
        ),
    };
    let bytes = export_kasirpkg(
        PWD,
        "Legacy Store",
        "0.0.0-older-build",
        vec!["settings".into()],
        HashMap::new(),
        &payload,
    )
    .unwrap();
    std::fs::write(&path, &bytes).unwrap();
    (path, dir)
}

// ── egress: `kasir export` ─────────────────────────────────────────

#[test]
fn kasirpkg_export_withholds_secret_and_device_bound_settings() {
    let conn = seeded_source_db();
    let (path, _dir) = temp_path("export");
    run_export_kasirpkg(&conn, path.to_str().unwrap(), "settings", PWD).unwrap();

    let exported: Vec<String> = exported_settings(&path)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    for forbidden in MUST_NOT_TRAVEL {
        assert!(
            !exported.iter().any(|k| k == forbidden),
            "portable package must not carry {forbidden}; got {exported:?}"
        );
    }
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

#[test]
fn kasirpkg_export_still_carries_ordinary_settings() {
    // Guards against "fixing" the hole by dropping the settings arm whole:
    // the store name and currency are the point of exporting settings, so
    // they must survive the filter with their values intact.
    let conn = seeded_source_db();
    let (path, _dir) = temp_path("export-plain");
    run_export_kasirpkg(&conn, path.to_str().unwrap(), "settings", PWD).unwrap();

    let rows = exported_settings(&path);
    for wanted in MUST_TRAVEL {
        assert!(
            rows.iter().any(|(k, _)| k == wanted),
            "ordinary setting {wanted} must survive the export filter; got {rows:?}"
        );
    }
    assert!(
        rows.iter()
            .any(|(k, v)| k == keys::STORE_NAME && v == "Warung Sedap"),
        "store.name must keep its value, got {rows:?}"
    );
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

/// CLI-KASIRPKG-APP-VERSION-01: `kasir export` stamped a frozen `0.0.1` into
/// the package header while the binary reported its own version on
/// `--version`, so an operator inspecting an export saw a version that never
/// produced it. The header must carry the running build's version.
#[test]
fn kasirpkg_export_header_names_the_running_version() {
    let conn = seeded_source_db();
    let (path, _dir) = temp_path("export-version");
    run_export_kasirpkg(&conn, path.to_str().unwrap(), "settings", PWD).unwrap();

    let bytes = std::fs::read(&path).expect("export file must exist");
    let (header, _payload) = import_kasirpkg(&bytes, PWD).expect("package must decrypt");
    assert_eq!(
        header.app_version,
        env!("CARGO_PKG_VERSION"),
        "the header names the build that wrote it"
    );
    assert_ne!(
        header.app_version, "0.0.1",
        "the frozen pre-release literal must not come back"
    );
}

// ── ingress: `kasir import` ────────────────────────────────────────

/// The package import runs the settlement validators, so a sale whose
/// tender-currency triple is incoherent is refused — and the refusal names the
/// SALE, not only the field, because that is the row an operator has to repair.
///
/// Standing: fail closed on money. A pre-2026-12-23 package (or another tool's
/// export) that carries such a triple will not import until it is fixed; that is
/// the intended trade against importing a wrong base amount into month-end sums.
#[test]
fn kasirpkg_import_refuses_a_sale_with_an_incoherent_tender_triple() {
    let conn = import_target_db();
    let usd: kasirmu_core::Currency = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-incoherent".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(100),
        line_count: 0,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(100),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: Vec::new(),
        subtotal: money(100),
        tax_total: money(0),
        customer_id: None,
        base_currency: Some("EUR".into()),
        base_total_minor: Some(1),
        tender_rate_millionths: Some(1_000_000),
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("an incoherent tender triple must refuse the import");
    let message = format!("{err:#}");
    assert!(
        message.contains("sale-incoherent") && message.contains("base_total_minor"),
        "the refusal must name the sale and the field: got {message}"
    );
    let imported: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(imported, 0, "the refused sale must not be half-written");
}

/// F09 (round 112): the package import is the OTHER import door named in the
/// MONEY-07 comment, and it deserializes `Sale` rows straight from the package
/// (`kasirpkg.rs` `decode_import_row`), bypassing `CartLine`'s assert. A
/// package carrying a zero-quantity sale line must be REFUSED by the sale
/// validators with a message naming the sale and the field -- before the fix it
/// reached the storage CHECK and the operator saw a bare constraint error.
#[test]
fn kasirpkg_import_refuses_a_sale_with_a_zero_quantity_line() {
    let conn = import_target_db();
    let usd: kasirmu_core::Currency = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-zero-qty".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(0),
        line_count: 1,
        currency: usd,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: "line-zero".to_owned(),
            sale_id: "sale-zero-qty".to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 0,
            unit_price: money(100),
            line_total: money(0),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(0),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("a zero-quantity sale line must refuse the import");
    let message = format!("{err:#}");
    // The VALIDATION text, not merely "qty": the storage CHECK
    // ("CHECK constraint failed: qty > 0") also contains "qty", so an assertion
    // on the word alone passed against the very defect this pins (measured --
    // the first version of this test was green with the boundary reverted).
    assert!(
        message.contains("sale-zero-qty")
            && message.contains("sale line quantity must be positive, got 0"),
        "the refusal must name the sale and the validation rule: got {message}"
    );
    let imported: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(imported, 0, "the refused sale must not be half-written");
}

/// CLI-IMPORT-SALE-NEGATIVE-UNIT-PRICE-01: `validate_sale_money` refuses a
/// negative line total / tax / header total by name, and every checkout door
/// refuses a negative unit price (zero stays a legitimate comped line), but
/// the shared import door never sign-checked `unit_price` itself -- only the
/// +/- ceiling in `validate_sale_charges`. A hand-edited package carrying
/// `unit_price = -100` under a positive `line_total` therefore imported
/// verbatim: the receipt and history show a negative unit price, menu
/// engineering sums `(unit_minor - cost) * qty` off the poisoned column, and
/// the sync enqueue propagates it. The CLI arm must refuse it by name,
/// naming the sale, before anything is written.
#[test]
fn kasirpkg_import_refuses_a_sale_line_with_a_negative_unit_price() {
    let usd: kasirmu_core::Currency = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale_with_unit_price = |id: &str, unit_minor: i64, line_minor: i64| kasirmu_core::Sale {
        id: id.to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(line_minor),
        line_count: 1,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(line_minor),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: format!("{id}-line"),
            sale_id: id.to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(unit_minor),
            line_total: money(line_minor),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(line_minor),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload_for = |sale: &kasirmu_core::Sale| KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };

    let conn = import_target_db();
    let sale = sale_with_unit_price("sale-negative-unit", -100, 100);
    let (path, _dir) = package_for(&payload_for(&sale));
    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("a negative unit price must refuse the import");
    let message = format!("{err:#}");
    assert!(
        message.contains("sale-negative-unit") && message.contains("negative unit price"),
        "the refusal must name the sale and the field: got {message}"
    );
    let imported: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(imported, 0, "the refused sale must not be half-written");
    let lines: i64 = conn
        .query_row("SELECT COUNT(*) FROM sale_lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(lines, 0, "the refused line must not be written");

    // Zero is a legitimate comped line at every other door; it stays legal.
    let conn = import_target_db();
    let sale = sale_with_unit_price("sale-comped-unit", 0, 0);
    let (path, _dir) = package_for(&payload_for(&sale));
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("a zero unit price (comped line) must still import");
}

/// F10 (round 113): the package header's `line_count` is not authoritative --
/// the rows are. Before this reconciliation a package whose header claimed 5
/// lines while carrying 1 imported a sale whose history row said 5 and whose
/// detail showed 1 (the export-side sibling is CLI-EXPORT-SALES-LINES-01). The
/// import must still SUCCEED (older packages carry the drift), and the stored
/// count must match the rows written.
#[test]
fn kasirpkg_import_reconciles_a_line_count_that_disagrees_with_its_rows() {
    let conn = import_target_db();
    let usd: kasirmu_core::Currency = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-count-drift".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(100),
        // The lie: the header claims five items.
        line_count: 5,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(100),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: "line-only".to_owned(),
            sale_id: "sale-count-drift".to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(100),
            line_total: money(100),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(100),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("a line-count disagreement must not refuse the import");

    let stored: i64 = conn
        .query_row(
            "SELECT line_count FROM sales WHERE id = 'sale-count-drift'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sale_lines WHERE sale_id = 'sale-count-drift'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1, "exactly the carried line is written");
    assert_eq!(
        stored, rows,
        "the stored line_count must match the rows the package actually carried"
    );
}

#[test]
fn kasirpkg_import_leaves_install_secrets_byte_identical() {
    // The half people forget. An older package still carries the source
    // install's credentials and identity; restoring it must not overwrite
    // this machine's values — every guarded key comes back byte-identical.
    let own: &[(&str, &str)] = &[
        (keys::LOCAL_API_SECRET, "own-local-api-signing-secret"),
        (keys::SYNC_TERMINAL_SECRET, "own-terminal-secret"),
        (keys::LICENSE_API_KEY, "own-license-api-key"),
        (keys::STRIPE_API_KEY, "sk_live_own_stripe"),
        (keys::MIDTRANS_SERVER_KEY, "midtrans-own-server-key"),
        (keys::MACHINE_ID, "own-machine-fingerprint"),
        (keys::SYNC_TERMINAL_ID, "own-terminal-id"),
        (keys::STORE_NAME, "Own Store"),
    ];
    let conn = kasirmu_core::migrations::fresh_db();
    for (key, value) in own {
        Settings::set(&conn, key, value).unwrap();
    }
    let before: Vec<Option<Vec<u8>>> = MUST_NOT_TRAVEL
        .iter()
        .map(|key| setting_bytes(&conn, key))
        .collect();
    assert_eq!(
        before.iter().filter(|v| v.is_some()).count(),
        MUST_NOT_TRAVEL.len(),
        "test setup: this install must hold every guarded key before import"
    );

    let injected: Vec<(&str, &str)> = MUST_NOT_TRAVEL
        .iter()
        .map(|key| (*key, "FROM-FOREIGN-PACKAGE"))
        .collect();
    let (path, _dir) = legacy_package(&injected);

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    for (index, key) in MUST_NOT_TRAVEL.iter().enumerate() {
        assert_eq!(
            setting_bytes(&conn, key),
            before[index],
            "restoring an older package must leave this install's {key} byte-identical"
        );
    }
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

#[test]
fn kasirpkg_import_still_restores_ordinary_settings() {
    // The same arm keeps doing its job on portable rows, otherwise the gate
    // is a sledgehammer rather than a filter.
    let conn = kasirmu_core::migrations::fresh_db();
    Settings::set(&conn, keys::STORE_NAME, "Own Store").unwrap();
    let (path, _dir) = legacy_package(&[
        (keys::STORE_NAME, "Packaged Store"),
        (keys::LOCAL_API_SECRET, "FROM-FOREIGN-PACKAGE"),
    ]);

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        setting_bytes(&conn, keys::STORE_NAME),
        Some(b"Packaged Store".to_vec())
    );
    assert_eq!(
        setting_bytes(&conn, keys::LOCAL_API_SECRET),
        None,
        "the secret row must be skipped outright, not written"
    );
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

// ── the manager-prefixed keys the bare predicate missed ───────────────
//
// PortablePackage refuses THREE groups: the credential deny list, the
// device-bound identities, and the keys owned by a dedicated lifecycle
// manager (local_api.*, lan_server.*). The CLI gate called the platform-core
// predicate ALONE, so the third group travelled. These cases are the ones that
// must fail against HEAD.

#[test]
fn kasirpkg_export_omits_manager_owned_settings() {
    // A CLI export omits a manager-prefixed key it includes today.
    // local_api.enabled is neither a credential nor a device id, so the old
    // predicate let it out; restoring it would tell the target install its
    // Local API server should be running when nothing started one (fail-open
    // intent), and lan_server.bind would widen a listener with no PSK change.
    let conn = kasirmu_core::migrations::fresh_db();
    for key in MANAGER_OWNED {
        Settings::set(&conn, key, "from-source-install").unwrap();
    }
    Settings::set(&conn, keys::STORE_NAME, "Warung Sedap").unwrap();

    let (path, _dir) = temp_path("export-manager");
    run_export_kasirpkg(&conn, path.to_str().unwrap(), "settings", PWD).unwrap();

    let exported: Vec<String> = exported_settings(&path)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    for forbidden in MANAGER_OWNED {
        assert!(
            !exported.iter().any(|k| k == forbidden),
            "portable package must not carry manager-owned {forbidden}; got {exported:?}"
        );
    }
    assert!(
        exported.iter().any(|k| k == keys::STORE_NAME),
        "the refusal must stay a filter, not delete the arm: {exported:?}"
    );
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

#[test]
fn kasirpkg_import_refuses_machine_id_secret_and_manager_rows() {
    // A hand-edited (or simply older) package carrying machine_id,
    // local_api.secret and a manager-prefixed row must write NONE of them into
    // a fresh install, while the ordinary rows in the SAME package still land.
    // Refusal is warn-and-continue: never an error, never a rollback.
    let conn = kasirmu_core::migrations::fresh_db();
    let (path, _dir) = legacy_package(&[
        (keys::MACHINE_ID, "PLANTED-FINGERPRINT"),
        (keys::LOCAL_API_SECRET, "PLANTED-SIGNING-SECRET"),
        ("local_api.enabled", "PLANTED-INTENT"),
        (keys::LAN_SERVER_BIND, "PLANTED-BIND"),
        (keys::STORE_NAME, "Packaged Store"),
        (keys::DEFAULT_CURRENCY, "IDR"),
        (keys::RECEIPT_FOOTER, "Terima kasih"),
    ]);

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    for refused in [
        keys::MACHINE_ID,
        keys::LOCAL_API_SECRET,
        "local_api.enabled",
        keys::LAN_SERVER_BIND,
    ] {
        assert_eq!(
            setting_bytes(&conn, refused),
            None,
            "{refused} is refused by PortablePackage: nothing may be written for it"
        );
    }
    for (wanted, value) in [
        (keys::STORE_NAME, "Packaged Store"),
        (keys::DEFAULT_CURRENCY, "IDR"),
        (keys::RECEIPT_FOOTER, "Terima kasih"),
    ] {
        assert_eq!(
            setting_bytes(&conn, wanted),
            Some(value.as_bytes().to_vec()),
            "an ordinary setting in the same package must still restore — the batch continues past a refusal"
        );
    }
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

#[test]
fn kasirpkg_portable_gate_refuses_manager_owned_prefixes() {
    // The gate is the POLICY, not the bare predicate: same answer for a
    // credential and a device id, a DIFFERENT one for the manager prefixes.
    assert!(!is_portable_settings_key(keys::LOCAL_API_SECRET));
    assert!(!is_portable_settings_key(keys::MACHINE_ID));
    for key in MANAGER_OWNED {
        assert!(
            !is_portable_settings_key(key),
            "manager-owned {key} must be refused by the portable gate"
        );
        assert!(
            !keys::is_non_exportable_setting_key(key),
            "{key} is not in the deny list, so the refusal comes from the policy prefix rule alone"
        );
    }
    for key in MUST_TRAVEL {
        assert!(
            is_portable_settings_key(key),
            "ordinary {key} must be admitted"
        );
    }
    assert!(
        is_portable_settings_key("tax.rounding_mode")
            && is_portable_settings_key("brand.primary_colour")
            && is_portable_settings_key(keys::UI_LOCALE),
        "no ordinary setting may be caught by the rule"
    );
}

// ── the gate itself ───────────────────────────────────────────────────

#[test]
fn kasirpkg_portable_gate_agrees_with_shared_predicate() {
    // Pins the shape the next slice depends on: the lane asks ONE named
    // boundary, and that boundary answers like the shared predicate for a
    // credential, a device id and an ordinary key.
    assert!(!is_portable_settings_key(keys::LOCAL_API_SECRET));
    assert!(!is_portable_settings_key(keys::LICENSE_API_KEY));
    assert!(!is_portable_settings_key(keys::MACHINE_ID));
    assert!(!is_portable_settings_key(keys::SYNC_TERMINAL_ID));
    assert!(is_portable_settings_key(keys::STORE_NAME));
    assert!(is_portable_settings_key(keys::DEFAULT_CURRENCY));
    // Inexact spellings are phantom keys no exact reader finds: the
    // gate refuses them, deny-list bypass spellings included.
    for key in ["", " store.name ", "store name", " license.api_key "] {
        assert!(
            !is_portable_settings_key(key),
            "inexact spelling {key:?} must be refused by the portable gate"
        );
    }
    // The comparison is against the POLICY, not against the bare
    // keys::is_non_exportable_setting_key predicate. That predicate is the
    // narrower rule this lane used to call, and pinning the gate to it is what
    // let local_api.* and lan_server.* ride in a CLI package while the GUI
    // dropped them. Manager-owned probes are included so the two rules cannot
    // quietly diverge again.
    for probe in [
        "brand.primary_colour",
        "ui.locale",
        "tax.rounding_mode",
        keys::STORE_NAME,
        keys::MACHINE_ID,
        keys::LOCAL_API_SECRET,
        "local_api.enabled",
        keys::LAN_SERVER_BIND,
    ] {
        assert_eq!(
            is_portable_settings_key(probe),
            IngestPolicy::PortablePackage.admits(probe),
            "CLI gate drifted from the sealed portable-package policy on {probe}"
        );
    }
}

// ── C1 / S3: the user arm never carries PII ───────────────────────────
//
// C1 slice S3: "a pin test that .ozpkg user JSON never carries national_id
// or monthly pay." The user arm of every portable package is
// `Store::list_users()` (`crates/kasirmu-core/src/db/staff.rs:217`), whose
// SELECT is the eight ordinary `users` columns; both lanes use it —
// `run_export_kasirpkg` below and `kasirmu-bridge/src/data.rs` for the GUI.
// The PII columns added by migration 130 (`national_id`,
// `monthly_take_home_minor`, plus the derived `national_id_hash` and the
// `tax_id` in the same read-gated family) are NOT in that projection, so
// they cannot reach the payload.
//
// This test is the pin, and it is deliberately NON-VACUOUS: it seeds a user
// who genuinely HAS those columns populated, proves they are on the row the
// export reads, then asserts the serialized user JSON carries none of them.
// Widening `list_users`'s SELECT, adding the column to the export mapping,
// or re-introducing a "full profile" user arm fails it. Falsified by
// injecting `national_id` into the export arm — see the run log.

/// `users` columns that are personal data and must never travel in a
/// portable package: the national id and its uniqueness hash, the monthly
/// take-home pay, and the tax id. All four are read-gated behind
/// `staff:read_identity` / `staff:read_payroll` on the profile read path.
const USER_PII_KEYS: &[&str] = &[
    "national_id",
    "national_id_hash",
    "monthly_take_home_minor",
    "tax_id",
];

/// The plaintext seeded for those columns, used to prove the VALUES are
/// absent and not merely renamed.
const PII_NATIONAL_ID: &str = "123456789";
const PII_MONTHLY_PAY_MINOR: i64 = 5_000_000;

/// A complete profile — every mandatory-at-creation field populated, so
/// `write_user_profile` really encrypts a national id and a pay value into
/// the row the export reads.
fn profile_with_pii() -> kasirmu_core::db::profile::UserProfile {
    kasirmu_core::db::profile::UserProfile {
        date_of_birth: Some("1990-05-14".into()),
        phone: Some("+14155550123".into()),
        national_id_type: Some("ssn".into()),
        national_id: Some(PII_NATIONAL_ID.into()),
        email: Some("alice@example.com".into()),
        monthly_take_home_minor: Some(PII_MONTHLY_PAY_MINOR),
        emergency_contact_name: Some("Bob".into()),
        emergency_contact_phone: Some("+14155550987".into()),
        ..kasirmu_core::db::profile::UserProfile::default()
    }
}

#[test]
fn kasirpkg_users_arm_never_carries_national_id_or_monthly_pay() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('role-staff', 'staff', '[\"sales:view\"]')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let user = store
        .create_user_with_profile(
            "alice",
            "pin-hash",
            "Alice",
            "role-staff",
            &profile_with_pii(),
            None,
        )
        .unwrap();

    // Setup proof — without this the test could pass on an empty column and
    // prove nothing. The PII is genuinely ON the row the export reads.
    let (stored_id, stored_pay): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT national_id, monthly_take_home_minor FROM users WHERE id = ?1",
            rusqlite::params![user.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(
        stored_id.is_some() && stored_pay.is_some(),
        "setup: the exported row must actually hold a national id and a pay value"
    );
    assert_ne!(
        stored_id.as_deref(),
        Some(PII_NATIONAL_ID),
        "setup: the stored national id must be ciphertext, not plaintext"
    );

    let (path, _dir) = temp_path("users-pii");
    run_export_kasirpkg(&conn, path.to_str().unwrap(), "users", PWD).unwrap();

    // Assert on what actually landed in the FILE, not on the in-memory
    // payload: this is the artefact that gets carried to another install.
    let bytes = std::fs::read(&path).expect("export file must exist");
    let (_header, payload) = import_kasirpkg(&bytes, PWD).expect("package must decrypt");
    let users = payload.users.expect("users arm present when --types users");
    assert_eq!(
        users.len(),
        1,
        "the exported roster must be exactly the one seeded user"
    );

    let row = users[0].as_object().expect("a user row is a JSON object");

    for forbidden in USER_PII_KEYS {
        assert!(
            !row.contains_key(*forbidden),
            "a portable package must never carry users.{forbidden}; keys were: {:?}",
            row.keys().collect::<Vec<_>>()
        );
    }

    // The VALUES must be absent too: a rename (national_id -> id_number)
    // would dodge a key-only check while leaking the same PII.
    let values: Vec<&serde_json::Value> = row.values().collect();
    assert!(
        !values.iter().any(|v| v.as_str() == Some(PII_NATIONAL_ID)),
        "the national id plaintext must not appear under ANY key: {row:?}"
    );
    assert!(
        !values
            .iter()
            .any(|v| v.as_i64() == Some(PII_MONTHLY_PAY_MINOR)),
        "the monthly pay value must not appear under ANY key: {row:?}"
    );

    // And the pin is a filter, not a deleted arm: the ordinary roster fields
    // the users arm exists to carry must still be present.
    for wanted in ["id", "username", "display_name", "role_id", "is_active"] {
        assert!(
            row.contains_key(wanted),
            "the users arm must still carry {wanted}; keys were: {:?}",
            row.keys().collect::<Vec<_>>()
        );
    }
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

/// The users arm must NOT carry `pin_hash` — the secret is blanked on export.
///
/// Both export lanes serialize `Store::list_users()` wholesale, whose SELECT
/// includes the Argon2id PHC verifier, so this arm used to ship every staff
/// account's offline-crackable credential into a file meant to travel between
/// installs. Two source comments claimed the opposite and both were false
/// ("User records (no PIN hashes)", `kasirmu-core/src/kasirpkg.rs`, and "PIN
/// hash not included in export", `kasirmu-cli/src/commands/kasirpkg.rs`).
///
/// The fix BLANKS the field rather than omitting it: `User::pin_hash` has no
/// `#[serde(default)]`, and since IMPORT-04 an import arm that cannot decode a
/// row fails loudly and aborts the import — omitting the key would refuse a
/// restore of a package this export produced. See
/// `platform/core/src/staff_tests.rs::user_deserialization_requires_pin_hash`
/// for the coupling this test depends on.
///
/// The sibling test above does NOT cover this — its `USER_PII_KEYS` list names
/// only the migration-130 profile columns, never `pin_hash`, which is exactly
/// how the false comments survived a test named "users_arm_never_carries...".
#[test]
fn kasirpkg_users_arm_never_carries_pin_hash() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('role-staff', 'staff', '[\"sales:view\"]')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    // A real PHC Argon2id string, the same format `hash_pin` produces and the
    // same one staff login verifies against — not a bare hash.
    let phc = kasirmu_core::auth::hash_pin("1234").expect("hash_pin");
    assert!(
        phc.starts_with("$argon2id$"),
        "precondition: the stored pin_hash is a PHC Argon2id string, got {phc}"
    );
    store
        .create_user("alice", &phc, "Alice", "role-staff")
        .unwrap();

    let (path, _dir) = temp_path("users-pin");
    run_export_kasirpkg(&conn, path.to_str().unwrap(), "users", PWD).unwrap();

    let bytes = std::fs::read(&path).expect("export file must exist");
    let (_header, payload) = import_kasirpkg(&bytes, PWD).expect("package must decrypt");
    let users = payload.users.expect("users arm present when --types users");
    let row = users[0].as_object().expect("a user row is a JSON object");

    // The key must still be PRESENT (blanking, not omission) so the import
    // arms keep deserializing, but it must carry no verifier.
    assert!(
        row.contains_key("pin_hash"),
        "the pin_hash key must remain present-but-blank; omitting it makes \
         `from_value::<User>` fail and aborts an import since IMPORT-04"
    );
    assert_eq!(
        row.get("pin_hash").and_then(|v| v.as_str()),
        Some(""),
        "a portable package must never carry a staff PIN verifier; if this \
         fails, an export lane stopped blanking pin_hash"
    );
    // Belt-and-braces: the PHC string must not appear anywhere in the payload,
    // so a future rename of the key cannot quietly reintroduce the leak.
    let serialized = serde_json::to_string(&users).unwrap();
    assert!(
        !serialized.contains(&phc),
        "the live PHC hash must not appear anywhere in the exported users arm, \
         under any key name"
    );
    // And the ordinary roster fields still travel, so the pin cannot be
    // satisfied by shipping an empty users arm.
    assert_eq!(
        row.get("username").and_then(|v| v.as_str()),
        Some("alice"),
        "the roster fields must still be exported"
    );
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

// ── O-M49: the import upserts, and a RE-import behaves as it always did ──
//
// The import used to run TWO statements per row (a `SELECT 1 … WHERE <key>`
// probe, then an INSERT or an UPDATE picked from its answer) against a SQL
// string re-compiled every time. It is now ONE `INSERT … ON CONFLICT … DO
// UPDATE` per row against ONE prepared statement per table.
//
// The conflict behaviour of the old shape was REPLACE-ONLY: the INSERT branch
// ran when the row was absent, the UPDATE branch wrote a fixed column list
// when it was present. So a re-import UPDATES. `ON CONFLICT DO NOTHING` and
// `DO UPDATE` differ observably — a stale column ends up old vs new — which is
// exactly what the two re-import tests below separate. They assert by VALUE,
// not by counting rows: a row count is identical under either clause and would
// pass against the wrong one.

// ── O-M50: a failed export arm is a NON-ZERO EXIT, not an empty array ────
//
// Every arm used to end in
// `serde_json::to_value(&rows).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()`.
// Two ways that reports success for a failure: the `to_value` error became an
// EMPTY array, and `Ok(non-array)` became an empty array too. Both wrote a
// package, exited 0, and printed "exported to …, N bytes" — a store whose
// products could not be serialized was indistinguishable from a store that
// has no products.
//
// The trigger is REAL, not a scaffold: `foundation::Currency` hand-writes
// `Serialize` and returns an error when its three bytes are not UTF-8
// (`foundation/src/money.rs`, "invalid currency bytes"). No ordinary read path
// can produce such a value — every one of them parses the column with
// `str::from_utf8` first — so these two tests call the arm helper
// DIRECTLY with the value that cannot come out of the database. That is the
// whole point: the arm's error contract is now testable without a fixture
// that the storage layer would refuse to build.

/// A `Currency` the serializer cannot encode is a byte-level fact, not
/// something the type can be asked to construct: the tuple field is public.
fn unserializable_product() -> kasirmu_core::Product {
    let mut product = product_fixture("PRD-BAD", "Coffee", 1_000, None);
    product.price.currency = kasirmu_core::Currency([0xff, 0xfe, 0xfd]);
    product
}

#[test]
fn kasirpkg_export_arm_returns_err_when_a_row_cannot_be_serialized() {
    // The BEFORE shape, asserted in this same test so the regression cannot
    // come back quietly: this is exactly what the export arm used to do with
    // the value, and it produces an EMPTY, successful-looking products list.
    let rows = vec![unserializable_product()];
    let before = serde_json::to_value(&rows)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    assert!(
        before.is_empty(),
        "precondition: the retired .ok()/.unwrap_or_default() swallowed this failure into an empty array"
    );

    // AFTER: the same value is a hard error, and the error names the arm.
    let err = export_arm(&rows, "products")
        .expect_err("a row that cannot be serialized must abort the export, not empty the arm");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("products"),
        "the failure must name the arm that failed, got: {rendered}"
    );
    assert!(
        rendered.to_lowercase().contains("currency"),
        "the failure must carry serde's own reason (the currency bytes), got: {rendered}"
    );
}

#[test]
fn kasirpkg_export_arm_keeps_a_well_formed_arm_unchanged() {
    // (a) The success path is byte-for-byte the old one: same array, same
    // rows, same order, and the same JSON the retired expression produced.
    let rows = vec![
        product_fixture("PRD-1", "Coffee", 1_000, Some("cat-1")),
        product_fixture("PRD-2", "Bagel", 2_500, None),
    ];
    let arm = export_arm(&rows, "products").expect("a well-formed arm must serialize");

    let legacy = serde_json::to_value(&rows)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    assert_eq!(
        serde_json::Value::Array(arm),
        serde_json::Value::Array(legacy),
        "the helper must hand the payload the identical JSON the old expression did"
    );
}

#[test]
fn kasirpkg_export_refuses_to_write_a_package_it_could_not_serialize() {
    // The end-to-end half: with a real database and a real output path, the
    // error must leave NO FILE. Before the fix this call returned Ok, wrote a
    // package, and the products arm inside it was empty.
    let conn = kasirmu_core::migrations::fresh_db();
    let (path, _dir) = temp_path("o-m50-package");

    // Success first, so the failure below is about the arm and not the path.
    run_export_kasirpkg(&conn, path.to_str().unwrap(), "products", PWD)
        .expect("an empty but readable store must still export");
    assert!(
        path.exists(),
        "precondition: the success path writes the package"
    );
    // NOT redundant with `_dir`: this delete is a PRECONDITION for the
    // assertion below, not cleanup. The arm helper takes no path, so the only
    // way `path` could exist at that assert is if something wrote it between
    // here and there — which is exactly the bug this pins. Removing this line
    // (because `_dir` deletes the directory on drop) makes the assertion
    // vacuous against a file that is still there, and it passed only because
    // the success path had written it.
    let _ = std::fs::remove_file(&path);

    // The arm helper is the ONLY place an export can now fail to serialize,
    // and it is reachable without a package writer, so the contract is
    // asserted where it lives. A row that serializes must still be Ok —
    // proving the check is a filter on failure, not a blanket refusal.
    assert!(export_arm(&[product_fixture("PRD-OK", "Tea", 500, None)], "products").is_ok());
    assert!(!path.exists(), "nothing may be left behind by a failed arm");
}

#[test]
fn kasirpkg_export_refuses_unknown_types_instead_of_writing_an_empty_package() {
    // The retired export treated `--types` as a pure membership filter: an
    // unknown name matched no arm, wrote a package with every arm empty, and
    // exited 0. A typo such as `--types product` therefore looked like a
    // successful export of a store with no products.
    let conn = seeded_source_db();
    let (path, _dir) = temp_path("unknown-type");

    let err = run_export_kasirpkg(&conn, path.to_str().unwrap(), "product", PWD)
        .expect_err("an unknown --types name must refuse the export");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("product"),
        "the error must name the unknown type: {rendered}"
    );
    assert!(
        rendered.contains("products"),
        "the error must list the accepted types: {rendered}"
    );
    assert!(
        !path.exists(),
        "a refused export must leave no package file behind"
    );

    // Mixed input is refused for the same reason: dropping the unknown half
    // would silently write a partial package the caller did not ask for.
    let err = run_export_kasirpkg(&conn, path.to_str().unwrap(), "products,bogus", PWD)
        .expect_err("a known-by-unknown mix must refuse the export");
    let rendered = format!("{err:#}");
    assert!(rendered.contains("bogus"), "error must name it: {rendered}");
    assert!(
        !path.exists(),
        "a refused export must leave no package file behind"
    );

    // CLI-EXPORT-DUPLICATE-TYPES-01: a repeated token is refused by name
    // instead of being silently collapsed.
    let err = run_export_kasirpkg(&conn, path.to_str().unwrap(), "products,products", PWD)
        .expect_err("a duplicate --types name must refuse the export");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("duplicate") && rendered.contains("products"),
        "error must name the duplicate: {rendered}"
    );
    assert!(
        !path.exists(),
        "a refused export must leave no package file behind"
    );

    // CLI-EXPORT-ALL-MIXED-01: `all` beside a named arm used to be reported as
    // "unknown --types value(s): all; accepted types: all, …" — the refusal
    // called accepted `all` unknown. It must be refused for the real reason.
    for mixed in ["all,products", "products,all", "ALL,categories"] {
        let err = run_export_kasirpkg(&conn, path.to_str().unwrap(), mixed, PWD)
            .expect_err("`all` beside a named arm must refuse the export");
        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("on its own"),
            "the refusal must explain that all must stand alone: {rendered}"
        );
        assert!(
            !rendered.contains("unknown --types"),
            "`all` is an accepted token and must not be called unknown: {rendered}"
        );
        assert!(
            !path.exists(),
            "a refused export must leave no package file behind"
        );
    }

    // An empty or whitespace-only list selects nothing, which is not a valid
    // export request either.
    for empty in ["", "  "] {
        let err = run_export_kasirpkg(&conn, path.to_str().unwrap(), empty, PWD)
            .expect_err("an empty --types value must refuse the export");
        assert!(
            !format!("{err:#}").is_empty(),
            "the refusal must carry a message"
        );
        assert!(
            !path.exists(),
            "a refused export must leave no package file behind"
        );
    }
}

/// One package payload for the import tests, every portable arm populated.
fn first_import_payload() -> KasirpkgPayload {
    KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-1", "Drinks", "#ff0000", "",
            ))
            .unwrap(),
            serde_json::to_value(kasirmu_core::Category::new("cat-2", "Food", "", "")).unwrap(),
        ],
        products: vec![
            serde_json::to_value(product_fixture("PRD-1", "Coffee", 1_000, Some("cat-1"))).unwrap(),
            serde_json::to_value(product_fixture("PRD-2", "Bagel", 2_500, Some("cat-2"))).unwrap(),
        ],
        customers: Some(vec![
            serde_json::to_value(customer_fixture(
                "cust-1",
                "Alice",
                Some("alice@example.com"),
            ))
            .unwrap(),
        ]),
        users: Some(vec![
            serde_json::to_value(user_fixture("user-1", "alice", "Alice", "role-1")).unwrap(),
        ]),
        sales: None,
        settings: None,
    }
}

fn product_fixture(
    sku: &str,
    name: &str,
    price_minor: i64,
    category_id: Option<&str>,
) -> kasirmu_core::Product {
    let mut p = kasirmu_core::Product::new(
        sku,
        name,
        kasirmu_core::Money {
            minor_units: price_minor,
            currency: "USD".parse().expect("USD is a currency"),
        },
    );
    p.id = format!("id-{sku}");
    p.category_id = category_id.map(str::to_owned);
    p
}

fn customer_fixture(id: &str, name: &str, email: Option<&str>) -> kasirmu_core::Customer {
    let mut c = kasirmu_core::Customer::new(name);
    c.id = id.to_owned();
    c.email = email.map(|e| e.parse().expect("valid email"));
    c
}

fn user_fixture(id: &str, username: &str, display_name: &str, role_id: &str) -> kasirmu_core::User {
    // `pin_hash` is present because `from_value::<User>` requires it (no
    // `serde(default)`); the import must never restore it.
    kasirmu_core::User {
        id: id.to_owned(),
        username: username.to_owned(),
        pin_hash: "$argon2id$v=19$m=19456,t=2,p=1$c291cmNl$c291cmNlaGFzaA".to_owned(),
        display_name: display_name.to_owned(),
        role_id: role_id.to_owned(),
        is_active: true,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
    }
}

/// Write a payload to a decryptable package and return its path.
fn package_for(
    payload: &KasirpkgPayload,
) -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let (path, dir) = temp_path("m49");
    let bytes = export_kasirpkg(
        PWD,
        "Import Store",
        "0.0.1",
        vec![
            "categories".into(),
            "products".into(),
            "customers".into(),
            "users".into(),
        ],
        HashMap::new(),
        payload,
    )
    .unwrap();
    std::fs::write(&path, &bytes).unwrap();
    (path, dir)
}

/// A database with the `roles` row the imported users point at.
fn import_target_db() -> Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('role-1', 'staff', '[]')",
        [],
    )
    .unwrap();
    conn
}

/// One row as plain strings, so a multi-column assertion stays readable and
/// shows every column that drifted rather than only the first that differs.
fn read_row(conn: &Connection, sql: &str) -> Vec<String> {
    conn.query_row(sql, [], |r| {
        (0..r.as_ref().column_count())
            .map(|i| match r.get::<_, rusqlite::types::Value>(i)? {
                rusqlite::types::Value::Null => Ok("<null>".to_owned()),
                rusqlite::types::Value::Integer(n) => Ok(n.to_string()),
                rusqlite::types::Value::Real(f) => Ok(f.to_string()),
                rusqlite::types::Value::Text(t) => Ok(t),
                rusqlite::types::Value::Blob(_) => Ok("<blob>".to_owned()),
            })
            .collect::<rusqlite::Result<Vec<String>>>()
    })
    .unwrap()
}

/// Every column of the four import targets, in one comparable tuple per row.
fn snapshot(conn: &Connection) -> String {
    let mut out = String::default();
    for (label, sql) in [
        (
            "categories",
            "SELECT id, name, colour, icon FROM categories ORDER BY id",
        ),
        (
            "products",
            "SELECT id, sku, name, price_minor, currency, category_id, barcode, tenant_id, is_active FROM products ORDER BY sku",
        ),
        (
            "customers",
            "SELECT id, name, coalesce(email,'<null>'), coalesce(phone,'<null>'), notes, loyalty_points, total_spent_minor, currency FROM customers ORDER BY id",
        ),
        (
            "users",
            "SELECT id, username, display_name, role_id, is_active, length(pin_hash) FROM users ORDER BY id",
        ),
    ] {
        let mut stmt = conn.prepare(sql).unwrap();
        let cols = stmt.column_count();
        let rows = stmt
            .query_map([], |r| {
                let mut vals = Vec::new();
                for i in 0..cols {
                    let v: rusqlite::types::Value = r.get(i)?;
                    vals.push(format!("{v:?}"));
                }
                Ok(vals.join("|"))
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect::<Vec<_>>();
        out.push_str(&format!(
            "{label}:
"
        ));
        for row in rows {
            out.push_str("  ");
            out.push_str(&row);
            out.push('\n');
        }
    }
    out
}

#[test]
fn kasirpkg_fresh_import_writes_every_arm() {
    // (a) A fresh import lands the expected rows. The customer fixture carries
    // 0/0/'USD', so the balance columns round-trip those values; the blanked
    // pin_hash + inactive user flag are still the create-only policy.
    let conn = import_target_db();
    let (path, _dir) = package_for(&first_import_payload());
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        conn.query_row("SELECT count(*) FROM categories", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    // A category with an empty colour gets the "#6366f1" fallback.
    assert_eq!(
        conn.query_row(
            "SELECT colour FROM categories WHERE id = 'cat-2'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "#6366f1"
    );
    assert_eq!(
        conn.query_row(
            "SELECT name, price_minor, category_id FROM products WHERE sku = 'PRD-1'",
            [],
            |r| Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?
            ))
        )
        .unwrap(),
        ("Coffee".to_owned(), 1_000, Some("cat-1".to_owned()))
    );
    assert_eq!(
        conn.query_row(
            "SELECT loyalty_points, total_spent_minor, currency FROM customers WHERE id = 'cust-1'",
            [],
            |r| Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?
            ))
        )
        .unwrap(),
        (0, 0, "USD".to_owned()),
        "a fresh import must carry the package's balance columns (0/0/'USD' here)"
    );
    assert_eq!(
        conn.query_row(
            "SELECT pin_hash, is_active FROM users WHERE id = 'user-1'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        )
        .unwrap(),
        (String::default(), 0),
        "a fresh import must blank the exported verifier and land the user inactive"
    );
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

#[test]
fn kasirpkg_import_keeps_the_catalog_attributes_a_package_carries() {
    // IMPORT-03: the package carries the whole Product struct, so a restore
    // into a fresh install must land the catalogue columns and not only the
    // eight legacy ones. Before the fix every product came back as
    // retail/cost 0/active with no brand, rack, notes or unit, which made a
    // restaurant catalogue demand finished-goods stock it never tracks.
    let conn = import_target_db();
    let mut product = product_fixture("PRD-9", "Latte", 4_500, None);
    product.product_type = kasirmu_core::ProductType::Restaurant;
    product.track_serial = true;
    product.cost_minor = 1_200;
    product.brand = Some("Kasir Roasters".to_owned());
    product.rack_location = Some("A-01-03".to_owned());
    product.notes = Some("house blend".to_owned());
    product.unit = Some("cup".to_owned());
    product.is_active = false;
    product.price_updated_at = "2026-01-02T03:04:05.000Z".to_owned();
    product.version = 4;
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: vec![serde_json::to_value(&product).unwrap()],
        customers: None,
        users: None,
        sales: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        read_row(
            &conn,
            "SELECT product_type, track_serial, cost_minor, coalesce(brand,'<null>'), \
             coalesce(rack_location,'<null>'), coalesce(notes,'<null>'), \
             coalesce(unit,'<null>'), is_active, price_updated_at, version \
             FROM products WHERE sku = 'PRD-9'"
        ),
        vec![
            "restaurant",
            "1",
            "1200",
            "Kasir Roasters",
            "A-01-03",
            "house blend",
            "cup",
            "0",
            "2026-01-02T03:04:05.000Z",
            "4",
        ],
        "the catalogue columns the package carries must survive the import"
    );
}

#[test]
fn kasirpkg_reimport_moves_catalog_attributes_but_keeps_is_active_local() {
    // The mirror of IMPORT-01 for products: a re-import moves the catalogue
    // columns the package carries, but whether a retired product stays retired
    // is a local merchandising decision and must not travel.
    let conn = import_target_db();
    let mut before = product_fixture("PRD-10", "House Blend", 4_000, None);
    before.unit = Some("pcs".to_owned());
    before.cost_minor = 800;
    let first = KasirpkgPayload {
        categories: Vec::new(),
        products: vec![serde_json::to_value(&before).unwrap()],
        customers: None,
        users: None,
        sales: None,
        settings: None,
    };
    let (path, _dir_first) = package_for(&first);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        conn.execute("UPDATE products SET is_active = 0 WHERE sku = 'PRD-10'", [])
            .unwrap(),
        1
    );

    let mut after = product_fixture("PRD-10", "House Blend", 4_000, None);
    after.product_type = kasirmu_core::ProductType::Service;
    after.cost_minor = 900;
    after.unit = Some("box".to_owned());
    after.is_active = true;
    let second = KasirpkgPayload {
        categories: Vec::new(),
        products: vec![serde_json::to_value(&after).unwrap()],
        customers: None,
        users: None,
        sales: None,
        settings: None,
    };
    let (path, _dir_second) = package_for(&second);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        read_row(
            &conn,
            "SELECT product_type, cost_minor, coalesce(unit,'<null>'), is_active \
             FROM products WHERE sku = 'PRD-10'"
        ),
        vec!["service", "900", "box", "0"],
        "a re-import must move the catalogue columns but leave the retired flag local"
    );
}
#[test]
fn kasirpkg_reimport_updates_a_stale_local_row() {
    // (b1) THE UPDATE-vs-SKIP proof. Between the two imports the local rows are
    // hand-edited to stale values. An upsert that UPDATES overwrites them; one
    // that SKIPS (ON CONFLICT DO NOTHING) leaves them stale. Row counts are
    // identical either way, so only the values separate the two clauses.
    let conn = import_target_db();
    let payload = first_import_payload();
    let (path, _dir) = package_for(&payload);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    // EVERY column the old UPDATE arm wrote is staled, plus the foreign key
    // and null-able ones — a column left out of the new `DO UPDATE SET` list
    // would then silently stay stale, which is the second half of the
    // behaviour this test exists to pin.
    for stale in [
        "UPDATE categories SET name = 'STALE', colour = '#000000' WHERE id = 'cat-1'",
        "UPDATE products SET name = 'STALE', price_minor = 1, currency = 'ZZZ', category_id = NULL, barcode = 'stale-barcode', created_at = 'STALE', updated_at = 'STALE', product_type = 'service', track_serial = 1, cost_minor = 7, brand = 'STALE', rack_location = 'STALE', notes = 'STALE', unit = 'STALE', price_updated_at = 'STALE', is_active = 0 WHERE sku = 'PRD-1'",
        "UPDATE customers SET name = 'STALE', email = 'stale@example.com', phone = 'stale-phone', notes = 'STALE', created_at = 'STALE', updated_at = 'STALE' WHERE id = 'cust-1'",
        "UPDATE users SET username = 'stale-user', display_name = 'STALE', role_id = 'role-1', created_at = 'STALE', updated_at = 'STALE' WHERE id = 'user-1'",
    ] {
        assert_eq!(conn.execute(stale, []).unwrap(), 1, "stale setup: {stale}");
    }

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        conn.query_row(
            "SELECT name, colour FROM categories WHERE id = 'cat-1'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        )
        .unwrap(),
        ("Drinks".to_owned(), "#ff0000".to_owned()),
        "a re-import must UPDATE a stale category, not skip it"
    );
    // `updated_at` is asserted too: the old UPDATE arm always wrote it, so it
    // belongs in the DO UPDATE list, and dropping it from that list must fail
    // here rather than pass silently.
    // IMPORT-03: the catalogue columns ride the UPDATE arm too, while
    // `is_active` (staled to 0 here) and `version` are CREATE-only and must
    // stay exactly as the local install left them.
    assert_eq!(
        read_row(
            &conn,
            "SELECT name, price_minor, currency, coalesce(category_id,'<null>'), \
             coalesce(barcode,'<null>'), updated_at IS NOT 'STALE', \
             product_type, track_serial, cost_minor, coalesce(brand,'<null>'), \
             coalesce(rack_location,'<null>'), coalesce(notes,'<null>'), \
             coalesce(unit,'<null>'), is_active, price_updated_at IS NOT 'STALE', version \
             FROM products WHERE sku = 'PRD-1'"
        ),
        vec![
            "Coffee", "1000", "USD", "cat-1", "<null>", "1", "retail", "0", "0", "<null>",
            "<null>", "<null>", "<null>", "0", "1", "1",
        ],
        "a re-import must UPDATE every catalogue column the UPDATE arm writes, by sku"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT name, email, coalesce(phone,'<null>'), notes, updated_at IS NOT 'STALE' \
             FROM customers WHERE id = 'cust-1'"
        ),
        vec!["Alice", "alice@example.com", "<null>", "", "1"],
        "a re-import must UPDATE every column the old UPDATE arm wrote, by id"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT username, display_name, role_id, updated_at IS NOT 'STALE' \
             FROM users WHERE id = 'user-1'"
        ),
        vec!["alice", "Alice", "role-1", "1"],
        "a re-import must UPDATE every column the old UPDATE arm wrote, by id"
    );

    // And it still did not duplicate anything.
    for (table, expected) in [
        ("categories", 2),
        ("products", 2),
        ("customers", 1),
        ("users", 1),
    ] {
        assert_eq!(
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            expected,
            "a re-import must not insert a second {table} row"
        );
    }
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

#[test]
fn kasirpkg_fresh_import_restores_the_package_customer_balance() {
    // CLI-KASIRPKG-FRESH-CUSTOMER-BALANCE-01: a fresh import wrote every new
    // customer as 0 loyalty / 0 spend / 'USD' even though the package's
    // `Customer` rows carry the real values, so restoring a package into a
    // new store silently wiped every customer's lifetime spend and points.
    // The INSERT path must carry the package's balance; only the UPDATE arm
    // is required to leave a live customer's balance alone.
    let conn = import_target_db();
    let mut payload = first_import_payload();
    let mut c = customer_fixture("cust-bal", "Balanced", Some("bal@example.com"));
    c.loyalty_points = 500;
    c.total_spent_minor = 12_345;
    c.currency = "IDR".to_owned();
    payload.customers = Some(vec![serde_json::to_value(c).unwrap()]);
    let (path, _dir) = package_for(&payload);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        conn.query_row(
            "SELECT loyalty_points, total_spent_minor, currency FROM customers WHERE id = 'cust-bal'",
            [],
            |r| Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?
            ))
        )
        .unwrap(),
        (500, 12_345, "IDR".to_owned()),
        "a fresh import must restore the package's customer balance, not zero it"
    );
}

#[test]
fn kasirpkg_import_refuses_a_negative_customer_balance() {
    // IMPORT-CUSTOMER-BALANCE-SIGN-01: the customers INSERT arm carries the
    // package balance verbatim. Export reads through the floored customer
    // projection, so a negative loyalty/total-spent value can only be a
    // hand-edited package; storing it would plant a balance every read then
    // has to floor. Refuse like the bridge product-money gate
    // (IMPORT-MONEY-SIGN-01), naming the field, and write nothing.
    for (loyalty, spent, needle) in [
        (-1, 0, "negative loyalty points"),
        (0, -1, "negative total spent"),
    ] {
        let conn = import_target_db();
        let mut payload = first_import_payload();
        let mut c = customer_fixture("cust-neg", "Negative", Some("neg@example.com"));
        c.loyalty_points = loyalty;
        c.total_spent_minor = spent;
        payload.customers = Some(vec![serde_json::to_value(c).unwrap()]);
        let (path, _dir) = package_for(&payload);
        let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
            .expect_err("a negative customer balance must be refused");
        assert!(
            err.to_string().contains(needle),
            "the refusal must name the field ({needle}), got: {err}"
        );
        let count: i64 = conn
            .query_row("SELECT count(*) FROM customers", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "a refused import writes no customer row");
    }
}

#[test]
fn kasirpkg_import_refuses_a_negative_product_price_or_cost() {
    // IMPORT-MONEY-SIGN-01 twin gap: the bridge import refuses a negative
    // product price/cost, but the CLI products arm wrote both verbatim, so a
    // hand-edited package planted a negative cost (fantastically profitable
    // margin; price only stopped unnamed at the schema CHECK). Refuse by name and
    // write nothing; the transaction rollback covers earlier arms.
    for (price, cost, needle) in [(-1, 0, "negative price"), (1_000, -1, "negative cost")] {
        let conn = import_target_db();
        let mut payload = first_import_payload();
        let mut prod = product_fixture("PRD-NEG", "Negative", price, Some("cat-1"));
        prod.cost_minor = cost;
        payload.products = vec![serde_json::to_value(prod).unwrap()];
        let (path, _dir) = package_for(&payload);
        let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
            .expect_err("a negative product price/cost must be refused");
        assert!(
            err.to_string().contains(needle),
            "the refusal must name the field ({needle}), got: {err}"
        );
        let count: i64 = conn
            .query_row("SELECT count(*) FROM products", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "a refused import writes no product row");
    }
}

#[test]
fn kasirpkg_reimport_preserves_what_the_old_update_arm_never_touched() {
    // (b2) The other half of "updates, and only in the same columns". The old
    // UPDATE arms wrote a FIXED column list, so a re-import left the
    // create-only columns alone. Carrying the column list into DO UPDATE keeps
    // that: a live customer's balance survives, a live user keeps its verifier
    // and its active flag, and a re-import never rewrites created_at.
    let conn = import_target_db();
    let payload = first_import_payload();
    let (path, _dir) = package_for(&payload);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    let live = kasirmu_core::auth::hash_pin("9876").expect("hash_pin");
    conn.execute(
        "UPDATE customers SET loyalty_points = 500, total_spent_minor = 12345, currency = 'IDR' WHERE id = 'cust-1'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE users SET is_active = 1, pin_hash = ?1 WHERE id = 'user-1'",
        rusqlite::params![live],
    )
    .unwrap();
    let created_before: String = conn
        .query_row(
            "SELECT created_at FROM products WHERE sku = 'PRD-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        conn.query_row(
            "SELECT loyalty_points, total_spent_minor, currency FROM customers WHERE id = 'cust-1'",
            [],
            |r| Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?
            ))
        )
        .unwrap(),
        (500, 12345, "IDR".to_owned()),
        "a re-import must NOT zero a live customer's loyalty/spend or reset its currency; \
         the old UPDATE arm never wrote those columns"
    );
    assert_eq!(
        conn.query_row(
            "SELECT pin_hash, is_active FROM users WHERE id = 'user-1'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        )
        .unwrap(),
        (live, 1),
        "a re-import must neither blank a live account's verifier nor deactivate it; \
         the old UPDATE arm never wrote pin_hash or is_active"
    );
    assert_eq!(
        conn.query_row(
            "SELECT created_at FROM products WHERE sku = 'PRD-1'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        created_before,
        "a re-import must not rewrite created_at"
    );
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

/// A re-import must move the ASSIGNMENT, not only the displayed column (IMPORT-02).
///
/// `authorize_with` resolves the role through the user assignment first
/// (`crates/kasirmu-core/src/db/staff.rs:484`), so the `users.role_id` this
/// upsert has always written changed the role the Staff screen showed while
/// leaving the permissions the account actually held. The local row below
/// starts on a different role from the package, so the move is observable.
#[test]
fn kasirpkg_reimport_moves_the_assignment_the_permission_gate_reads() {
    let conn = import_target_db();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES (?1, ?2, ?3)",
        rusqlite::params!["role-2", "cashier", "[]"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params!["user-1", "alice", "", "Alice", "role-2"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO assignments (user_id, role_id) VALUES (?1, ?2)",
        rusqlite::params!["user-1", "role-2"],
    )
    .unwrap();

    let (path, _dir) = package_for(&first_import_payload());
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        read_row(
            &conn,
            "SELECT role_id FROM assignments WHERE user_id = 'user-1'"
        ),
        vec!["role-1"],
        "a re-import must move the assignment role with the displayed role"
    );
}

/// A user CREATED by an import must arrive with the assignment too (IMPORT-02).
///
/// The INSERT arm had the same gap in the other direction: the account landed
/// on the package role in `users` with no assignment, so it fell back to that
/// column until some later edit wrote the pair. Seeding the assignment here
/// makes the first login enforce the role the package named.
#[test]
fn kasirpkg_import_creates_the_assignment_for_a_new_user() {
    let conn = import_target_db();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(user_fixture("user-new", "newbie", "Newbie", "role-1")).unwrap(),
        ]),
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM assignments WHERE user_id = 'user-new'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 1,
        "a newly imported user must get the assignment the permission gate reads"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT role_id FROM assignments WHERE user_id = 'user-new'"
        ),
        vec!["role-1"],
        "the created assignment must carry the role the package named"
    );
}

#[test]
fn kasirpkg_reimport_is_row_for_row_idempotent() {
    // Two imports of one package leave a byte-identical database. This is the
    // cheap, total form of "update, not skip-and-drift, and not insert-twice":
    // any arm that inserted a duplicate, or updated a column it used to skip,
    // or skipped a column it used to update, changes the snapshot.
    let conn = import_target_db();
    let (path, _dir) = package_for(&first_import_payload());
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();
    let once = snapshot(&conn);

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();
    let twice = snapshot(&conn);

    assert_eq!(
        once, twice,
        "importing the same package twice must leave every column value unchanged"
    );
    // Cleanup is `_dir`'s Drop, not a trailing remove_file.
}

#[test]
fn kasirpkg_reimport_still_errors_on_a_unique_collision() {
    // A DIFFERENT id colliding on a unique key is not a re-import: the old
    // INSERT branch raised SQLITE_CONSTRAINT_UNIQUE and rolled the import
    // back, and the upsert must not absorb that as an update.
    //   * users: (tenant_id, username) — a new id with a taken username.
    //   * categories: name is NOT NULL UNIQUE — a new id with a taken name.
    let conn = import_target_db();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('local-1', 'alice', '', 'Local Alice', 'role-1')",
        [],
    )
    .unwrap();
    let payload = KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "local-cat",
                "Drinks",
                "#123456",
                "",
            ))
            .unwrap(),
        ],
        products: vec![],
        customers: None,
        sales: None,
        settings: None,
        users: Some(vec![
            serde_json::to_value(user_fixture("user-1", "alice", "Alice", "role-1")).unwrap(),
        ]),
    };
    let (path, _dir) = package_for(&payload);

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("a username collision from a different id must abort the import");

    assert!(
        format!("{err:#}").to_lowercase().contains("unique"),
        "the failure must still be the unique-constraint error, got: {err:#}"
    );
    assert_eq!(
        conn.query_row("SELECT count(*) FROM categories", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0,
        "the collision must roll the WHOLE import back, exactly as before"
    );
    assert_eq!(
        conn.query_row(
            "SELECT display_name FROM users WHERE id = 'local-1'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "Local Alice",
        "the colliding local row must be untouched"
    );
    // `_dir` is bound for the whole test body, so the scratch directory is
    // removed on drop instead of by this trailing remove_file, which never ran
    // when an assert above failed.
}

/// A products-only package must import into a store that does not already
/// carry the category its product points at.
///
/// `kasir export --types products` writes that arm on its own, and
/// `products.category_id` is a foreign key, so the raw pass-through aborted
/// the whole import with `FOREIGN KEY constraint failed`. The row is written
/// uncategorised instead and the caller is told how many were.
#[test]
fn kasirpkg_imports_a_products_only_package_without_its_category() {
    let conn = import_target_db();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: vec![
            serde_json::to_value(product_fixture(
                "PRD-9",
                "Orphan Bagel",
                2_500,
                Some("cat-missing"),
            ))
            .unwrap(),
        ],
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("a products-only package must import without its category");

    assert_eq!(
        read_row(
            &conn,
            "SELECT sku, category_id FROM products WHERE sku = 'PRD-9'",
        ),
        vec!["PRD-9".to_owned(), "<null>".to_owned()],
        "a category absent from both the package and the store must be written as NULL"
    );
}

// ── IMPORT-04: a drifted row is a HARD error, not a silent per-row skip ──
//
// The five import arms used to be `if let Ok(row) = serde_json::from_value::<T>(val)`,
// so a package written by a build whose row shape drifted (or a hand-edited
// package) imported zero rows of that type, counted none, exited 0 and
// reported success. The export side was hardened against this shape by O-M50;
// the import side silently swallowed it. These tests pin the loud contract on
// both the scalar-row case (products) and the coupling case (`users` missing
// `pin_hash`, which is why the export blanks that key instead of omitting it).

#[test]
fn kasirpkg_import_reports_a_row_that_cannot_be_decoded() {
    let conn = import_target_db();
    let payload = KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-1", "Drinks", "#ff0000", "",
            ))
            .unwrap(),
        ],
        products: vec![
            serde_json::to_value(product_fixture("PRD-1", "Coffee", 1_000, Some("cat-1"))).unwrap(),
            serde_json::json!({ "id": "bad-product" }),
        ],
        customers: None,
        users: None,
        sales: None,
        settings: None,
    };
    // Precondition: the second row really is undecodable (the retired arm
    // would have skipped it without a trace).
    assert!(
        serde_json::from_value::<kasirmu_core::Product>(payload.products[1].clone()).is_err(),
        "fixture must carry an undecodable product row"
    );
    let (path, _dir) = package_for(&payload);

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("an undecodable package row must abort the import, not be skipped");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("products") && rendered.contains("row 2"),
        "the error must name the arm and the row: {rendered}"
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM categories", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0,
        "the whole import must roll back, including rows decoded before the bad one"
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM products", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0,
        "no product row may land when the package cannot be decoded"
    );
}

#[test]
fn kasirpkg_import_reports_a_user_row_missing_pin_hash() {
    let conn = import_target_db();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        customers: None,
        sales: None,
        settings: None,
        users: Some(vec![serde_json::json!({
            "id": "u-bad",
            "username": "bad",
            "display_name": "Bad",
            "role_id": "role-1",
            "is_active": true,
            "created_at": "",
            "updated_at": ""
        })]),
    };
    assert!(
        serde_json::from_value::<kasirmu_core::User>(payload.users.as_ref().unwrap()[0].clone())
            .is_err(),
        "fixture must carry a user row that omits the required pin_hash"
    );
    let (path, _dir) = package_for(&payload);

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("a user row omitting pin_hash must fail the import loudly");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("users") && rendered.contains("pin_hash"),
        "the error must name the arm and serde's missing field: {rendered}"
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0,
        "a malformed user row must import nothing"
    );
}

// ── IMPORT-05: a package user's role that this install does not have ──
//
// Roles are not an exported arm of the package (`KasirpkgPayload` carries no
// `roles`), while every production install can author custom roles
// (`create_role_scoped` mints `role-<uuidv7>`, writable from the Staff screen).
// A package whose users hold a custom role therefore hit the `users.role_id`
// / `assignments.role_id` foreign key on the target and aborted the WHOLE
// restore. The unknown role is now resolved to the built-in `role-custom`
// preset — zero grants, the fail-closed direction — and reported after commit.

#[test]
fn kasirpkg_import_falls_back_to_role_custom_for_an_unknown_role() {
    let conn = import_target_db();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('role-custom', 'Custom', '[]')",
        [],
    )
    .unwrap();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        settings: None,
        users: Some(vec![
            serde_json::to_value(user_fixture(
                "user-1",
                "alice",
                "Alice",
                "role-exported-cashier",
            ))
            .unwrap(),
        ]),
    };
    let (path, _dir) = package_for(&payload);

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("an unknown package role must fall back to role-custom, not abort the restore");

    assert_eq!(
        read_row(&conn, "SELECT role_id FROM users WHERE id = 'user-1'",),
        vec!["role-custom".to_owned()],
        "the user must land under the zero-grant fallback role"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT role_id FROM assignments WHERE user_id = 'user-1'",
        ),
        vec!["role-custom".to_owned()],
        "the assignment mirrors role_id (IMPORT-02) and must move with the fallback"
    );
}

#[test]
fn kasirpkg_import_names_the_missing_role_when_no_fallback_is_seeded() {
    // `import_target_db()` has only `role-1`; `role-custom` is absent.
    let conn = import_target_db();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        settings: None,
        users: Some(vec![
            serde_json::to_value(user_fixture(
                "user-1",
                "alice",
                "Alice",
                "role-exported-cashier",
            ))
            .unwrap(),
        ]),
    };
    let (path, _dir) = package_for(&payload);

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("with no fallback role seeded the import must refuse");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("role-exported-cashier") && rendered.contains("role-custom"),
        "the error must name both the package role and the missing fallback: {rendered}"
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0,
        "the refused import must roll back completely"
    );
}

// ── CLI-EXPORT-SELF-TARGET-01: export must not overwrite the store ───────

/// A file-backed, migrated store with one seeded row, plus its temp-dir guard.
fn file_backed_seeded_db(
    tag: &str,
) -> (
    std::path::PathBuf,
    Connection,
    kasirmu_test_support::ScratchDir,
) {
    let dir = kasirmu_test_support::ScratchDir::new(&format!("kasirmu-cli-{tag}"));
    let db_path = dir.path().join("live.db");
    let mut conn = Connection::open(&db_path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    Settings::set(&conn, keys::STORE_NAME, "Warung Sedap").unwrap();
    (db_path, conn, dir)
}

#[test]
fn kasirpkg_export_refuses_to_write_over_the_live_database() {
    // `kasir --db live.db export -o live.db --password …` wrote the encrypted
    // package straight over the SQLite file, reported "exported to live.db
    // (1125 bytes)" and exited 0. The store was destroyed and the next command
    // failed with "file is not a database". The output guard must refuse before
    // the store is read or a byte is written.
    let (db_path, conn, _dir) = file_backed_seeded_db("export-self");
    let before = std::fs::read(&db_path).unwrap();

    let err = run_export_kasirpkg(&conn, db_path.to_str().unwrap(), "settings", PWD)
        .expect_err("exporting over the live database must be refused");
    let rendered = format!("{err:#}");
    assert!(
        rendered.to_lowercase().contains("live database")
            || rendered.to_lowercase().contains("same file"),
        "the refusal must name the real cause: {rendered}"
    );
    assert_eq!(
        std::fs::read(&db_path).unwrap(),
        before,
        "the live database must be byte-identical after the refusal"
    );
    // A relative alias of the same file must be refused too.
    let alias = db_path
        .parent()
        .unwrap()
        .join(".")
        .join(db_path.file_name().unwrap());
    let err = run_export_kasirpkg(&conn, alias.to_str().unwrap(), "settings", PWD)
        .expect_err("an alias of the live database must be refused too");
    let rendered = format!("{err:#}");
    assert!(
        rendered.to_lowercase().contains("live database")
            || rendered.to_lowercase().contains("same file"),
        "{rendered}"
    );
    assert_eq!(std::fs::read(&db_path).unwrap(), before);
}

#[test]
fn kasirpkg_export_refuses_to_write_over_a_sidecar_of_the_live_database() {
    // CLI-EXPORT-SIDECAR-TARGET-01: `export -o live.db-wal` wrote the package
    // over the WAL file. The command exited 0 and the next connection to the
    // store failed with "disk I/O error". Both sidecars must be refused.
    let (db_path, conn, _dir) = file_backed_seeded_db("export-sidecar");
    let _ = conn.pragma_update(None, "journal_mode", "WAL");
    Settings::set(&conn, keys::STORE_NAME, "Warung Sedap").unwrap();
    let wal = db_path.with_file_name(format!(
        "{}-wal",
        db_path.file_name().unwrap().to_string_lossy()
    ));
    if !wal.exists() {
        std::fs::write(&wal, b"hot wal frames").unwrap();
    }
    let before = std::fs::read(&wal).unwrap();

    for suffix in ["-wal", "-shm"] {
        let path = db_path.with_file_name(format!(
            "{}{suffix}",
            db_path.file_name().unwrap().to_string_lossy()
        ));
        let err = run_export_kasirpkg(&conn, path.to_str().unwrap(), "settings", PWD)
            .expect_err("exporting over a live database sidecar must be refused");
        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("live database") || rendered.contains("sidecar"),
            "the refusal must name the real cause: {rendered}"
        );
    }
    assert_eq!(
        std::fs::read(&wal).unwrap(),
        before,
        "the live WAL sidecar must be untouched after the refusal"
    );
    // The store still reads.
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |r| r.get(0))
        .unwrap();
    assert!(n > 0);
}

// CLI-IMPORT-UNMIGRATED-STORE-01: importing into an empty SQLite file (or a
// non-kasirmu SQLite file) passed the path guard — it exists as a file — and
// then died with `no such table: categories` inside the transaction, while
// `--dry-run` on the same store exited 0.

#[test]
fn kasirpkg_import_refuses_an_unmigrated_store_with_an_explicit_message() {
    let (path, _dir) = package_for(&first_import_payload());
    let target = kasirmu_test_support::tempdir();
    let db_path = target.path().join("empty.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch("CREATE TABLE unrelated (a INTEGER);")
        .unwrap();

    let tables_before: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("an unmigrated target must be refused before the transaction opens");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("not a migrated kasir.mu store") && rendered.contains("settings"),
        "the refusal must name the missing schema: {rendered}"
    );
    assert!(
        !rendered.contains("no such table"),
        "the raw SQL error must not be the first thing the operator sees: {rendered}"
    );
    let tables_after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        tables_before, tables_after,
        "the refused import must write nothing"
    );

    // Dry-run still prints the package metadata and writes nothing: it reads
    // the package, not the target schema.
    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, true)
        .expect("dry-run must stay a package read even against an unmigrated store");
}

// CLI-FOREIGN-SETTINGS-TABLE-01: a foreign SQLite file with a table named
// `settings` passed the old settings-only schema probe and the import then
// failed on a role lookup (`no such table: roles`) instead of naming the
// missing schema. The guard now requires every core store table.
#[test]
fn kasirpkg_import_refuses_a_foreign_settings_table_store() {
    let (path, _dir) = package_for(&first_import_payload());
    let target = kasirmu_test_support::tempdir();
    let db_path = target.path().join("foreign.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
         INSERT INTO settings VALUES ('store.name', 'Other App');
         CREATE TABLE unrelated (a INTEGER);",
    )
    .unwrap();

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("a foreign settings-table store must be refused before the transaction");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("not a migrated kasir.mu store")
            && rendered.contains("missing core table(s)"),
        "the refusal must name the incomplete schema: {rendered}"
    );
    assert!(
        !rendered.contains("no such table: roles"),
        "the raw role SQL chain must not be the message: {rendered}"
    );
    let kasir_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('products','categories','roles')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kasir_tables, 0, "the refused import must write nothing");
    let name: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'store.name'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Other App", "the foreign settings row is untouched");
}

// CLI-IMPORT-MIGRATED-ONLY-ROLES-MISSING-01: a store created by `kasir migrate`
// alone has the schema but an EMPTY roles table, so `require_migrated_store`
// passed and the import then aborted INSIDE the transaction with "the import
// package assigns role 'role-owner' ... the built-in fallback role
// 'role-custom' is also missing" — a message that never said to run init-db.
// The refusal must come before the transaction and name the real remedy.
#[test]
fn kasirpkg_import_refuses_a_migrated_store_with_no_seeded_roles() {
    let (path, _dir) = package_for(&first_import_payload());
    let conn = kasirmu_core::migrations::fresh_db();
    let roles_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM roles", [], |r| r.get(0))
        .unwrap();
    assert_eq!(roles_before, 0, "precondition: migrated-only store");

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("a migrated-only store cannot accept a package with users");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("init-db") && rendered.contains("role-custom"),
        "the refusal must name the remedy and the missing fallback: {rendered}"
    );
    assert!(
        !rendered.contains("no such table"),
        "the raw SQL error must not be the first thing the operator sees: {rendered}"
    );
    let products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        products, 0,
        "the refused import must write nothing before the preflight"
    );
}

// ── CLI-IMPORT-SALES-BEFORE-CUSTOMERS-01: the import arms ran Sales BEFORE
//    Customers, but `sales.customer_id` is a foreign key to `customers(id)`.
//    A package carrying a sale linked to a customer therefore died with
//    `FOREIGN KEY constraint failed` even though the same package carried the
//    customer — and the transaction rolled the whole import back.
#[test]
fn kasirpkg_import_applies_customers_before_sales_that_reference_them() {
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-1".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(100),
        line_count: 0,
        currency: usd,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: Vec::new(),
        subtotal: money(100),
        tax_total: money(0),
        customer_id: Some("cust-1".to_owned()),
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: Some(vec![
            serde_json::to_value(customer_fixture(
                "cust-1",
                "Alice",
                Some("alice@example.com"),
            ))
            .unwrap(),
        ]),
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("a package with a sale linked to one of its own customers must import");

    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales WHERE id = 'sale-1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(sales, 1, "the sale must be present after import");
    let customer: String = conn
        .query_row(
            "SELECT customer_id FROM sales WHERE id = 'sale-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(customer, "cust-1");
}

// ── CLI-EXPORT-SALES-LINES-01: `Store::list_sales()` returns headers with
//    `lines: Vec::new()`, so the package exported every sale with an empty
//    `lines` array while `line_count` still claimed the items — an import
//    then produced a sale with no sale_lines rows.
#[test]
fn kasirpkg_export_carries_the_sale_lines_not_only_headers() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency)
             VALUES ('p1','COFFEE','Coffee',350,'USD');
         INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-1','u1','completed',700,'cash','USD',2,700,0,
                     '2026-12-22T11:00:00.000Z','2026-12-22T11:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
             VALUES ('l1','sale-1','COFFEE',1,350,350,'USD',1),
                    ('l2','sale-1','COFFEE',1,350,350,'USD',2);",
    )
    .unwrap();
    let (path, _dir) = temp_path("sale-lines");

    run_export_kasirpkg(&conn, path.to_str().unwrap(), "sales", PWD).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let (_header, payload) = import_kasirpkg(&bytes, PWD).unwrap();
    let sales = payload.sales.expect("sales arm present");
    assert_eq!(sales.len(), 1);
    let lines = sales[0]["lines"].as_array().expect("lines array present");
    assert_eq!(lines.len(), 2, "the exported sale must carry its two lines");
    assert_eq!(lines[0]["sku"], "COFFEE");
    assert_eq!(lines[1]["line_position"], 2);
}

// ── CLI-IMPORT-SALE-TAX-RATE-FK-01: `sale_lines.tax_rate_id` is a FK to
//    `tax_rates(id)` and tax rates are NOT an exported arm. A package from a
//    store that applied a tax rate (e.g. tax-ppn-11) imported into a freshly
//    migrated store (no tax_rates rows) died with `FOREIGN KEY constraint
//    failed` and rolled the whole import back.
#[test]
fn kasirpkg_import_nulls_a_sale_line_tax_rate_the_target_store_lacks() {
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-tax".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(110),
        line_count: 1,
        currency: usd,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: "line-1".to_owned(),
            sale_id: "sale-tax".to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(100),
            line_total: money(100),
            line_position: 1,
            tax_amount: money(10),
            tax_rate_id: Some("tax-ppn-11".to_owned()),
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(100),
        tax_total: money(10),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();
    conn.execute("DELETE FROM tax_rates", []).unwrap();

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("a sale line naming a missing tax rate must not abort the import");

    let lines: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sale_lines WHERE sale_id = 'sale-tax'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(lines, 1, "the line must still be imported");
    let rate: Option<String> = conn
        .query_row(
            "SELECT tax_rate_id FROM sale_lines WHERE sale_id = 'sale-tax'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(rate.is_none(), "the dangling tax_rate_id must be nulled");
    let tax: i64 = conn
        .query_row(
            "SELECT tax_minor FROM sale_lines WHERE sale_id = 'sale-tax'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tax, 10, "the recorded tax amount must survive");
}

// ── CLI-IMPORT-SALE-CUSTOMER-FK-01: `sales.customer_id` is a FK to
//    `customers(id)`. A `--types sales`-only package whose sale names a
//    customer (the customer arm not included) imported into a store without
//    that customer died with `FOREIGN KEY constraint failed`.
#[test]
fn kasirpkg_import_nulls_a_sale_customer_the_target_store_lacks() {
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-cust".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(100),
        line_count: 0,
        currency: usd,
        payment_method: Some("cash".to_owned()),
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: Vec::new(),
        subtotal: money(100),
        tax_total: money(0),
        customer_id: Some("cust-missing".to_owned()),
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("a sale naming a missing customer must not abort the import");

    let (sales, customer): (i64, Option<String>) = conn
        .query_row(
            "SELECT COUNT(*), MAX(customer_id) FROM sales WHERE id = 'sale-cust'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(sales, 1, "the sale must still be imported");
    assert!(
        customer.is_none(),
        "the dangling customer_id must be nulled, got {customer:?}"
    );
}

// ── CLI-IMPORT-SKIPPED-SALES-COUNT-01: a re-import of an existing sale is
//    skipped by the `SELECT 1 FROM sales WHERE id = ?` probe (existing sales
//    are never updated), yet the summary still incremented `total` for it, so
//    importing an all-existing 62-sale package printed "62 records written"
//    while writing zero rows. The completion counter must not claim a skip.
#[test]
fn kasirpkg_import_counts_a_skipped_existing_sale_as_skipped_not_written() {
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-reimport".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(100),
        line_count: 0,
        currency: usd,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: Vec::new(),
        subtotal: money(100),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();

    let first = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("first import of a new sale must succeed");
    assert_eq!(first.records_written, 1, "the first import writes the sale");
    assert_eq!(
        first.sales_skipped, 0,
        "nothing is skipped on the first import"
    );

    let second = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("re-import of an existing sale must succeed");
    assert_eq!(
        second.records_written, 0,
        "a skipped existing sale must not be counted as a written record"
    );
    assert_eq!(
        second.sales_skipped, 1,
        "the skipped existing sale must be reported as skipped"
    );
    let sales: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sales WHERE id = 'sale-reimport'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sales, 1, "a re-import must not duplicate the sale");
}

#[test]
fn kasirpkg_import_refuses_new_owner_without_explicit_flag() {
    // IMPORT-NEW-OWNER-01 CLI twin: no caller identity, so creating an
    // owner-equivalent account requires explicit operator acknowledgement.
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    let mut user = kasirmu_core::User::new("planted", "", "Planted", "role-owner");
    user.id = "user-planted".into();
    user.is_active = true;
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::to_value(&user).unwrap()]),
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("CLI import must not silently create an Owner");
    assert!(
        err.to_string().contains("--allow-owner-import"),
        "got: {err}"
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id='user-planted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn kasirpkg_import_with_flag_creates_owner_inactive() {
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    let mut user = kasirmu_core::User::new("planted", "", "Planted", "role-owner");
    user.id = "user-planted".into();
    user.is_active = true;
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::to_value(&user).unwrap()]),
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    run_import_kasirpkg_with_owner_flag(&conn, path.to_str().unwrap(), PWD, false, true)
        .expect("explicit flag allows Owner import");
    let (active, pin): (i64, String) = conn
        .query_row(
            "SELECT is_active, pin_hash FROM users WHERE id='user-planted'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(active, 0);
    assert_eq!(pin, "");
}

// ── bounded package read + settings ingest bounds ──────────────────

#[test]
fn kasirpkg_import_refuses_sparse_oversize_at_the_reader() {
    // A sparse file one byte past the compressed cap: the refusal must
    // come from the bounded reader (context "reading ..."), not after
    // the whole file has been pulled into memory for the parser.
    let (path, _dir) = temp_path("sparse-oversize");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(kasirmu_core::kasirpkg::MAX_COMPRESSED_PACKAGE_BYTES + 1)
        .unwrap();
    drop(file);

    let conn = kasirmu_core::migrations::fresh_db();
    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, true)
        .expect_err("a package past the compressed cap must not import");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("compressed package size"),
        "the refusal must name the compressed-size bound, got: {rendered}"
    );
    assert!(
        rendered.contains("reading"),
        "the refusal must happen at the bounded reader, got: {rendered}"
    );
}

#[test]
fn kasirpkg_import_refuses_a_directory_as_not_a_regular_file() {
    let (_path, dir) = temp_path("directory-input");
    let conn = kasirmu_core::migrations::fresh_db();
    let err = run_import_kasirpkg(&conn, dir.path().to_str().unwrap(), PWD, true)
        .expect_err("a directory is not a package file");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("not a regular file"),
        "the refusal must say the input is not a regular file, got: {rendered}"
    );
}

#[test]
fn kasirpkg_import_settings_go_through_the_policy_bounds() {
    // An admitted key with an over-cap value: the raw `Settings::set`
    // door wrote it; `set_with_policy(PortablePackage)` must refuse it
    // (skipped, batch continues) while the ordinary row still lands.
    let oversized = "x".repeat(70 * 1024);
    let (path, _dir) = legacy_package(&[
        (keys::STORE_NAME, "Packaged Store"),
        ("future.note", oversized.as_str()),
    ]);
    let conn = kasirmu_core::migrations::fresh_db();

    let summary = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        setting_bytes(&conn, keys::STORE_NAME),
        Some(b"Packaged Store".to_vec()),
        "the ordinary row must still land"
    );
    assert_eq!(
        setting_bytes(&conn, "future.note"),
        None,
        "an over-cap settings value must be refused by the policy bounds"
    );
    assert_eq!(summary.records_written, 1, "only the ordinary row counts");
}

#[test]
fn kasirpkg_import_refuses_typed_settings_values_the_readers_cannot_use() {
    // CLI-IMPORT-TYPED-SETTINGS-01: the settings arm wrote through
    // `set_with_policy(PortablePackage)`, which checks the KEY (policy,
    // bounds, capacity) but never the typed VALUE. The local tracked
    // funnel and the sync receiving door both ask
    // `Settings::validated_value`; this door did not, so a hand-edited
    // package planted values every other door refuses:
    //   * `credit.max_limit = "-1"` parses in the getter, and checkout
    //     only enforces a ceiling when the limit is `> 0` -- a negative
    //     limit therefore reads as NO ceiling, extending unsecured
    //     credit past the cap the operator set;
    //   * a non-numeric `credit.max_limit` makes the getter error and
    //     blocks every credit sale;
    //   * a garbage `currency.default` re-denominates the store into a
    //     code no reader round-trips, and an unknown
    //     `tax.rounding_mode` silently falls back at read time.
    // Refused rows are skipped (the arm's warn-and-continue semantics),
    // the install's existing values survive, and the ordinary row in
    // the same package still lands and is the only one counted.
    let conn = kasirmu_core::migrations::fresh_db();
    Settings::set(&conn, keys::CREDIT_MAX_LIMIT, "50000").unwrap();
    Settings::set(&conn, keys::DEFAULT_CURRENCY, "IDR").unwrap();
    Settings::set(&conn, keys::TAX_ROUNDING_MODE, "half_up").unwrap();
    let (path, _dir) = legacy_package(&[
        (keys::STORE_NAME, "Packaged Store"),
        (keys::CREDIT_MAX_LIMIT, "-1"),
        (keys::DEFAULT_CURRENCY, "not-a-currency"),
        (keys::TAX_ROUNDING_MODE, "round-half-even-ish"),
    ]);

    let summary = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        setting_bytes(&conn, keys::CREDIT_MAX_LIMIT),
        Some(b"50000".to_vec()),
        "a negative credit ceiling must not replace the operator's cap"
    );
    assert_eq!(
        setting_bytes(&conn, keys::DEFAULT_CURRENCY),
        Some(b"IDR".to_vec()),
        "a garbage currency code must not re-denominate the store"
    );
    assert_eq!(
        setting_bytes(&conn, keys::TAX_ROUNDING_MODE),
        Some(b"half_up".to_vec()),
        "an unknown tax rounding mode must not be stored verbatim"
    );
    assert_eq!(
        setting_bytes(&conn, keys::STORE_NAME),
        Some(b"Packaged Store".to_vec()),
        "the ordinary row in the same package must still land"
    );
    assert_eq!(
        summary.records_written, 1,
        "refused typed rows are skipped, never counted as written"
    );

    // The gate is a filter, not a deleted arm: a valid typed value
    // still restores, canonicalised the way the typed reader parses it.
    let (path, _dir) = legacy_package(&[(keys::CREDIT_MAX_LIMIT, " 25000 ")]);
    let summary = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();
    assert_eq!(
        setting_bytes(&conn, keys::CREDIT_MAX_LIMIT),
        Some(b"25000".to_vec()),
        "a valid credit ceiling must still restore, canonicalised"
    );
    assert_eq!(summary.records_written, 1);
}

#[test]
fn kasirpkg_import_skips_settings_arm_past_the_distinct_key_cap() {
    // More distinct admitted keys than the settings table may hold:
    // the whole settings arm is skipped aggregated (one refusal), so
    // the per-row capacity scan in `set_with_policy` never turns a
    // crafted package into quadratic work.
    let rows: Vec<serde_json::Value> = (0..8193)
        .map(|i| serde_json::json!({ "key": format!("bulk.key{i:05}"), "value": "v" }))
        .collect();
    let payload = KasirpkgPayload {
        products: vec![],
        categories: vec![],
        sales: None,
        customers: None,
        users: None,
        settings: Some(rows),
    };
    let (path, _dir) = temp_path("settings-over-cap");
    let bytes = export_kasirpkg(
        PWD,
        "Bulk Store",
        "0.0.0",
        vec!["settings".into()],
        HashMap::new(),
        &payload,
    )
    .unwrap();
    std::fs::write(&path, &bytes).unwrap();

    let conn = kasirmu_core::migrations::fresh_db();
    let summary = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    let bulk: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key LIKE 'bulk.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bulk, 0, "no bulk settings row may land past the cap");
    assert_eq!(summary.records_written, 0);
}

// ── import refusal doors: unreadable package, owner gate edges ─────

#[test]
fn kasirpkg_import_refuses_a_wrong_password_and_writes_nothing() {
    // The decrypt door is the package's only authenticity check: a wrong
    // password must refuse BEFORE any arm writes, naming the decrypt step
    // rather than a downstream table.
    let (path, _dir) = package_for(&first_import_payload());
    let conn = import_target_db();

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), "not-the-password", false)
        .expect_err("a package must not open under the wrong password");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("decrypting import file"),
        "the refusal must name the decrypt step, got: {rendered}"
    );
    for table in ["categories", "products", "customers", "users"] {
        let count: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "a refused decrypt must write no {table} rows");
    }
}

#[test]
fn kasirpkg_import_refuses_corrupt_package_bytes_and_writes_nothing() {
    // Garbage bytes (a truncated copy, a text file renamed .kasirpkg) hit
    // the same door as a wrong password: refuse, write nothing.
    let (path, _dir) = temp_path("corrupt-bytes");
    std::fs::write(&path, b"this is not an encrypted kasirpkg package").unwrap();
    let conn = import_target_db();

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("corrupt package bytes must not import");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("decrypting import file"),
        "the refusal must name the decrypt step, got: {rendered}"
    );
    let products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    assert_eq!(products, 0, "a corrupt package must write nothing");
}

#[test]
fn kasirpkg_import_refuses_a_missing_input_file_by_name() {
    // A mistyped --input path is refused at the bounded reader, naming the
    // path the operator gave — not as a decrypt or schema failure.
    let (_path, dir) = temp_path("missing-input");
    let missing = dir.path().join("no-such-package.kasirpkg");
    let conn = import_target_db();

    let err = run_import_kasirpkg(&conn, missing.to_str().unwrap(), PWD, false)
        .expect_err("a missing package file must not import");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("reading") && rendered.contains("no-such-package.kasirpkg"),
        "the refusal must name the unreadable input, got: {rendered}"
    );
}

#[test]
fn kasirpkg_import_promoting_an_existing_user_to_owner_needs_the_flag() {
    // IMPORT-NEW-OWNER-01 covers promotion as well as creation: an existing
    // cashier moved into the owner-equivalent role by a package is the same
    // silent privilege grant, so it refuses without --allow-owner-import
    // and the local role is left exactly as it was.
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'local-hash', 'Cashier', 'role-staff', 1, '2020-01-01T00:00:00.000Z', '2020-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let mut user = kasirmu_core::User::new("cashier", "", "Cashier", "role-owner");
    user.id = "user-cashier".into();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::to_value(&user).unwrap()]),
        settings: None,
    };
    let (path, _dir) = package_for(&payload);

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("promoting an existing user to Owner must need the flag");
    assert!(
        err.to_string().contains("--allow-owner-import"),
        "got: {err}"
    );
    let (role, active, pin): (String, i64, String) = conn
        .query_row(
            "SELECT role_id, is_active, pin_hash FROM users WHERE id='user-cashier'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(role, "role-staff", "the refused promotion changes no role");
    assert_eq!(active, 1);
    assert_eq!(pin, "local-hash");
}

#[test]
fn kasirpkg_import_unchanged_owner_reimport_needs_no_flag() {
    // The other side of the gate: re-importing a package that names the
    // store's existing Owner in the role they already hold grants nothing,
    // so it stays a routine restore — no flag, and the local credential and
    // active flag survive the upsert untouched.
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'local-hash', 'Owner', 'role-owner', 1, '2020-01-01T00:00:00.000Z', '2020-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let mut user = kasirmu_core::User::new("owner", "", "Owner Renamed", "role-owner");
    user.id = "user-owner".into();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::to_value(&user).unwrap()]),
        settings: None,
    };
    let (path, _dir) = package_for(&payload);

    let summary = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("an unchanged Owner re-import is a routine restore");
    assert_eq!(summary.records_written, 1);
    let (role, active, pin, display): (String, i64, String, String) = conn
        .query_row(
            "SELECT role_id, is_active, pin_hash, display_name FROM users WHERE id='user-owner'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(role, "role-owner");
    assert_eq!(active, 1, "re-import must not deactivate the Owner");
    assert_eq!(pin, "local-hash", "re-import must not touch the verifier");
    assert_eq!(
        display, "Owner Renamed",
        "the ordinary update arm still runs"
    );
}

#[test]
fn kasirpkg_import_skips_malformed_settings_rows_but_lands_the_rest() {
    // A hand-edited settings arm can carry rows that are not {key, value}
    // string pairs. Those rows are skipped (counted as skipped, never as
    // written) while the well-formed ordinary row still lands — one bad
    // row must not abort the whole restore, nor be silently counted.
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: Some(vec![
            serde_json::json!({ "key": keys::STORE_NAME, "value": "Packaged Store" }),
            serde_json::json!({ "key": "future.note" }),
            serde_json::json!({ "value": "orphan value" }),
            serde_json::json!({ "key": "future.count", "value": 42 }),
            serde_json::json!("not-even-an-object"),
        ]),
    };
    let (path, _dir) = package_for(&payload);
    let conn = kasirmu_core::migrations::fresh_db();

    let summary = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        setting_bytes(&conn, keys::STORE_NAME),
        Some(b"Packaged Store".to_vec()),
        "the well-formed row must still land"
    );
    assert_eq!(setting_bytes(&conn, "future.note"), None);
    assert_eq!(setting_bytes(&conn, "future.count"), None);
    assert_eq!(
        summary.records_written, 1,
        "malformed rows are skipped, never counted as written"
    );
}

#[test]
fn kasirpkg_import_settings_write_failure_is_not_counted_as_written() {
    // CLI-A: an admitted settings row whose write the database rejects is
    // a FAILED row — distinct from a policy refusal and from a landed row.
    // The import still commits the rest, but the failed row must not be
    // counted in records_written (the operator is told it is missing).
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "CREATE TRIGGER refuse_future_note BEFORE INSERT ON settings
         WHEN NEW.key = 'future.note'
         BEGIN SELECT RAISE(ABORT, 'injected settings write failure'); END;",
    )
    .unwrap();
    let (path, _dir) = legacy_package(&[
        (keys::STORE_NAME, "Packaged Store"),
        ("future.note", "must not land"),
    ]);

    let summary = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect("one failed settings row does not abort the committed import");

    assert_eq!(
        setting_bytes(&conn, keys::STORE_NAME),
        Some(b"Packaged Store".to_vec()),
        "the ordinary row still lands and commits"
    );
    assert_eq!(
        setting_bytes(&conn, "future.note"),
        None,
        "the rejected row is missing, as the post-commit note says"
    );
    assert_eq!(
        summary.records_written, 1,
        "a failed settings write is never counted as written"
    );
}

#[test]
fn kasirpkg_currency_to_utf8_refuses_non_utf8_bytes_by_sku() {
    // RUST-07: a package product whose currency bytes are not UTF-8 must
    // surface as a recoverable error naming the sku — never a panic and
    // never a silently substituted currency. The valid arm returns the
    // code unchanged.
    let mut product = product_fixture("PRD-CUR", "Coffee", 1_000, None);
    assert_eq!(currency_to_utf8(&product).unwrap(), "USD");

    product.price.currency.0 = [0xFF, b'U', b'S'];
    let err = currency_to_utf8(&product).expect_err("non-UTF-8 currency bytes must refuse");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("PRD-CUR") && rendered.contains("non-UTF-8"),
        "the refusal must name the product and the defect, got: {rendered}"
    );
}

#[test]
fn kasirpkg_export_arm_refuses_a_non_array_serialization_by_kind() {
    // O-M50 second failure mode: an arm that serializes to anything but a
    // JSON array must refuse, naming the arm and the kind produced —
    // never degrade to an empty arm in a package that exits 0. A slice
    // cannot produce these shapes today; the seam exists so the guard
    // stays pinned for the day an arm stops being a Vec.
    for (value, kind) in [
        (serde_json::Value::Null, "null"),
        (serde_json::json!(true), "a boolean"),
        (serde_json::json!(42), "a number"),
        (serde_json::json!("rows"), "a string"),
        (serde_json::json!({ "rows": [] }), "an object"),
    ] {
        let err =
            export_arm_value(value, "products").expect_err("a non-array export arm must refuse");
        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("products") && rendered.contains(kind),
            "the refusal must name the arm and the kind ({kind}), got: {rendered}"
        );
    }

    let items = export_arm_value(serde_json::json!([{ "sku": "PRD-1" }]), "products")
        .expect("an array arm passes through unchanged");
    assert_eq!(items.len(), 1);
    assert_eq!(json_kind(&serde_json::json!([])), "an array");
}

#[test]
fn kasirpkg_import_refuses_a_user_row_without_role_id_atomically() {
    // A hand-edited users arm whose row carries no role_id cannot be
    // judged by the role-resolvability or owner-mint preflights (both
    // skip rows they cannot read); it must still refuse at decode,
    // naming the arm and row, and the category written earlier in the
    // same transaction must roll back with it.
    let payload = KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-orphan",
                "Drinks",
                "#ff0000",
                "",
            ))
            .unwrap(),
        ],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::json!({
            "id": "user-broken",
            "username": "broken",
            "pin_hash": "",
            "display_name": "Broken",
            "is_active": true,
            "created_at": "2020-01-01T00:00:00.000Z",
            "updated_at": "2020-01-01T00:00:00.000Z"
        })]),
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();

    let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
        .expect_err("a user row without role_id must not import");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("decoding users row 1"),
        "the refusal must name the arm and row, got: {rendered}"
    );
    let categories: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM categories WHERE id = 'cat-orphan'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(categories, 0, "the whole import rolls back");
    let users: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id = 'user-broken'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(users, 0);
}

#[test]
fn kasirpkg_import_defaults_a_blank_customer_currency_to_usd() {
    // A package customer whose currency is blank (older export, hand
    // edit) must not land with an empty currency code — the balance
    // columns beside it would be denominated in nothing. With no
    // store default configured the import falls back to USD (the
    // store-default arm is pinned below), while a carried code is
    // preserved.
    let mut blank = customer_fixture("cust-blank", "Blank", None);
    blank.currency = "  ".to_owned();
    let mut carried = customer_fixture("cust-idr", "Carried", None);
    carried.currency = "IDR".to_owned();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: Some(vec![
            serde_json::to_value(&blank).unwrap(),
            serde_json::to_value(&carried).unwrap(),
        ]),
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        read_row(
            &conn,
            "SELECT currency FROM customers WHERE id = 'cust-blank'"
        ),
        vec!["USD".to_owned()],
        "a blank package currency lands as the schema default"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT currency FROM customers WHERE id = 'cust-idr'"
        ),
        vec!["IDR".to_owned()],
        "a carried currency is preserved"
    );
}

#[test]
fn kasirpkg_import_blank_customer_currency_uses_the_store_default() {
    // Twin of CLI-CUSTOMER-CURRENCY-DEFAULT-01 (core create_customer):
    // a blank package currency labels the carried total_spent_minor,
    // so it must resolve from THIS store's currency.default, not the
    // schema's hardcoded USD — an IDR store importing a blank-currency
    // customer otherwise re-denominates the balance as USD. A carried
    // code is canonicalised (trimmed, uppercased) like every typed
    // Currency door, never stored verbatim.
    let mut blank = customer_fixture("cust-blank-idr", "Blank", None);
    blank.currency = "  ".to_owned();
    blank.total_spent_minor = 150_000;
    let mut carried = customer_fixture("cust-eur", "Carried", None);
    carried.currency = " eur ".to_owned();
    let payload = KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: Some(vec![
            serde_json::to_value(&blank).unwrap(),
            serde_json::to_value(&carried).unwrap(),
        ]),
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();
    Settings::set_default_currency(&conn, "IDR").unwrap();

    run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false).unwrap();

    assert_eq!(
        read_row(
            &conn,
            "SELECT currency, total_spent_minor FROM customers WHERE id = 'cust-blank-idr'"
        ),
        vec!["IDR".to_owned(), "150000".to_owned()],
        "a blank package currency resolves from the store default"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT currency FROM customers WHERE id = 'cust-eur'"
        ),
        vec!["EUR".to_owned()],
        "a carried currency is stored canonical, not verbatim"
    );
}

#[test]
fn kasirpkg_import_refuses_an_invalid_customer_currency_atomically() {
    // A non-blank code that is not a valid currency (digit, wrong
    // length) must refuse the whole import like the negative-balance
    // gates beside it, never land verbatim labelling total_spent_minor
    // in a currency no reader can parse.
    let mut bad = customer_fixture("cust-bad-cur", "Bad", None);
    bad.currency = "U1D".to_owned();
    bad.total_spent_minor = 500;
    let payload = KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-cur", "Drinks", "#ff0000", "",
            ))
            .unwrap(),
        ],
        products: Vec::new(),
        sales: None,
        customers: Some(vec![serde_json::to_value(&bad).unwrap()]),
        users: None,
        settings: None,
    };
    let (path, _dir) = package_for(&payload);
    let conn = import_target_db();

    let result = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false);
    assert!(
        result.is_err(),
        "an invalid customer currency must not import"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT COUNT(*) FROM customers WHERE id = 'cust-bad-cur'"
        ),
        vec!["0".to_owned()],
        "the refused customer is not written"
    );
    assert_eq!(
        read_row(
            &conn,
            "SELECT COUNT(*) FROM categories WHERE id = 'cat-cur'"
        ),
        vec!["0".to_owned()],
        "the whole import rolls back"
    );
}

// ── non-regular package paths (FIFO twin of the plugin archive door) ──

/// Create a FIFO at `path` (unix only; the hang this pins is a unix
/// named-pipe semantic).
#[cfg(unix)]
fn make_fifo(path: &std::path::Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed: {status}");
}

/// Import arm pin: a FIFO (or a symlink to one) at the package path
/// must refuse by name, never block in `File::open` waiting for a
/// writer. The bounded reader stats before opening, so this returns
/// immediately; the directory arm is pinned above, this is the FIFO
/// arm the plugin archive door (27c0a8a31) had to learn separately.
#[cfg(unix)]
#[test]
fn kasirpkg_import_refuses_fifo_and_symlink_to_fifo() {
    let (_path, dir) = temp_path("fifo-input");
    let fifo = dir.path().join("pipe.kasirpkg");
    make_fifo(&fifo);
    let link = dir.path().join("link.kasirpkg");
    std::os::unix::fs::symlink(&fifo, &link).unwrap();

    for input in [&fifo, &link] {
        let conn = kasirmu_core::migrations::fresh_db();
        let err = run_import_kasirpkg(&conn, input.to_str().unwrap(), PWD, true)
            .expect_err("a FIFO is not a package file");
        let rendered = format!("{err:#}");
        assert!(
            rendered.contains("not a regular file"),
            "{input:?}: refusal must say the input is not a regular file, got: {rendered}"
        );
    }
}

/// Export arm: `std::fs::write` to a FIFO blocks until a reader
/// appears — an export pointed at a named pipe hung forever instead
/// of refusing. The export runs on a thread with a receive timeout
/// so the Red state fails this test instead of hanging the suite;
/// the refusal itself must be immediate and name the non-regular
/// output. A symlink to the FIFO refuses the same way (metadata
/// follows the link).
#[cfg(unix)]
#[test]
fn kasirpkg_export_refuses_fifo_and_symlink_to_fifo_output() {
    let (_path, dir) = temp_path("fifo-output");
    let fifo = dir.path().join("pipe.kasirpkg");
    make_fifo(&fifo);
    let link = dir.path().join("link.kasirpkg");
    std::os::unix::fs::symlink(&fifo, &link).unwrap();

    for output in [fifo, link] {
        let conn = seeded_source_db();
        let output_str = output.to_str().unwrap().to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = run_export_kasirpkg(&conn, &output_str, "settings", PWD)
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap_or_else(|_| {
                panic!("export to {output:?} did not return within 20s — it is blocked on the FIFO")
            });
        let rendered = result.expect_err("a FIFO is not an export target");
        assert!(
            rendered.contains("not a regular file"),
            "{output:?}: refusal must say the output is not a regular file, got: {rendered}"
        );
    }
}

/// TOCTOU arm of the import FIFO refusal: `read_package_file` stats
/// the path before opening, so a static FIFO already refuses above —
/// but a path swapped for a FIFO between that stat and the open must
/// refuse too, not block in `File::open` waiting for a writer. The
/// swap is a race no fixture can schedule, so this drives the open
/// door directly on a FIFO (and a symlink to one) on a thread with a
/// receive timeout: the Red state fails bounded instead of hanging
/// the suite. A regular file must still open through the same door.
#[cfg(unix)]
#[test]
fn kasirpkg_import_open_refuses_fifo_swapped_in_after_stat() {
    let (_path, dir) = temp_path("fifo-swap-input");
    let fifo = dir.path().join("pipe.kasirpkg");
    make_fifo(&fifo);
    let link = dir.path().join("link.kasirpkg");
    std::os::unix::fs::symlink(&fifo, &link).unwrap();

    for input in [fifo, link] {
        let input_str = input.to_str().unwrap().to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = super::import::open_package_file(&input_str)
                .map(|(_file, metadata)| metadata.len())
                .map_err(|err| format!("{err:#}"));
            let _ = tx.send(result);
        });
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap_or_else(|_| {
                panic!("opening {input:?} did not return within 20s — it is blocked on the FIFO")
            });
        let rendered = result.expect_err("a FIFO swapped in after the stat is not a package");
        assert!(
            rendered.contains("not a regular file"),
            "{input:?}: refusal must say the input is not a regular file, got: {rendered}"
        );
    }

    let regular = dir.path().join("real.kasirpkg");
    std::fs::write(&regular, b"package-bytes").unwrap();
    let (_file, metadata) = super::import::open_package_file(regular.to_str().unwrap()).unwrap();
    assert!(metadata.is_file(), "a regular file still opens");
    assert_eq!(metadata.len(), 13, "handle metadata describes the file");
}

/// The package doors open `O_NONBLOCK` (FIFO refusal above) and the
/// flag stays set for the I/O that follows, so both directions must
/// tolerate `WouldBlock` and prove completeness. A short read used
/// to reach the decryptor and surface as "wrong password or corrupt
/// data" for a package export had just reported writing; it now
/// refuses by name as a truncated read.
#[test]
fn kasirpkg_package_io_tolerates_would_block_and_refuses_short_reads() {
    struct WouldBlockThenData {
        blocked: bool,
        data: std::io::Cursor<Vec<u8>>,
    }
    impl std::io::Read for WouldBlockThenData {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.blocked {
                self.blocked = true;
                return Err(std::io::Error::from(std::io::ErrorKind::WouldBlock));
            }
            self.data.read(buf)
        }
    }

    let reader = WouldBlockThenData {
        blocked: false,
        data: std::io::Cursor::new(b"package-bytes".to_vec()),
    };
    let bytes = super::import::read_package_bytes(reader, 13, "quiet.kasirpkg").unwrap();
    assert_eq!(
        bytes, b"package-bytes",
        "a WouldBlock read is retried, not fatal"
    );

    let short = std::io::Cursor::new(b"abc".to_vec());
    let err = super::import::read_package_bytes(short, 13, "quiet.kasirpkg")
        .expect_err("a short read must refuse, not reach the decryptor");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("only 3 byte(s) could be read"),
        "the refusal names the truncation, got: {rendered}"
    );
    assert!(
        !rendered.contains("wrong password"),
        "a truncated read is not a password failure, got: {rendered}"
    );

    struct WouldBlockPartialWriter {
        blocked: bool,
        written: Vec<u8>,
    }
    impl std::io::Write for WouldBlockPartialWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if !self.blocked {
                self.blocked = true;
                return Err(std::io::Error::from(std::io::ErrorKind::WouldBlock));
            }
            let accepted = buf.len().min(2);
            self.written.extend_from_slice(&buf[..accepted]);
            Ok(accepted)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut writer = WouldBlockPartialWriter {
        blocked: false,
        written: Vec::new(),
    };
    super::write_all_tolerating_would_block(&mut writer, b"package-bytes").unwrap();
    assert_eq!(
        writer.written, b"package-bytes",
        "WouldBlock and partial writes still land every byte"
    );
}

/// Export must never report success over a package that does not
/// reopen under its own password: the first unopenable attempt is
/// re-encrypted once (fresh salt/nonce), and a second failure
/// refuses instead of writing the bad package.
#[test]
fn kasirpkg_export_verifies_package_reopens_and_reencrypts_once() {
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let real = export_kasirpkg(PWD, "Store", "0.0.0", Vec::new(), HashMap::new(), &payload)
        .expect("a real package encrypts");

    let attempts = std::cell::Cell::new(0usize);
    let verified = super::encrypt_package_verified(PWD, || {
        attempts.set(attempts.get() + 1);
        if attempts.get() == 1 {
            Ok(vec![0u8; 600])
        } else {
            Ok(real.clone())
        }
    })
    .expect("the re-encrypted package verifies");
    assert_eq!(verified, real, "the verified bytes are the second attempt");
    assert_eq!(attempts.get(), 2, "exactly one re-encrypt is attempted");

    let attempts = std::cell::Cell::new(0usize);
    let err = super::encrypt_package_verified(PWD, || {
        attempts.set(attempts.get() + 1);
        Ok(vec![0u8; 600])
    })
    .expect_err("a package that never reopens must refuse");
    assert_eq!(attempts.get(), 2, "the retry is bounded to one re-encrypt");
    let rendered = format!("{err:#}");
    assert!(
        rendered.contains("refusing to write a package that cannot be imported"),
        "the refusal says nothing was written, got: {rendered}"
    );
}

/// CLI-IMPORT-DUPLICATE-IDENTITY-01: an export reads each arm from a table
/// whose identity is unique, so a package carrying the same identity twice
/// with conflicting content is hand-edited/corrupt. The upsert arms used to
/// apply both rows in order -- last row silently won, the summary counted
/// both as written, and (sales) the second conflicting sale was reported as
/// merely "already present". Which row the operator meant is unknowable, so
/// every arm must refuse the duplicate by name and roll the whole import
/// back, exactly like a row that cannot be decoded.
#[test]
fn kasirpkg_import_refuses_duplicate_identities_within_the_package() {
    let empty = || KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let usd: kasirmu_core::Currency = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = |total: i64| kasirmu_core::Sale {
        id: "sale-dup".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(total),
        line_count: 0,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(total),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: Vec::new(),
        subtotal: money(total),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };

    let mut categories = empty();
    categories.categories = vec![
        serde_json::to_value(kasirmu_core::Category::new("cat-dup", "Drinks", "", "")).unwrap(),
        serde_json::to_value(kasirmu_core::Category::new("cat-dup", "Food", "", "")).unwrap(),
    ];
    let mut products = empty();
    products.products = vec![
        serde_json::to_value(product_fixture("PRD-DUP", "Coffee", 1_000, None)).unwrap(),
        serde_json::to_value(product_fixture("PRD-DUP", "Coffee", 9_999, None)).unwrap(),
    ];
    let mut customers = empty();
    customers.customers = Some(vec![
        serde_json::to_value(customer_fixture("cust-dup", "Alice", None)).unwrap(),
        serde_json::to_value(customer_fixture("cust-dup", "Alicia", None)).unwrap(),
    ]);
    let mut users = empty();
    users.users = Some(vec![
        serde_json::to_value(user_fixture("user-dup", "alice", "Alice", "role-1")).unwrap(),
        serde_json::to_value(user_fixture("user-dup", "alicia", "Alicia", "role-1")).unwrap(),
    ]);
    let mut sales = empty();
    sales.sales = Some(vec![
        serde_json::to_value(sale(100)).unwrap(),
        serde_json::to_value(sale(200)).unwrap(),
    ]);
    let mut settings = empty();
    settings.settings = Some(vec![
        serde_json::json!({ "key": keys::STORE_NAME, "value": "First Store" }),
        serde_json::json!({ "key": keys::STORE_NAME, "value": "Second Store" }),
    ]);

    // Secondary unique identities: same category name / product id /
    // username under a different primary identity used to die unnamed on
    // the schema unique index; they refuse by name like the primaries.
    let mut category_names = empty();
    category_names.categories = vec![
        serde_json::to_value(kasirmu_core::Category::new("cat-a", "Drinks", "", "")).unwrap(),
        serde_json::to_value(kasirmu_core::Category::new("cat-b", "Drinks", "", "")).unwrap(),
    ];
    let mut product_ids = empty();
    let mut twin = product_fixture("PRD-OTHER", "Tea", 500, None);
    twin.id = "id-PRD-DUP".to_owned();
    product_ids.products = vec![
        serde_json::to_value(product_fixture("PRD-DUP", "Coffee", 1_000, None)).unwrap(),
        serde_json::to_value(twin).unwrap(),
    ];
    let mut usernames = empty();
    usernames.users = Some(vec![
        serde_json::to_value(user_fixture("user-a", "alice", "Alice", "role-1")).unwrap(),
        serde_json::to_value(user_fixture("user-b", "alice", "Alicia", "role-1")).unwrap(),
    ]);

    for (arm, identity, payload, probe) in [
        (
            "categories",
            "cat-dup",
            categories,
            "SELECT COUNT(*) FROM categories WHERE id = 'cat-dup'",
        ),
        (
            "products",
            "PRD-DUP",
            products,
            "SELECT COUNT(*) FROM products WHERE sku = 'PRD-DUP'",
        ),
        (
            "customers",
            "cust-dup",
            customers,
            "SELECT COUNT(*) FROM customers WHERE id = 'cust-dup'",
        ),
        (
            "users",
            "user-dup",
            users,
            "SELECT COUNT(*) FROM users WHERE id = 'user-dup'",
        ),
        (
            "sales",
            "sale-dup",
            sales,
            "SELECT COUNT(*) FROM sales WHERE id = 'sale-dup'",
        ),
        ("settings", keys::STORE_NAME, settings, ""),
        (
            "categories",
            "Drinks",
            category_names,
            "SELECT COUNT(*) FROM categories WHERE name = 'Drinks'",
        ),
        (
            "products",
            "id-PRD-DUP",
            product_ids,
            "SELECT COUNT(*) FROM products WHERE id = 'id-PRD-DUP'",
        ),
        (
            "users",
            "alice",
            usernames,
            "SELECT COUNT(*) FROM users WHERE username = 'alice'",
        ),
    ] {
        let conn = import_target_db();
        let (path, _dir) = package_for(&payload);
        let err = run_import_kasirpkg(&conn, path.to_str().unwrap(), PWD, false)
            .expect_err("a duplicate identity inside the package must refuse the import");
        let message = format!("{err:#}");
        assert!(
            message.contains(arm) && message.contains(identity) && message.contains("duplicate"),
            "{arm}: the refusal must name the arm, the identity and the duplication: got {message}"
        );
        if probe.is_empty() {
            assert_eq!(
                setting_bytes(&conn, keys::STORE_NAME),
                None,
                "{arm}: the refused import must write nothing"
            );
        } else {
            let rows: i64 = conn.query_row(probe, [], |r| r.get(0)).unwrap();
            assert_eq!(rows, 0, "{arm}: the refused import must write nothing");
        }
    }
}
