//! ADR-89 D3 writer census: every production sale/refund writer is
//! classified as a capturing originator seat or a suppressed door.
//!
//! The scan walks production `.rs` files (test files/dirs excluded)
//! under the workspace roots and collects, per file in source order,
//! each sale/refund INSERT and each `UPDATE sales SET status`. The
//! result must equal the classification table exactly: a new writer,
//! a removed writer, or a writer moving files fails here until a
//! human classifies it — capture must never silently appear at a
//! sync/import/shared-helper door, nor silently vanish from a seat.
//!
//! Capturing files must also still contain their capture calls, and
//! suppressed files must contain none, so deleting a seat call while
//! keeping the writer fails too.
//!
//! The stock census (ADR-89 section 9) applies the same discipline
//! to the stock writers: every production call site of a capturing
//! or suppressed `adjust_stock*` door is classified by file and
//! kind, and `capture_stock_in_tx` may only be called from the
//! classified capture seats. A new stock door, a sync applier
//! drifting back to a capturing signature, or a capture call
//! appearing at a new seat fails here until a human classifies it.
//!
//! The product census applies it to the product seats: every
//! production `capture_product_in_tx` /
//! `capture_product_field_in_tx` call site is classified by file
//! and count, so a capture appearing at a sync/import/shared door
//! — or vanishing from an originator seat, including the
//! tax-assignment, category-unlink and variant seats — fails here
//! until a human classifies it. Suppressed product writers are
//! exactly the files absent from the table.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One classified writer occurrence, in file source order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writer {
    /// Originator seat: captures in the mutation transaction.
    Capturing(&'static str),
    /// Origin-gated: captures only for `SaleOrigin::Api`.
    OriginGated(&'static str),
    /// Deliberately captures nothing (sync, import, seed, helper...).
    Suppressed(&'static str),
}

use Writer::{Capturing, OriginGated, Suppressed};

/// The classification table: repo-relative path -> writers in order.
fn classified() -> BTreeMap<&'static str, Vec<Writer>> {
    BTreeMap::from([
        // Checkout settlement seat (status 'pending').
        (
            "crates/kasirmu-core/src/db/sales_checkout.rs",
            vec![Capturing("checkout settlement")],
        ),
        // finalize_sale_with_ledger, finalize_sale_with_mapped_ledger,
        // finalize_sale, finalize_sale_in_tx
        // (shared helpers; capture already happened at checkout seat),
        // shortfall-retry insert ('completed'), void_pending_sale
        // CAS, void_sale CAS.
        (
            "crates/kasirmu-core/src/db/sales_lifecycle.rs",
            vec![
                Suppressed("finalize_sale_with_ledger helper"),
                Suppressed("finalize_sale_with_mapped_ledger helper"),
                Suppressed("finalize_sale helper"),
                Suppressed("finalize_sale_in_tx sync helper"),
                Capturing("shortfall-retry settlement"),
                Capturing("void_pending_sale CAS"),
                Capturing("void_sale CAS"),
            ],
        ),
        // insert_sale_with_lines (API origin captures; legacy
        // wrapper and create_sale_in_tx import do not),
        // update_sale_status_for_tenant helper.
        (
            "crates/kasirmu-core/src/db/sales_crud.rs",
            vec![
                OriginGated("create_sale_for_tenant insert"),
                Suppressed("update_sale_status helper"),
            ],
        ),
        (
            "crates/kasirmu-core/src/db/refunds.rs",
            vec![Capturing("create_refund")],
        ),
        // KDS stub sale row on secondary terminals.
        (
            "crates/kasirmu-core/src/db/kds.rs",
            vec![Suppressed("KDS stub sale")],
        ),
        // PG materialize arm: cloud capture is suppressed.
        (
            "crates/kasirmu-api/src/pg/sales.rs",
            vec![
                Suppressed("PG create_sale"),
                Suppressed("PG create_refund"),
                Suppressed("PG update_sale_status"),
            ],
        ),
        (
            "crates/kasirmu-cli/src/seed_demo/retail.rs",
            vec![Suppressed("seed demo retail")],
        ),
        (
            "crates/kasirmu-cli/src/seed_demo/restaurant.rs",
            vec![Suppressed("seed demo restaurant")],
        ),
        (
            "modules/sales/src/repository.rs",
            vec![
                Suppressed("modules/sales insert"),
                Suppressed("modules/sales status update"),
            ],
        ),
        // Sync appliers: the originator already captured (or not);
        // applying a remote mutation must never re-announce it.
        (
            "platform/sync/src/queue/appliers_sale.rs",
            vec![Suppressed("sync void_sale applier")],
        ),
        (
            "platform/sync/src/queue/appliers_refund.rs",
            vec![Suppressed("sync refund_sale applier")],
        ),
    ])
}

/// Capture calls each capturing/origin-gated file must still contain.
fn required_capture_calls() -> BTreeMap<&'static str, Vec<&'static str>> {
    BTreeMap::from([
        (
            "crates/kasirmu-core/src/db/sales_checkout.rs",
            vec!["capture_sale_completed_in_tx"],
        ),
        (
            "crates/kasirmu-core/src/db/sales_lifecycle.rs",
            vec![
                "capture_sale_completed_in_tx",
                "capture_sale_voided_in_tx",
                "capture_sale_voided_in_tx",
            ],
        ),
        (
            "crates/kasirmu-core/src/db/sales_crud.rs",
            vec!["capture_sale_completed_in_tx"],
        ),
        (
            "crates/kasirmu-core/src/db/refunds.rs",
            vec!["capture_refund_created_in_tx"],
        ),
    ])
}

fn repo_root() -> PathBuf {
    // crates/kasirmu-core -> repo root.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("manifest dir has a repo root two levels up")
        .to_path_buf()
}

fn is_test_path(rel: &Path) -> bool {
    let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with("_tests.rs")
        || name == "tests.rs"
        || name == "webhook_writer_census_tests.rs"
        || rel
            .components()
            .any(|c| matches!(c.as_os_str().to_str(), Some("tests" | "benches" | "target")))
}

fn collect_rs(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
        if path.is_dir() {
            if !is_test_path(&rel) {
                collect_rs(&path, root, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") && !is_test_path(&rel) {
            out.push(rel);
        }
    }
}

/// Writer occurrences in one file, as (kind) in source order. Kinds:
/// `insert-sales`, `insert-refunds`, `update-sales-status`.
fn writer_kinds(source: &str) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    for line in source.lines() {
        let upper = line.to_ascii_uppercase();
        if upper.contains("INSERT") && upper.contains("INTO SALES") {
            kinds.push("insert-sales");
        } else if upper.contains("INSERT") && upper.contains("INTO REFUNDS") {
            kinds.push("insert-refunds");
        } else if upper.contains("UPDATE SALES SET STATUS") {
            kinds.push("update-sales-status");
        }
    }
    kinds
}

#[test]
fn every_sale_refund_writer_is_classified() {
    let root = repo_root();
    let mut files = Vec::new();
    for area in ["crates", "modules", "platform", "foundation", "apps"] {
        collect_rs(&root.join(area), &root, &mut files);
    }
    files.sort();

    // Found writers per file (kinds only; classification below).
    let mut found: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    let mut sources: BTreeMap<String, String> = BTreeMap::new();
    for rel in &files {
        let source = std::fs::read_to_string(root.join(rel)).expect("read production source");
        let kinds = writer_kinds(&source);
        if !kinds.is_empty() {
            found.insert(rel.to_string_lossy().replace('\\', "/"), kinds);
        }
        sources.insert(rel.to_string_lossy().replace('\\', "/"), source);
    }

    let table = classified();
    let found_paths: Vec<&str> = found.keys().map(String::as_str).collect();
    let table_paths: Vec<&str> = table.keys().copied().collect();
    assert_eq!(
        found_paths, table_paths,
        "unclassified or vanished sale/refund writer file: classify it in \
         webhook_writer_census_tests.rs (capturing seat vs suppressed door) \
         before landing it"
    );
    for (path, writers) in &table {
        assert_eq!(
            found[*path].len(),
            writers.len(),
            "{path}: writer count changed; re-classify every occurrence in order: {writers:?}"
        );
    }

    // Seats still capture; suppressed doors still do not.
    let required = required_capture_calls();
    for (path, calls) in &required {
        let source = &sources[*path];
        for call in calls {
            assert!(
                source.contains(call),
                "{path}: capturing seat lost its {call} call"
            );
        }
        let total: usize = [
            "capture_sale_completed_in_tx",
            "capture_sale_voided_in_tx",
            "capture_refund_created_in_tx",
        ]
        .iter()
        .map(|c| source.matches(c).count())
        .sum();
        assert_eq!(
            total,
            calls.len(),
            "{path}: capture call count drifted from the census"
        );
    }
    for path in table.keys() {
        if !required.contains_key(path) {
            let source = &sources[*path];
            assert!(
                !source.contains("capture_sale_completed_in_tx")
                    && !source.contains("capture_sale_voided_in_tx")
                    && !source.contains("capture_refund_created_in_tx"),
                "{path}: suppressed writer gained a capture call; \
                 re-classify it as a seat deliberately"
            );
        }
    }
}

/// ADR-89 section 9 stock classification: repo-relative path ->
/// `(door kind, call count)` in kind order. Capturing kinds are the
/// originator doors (the existing `adjust_stock*` signatures capture
/// `stock.changed`/`stock.low` inside the canonical writer and its
/// legacy arms); suppressed kinds are the explicit sync-applier
/// variants and may appear ONLY in the platform sync appliers.
/// Direct derived writers that bypass these doors (rebuild, seed,
/// PG materialize) capture nothing by construction and are not
/// doors; a new one that should announce must route through a
/// capturing door or be classified here deliberately.
fn classified_stock_doors() -> BTreeMap<&'static str, Vec<(&'static str, usize)>> {
    BTreeMap::from([
        // The unregistered unscoped legacy door was deleted; only the
        // session-scoped canonical door remains.
        (
            "apps/mobile-tauri/src/commands/products.rs",
            vec![("capturing-canonical", 1)],
        ),
        (
            "crates/kasirmu-api/src/routes/products.rs",
            vec![("capturing-legacy-wrapper", 1)],
        ),
        (
            "crates/kasirmu-bridge/src/products/stock.rs",
            vec![("capturing-canonical", 1)],
        ),
        (
            "crates/kasirmu-cli/src/commands/catalog.rs",
            vec![("capturing-legacy", 1)],
        ),
        (
            "crates/kasirmu-core/src/db/inventory.rs",
            vec![("capturing-canonical", 1)],
        ),
        // Batch Phase 2 and the legacy multi-location dispatch, both
        // through the capturing canonical writer.
        (
            "crates/kasirmu-core/src/db/products_stock_adjust/batch.rs",
            vec![("capturing-canonical", 2)],
        ),
        // The in-tx legacy door's dispatch (capturing and suppressed
        // arms) and the `adjust_stock` wrapper's legacy call.
        (
            "crates/kasirmu-core/src/db/products_stock_query.rs",
            vec![
                ("capturing-canonical", 1),
                ("capturing-legacy", 1),
                ("suppressed-canonical", 1),
            ],
        ),
        (
            "crates/kasirmu-core/src/db/purchase_orders.rs",
            vec![("capturing-canonical", 2)],
        ),
        (
            "crates/kasirmu-core/src/db/refunds/credit.rs",
            vec![("capturing-canonical", 5)],
        ),
        (
            "crates/kasirmu-core/src/db/sales_checkout.rs",
            vec![("capturing-batch", 1)],
        ),
        // Shortfall-retry batch plus the two void-pending credits.
        (
            "crates/kasirmu-core/src/db/sales_lifecycle.rs",
            vec![("capturing-batch", 1), ("capturing-canonical", 2)],
        ),
        (
            "crates/kasirmu-core/src/db/stock_counts.rs",
            vec![("capturing-canonical", 2)],
        ),
        (
            "crates/kasirmu-core/src/db/stock_transfers.rs",
            vec![("capturing-canonical", 3)],
        ),
        // Sync appliers: suppressed doors only, never capturing.
        (
            "platform/sync/src/queue/appliers_refund.rs",
            vec![("suppressed-canonical", 1)],
        ),
        (
            "platform/sync/src/queue/appliers_stock.rs",
            vec![("suppressed-canonical", 1), ("suppressed-legacy-in-tx", 1)],
        ),
    ])
}

#[test]
fn every_stock_writer_is_classified() {
    // Method-call needles: definitions (`pub fn adjust_stock...`)
    // and the private `*_origin` inners do not match, so only real
    // door call sites are counted.
    const DOORS: [(&str, &str); 7] = [
        (
            ".adjust_stock_at_location_with_reason_suppressed(",
            "suppressed-canonical",
        ),
        (".adjust_stock_in_tx_suppressed(", "suppressed-legacy-in-tx"),
        (
            ".adjust_stock_at_location_with_reason(",
            "capturing-canonical",
        ),
        (".adjust_stock_batch(", "capturing-batch"),
        (".adjust_stock_with_reason(", "capturing-legacy"),
        (".adjust_stock_in_tx(", "capturing-legacy-in-tx"),
        (".adjust_stock(", "capturing-legacy-wrapper"),
    ];

    let root = repo_root();
    let mut files = Vec::new();
    for area in ["crates", "modules", "platform", "foundation", "apps"] {
        collect_rs(&root.join(area), &root, &mut files);
    }
    files.sort();

    let mut found: BTreeMap<String, Vec<(&'static str, usize)>> = BTreeMap::new();
    let mut capture_seats: BTreeMap<String, usize> = BTreeMap::new();
    for rel in &files {
        let source = std::fs::read_to_string(root.join(rel)).expect("read production source");
        let path = rel.to_string_lossy().replace('\\', "/");
        let mut doors: Vec<(&'static str, usize)> = DOORS
            .iter()
            .filter_map(|(needle, kind)| {
                let count = source.matches(needle).count();
                (count > 0).then_some((*kind, count))
            })
            .collect();
        doors.sort_unstable();
        if !doors.is_empty() {
            found.insert(path.clone(), doors);
        }
        // The capture core's own definition file is not a seat.
        if path != "crates/kasirmu-core/src/db/webhook_capture.rs" {
            let count = source.matches("capture_stock_in_tx(").count();
            if count > 0 {
                capture_seats.insert(path, count);
            }
        }
    }

    let table: BTreeMap<String, Vec<(&'static str, usize)>> = classified_stock_doors()
        .into_iter()
        .map(|(path, mut doors)| {
            doors.sort_unstable();
            (path.to_owned(), doors)
        })
        .collect();
    assert_eq!(
        found, table,
        "unclassified or vanished stock door call site: classify it in \
         webhook_writer_census_tests.rs (capturing originator door vs \
         suppressed sync door) before landing it"
    );

    // `capture_stock_in_tx` is called from exactly four seats:
    // the canonical stock writer, its two legacy arms, and the
    // product-create opening-stock seat (ADR-89 v1.1 slice C,
    // origin-gated: suppressed sync creates capture nothing). A
    // fifth seat must be classified here deliberately when it
    // lands.
    let expected_seats: BTreeMap<String, usize> = BTreeMap::from([
        (
            "crates/kasirmu-core/src/db/products_capture.rs".to_owned(),
            1,
        ),
        (
            "crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs".to_owned(),
            1,
        ),
        (
            "crates/kasirmu-core/src/db/products_stock_adjust/batch.rs".to_owned(),
            1,
        ),
        (
            "crates/kasirmu-core/src/db/products_stock_query.rs".to_owned(),
            1,
        ),
    ]);
    assert_eq!(
        capture_seats, expected_seats,
        "stock capture seat set drifted from the census"
    );
}

/// ADR-89 section 9 product classification: repo-relative path ->
/// `(capture kind, call count)`. `direct` seats diff the product
/// row itself (update, attributes, delete, image); `field` seats
/// name one sub-entity field (tax-rate assignment, category
/// unlink, variants). Every other production file — sync
/// appliers, imports, snapshot/restore, shared helpers — is a
/// suppressed writer by absence.
fn classified_product_seats() -> BTreeMap<&'static str, Vec<(&'static str, usize)>> {
    BTreeMap::from([
        // Variant create (own-tx and joined arms), update (both
        // arms), delete: five field seats on the parent product.
        ("crates/kasirmu-core/src/db/products.rs", vec![("field", 5)]),
        // Update diff, attributes diff, delete tombstone.
        (
            "crates/kasirmu-core/src/db/products_capture.rs",
            vec![("direct", 3)],
        ),
        // Category-unlink bulk: one field seat, looped per product.
        (
            "crates/kasirmu-core/src/db/products_categories.rs",
            vec![("field", 1)],
        ),
        // Image assign and clear/promote.
        (
            "crates/kasirmu-core/src/db/products_images.rs",
            vec![("direct", 2)],
        ),
        // Tax-rate assignment set change.
        (
            "crates/kasirmu-core/src/db/tax/assignments.rs",
            vec![("field", 1)],
        ),
    ])
}

#[test]
fn every_product_capture_seat_is_classified() {
    const SEATS: [(&str, &str); 2] = [
        ("capture_product_field_in_tx(", "field"),
        ("capture_product_in_tx(", "direct"),
    ];
    let root = repo_root();
    let mut files = Vec::new();
    for area in ["crates", "modules", "platform", "foundation", "apps"] {
        collect_rs(&root.join(area), &root, &mut files);
    }
    files.sort();

    let mut found: BTreeMap<String, Vec<(&'static str, usize)>> = BTreeMap::new();
    for rel in &files {
        let path = rel.to_string_lossy().replace('\\', "/");
        // The capture core's own definition file is not a seat.
        if path == "crates/kasirmu-core/src/db/webhook_capture.rs" {
            continue;
        }
        let source = std::fs::read_to_string(root.join(rel)).expect("read production source");
        let mut seats: Vec<(&'static str, usize)> = SEATS
            .iter()
            .filter_map(|(needle, kind)| {
                let count = source.matches(needle).count();
                (count > 0).then_some((*kind, count))
            })
            .collect();
        seats.sort_unstable();
        if !seats.is_empty() {
            found.insert(path, seats);
        }
    }

    let table: BTreeMap<String, Vec<(&'static str, usize)>> = classified_product_seats()
        .into_iter()
        .map(|(path, mut seats)| {
            seats.sort_unstable();
            (path.to_owned(), seats)
        })
        .collect();
    assert_eq!(
        found, table,
        "unclassified or vanished product capture seat: classify it in \
         webhook_writer_census_tests.rs (capturing originator seat vs \
         suppressed sync/import door) before landing it"
    );
}

#[test]
fn no_module_writes_stock_outside_the_canonical_writer() {
    // ADR-89 section 9: stock capture lives inside the canonical
    // stock writer, so a module writing `inventory` /
    // `stock_summary` / `stock_movements` directly bypasses both
    // the ledger and `stock.changed` capture. The dead
    // `InventoryStockHandler` was exactly that bypass (never
    // registered, test-only) and was removed; this pin keeps a
    // successor from reappearing unclassified. A module that must
    // move stock routes through a classified `adjust_stock*` door.
    const BYPASSES: [&str; 3] = [
        "UPDATE INVENTORY",
        "UPDATE STOCK_SUMMARY",
        "INSERT INTO STOCK_MOVEMENTS",
    ];
    let root = repo_root();
    let mut files = Vec::new();
    collect_rs(&root.join("modules"), &root, &mut files);
    files.sort();
    let mut found: Vec<String> = Vec::new();
    for rel in &files {
        let source = std::fs::read_to_string(root.join(rel)).expect("read production source");
        let upper = source.to_ascii_uppercase();
        for needle in BYPASSES {
            if upper.contains(needle) {
                found.push(format!(
                    "{}: {needle}",
                    rel.to_string_lossy().replace('\\', "/")
                ));
            }
        }
    }
    assert!(
        found.is_empty(),
        "module stock writer bypasses the canonical writer and its \
         webhook capture: {found:?}"
    );
}
