//! Sales Repository — database persistence layer for sales, held carts, and refunds.
/*
last audited 25-07-26 by RSA-Agent (modules-sales slice A: repository deep read)
crate: modules-sales | status: SAFE | lint: CLEAN
findings: MSL-1 FIXED — get_sale now fails closed on an unrecognized stored status (SalesError::validation; the previous unwrap_or(Pending) turned a corrupted status into an editable pending sale): a corrupted status string becomes an editable pending sale that can be transitioned and re-processed; contrast foundation's fail-closed from_stored_str (returns None). Proposed: return SalesError::validation on unrecognized status (use foundation SaleStatus::from_stored_str). Also note the write/read asymmetry: status stored via serde_json to_string then trim_quotes, read via re-quote — works but obscures intent. Otherwise clean: all SQL parameterized, currency parse fails closed, legacy-row column defaults documented, update_sale_status bumps version, lines ordered by position, tx-scoped inserts
next: none | perf: prepared statements per call
O-L22 HALF DONE: the write path no longer round-trips the status through
serde_json::to_string + trim_matches('"') — create_sale_tx and update_sale_status
both store SaleStatus::as_stored_str(), and repository_tests proves byte equality
with the retired serde path for every variant. The SECOND clause (INSERT re-prepared
per line) is NOT fixed and must stay open: NamespacedStore/Namespace exposes no
check-then-prepare_cached API, so caching these INSERTs would route them through
raw Connection::prepare_cached and skip the P3.2 check_statement ownership guard
on the write path. Caching is deferred to a Namespace method that checks first.
MSL-1 is CLOSED: get_sale fails closed on an unrecognised stored status via
SaleStatus::from_stored_str(&status_str).ok_or_else(..) at repository.rs:105, verified
2026-10-04. The residual row.get(..).unwrap_or(..) calls on the money and
discount columns (:118 subtotal_minor, :124 tax_total_minor, :144
discount_percent, :155 tip_minor, :156 service_charge_minor) are legacy-row
column defaults for rows written before those columns existed, not the
MSL-1 class: a status is a closed enum so an unknown value is corruption,
whereas 0 is a real answer for a pre-column row.
*/

use crate::error::SalesError;
use foundation::{Currency, Money, SaleStatus};
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespacedStore};
use rusqlite::{Connection, Transaction, params};

use crate::models::{Sale, SaleLine};

/// The sales module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("sales");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Database access repository for sales data.
///
/// Phase 3 P3.2: reaches the database through a [`NamespacedStore`] scoped to the
/// `sales` namespace rather than a bare `&Connection`, so every statement is
/// checked against `modules/ownership.json` before it runs. `sales` owns both
/// `sales` and `sale_lines` and declares no foreign read, so its embedded
/// manifest (Phase 4 P4.1) yields no grant.
pub struct SalesRepository<'a> {
    ns: NamespacedStore<'a>,
}

impl<'a> SalesRepository<'a> {
    /// Create a new `SalesRepository` borrowing a SQLite connection.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve a sale by ID including its line items.
    ///
    /// The identity match is exact (`COLLATE BINARY`, never the
    /// column collation a rebuilt/restored table happens to declare,
    /// under which a case-variant spelling would resolve a sale it
    /// does not name) and unique: duplicate rows under one id (a
    /// rebuild that lost the primary key) refuse instead of
    /// presenting whichever twin -- total, status and all -- the
    /// scan hit first.
    pub fn get_sale(&self, id: &str) -> Result<Option<Sale>, SalesError> {
        let mut rows = self.ns.own().query_try(
            "SELECT id, status, total_minor, line_count, currency, payment_method, tendered_minor, user_id, created_at, updated_at, discount_percent, discount_label, subtotal_minor, tax_total_minor, customer_id, version, base_currency, base_total_minor, tender_rate_millionths, tip_minor, service_charge_minor
             FROM sales WHERE id = ?1 COLLATE BINARY LIMIT 2",
            rusqlite::params![id],
            Self::map_sale_row,
        )?;
        if rows.len() > 1 {
            return Err(SalesError::validation(
                "id",
                format!("duplicate sale rows carry id {id:?}: identity is ambiguous"),
            ));
        }
        let Some(mut sale) = rows.pop() else {
            return Ok(None);
        };
        sale.lines = self.load_lines(id, sale.currency)?;
        // The stored money must meet the bounds every write door
        // enforces: the SQLite schema carries no CHECK on the
        // money columns, so a row a raw import, restore, or sync
        // replay wrote past settlement can hold a negative or
        // over-ceiling total, a discount outside 0-100, a negative
        // tender/tip/service or line amount, or a partial
        // base-currency conversion, and presenting it hands
        // consumers a sale no door would have persisted. Judged by
        // the same delegated standard as the write door, after the
        // lines load so line money is judged too; the legacy
        // column fallbacks in `map_sale_row` answer in-bounds
        // defaults, so a pre-column row still resolves.
        Self::refuse_unbounded_money(&sale)?;
        Ok(Some(sale))
    }

    /// Map a `sales` row into a [`Sale`]; line items are loaded separately
    /// ([`load_lines`](Self::load_lines)) because they need the sale's currency.
    fn map_sale_row(row: &rusqlite::Row<'_>) -> Result<Sale, SalesError> {
        let currency_str: String = row.get(4)?;
        let currency: Currency = currency_str.parse().map_err(|_| {
            SalesError::validation("currency", format!("invalid currency code: {currency_str}"))
        })?;

        let status_str: String = row.get(1)?;
        // MSL-1 fix: fail closed on an unrecognized stored status. The
        // previous `unwrap_or(SaleStatus::Pending)` turned a corrupted or
        // hostile status string into an editable pending sale that the
        // state machine would then happily transition.
        let status: SaleStatus = SaleStatus::from_stored_str(&status_str).ok_or_else(|| {
            SalesError::validation(
                "status",
                format!("unrecognized stored sale status: {status_str}"),
            )
        })?;

        let total_minor: i64 = row.get(2)?;
        let total = Money {
            minor_units: total_minor,
            currency,
        };

        let subtotal_minor: i64 = row.get(12).unwrap_or(total_minor);
        let subtotal = Money {
            minor_units: subtotal_minor,
            currency,
        };

        let tax_total_minor: i64 = row.get(13).unwrap_or(0);
        let tax_total = Money {
            minor_units: tax_total_minor,
            currency,
        };

        Ok(Sale {
            id: row.get(0)?,
            status,
            total,
            line_count: row.get(3)?,
            currency,
            payment_method: row.get(5)?,
            tendered_minor: row.get(6)?,
            user_id: row.get(7)?,
            created_at: row.get(8)?,
            updated_at: row.get(9)?,
            // Line items are loaded by get_sale (they need the sale's currency);
            // the mapper stands alone so it can run inside query_try.
            lines: Vec::new(),
            discount_percent: row.get(10).unwrap_or(0),
            discount_label: row.get(11)?,
            subtotal,
            tax_total,
            customer_id: row.get(14)?,
            // CUR-02: multi-currency tender fields (nullable — None for
            // single-currency sales, matching the migration defaults).
            base_currency: row.get(16)?,
            base_total_minor: row.get(17)?,
            tender_rate_millionths: row.get(18)?,
            // Tip and service charge (default 0 for backward compatibility).
            tip_minor: row.get(19).unwrap_or(0),
            service_charge_minor: row.get(20).unwrap_or(0),
            version: row.get(15).unwrap_or(1),
        })
    }

    /// Load a sale's line items, in position order.
    ///
    /// Each line carries its own stored `currency` (NOT NULL, no
    /// default), and the core reader denominates line money from
    /// that column. Stamping the header currency instead — as this
    /// loader did — silently re-denominated a foreign-currency line
    /// at par into the header currency, the read-side twin of the
    /// disagreement [`validate_sale_coherence`](Self::validate_sale_coherence)
    /// refuses on write. A stored line currency that is unparseable
    /// or disagrees with the header is therefore refused, the same
    /// fail-closed standard `get_sale` applies to a corrupt status.
    /// Stored line identity is unique here too, as sale identity is
    /// at [`get_sale`](Self::get_sale): a rebuilt/restored
    /// `sale_lines` table can lose its primary key and the
    /// `(sale_id, line_position)` uniqueness, and presenting both
    /// twins would let a consumer iterating the lines (refund
    /// proration, stock reversal) credit the duplicated goods twice
    /// while the header total counts them once. The write door
    /// refuses both shapes; the read door refuses them rather than
    /// presenting an ambiguous sale.
    fn load_lines(&self, id: &str, currency: Currency) -> Result<Vec<SaleLine>, SalesError> {
        let lines = self.ns.own().query_try(
            "SELECT id, sale_id, sku, qty, unit_minor, line_minor, line_position, tax_minor, tax_rate_id, tax_breakdown_json, serial_number, course, modifiers_json, currency
             FROM sale_lines WHERE sale_id = ?1 COLLATE BINARY ORDER BY line_position ASC",
            rusqlite::params![id],
            |r| {
                let unit_minor: i64 = r.get(4)?;
                let line_minor: i64 = r.get(5)?;
                let tax_amount_minor: i64 = r.get(7).unwrap_or(0);
                let line_currency_str: String = r.get(13)?;
                let line_currency: Currency = line_currency_str.parse().map_err(|_| {
                    SalesError::validation(
                        "currency",
                        format!("invalid sale line currency code: {line_currency_str}"),
                    )
                })?;
                if line_currency != currency {
                    return Err(SalesError::validation(
                        "currency",
                        format!(
                            "sale line money is in {line_currency} but the sale is in {currency}"
                        ),
                    ));
                }

                Ok(SaleLine {
                    id: r.get(0)?,
                    sale_id: r.get(1)?,
                    sku: r.get(2)?,
                    qty: r.get(3)?,
                    unit_price: Money {
                        minor_units: unit_minor,
                        currency,
                    },
                    line_total: Money {
                        minor_units: line_minor,
                        currency,
                    },
                    line_position: r.get(6)?,
                    tax_amount: Money {
                        minor_units: tax_amount_minor,
                        currency,
                    },
                    tax_rate_id: r.get(8)?,
                    tax_breakdown_json: r.get(9)?,
                    serial_number: r.get(10)?,
                    course: r.get(11)?,
                    modifiers_json: r.get(12)?,
                })
            },
        )?;
        let mut seen_ids: Vec<&str> = Vec::with_capacity(lines.len());
        let mut seen_positions: Vec<i64> = Vec::with_capacity(lines.len());
        for line in &lines {
            if seen_ids.contains(&line.id.as_str()) {
                return Err(SalesError::validation(
                    "id",
                    format!(
                        "duplicate sale line rows carry id {:?} under sale {id:?}: identity is ambiguous",
                        line.id
                    ),
                ));
            }
            seen_ids.push(&line.id);
            if seen_positions.contains(&line.line_position) {
                return Err(SalesError::validation(
                    "line_position",
                    format!(
                        "duplicate sale line position {} under sale {id:?}",
                        line.line_position
                    ),
                ));
            }
            seen_positions.push(line.line_position);
        }
        Ok(lines)
    }

    /// Refuse completing a sale on an uncollected tender.
    ///
    /// A deferred tender (`open_bill` / `pay_later` / `credit`) is a
    /// promise to pay and `gift_card` is stored value: either is only
    /// honest on a Completed sale beside the kasbon receivable / card
    /// redemption the runtime settlement door writes in the sale
    /// transaction. This repository owns `sales`/`sale_lines` only,
    /// so it can neither write nor verify that companion row, and a
    /// Completed sale stamped with either tender here records goods
    /// handed over against a debt nobody owes or a card that kept
    /// its full balance. Judged on the canonical form of the stamp
    /// (trimmed, lowercased -- the spelling
    /// `PaymentKind::stamped_method` writes), not the raw stored
    /// bytes: the create door already requires that spelling, but
    /// the status door reads a stored row that need not have arrived
    /// through it (import, restore, legacy), and matching only the
    /// canonical spelling let a padded or cased deferred/gift-card
    /// stamp complete here with no receivable raised and no card
    /// debited -- the service door judges the canonical stamp for
    /// exactly this reason. Only at Completed: the same stamps on a
    /// Pending/Active open bill or a Voided sale name no handed-over
    /// goods. Shared by the create and status doors so completing an
    /// Active open bill is not the same bypass one step later.
    fn refuse_completed_uncollected_tender(
        status: SaleStatus,
        payment_method: Option<&str>,
    ) -> Result<(), SalesError> {
        if status == SaleStatus::Completed
            && payment_method.is_some_and(|method| {
                matches!(
                    method.trim().to_ascii_lowercase().as_str(),
                    "open_bill" | "pay_later" | "credit" | "gift_card"
                )
            })
        {
            return Err(SalesError::validation(
                "payment_method",
                "a completed sale cannot be stamped with a deferred or \
                 gift-card tender this door cannot raise a receivable \
                 for or debit; settle it through the runtime \
                 settlement door",
            ));
        }
        Ok(())
    }

    /// Refuse money outside the bounds every settlement door
    /// enforces, delegated to the core twin's
    /// `validate_sale_charges` rather than copied, so the read
    /// door and the write door cannot drift on what bounded
    /// means.
    fn refuse_unbounded_money(sale: &Sale) -> Result<(), SalesError> {
        kasirmu_core::validate_sale_charges(sale).map_err(|e| match e {
            kasirmu_core::CoreError::Validation { field, message } => {
                SalesError::Validation { field, message }
            }
            other => SalesError::validation("sale", other.to_string()),
        })
    }

    /// Refuse a sale whose parts disagree with each other, before any row
    /// is written.
    ///
    /// The stored shape cannot represent the disagreement, so persisting it
    /// silently rewrites it: the header keeps only minor units beside
    /// `sale.currency` and [`load_lines`](Self::load_lines) re-denominates
    /// every line amount into that currency, so foreign-currency money
    /// would read back converted at par; a line keyed to another sale is
    /// invisible to `load_lines` under this header; and `line_count` is
    /// read back as the sale's own count. Each is a caller bug the door
    /// can name precisely, instead of a stored lie or a raw FK failure
    /// after the header INSERT has already landed in the transaction.
    ///
    /// Money bounds are the core twin's, delegated rather than copied:
    /// every kasirmu-core settlement door runs `validate_sale_charges`
    /// (non-negative header/line money, the aggregate-poisoning ceiling,
    /// discount 0-100, non-negative tip/service/tender, and a coherent
    /// all-or-none base-currency conversion), so this door must refuse
    /// exactly what those doors refuse instead of persisting it verbatim.
    /// Non-positive line quantities are refused here too — the core
    /// twin's `validate_sale_money` checks them, and the schema CHECK
    /// alone fires only after the header INSERT, stranding an orphan
    /// header if the caller commits after the error. Duplicate line
    /// ids/positions and non-positive positions are the same class:
    /// the UNIQUE constraints fire mid-insert, after the header and
    /// earlier lines have landed, and a position below 1 is not the
    /// 1-indexed ordinal every reader orders by. Header money is the
    /// money twin: `subtotal` is the sum of line totals and
    /// `tax_total` the sum of line tax by the fields' own contract,
    /// and `Sale::from_cart_with_user` leaves both zero until a
    /// settlement door stamps them, so an unstamped or hand-built
    /// sale persisted here stored subtotal 0 against real lines --
    /// the discount residual and refund proration then read a gross
    /// figure that never existed. Checked sums, refused pre-write,
    /// after the per-line guards so their field errors win. The
    /// total is bounded by the same identity the sync money block
    /// re-derives (`total == subtotal + tax - discount + tip +
    /// service`, discount non-negative): a total above subtotal +
    /// tax + tip + service is a negative discount -- an overcharge
    /// no field explains -- while at or below that sum stays
    /// legitimate (zero discount with exclusive tax at the bound;
    /// a discount residual and/or inclusive tax below it). The
    /// stated `discount_percent` bounds the residual from below
    /// the same way: it is the percentage APPLIED, complement-
    /// applied to the subtotal by the cart producer before
    /// exclusive tax and charges are added, so the residual
    /// (`subtotal + tax + tip + service - total`, which inclusive
    /// tax and any further fixed/promotion reduction only widen)
    /// must cover at least that percentage of the subtotal -- a
    /// sale claiming half off while charging the full subtotal
    /// stores a discount the customer never received. A line total
    /// must likewise divide by its quantity: the producer stores
    /// an effective (possibly overridden) unit price times `qty`,
    /// and downstream reward pricing and refund proration recover
    /// that unit price as `line_total / qty`, so an indivisible
    /// total truncates the derived price and strands a minor unit
    /// no field accounts for. Equality with `unit_price * qty` is
    /// NOT required -- `unit_price` keeps the catalog price under
    /// an override while the total carries the charged one.
    /// A line SKU must likewise be the spelling the cart producer
    /// carries (`Sku::try_new`: trimmed, non-empty, control-free):
    /// stock deduction and the report snapshot joins match the
    /// stored SKU verbatim against `products.sku`, so a blank,
    /// padded or control-bearing SKU sells goods whose stock never
    /// decrements and whose report row joins no product. A present
    /// serial number is the same identity class with a uniqueness
    /// clause: it names one physical unit, the checkout UI sends
    /// it exactly as typed (blank-filtered, never trimmed) and
    /// the bridge stamps it verbatim, so a padded spelling evades
    /// exact-match duplicate and warranty lookups, and two lines
    /// carrying one serial record that unit sold twice while the
    /// second line's goods leave with no tracked identity. A
    /// present `payment_method` is the same stamp class: every
    /// checkout producer writes it trimmed and lowercased
    /// (`PaymentKind::stamped_method`), and the shift drawer
    /// buckets and cash-refund subtraction match it verbatim
    /// (`tender = 'cash'`), so a padded, cased, blank or
    /// control-bearing spelling stored here files a completed
    /// sale under other tender and its cash never enters the
    /// drawer expectation. `None` stays the legacy no-method
    /// shape; canonical custom rails and the `split` marker
    /// (whose legs live in `payments`) stay legitimate. A
    /// Completed sale stamped with a deferred tender
    /// (`open_bill` / `pay_later` / `credit`) or `gift_card` is
    /// refused outright: those tenders are only honest beside
    /// the kasbon receivable / card redemption the runtime
    /// settlement door writes in the sale transaction, and this
    /// repository owns `sales`/`sale_lines` only, so it can
    /// neither write nor verify the companion row -- the same
    /// refusal `process_checkout` makes one layer up. The same
    /// stamps on a sale that has not completed (an open bill in
    /// progress, a cancelled one) stay legitimate.
    fn validate_sale_coherence(sale: &Sale) -> Result<(), SalesError> {
        // The money/qty sign-and-ceiling class, shared with every other
        // sale door rather than restated: coherence alone (parts agreeing
        // with each other) let a negative total land verbatim.
        // `validate_sale_money` is the non-positive-qty rule plus
        // `validate_sale_charges` (sign, ceiling, discount range, tender
        // and base-conversion coherence), so this door refuses exactly
        // what the kasirmu-core settlement doors refuse. It runs first,
        // ahead of the payment-method stamp gate, exactly as before the
        // helpers below were extracted.
        foundation::sales::validate_sale_money(sale)
            .map_err(|e| SalesError::validation(e.field, e.message))?;
        Self::validate_payment_method_stamp(sale)?;
        Self::refuse_completed_uncollected_tender(sale.status, sale.payment_method.as_deref())?;
        Self::validate_sale_header_shape(sale)?;
        Self::validate_sale_lines(sale)?;
        Self::validate_line_subtotal(sale)?;
        Self::validate_tax_breakdowns(sale)?;
        Self::validate_modifiers_blobs(sale)?;
        Self::validate_line_tax_total(sale)?;
        Self::validate_sale_total_bounds(sale)
    }

    /// A present `payment_method` must be the stamp every checkout
    /// producer writes (trimmed and lowercased,
    /// `PaymentKind::stamped_method`): the shift drawer buckets and
    /// cash-refund subtraction match it verbatim (`tender = 'cash'`),
    /// so a padded, cased, blank or control-bearing spelling stored
    /// here files a completed sale under other tender and its cash
    /// never enters the drawer expectation. `None` stays the legacy
    /// no-method shape; canonical custom rails and the `split`
    /// marker (whose legs live in `payments`) stay legitimate.
    fn validate_payment_method_stamp(sale: &Sale) -> Result<(), SalesError> {
        if let Some(method) = &sale.payment_method
            && (method.is_empty()
                || method.chars().any(char::is_control)
                || *method != method.trim().to_ascii_lowercase())
        {
            return Err(SalesError::validation(
                "payment_method",
                format!(
                    "sale payment_method {method:?} is not the trimmed, \
                     lowercased, non-empty stamp every checkout producer writes"
                ),
            ));
        }
        Ok(())
    }

    /// The header's own shape: `line_count` is the count readers
    /// trust, and header money is re-denominated into
    /// `sale.currency` on read, so foreign-currency header money
    /// would read back converted at par.
    fn validate_sale_header_shape(sale: &Sale) -> Result<(), SalesError> {
        if sale.line_count != i64::try_from(sale.lines.len()).unwrap_or(-1) {
            return Err(SalesError::validation(
                "line_count",
                format!(
                    "line_count {} disagrees with {} line(s)",
                    sale.line_count,
                    sale.lines.len()
                ),
            ));
        }
        for money in [&sale.total, &sale.subtotal, &sale.tax_total] {
            if money.currency != sale.currency {
                return Err(SalesError::validation(
                    "currency",
                    format!(
                        "sale money is in {} but the sale is in {}",
                        money.currency, sale.currency
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Per-line guards, in line order, tracking the ids, positions
    /// and serials already seen so duplicates refuse at the second
    /// occurrence exactly as the inline loop did.
    fn validate_sale_lines(sale: &Sale) -> Result<(), SalesError> {
        let mut seen_line_ids: Vec<&str> = Vec::with_capacity(sale.lines.len());
        let mut seen_positions: Vec<i64> = Vec::with_capacity(sale.lines.len());
        let mut seen_serials: Vec<&str> = Vec::new();
        for line in &sale.lines {
            Self::validate_sale_line(
                sale,
                line,
                &mut seen_line_ids,
                &mut seen_positions,
                &mut seen_serials,
            )?;
        }
        Ok(())
    }

    /// One line's guards, in the original order: identity and
    /// position, SKU spelling, serial spelling and uniqueness,
    /// then quantity, divisibility, sale binding and currency.
    fn validate_sale_line<'s>(
        sale: &Sale,
        line: &'s SaleLine,
        seen_line_ids: &mut Vec<&'s str>,
        seen_positions: &mut Vec<i64>,
        seen_serials: &mut Vec<&'s str>,
    ) -> Result<(), SalesError> {
        Self::validate_line_id_and_position(line, seen_line_ids, seen_positions)?;
        Self::validate_line_sku(line)?;
        Self::validate_line_serial(line, seen_serials)?;
        Self::validate_line_amounts(sale, line)
    }

    /// Duplicate line ids/positions and non-positive positions:
    /// the UNIQUE constraints fire mid-insert, after the header and
    /// earlier lines have landed, and a position below 1 is not the
    /// 1-indexed ordinal every reader orders by.
    fn validate_line_id_and_position<'s>(
        line: &'s SaleLine,
        seen_line_ids: &mut Vec<&'s str>,
        seen_positions: &mut Vec<i64>,
    ) -> Result<(), SalesError> {
        if seen_line_ids.contains(&line.id.as_str()) {
            return Err(SalesError::validation(
                "id",
                format!("duplicate sale line id {}", line.id),
            ));
        }
        seen_line_ids.push(&line.id);
        if line.line_position <= 0 {
            return Err(SalesError::validation(
                "line_position",
                format!(
                    "sale line position must be positive, got {}",
                    line.line_position
                ),
            ));
        }
        if seen_positions.contains(&line.line_position) {
            return Err(SalesError::validation(
                "line_position",
                format!("duplicate sale line position {}", line.line_position),
            ));
        }
        seen_positions.push(line.line_position);
        Ok(())
    }

    /// A line SKU must be the spelling the cart producer carries
    /// (`Sku::try_new`: trimmed, non-empty, control-free): stock
    /// deduction and the report snapshot joins match the stored SKU
    /// verbatim against `products.sku`, so a blank, padded or
    /// control-bearing SKU sells goods whose stock never decrements
    /// and whose report row joins no product.
    fn validate_line_sku(line: &SaleLine) -> Result<(), SalesError> {
        if foundation::Sku::try_new(line.sku.clone()).is_none_or(|sku| sku.as_str() != line.sku) {
            return Err(SalesError::validation(
                "sku",
                format!(
                    "sale line sku {:?} is not the trimmed, non-empty, \
                     control-free spelling the cart producer carries",
                    line.sku
                ),
            ));
        }
        Ok(())
    }

    /// A present serial number is the SKU identity class with a
    /// uniqueness clause: it names one physical unit, the checkout
    /// UI sends it exactly as typed (blank-filtered, never trimmed)
    /// and the bridge stamps it verbatim, so a padded spelling
    /// evades exact-match duplicate and warranty lookups, and two
    /// lines carrying one serial record that unit sold twice while
    /// the second line's goods leave with no tracked identity.
    fn validate_line_serial<'s>(
        line: &'s SaleLine,
        seen_serials: &mut Vec<&'s str>,
    ) -> Result<(), SalesError> {
        let Some(serial) = &line.serial_number else {
            return Ok(());
        };
        if serial.trim() != serial.as_str()
            || serial.is_empty()
            || serial.chars().any(char::is_control)
        {
            return Err(SalesError::validation(
                "serial_number",
                format!(
                    "sale line serial number {serial:?} is not the trimmed, \
                     non-empty, control-free spelling a serial lookup matches"
                ),
            ));
        }
        if seen_serials.contains(&serial.as_str()) {
            return Err(SalesError::validation(
                "serial_number",
                format!(
                    "duplicate sale line serial number {serial}: \
                     one serial names one physical unit"
                ),
            ));
        }
        seen_serials.push(serial);
        Ok(())
    }

    /// Quantity, line-total divisibility, sale binding and line
    /// currency, in that order. A line total must divide by its
    /// quantity: the producer stores an effective (possibly
    /// overridden) unit price times `qty`, and downstream reward
    /// pricing and refund proration recover that unit price as
    /// `line_total / qty`, so an indivisible total truncates the
    /// derived price and strands a minor unit no field accounts
    /// for. Equality with `unit_price * qty` is NOT required --
    /// `unit_price` keeps the catalog price under an override while
    /// the total carries the charged one. A line keyed to another
    /// sale is invisible to `load_lines` under this header, and
    /// line money is re-denominated into `sale.currency` on read.
    fn validate_line_amounts(sale: &Sale, line: &SaleLine) -> Result<(), SalesError> {
        if line.qty <= 0 {
            return Err(SalesError::validation(
                "qty",
                format!("sale line quantity must be positive, got {}", line.qty),
            ));
        }
        if line.line_total.minor_units % line.qty != 0 {
            return Err(SalesError::validation(
                "line_total",
                format!(
                    "line {} total {} does not divide by its quantity {}: \
                     no per-unit price in minor units produces it",
                    line.id, line.line_total.minor_units, line.qty
                ),
            ));
        }
        if line.sale_id != sale.id {
            return Err(SalesError::validation(
                "sale_id",
                format!(
                    "line {} is keyed to sale {} but inserted under {}",
                    line.id, line.sale_id, sale.id
                ),
            ));
        }
        for money in [&line.unit_price, &line.line_total, &line.tax_amount] {
            if money.currency != sale.currency {
                return Err(SalesError::validation(
                    "currency",
                    format!(
                        "line {} money is in {} but the sale is in {}",
                        line.id, money.currency, sale.currency
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Header money is the money twin: `subtotal` is the sum of
    /// line totals by the fields' own contract, and
    /// `Sale::from_cart_with_user` leaves it zero until a
    /// settlement door stamps it, so an unstamped or hand-built
    /// sale persisted here stored subtotal 0 against real lines --
    /// the discount residual and refund proration then read a gross
    /// figure that never existed. Checked sum, refused pre-write,
    /// after the per-line guards so their field errors win.
    fn validate_line_subtotal(sale: &Sale) -> Result<(), SalesError> {
        let line_subtotal = sale
            .lines
            .iter()
            .try_fold(0_i64, |acc, line| {
                acc.checked_add(line.line_total.minor_units)
            })
            .ok_or_else(|| {
                SalesError::validation("subtotal", "sale subtotal overflows minor units")
            })?;
        if sale.subtotal.minor_units != line_subtotal {
            return Err(SalesError::validation(
                "subtotal",
                format!(
                    "subtotal {} disagrees with the sum of line totals {line_subtotal}",
                    sale.subtotal.minor_units
                ),
            ));
        }
        Ok(())
    }

    /// Tax allocation: a present per-rate breakdown is the audit
    /// trail for the line tax, so its rows must allocate that tax
    /// exactly -- the producer stamps one non-negative `tax_minor`
    /// row per rate and sets `tax_amount` to their sum. Persisting
    /// a breakdown that sums elsewhere (or is malformed, or hides
    /// a negative compensating row) stores per-rate reporting
    /// that contradicts the header tax. Allocation alone is not
    /// enough: both producer arms (DB rate and Lua override)
    /// stamp an integer `rate_bps` inside the authoring ceiling
    /// and a boolean `is_inclusive`, so a row claiming a rate no
    /// tax computation could have produced is refused too --
    /// otherwise the stored audit trail reports a rate that was
    /// never charged. The row must also name its rate: both
    /// producer arms stamp `rate_id` on every row (the rate's id
    /// string, or `null` for a Lua override), and the DB arm
    /// stamps the first row's id into `tax_rate_id`, so a row
    /// without a string-or-null `rate_id` allocates tax to no
    /// rate a filing consumer can name, and a stamped
    /// `tax_rate_id` disagreeing with the first row stores two
    /// answers to which rate was charged first. The converse is
    /// not judged: import nulls an unknown `tax_rate_id` for FK
    /// reconciliation while keeping the breakdown as the
    /// historical record. `None` stays the legacy no-breakdown
    /// shape and is not judged here.
    fn validate_tax_breakdowns(sale: &Sale) -> Result<(), SalesError> {
        for line in &sale.lines {
            Self::validate_line_tax_breakdown(line)?;
        }
        Ok(())
    }

    /// One line's tax breakdown allocation (see
    /// [`Self::validate_tax_breakdowns`]).
    fn validate_line_tax_breakdown(line: &SaleLine) -> Result<(), SalesError> {
        let Some(breakdown) = &line.tax_breakdown_json else {
            return Ok(());
        };
        let refuse = |reason: String| {
            SalesError::validation(
                "tax_breakdown_json",
                format!("line {} tax breakdown {reason}", line.id),
            )
        };
        let rows: Vec<serde_json::Value> = serde_json::from_str(breakdown)
            .map_err(|e| refuse(format!("is not a JSON array: {e}")))?;
        let (allocated, first_rate_id) = Self::sum_tax_breakdown_rows(line, &rows)?;
        if allocated != i128::from(line.tax_amount.minor_units) {
            return Err(refuse(format!(
                "allocates {allocated} but the line tax is {}",
                line.tax_amount.minor_units
            )));
        }
        if let Some(stamped) = &line.tax_rate_id
            && first_rate_id != Some(Some(stamped.as_str()))
        {
            return Err(refuse(format!(
                "first row rate_id {first_rate_id:?} disagrees with the line tax_rate_id {stamped:?} the producer stamps from it"
            )));
        }
        Ok(())
    }

    /// Sum a breakdown's `tax_minor` rows, refusing a row without
    /// an integer `tax_minor` or a negative compensating row.
    fn sum_tax_breakdown_rows<'r>(
        line: &SaleLine,
        rows: &'r [serde_json::Value],
    ) -> Result<(i128, Option<Option<&'r str>>), SalesError> {
        let refuse = |reason: String| {
            SalesError::validation(
                "tax_breakdown_json",
                format!("line {} tax breakdown {reason}", line.id),
            )
        };
        let mut allocated: i128 = 0;
        let mut first_rate_id: Option<Option<&str>> = None;
        for row in rows {
            let rate_id = match row.get("rate_id") {
                Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(id)) => Some(id.as_str()),
                _ => {
                    return Err(refuse("has a row without a string-or-null rate_id".into()));
                }
            };
            if first_rate_id.is_none() {
                first_rate_id = Some(rate_id);
            }
            let tax_minor = row
                .get("tax_minor")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| refuse("has a row without an integer tax_minor".into()))?;
            if tax_minor < 0 {
                return Err(refuse(format!(
                    "has a negative tax_minor row ({tax_minor})"
                )));
            }
            let rate_bps = row
                .get("rate_bps")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| refuse("has a row without an integer rate_bps".into()))?;
            if !(0..=kasirmu_core::db::tax::MAX_TAX_RATE_BPS).contains(&rate_bps) {
                return Err(refuse(format!(
                    "has a rate_bps row ({rate_bps}) outside the authoring \
                     ceiling 0..={}",
                    kasirmu_core::db::tax::MAX_TAX_RATE_BPS
                )));
            }
            if row
                .get("is_inclusive")
                .and_then(serde_json::Value::as_bool)
                .is_none()
            {
                return Err(refuse("has a row without a boolean is_inclusive".into()));
            }
            allocated += i128::from(tax_minor);
        }
        Ok((allocated, first_rate_id))
    }

    /// Modifier blob: a present, non-empty `modifiers_json` must
    /// decode as the modifier list the KDS fanout reads
    /// (`Vec<KdsModifier>`). That consumer refuses an unreadable
    /// blob outright -- a plain ticket would silently drop the
    /// customer's choices -- but it runs after the sale is
    /// persisted, so storing the blob verbatim here turns a
    /// completed, paid sale into a kitchen ticket that can never
    /// be created. The consumer's own decode is the standard, so
    /// the two cannot drift on what readable means; `None` and
    /// the empty string stay the legacy no-modifiers shapes the
    /// consumer also accepts.
    fn validate_modifiers_blobs(sale: &Sale) -> Result<(), SalesError> {
        for line in &sale.lines {
            let Some(modifiers) = &line.modifiers_json else {
                continue;
            };
            if modifiers.is_empty() {
                continue;
            }
            serde_json::from_str::<Vec<kasirmu_core::KdsModifier>>(modifiers).map_err(|e| {
                SalesError::validation(
                    "modifiers_json",
                    format!("line {} modifiers_json is unreadable: {e}", line.id),
                )
            })?;
        }
        Ok(())
    }

    /// `tax_total` is the sum of line tax by the fields' own
    /// contract, checked the same way as the subtotal.
    fn validate_line_tax_total(sale: &Sale) -> Result<(), SalesError> {
        let line_tax = sale
            .lines
            .iter()
            .try_fold(0_i64, |acc, line| {
                acc.checked_add(line.tax_amount.minor_units)
            })
            .ok_or_else(|| {
                SalesError::validation("tax_total", "sale tax total overflows minor units")
            })?;
        if sale.tax_total.minor_units != line_tax {
            return Err(SalesError::validation(
                "tax_total",
                format!(
                    "tax_total {} disagrees with the sum of line tax {line_tax}",
                    sale.tax_total.minor_units
                ),
            ));
        }
        Ok(())
    }

    /// The total is bounded by the same identity the sync money block
    /// re-derives (`total == subtotal + tax - discount + tip +
    /// service`, discount non-negative): a total above subtotal +
    /// tax + tip + service is a negative discount -- an overcharge
    /// no field explains -- while at or below that sum stays
    /// legitimate (zero discount with exclusive tax at the bound;
    /// a discount residual and/or inclusive tax below it). The
    /// stated `discount_percent` bounds the residual from below
    /// the same way: it is the percentage APPLIED, complement-
    /// applied to the subtotal by the cart producer before
    /// exclusive tax and charges are added, so the residual
    /// (`subtotal + tax + tip + service - total`, which inclusive
    /// tax and any further fixed/promotion reduction only widen)
    /// must cover at least that percentage of the subtotal -- a
    /// sale claiming half off while charging the full subtotal
    /// stores a discount the customer never received.
    fn validate_sale_total_bounds(sale: &Sale) -> Result<(), SalesError> {
        // i128: each part is ceiling-bounded by validate_sale_charges,
        // but their sum need not fit the total's own i64 range, and a
        // sum past i64::MAX explains any total the ceiling admits.
        let explainable = i128::from(sale.subtotal.minor_units)
            + i128::from(sale.tax_total.minor_units)
            + i128::from(sale.tip_minor)
            + i128::from(sale.service_charge_minor);
        if i128::from(sale.total.minor_units) > explainable {
            return Err(SalesError::validation(
                "total",
                format!(
                    "total {} exceeds subtotal + tax + tip + service ({explainable}): \
                     no non-negative discount explains it",
                    sale.total.minor_units
                ),
            ));
        }
        // The discount the header claims must be in the total:
        // `discount_percent` is complement-applied to the subtotal
        // by the cart producer, so the residual above must cover
        // at least that share of the subtotal. Ceiling, not floor:
        // the complement truncates (`floor(90% of 1_201) = 1_080`),
        // so the granted discount is `ceil(10% of 1_201) = 121`.
        // i128 for the same reason as `explainable` above.
        let residual = explainable - i128::from(sale.total.minor_units);
        let claimed =
            (i128::from(sale.subtotal.minor_units) * i128::from(sale.discount_percent) + 99) / 100;
        if residual < claimed {
            return Err(SalesError::validation(
                "discount_percent",
                format!(
                    "discount_percent {} claims {claimed} off the subtotal {} \
                     but the total {} grants only {residual}",
                    sale.discount_percent, sale.subtotal.minor_units, sale.total.minor_units
                ),
            ));
        }
        Ok(())
    }

    /// Insert a new sale and its line items inside a transaction.
    pub fn create_sale_tx(&self, tx: &Transaction, sale: &Sale) -> Result<(), SalesError> {
        Self::validate_sale_coherence(sale)?;
        // O-L22 (first clause only): the stored status is the enum's own
        // canonical spelling. The previous path round-tripped through
        // `serde_json::to_string` and then stripped the JSON quotes
        // (`"pending"` -> `pending`); `as_stored_str()` yields the same bytes
        // without an allocation or a serialization error, and
        // `repository_tests::stored_status_string_matches_pre_ol22_serde_path`
        // proves the two are identical for every variant.
        //
        // O-L22's second clause: the INSERTs run from the connection's
        // prepared-statement cache, but through `Namespace`, never raw
        // `tx.prepare_cached`. Raw `Connection::prepare_cached` knows nothing
        // about namespaces -- it would drop `check_statement` and with it the
        // P3.2 ownership guard (that version was written, caught and reverted).
        // `Namespace::prepare_cached`/`execute_cached` run the check on EVERY
        // call, including on a cache hit, so the cache saves the compile and
        // never the guard.
        let status_str = sale.status.as_stored_str();
        // A transaction is a property of the connection, so a store built over
        // the passed `tx` writes inside the caller's transaction while still
        // running the namespace check.
        let ns = NamespacedStore::new(
            Store::new(tx),
            OWNER,
            Grants::from_manifest_json(OWNER, MANIFEST),
        );
        ns.own().execute_cached(
            "INSERT INTO sales (id, status, total_minor, line_count, currency, payment_method, tendered_minor, user_id, created_at, updated_at, discount_percent, discount_label, subtotal_minor, tax_total_minor, customer_id, version, base_currency, base_total_minor, tender_rate_millionths, tip_minor, service_charge_minor)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
            params![
                sale.id,
                status_str,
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
        )?;

        // O-L22: checked once here (cached path), executed per line below -- this
        // is the statement that used to be compiled again for every line.
        //
        // The namespace handle is bound to a local first: `ns.own()` returns a
        // temporary and `prepare_cached` borrows from it, so inlining the call
        // would free the handle while the statement still borrows it (E0716).
        let ns_own = ns.own();
        let mut insert_line = ns_own.prepare_cached(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, line_position, tax_minor, tax_rate_id, tax_breakdown_json, serial_number, course, modifiers_json, currency)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        )?;
        for line in &sale.lines {
            insert_line.execute(params![
                line.id,
                line.sale_id,
                line.sku,
                line.qty,
                line.unit_price.minor_units,
                line.line_total.minor_units,
                line.line_position,
                line.tax_amount.minor_units,
                line.tax_rate_id,
                line.tax_breakdown_json,
                line.serial_number,
                line.course,
                line.modifiers_json,
                line.unit_price.currency.to_string(),
            ])?;
        }

        Ok(())
    }

    /// Update sale status.
    ///
    /// The write is a compare-and-set: the stored status is read, the `UPDATE`
    /// carries `AND status = ?observed`, and a zero-row match is a conflict
    /// instead of a blind overwrite. The unconditional `UPDATE … WHERE id = ?`
    /// this replaces threw away `Namespace::execute`'s rows-affected count
    /// entirely, so a write that landed on no row answered `Ok(())` — the residue
    /// the core twin repairs at `crates/kasirmu-core/src/db/sales_crud.rs:649-668`,
    /// where it made the conflict branch unreachable for the one race it existed
    /// to catch. The explicit transaction is the file's own invariant (AGENTS.md:
    /// "SQLite writes only inside a rusqlite transaction"), which the autocommit
    /// `execute` violated.
    ///
    /// `SaleStatus::can_transition_to` IS enforced here, matching the core
    /// twin (`Store::update_sale_status_for_tenant`): this door is public, so
    /// leaving the matrix to `service.rs` let a direct caller void a
    /// Completed sale with no refund or stock reversal, or resurrect a
    /// Voided one, through the one write every status change passes.
    ///
    /// The identity match is exact and unique, as at
    /// [`get_sale`](Self::get_sale): a case-variant spelling under a
    /// non-binary column collation names no sale here, and duplicate
    /// rows under one id refuse before any write instead of the DAG
    /// being judged on the first twin while the `UPDATE` voids every
    /// same-status twin (or one twin of a mixed pair) under one `Ok`.
    ///
    /// # Errors
    /// Returns [`SalesError::NotFound`] when no row carries `id`,
    /// [`SalesError::Validation`] on `id` when duplicate rows do,
    /// [`SalesError::Validation`] when the stored status cannot be parsed or
    /// the requested transition is outside the state-machine DAG, or
    /// completing the sale would stamp it with a deferred/gift-card
    /// tender no companion receivable/redemption backs (the
    /// write path applying MSL-1's fail-closed standard, which a blind `UPDATE`
    /// used to skip straight past), [`SalesError::Conflict`] when the row moved
    /// between the read and the write, and [`SalesError::Db`] /
    /// [`SalesError::Namespace`] for database and ownership-check failures.
    pub fn update_sale_status(&self, id: &str, status: SaleStatus) -> Result<(), SalesError> {
        // The observed status is both the CAS predicate and the fail-closed read:
        // a status the reader cannot parse is refused rather than silently
        // overwritten.
        let (observed, stored_method) = {
            let mut rows: Vec<(String, Option<String>)> = self.ns.own().query(
                "SELECT status, payment_method FROM sales WHERE id = ?1 COLLATE BINARY LIMIT 2",
                params![id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )?;
            if rows.len() > 1 {
                return Err(SalesError::validation(
                    "id",
                    format!("duplicate sale rows carry id {id:?}: identity is ambiguous"),
                ));
            }
            rows.pop().ok_or_else(|| SalesError::NotFound {
                entity: "sale",
                id: id.to_string(),
            })?
        };
        let current = SaleStatus::from_stored_str(&observed).ok_or_else(|| {
            SalesError::validation(
                "status",
                format!("unrecognized stored sale status: {observed}"),
            )
        })?;
        if !SaleStatus::can_transition_to(current, status) {
            return Err(SalesError::validation(
                "status",
                format!(
                    "cannot transition from {} to {}",
                    current.as_stored_str(),
                    status.as_stored_str()
                ),
            ));
        }
        Self::refuse_completed_uncollected_tender(status, stored_method.as_deref())?;

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // O-L22: same canonical spelling as the insert path (was a serde_json
        // round trip and a quote strip).
        let status_str = status.as_stored_str();

        let tx = self.ns.conn().unchecked_transaction()?;
        // A fresh store over the transaction — the idiom `create_sale_tx` uses, so
        // the write still goes through `check_statement` instead of a raw
        // `tx.execute` that would skip the P3.2 ownership guard.
        let ns = NamespacedStore::new(
            Store::new(&tx),
            OWNER,
            Grants::from_manifest_json(OWNER, MANIFEST),
        );
        let rows = ns.own().execute(
            "UPDATE sales SET status = ?1, updated_at = ?2, version = version + 1
             WHERE id = ?3 COLLATE BINARY AND status = ?4",
            params![status_str, now, id, observed],
        )?;
        if rows != 1 {
            tx.rollback()?;
            return Err(SalesError::Conflict {
                entity: "sale",
                field: "status",
            });
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
