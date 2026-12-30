//! ADR-89 v1.1 product capture seats (section 9).
//!
//! The pre-image reads and `changed_fields` diffs for the product
//! originator doors in `products_crud`, extracted so that file stays
//! inside its per-file line budget. Each helper runs inside the
//! caller's mutation transaction: the pre-image is read under the
//! same write lock as the UPDATE, and capture happens after every
//! refusal, before commit — an event that cannot be recorded fails
//! the mutation rather than announcing nothing.
//!
//! Field names only, never values. `cost_minor`,
//! `default_supplier_id` and `notes` are local-only and excluded
//! entirely; an empty diff captures nothing.

use rusqlite::{OptionalExtension, params};

use super::super::webhook_capture::{capture_product_in_tx, capture_stock_in_tx};
use super::UpdateProductAttributes;
use crate::error::CoreError;
use crate::{Product, ProductType};

/// Normalise an optional barcode to what the API reports (MSL-45).
///
/// `Barcode::new` rejects only empty/whitespace, and until this helper the
/// write path bound the caller's raw string while the return/read paths applied
/// `Barcode::new(..).ok()`. A whitespace-only barcode therefore landed in the
/// column (trimmed by nothing), was reported as `None` by every surface, and —
/// because `uq_products_barcode` is UNIQUE — consumed the one NULL-free slot,
/// so the NEXT blank-barcode product was refused with
/// `Conflict { field: "sku or barcode" }` even when its SKU was unique.
///
/// Reachable from the product screen (its variant-management view binds the
/// raw field and passes `form.barcode || null`, where a spaces-only string is
/// truthy) and unvalidated by the bridge's write path.
///
/// Returning `None` for a blank value makes the column agree with the API and
/// releases the unique slot; a real barcode still stores trimmed, which is the
/// same normalisation `Barcode::new` performs internally. Moved here from
/// `products_crud` with the ADR-89 capture seats, which diff barcodes
/// after the same normalisation.
pub(crate) fn normalise_barcode(barcode: Option<&str>) -> Option<String> {
    let trimmed = barcode?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Capture opening stock for an originator create: positive
/// initial stock at the canonical location, `prev = 0`. There is
/// no `product.created` webhook in v1.1, so this is how opening
/// stock announces. Suppressed (sync) creates and zero stock
/// capture nothing.
pub(crate) fn capture_initial_stock_in_tx(
    tx: &rusqlite::Transaction<'_>,
    product_id: &str,
    sku: &str,
    initial_stock: i64,
    capture: bool,
) -> Result<(), CoreError> {
    if capture && initial_stock > 0 {
        capture_stock_in_tx(
            tx,
            product_id,
            sku,
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            0,
            initial_stock,
            initial_stock,
            "initial-stock",
        )?;
    }
    Ok(())
}

/// The `update_product` pre-image: every capturable field as stored
/// before the UPDATE, read inside its transaction.
#[derive(Debug)]
pub(crate) struct ProductPreImage {
    pub product_id: String,
    pub product_type: String,
    name: String,
    price_minor: i64,
    currency: String,
    category_id: Option<String>,
    barcode: Option<String>,
}

pub(crate) fn read_product_pre_image(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
) -> Result<ProductPreImage, CoreError> {
    tx.query_row(
        "SELECT id, product_type, name, price_minor, currency, category_id, barcode \
         FROM products WHERE sku = ?1",
        params![sku],
        |row| {
            Ok(ProductPreImage {
                product_id: row.get(0)?,
                product_type: row.get(1)?,
                name: row.get(2)?,
                price_minor: row.get(3)?,
                currency: row.get(4)?,
                category_id: row.get(5)?,
                barcode: row.get(6)?,
            })
        },
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound {
            entity: "product",
            id: sku.to_owned(),
        },
        other => other.into(),
    })
}

/// Diff the pre-image against the post-update row and capture
/// `product.updated` at the bumped version. `product_type` diffs
/// semantically (parsed type), `barcode` after normalisation, so
/// a rewrite of the same value in another spelling is no change.
#[allow(clippy::too_many_arguments)]
pub(crate) fn capture_product_update_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
    pre: &ProductPreImage,
    product: &Product,
    currency: &str,
    category_id: Option<&str>,
    barcode: Option<&str>,
    current_type: ProductType,
    new_type: ProductType,
) -> Result<(), CoreError> {
    let mut changed_fields: Vec<&str> = Vec::new();
    if pre.name != product.name {
        changed_fields.push("name");
    }
    if pre.price_minor != product.price.minor_units {
        changed_fields.push("price_minor");
    }
    if pre.currency != currency {
        changed_fields.push("currency");
    }
    if pre.category_id.as_deref() != category_id {
        changed_fields.push("category_id");
    }
    if normalise_barcode(pre.barcode.as_deref()).as_deref() != barcode {
        changed_fields.push("barcode");
    }
    if current_type != new_type {
        changed_fields.push("product_type");
    }
    capture_product_in_tx(
        tx,
        sku,
        &pre.product_id,
        product.version,
        &changed_fields,
        false,
    )
}

/// The `update_product_attributes` pre-image: the capturable
/// patched fields as stored, plus identity and version state.
#[derive(Debug)]
pub(crate) struct ProductAttributePreImage {
    product_id: String,
    version: i64,
    brand: Option<String>,
    rack_location: Option<String>,
    unit: Option<String>,
    is_active: i64,
}

pub(crate) fn read_product_attribute_pre_image(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
) -> Result<ProductAttributePreImage, CoreError> {
    tx.query_row(
        "SELECT id, version, brand, rack_location, unit, is_active \
         FROM products WHERE sku = ?1",
        params![sku],
        |row| {
            Ok(ProductAttributePreImage {
                product_id: row.get(0)?,
                version: row.get(1)?,
                brand: row.get(2)?,
                rack_location: row.get(3)?,
                unit: row.get(4)?,
                is_active: row.get(5)?,
            })
        },
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound {
            entity: "product",
            id: sku.to_owned(),
        },
        other => other.into(),
    })
}

/// Diff the patched fields against the pre-image and capture
/// `product.updated`. Attributes do not bump `version`; the event
/// carries it as state, and receivers must not dedupe by version
/// (one UI save can emit two events with disjoint fields).
pub(crate) fn capture_product_attributes_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
    pre: &ProductAttributePreImage,
    attrs: &UpdateProductAttributes,
) -> Result<(), CoreError> {
    let mut changed_fields: Vec<&str> = Vec::new();
    if attrs.brand.is_some() && attrs.brand.as_ref() != Some(&pre.brand) {
        changed_fields.push("brand");
    }
    if attrs.rack_location.is_some() && attrs.rack_location.as_ref() != Some(&pre.rack_location) {
        changed_fields.push("rack_location");
    }
    if attrs.unit.is_some() && attrs.unit.as_ref() != Some(&pre.unit) {
        changed_fields.push("unit");
    }
    if attrs
        .is_active
        .is_some_and(|active| i64::from(active) != pre.is_active)
    {
        changed_fields.push("is_active");
    }
    capture_product_in_tx(
        tx,
        sku,
        &pre.product_id,
        pre.version,
        &changed_fields,
        false,
    )
}

/// The product id for a SKU, if present — read before a delete so
/// the tombstone event can name the row that is about to go.
pub(crate) fn product_id_for_sku(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
) -> Result<Option<String>, CoreError> {
    Ok(tx
        .query_row(
            "SELECT id FROM products WHERE sku = ?1",
            params![sku],
            |row| row.get(0),
        )
        .optional()?)
}

/// Capture `product.deleted` at the tombstone version (deleted
/// version + 1) inside the delete transaction. A missing id means
/// the delete already refused; nothing captures.
pub(crate) fn capture_product_deleted_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
    product_id: Option<String>,
    tombstone_version: i64,
    capture: bool,
) -> Result<(), CoreError> {
    if capture && let Some(product_id) = product_id {
        capture_product_in_tx(tx, sku, &product_id, tombstone_version, &[], true)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "products_capture_tests.rs"]
mod tests;
