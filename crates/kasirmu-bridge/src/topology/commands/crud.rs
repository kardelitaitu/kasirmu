//! The workspace-CRUD phase of the atomic topology Apply.
//!
//! Extracted from `apply_topology_diff` on 2026-09-27 for two reasons:
//!
//! 1. The caller used to wrap this in a bare `{}` block purely so the
//!    non-`Send` guards (`MutexGuard`, `Store`, `Transaction`) were dropped
//!    before its `ctx.db.lock().await`. A plain `fn` makes that boundary
//!    STRUCTURAL rather than lexical: nothing here is held across an await,
//!    which is exactly what the `Send` requirement needs to see.
//! 2. It is the whole "Workspace CRUD in a single transaction" phase, and it
//!    validates, mutates and commits as one unit — a partial write is a bug,
//!    so keeping it in one function is honest about the boundary.
//!
//! Invariant: every mutation happens inside the single `tx`, and the commit is
//! the LAST statement — a `?` on any row aborts and rolls back the whole batch.

use foundation::identity::classify_identity;
use kasirmu_core::subscription::SubscriptionTier;
use kasirmu_core::workspace_type::{KDS, is_pos_type};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;
use crate::workspaces::CreateInstanceRequest;

use super::super::model::*;

/// Refuse one minted identity that does not classify verbatim.
///
/// Creations mint rows and updates/archives address them by exact id,
/// so a blank, padded or control spelling is malformed input
/// (`Invalid`), never the `PermissionDenied` an exact but unknown,
/// foreign or tier-disallowed identity earns.
fn classify_workspace_identity(field: &str, value: &str) -> Result<(), BridgeError> {
    classify_identity(value).map_err(|_| {
        BridgeError::Invalid(format!(
            "workspace {field} must not be empty or contain whitespace/control characters"
        ))
    })
}

/// Apply the workspace creations/updates/archives of a topology diff in ONE
/// store-DB transaction.
///
/// Returns `Ok(())` once committed; any validation failure or row error returns
/// early and rolls the whole batch back. The caller logs the phase boundary.
pub(super) fn apply_workspace_crud(
    ctx: &BridgeCtx<'_>,
    effective_store_id: &str,
    effective_tier: SubscriptionTier,
    workspace_creations: &[CreateInstanceRequest],
    workspace_updates: &[UpdateInstanceRequest],
    workspace_archives: &[String],
) -> Result<(), BridgeError> {
    let conn = ctx
            .db_manager
            .open_store(effective_store_id)
            .map_err(|e| {
                // M5 / ruling R3: cause is logged, not returned (path-free error).
                tracing::error!(store = %effective_store_id, error = %e, "topology Apply: opening store db failed for workspace CRUD");
                BridgeError::Internal(format!("opening store db for store '{effective_store_id}'"))
            })?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = ctx.store(&db);

    // Malformed identities refuse before any permission, quota or
    // mutation gate, so the whole batch is a no-write: a padded id
    // must not read as an unknown workspace, a padded store/type as a
    // foreign store or tier refusal, or a padded purpose as a second
    // purpose beside the real one. Exact identities fall through to
    // the PermissionDenied gates below unchanged.
    for creation in workspace_creations {
        classify_workspace_identity("id", &creation.id)?;
        classify_workspace_identity("type_key", &creation.type_key)?;
        classify_workspace_identity("store_id", &creation.store_id)?;
        classify_workspace_identity(
            "purpose_key",
            creation.purpose_key.as_deref().unwrap_or("general"),
        )?;
        // Display name: operator padding trims (interior spaces are
        // part of the name), but a blank or control-carrying name is
        // garbled material, not a label. The trimmed name is what the
        // INSERT below persists.
        let name = creation.name.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            return Err(BridgeError::Invalid(
                "workspace name must not be blank or contain control characters".into(),
            ));
        }
    }
    for update in workspace_updates {
        classify_workspace_identity("id", &update.id)?;
        if let Some(purpose_key) = update.purpose_key.as_deref() {
            classify_workspace_identity("purpose_key", purpose_key)?;
        }
    }
    for archive_id in workspace_archives {
        classify_workspace_identity("id", archive_id)?;
    }

    // Preserve the same subscription and entitlement boundary as the
    // standalone workspace-create command. The topology diff must not
    // become an entitlement bypass just because it batches mutations.
    for creation in workspace_creations {
        if creation.store_id != effective_store_id {
            tracing::warn!(
                workspace_id = %creation.id,
                creation_store = %creation.store_id,
                effective_store = %effective_store_id,
                "topology Apply: workspace targets a different store"
            );
            return Err(BridgeError::PermissionDenied(format!(
                "workspace '{}' store_id '{}' does not match topology branch store '{}'",
                creation.id, creation.store_id, effective_store_id
            )));
        }
        if !effective_tier.allows_workspace_type(&creation.type_key) {
            return Err(BridgeError::PermissionDenied(format!(
                "subscription tier does not allow workspace type {}",
                creation.type_key
            )));
        }
    }
    for update in workspace_updates {
        let owner: String = store
                .conn()
                .query_row(
                    "SELECT location_id FROM workspace_instances WHERE id = ?1",
                    rusqlite::params![update.id],
                    |row| row.get(0),
                )
                .map_err(|_| {
                    tracing::warn!(workspace_id = %update.id, "topology Apply: workspace not found in store DB");
                    BridgeError::PermissionDenied(format!(
                        "workspace '{}' not found in store '{}' — it may have been created in a different store",
                        update.id, effective_store_id
                    ))
                })?;
        if owner != effective_store_id {
            tracing::warn!(
                workspace_id = %update.id,
                workspace_store = %owner,
                effective_store = %effective_store_id,
                "topology Apply: workspace ownership mismatch"
            );
            return Err(BridgeError::PermissionDenied(format!(
                "workspace '{}' is in store '{}' but topology targets store '{}'",
                update.id, owner, effective_store_id
            )));
        }
    }
    for archive_id in workspace_archives {
        let owner: String = store
                .conn()
                .query_row(
                    "SELECT location_id FROM workspace_instances WHERE id = ?1",
                    rusqlite::params![archive_id],
                    |row| row.get(0),
                )
                .map_err(|_| {
                    tracing::warn!(workspace_id = %archive_id, "topology Apply: archive target not found in store DB");
                    BridgeError::PermissionDenied(format!(
                        "workspace '{archive_id}' not found in store '{effective_store_id}' for archive"
                    ))
                })?;
        if owner != effective_store_id {
            tracing::warn!(
                workspace_id = %archive_id,
                workspace_store = %owner,
                effective_store = %effective_store_id,
                "topology Apply: archive target ownership mismatch"
            );
            return Err(BridgeError::PermissionDenied(format!(
                "workspace '{archive_id}' is in store '{owner}' but topology targets store '{effective_store_id}' for archive"
            )));
        }
    }
    // Quota check: only enforce when new workspaces are actually being
    // created. Topology edits (0 creates, 0 archives) should not be
    // blocked by the quota — the user is reorganizing existing workspaces,
    // not adding new ones. This prevents a tier downgrade from locking
    // the user out of editing their existing topology.
    let new_pos = workspace_creations
        .iter()
        .filter(|c| is_pos_type(&c.type_key))
        .count() as i64;
    if new_pos > 0
        && let Some(limit) = effective_tier.max_pos_instances()
    {
        // Only POS registers (store-pos/restaurant-pos) consume the
        // register budget — kds/warehouse/inventory/admin instances must
        // not block legitimate register creation.
        let current = store.count_active_pos_instances(effective_store_id)?;
        let archived_ids: std::collections::HashSet<&str> =
            workspace_archives.iter().map(String::as_str).collect();
        let archived_active_pos = archived_ids
            .iter()
            .filter(|id| {
                store
                    .conn()
                    .query_row(
                        "SELECT status NOT IN ('archived', 'quota_suspended') \
                                AND type_key IN ('store-pos', 'restaurant-pos') \
                         FROM workspace_instances WHERE id = ?1",
                        rusqlite::params![id],
                        |row| crate::ctx::exact_bool_row("archived_active_pos", row, 0),
                    )
                    .unwrap_or(false)
            })
            .count() as i64;
        let projected = current - archived_active_pos + new_pos;
        if projected > limit {
            return Err(BridgeError::PermissionDenied(format!(
                "workspace instance quota exceeded: limit {limit}, current {current}, archived {archived_active_pos}, requested {new_pos}, projected {projected}"
            )));
        }
    }

    let new_kds = workspace_creations
        .iter()
        .filter(|c| c.type_key == KDS)
        .count() as i64;
    if new_kds > 0
        && let Some(limit) = effective_tier.max_kds_screens()
    {
        let current_kds = store.count_active_kds_instances(effective_store_id)?;
        let archived_ids: std::collections::HashSet<&str> =
            workspace_archives.iter().map(String::as_str).collect();
        let archived_active_kds = archived_ids
            .iter()
            .filter(|id| {
                store
                    .conn()
                    .query_row(
                        "SELECT status NOT IN ('archived', 'quota_suspended') \
                                AND type_key = 'kds' \
                         FROM workspace_instances WHERE id = ?1",
                        rusqlite::params![id],
                        |row| crate::ctx::exact_bool_row("archived_active_kds", row, 0),
                    )
                    .unwrap_or(false)
            })
            .count() as i64;
        let projected_kds = current_kds - archived_active_kds + new_kds;
        if projected_kds > limit {
            return Err(BridgeError::PermissionDenied(format!(
                "KDS screen quota exceeded: limit {limit}, current {current_kds}, archived {archived_active_kds}, requested {new_kds}, projected {projected_kds}"
            )));
        }
    }

    // Inside this transaction, all create / update / archive SQL runs
    // *directly* on `tx`. We deliberately do NOT delegate to
    // `Store::create_workspace_instance` here: that method opens its
    // own transaction via `unchecked_transaction`, which issues a raw
    // `BEGIN` that SQLite rejects ("cannot start a transaction within
    // a transaction") when an outer transaction is already open. See
    // `create_workspace_instance_cannot_nest_in_open_transaction` in
    // kasirmu-core. Running the INSERT/UPDATE SQL directly preserves the
    // single-transaction atomicity: if any step fails, the whole
    // batch rolls back.
    let tx = db
        .unchecked_transaction()
        .map_err(|e| BridgeError::Internal(format!("begin transaction: {e}")))?;

    // 1. Create new workspace instances (direct SQL — no nested tx).
    for creation in workspace_creations {
        // Mirrors Store::create_workspace_instance's existence check
        // + INSERT, minus the nested transaction.
        let exists: bool = tx
            .query_row(
                "SELECT COUNT(*) > 0 FROM workspace_instances WHERE id = ?1",
                rusqlite::params![creation.id],
                |row| crate::ctx::exact_bool_row("workspace_instance_exists", row, 0),
            )
            .unwrap_or(false);
        if exists {
            return Err(BridgeError::Internal(format!(
                "workspace instance already exists: {}",
                creation.id
            )));
        }
        tx.execute(
                "INSERT INTO workspace_instances \
                 (id, type_key, location_id, name, description, colour, purpose_key, status, last_accessed_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'active', \
                         strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                rusqlite::params![
                    creation.id,
                    creation.type_key,
                    creation.store_id,
                    creation.name.trim(),
                    creation.description.as_deref().unwrap_or(""),
                    creation.colour.as_deref(),
                    creation.purpose_key.as_deref().unwrap_or("general"),
                ],
            )
            .map_err(|e| BridgeError::Internal(format!("create instance {}: {e}", creation.id)))?;
    }

    // 2. Update existing workspace instances (rename only).
    //
    // `update_workspace_instance` uses `self.conn.execute` directly
    // (no nested transaction), so it composes safely inside this tx.
    let tx_store = ctx.store(&tx);
    for update in workspace_updates {
        tx_store.update_workspace_instance(&update.id, &update.name, None, None)?;
        if let Some(purpose_key) = update.purpose_key.as_deref() {
            tx.execute(
                    "UPDATE workspace_instances SET purpose_key = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1",
                    rusqlite::params![update.id, purpose_key],
                )?;
        }
    }

    // 3. Archive workspace instances removed from the canvas.
    //
    // `archive_instance` also uses `self.conn.execute` directly, so
    // it is safe to call within this transaction. A 0-rows-affected
    // archive surfaces as NotFound, which aborts (and rolls back)
    // the whole batch.
    for archive_id in workspace_archives {
        tx_store.archive_instance(archive_id)?;
    }

    tx.commit()
        .map_err(|e| BridgeError::Internal(format!("commit transaction: {e}")))?;
    // db, store, tx, tx_store all drop here when the block ends.

    Ok(())
}

#[cfg(test)]
#[path = "crud_tests.rs"]
mod tests;
