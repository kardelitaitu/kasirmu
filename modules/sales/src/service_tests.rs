//! Sibling unit tests for `service.rs` (AGENTS.md: no tests in production files).

use super::*;

use foundation::{Cart, CartLine, Sku};

fn usd() -> foundation::Currency {
    "USD".parse().unwrap()
}

fn cart_with_line() -> Cart {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(
        Sku::new("COFFEE"),
        2,
        foundation::Money {
            minor_units: 350,
            currency: usd(),
        },
    ))
    .unwrap();
    cart
}

fn fresh_conn() -> rusqlite::Connection {
    kasirmu_core::migrations::fresh_db()
}

/// A sale the repository will persist: `from_cart_with_user` leaves
/// the header subtotal zero for a settlement door to stamp, and the
/// repository refuses header money that disagrees with the lines, so
/// a directly-seeded sale stamps the line sum (2 x 350) itself.
fn seedable_sale() -> Sale {
    let mut sale = Sale::from_cart_with_user(&cart_with_line(), None).unwrap();
    sale.subtotal.minor_units = 700;
    sale
}

#[test]
fn process_checkout_persists_completed_sale() {
    let mut conn = fresh_conn();
    let sale = SalesService::process_checkout(
        &mut conn,
        &cart_with_line(),
        Some("u-1".to_string()),
        "cash".to_string(),
    )
    .unwrap();

    assert_eq!(sale.status, SaleStatus::Completed);
    assert_eq!(sale.payment_method.as_deref(), Some("cash"));
    assert_eq!(sale.total.minor_units, 700);

    // Read back from the DB through the service.
    let fetched = SalesService::get_sale(&conn, &sale.id).unwrap().unwrap();
    assert_eq!(fetched.id, sale.id);
    assert_eq!(fetched.status, SaleStatus::Completed);
    assert_eq!(fetched.total.minor_units, 700);
    assert_eq!(fetched.line_count, 1);
    assert_eq!(fetched.lines.len(), 1);
    assert_eq!(fetched.lines[0].sku, "COFFEE");
}

#[test]
fn process_checkout_without_user_id() {
    let mut conn = fresh_conn();
    let sale =
        SalesService::process_checkout(&mut conn, &cart_with_line(), None, "card".to_string())
            .unwrap();
    assert_eq!(sale.payment_method.as_deref(), Some("card"));
    assert!(sale.user_id.is_none());
}

#[test]
fn get_sale_via_service_missing_returns_none() {
    let conn = fresh_conn();
    assert!(SalesService::get_sale(&conn, "missing").unwrap().is_none());
}

#[test]
fn void_sale_marks_active_sale_voided() {
    let conn = fresh_conn();
    // MSL-2 fix: only Active→Voided is legal. Seed an Active sale
    // directly through the repository (process_checkout emits Completed
    // sales, which must go through the refund flow, not void_sale).
    let sale = seedable_sale();
    {
        let repo = SalesRepository::new(&conn);
        let tx = conn.unchecked_transaction().unwrap();
        repo.create_sale_tx(&tx, &sale).unwrap();
        tx.commit().unwrap();
    }
    SalesRepository::new(&conn)
        .update_sale_status(&sale.id, SaleStatus::Active)
        .unwrap();

    SalesService::void_sale(&conn, &sale.id).unwrap();

    let fetched = SalesService::get_sale(&conn, &sale.id).unwrap().unwrap();
    assert_eq!(fetched.status, SaleStatus::Voided);
    assert!(fetched.is_terminal());
}

#[test]
fn void_sale_not_found_errors() {
    let conn = fresh_conn();
    let err = SalesService::void_sale(&conn, "missing").unwrap_err();
    assert!(err.to_string().contains("missing"));
}

#[test]
fn void_sale_already_voided_errors() {
    let conn = fresh_conn();
    let sale = seedable_sale();
    {
        let repo = SalesRepository::new(&conn);
        let tx = conn.unchecked_transaction().unwrap();
        repo.create_sale_tx(&tx, &sale).unwrap();
        tx.commit().unwrap();
    }
    SalesRepository::new(&conn)
        .update_sale_status(&sale.id, SaleStatus::Active)
        .unwrap();
    SalesService::void_sale(&conn, &sale.id).unwrap();

    let err = SalesService::void_sale(&conn, &sale.id).unwrap_err();
    assert!(err.to_string().contains("already voided"));
}

#[test]
fn void_sale_completed_errors_routes_to_refund_flow() {
    // MSL-2 fix: process_checkout emits Completed sales; voiding one is
    // now rejected (Completed→Voided is not in the transition matrix) —
    // the refund flow is the route for completed sales.
    let mut conn = fresh_conn();
    let sale =
        SalesService::process_checkout(&mut conn, &cart_with_line(), None, "cash".to_string())
            .unwrap();

    let err = SalesService::void_sale(&conn, &sale.id).unwrap_err();
    assert!(err.to_string().contains("refund flow"));
}

// ── Void state-machine invariant (exhaustive over SaleStatus) ──
//
// Invariant: `void_sale` succeeds exactly from Active, landing in
// Voided with version bumped once. From every other status it is a
// Validation refusal on `status` and the persisted sale — status,
// total, version, and lines — is byte-for-byte the pre-attempt
// snapshot. A refused void that still wrote (status flip or a
// version bump) would corrupt money state: a Completed sale voided
// without a refund erases revenue with no stock/money reversal, and
// a Pending sale voided skips the Active stage the DAG requires.
// Existing pins checked the error message for Voided/Completed only
// and never asserted no-state-change; Pending was untested.

fn seed_sale_in_status(conn: &rusqlite::Connection, status: SaleStatus) -> String {
    let sale = seedable_sale();
    {
        let repo = SalesRepository::new(conn);
        let tx = conn.unchecked_transaction().unwrap();
        repo.create_sale_tx(&tx, &sale).unwrap();
        tx.commit().unwrap();
    }
    if status != SaleStatus::Pending {
        // Walk the DAG: Pending -> Active -> Completed/Voided.
        SalesRepository::new(conn)
            .update_sale_status(&sale.id, SaleStatus::Active)
            .unwrap();
        if status != SaleStatus::Active {
            SalesRepository::new(conn)
                .update_sale_status(&sale.id, status)
                .unwrap();
        }
    }
    sale.id
}

type SaleSnapshot = (SaleStatus, i64, i64, Vec<(String, i64, i64)>);

fn snapshot(conn: &rusqlite::Connection, id: &str) -> SaleSnapshot {
    let sale = SalesService::get_sale(conn, id).unwrap().unwrap();
    (
        sale.status,
        sale.total.minor_units,
        sale.version,
        sale.lines
            .iter()
            .map(|l| (l.sku.clone(), l.qty, l.line_total.minor_units))
            .collect(),
    )
}

#[test]
fn void_sale_exhaustive_status_invariant_no_state_change_on_refusal() {
    for status in [
        SaleStatus::Pending,
        SaleStatus::Active,
        SaleStatus::Completed,
        SaleStatus::Voided,
    ] {
        let conn = fresh_conn();
        let id = seed_sale_in_status(&conn, status);
        let before = snapshot(&conn, &id);
        assert_eq!(before.0, status);

        let result = SalesService::void_sale(&conn, &id);
        let after = snapshot(&conn, &id);

        if status == SaleStatus::Active {
            result.unwrap();
            assert_eq!(after.0, SaleStatus::Voided);
            assert_eq!(after.1, before.1, "void must not move money");
            assert_eq!(after.2, before.2 + 1, "exactly one version bump");
            assert_eq!(after.3, before.3, "void must not rewrite lines");

            // Repeated void: refused, and the terminal snapshot holds.
            let err = SalesService::void_sale(&conn, &id).unwrap_err();
            assert!(
                matches!(
                    err,
                    SalesError::Validation {
                        field: "status",
                        ..
                    }
                ),
                "repeated void must be a status validation refusal, got {err:?}"
            );
            assert_eq!(snapshot(&conn, &id), after);
        } else {
            let err = result.unwrap_err();
            assert!(
                matches!(
                    err,
                    SalesError::Validation {
                        field: "status",
                        ..
                    }
                ),
                "void from {status:?} must be a status validation refusal, got {err:?}"
            );
            assert_eq!(
                after, before,
                "refused void from {status:?} must not change persisted state"
            );
        }
    }
}

#[test]
fn void_sale_refunded_stored_status_refused_without_overwrite() {
    // The schema CHECK permits a stored 'refunded' status that
    // SaleStatus cannot represent. Voiding such a sale must fail
    // closed and leave the row untouched, never overwrite a
    // refunded sale into Voided (which would double-count the
    // reversal: refund recorded plus sale voided).
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO sales (id, status, total_minor, line_count, currency, payment_method, \
         tendered_minor, user_id, created_at, updated_at, discount_percent, discount_label, \
         subtotal_minor, tax_total_minor) VALUES \
         ('refunded-sale', 'refunded', 700, 1, 'USD', 'cash', NULL, 'u-1', \
         '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 0, NULL, 700, 0);",
    )
    .unwrap();
    let row = |conn: &rusqlite::Connection| -> (String, i64, i64) {
        conn.query_row(
            "SELECT status, total_minor, version FROM sales WHERE id = 'refunded-sale'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    let before = row(&conn);

    let err = SalesService::void_sale(&conn, "refunded-sale").unwrap_err();
    assert!(
        matches!(
            err,
            SalesError::Validation {
                field: "status",
                ..
            }
        ),
        "void of refunded sale must fail closed on status, got {err:?}"
    );
    assert_eq!(row(&conn), before, "refunded row must not be overwritten");
}

#[test]
fn process_checkout_persists_the_cashier_user_id() {
    // Mutation pin: dropping user_id (constructing the sale with
    // None) survived — the checkout pins asserted payment and total
    // but never the cashier. A sale with no cashier breaks per-user
    // accountability and shift reconciliation.
    let mut conn = fresh_conn();
    let sale = SalesService::process_checkout(
        &mut conn,
        &cart_with_line(),
        Some("cashier-7".to_string()),
        "cash".to_string(),
    )
    .unwrap();
    assert_eq!(sale.user_id.as_deref(), Some("cashier-7"));
    let fetched = SalesService::get_sale(&conn, &sale.id).unwrap().unwrap();
    assert_eq!(fetched.user_id.as_deref(), Some("cashier-7"));
}

#[test]
fn process_checkout_refuses_an_empty_cart_and_writes_nothing() {
    // Twin divergence: the bridge checkout door refuses an empty cart
    // ("an empty cart is not a sale: settling one minted a zero-total
    // sale and consumed a receipt number"), but this service door
    // constructed, completed, and persisted one. A completed
    // zero-line sale is revenue-shaped state with no goods behind it.
    let mut conn = fresh_conn();
    let err = SalesService::process_checkout(
        &mut conn,
        &Cart::new(usd()),
        Some("u-1".to_string()),
        "cash".to_string(),
    )
    .unwrap_err();
    assert!(
        matches!(err, SalesError::Validation { field: "cart", .. }),
        "empty-cart checkout must be a cart validation refusal, got {err:?}"
    );
    let sales: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sales, 0, "a refused empty checkout must persist no sale");

    // Control: a zero-total cart WITH a line (a comped item) is a
    // legitimate sale — the guard is on emptiness, not on the total.
    let mut comped = Cart::new(usd());
    comped
        .add_line(CartLine::new(
            Sku::new("COMP"),
            1,
            foundation::Money {
                minor_units: 0,
                currency: usd(),
            },
        ))
        .unwrap();
    let sale =
        SalesService::process_checkout(&mut conn, &comped, None, "cash".to_string()).unwrap();
    assert_eq!(sale.status, SaleStatus::Completed);
    assert_eq!(sale.total.minor_units, 0);
    assert_eq!(sale.line_count, 1);
}

#[test]
fn process_checkout_subtotal_is_the_sum_of_line_totals() {
    // Invariant: a completed sale's header subtotal is the sum of its
    // line totals (the Sale field's own contract), so the discount the
    // customer received is exactly `subtotal - total` and refund
    // proration / history detail never read a zero subtotal against a
    // real total. `Sale::from_cart_with_user` leaves subtotal zero
    // (tax computation owns it on the core doors); this door computes
    // no tax, so it must stamp the line sum itself.
    for (label, total_expected) in [("percent", 900), ("fixed", 1000), ("none", 1200)] {
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(
            Sku::new("COFFEE"),
            2,
            foundation::Money {
                minor_units: 350,
                currency: usd(),
            },
        ))
        .unwrap();
        cart.add_line(CartLine::new(
            Sku::new("CAKE"),
            1,
            foundation::Money {
                minor_units: 500,
                currency: usd(),
            },
        ))
        .unwrap();
        match label {
            "percent" => cart.set_discount(foundation::Percentage::new(25).unwrap(), None),
            "fixed" => cart.set_fixed_discount(200, None),
            _ => {}
        }

        let mut conn = fresh_conn();
        let sale =
            SalesService::process_checkout(&mut conn, &cart, None, "cash".to_string()).unwrap();
        let fetched = SalesService::get_sale(&conn, &sale.id).unwrap().unwrap();
        let line_sum: i64 = fetched.lines.iter().map(|l| l.line_total.minor_units).sum();

        assert_eq!(line_sum, 1200, "{label}: fixture line sum");
        assert_eq!(
            fetched.subtotal.minor_units, line_sum,
            "{label}: persisted subtotal must equal the sum of line totals"
        );
        assert_eq!(
            fetched.subtotal.currency,
            usd(),
            "{label}: subtotal currency"
        );
        assert_eq!(fetched.total.minor_units, total_expected, "{label}: total");
        assert_eq!(
            fetched.subtotal.minor_units - fetched.total.minor_units,
            1200 - total_expected,
            "{label}: discount residual is subtotal - total"
        );
        assert_eq!(
            sale.subtotal.minor_units, line_sum,
            "{label}: returned sale carries the same subtotal it persisted"
        );
    }
}

/// Canonical-stamp invariant: `sales.payment_method` is matched
/// verbatim by the shift drawer buckets (`tender = 'cash'` /
/// `'card'`, cash-refund subtraction) and the EOD grouping, while
/// every bridge/tablet checkout door stamps it trimmed and
/// lowercased (`PaymentKind::stamped_method`). This door persisted
/// the caller's spelling verbatim, so a completed " Cash " sale
/// fell into the shift's other-tender bucket and its cash never
/// entered the drawer expectation. A blank or control-bearing
/// method names no tender at all, and the reserved `split` marker
/// claims split legs this single-tender door never records, hiding
/// the whole total from the cash/card buckets the same way.
#[test]
fn process_checkout_stamps_canonical_payment_method_and_refuses_unusable() {
    for (wire, canonical) in [
        (" Cash ", "cash"),
        (" QRIS ", "qris"),
        ("bank transfer", "bank transfer"),
    ] {
        let mut conn = fresh_conn();
        let sale =
            SalesService::process_checkout(&mut conn, &cart_with_line(), None, wire.to_string())
                .unwrap_or_else(|e| panic!("method {wire:?} must settle: {e:?}"));
        assert_eq!(sale.payment_method.as_deref(), Some(canonical), "{wire:?}");
        let fetched = SalesService::get_sale(&conn, &sale.id).unwrap().unwrap();
        assert_eq!(
            fetched.payment_method.as_deref(),
            Some(canonical),
            "{wire:?}: persisted stamp"
        );
    }

    for wire in ["", "   ", "cash\u{7}", "split", " Split "] {
        let mut conn = fresh_conn();
        let err =
            SalesService::process_checkout(&mut conn, &cart_with_line(), None, wire.to_string())
                .expect_err("an unusable single-tender method must be refused");
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "payment_method",
                    ..
                }
            ),
            "{wire:?}: expected a Validation error on `payment_method`, got {err:?}"
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{wire:?}: sale written despite refusal");
    }
}

/// Deferred-tender invariant: `open_bill` / `pay_later` / `credit`
/// are promises to pay, not collected tenders -- the runtime
/// settlement door raises a kasbon receivable for them in the sale
/// transaction, keyed to the customer who owes it, because a
/// completed deferred sale with no receivable is a debt nobody
/// owes: absent from the kasbon screen and uncollectable. This
/// door takes no customer and writes no payment or receivable row,
/// so it cannot honour a deferred tender; persisting one as a
/// Completed sale (as it did, canonical stamp and all) loses the
/// debt exactly that way. Refuse it like the reserved `split`
/// marker, whose legs this single-tender door likewise never
/// records. Spelling is judged after the same trim/lowercase
/// canonicalisation, so a padded or cased deferred name cannot
/// slip past as a custom rail.
#[test]
fn process_checkout_refuses_deferred_tender_it_cannot_raise_receivable_for() {
    for wire in [
        "pay_later",
        " PAY_LATER ",
        "credit",
        "Credit",
        "open_bill",
        " Open_Bill ",
    ] {
        let mut conn = fresh_conn();
        let err =
            SalesService::process_checkout(&mut conn, &cart_with_line(), None, wire.to_string())
                .expect_err("a deferred tender must be refused by this door");
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "payment_method",
                    ..
                }
            ),
            "{wire:?}: expected a Validation error on `payment_method`, got {err:?}"
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{wire:?}: sale written despite refusal");
    }

    // Controls: collected tenders and a custom rail still settle.
    for wire in ["cash", "card", "qris", "bank transfer"] {
        let mut conn = fresh_conn();
        let sale =
            SalesService::process_checkout(&mut conn, &cart_with_line(), None, wire.to_string())
                .unwrap_or_else(|e| panic!("method {wire:?} must settle: {e:?}"));
        assert_eq!(sale.status, SaleStatus::Completed, "{wire:?}");
        assert_eq!(sale.payment_method.as_deref(), Some(wire), "{wire:?}");
    }
}

/// Gift-card tender invariant: `gift_card` is stored value, not a
/// collected rail -- the runtime settlement door debits the named
/// card inside the sale transaction (ADR-82) and refuses a tender
/// carrying no card number, and the shortfall-retry door refuses
/// the tender outright rather than record payment no card was
/// debited for. This door takes no card number and writes no
/// payment or redemption row, so completing one here (as it did)
/// hands over the goods while the card keeps its full balance to
/// spend again. Refuse it like the deferred tenders above, judged
/// on the canonical stamp so a padded or cased spelling cannot
/// slip past as a custom rail.
#[test]
fn process_checkout_refuses_gift_card_tender_it_cannot_debit() {
    for wire in ["gift_card", " GIFT_CARD ", "Gift_Card"] {
        let mut conn = fresh_conn();
        let err =
            SalesService::process_checkout(&mut conn, &cart_with_line(), None, wire.to_string())
                .expect_err("a gift-card tender must be refused by this door");
        assert!(
            matches!(
                &err,
                SalesError::Validation {
                    field: "payment_method",
                    ..
                }
            ),
            "{wire:?}: expected a Validation error on `payment_method`, got {err:?}"
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "{wire:?}: sale written despite refusal");
    }

    // Controls: collected tenders and a custom rail still settle.
    for wire in ["cash", "card", "qris", "bank transfer"] {
        let mut conn = fresh_conn();
        let sale =
            SalesService::process_checkout(&mut conn, &cart_with_line(), None, wire.to_string())
                .unwrap_or_else(|e| panic!("method {wire:?} must settle: {e:?}"));
        assert_eq!(sale.status, SaleStatus::Completed, "{wire:?}");
        assert_eq!(sale.payment_method.as_deref(), Some(wire), "{wire:?}");
    }
}
