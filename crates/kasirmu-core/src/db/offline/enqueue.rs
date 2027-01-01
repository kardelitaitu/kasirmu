//! Enqueue side of the offline queue: local mutations awaiting sync.
//!
//! Split out of `db/offline.rs` on 2026-09-28. These are the `enqueue_offline*`
//! family and the four `enqueue_*_outbox_in_tx` writers, which are how a local
//! mutation (sale, refund, void, payment, settings change) becomes a durable
//! queue row that the daemon later pushes.
//!
//! Invariant: the `*_in_tx` variants take the caller's transaction and must
//! never commit — they exist so the queue row is written in the SAME transaction
//! as the mutation it describes, which is what makes the outbox crash-safe.

use foundation::identity::classify_identity;
use rusqlite::{OptionalExtension, params};

use crate::db::Store;
use crate::error::CoreError;
use crate::offline::OfflineQueueItem;
use crate::offline::OfflineQueueStatus;
use crate::offline::SyncPriority;

use super::{currency_str, enqueue_origin, log_degraded};

// ── Hoisted SQL ───────────────────────────────────────────────────────
//
// `offline_queue` grows with every local mutation until sync drains it, and
// these two probes run on EVERY enqueue (dedup) and every sale completion
// (outbox), so a lost index seek here is paid on the hot local-write path.
// Their SQL is hoisted to `pub` constants for the same reason as
// `DAILY_REVENUE_SQL` (`db/reports/revenue.rs`): the query-plan probe
// (`tests/integration/query_plan_probe.rs`) is a SEPARATE crate, so it can
// only import `pub` items, and a probe that holds its own COPY of a query
// stays green when the real one is reshaped back into the scanning form.
// `db/offline.rs` re-exports them next to the queue listers.
//
// Purely textual: each method prepares exactly the string it did before, and
// the continuation indentation inside each literal is the original one - the
// text is relocated, not re-indented. Each literal spans lines, so each
// constant carries `#[rustfmt::skip]`: rustfmt re-indents a multi-line
// literal's continuation lines, which would silently rewrite the text under
// test (see the note on `LIST_AUDIT_ENTRIES_SQL` in `db/audit.rs`).

/// `Store::enqueue_offline_dedup`: the idempotency check that stops the same
/// `(action, payload)` being queued twice by a retry or a cross-terminal
/// propagation.
///
/// `#[rustfmt::skip]` is load-bearing: rustfmt would re-indent the literal's
/// continuation line and change the text the product prepares.
#[rustfmt::skip]
pub const OFFLINE_ENQUEUE_DEDUP_PROBE_SQL: &str = "SELECT EXISTS(SELECT 1 FROM offline_queue
              WHERE status = 'pending' AND action = ?1 AND payload = ?2)";

/// `Store::has_pending_outbox_row_for_sale`, fast path: an indexed point
/// probe on `sale_id` (O-M04, covering index `idx_offline_queue_sale_pending`).
///
/// `#[rustfmt::skip]` for the same reason as [`OFFLINE_ENQUEUE_DEDUP_PROBE_SQL`].
#[rustfmt::skip]
pub const OFFLINE_OUTBOX_PROBE_SQL: &str = "SELECT EXISTS(SELECT 1 FROM offline_queue
              WHERE sale_id = ?1 AND status = 'pending' AND action = ?2)";

/// `Store::has_pending_outbox_row_for_sale`, legacy fallback: the same probe
/// for pre-migration rows whose `sale_id` is NULL, matched inside the payload.
///
/// `#[rustfmt::skip]` for the same reason as [`OFFLINE_ENQUEUE_DEDUP_PROBE_SQL`].
#[rustfmt::skip]
pub const OFFLINE_OUTBOX_LEGACY_FALLBACK_SQL: &str = "SELECT EXISTS(SELECT 1 FROM offline_queue
              WHERE sale_id IS NULL AND status = 'pending' AND action = ?1 AND instr(payload, ?2) > 0)";

/// Validate an enqueue `action` + `payload` pair and return the
/// payload canonicalised (object keys sorted recursively, numbers
/// in one spelling per value, array order preserved — array order
/// is meaning).
///
/// `action` must be a bare name the dispatcher could match verbatim:
/// non-empty, starting alphanumeric, then alphanumerics, `.`, `_` or
/// `-`. Whitespace-padded or punctuated actions are unknown actions
/// wearing a known one's clothes. `payload` must parse as a JSON
/// object; every producer writes objects and every pull arm parses
/// objects, so a scalar, array or unparseable payload is drift that
/// would only dead-letter after a round-trip to the server.
///
/// This is the ONE door policy for the offline queue: every core
/// `enqueue_offline*` door applies it, and the sync-side
/// `SyncQueue::enqueue*` doors call it too, so the two layers cannot
/// drift into accepting different shapes. A garbage item accepted at
/// enqueue rides to the server, is rejected there, and lands in
/// push-side `failed`, which has no requeue path; refusing here
/// makes the caller's bug visible at the call site instead. The
/// canonicalised payload is what gets stored, so the stored bytes
/// name the effect, not one serialisation of it — which is also
/// what lets the dedup probe see a rebuilt payload as the same
/// effect.
///
/// # Errors
///
/// Returns [`CoreError::Validation`] naming `action` or `payload`.
pub fn validate_offline_enqueue(action: &str, payload: &str) -> Result<String, CoreError> {
    let mut chars = action.chars();
    let action_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && action
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !action_ok {
        return Err(CoreError::Validation {
            field: "action",
            message: format!("not a bare sync action name: {action:?}"),
        });
    }
    let value: serde_json::Value =
        serde_json::from_str(payload).map_err(|e| CoreError::Validation {
            field: "payload",
            message: format!("payload is not valid JSON: {e}"),
        })?;
    if !value.is_object() {
        return Err(CoreError::Validation {
            field: "payload",
            message: "payload must be a JSON object".to_string(),
        });
    }
    let mut canonical = String::with_capacity(payload.len());
    write_canonical_json(&value, &mut canonical);
    Ok(canonical)
}

/// Validate an enqueue tenant stamp under the strict identity
/// classification (`foundation::identity::classify_identity`): the
/// stamp is matched verbatim when the queue is listed for a push, so
/// an empty, whitespace-carrying (padded or interior) or
/// control-carrying spelling (`""`, `" store-a"`, `"store a"`) names
/// a tenant no push ever lists for and strands silently. The stamp is
/// checked where it is applied rather than discovered at sync time.
///
/// # Errors
///
/// Returns [`CoreError::Validation`] naming `tenant_id`.
pub fn validate_offline_tenant_id(tenant_id: &str) -> Result<(), CoreError> {
    classify_identity(tenant_id).map_err(|_| CoreError::Validation {
        field: "tenant_id",
        message: format!("not a usable tenant id: {tenant_id:?}"),
    })
}

/// Serialise `value` with object keys sorted at every depth, so two
/// serialisations of the same JSON value produce the same bytes.
/// Written by hand rather than trusting `serde_json::Map` ordering,
/// which flips with the `preserve_order` feature another crate in
/// the workspace may unify in.
fn write_canonical_json(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_canonical_number(n, out),
        Value::String(s) => {
            out.push_str(&serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string()));
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".to_string()));
                out.push(':');
                write_canonical_json(&map[*key], out);
            }
            out.push('}');
        }
    }
}

/// One canonical spelling per numeric VALUE, mirroring the sync-side
/// merged-stock effect key (`write_canonical_number` in
/// platform/sync): integers verbatim (existing stored payloads stay
/// byte-identical), integral floats folded to the integer they equal
/// (`50.0`, `1e2`, `-0.0` -> `50`, `100`, `0`), non-integral floats in
/// serde_json shortest round-trip form. Without the fold a respelled
/// payload stored different bytes, the dedup probe missed, and the
/// same effect queued (and pushed) twice. The fold is exactness-
/// checked both ways, so a large integer and the nearest float stay
/// distinct identities.
fn write_canonical_number(number: &serde_json::Number, out: &mut String) {
    if let Some(int) = number.as_i64() {
        out.push_str(&int.to_string());
        return;
    }
    if let Some(uint) = number.as_u64() {
        out.push_str(&uint.to_string());
        return;
    }
    let Some(float) = number.as_f64() else {
        out.push_str(&number.to_string());
        return;
    };
    if float == 0.0 {
        out.push('0');
        return;
    }
    if float.fract() == 0.0 {
        if (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&float) {
            let int = float as i64;
            if int as f64 == float {
                out.push_str(&int.to_string());
                return;
            }
        }
        if (0.0..18_446_744_073_709_551_616.0).contains(&float) {
            let uint = float as u64;
            if uint as f64 == float {
                out.push_str(&uint.to_string());
                return;
            }
        }
    }
    out.push_str(&number.to_string());
}

impl Store<'_> {
    /// Enqueue a transaction for later sync (default tenant).
    pub fn enqueue_offline(
        &self,
        action: &str,
        payload: &str,
    ) -> Result<OfflineQueueItem, CoreError> {
        self.enqueue_offline_with_tenant(action, payload, "default")
    }

    /// Enqueue a transaction with dedup by action + payload.
    ///
    /// If a pending item with the same `action` and `payload` already
    /// exists, returns `Ok(None)` — no duplicate is created.
    /// Otherwise, enqueues normally and returns `Ok(Some(item))`.
    ///
    /// This prevents duplicate entries when the same sale completion,
    /// void, or adjustment is enqueued multiple times (e.g. due to
    /// network retry or cross-terminal propagation).
    pub fn enqueue_offline_dedup(
        &self,
        action: &str,
        payload: &str,
    ) -> Result<Option<OfflineQueueItem>, CoreError> {
        // Same door policy as every enqueue: refuse garbage, and
        // probe with the canonical bytes the store writes, so a
        // payload rebuilt in another key order still dedups.
        let canonical = validate_offline_enqueue(action, payload)?;
        let exists: bool = match self.conn.query_row(
            OFFLINE_ENQUEUE_DEDUP_PROBE_SQL,
            params![action, canonical],
            |row| row.get(0),
        ) {
            Ok(v) => v,
            // COR-20: a failed dedup check falls through to a normal enqueue
            // (replay-safe), but the DB error must be visible.
            Err(e) => {
                log_degraded("enqueue_offline_dedup.exists", &e);
                false
            }
        };

        if exists {
            return Ok(None);
        }
        self.enqueue_offline(action, &canonical).map(Some)
    }

    /// Re-enqueue an EXISTING queue item, preserving the row identity the
    /// caller already holds.
    ///
    /// Why this is not `enqueue_offline*({action, payload})`: the conflict
    /// resolver (`platform/sync/src/conflict.rs` `resolve_stock_crdt`) builds a
    /// merged winner that deliberately carries the local row's identity — the id
    /// it minted, the tenant the delta belongs to, the `max(local, remote)`
    /// retry ceiling (conflict.rs:167) and the originating terminal. The plain
    /// enqueue helpers build a FRESH row: a second uuid, tenant `"default"`,
    /// `retry_count` 0. A CRDT merge that keeps conflicting would therefore
    /// acquire a new server-side identity every cycle, reset the retry bound to
    /// zero (so the bound never engages) and re-enqueue a multi-store delta under
    /// the wrong tenant. This helper persists the caller's item as given, so the
    /// merge path keeps the guarantee the durable outbox (ADR #6) rests on:
    /// re-sending the SAME row id is what makes a replay idempotent.
    ///
    /// Status is forced to `Pending`: the item is being handed back to the queue
    /// for another push attempt, and a re-enqueued winner must be pushable. Every
    /// other field (id, action, payload, tenant, priority, `retry_count`, origin,
    /// `created_at`) is written verbatim.
    ///
    /// The subscription writability gate is enforced for the item's OWN tenant,
    /// not a hardcoded one — a store-a delta is refused when store-a is past its
    /// offline grace period.
    pub fn enqueue_offline_preserving_item(
        &self,
        item: &OfflineQueueItem,
    ) -> Result<OfflineQueueItem, CoreError> {
        // Identity is preserved verbatim; the door policy is not
        // waived for it. A merged winner carrying a padded action, a
        // non-object payload or an unusable tenant would strand or
        // dead-letter exactly like a fresh garbage enqueue, so it
        // refuses here where the resolver can see it. The payload is
        // stored canonicalised like every other door.
        let canonical = validate_offline_enqueue(&item.action, &item.payload)?;
        validate_offline_tenant_id(&item.tenant_id)?;
        self.enforce_pos_writable_for_tenant(&item.tenant_id)?;

        let mut stored = item.clone();
        stored.payload = canonical;
        stored.status = OfflineQueueStatus::Pending;
        stored.synced_at = None;
        self.conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority, origin_terminal_id, v)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![stored.id, stored.action, stored.payload, stored.status.as_stored_str(), stored.retry_count, stored.last_error, stored.created_at, stored.synced_at, stored.tenant_id, stored.priority as i32, stored.origin_terminal_id, i64::from(stored.v)],
        )?;
        Ok(stored)
    }

    /// Enqueue a transaction for later sync, scoped to the given tenant.
    pub fn enqueue_offline_with_tenant(
        &self,
        action: &str,
        payload: &str,
        tenant_id: &str,
    ) -> Result<OfflineQueueItem, CoreError> {
        self.enqueue_offline_inner(action, payload, tenant_id, SyncPriority::Normal)
    }

    /// Enqueue a transaction with a specific sync priority (P-2).
    pub fn enqueue_offline_priority(
        &self,
        action: &str,
        payload: &str,
        priority: SyncPriority,
    ) -> Result<OfflineQueueItem, CoreError> {
        self.enqueue_offline_inner(action, payload, "default", priority)
    }

    /// Enqueue a transaction scoped to a tenant with a specific priority.
    ///
    /// OFF-09: this is the combined tenant + priority entry point so the
    /// command boundary can preserve both multi-store isolation and the
    /// P-2 priority tier in a single call.
    pub fn enqueue_offline_scoped(
        &self,
        action: &str,
        payload: &str,
        tenant_id: &str,
        priority: SyncPriority,
    ) -> Result<OfflineQueueItem, CoreError> {
        self.enqueue_offline_inner(action, payload, tenant_id, priority)
    }

    /// Enqueue a `settings.update` sync item for a local settings write,
    /// superseding any still-pending items for the same key in the same
    /// tenant (SYNC-10).
    ///
    /// The payload matches `SettingsUpdatePayload` (`key`/`value`/`terminal_id`)
    /// so the sync apply side can parse it. Items are Low priority —
    /// settings are low-frequency and the conflict resolver treats
    /// `settings.*` as version-LWW. Ordering is ENQUEUE-THEN-SUPERSEDE: an
    /// enqueue failure leaves the older pending items intact (pre-supersede
    /// behavior), while a supersede failure degrades to a duplicate pair
    /// that the replay-safe apply side already handles — never a lost update.
    pub fn enqueue_settings_update_superseding(
        &self,
        key: &str,
        value: &str,
        terminal_id: &str,
        tenant_id: &str,
    ) -> Result<(), CoreError> {
        let payload = serde_json::json!({
            "key": key,
            "value": value,
            "terminal_id": terminal_id,
        });
        let fresh = self.enqueue_offline_scoped(
            "settings.update",
            &payload.to_string(),
            tenant_id,
            SyncPriority::Low,
        )?;
        // G3.3: align the stored winning stamp with the wire stamp.
        // The local set stamped itself a few milliseconds before this
        // item was minted; peers will store the ITEM's created_at, so
        // the originator must hold that same stamp or a write landing
        // between the two instants would win here and lose there.
        // Best-effort on an unmigrated fixture database (no stamp
        // columns): the enqueue above is the durable fact.
        let _ = self.conn.execute(
            "UPDATE settings SET origin_created_at = ?1, origin_terminal_id = ?2 WHERE key = ?3",
            params![fresh.created_at, terminal_id, key],
        );
        // Supersede older pending items for the SAME key AND SAME
        // terminal, exempting the item just created — it IS the newest
        // intent. The terminal filter keeps the supersede per-terminal:
        // terminal A's re-save must never cancel terminal B's still-pending
        // save for the same key (version-LWW attributes per terminal).
        // Malformed payloads are skipped defensively.
        let pending = self.list_pending_offline_for_tenant(tenant_id)?;
        for item in pending {
            if item.id == fresh.id || item.action != "settings.update" {
                continue;
            }
            let v: serde_json::Value = serde_json::from_str(&item.payload).unwrap_or_default();
            if v["key"].as_str() == Some(key) && v["terminal_id"].as_str() == Some(terminal_id) {
                self.delete_offline_item_for_tenant(&item.id, tenant_id)?;
            }
        }
        Ok(())
    }

    fn enqueue_offline_inner(
        &self,
        action: &str,
        payload: &str,
        tenant_id: &str,
        priority: SyncPriority,
    ) -> Result<OfflineQueueItem, CoreError> {
        let canonical = validate_offline_enqueue(action, payload)?;
        validate_offline_tenant_id(tenant_id)?;
        // Enforce subscription offline grace period / read-only lock.
        // Once the offline grace period expires, transactions cannot be enqueued.
        self.enforce_pos_writable_for_tenant(tenant_id)?;

        let mut item = OfflineQueueItem::with_tenant(action, &canonical, tenant_id);
        item.priority = priority;
        item.origin_terminal_id = enqueue_origin(self.conn)?;
        self.conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority, origin_terminal_id, sale_id, v)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![item.id, item.action, item.payload, item.status.as_stored_str(), item.retry_count, item.last_error, item.created_at, item.synced_at, item.tenant_id, item.priority as i32, item.origin_terminal_id, item.sale_id, i64::from(item.v)],
        )?;
        Ok(item)
    }

    /// OUTBOX PRIMITIVE: write the queue row inside a CALLER-OWNED
    /// transaction, so the row is committed or rolled back together with the
    /// business write it describes.
    ///
    /// Why it exists: sync for sales is outbox-only - push reads
    /// `list_pending_offline` and nothing else, and there is no
    /// reconciliation sweep anywhere in the tree (every sweep found is
    /// session/memo expiry, audit retention or a cloud prune, and
    /// `payment_settlements.rs:9` says "stubs until the reconciliation job
    /// is implemented"). An enqueue that runs AFTER the sale commits - today
    /// it runs in an event handler on a SEPARATE connection
    /// (`platform/startup/src/lib.rs:112`), because the bus is in-process and
    /// the settlement's DB lock is already dropped - can be lost forever by a
    /// crash or a handler error in that window. `event_bus.rs:259-267` logs a
    /// handler Err and continues and `:268-281` catches a handler panic and
    /// continues, so the loss is silent; and it is invisible to the operator,
    /// because the queue screen reports pending / synced / failed /
    /// oldest-pending and a sale that was never enqueued contributes to none
    /// of them.
    ///
    /// Tenant is a REQUIRED argument on purpose. `enqueue_offline_priority`
    /// hardcodes `"default"` while the `SaleCompleted` event carries a
    /// `store_id`, so a multi-store caller that reaches for the priority
    /// helper enqueues another store's sale under `"default"` - a real
    /// pre-existing bug, found here and NOT fixed here because its callers are
    /// outside this change. This helper cannot be called that way by accident.
    ///
    /// Deliberately does NOT call `enforce_pos_writable_for_tenant`: the
    /// settlement path already enforced it on its own transaction
    /// (`sales_lifecycle.rs:176`), and re-checking through `self.conn` here
    /// would read outside the very transaction whose atomicity is the point.
    pub fn enqueue_offline_in_tx(
        tx: &rusqlite::Transaction<'_>,
        action: &str,
        payload: &str,
        tenant_id: &str,
        priority: SyncPriority,
    ) -> Result<OfflineQueueItem, CoreError> {
        Self::enqueue_offline_in_tx_with_sale_id(tx, action, payload, tenant_id, priority, None)
    }

    /// Variant of `enqueue_offline_in_tx` that records the indexed `sale_id` (O-M04).
    pub fn enqueue_offline_in_tx_with_sale_id(
        tx: &rusqlite::Transaction<'_>,
        action: &str,
        payload: &str,
        tenant_id: &str,
        priority: SyncPriority,
        sale_id: Option<&str>,
    ) -> Result<OfflineQueueItem, CoreError> {
        // The outbox writers pass fixed actions and `json!` objects,
        // so this only fires on a caller bug — and firing rolls the
        // settlement back visibly instead of committing a sale whose
        // sync row can never push.
        let canonical = validate_offline_enqueue(action, payload)?;
        validate_offline_tenant_id(tenant_id)?;
        let mut item = OfflineQueueItem::with_tenant(action, &canonical, tenant_id);
        item.priority = priority;
        item.sale_id = sale_id.map(str::to_string);
        // C3 S5a: same origin stamp as the non-transactional lane. This is the
        // lane the sale settlement uses, so a miss here would leave the gate
        // dormant for exactly the mutation the double deduction was seen on.
        item.origin_terminal_id = enqueue_origin(tx)?;
        tx.execute(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority, origin_terminal_id, sale_id, v)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![item.id, item.action, item.payload, item.status.as_stored_str(), item.retry_count, item.last_error, item.created_at, item.synced_at, item.tenant_id, item.priority as i32, item.origin_terminal_id, item.sale_id, i64::from(item.v)],
        )?;
        Ok(item)
    }

    /// OUTBOX: write this sale's `complete_sale` row inside the settlement
    /// transaction, so the sync row and the sale are one atomic unit.
    ///
    /// Position is deliberate: the doors call this AFTER the sale row and its
    /// lines are written but BEFORE the payment inserts, so a failure later in
    /// the same transaction (a UNIQUE collision on `payments.idempotency_key`,
    /// say) takes the outbox row down with the sale. Placed just before
    /// `tx.commit()` it would be equally atomic but untestable - nothing can
    /// fail after it - so the earlier seat buys a real rollback proof.
    ///
    /// Tenant comes from the sale row, not from a literal: the queue is read
    /// per tenant and `enqueue_offline_priority` hardcodes "default".
    ///
    /// The payload is the ENRICHED `complete_sale` shape
    /// (`Sale::complete_sale_sync_payload`, ARCH-01 D-A): the legacy thin
    /// keys plus `payment_method`, the sale's `created_at`, and — when
    /// the sale's fields prove the money identity — the
    /// subtotal/tax/discount/tip/service block the cloud materializer
    /// re-derives exactly. `SaleSyncEnqueuer` (the legacy lane) still
    /// emits the thin shape; both parse on every apply side, which is
    /// why the guard keys on the sale id and not on the string.
    ///
    /// Currency comes from the sale's typed `Currency`, canonicalised
    /// by `currency_str` at this producer — parity with the refund
    /// producer (`7a18d19a6`). There is no caller-supplied `&str`
    /// spelling to copy verbatim, and garbage bytes refuse here,
    /// rolling the settlement back, instead of dead-lettering on
    /// every other terminal.
    pub fn enqueue_sale_outbox_in_tx(
        tx: &rusqlite::Transaction<'_>,
        sale: &crate::Sale,
    ) -> Result<(), CoreError> {
        let (tenant_id, store_id): (String, Option<String>) = tx.query_row(
            "SELECT COALESCE(tenant_id, 'default'), store_id FROM sales WHERE id = ?1",
            params![sale.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let location_id = store_id.or_else(|| {
            tx.query_row(
                "SELECT id FROM locations WHERE is_primary = 1 LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
        });
        let market_profile = location_id
            .as_deref()
            .and_then(|loc_id| crate::regional::load_active_market_profile(tx, loc_id).ok());

        let currency = currency_str(sale.currency, "currency")?;
        let mut payload_map = sale.complete_sale_sync_payload(&currency);
        if let Some(profile) = market_profile {
            payload_map["market_profile"] =
                serde_json::to_value(profile).unwrap_or(serde_json::Value::Null);
        }
        let payload = payload_map.to_string();
        Self::enqueue_offline_in_tx_with_sale_id(
            tx,
            "complete_sale",
            &payload,
            &tenant_id,
            SyncPriority::Critical,
            Some(&sale.id),
        )?;
        Ok(())
    }

    /// OUTBOX: write a refund's `refund_sale` row inside the refund
    /// transaction, so the sync row and the refund are one atomic unit.
    ///
    /// Position is deliberate: `create_refund` calls this AFTER the refunds
    /// header and its lines are written but BEFORE the stock credit, so a
    /// failure later in the same transaction (a line whose `sale_line_id` is
    /// absent from `deduction_locations`, say) takes the outbox row down with
    /// the refund. Placed just before `tx.commit()` it would be equally atomic
    /// but untestable - nothing can fail after it - so the earlier seat buys a
    /// real rollback proof.
    ///
    /// Tenant comes from the SALE row, not from `refunds.tenant_id`: the
    /// column exists (migration 20260827) but `create_refund` never sets it,
    /// so it reads 'default' for every refund this path writes. Reading it
    /// would file a multi-store refund under 'default' - the exact bug the
    /// sale helper's tenant argument exists to avoid.
    ///
    /// The payload is SHAPED like the one the pull-side arm parses
    /// (`platform/sync/src/queue.rs` `RefundPayload`: id / `sale_id` /
    /// `total_minor` / currency / reason / note / `processed_by` / `created_at` /
    /// lines with the same eight line keys), so the applier cannot tell this
    /// writer from any other. The refund `id` is the identity the arm is
    /// idempotent on (`refunds.id` is its own durable row), so it is carried
    /// verbatim. No origin field: `enqueue_offline_in_tx` stamps it.
    pub fn enqueue_refund_outbox_in_tx(
        tx: &rusqlite::Transaction<'_>,
        refund: &crate::Refund,
    ) -> Result<(), CoreError> {
        let tenant_id: String = tx.query_row(
            "SELECT COALESCE(tenant_id, 'default') FROM sales WHERE id = ?1",
            params![refund.sale_id],
            |row| row.get(0),
        )?;
        // Fail-closed on a malformed currency, exactly as `create_refund` does
        // before it writes the row: a payload the applier cannot read is a
        // dead-lettered refund, not a silent one.
        let currency = currency_str(refund.total.currency, "currency")?;
        let mut lines = Vec::with_capacity(refund.lines.len());
        for line in &refund.lines {
            lines.push(serde_json::json!({
                "id": line.id,
                "sale_line_id": line.sale_line_id,
                "sku": line.sku,
                "qty": line.qty,
                "unit_minor": line.unit_price.minor_units,
                "line_minor": line.line_total.minor_units,
                "currency": currency_str(line.unit_price.currency, "refund_line.currency")?,
                "created_at": line.created_at,
            }));
        }
        let payload = serde_json::json!({
            "id": refund.id,
            "sale_id": refund.sale_id,
            "total_minor": refund.total.minor_units,
            "currency": currency,
            "reason": refund.reason,
            "note": refund.note,
            "processed_by": refund.processed_by,
            "created_at": refund.created_at,
            "lines": lines,
        })
        .to_string();
        Self::enqueue_offline_in_tx_with_sale_id(
            tx,
            "refund_sale",
            &payload,
            &tenant_id,
            SyncPriority::Critical,
            Some(&refund.sale_id),
        )?;
        Ok(())
    }

    /// OUTBOX: write a void's `void_sale` row inside the void transaction.
    ///
    /// A void's whole effect is the sale's own status, so the payload carries
    /// nothing but the sale id the pull-side arm compare-and-sets on - and
    /// that id is also the arm's identity (`sale:<id>:void`). Tenant comes
    /// from the sale row, same as the settlement helper.
    pub fn enqueue_void_sale_outbox_in_tx(
        tx: &rusqlite::Transaction<'_>,
        sale_id: &str,
    ) -> Result<(), CoreError> {
        let tenant_id: String = tx.query_row(
            "SELECT COALESCE(tenant_id, 'default') FROM sales WHERE id = ?1",
            params![sale_id],
            |row| row.get(0),
        )?;
        let payload = serde_json::json!({ "sale_id": sale_id }).to_string();
        Self::enqueue_offline_in_tx_with_sale_id(
            tx,
            "void_sale",
            &payload,
            &tenant_id,
            SyncPriority::Critical,
            Some(sale_id),
        )?;
        Ok(())
    }

    /// OUTBOX: write one `payment.recorded` row per payment split, inside the
    /// settlement transaction, immediately after that split's INSERT.
    ///
    /// Per-split, not one row for the sale: the pull-side arm inserts ONE
    /// `payments` row per item and probes that row's own identity, so a single
    /// item carrying several tenders could not be replayed idempotently.
    ///
    /// The identity the arm probes is `idempotency_key` when the originator
    /// minted one (`idx_payments_idempotency_key` is UNIQUE, so a re-sent
    /// tender is the same tender whatever id it arrives under) and
    /// `payments.id` otherwise - both are carried, the key only when present.
    ///
    /// Tenant comes from the sale row: `payments` has no tenant column.
    ///
    /// Currency arrives as the typed `Currency` and is canonicalised
    /// by `currency_str` at this producer — parity with the refund
    /// producer (`7a18d19a6`); garbage bytes refuse here instead of
    /// dead-lettering downstream.
    pub fn enqueue_payment_recorded_outbox_in_tx(
        tx: &rusqlite::Transaction<'_>,
        payment_id: &str,
        sale_id: &str,
        split: &crate::PaymentSplitArg,
        currency: crate::money::Currency,
        created_at: &str,
    ) -> Result<(), CoreError> {
        let tenant_id: String = tx.query_row(
            "SELECT COALESCE(tenant_id, 'default') FROM sales WHERE id = ?1",
            params![sale_id],
            |row| row.get(0),
        )?;
        let payload = serde_json::json!({
            "id": payment_id,
            "sale_id": sale_id,
            "method": split.method,
            "amount_minor": split.amount_minor,
            "currency": currency_str(currency, "currency")?,
            "created_at": created_at,
            "gateway_reference": split.gateway_reference,
            "gateway_status": split.gateway_status,
            "gateway_response": split.gateway_response,
            "idempotency_key": split.idempotency_key,
        })
        .to_string();
        Self::enqueue_offline_in_tx_with_sale_id(
            tx,
            "payment.recorded",
            &payload,
            &tenant_id,
            SyncPriority::Critical,
            Some(sale_id),
        )?;
        Ok(())
    }

    /// OUTBOX: does a still-pending row for this action already exist for
    /// THIS SALE?
    ///
    /// Uses an indexed point probe on `sale_id` (O-M04) hitting the covering
    /// index `idx_offline_queue_sale_pending` in O(log N) point seek, with a
    /// backward-compatible fallback for legacy rows without a populated `sale_id`.
    pub fn has_pending_outbox_row_for_sale(
        &self,
        action: &str,
        sale_id: &str,
    ) -> Result<bool, CoreError> {
        // Fast path: point probe on the indexed sale_id column using the covering
        // index idx_offline_queue_sale_pending (O(log N) point seek, 0 backlog scans).
        let exists: bool =
            self.conn
                .query_row(OFFLINE_OUTBOX_PROBE_SQL, params![sale_id, action], |row| {
                    row.get(0)
                })?;
        if exists {
            return Ok(true);
        }

        // Backward compatibility fallback: legacy pre-migration rows where sale_id IS NULL.
        let needle = format!("\"sale_id\":\"{sale_id}\"");
        let legacy_exists: bool = self.conn.query_row(
            OFFLINE_OUTBOX_LEGACY_FALLBACK_SQL,
            params![action, needle],
            |row| row.get(0),
        )?;
        Ok(legacy_exists)
    }
}
