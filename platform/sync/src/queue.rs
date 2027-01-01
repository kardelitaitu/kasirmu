//! Sync Queue — local change log for offline-first replication.
/*
last audited 26-09-06 by DSH (offline-sync spec verification pass; prior slice-B deep read by RSA-Agent 25-07-26)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: exemplary — apply_remote_atomic_full runs quarantine gate, receipt-exists check, domain mutation, and receipt insert in ONE transaction (crash-safe replay protection); failure path drops the tx then records the failure — with retry budget 1 for a permanent failure (CoreError::is_permanent: Validation/NotFound/Conflict, quarantined on the FIRST failure) and 3 for a transient one; CRDT delta merge arms for stock payloads; SYNC-10 settings with non-fatal delta write (savepoint-safe inside caller tx); finalize_sale idempotent pending-to-completed only; unsupported actions fail closed; apply_push_conflict is the single SYNC-02 shared resolver entry; apply_remote is the deprecated non-atomic legacy mirror. CORRECTED TWICE — the earlier "pull items are not validated" concern was WRONG for sku/name/price/currency: the product.created arm's unwrap_or("")/unwrap_or(-1) defaults are caught at the storage boundary, since create_product_if_absent_in_tx rejects blank/oversize sku+name and negative price_minor/initial_stock, and returns CoreError::Conflict on a same-sku-different-data replay (a remote update that disagrees is NOT silently overwritten — it fails and dead-letters visibly). BUT the same claim was FALSE for product_type (MSL-81): the producer's ProductCreated event cannot carry a type at all, so the arm's unwrap_or("retail") invented a LEGAL value that the validation layer cannot distinguish from data, and the store then compared it — dead-lettering a byte-identical replay of any non-retail product as a spurious Conflict. Fixed by passing absence through as absence (create_product_if_absent_with_tx takes Option<&str>; None is not compared). LESSON: a default that is a PLAUSIBLE value is more dangerous than one that is invalid, because the validation designed to catch the invalid ones cannot see it. Every other pull arm parses a typed serde struct (missing required fields fail deserialization) or a validating store fn, so the whole pull path is fail-closed and conflict-visible without a separate payload-validation layer.
next: none | perf: prepared upserts
DONE 2026-10-04: the former next item — 'malformed/conflicting pull items burn the
retry-3 budget before dead-lettering; consider classifying apply-time
Validation/Conflict errors as non-retryable to fail fast' — is closed.
CoreError::is_permanent (Validation/NotFound/Conflict) now records max_attempts=1
at the failure site, so a permanent poison item is quarantined on its FIRST
failure instead of holding the pull anchor for two more cycles; a transient
failure (Db/Platform/Internal/MoneyOverflow/stock contention, plus
permission/subscription/licence conditions) keeps the three-attempt budget.
*/
//!
//! Wraps the `kasirmu_core` offline queue Store methods into a clean interface
//! with additional tracking for conflict resolution and last-sync timing.
//!
//! Settings items are the one action type that is NOT applied verbatim: both
//! dispatchers (`apply_remote_in_tx` and the legacy `apply_remote`) write through
//! `Settings::set_with_policy(..., IngestPolicy::RemoteSync)`, the sealed policy
//! owned by platform-core and delegated by the `kasirmu_core::Settings` facade, so a
//! remote item cannot plant a credential
//! (`local_api.secret`, `license.api_key`, the gateway keys) or a device-bound
//! identity (`machine_id`, `sync_terminal_id`) on this install. Nothing in
//! `transport` or `sync_api` signs or MACs an item, so the sender is not an
//! authority. A refusal warns and continues — it never aborts the batch and
//! never logs the value.

use foundation::identity::{
    IdentityFault, classify_identity, trimmed_identity, trimmed_identity_strict_control,
};
use kasirmu_core::db::Store;
use kasirmu_core::db::offline::SyncStatusSummary;
use kasirmu_core::db::offline::{validate_offline_enqueue, validate_offline_tenant_id};
use kasirmu_core::error::CoreError;
use kasirmu_core::offline::{OfflineQueueItem, SYNC_ENVELOPE_VERSION};
use kasirmu_core::settings::IngestPolicy;
// `queue_tests.rs` reaches the `admits()` trait through `use super::*` to pin the
// remote-ingest gate directly; the library build gets it via `queue::appliers`,
// so an unconditional import here would be unused.
#[cfg(test)]
use kasirmu_core::offline::OfflineQueueStatus;
#[cfg(test)]
use kasirmu_core::settings::IngestPolicyKind;
use kasirmu_core::settings::Settings;
use serde_json::Value;
use std::borrow::Cow;
pub mod appliers;
// Action-family siblings of `appliers` (split 2026-12-25, per-file size
// budget): private modules, re-exported through `appliers` so the dispatcher's
// import surface is unchanged and every item keeps `pub(super)` visibility.
mod appliers_envelope;
mod appliers_payloads;
mod appliers_refund;
mod appliers_sale;
mod appliers_stock;
mod appliers_validation;
// Legacy non-atomic `apply_remote` mirror (split 2026-12-25, per-file
// size budget): an `impl SyncQueue` sibling, so the public surface and
// the parent helpers it shares keep their exact visibility.
mod legacy_apply;
pub use appliers::{ApplyOutcome, ResolvedItem};
use appliers_validation::refuse_empty_identity;
// The appliers are private to the sync::queue MODULE: the dispatcher here calls
// the ones it needs, and nothing outside needs the payload types.
use appliers::{
    FinalizeSalePayload, PaymentPayload, RefundPayload, SalePayload, SettingsUpdatePayload,
    StockAdjustmentPayload, StockMovementPayload, VoidSalePayload, apply_finalize_sale_in_tx,
    apply_refund_with_sale_in_tx, apply_sale_line_deduction_in_tx,
    apply_stock_adjustment_delta_in_tx, apply_void_sale_in_tx, credit_refund_effect_without_sale,
    envelope_deltas, insert_payment_in_tx, payment_already_applied, record_refund_effect,
    refund_already_applied, refund_effect_already_applied, refuse_conflicting_complete_sale_lines,
    refuse_conflicting_redelivery, refuse_divergent_location_profile,
    refuse_empty_complete_sale_identity, refuse_empty_payment_identity,
    refuse_empty_refund_identity, refuse_empty_sale_id, refuse_empty_settings_key,
    refuse_empty_stock_movement_identity, refuse_far_future_created_at,
    refuse_implausible_created_at, refuse_implausible_refund_created_at,
    refuse_mismatched_complete_sale_currency, refuse_stock_movement_delta_overflow,
    refuse_unparseable_payment_currency, remote_effect_key, remote_sync_admits,
    sale_completed_here_in_tx, stock_movement_already_applied, validated_settings_value,
};
use appliers_payloads::{LocationDeletedPayload, LocationPayload};

/// Whether an envelope `created_at` may name the durable pull
/// anchor. The anchor is the resume point every later pull filters
/// on, so a stamp no producer clock could have minted — garbage
/// sorting after every real stamp, or a far-future year — must
/// never become it: the next pull would ask for rows after the
/// poison stamp and every real mutation would fall behind the
/// anchor and never be fetched. Same verdict the payload arms
/// quarantine on (`refuse_implausible_created_at`), reused as a
/// filter so the page still applies/quarantines per arm while the
/// anchor advances only over plausible rows; the poison row
/// re-serves and the receipt ledger absorbs the replay.
pub(crate) fn anchorable_created_at(created_at: &str) -> bool {
    refuse_implausible_created_at(created_at).is_ok()
}

/// The canonical spelling an anchor stamp is stored and compared in:
/// UTC, millisecond precision, `Z` — the shape producers mint.
///
/// The plausibility gate accepts every RFC 3339 offset and the
/// legacy SQLite naive shape, so an anchorable stamp is not
/// necessarily a canonical one. Comparing or storing the verbatim
/// spelling made the anchor a spelling contest: a `+14:00` stamp
/// sorts after every real `Z` stamp for fourteen hours, so it won
/// the monotonic max while naming an older instant, and the stored
/// anchor then stranded the intervening rows behind the server's
/// textual `created_at >= since` filter. Canonicalising first makes
/// lexicographic order chronological again. Sub-millisecond digits
/// truncate, so the canonical anchor never names an instant after
/// the row it came from — that row simply re-serves and the receipt
/// ledger absorbs it. `None` is a stamp the gate refuses (garbage
/// or far-future), which names no anchor at all.
pub(crate) fn canonical_anchor_stamp(created_at: &str) -> Option<String> {
    normalised_stamp(created_at).ok()
}

/// The anchor a snapshot recovery may persist from the server's
/// `oldest_available` boundary.
///
/// The boundary is server-supplied text (the HTTP 410 body, or the
/// oldest retained row's stamp on the PG lane, which a broken
/// producer clock can poison), and it becomes the durable resume
/// point verbatim at every recovery site. A far-future boundary
/// strands every real row behind the anchor — the server sees a
/// fresh anchor and serves nothing, forever, with no error — and a
/// garbage boundary re-triggers anchor expiry (and a full snapshot
/// fetch) every cycle. Both are the poisoned-anchor shape
/// [`anchorable_created_at`] already refuses for page stamps; the
/// recovery door must apply the same verdict. A refused boundary
/// clears the anchor (`None`), exactly like an omitted one: the
/// next pull is a full one and the receipt ledger absorbs replay.
pub(crate) fn recovery_anchor(oldest_available: Option<&str>) -> Option<String> {
    match oldest_available {
        // Canonical, not verbatim: an offset-spelled boundary stored
        // as-is strands later rows behind the textual since filter
        // exactly as an offset page stamp does (see
        // `canonical_anchor_stamp`).
        Some(stamp) if anchorable_created_at(stamp) => canonical_anchor_stamp(stamp),
        Some(stamp) => {
            tracing::warn!(
                oldest_available = stamp,
                "sync: refusing implausible oldest_available as pull anchor; clearing anchor for full re-pull"
            );
            None
        }
        None => None,
    }
}

/// Wraps the offline queue database operations with sync-specific helpers.
pub struct SyncQueue;

impl SyncQueue {
    /// Create a new sync queue interface.
    pub fn new() -> Self {
        Self
    }

    /// List all pending (unsynced) items, oldest first.
    pub fn list_pending(&self, store: &Store<'_>) -> Result<Vec<OfflineQueueItem>, CoreError> {
        store.list_pending_offline()
    }

    /// List all items (most recent first).
    pub fn list_all(&self, store: &Store<'_>) -> Result<Vec<OfflineQueueItem>, CoreError> {
        store.list_all_offline()
    }

    /// Enqueue a new offline transaction (default tenant).
    ///
    /// The door validates before anything is queued: `action` must be
    /// a bare action name and `payload` a JSON object — the only
    /// shape every producer writes and every pull arm parses. A
    /// garbage item accepted here rides to the server, is rejected
    /// there, and lands in push-side `failed`, which has no requeue
    /// path: a terminal row for an effect that never happened,
    /// discovered only at sync time. Refusing at enqueue makes the
    /// caller's bug visible at the call site instead. The payload is
    /// stored canonicalised (object keys sorted recursively), so the
    /// stored bytes name the effect, not one serialisation of it.
    pub fn enqueue(
        &self,
        store: &Store<'_>,
        action: &str,
        payload: &str,
    ) -> Result<OfflineQueueItem, CoreError> {
        self.enqueue_for_tenant(store, action, payload, "default")
    }

    /// Enqueue a new offline transaction stamped with `tenant_id`.
    ///
    /// Same validation as [`SyncQueue::enqueue`], plus the tenant: an
    /// empty or whitespace-padded tenant refuses, because a row under
    /// tenant `""` (or `" store-a"`) is listed by no tenant push and
    /// strands silently — the plain doors stamping `default` is the
    /// only implicit tenant this queue allows.
    pub fn enqueue_for_tenant(
        &self,
        store: &Store<'_>,
        action: &str,
        payload: &str,
        tenant_id: &str,
    ) -> Result<OfflineQueueItem, CoreError> {
        let canonical = validate_offline_enqueue(action, payload)?;
        validate_offline_tenant_id(tenant_id)?;
        store.enqueue_offline_with_tenant(action, &canonical, tenant_id)
    }

    /// Enqueue a transaction with dedup by action + payload
    /// (default tenant). See [`SyncQueue::enqueue_dedup_for_tenant`].
    pub fn enqueue_dedup(
        &self,
        store: &Store<'_>,
        action: &str,
        payload: &str,
    ) -> Result<Option<OfflineQueueItem>, CoreError> {
        self.enqueue_dedup_for_tenant(store, action, payload, "default")
    }

    /// Enqueue a transaction with dedup by action + payload, scoped
    /// to `tenant_id`.
    ///
    /// If a pending item for the SAME tenant with the same `action`
    /// and a semantically identical `payload` already exists, returns
    /// `Ok(None)` — no duplicate is created. Identity is semantic,
    /// not bytewise: key order, whitespace, unicode escapes and
    /// integral-float spelling (`10.0` for `10`) are serialisation,
    /// not meaning, so a retry that rebuilds the
    /// payload still dedups. The tenant scope is load-bearing in
    /// both directions: another tenant's pending row must never
    /// suppress this tenant's effect, and this tenant's row must
    /// never suppress theirs. A `failed` (dead-lettered) row does
    /// not block re-enqueue — the fresh pending row is the push-side
    /// recovery path, since `failed` rows are never re-pushed.
    ///
    /// The canonical-byte probe is the fast path (the exact-retry
    /// case); on a miss, pending payloads for this action + tenant
    /// are compared as parsed JSON so a row written by a core outbox
    /// producer in its own key order still dedups against a rebuilt
    /// payload. That scan is why this door is for retry/cross-
    /// terminal propagation, not the hot producer path — the outbox
    /// writers in `kasirmu-core` do not call it. Check-then-insert
    /// is not atomic, exactly as the core dedup it replaces; the
    /// server's effect ledger remains the backstop.
    pub fn enqueue_dedup_for_tenant(
        &self,
        store: &Store<'_>,
        action: &str,
        payload: &str,
        tenant_id: &str,
    ) -> Result<Option<OfflineQueueItem>, CoreError> {
        let canonical = validate_offline_enqueue(action, payload)?;
        validate_offline_tenant_id(tenant_id)?;
        let conn = store.conn();
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM offline_queue \
              WHERE status = 'pending' AND action = ?1 AND payload = ?2 AND tenant_id = ?3)",
            rusqlite::params![action, canonical, tenant_id],
            |row| row.get(0),
        )?;
        if exists {
            return Ok(None);
        }
        // Semantic fallback: a pending row for this action + tenant
        // with the same canonical payload identity is the same effect
        // however it was serialised. The identity must come from
        // `canonical_payload_identity`, not from the core door's
        // canonical bytes above: those sort keys and fold escapes
        // but write numbers verbatim, so `10` and a legacy/relayed
        // row's `10.0` stayed distinct and the same stock effect
        // queued twice. The envelope canonical form folds integral
        // floats exactness-checked — the same identity the applier
        // walk, the ADR-78 effect key and the conflict merge already
        // dedupe on. Unparseable or non-object legacy rows cannot be
        // this effect and are skipped, not matched.
        let wanted = appliers_envelope::canonical_payload_identity(&canonical);
        let mut stmt = conn.prepare(
            "SELECT payload FROM offline_queue \
             WHERE status = 'pending' AND action = ?1 AND tenant_id = ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![action, tenant_id], |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            if appliers_envelope::canonical_payload_identity(&row?)
                .is_some_and(|identity| wanted.as_deref() == Some(identity.as_str()))
            {
                return Ok(None);
            }
        }
        drop(stmt); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        store
            .enqueue_offline_with_tenant(action, &canonical, tenant_id)
            .map(Some)
    }

    /// Mark an item as successfully synced.
    ///
    /// Compare-and-set on `pending`/`failed`, mirroring
    /// [`SyncQueue::mark_failed`]: this door is only ever called
    /// with a server-held verdict (an acceptance, or a duplicate-id
    /// replay proving an earlier push landed), so a row an earlier
    /// cycle already marked `failed` must still converge to
    /// `synced`. The core door's `pending`-only CAS left such a row
    /// terminally `failed` — no requeue path — purely because the
    /// rejection applied before the acceptance, while the reverse
    /// order converged. Outcome application must not depend on
    /// which cycle applies first. An already-`synced` row is the
    /// idempotent no-op, and an unknown id keeps the core door's
    /// `NotFound` contract.
    pub fn mark_synced(&self, store: &Store<'_>, id: &str) -> Result<(), CoreError> {
        if store.conn().is_autocommit() {
            let tx = store.conn().unchecked_transaction()?;
            Self::mark_synced_on(&tx, id)?;
            tx.commit()?;
            Ok(())
        } else {
            Self::mark_synced_on(store.conn(), id)
        }
    }

    /// Mark multiple items as successfully synced in a single
    /// transaction (O-H21), with the same `pending`/`failed`
    /// convergence as [`SyncQueue::mark_synced`]: the batch is the
    /// door the push-outcome appliers call, so a failed row in it
    /// is a landed mutation awaiting its mark, not a dead letter.
    /// An unknown id errors and, in autocommit, rolls the whole
    /// batch back rather than half-applying it.
    pub fn mark_synced_batch(&self, store: &Store<'_>, ids: &[String]) -> Result<(), CoreError> {
        if ids.is_empty() {
            return Ok(());
        }
        if store.conn().is_autocommit() {
            let tx = store.conn().unchecked_transaction()?;
            for id in ids {
                Self::mark_synced_on(&tx, id)?;
            }
            tx.commit()?;
            Ok(())
        } else {
            for id in ids {
                Self::mark_synced_on(store.conn(), id)?;
            }
            Ok(())
        }
    }

    /// The guarded synced write shared by both doors above, on a
    /// connection or a caller-owned transaction (`Transaction`
    /// derefs to `Connection`).
    fn mark_synced_on(conn: &rusqlite::Connection, id: &str) -> Result<(), CoreError> {
        let affected = conn.execute(
            "UPDATE offline_queue SET status = 'synced', \
             synced_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') \
             WHERE id = ?1 AND status IN ('pending', 'failed')",
            rusqlite::params![id],
        )?;
        if affected == 1 {
            return Ok(());
        }
        // Rows == 0: the id is absent, or present already synced.
        // Only the first is an error; probe instead of guessing.
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )?;
        if exists == 0 {
            return Err(CoreError::NotFound {
                entity: "offline_queue",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Mark an item as failed with an error message.
    ///
    /// Compare-and-set on `pending`/`failed`, like the sibling
    /// transitions: a stale outcome applier must not flip a row that
    /// already SYNCED into `failed` — the server holds that item,
    /// and a push-side `failed` row has no requeue path, so the flip
    /// would strand a landed mutation behind a failure marker.
    /// Re-marking a `failed` row still increments `retry_count` and
    /// records the newest error (the retry-budget accounting), and
    /// an unknown id stays the lenient no-op the core door defines.
    pub fn mark_failed(&self, store: &Store<'_>, id: &str, error: &str) -> Result<(), CoreError> {
        store.conn().execute(
            "UPDATE offline_queue SET status = 'failed', last_error = ?1, \
             retry_count = retry_count + 1 \
             WHERE id = ?2 AND status IN ('pending', 'failed')",
            rusqlite::params![error, id],
        )?;
        Ok(())
    }

    /// Get the count of pending items.
    pub fn pending_count(&self, store: &Store<'_>) -> Result<i64, CoreError> {
        store.pending_offline_count()
    }

    /// Delete an item from the queue.
    pub fn delete(&self, store: &Store<'_>, id: &str) -> Result<(), CoreError> {
        store.delete_offline_item(id)
    }

    /// Get a summary of the offline queue status.
    ///
    /// Returns counts by status, total retries, last sync timestamp,
    /// and oldest pending timestamp — for dashboard observability.
    pub fn status_summary(&self, store: &Store<'_>) -> Result<SyncStatusSummary, CoreError> {
        store.offline_queue_status_summary()
    }

    /// Get the timestamp of the most recently synced item.
    ///
    /// Returns `None` if nothing has been synced yet.
    pub fn last_synced_at(&self, store: &Store<'_>) -> Result<Option<String>, CoreError> {
        store.get_last_synced_at()
    }

    /// Apply a conflict-resolution outcome to the queue.
    ///
    /// Marks the local item with a conflict-resolution marker in its
    /// `last_error` field so the status summary can count it. If the
    /// winner is a merged (CRDT) item, a new queue entry is created.
    ///
    /// The marker, the winning remote row's application (plus its
    /// receipt), and the merged winner's enqueue commit or roll back
    /// TOGETHER in one transaction. They used to run as separate
    /// autocommitted writes, marker first: an applier refusal or a
    /// failed merge enqueue then propagated an error while the local
    /// row was already `synced`, so the conflict was never re-presented
    /// and the winner (or merged delta) was silently dropped behind a
    /// marker claiming the resolution had landed. Rolling the marker
    /// back with the failure leaves the local item pending, which is
    /// what makes the next cycle retry the conflict. Reordering alone
    /// would not do: a crash after applying a remote winner but before
    /// marking would re-apply a non-idempotent arm (a `complete_sale`
    /// deduction) on the retry. Opens its own transaction, like
    /// `apply_remote_atomic_full`; the caller must not hold one.
    pub fn apply_resolution(
        &self,
        store: &Store<'_>,
        resolved: &ResolvedItem,
    ) -> Result<(), CoreError> {
        // Determine the resolution type from the winner identity.
        // The WHOLE item is the identity, never the id alone: the
        // server row can carry the same item id as the local row
        // (the echoed item with the server's newer payload), and
        // id-only matching read that remote win as "local won" —
        // the winning row was never applied and the local row was
        // marked synced behind it. The resolvers clone the winning
        // side verbatim, so exact equality names the side; a winner
        // equal to both sides is the identical-item replay and
        // counts as local (its effect is already this terminal's),
        // and a winner equal to neither is the merged row.
        let winner_is_local = resolved
            .local
            .as_ref()
            .is_some_and(|local| local == &resolved.winner);
        let winner_is_remote = resolved
            .remote
            .as_ref()
            .is_some_and(|remote| remote == &resolved.winner);
        let remote_won = winner_is_remote && !winner_is_local;
        let is_new_winner = !winner_is_local && !winner_is_remote;
        let resolution_tag = if remote_won {
            "remote won"
        } else if is_new_winner {
            "crdt merge"
        } else {
            "local won"
        };
        let tx = store.conn().unchecked_transaction()?;
        // Mark the local item with a conflict marker and sync it,
        // inside the transaction above, so a failure below un-marks
        // it. The CAS admits `failed` alongside `pending`, like
        // `mark_synced`: a resolution is a server-held verdict, and
        // one landing after an earlier cycle's genuine rejection
        // must still converge the row to synced instead of leaving
        // it terminally `failed` behind the applied winner. An
        // already-synced row keeps its earlier marker; an unknown
        // id keeps the core door's `NotFound` contract.
        if let Some(ref local) = resolved.local {
            let marker = format!("resolved: conflict ({resolution_tag})");
            let affected = tx.execute(
                "UPDATE offline_queue SET status = 'synced', \
                 synced_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), last_error = ?1 \
                 WHERE id = ?2 AND status IN ('pending', 'failed')",
                rusqlite::params![marker, local.id],
            )?;
            if affected == 0 {
                let exists: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM offline_queue WHERE id = ?1",
                    rusqlite::params![local.id],
                    |row| row.get(0),
                )?;
                if exists == 0 {
                    return Err(CoreError::NotFound {
                        entity: "offline_queue",
                        id: local.id.clone(),
                    });
                }
            }
        }
        // If the winner is a merged item (neither purely local nor remote),
        // enqueue it for the next sync cycle.
        // SYNC-REMOTE-WINS-DROPS-THE-WINNER-01: when the SERVER's row wins, the
        // terminal kept the losing local value forever — the marker string said
        // "remote won" while nothing applied the winner, and the local row only
        // caught up if the next snapshot happened to carry it. Apply the winning
        // remote row locally, through the same applier the pull lane uses, and
        // record the receipt so a later pull of the same effect is a no-op.
        //
        // Some winning actions have no applier in this build (`product.updated`
        // is mirrored by the snapshot pull, not by a queue arm). Those keep the
        // old behaviour with a warning rather than turning a resolution into an
        // error the caller cannot act on.
        if remote_won && let Some(remote) = resolved.remote.as_ref() {
            self.apply_remote_winner_in_tx(store, &tx, remote)?;
        }
        if is_new_winner {
            // Preserve the winner's IDENTITY, not just its action and payload.
            // The resolver built this row on purpose (conflict.rs
            // resolve_stock_crdt): the id it minted, the tenant the delta
            // belongs to, the `max(local, remote)` retry ceiling and the
            // originating terminal. The plain enqueue helpers would mint a
            // fresh uuid, reset retry_count to 0 and move the row to tenant
            // "default" — so a merge that keeps conflicting would acquire a new
            // server-side identity every cycle, never hit the retry bound, and a
            // multi-store delta would re-enqueue under the wrong tenant. Reusing
            // the SAME row id is what keeps the replay idempotent (ADR #6).
            //
            // The resolver mints a FRESH winner id per resolution, so
            // id reuse alone does not make presenting the same
            // conflict twice idempotent: a duplicate push outcome (or
            // the immediate engine and the background daemon both
            // applying the conflict each fetched) queued a second
            // copy of the same union for push, and replaying the
            // identical resolution object failed on the winner id's
            // UNIQUE constraint, rolling the whole resolution back.
            // The union payload is the effect identity here — the
            // same reasoning the ADR-78 receipt key uses — so a
            // pending or already-synced row carrying the same
            // canonical payload for this tenant proves the union is
            // already queued or landed, and the enqueue is skipped.
            // A `failed` row proves neither (failed rows are never
            // re-pushed), so it does not suppress the fresh enqueue
            // that is the recovery path. Validating first keeps an
            // unusable winner refusing exactly as the enqueue door
            // refused it, before anything is skipped.
            let canonical =
                validate_offline_enqueue(&resolved.winner.action, &resolved.winner.payload)?;
            let already_queued: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM offline_queue \
                 WHERE tenant_id = ?1 AND action = ?2 AND payload = ?3 \
                 AND status IN ('pending', 'synced'))",
                rusqlite::params![resolved.winner.tenant_id, resolved.winner.action, canonical],
                |row| row.get(0),
            )?;
            if !already_queued {
                store.enqueue_offline_preserving_item(&resolved.winner)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Apply the winning REMOTE row to the local store, inside the
    /// caller's resolution transaction.
    ///
    /// The pull lane's applier plus its idempotency receipt, minus the
    /// origin gate: the origin column on a conflict row can name THIS
    /// terminal (the server echoes the item it was pushed) while its
    /// payload is the server's newer version, and the gate would then
    /// skip the very value the conflict resolver just declared the
    /// winner. Any error other than the no-applier case propagates and
    /// the caller drops the transaction, un-marking the local item.
    fn apply_remote_winner_in_tx(
        &self,
        store: &Store<'_>,
        tx: &rusqlite::Transaction<'_>,
        item: &OfflineQueueItem,
    ) -> Result<(), CoreError> {
        // The receipt pre-check the pull lane runs, for the same
        // reason: a winner whose effect already landed here -- pulled
        // earlier under another item id, or this same winner item
        // presented to a second resolution -- must not apply again.
        // Applying unconditionally deducted a receipted sale a second
        // time and re-applied a flat stock delta on winner replay
        // (measured 2026-12-29). Divergence still Conflicts and an
        // effect still owed (absent-sale payment/refund, pending
        // finalize, active void) still applies, exactly as on the
        // pull lane; a benign replay records only its delivery.
        let effect_key = remote_effect_key(&item.action, &item.payload);
        let already: bool = if let Some(key) = effect_key.as_deref() {
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_applied_items WHERE item_id = ?1 OR effect_key = ?2)",
                rusqlite::params![item.id, key],
                |row| row.get(0),
            )?
        } else {
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_applied_items WHERE item_id = ?1)",
                rusqlite::params![item.id],
                |row| row.get(0),
            )?
        };
        let effect_still_owed = refuse_conflicting_redelivery(tx, item, already)?;
        if already && !effect_still_owed {
            return store.mark_remote_item_applied_in_tx(tx, &item.id, &item.action);
        }
        match self.apply_remote_in_tx(tx, item) {
            Ok(()) => store.mark_remote_item_applied_with_effect_in_tx(
                tx,
                &item.id,
                &item.action,
                effect_key.as_deref(),
            ),
            Err(CoreError::Validation {
                field: "action", ..
            }) => {
                // The unsupported-action arm is the dispatcher's default
                // and writes nothing before refusing, so the resolution
                // transaction can still commit the marker alone.
                tracing::warn!(
                    action = %item.action,
                    "conflict resolution: the winning remote action has no local applier in this build; it will arrive through the next snapshot"
                );
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Apply a push-conflict outcome using the shared ADR #21 resolver.
    ///
    /// **This is the single conflict-application service** used by both the
    /// immediate `SyncEngine` (crate::SyncEngine) and the background
    /// `SyncDaemon` (crate::daemon::SyncDaemon), so the same ADR #21
    /// strategy (version LWW / sale status DAG / stock CRDT merge) applies
    /// regardless of which trigger processes the conflict (SYNC-02).
    ///
    /// Resolves the conflict, persists the resolution (marking the local
    /// item resolved with an auditable tag), and re-enqueues the merged
    /// winner when the resolver produced a CRDT merge — whose payload is
    /// now consumable by [`SyncQueue::apply_remote`] (SYNC-05).
    pub fn apply_push_conflict(
        &self,
        store: &Store<'_>,
        local: &OfflineQueueItem,
        server_item: &OfflineQueueItem,
    ) -> Result<(), CoreError> {
        // Tenant preserve-and-quarantine (SYNC-CONFLICT-TENANT-GATE-01):
        // the server item must belong to the same tenant as the local
        // item it conflicts with. The pull lanes already quarantine a
        // tenant mismatch (`expected_tenant` in both daemons), but this
        // lane resolved whatever it was handed: a foreign completed
        // sale won the status DAG and its line items deducted this
        // store's stock, and a foreign stock delta CRDT-merged into a
        // winner re-enqueued under the local tenant. The appliers write
        // with the local tenant, so nothing downstream re-checks the
        // envelope. A malformed server tenant (blank/padded/control)
        // names no store either and quarantines the same way, even
        // against an equally malformed local row. Same shape as the
        // gates below: the local item stays pending, the server item
        // dead-letters on first failure, payload retained.
        let tenant_refusal = match refuse_malformed_envelope_identity(
            "tenant_id",
            &server_item.tenant_id,
        ) {
            Err(error) => Some(error.to_string()),
            Ok(()) if server_item.tenant_id != local.tenant_id => Some(format!(
                "tenant mismatch: the local item belongs to {:?} but the server item claims {:?}",
                local.tenant_id, server_item.tenant_id
            )),
            Ok(()) => None,
        };
        if let Some(reason) = tenant_refusal {
            tracing::warn!(
                local_tenant = %local.tenant_id,
                server_tenant = %server_item.tenant_id,
                action = %server_item.action,
                "push conflict server item is not this tenant; preserving the local item pending and quarantining the server item"
            );
            store.record_remote_failure(
                &server_item.id,
                &server_item.action,
                &server_item.payload,
                &reason,
                1,
            )?;
            return Ok(());
        }
        // G3.2 preserve-and-quarantine: a conflict involving an action
        // this build does not know is not resolved at all. The local
        // item stays pending (its effect is neither applied over nor
        // marked synced behind an unknown winner), and an unknown
        // SERVER item dead-letters where an operator can requeue it
        // after upgrading. An unknown LOCAL item is already visible as
        // its own pending row; nothing is quarantined on its behalf.
        if !crate::conflict::is_known_sync_action(&local.action)
            || !crate::conflict::is_known_sync_action(&server_item.action)
        {
            tracing::warn!(
                local_action = %local.action,
                remote_action = %server_item.action,
                "push conflict involves an unknown action; preserving the local item pending"
            );
            if !crate::conflict::is_known_sync_action(&server_item.action) {
                store.record_remote_failure(
                    &server_item.id,
                    &server_item.action,
                    &server_item.payload,
                    &format!("unsupported remote sync action: {}", server_item.action),
                    1,
                )?;
            }
            return Ok(());
        }
        // Mismatched known actions are divergence, not a resolvable
        // conflict: dispatch keys on the local action, so a stock
        // local would CRDT-merge a sale payload as a delta and mark
        // the local row resolved behind it. Same preserve-and-
        // quarantine as the unknown case above.
        if crate::conflict::conflict_entity(&local.action)
            != crate::conflict::conflict_entity(&server_item.action)
        {
            tracing::warn!(
                local_action = %local.action,
                remote_action = %server_item.action,
                "push conflict actions mismatch; preserving the local item pending"
            );
            store.record_remote_failure(
                &server_item.id,
                &server_item.action,
                &server_item.payload,
                &format!(
                    "conflicting sync action mismatch: local {} vs remote {}",
                    local.action, server_item.action
                ),
                1,
            )?;
            return Ok(());
        }
        // Clock-skew preserve-and-quarantine: the same stamp gate
        // the pull ingest arms enforce
        // (`refuse_implausible_created_at`: a producer timestamp,
        // and within the 24h future bound tunable via
        // `OZ_SYNC_MAX_FUTURE_SKEW_HOURS`). A server stamp beyond
        // the bound is a broken or hostile producer clock, and in
        // the created-at LWW arms (the fallback, and the
        // version/sale fallthroughs when status/version tie or are
        // absent) it would win against every legitimate later
        // write forever, marking the local row resolved behind it.
        // A stamp that is not a producer timestamp at all is the
        // same hazard in lexicographic form: the far-future check
        // alone passes what it cannot parse, so a garbage stamp
        // sorting after every real one (`zzzz...`) won the same
        // LWW arms. Gate before dispatch, whichever strategy would
        // have decided: the local item stays pending and the
        // server item dead-letters on first failure, payload
        // retained, recoverable by operator requeue after the
        // producer clock or the tolerance is fixed — the
        // unknown-action shape above. A far-future LOCAL stamp is
        // deliberately ungated: it is this terminal's own clock,
        // already visible as its own pending row. The pure
        // resolver stays lexicographic; ingest is the policy lane.
        if let Err(error) = refuse_implausible_created_at(&server_item.created_at) {
            tracing::warn!(
                server_item_id = %server_item.id,
                action = %server_item.action,
                created_at = %server_item.created_at,
                error = %error,
                "push conflict server stamp is not a producer timestamp or is beyond future clock-skew tolerance; preserving the local item pending and quarantining the server item"
            );
            store.record_remote_failure(
                &server_item.id,
                &server_item.action,
                &server_item.payload,
                &error.to_string(),
                1,
            )?;
            return Ok(());
        }
        let resolved = crate::conflict::resolve_conflict(local, server_item);
        self.apply_resolution(store, &resolved)
    }

    /// Apply a remote item and its idempotency receipt atomically.
    ///
    /// The existence check, domain mutation, and receipt insert share one
    /// SQLite transaction. A crash before commit therefore rolls back both
    /// the mutation and the receipt, while a replay after commit is skipped.
    ///
    /// Returns only whether the mutation applied — see
    /// `apply_remote_atomic_full` (Self::apply_remote_atomic_full) for the
    /// variant that also reports settings changes for `SettingsUpdated`.
    pub fn apply_remote_atomic(
        &self,
        store: &Store<'_>,
        item: &OfflineQueueItem,
    ) -> Result<bool, CoreError> {
        Ok(self.apply_remote_atomic_full(store, item)?.applied)
    }

    /// Apply a remote item and its idempotency receipt atomically, reporting
    /// settings changes (SYNC-10).
    ///
    /// Identical transaction semantics to
    /// `apply_remote_atomic` (Self::apply_remote_atomic), but the outcome
    /// also carries the changed settings key and its originating terminal so
    /// the sync daemon can publish `SettingsUpdated` after the commit —
    /// making a change made on another terminal reactive in this one's UI.
    ///
    /// C3: the receipt is keyed on the EFFECT, not only on the delivery. A
    /// re-delivered effect — the same sale or refund arriving under a
    /// DIFFERENT item id — is recognised by its effect key and is not applied
    /// a second time. The effect is named by `remote_effect_key` before the
    /// item is applied; an action that cannot name a single effect yields
    /// `None` and keeps the pre-C3 delivery-only behaviour.
    pub fn apply_remote_atomic_full(
        &self,
        store: &Store<'_>,
        item: &OfflineQueueItem,
    ) -> Result<ApplyOutcome, CoreError> {
        // Envelope-identity gate, before every ledger probe: the id
        // keys both the applied receipt and the dead-letter row, so
        // a blank id names no delivery -- the first blank-id item
        // would receipt under "" and a second, distinct one would
        // be read as its redelivery and silently skipped while the
        // anchor advances past it. A padded id is the same drift
        // (no producer pads the id it minted). Nothing is recorded
        // under the unusable identity: a dead-letter row keyed ""
        // would poison every later blank-id item into a silent
        // skip. The refusal itself is the loud signal -- the daemon
        // retains its anchor until the corrupt remote row is fixed.
        refuse_malformed_envelope_identity("id", &item.id)?;

        // Origin-identity gate, same reasoning one field over: the
        // origin gate below is an exact match against this
        // install's sync_terminal_id (as is the PG pull's SQL
        // self-origin filter), so a padded copy of this terminal's
        // id misses both and the mutation this terminal already
        // applied before push lands a second time. A blank origin
        // names no terminal either -- the invariant is None or a
        // real id, and the PG mapping already reads "" as unknown,
        // so a blank reaching here came from a lane that never
        // normalised it. No producer pads or blanks the id it
        // stamped; refuse instead of trimming the identity into
        // one that matches.
        if let Some(origin) = item.origin_terminal_id.as_deref() {
            refuse_malformed_envelope_identity("origin_terminal_id", origin)?;
        }

        // Tenant/sale identity gate, same reasoning for the two
        // remaining exact-match envelope identities. tenant_id is
        // compared verbatim against the pull's expected tenant
        // (itself trimmed) and producers refuse a blank/padded
        // tenant at enqueue, so a blank one names no store and a
        // padded one is corrupt drift -- on an install with no
        // expected tenant to compare against it would apply
        // another store's mutation into this catalog under the
        // local tenant. sale_id is the O-M04 point-probe identity:
        // a padded copy misses the exact probe that dedupes the
        // sale, and a blank one names no sale (`None` is the
        // no-sale case). Refuse instead of trimming either
        // identity into one that matches.
        refuse_malformed_envelope_identity("tenant_id", &item.tenant_id)?;
        if let Some(sale_id) = item.sale_id.as_deref() {
            refuse_malformed_envelope_identity("sale_id", sale_id)?;
        }

        // A quarantined item must not be retried by every subsequent page
        // pull. Operators can inspect the retained payload and explicitly
        // requeue it after correcting the source or client version.
        if store.is_remote_failure_dead_lettered(&item.id)? {
            return Ok(ApplyOutcome::default());
        }

        // G3.1 envelope gate, before the origin gate and the receipt
        // probe: an envelope newer than this build knows must neither
        // apply nor be receipted as applied (the origin gate receipts
        // what it skips), and no replay will ever make it readable, so
        // it quarantines on the first failure for an operator to
        // requeue after upgrading.
        if let Err(error) = refuse_future_envelope(item) {
            store.record_remote_failure(
                &item.id,
                &item.action,
                &item.payload,
                &error.to_string(),
                1,
            )?;
            return Err(error);
        }

        // ── C3 (slice S4): THE ORIGIN GATE ──────────────────────────────
        // A mutation THIS terminal originated has already been applied here —
        // the sale deducted its own stock before it was ever pushed — so
        // pulling it back and applying it again deducts a second time. On the
        // tablet the daemons and checkout share one database, so the duplicate
        // lands on the very inventory the sale already reduced.
        //
        // The gate runs BEFORE the transaction and WRITES A RECEIPT rather
        // than merely returning: an unreceipted skip would be re-attempted on
        // every page, and the effect would stay unrecorded; a receipt makes
        // the skip exactly as durable as an application.
        //
        // A NULL origin means UNKNOWN, never "self". The column was added with
        // no backfill and the producers that stamp it live outside this slice,
        // so a legacy or in-flight row is applied exactly as it is today. That
        // is the safe default: a wrongly suppressed deduction is silent stock
        // loss, which is worse than the duplicate being fixed.
        //
        // The identity is the persisted sync pairing id this install already
        // authenticates its pushes with — the same accessor the daemons read
        // (`daemon_tick.rs`, `daemon.rs`), reachable here because the store's
        // connection carries the settings row. It is only consulted when the
        // item actually carries an origin, so an ordinary pull pays no extra
        // query.
        if let Some(origin) = item.origin_terminal_id.as_deref()
            && Settings::get_sync_terminal_id(store.conn())?.as_deref() == Some(origin)
        {
            let tx = store.conn().unchecked_transaction()?;
            store.mark_remote_item_applied_with_effect_in_tx(
                &tx,
                &item.id,
                &item.action,
                remote_effect_key(&item.action, &item.payload).as_deref(),
            )?;
            store.clear_remote_failure_in_tx(&tx, &item.id)?;
            tx.commit()?;
            tracing::debug!(
                item_id = %item.id,
                action = %item.action,
                origin = %origin,
                "skipping a pulled item this terminal originated (already applied here)"
            );
            return Ok(ApplyOutcome::default());
        }

        let tx = store.conn().unchecked_transaction()?;

        // C3: the EFFECT is derived from the action and payload BEFORE the
        // item is applied, because the receipt below is keyed on it and the
        // duplicate must be recognised before the mutation runs, not undone
        // after it. The arms are unchanged: every effect key is a field of
        // the payload the originator minted (see `remote_effect_key`).
        let effect_key = remote_effect_key(&item.action, &item.payload);

        // Two questions, two probes. `item_id` proves THIS item was
        // delivered; `effect_key` proves the mutation it caused happened. A
        // redelivery of the same effect under a DIFFERENT item id is caught
        // only by the effect key — the defect this receipt exists to close.
        let already: bool = if let Some(key) = effect_key.as_deref() {
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_applied_items WHERE item_id = ?1 OR effect_key = ?2)",
                rusqlite::params![item.id, key],
                |row| row.get(0),
            )?
        } else {
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_applied_items WHERE item_id = ?1)",
                rusqlite::params![item.id],
                |row| row.get(0),
            )?
        };
        // Conflict matrix: the receipt proves an effect landed, not
        // that THIS delivery describes the same effect. Compare
        // against the domain row before the receipt skip can suppress
        // a same-identity-different-content redelivery silently; a
        // finalize/void whose effect is still owed reports so and
        // falls through to its arm despite the receipt.
        let effect_still_owed = match refuse_conflicting_redelivery(&tx, item, already) {
            Ok(owed) => owed,
            Err(error) => {
                drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
                let max_attempts = if error.is_permanent() { 1 } else { 3 };
                store.record_remote_failure(
                    &item.id,
                    &item.action,
                    &item.payload,
                    &error.to_string(),
                    max_attempts,
                )?;
                return Err(error);
            }
        };
        if already && !effect_still_owed {
            // The effect was applied by an earlier delivery, so the mutation
            // is skipped — but a skip with no receipt is re-delivered on every
            // page forever. Record the DELIVERY (effect key `None`: the effect
            // is already claimed by the row that made this one redundant, and
            // the unique effect index would refuse a second claim anyway).
            store.mark_remote_item_applied_in_tx(&tx, &item.id, &item.action)?;
            store.clear_remote_failure_in_tx(&tx, &item.id)?;
            tx.commit()?;
            return Ok(ApplyOutcome::default());
        }

        match self.apply_remote_in_tx(&tx, item) {
            Ok(()) => {
                store.mark_remote_item_applied_with_effect_in_tx(
                    &tx,
                    &item.id,
                    &item.action,
                    effect_key.as_deref(),
                )?;
                store.clear_remote_failure_in_tx(&tx, &item.id)?;
                tx.commit()?;
                Ok(ApplyOutcome {
                    applied: true,
                    settings_change: settings_change_of(store.conn(), item),
                })
            }
            Err(error) => {
                drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
                // A permanent failure (a malformed payload, a missing
                // referenced row, an id/conflict, a denied permission) will
                // never succeed on replay, so it is quarantined on its FIRST
                // failure rather than burning the three-attempt budget and
                // holding the pull anchor back for two more cycles. A
                // transient failure (Db/Platform/Internal/MoneyOverflow/
                // stock contention) keeps the full budget. See
                // CoreError::is_permanent.
                let max_attempts = if error.is_permanent() { 1 } else { 3 };
                store.record_remote_failure(
                    &item.id,
                    &item.action,
                    &item.payload,
                    &error.to_string(),
                    max_attempts,
                )?;
                Err(error)
            }
        }
    }

    /// Apply a remote mutation using a caller-owned transaction.
    #[allow(deprecated)]
    fn apply_remote_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        item: &OfflineQueueItem,
    ) -> Result<(), CoreError> {
        refuse_future_envelope(item)?;
        match item.action.as_str() {
            "complete_sale" => {
                let payload: SalePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_complete_sale_identity(&payload)?;
                refuse_mismatched_complete_sale_currency(tx, &payload)?;
                refuse_conflicting_complete_sale_lines(tx, &payload)?;
                // C3 (slice S4) SECONDARY guard: the origin column is absent on
                // every row written before the schema slice and on any producer
                // that did not stamp it, so the pre-transaction gate cannot see
                // those. The sale's OWN durable row is a cheap second opinion —
                // this arm never creates a sales row, so a local row for this
                // sale_id that NAMES this terminal means this terminal already
                // completed the sale and already deducted its stock.
                //
                // Same policy as the primary gate: absent, NULL or unresolvable
                // means "not proven self-originated", never "not
                // self-originated", so the deduction is applied as today.
                if let Some(sale_id) = payload.sale_id.as_deref()
                    && sale_completed_here_in_tx(tx, sale_id)?
                {
                    tracing::debug!(
                        item_id = %item.id,
                        sale_id = %sale_id,
                        "complete_sale already applied on this terminal; not deducting again"
                    );
                    return Ok(());
                }
                // The deduction does NOT call the deprecated aggregate writer:
                // on an install that keeps per-location rows that writer stamps
                // inventory.qty (the cross-location total) over the canonical
                // default location, so the default row gains every other
                // location stock. apply_sale_line_deduction_in_tx dispatches by
                // install shape exactly as the stock.adjusted arm does, and
                // refuses a non-positive quantity instead of crediting stock.
                for line in &payload.line_items {
                    apply_sale_line_deduction_in_tx(tx, &line.sku, line.qty)?;
                }
            }
            "stock.adjusted" => {
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let apply_one = |value: Value| -> Result<(), CoreError> {
                    let sub: StockAdjustmentPayload =
                        serde_json::from_value(value).map_err(|e| CoreError::Validation {
                            field: "payload",
                            message: format!("invalid pull payload: {e}"),
                        })?;
                    apply_stock_adjustment_delta_in_tx(tx, &sub)?;
                    Ok(())
                };
                for delta in envelope_deltas(&payload)? {
                    apply_one(delta)?;
                }
            }
            "product.deleted" => {
                // SYNC-DELETE-NEVER-PROPAGATES-01: the receiving side of a product
                // delete. Absent locally means the deletion is already satisfied —
                // a terminal that never had the row must not fail (and must not
                // dead-letter) the pull for that reason.
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let sku = product_delete_sku(&payload)?;
                if let Err(error) = Store::new(tx).delete_product_in_tx(tx, sku)
                    && !matches!(error, CoreError::NotFound { .. })
                {
                    return Err(error);
                }
                return Ok(());
            }
            "customer.erased" => {
                // Wave 3 erasure tombstone: a customer anonymised on
                // another terminal is anonymised here too, in this
                // transaction and WITHOUT re-enqueueing (no echo loop).
                // Absent locally means the erasure is already
                // satisfied — customers otherwise never sync, so a
                // terminal that never had the row must not dead-letter
                // the pull for that reason (the product.deleted shape).
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let (customer_id, erased_at) = customer_erasure_identity(&payload, item)?;
                if let Err(error) = Store::erase_customer_in_tx(tx, customer_id, &erased_at)
                    && !matches!(error, CoreError::NotFound { .. })
                {
                    return Err(error);
                }
                return Ok(());
            }
            "product.created" => {
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let name = payload["name"].as_str().unwrap_or("");
                let price_minor = payload["price_minor"].as_i64().unwrap_or(-1);
                let currency = payload["currency"].as_str().unwrap_or("");
                let currency_parsed: kasirmu_core::Currency =
                    currency
                        .parse()
                        .map_err(|e: kasirmu_core::money::InvalidCurrencyCode| {
                            CoreError::Validation {
                                field: "payload",
                                message: format!("invalid pull payload: {e}"),
                            }
                        })?;
                let sku = product_created_sku(&payload)?;
                // `initial_stock` is a required field of the producer event,
                // so a missing or non-integer value is payload drift.
                // Defaulting it to 0 would invent a PLAUSIBLE stock level no
                // downstream guard can distinguish from data (the store only
                // rejects negative stock), landing the product here with
                // silently wrong inventory and receipting the delivery.
                let initial_stock =
                    payload["initial_stock"].as_i64().ok_or_else(|| CoreError::Validation {
                        field: "payload",
                        message:
                            "invalid pull payload: product.created requires an integer initial_stock"
                                .to_string(),
                    })?;
                // The `ProductCreated` domain event has no `product_type` field
                // (`foundation/src/events.rs`), so the enqueuer cannot send one
                // and the key is legitimately absent on every payload this arm
                // sees. Defaulting it to `"retail"` here made the store's
                // identity comparison reject a faithful replay of any non-retail
                // product as a same-SKU-different-payload conflict, dead-lettering
                // the item. Absent is passed through as absent.
                let product_type = optional_payload_str(&payload, "product_type")?;
                Store::new(tx).create_product_if_absent_with_tx(
                    tx,
                    sku,
                    name,
                    kasirmu_core::Money {
                        minor_units: price_minor,
                        currency: currency_parsed,
                    },
                    optional_payload_str(&payload, "category_id")?,
                    optional_payload_str(&payload, "barcode")?,
                    initial_stock,
                    product_type,
                )?;
            }
            // Locations-quota slice 2: a location created or updated on
            // another terminal upserts by id through the core pull
            // helper (which never enqueues — no echo loop — and never
            // demotes this terminal's primary). Created and updated
            // share the arm: an update for a row this terminal never
            // saw is an upsert, not a dead-letter, because its create
            // may predate this terminal joining. A stale replay is a
            // no-op inside the helper (monotonic `updated_at` guard)
            // and still receipts as applied.
            "location.created" | "location.updated" => {
                let payload: LocationPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_divergent_location_profile(tx, &payload)?;
                let profile = payload.into_profile()?;
                let _written = Store::new(tx).upsert_location_profile_in_tx(tx, &profile)?;
            }
            // A location deleted on another terminal. Absent locally
            // means the deletion is already satisfied (the helper
            // returns false); deleting THIS terminal's primary is
            // refused by the helper as permanent Validation.
            "location.deleted" => {
                let payload: LocationDeletedPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let id = payload.into_id()?;
                let _deleted = Store::new(tx).delete_location_profile_in_tx(tx, &id)?;
            }
            "stock.movement" => {
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let apply_one =
                    |value: &Value| -> Result<(), CoreError> {
                        let m: StockMovementPayload = serde_json::from_value(value.clone())
                            .map_err(|e| CoreError::Validation {
                                field: "payload",
                                message: format!("invalid pull payload: {e}"),
                            })?;
                        refuse_empty_stock_movement_identity(&m)?;
                        refuse_implausible_created_at(&m.created_at)?;
                        if stock_movement_already_applied(tx, &m)? {
                            return Ok(());
                        }
                        refuse_stock_movement_delta_overflow(tx, &m)?;
                        Store::new(tx).insert_stock_movement_in_tx(
                            tx,
                            &m.id,
                            &m.item_id,
                            m.delta,
                            m.reason.as_deref(),
                            m.source_terminal_id.as_deref(),
                            m.source_user_id.as_deref(),
                            &m.store_id,
                            &m.created_at,
                        )
                    };
                for delta in envelope_deltas(&payload)? {
                    apply_one(&delta)?;
                }
            }
            // SYNC-10: a settings change made on another terminal — write the
            // value row and a versioned delta row inside this transaction.
            // `write_delta` uses a nested SAVEPOINT, which is safe inside the
            // caller's transaction; a delta failure is non-fatal (the value
            // row still landed) and the change is still reported so the UI
            // refetches (matches `set_tracked`'s delta philosophy).
            "settings.update" | "settings.change" => {
                let payload: SettingsUpdatePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_settings_key(&payload)?;
                // Value gate for admitted keys only: a refused hazard key
                // keeps warn-and-consume below, never quarantines.
                let value = if remote_sync_admits(&payload.key) {
                    validated_settings_value(&payload)?
                } else {
                    payload.value.clone()
                };
                // The funnel accessor decides AND warns (key + policy label,
                // never the value). A false return is a refusal — the row and its
                // delta are both skipped and the batch continues; an Err is a SQL
                // failure, which `?` propagates exactly as before.
                // G3.3: the write lands only if the item's origin stamp
                // sorts after the stored winner; a stale write is
                // consumed (receipted) without overwriting or writing
                // a delta. The stamp is the item's own created_at,
                // normalised so the comparison is chronological.
                if Settings::set_with_policy_and_stamp(
                    tx,
                    &payload.key,
                    &value,
                    IngestPolicy::RemoteSync,
                    &settings_stamp_for(item, &payload.key)?,
                    &payload.terminal_id,
                )? && let Err(e) =
                    Settings::write_delta(tx, &payload.key, &value, &payload.terminal_id)
                {
                    tracing::warn!(
                        key = %payload.key,
                        terminal_id = %payload.terminal_id,
                        error = %e,
                        "sync settings delta write failed (non-fatal)"
                    );
                }
            }
            // A sale completed on the CLOUD (payment captured via the
            // Stripe/Square webhook) — finalize the pending sale locally.
            // The webhook enqueues `{"sale_id": …}`; without this arm the
            // item dead-lettered as "unsupported" and the sale stayed
            // pending forever. `finalize_sale` is idempotent (only
            // transitions status='pending' → 'completed').
            "finalize_sale" => {
                let payload: FinalizeSalePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_sale_id(&payload.sale_id)?;
                apply_finalize_sale_in_tx(tx, &payload)?;
            }
            // C4 (slice S1): a refund recorded on another terminal. Idempotent
            // on the refund's OWN durable row, never on the queue receipt.
            "refund_sale" => {
                let payload: RefundPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_refund_identity(&payload)?;
                refuse_implausible_refund_created_at(&payload)?;
                if refund_already_applied(tx, &payload)? {
                    return Ok(());
                }
                let sale_present: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sales WHERE id = ?1)",
                    rusqlite::params![payload.sale_id],
                    |row| row.get(0),
                )?;
                if sale_present {
                    apply_refund_with_sale_in_tx(tx, &payload)?;
                } else {
                    // The refund row cannot be written here: `refunds.sale_id`
                    // is a real FK to `sales(id)` and this terminal has no
                    // sales row for it. The EFFECT still applies, and the item
                    // is consumed rather than dead-lettered — an absent sale is
                    // a topology fact, not a malformed payload.
                    //
                    // REFUND-ABSENT-SALE-REPLAY-01: the `refund_already_applied`
                    // probe above gates on the refunds ROW, and this branch
                    // writes none — so without its own receipt a re-delivery
                    // (a crash between apply and `mark_synced`, or the cloud
                    // re-sending the page) credited the stock AGAIN. Measured:
                    // qty 2 → 4 on the second apply, refunds untouched. The C3
                    // effect ledger is the record this branch owes: keyed by the
                    // refund, not the item, because a retry of the same refund
                    // is a second effect the ledger must refuse.
                    if refund_effect_already_applied(tx, &payload.id)? {
                        return Ok(());
                    }
                    credit_refund_effect_without_sale(tx, &payload)?;
                    record_refund_effect(tx, &item.id, &payload.id)?;
                }
            }
            // C4 (slice S1): a void recorded on another terminal. The status
            // CAS is the idempotency decision, and its zero-row branch is
            // disambiguated so a benign replay and a genuine conflict are not
            // the same outcome.
            "void_sale" => {
                let payload: VoidSalePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_sale_id(&payload.sale_id)?;
                apply_void_sale_in_tx(tx, &payload)?;
            }
            // C4 (slice S1): a tender recorded on another terminal.
            "payment.recorded" => {
                let payload: PaymentPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_payment_identity(&payload)?;
                refuse_implausible_created_at(&payload.created_at)?;
                if payment_already_applied(tx, &payload)? {
                    return Ok(());
                }
                refuse_unparseable_payment_currency(&payload)?;
                let sale_present: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sales WHERE id = ?1)",
                    rusqlite::params![payload.sale_id],
                    |row| row.get(0),
                )?;
                if sale_present {
                    insert_payment_in_tx(tx, &payload)?;
                }
                // No sale here means no `payments` row (the FK forbids it) and
                // no further effect to reproduce: a payment moves no stock and
                // no loyalty, and this arm must never fabricate a sales row.
            }
            _ => {
                // A permanent refusal, not a transient one: no replay of an
                // action this build does not implement will ever succeed, so
                // it belongs on the first-failure budget like the malformed
                // payloads above. As `Internal` it burned all three attempts
                // before quarantining the exact items the failure-site comment
                // promises are quarantined immediately.
                return Err(CoreError::Validation {
                    field: "action",
                    message: format!("unsupported remote sync action: {}", item.action),
                });
            }
        }
        Ok(())
    }
}

/// Refuse an envelope identity (`id`, `origin_terminal_id`,
/// `tenant_id`, `sale_id`) that is blank, whitespace-padded,
/// control-bearing, or whitespace-bearing anywhere: every one is
/// an exact-match key (receipt/dead-letter ledger, origin gate,
/// expected-tenant comparison, sale point probe), so a blank
/// value names nothing and a padded copy misses the match it was
/// minted for (see the gates at the head of
/// `apply_remote_atomic_full`). Interior control characters
/// (NUL, DEL, other C0/C1) and interior whitespace (a plain
/// space, NBSP) survive trimming, so they need their own
/// refusal: no producer mints an identity carrying either --
/// envelope, sale, and terminal ids are UUIDs, and the tenant is
/// `default`, a charset-restricted store id, or a server-issued
/// license tenant -- and verbatim a control aliases in ledger
/// keys and logs that truncate or split on it, while a
/// space-bearing copy names a store, sale, delivery, or terminal
/// that does not exist. Optional identities are only checked
/// when present -- `None` stays the legacy unknown case.
///
/// The classification is the strict foundation identity seam
/// (`classify_identity`); this gate only maps its fault to the
/// field's message. A whitespace fault is subdivided by the
/// seam's trimmed verdict into blank ("empty"), padded, and
/// interior ("contain whitespace"), preserving the established
/// messages. The one wording change is deliberate: the seam
/// classifies a tab or newline as whitespace first, so an
/// interior tab now reads "must not contain whitespace" where
/// the hand-rolled check order called it a control character;
/// the refusal and field are unchanged.
fn refuse_malformed_envelope_identity(field: &'static str, value: &str) -> Result<(), CoreError> {
    let message = match classify_identity(value) {
        Ok(()) => return Ok(()),
        Err(IdentityFault::Empty) => format!("sync item {field} must not be empty"),
        Err(IdentityFault::Control) => {
            format!("sync item {field} must not contain control characters")
        }
        Err(IdentityFault::Whitespace) => match trimmed_identity(Some(value.to_string())) {
            None => format!("sync item {field} must not be empty"),
            Some(normalised) if normalised != value => {
                format!("sync item {field} must not be whitespace-padded")
            }
            Some(_) => format!("sync item {field} must not contain whitespace"),
        },
    };
    Err(CoreError::Validation { field, message })
}

/// G3.1: refuse an envelope from a newer sync version than this build
/// speaks. Permanent `Validation` (field `v`, deliberately not `action`,
/// so the conflict-winner path does not mistake it for a missing
/// applier): the item quarantines on first failure, unapplied and
/// unreceipted, and an operator requeues it after upgrading. Additive
/// payload evolution never bumps `v`, so this fires only on a breaking
/// change this build genuinely does not implement.
fn refuse_future_envelope(item: &OfflineQueueItem) -> Result<(), CoreError> {
    if item.v > SYNC_ENVELOPE_VERSION {
        return Err(CoreError::Validation {
            field: "v",
            message: format!(
                "unsupported sync envelope version {} (this build speaks v{}); \
                 quarantining for requeue after upgrade",
                item.v, SYNC_ENVELOPE_VERSION
            ),
        });
    }
    Ok(())
}

/// Extract the settings change an item carries, if any (SYNC-10).
///
/// Called only on the successful-apply path of
/// [`SyncQueue::apply_remote_atomic_full`]. The apply arm parses the same
/// `SettingsUpdatePayload` before it can succeed, so this re-parse can
/// never diverge from what was applied — it only exists to surface the
/// changed key and originating terminal for `SettingsUpdated`.
/// Normalise an item's `created_at` to the UTC millisecond shape the
/// settings origin stamp compares lexicographically (G3.3). Producer
/// shapes are RFC 3339 (any offset) and the SQLite naive shape (read
/// as UTC, matching `refuse_implausible_created_at`); anything else is
/// a permanent refusal, like the payment/refund timestamp gates. A
/// stamp beyond the future clock-skew tolerance refuses here too:
/// this stamp IS the settings LWW comparison, so a far-future one
/// would win against every legitimate later write forever. Both
/// dispatchers stamp through `settings_stamp_for`, so the gate
/// cannot drift between them.
fn normalised_stamp(created_at: &str) -> Result<String, CoreError> {
    refuse_far_future_created_at(created_at)?;
    let trimmed = created_at.trim();
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Ok(parsed
            .with_timezone(&chrono::Utc)
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string());
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Ok(parsed.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string());
        }
    }
    Err(CoreError::Validation {
        field: "created_at",
        message: format!("created_at is not a producer timestamp: {created_at:?}"),
    })
}

/// The origin stamp to present for a settings item, by key class.
///
/// An admitted key stamps through [`normalised_stamp`] — garbage and
/// far-future stamps refuse there, as they must. A REFUSED hazard
/// key is warn-and-consume: the policy funnel returns before any
/// write, so the stamp is never stored and must not be validated
/// either — validating it quarantined hazard items carrying a
/// garbage or far-future `created_at` behind the pull anchor,
/// instead of consuming them like every other refused key (the
/// value gate above already splits exactly this way). The empty
/// stamp is unreachable in storage: `remote_sync_admits` is the
/// same predicate the funnel asks.
fn settings_stamp_for(item: &OfflineQueueItem, key: &str) -> Result<String, CoreError> {
    if remote_sync_admits(key) {
        normalised_stamp(&item.created_at)
    } else {
        Ok(String::default())
    }
}

fn settings_change_of(
    conn: &rusqlite::Connection,
    item: &OfflineQueueItem,
) -> Option<(String, String)> {
    if item.action != "settings.update" && item.action != "settings.change" {
        return None;
    }
    let payload: SettingsUpdatePayload = serde_json::from_str(&item.payload).ok()?;
    // A refused key was never applied, so it must not be reported as a change:
    // the daemon publishes `SettingsUpdated` from this and the UI would refetch
    // a value that the ingest gate deliberately did not write.
    if !remote_sync_admits(&payload.key) {
        return None;
    }
    // G3.3: a stale write that lost to the stored stamp changed
    // nothing, so it must not publish a change. The stored stamp is
    // this item's exactly when its write landed.
    let stamp = normalised_stamp(&item.created_at).ok()?;
    match Settings::origin_stamp(conn, &payload.key) {
        Ok(Some((created_at, terminal_id)))
            if created_at == stamp && terminal_id == payload.terminal_id =>
        {
            Some((payload.key, payload.terminal_id))
        }
        // No stamp stored (unmigrated fixture): the write landed
        // unstamped, as before G3.3.
        Ok(None) => Some((payload.key, payload.terminal_id)),
        _ => None,
    }
}

/// The sku a `product.deleted` payload names, or a refusal.
///
/// The producer always sends `sku`, so a missing, empty, non-string,
/// whitespace-padded, or control-bearing value is payload drift,
/// not a deletion that is already satisfied. Padding matters: ` TEA ` names no stored
/// row, so the absent-tolerant call site would receipt the delete
/// while the product stayed sellable.
/// Refusing (permanent `Validation`, quarantined on first failure)
/// keeps the item visible in the dead-letter queue; silently consuming
/// it would receipt the delivery and leave the product sellable here
/// with no trace. A sku naming a product this terminal never had is
/// still a benign no-op at the call sites.
///
/// The blank/padded/control verdict is the foundation identity
/// seam's strict-control trimmed form, used as a verdict only --
/// the payload spelling is returned verbatim, never repaired. A
/// spaced SKU (`TEA 1`) is a producer-mintable identity (the
/// product door trims and keeps the interior), so this extractor
/// must not take the strict classification that refuses every
/// interior whitespace; an interior control is garbled material
/// no producer mints and names no stored row, exactly like
/// padding.
fn product_delete_sku(payload: &Value) -> Result<&str, CoreError> {
    match payload["sku"].as_str() {
        Some(sku)
            if trimmed_identity_strict_control(Some(sku.to_string())).as_deref() == Some(sku) =>
        {
            Ok(sku)
        }
        _ => Err(CoreError::Validation {
            field: "payload",
            message: "invalid pull payload: product.deleted requires a non-empty sku".to_string(),
        }),
    }
}

/// The identity a `customer.erased` payload names, or a refusal.
///
/// The producer always sends `customer_id` and its `erased_at` stamp,
/// so a missing/empty/non-string/whitespace-padded or
/// control-bearing id is payload drift, not an erasure that is already satisfied — refusing
/// (permanent `Validation`) keeps the item visible instead of
/// receipting a tombstone that scrubbed nothing (` cust-1 ` names no
/// stored row, and the absent-tolerant call site would call that
/// satisfied). A missing stamp falls back to the item's own
/// `created_at` (the enqueue instant, milliseconds after the scrub);
/// a present-but-unreadable or far-future stamp refuses for the same
/// reason the id does, instead of landing verbatim as the row's
/// `erased_at`/`updated_at`. Either stamp is normalised to the UTC
/// millisecond shape the producer emits. An id naming a customer
/// this terminal never had is still a benign no-op at the call
/// sites.
fn customer_erasure_identity<'a>(
    payload: &'a Value,
    item: &'a OfflineQueueItem,
) -> Result<(&'a str, Cow<'a, str>), CoreError> {
    let customer_id = match payload["customer_id"].as_str() {
        Some(id)
            if trimmed_identity_strict_control(Some(id.to_string())).as_deref() == Some(id) =>
        {
            id
        }
        _ => {
            return Err(CoreError::Validation {
                field: "payload",
                message: "invalid pull payload: customer.erased requires a non-empty customer_id"
                    .to_string(),
            });
        }
    };
    let erased_at = match payload.get("erased_at") {
        None | Some(Value::Null) => {
            Cow::Owned(normalised_stamp(&item.created_at).map_err(|_| {
                CoreError::Validation {
                    field: "payload",
                    message: "invalid pull payload: customer.erased item created_at is not a \
                          producer timestamp"
                        .to_string(),
                }
            })?)
        }
        Some(Value::String(stamp)) if !stamp.trim().is_empty() => {
            Cow::Owned(normalised_stamp(stamp).map_err(|_| {
                CoreError::Validation {
                    field: "payload",
                    message: "invalid pull payload: customer.erased erased_at is not a producer \
                          timestamp"
                        .to_string(),
                }
            })?)
        }
        Some(_) => {
            return Err(CoreError::Validation {
                field: "payload",
                message:
                    "invalid pull payload: customer.erased erased_at must be a non-empty string"
                        .to_string(),
            });
        }
    };
    Ok((customer_id, erased_at))
}

/// The sku a `product.created` payload names, or a refusal.
///
/// A missing, non-string, or empty sku names nothing, and a
/// whitespace-PADDED one names a product that does not exist: it would
/// land verbatim as a distinct row no sale, scan, or deletion naming
/// the real sku can match, while the real product never arrives and
/// the delivery receipts as applied. No producer pads an identity it
/// minted, so padding is payload drift, exactly like the padded
/// identities the other pull arms refuse. Both dispatchers parse this
/// arm out of an untyped payload, so both go through here.
///
/// The blank/padded verdict is the foundation identity seam's
/// trimmed form, used as a verdict only -- the payload spelling is
/// returned verbatim, never repaired. A spaced SKU (`TEA 1`) is a
/// producer-mintable identity (the product door trims and keeps the
/// interior), so this extractor must not take the strict
/// classification that refuses every interior whitespace.
fn product_created_sku(payload: &Value) -> Result<&str, CoreError> {
    let sku = payload["sku"].as_str().unwrap_or("");
    refuse_empty_identity("sku", sku)?;
    Ok(sku)
}

/// An optional string field of a `product.created` payload, or a refusal.
///
/// Absent and JSON null both mean "not carried" — the producer serializes
/// its `Option` fields as null, and `product_type` is legitimately absent
/// on every payload. A present non-string value is payload drift:
/// reading it as absent would silently drop the category/barcode (or skip
/// the product-type comparison) and receipt the loss as success.
fn optional_payload_str<'a>(
    payload: &'a Value,
    field: &'static str,
) -> Result<Option<&'a str>, CoreError> {
    match payload.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => {
            // Present-but-empty names nothing: an empty category_id/barcode
            // would land as a real identity value on the product row. A
            // whitespace-padded or interior-control value is the same
            // drift one step on: it lands verbatim as an identity no
            // reader exact-matches (an orphaned category, a barcode no
            // scan matches, a product_type no comparison recognises),
            // receipted as applied -- or, for category_id, fails the
            // foreign key as a transient Db error that burns retries
            // instead of quarantining. The shared identity gate every
            // other pull arm uses decides; hand-rolled trim checks
            // here let interior controls through.
            refuse_empty_identity(field, value)?;
            Ok(Some(value))
        }
        Some(_) => Err(CoreError::Validation {
            field: "payload",
            message: format!(
                "invalid pull payload: product.created {field} must be a string or null"
            ),
        }),
    }
}

impl Default for SyncQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "queue_payload_tests.rs"]
mod payload_tests;

#[cfg(test)]
#[path = "sync_client_divergence_tests.rs"]
mod divergence_tests;
