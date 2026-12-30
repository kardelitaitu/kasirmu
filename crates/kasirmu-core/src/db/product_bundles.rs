//! CRUD for product bundles and bundle-items.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 6)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: tx on every multi-row write; batched item load avoids N+1; clean
next: none | perf: batched load
*/
//!
//! A bundle is a single SKU that contains multiple sub-items. All
//! multi-row writes use transactions for atomicity.

use rusqlite::{OptionalExtension, params};

use crate::error::CoreError;
use crate::product_bundle::{BundleItem, BundleWithItems, ProductBundle};

use super::Store;

/// Insert one `bundle_items` row, mapping a missing component product to a
/// typed error naming the SKU (MSL-48).
///
/// `bundle_items.sku` is `REFERENCES products(sku)`, and the SKU arrives as an
/// untyped `String` that the editor renders as free text. Without this mapping
/// a typo reaches the caller as a bare `FOREIGN KEY constraint failed` — no
/// field, no SKU, and nothing saying the *product* is what is missing — while
/// the bridge forwards the value unvalidated and the screen shows its generic
/// "could not be saved" message, because a DB error is not the client-side
/// validation error that catch distinguishes.
///
/// `NotFound` with `entity: "product"` and the offending SKU as `id` is the
/// answer the UI can act on, and it matches how the rest of the crate reports a
/// reference to a row that is not there.
/// Insert one `product_bundles` row, mapping a missing bundle product to a typed
/// error naming the SKU (MSL-48).
///
/// `bundle_sku` is `UNIQUE REFERENCES products(sku)`: a bundle is itself a
/// product, so the bundle SKU must already exist. The same raw-FK problem as the
/// item SKUs, on the row written first.
/// Bundle-level price guard, shared by the create and update doors.
///
/// MSL-51 validated the item override and the line quantity; the bundle's own
/// price was never checked and its column has no CHECK, so a negative price
/// persisted as a sellable product the checkout cannot price — it fails later
/// inside the tax computation, naming nothing an operator can act on.
fn validate_bundle_price(bundle: &ProductBundle) -> Result<(), CoreError> {
    // MONEY-BOUNDS: ceiling twin of the sign guard below.
    if bundle
        .bundle_price_minor
        .is_some_and(|p| !foundation::money::minor_within_ceiling(p))
    {
        return Err(CoreError::Validation {
            field: "bundle_price_minor",
            message: format!(
                "bundle price {} exceeds the maximum of {} minor units",
                bundle.bundle_price_minor.unwrap_or_default(),
                foundation::money::MAX_MINOR_UNITS
            ),
        });
    }
    if bundle.bundle_price_minor.is_some_and(|p| p < 0) {
        return Err(CoreError::Validation {
            field: "bundle_price_minor",
            message: format!(
                "bundle price must not be negative, got {}",
                bundle.bundle_price_minor.unwrap_or_default()
            ),
        });
    }
    Ok(())
}

/// Refuse a bundle that mixes currencies.
///
/// BUNDLE-MIXED-CURRENCY-01: the schema states the rule at
/// `20260813_init.sql:394` — "Currency (must match component currencies)" — and
/// nothing enforced it. A bundle priced in USD with an IDR component saved
/// cleanly, then failed at checkout (line currency vs sale currency) or, where
/// the bundle price overrides the components, charged one number in the wrong
/// unit while deducting components priced in another.
///
/// The component's own currency is the authority, read here inside the writer's
/// transaction so the check and the item INSERTs see one snapshot. An unknown
/// SKU is left to `map_sku_constraint`, which already answers with
/// `NotFound { entity: "product", id: sku }`; this check must not take that
/// error away from it.
fn validate_bundle_currencies(
    tx: &rusqlite::Transaction<'_>,
    bundle: &ProductBundle,
    items: &[BundleItem],
) -> Result<(), CoreError> {
    for item in items {
        let component: Option<String> = tx
            .query_row(
                "SELECT currency FROM products WHERE sku = ?1",
                params![item.sku],
                |row| row.get(0),
            )
            .optional()?;
        let Some(component) = component else {
            continue;
        };
        if component != bundle.currency {
            return Err(CoreError::Validation {
                field: "currency",
                message: format!(
                    "bundle {} is priced in {}, but component {} is priced in {}; \
                     a bundle must hold one currency",
                    bundle.bundle_sku, bundle.currency, item.sku, component
                ),
            });
        }
    }
    Ok(())
}

/// Map a constraint violation on a bundle write to the SKU the caller must change.
///
/// Both the header INSERT and the item INSERT have exactly one FK the caller can
/// break by naming the wrong SKU, so one message serves both — and this was two
/// copies of the same four-arm match before it was one function.
/// The `product_bundles` columns [`row_to_bundle`] maps, in one place: three
/// read doors repeated this list verbatim before it was a constant.
const BUNDLE_COLUMNS: &str = "id, bundle_sku, name, description, bundle_price_minor, currency, active, created_at, updated_at";

fn map_sku_constraint(result: rusqlite::Result<usize>, sku: &str) -> Result<(), CoreError> {
    // BUNDLE-UNIQUE-MISLABELED-NOTFOUND-01: this used to answer EVERY
    // `ConstraintViolation` with `NotFound { entity: "product" }`. The two arms
    // are different facts and the coarse code cannot tell them apart, so a
    // duplicate `product_bundles.bundle_sku` — both rows exist — was reported
    // as a missing product, which is `CoreErrorKind::NotFound` on the wire and
    // makes a client drop the row from a picker instead of saying "taken".
    //
    // Switch on the EXTENDED code: 787 = SQLITE_CONSTRAINT_FOREIGNKEY (the
    // caller named a SKU that is not a product — the original meaning), 2067 =
    // SQLITE_CONSTRAINT_UNIQUE (the bundle sku is already in use). Anything
    // else (CHECK, NOT NULL) stays a raw `Db`: it is not a caller-fixable
    // refusal and labelling it would hide a schema fault.
    match result {
        Err(rusqlite::Error::SqliteFailure(e, message)) => match e.extended_code.get() {
            787 => Err(CoreError::NotFound {
                entity: "product",
                id: sku.to_owned(),
            }),
            2067 => Err(CoreError::Conflict {
                entity: "bundle",
                field: "bundle_sku",
            }),
            _ => Err(rusqlite::Error::SqliteFailure(e, message).into()),
        },
        Err(e) => Err(e.into()),
        Ok(_) => Ok(()),
    }
}

fn insert_bundle_row(
    tx: &rusqlite::Transaction<'_>,
    bundle: &ProductBundle,
) -> Result<(), CoreError> {
    map_sku_constraint(
        tx.execute(
            "INSERT INTO product_bundles (id, bundle_sku, name, description, bundle_price_minor, currency, active, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                bundle.id,
                bundle.bundle_sku,
                bundle.name,
                bundle.description,
                bundle.bundle_price_minor,
                bundle.currency,
                i32::from(bundle.active),
                bundle.created_at,
                bundle.updated_at,
            ],
        ),
        &bundle.bundle_sku,
    )
}

fn insert_bundle_item(tx: &rusqlite::Transaction<'_>, item: &BundleItem) -> Result<(), CoreError> {
    // MSL-51: `bundle_items.qty` is `INTEGER NOT NULL DEFAULT 1` with no CHECK, and
    // nothing validated it on the write path — the desktop editor guards it
    // client-side (the bundle-management screen) but both shells reach the
    // same bridge command, so the tablet or any IPC caller could store a
    // non-positive quantity. Negative component counts are meaningless: nothing
    // sums them for money (the bundle has its own price), so they survive as
    // corrupt rows that stock deduction and reporting would read as real.
    //
    // Rejecting here rather than adding a DB CHECK keeps the failure a named
    // field instead of a raw constraint error (the MSL-40 lesson), and avoids a
    // migration for a rule the store can enforce.
    if item.qty <= 0 {
        return Err(CoreError::Validation {
            field: "qty",
            message: format!("bundle item quantity must be positive, got {}", item.qty),
        });
    }
    // MSL-51, same class: `unit_price_minor` is a price OVERRIDE with no CHECK and
    // no store-side validation, while the editor refuses negatives. Nothing in
    // `kasirmu-core` sums this column today (the `qty * unit_price_minor`
    // arithmetic at `sales_tax.rs:385` is SALE lines), so a negative value is
    // inert — this is a consistency pin rather than a live wrong answer, recorded
    // as such. It belongs here because the column is money: the first consumer to
    // trust it would otherwise inherit a value the UI believes is impossible.
    if item.unit_price_minor.is_some_and(|p| p < 0) {
        return Err(CoreError::Validation {
            field: "unit_price_minor",
            message: format!(
                "bundle item price override must not be negative, got {}",
                item.unit_price_minor.unwrap_or_default()
            ),
        });
    }
    map_sku_constraint(
        tx.execute(
            "INSERT INTO bundle_items (id, bundle_id, sku, qty, unit_price_minor)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                item.id,
                item.bundle_id,
                item.sku,
                item.qty,
                item.unit_price_minor
            ],
        ),
        &item.sku,
    )
}

/// The shape both write doors return: the bundle as submitted plus its items.
fn bundle_with_items(bundle: &ProductBundle, items: &[BundleItem]) -> BundleWithItems {
    BundleWithItems {
        bundle: bundle.clone(),
        items: items.to_vec(),
    }
}

// ── Row mappers ──────────────────────────────────────────────────────────

fn row_to_bundle(row: &rusqlite::Row) -> rusqlite::Result<(ProductBundle, i64)> {
    let active: i64 = row.get("active")?;
    let bundle = ProductBundle {
        id: row.get("id")?,
        bundle_sku: row.get("bundle_sku")?,
        name: row.get("name")?,
        description: row.get("description")?,
        bundle_price_minor: row.get("bundle_price_minor")?,
        currency: row.get("currency")?,
        active: active == 1,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    };
    Ok((bundle, active))
}

fn row_to_bundle_item(row: &rusqlite::Row) -> rusqlite::Result<BundleItem> {
    Ok(BundleItem {
        id: row.get("id")?,
        bundle_id: row.get("bundle_id")?,
        sku: row.get("sku")?,
        qty: row.get("qty")?,
        unit_price_minor: row.get("unit_price_minor")?,
    })
}

// ── CRUD ─────────────────────────────────────────────────────────────────

impl Store<'_> {
    /// List all bundles with their items.
    pub fn list_bundles(&self) -> Result<Vec<BundleWithItems>, CoreError> {
        let bundles = {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT {BUNDLE_COLUMNS} FROM product_bundles ORDER BY name"
            ))?;
            let rows = stmt.query_map([], row_to_bundle)?;
            rows.map(|r| super::exact_stored_active(r?))
                .collect::<Result<Vec<_>, CoreError>>()?
        };

        let items = self.load_all_bundle_items()?;

        Ok(assemble(bundles, items))
    }

    /// Get a single bundle by id.
    pub fn get_bundle(&self, id: &str) -> Result<Option<BundleWithItems>, CoreError> {
        self.get_bundle_where("id", id)
    }

    /// One read door for both column-keyed lookups: `column` is a literal column
    /// name chosen by the caller above, never caller input.
    fn get_bundle_where(
        &self,
        column: &str,
        value: &str,
    ) -> Result<Option<BundleWithItems>, CoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {BUNDLE_COLUMNS} FROM product_bundles WHERE {column} = ?1"
        ))?;
        let bundle = match stmt.query_row(params![value], row_to_bundle) {
            Ok(b) => super::exact_stored_active(b)?,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let items = self.load_bundle_items(&bundle.id)?;
        Ok(Some(BundleWithItems { bundle, items }))
    }

    /// Look up a bundle by its SKU (for scanning/lookup).
    pub fn get_bundle_by_sku(&self, sku: &str) -> Result<Option<BundleWithItems>, CoreError> {
        self.get_bundle_where("bundle_sku", sku)
    }

    /// Create a new bundle with its items in a transaction.
    pub fn create_bundle(
        &self,
        bundle: &ProductBundle,
        items: &[BundleItem],
    ) -> Result<BundleWithItems, CoreError> {
        validate_bundle_price(bundle)?;
        let tx = self.conn.unchecked_transaction()?;
        validate_bundle_currencies(&tx, bundle, items)?;

        insert_bundle_row(&tx, bundle)?;

        for item in items {
            insert_bundle_item(&tx, item)?;
        }

        tx.commit()?;

        Ok(bundle_with_items(bundle, items))
    }

    /// Update a bundle and replace its items in a transaction.
    pub fn update_bundle(
        &self,
        bundle: &ProductBundle,
        items: &[BundleItem],
    ) -> Result<BundleWithItems, CoreError> {
        validate_bundle_price(bundle)?;
        let tx = self.conn.unchecked_transaction()?;
        validate_bundle_currencies(&tx, bundle, items)?;

        // MSL-48: the same typed mapping as the create path — renaming a bundle
        // onto a SKU that is not a product would otherwise leak a raw FK error.
        let renamed = tx.execute(
            "UPDATE product_bundles
             SET bundle_sku = ?2, name = ?3, description = ?4,
                 bundle_price_minor = ?5, currency = ?6, active = ?7,
                 updated_at = ?8
             WHERE id = ?1",
            params![
                bundle.id,
                bundle.bundle_sku,
                bundle.name,
                bundle.description,
                bundle.bundle_price_minor,
                bundle.currency,
                i32::from(bundle.active),
                bundle.updated_at,
            ],
        );
        if let Err(rusqlite::Error::SqliteFailure(e, _)) = &renamed
            && e.code == rusqlite::ErrorCode::ConstraintViolation
        {
            return Err(CoreError::NotFound {
                entity: "product",
                id: bundle.bundle_sku.clone(),
            });
        }
        // BUNDLE-UPDATE-MISSING-ID-01: a zero-row UPDATE means the bundle id is
        // not there. Without this check the call went on to delete (nothing) and
        // insert items, and an EMPTY item list returned `Ok` — a save the UI
        // reports as successful that persisted nothing. With items it surfaced
        // as a raw FK failure from `bundle_items`, naming a constraint instead of
        // the bundle. `NotFound` is what every other missing-row door answers.
        if renamed? == 0 {
            return Err(CoreError::NotFound {
                entity: "bundle",
                id: bundle.id.clone(),
            });
        }

        // Delete old items and re-insert.
        tx.execute(
            "DELETE FROM bundle_items WHERE bundle_id = ?1",
            params![bundle.id],
        )?;
        for item in items {
            insert_bundle_item(&tx, item)?;
        }

        tx.commit()?;

        Ok(bundle_with_items(bundle, items))
    }

    /// Delete a bundle and its items.
    pub fn delete_bundle(&self, id: &str) -> Result<(), CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM bundle_items WHERE bundle_id = ?1", params![id])?;
        tx.execute("DELETE FROM product_bundles WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────

impl Store<'_> {
    fn load_all_bundle_items(&self) -> Result<Vec<BundleItem>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, bundle_id, sku, qty, unit_price_minor
             FROM bundle_items
             ORDER BY bundle_id, sku",
        )?;
        let rows = stmt.query_map([], row_to_bundle_item)?;
        rows.map(|r| Ok(r?)).collect()
    }

    fn load_bundle_items(&self, bundle_id: &str) -> Result<Vec<BundleItem>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, bundle_id, sku, qty, unit_price_minor
             FROM bundle_items
             WHERE bundle_id = ?1
             ORDER BY sku",
        )?;
        let rows = stmt.query_map(params![bundle_id], row_to_bundle_item)?;
        rows.map(|r| Ok(r?)).collect()
    }
}

fn assemble(bundles: Vec<ProductBundle>, items: Vec<BundleItem>) -> Vec<BundleWithItems> {
    let mut grouped: std::collections::HashMap<String, Vec<BundleItem>> =
        std::collections::HashMap::new();
    for item in items {
        grouped
            .entry(item.bundle_id.clone())
            .or_default()
            .push(item);
    }
    bundles
        .into_iter()
        .map(|b| BundleWithItems {
            bundle: b.clone(),
            items: grouped.remove(&b.id).unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
#[path = "product_bundles_tests.rs"]
mod tests;
