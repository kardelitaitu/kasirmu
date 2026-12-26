//! Fiscal command bodies (Wave A / S6) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/fiscal.rs`.
//!
//! Key functions: [`run_upsert`](crate::fiscal::run_upsert) (the pure `&Connection` body of the upsert)
//! and the five session-scoped operations
//! [`get_document_number_sequence_scoped`](crate::fiscal::get_document_number_sequence_scoped),
//! [`upsert_document_number_sequence_scoped`](crate::fiscal::upsert_document_number_sequence_scoped),
//! [`list_document_number_sequences_scoped`](crate::fiscal::list_document_number_sequences_scoped),
//! [`list_document_number_sequences_for_entity_scoped`](crate::fiscal::list_document_number_sequences_for_entity_scoped) and
//! [`list_fiscal_schemes_scoped`](crate::fiscal::list_fiscal_schemes_scoped), each consuming a [`BridgeCtx`](crate::ctx::BridgeCtx).
//!
//! Gate order and store construction (`Store::new`, cache-free — as the shell
//! used) are verbatim ports of the command bodies: resolve the session,
//! authorize `settings:read` / `settings:edit` against the GLOBAL identity DB
//! (ADR #4/#7), then open the store connection and act. The upsert
//! additionally runs the ADR #47 legal-entity resource gate: a
//! location-scoped `settings:edit` holder must not reconfigure a
//! statutory series belonging to an entity outside their assignment.
//!
//! Time: the bridge owns the clock — [`run_upsert`](crate::fiscal::run_upsert) computes the core
//! upsert's RFC-3339 millisecond stamp internally (`chrono::Utc::now()`
//! formatted with `SecondsFormat::Millis`), byte-identical to the expression
//! the command body used.

use serde::Deserialize;

use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::ScopeType;
use kasirmu_core::db::fiscal::{DocumentNumberSequence, FiscalScheme, ResetPeriod};
use kasirmu_core::permissions;
use rusqlite::Connection;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Arguments for upserting one statutory number series.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpsertDocumentNumberSequenceArgs {
    /// The owning legal entity.
    pub legal_entity_id: String,
    /// The document kind this series numbers (e.g. `receipt`, `invoice`).
    pub document_kind: String,
    /// Statutory prefix, emitted verbatim before the number.
    pub prefix: String,
    /// Reset policy: `never` | `daily` | `monthly` | `yearly` (the core
    /// parser validates the keyword).
    pub reset_period: String,
    /// Zero-pad width for the issued ordinal (0 = no padding, negative
    /// refused by the core).
    pub padding: i64,
}

/// Business logic of the fiscal upsert over a locked store connection.
///
/// The write is keyed on the (legal entity, document kind) UNIQUE pair, so
/// one call covers both create and reconfiguration; the counter is NEVER
/// reset by a reconfiguration (a statutory series must not gap). The
/// RFC-3339 millisecond stamp is computed here — see the module note on
/// time.
///
/// # Errors
///
/// Returns [`BridgeError::Core`] for an unparseable `reset_period` (core
/// `Validation`), a negative padding, or any DB failure.
pub fn run_upsert(
    conn: &Connection,
    args: &UpsertDocumentNumberSequenceArgs,
) -> Result<(), BridgeError> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let store = Store::new(conn);
    let reset_period = ResetPeriod::parse(&args.reset_period)?;
    store.upsert_document_number_sequence(
        &args.legal_entity_id,
        &args.document_kind,
        &args.prefix,
        reset_period,
        args.padding,
        &now,
    )?;
    Ok(())
}

/// Read the statutory number series for one legal entity and document kind,
/// in the store resolved from a session token. ADR #7.
///
/// `settings:read` on the backend. `None` = the entity/kind pair is not
/// configured, which is the honest "no statutory numbering" answer, not an
/// error.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:read`,
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn get_document_number_sequence_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    legal_entity_id: &str,
    document_kind: &str,
) -> Result<Option<DocumentNumberSequence>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    Ok(store.document_number_sequence(legal_entity_id, document_kind)?)
}

/// Create or update the statutory number series for one legal entity and
/// document kind, in the store resolved from a session token. ADR #7.
///
/// `settings:edit` on the backend, then [`run_upsert`] over the resolved
/// store connection — the same gate order the command body used.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (validation / DB).
pub async fn upsert_document_number_sequence_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &UpsertDocumentNumberSequenceArgs,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    ctx.require_permission_for_session_resource(
        &session,
        permissions::SETTINGS_EDIT,
        ScopeType::LegalEntity,
        &args.legal_entity_id,
    )
    .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    run_upsert(&db, args)
}

/// List every statutory number series configured for the tenant, ordered by
/// (legal entity, document kind), in the store resolved from a session
/// token. ADR #7. W5-C: the management overview's read surface.
///
/// `current_value` is the LIVE counter — it never resets on
/// reconfiguration, so what this reports is what the next statutory number
/// continues from.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (DB).
pub async fn list_document_number_sequences_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<DocumentNumberSequence>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    Ok(store.list_document_number_sequences()?)
}

/// The configured series for ONE legal entity (the overview's per-entity
/// drill-down), in the store resolved from a session token. ADR #7.
///
/// `settings:read` on the backend; ordered by document kind.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (DB).
pub async fn list_document_number_sequences_for_entity_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    legal_entity_id: &str,
) -> Result<Vec<DocumentNumberSequence>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    Ok(store.document_number_sequences_for_entity(legal_entity_id)?)
}

/// List the tenant's fiscal schemes — the entity-level statutory
/// configuration anchor the number series hang off — ordered by
/// (legal entity, scheme code). ADR #7. W5-C.
///
/// `settings:read` on the backend. INACTIVE schemes are included: the
/// overview shows the full configuration surface; consumers filter by
/// `is_active` per their own contract.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`]
/// or [`BridgeError::Core`] (DB).
pub async fn list_fiscal_schemes_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<FiscalScheme>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    Ok(store.list_fiscal_schemes()?)
}

/// Issue a formal statutory Tax Invoice for a sale in the store resolved from a session token.
///
/// ADR #7. Claims the next sequential number from the legal entity's `invoice`
/// document number sequence (`document_kind = 'invoice'`) and stamps it onto
/// `sales.statutory_number`.
///
/// Gated by `permissions::SALES_PROCESS`.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`], [`BridgeError::PermissionDenied`],
/// or [`BridgeError::Core`] if the sale is not found, voided, or no invoice sequence
/// is configured for the legal entity.
pub async fn issue_tax_invoice_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    sale_id: &str,
) -> Result<String, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_PROCESS)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let primary_location =
        kasirmu_core::location_resolver::resolve_primary_location(&db, &session.instance_id, None)?;

    let invoice_number =
        store.issue_tax_invoice_for_sale(sale_id, primary_location.as_str(), &now)?;
    Ok(invoice_number)
}

/// Read the statutory document number stamped on a sale in the store resolved from a session token.
///
/// Gated by `permissions::SALES_VIEW`.
pub async fn get_sale_statutory_number_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    sale_id: &str,
) -> Result<Option<String>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_VIEW)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    Ok(store.sale_statutory_number(sale_id)?)
}

#[cfg(test)]
#[path = "fiscal_tests.rs"]
mod tests;
