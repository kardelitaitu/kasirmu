//! Purchasing command DTOs and pure command bodies.
//!
//! Extracted from `kasirmu_bridge::purchasing` (PR 189 bridge-size
//! repair, 2026-12-31, following the `modules_tax::commands`
//! precedent): the supplier / purchase-order DTOs the shells consume
//! and the pure `&Connection` bodies behind them are purchasing-domain
//! logic, so they live in the purchasing module; the bridge keeps the
//! twenty session/global doors (session resolution, permission gates,
//! lock order), re-exports these types so shell imports, Specta
//! registration and wire shapes are unchanged, and delegates the
//! `run_*` bodies. Nothing here resolves a session or checks a
//! permission, so callers must gate first.
//!
//! Error contract: bodies return [`PurchasingError`]. Core store
//! failures keep their typed `CoreError` (the bridge rebuilds the
//! exact `BridgeError::Core` arm, discriminator and message), and the
//! field validators raise `PurchasingError::Invalid` carrying the
//! exact message the bridge doors raised as `BridgeError::Invalid`
//! before the move. The validators are separate entry points because
//! the doors run them BEFORE session resolution / the global lock —
//! that gate order is part of the wire behaviour (a blank field
//! refuses as Invalid even with a dead session), so `run_create_*`
//! assume their arguments already passed validation.
//!
//! Store construction stays cache-free (`Store::new`), as the bridge
//! bodies had it; gate order and error paths are verbatim ports.

use serde::{Deserialize, Serialize};

use foundation::validate_not_empty;
use kasirmu_core::db::Store;
use kasirmu_core::db::purchase_orders::{CreatePoLineInput, ReceivePoLineInput};
use kasirmu_core::{PurchaseOrderLine, PurchaseOrderWithLines, Supplier};
use rusqlite::Connection;

use crate::error::PurchasingError;

// ── Supplier DTO ────────────────────────────────────────────────────

#[derive(Debug, Serialize, specta::Type)]
/// Supplierdto.
pub struct SupplierDto {
    /// Unique identifier.
    pub id: String,
    /// Code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Contact Person.
    pub contact_person: String,
    /// Phone number.
    pub phone: String,
    /// Email address.
    pub email: String,
    /// Street address.
    pub address: String,
    /// ID of the associated tax.
    pub tax_id: String,
    /// Payment Terms.
    pub payment_terms: String,
    /// Notes.
    pub notes: String,
    /// Current status.
    pub status: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl From<Supplier> for SupplierDto {
    fn from(s: Supplier) -> Self {
        Self {
            id: s.id,
            code: s.code,
            name: s.name,
            contact_person: s.contact_person,
            phone: s.phone,
            email: s.email,
            address: s.address,
            tax_id: s.tax_id,
            payment_terms: s.payment_terms,
            notes: s.notes,
            status: s.status,
            created_at: s.created_at,
            updated_at: s.updated_at,
        }
    }
}

// ── Purchase Order DTOs ─────────────────────────────────────────────

#[derive(Debug, Serialize, specta::Type)]
/// Purchaseorderlinedto.
pub struct PurchaseOrderLineDto {
    /// Unique identifier.
    pub id: String,
    /// ID of the associated po.
    pub po_id: String,
    /// Stock-keeping unit identifier.
    pub sku: String,
    /// Product Name.
    pub product_name: String,
    /// Quantity.
    pub qty: i64,
    /// Unit Cost Minor.
    pub unit_cost_minor: i64,
    /// Total amount in minor currency units.
    pub line_total_minor: i64,
    /// Units received in good condition (written by both receive paths).
    pub received_qty: i64,
    /// Units that arrived damaged (recorded, never added to stock).
    pub damaged_qty: i64,
}

#[derive(Debug, Serialize, specta::Type)]
/// Purchaseorderdto.
pub struct PurchaseOrderDto {
    /// Unique identifier.
    pub id: String,
    /// Po Number.
    pub po_number: String,
    /// ID of the associated supplier.
    pub supplier_id: String,
    /// Current status.
    pub status: String,
    /// Order Date.
    pub order_date: String,
    /// Expected Date.
    pub expected_date: String,
    /// Received Date.
    pub received_date: Option<String>,
    /// Total amount in minor currency units.
    pub subtotal_minor: i64,
    /// Tax Minor.
    pub tax_minor: i64,
    /// Total amount in minor currency units.
    pub total_minor: i64,
    /// Notes.
    pub notes: String,
    /// Created By.
    pub created_by: Option<String>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
    /// Lines.
    pub lines: Vec<PurchaseOrderLineDto>,
    /// Supplier Name.
    pub supplier_name: Option<String>,
}

impl From<PurchaseOrderLine> for PurchaseOrderLineDto {
    fn from(l: PurchaseOrderLine) -> Self {
        Self {
            id: l.id,
            po_id: l.po_id,
            sku: l.sku,
            product_name: l.product_name,
            qty: l.qty,
            unit_cost_minor: l.unit_cost_minor,
            line_total_minor: l.line_total_minor,
            received_qty: l.received_qty,
            damaged_qty: l.damaged_qty,
        }
    }
}

impl From<PurchaseOrderWithLines> for PurchaseOrderDto {
    fn from(po: PurchaseOrderWithLines) -> Self {
        Self {
            id: po.order.id,
            po_number: po.order.po_number,
            supplier_id: po.order.supplier_id,
            status: po.order.status,
            order_date: po.order.order_date,
            expected_date: po.order.expected_date,
            received_date: po.order.received_date,
            subtotal_minor: po.order.subtotal_minor,
            tax_minor: po.order.tax_minor,
            total_minor: po.order.total_minor,
            notes: po.order.notes,
            created_by: po.order.created_by,
            created_at: po.order.created_at,
            updated_at: po.order.updated_at,
            lines: po
                .lines
                .into_iter()
                .map(PurchaseOrderLineDto::from)
                .collect(),
            supplier_name: po.supplier_name,
        }
    }
}

// ── Input DTOs ──────────────────────────────────────────────────────

#[derive(Debug, Deserialize, specta::Type)]
/// Createsupplierargs.
pub struct CreateSupplierArgs {
    /// Code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Contact Person.
    pub contact_person: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Email address.
    pub email: Option<String>,
    /// Street address.
    pub address: Option<String>,
    /// ID of the associated tax.
    pub tax_id: Option<String>,
    /// Payment Terms.
    pub payment_terms: Option<String>,
    /// Notes.
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
/// Updatesupplierargs.
pub struct UpdateSupplierArgs {
    /// Unique identifier.
    pub id: String,
    /// Code.
    pub code: String,
    /// Display name.
    pub name: String,
    /// Contact Person.
    pub contact_person: Option<String>,
    /// Phone number.
    pub phone: Option<String>,
    /// Email address.
    pub email: Option<String>,
    /// Street address.
    pub address: Option<String>,
    /// ID of the associated tax.
    pub tax_id: Option<String>,
    /// Payment Terms.
    pub payment_terms: Option<String>,
    /// Notes.
    pub notes: Option<String>,
    /// Current status.
    pub status: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
/// Polineinput.
pub struct PoLineInput {
    /// Stock-keeping unit identifier.
    pub sku: String,
    /// Product Name.
    pub product_name: String,
    /// Quantity.
    pub qty: i64,
    /// Unit Cost Minor.
    pub unit_cost_minor: i64,
}

#[derive(Debug, Deserialize, specta::Type)]
/// Createpurchaseorderargs.
pub struct CreatePurchaseOrderArgs {
    /// Po Number.
    pub po_number: String,
    /// ID of the associated supplier.
    pub supplier_id: String,
    /// Expected Date.
    pub expected_date: Option<String>,
    /// Notes.
    pub notes: Option<String>,
    /// Location the receipt lands at; omit for the canonical default (PO-RECEIVE-
    /// IGNORES-LOCATION-01). Must exist in `inventory_locations`.
    #[serde(default)]
    pub location_id: Option<String>,
    /// Lines.
    pub lines: Vec<PoLineInput>,
}

#[derive(Debug, Deserialize, specta::Type)]
/// Updatepostatusargs.
pub struct UpdatePoStatusArgs {
    /// Unique identifier.
    pub id: String,
    /// Current status.
    pub status: String,
}

/// Input for receiving one PO line with damage accounting (IPC DTO).
#[derive(Debug, Deserialize, specta::Type)]
pub struct ReceivePoLineDto {
    /// PO line identifier.
    pub line_id: String,
    /// Quantity physically received for this line.
    pub received_qty: i64,
    /// Quantity received but damaged for this line.
    pub damaged_qty: i64,
}

/// Resolve the status an update should write when the caller may have omitted
/// it (MSL-41).
///
/// An absent `status` means "leave it as it is", NOT "set active". The two
/// callers used to pass a literal `"active"`, and the Suppliers screen never
/// sends the field at all — its edit payload omits it — so every supplier edit
/// silently re-activated an inactive supplier. The row the user had open said
/// `inactive`; saving a corrected phone number flipped it back.
///
/// A caller that cannot supply the existing value (the unscoped variant reads
/// it from the same row it is about to update) still ends up preserving it,
/// because the store reads the current row for its own default when the
/// argument is empty — this helper makes that intent explicit at the boundary
/// rather than relying on the store to notice.
pub fn status_for_update(requested: Option<&str>, existing: &str) -> String {
    // An explicit value wins (trimmed); blank is the same as absent.
    foundation::identity::trimmed_identity_ref(requested)
        .unwrap_or(existing)
        .to_owned()
}

/// Map IPC PO lines to store inputs, trimming the SKU.
///
/// The store validates the trimmed SKU against the catalog but persists
/// what it is handed, and receiving resolves the persisted SKU exactly:
/// a padded SKU (" SKU-1 ") used to create an order that could never be
/// received. Trimming here, at the boundary both create doors share,
/// keeps the stored line identical to the catalog entry it validated
/// against.
fn create_po_line_inputs(lines: &[PoLineInput]) -> Vec<CreatePoLineInput> {
    lines
        .iter()
        .map(|l| CreatePoLineInput {
            sku: l.sku.trim().to_owned(),
            product_name: l.product_name.clone(),
            qty: l.qty,
            unit_cost_minor: l.unit_cost_minor,
        })
        .collect()
}

// ── Field validators (run by the doors, before any gate) ────────────

/// Validate the supplier name/code pair the create and update doors
/// require, in the doors' original order (name first, then code).
///
/// # Errors
///
/// Returns [`PurchasingError::Invalid`] with the exact message the
/// bridge raised for a blank name or code.
pub fn validate_supplier_args(name: &str, code: &str) -> Result<(), PurchasingError> {
    validate_not_empty("name", name).map_err(|e| PurchasingError::Invalid(e.to_string()))?;
    validate_not_empty("code", code).map_err(|e| PurchasingError::Invalid(e.to_string()))
}

/// Validate the purchase-order number the create doors require.
///
/// # Errors
///
/// Returns [`PurchasingError::Invalid`] with the exact message the
/// bridge raised for a blank po_number.
pub fn validate_create_purchase_order_args(
    args: &CreatePurchaseOrderArgs,
) -> Result<(), PurchasingError> {
    validate_not_empty("po_number", &args.po_number)
        .map_err(|e| PurchasingError::Invalid(e.to_string()))
}

// ── Pure bodies ─────────────────────────────────────────────────────

/// List suppliers over a locked connection.
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] when the supplier query fails.
pub fn run_list_suppliers(conn: &Connection) -> Result<Vec<SupplierDto>, PurchasingError> {
    let suppliers = Store::new(conn).list_suppliers()?;
    Ok(suppliers.into_iter().map(SupplierDto::from).collect())
}

/// Get one supplier over a locked connection.
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] when the supplier query fails.
pub fn run_get_supplier(
    conn: &Connection,
    id: &str,
) -> Result<Option<SupplierDto>, PurchasingError> {
    let supplier = Store::new(conn).get_supplier(id)?;
    Ok(supplier.map(SupplierDto::from))
}

/// Create a supplier over a locked connection. The caller must have
/// run [`validate_supplier_args`] first (the doors do, before gating).
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] on validation or DB failures.
pub fn run_create_supplier(
    conn: &Connection,
    args: &CreateSupplierArgs,
) -> Result<SupplierDto, PurchasingError> {
    let supplier = Store::new(conn).create_supplier(
        args.code.trim(),
        args.name.trim(),
        args.contact_person.as_deref().unwrap_or_default(),
        args.phone.as_deref().unwrap_or_default(),
        args.email.as_deref().unwrap_or_default(),
        args.address.as_deref().unwrap_or_default(),
        args.tax_id.as_deref().unwrap_or_default(),
        args.payment_terms.as_deref().unwrap_or_default(),
        args.notes.as_deref().unwrap_or_default(),
    )?;
    Ok(SupplierDto::from(supplier))
}

/// Update a supplier over a locked connection. The caller must have
/// run [`validate_supplier_args`] first (the doors do, before gating).
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] on validation or DB failures.
pub fn run_update_supplier(
    conn: &Connection,
    args: &UpdateSupplierArgs,
) -> Result<SupplierDto, PurchasingError> {
    let store = Store::new(conn);
    // MSL-41: an omitted status PRESERVES the row (see `status_for_update`).
    let existing = store.get_supplier(&args.id)?;
    let status = status_for_update(
        args.status.as_deref(),
        existing.as_ref().map_or("active", |s| s.status.as_str()),
    );
    let supplier = store.update_supplier(
        &args.id,
        args.code.trim(),
        args.name.trim(),
        args.contact_person.as_deref().unwrap_or_default(),
        args.phone.as_deref().unwrap_or_default(),
        args.email.as_deref().unwrap_or_default(),
        args.address.as_deref().unwrap_or_default(),
        args.tax_id.as_deref().unwrap_or_default(),
        args.payment_terms.as_deref().unwrap_or_default(),
        args.notes.as_deref().unwrap_or_default(),
        &status,
    )?;
    Ok(SupplierDto::from(supplier))
}

/// List purchase orders over a locked connection.
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] when the purchase-order query fails.
pub fn run_list_purchase_orders(
    conn: &Connection,
) -> Result<Vec<PurchaseOrderDto>, PurchasingError> {
    let pos = Store::new(conn).list_purchase_orders()?;
    Ok(pos.into_iter().map(PurchaseOrderDto::from).collect())
}

/// Get one purchase order over a locked connection.
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] when the purchase-order query fails.
pub fn run_get_purchase_order(
    conn: &Connection,
    id: &str,
) -> Result<Option<PurchaseOrderDto>, PurchasingError> {
    let po = Store::new(conn).get_purchase_order(id)?;
    Ok(po.map(PurchaseOrderDto::from))
}

/// Create a purchase order over a locked connection. The caller must
/// have run [`validate_create_purchase_order_args`] first (the doors
/// do, before gating).
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] on validation or DB failures.
pub fn run_create_purchase_order(
    conn: &Connection,
    args: &CreatePurchaseOrderArgs,
) -> Result<PurchaseOrderDto, PurchasingError> {
    let lines = create_po_line_inputs(&args.lines);
    let po = Store::new(conn).create_purchase_order_at(
        args.po_number.trim(),
        &args.supplier_id,
        args.expected_date.as_deref().unwrap_or_default(),
        args.notes.as_deref().unwrap_or_default(),
        None,
        &lines,
        args.location_id.as_deref(),
    )?;
    Ok(PurchaseOrderDto::from(po))
}

/// Update a purchase order's status over a locked connection.
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] when the status transition fails.
pub fn run_update_po_status(
    conn: &Connection,
    args: &UpdatePoStatusArgs,
) -> Result<PurchaseOrderDto, PurchasingError> {
    let po = Store::new(conn).update_po_status(&args.id, &args.status)?;
    Ok(PurchaseOrderDto::from(po))
}

/// Receive a purchase order in full over a locked connection.
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] when the receipt fails.
pub fn run_receive_purchase_order(
    conn: &Connection,
    id: &str,
) -> Result<PurchaseOrderDto, PurchasingError> {
    let po = Store::new(conn).receive_purchase_order(id)?;
    Ok(PurchaseOrderDto::from(po))
}

/// Receive a purchase order with per-line received/damaged quantities
/// (warehouse Phase 2 — damage marking) over a locked connection.
///
/// # Errors
///
/// Returns [`PurchasingError::Core`] when the receipt fails.
pub fn run_receive_purchase_order_with_lines(
    conn: &Connection,
    id: &str,
    lines: &[ReceivePoLineDto],
) -> Result<PurchaseOrderDto, PurchasingError> {
    let input: Vec<ReceivePoLineInput> = lines
        .iter()
        .map(|l| ReceivePoLineInput {
            line_id: l.line_id.clone(),
            received_qty: l.received_qty,
            damaged_qty: l.damaged_qty,
        })
        .collect();
    let po = Store::new(conn).receive_purchase_order_with_lines(id, &input)?;
    Ok(PurchaseOrderDto::from(po))
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
