//! Location-profile CRUD — list, get, create, update, set-primary.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 6)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: primary-invariant swap in tx with rollback on 0-rows; primary undeletable; store quota enforced; NOTE: the timezone column exists here — reports (COR-21) never consult it
next: none | perf: N/A
*/
//!
//! Every deployment has exactly one primary location, created on first
//! startup by the `platform-startup` crate. Additional locations can be
//! added / removed via these methods.

use rusqlite::{OptionalExtension, params};

use super::Store;
use crate::db::receipt_code::{EntityIndexKind, format_base62_index};
use crate::downgrade::QuotaDimension;
use crate::subscription::SubscriptionTier;
use crate::{CoreError, LocationProfile, SyncPriority};

impl Store<'_> {
    /// List all location profiles ordered by `created_at`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_locations(&self) -> Result<Vec<LocationProfile>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at
             FROM locations ORDER BY is_primary DESC, created_at ASC",
        )?;
        let rows = stmt.query_map([], Self::row_to_location_profile)?;
        let mut profiles = Vec::new();
        for row in rows {
            profiles.push(row?);
        }
        Ok(profiles)
    }

    /// Get a single location profile by id.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_location_profile(&self, id: &str) -> Result<Option<LocationProfile>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at
             FROM locations WHERE id = ?1",
        )?;
        let mut rows = stmt.query_map(params![id], Self::row_to_location_profile)?;
        match rows.next() {
            Some(Ok(profile)) => Ok(Some(profile)),
            Some(Err(e)) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// Get the `legal_entity_id` of the entity a location belongs to
    /// (ADR #47 ruling 3's downward walk: a `legal_entity`-scoped
    /// assignment must cover every location whose row points at the
    /// assignment's entity).
    ///
    /// Returns `Ok(None)` when the location does not exist or carries no
    /// entity — callers treat both as deny (fail closed).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn location_legal_entity_id(&self, location_id: &str) -> Result<Option<String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT legal_entity_id FROM locations WHERE id = ?1")?;
        let mut rows =
            stmt.query_map(params![location_id], |row| row.get::<_, Option<String>>(0))?;
        match rows.next() {
            Some(Ok(entity)) => Ok(entity),
            Some(Err(e)) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// The location's normalized kitchen-ticket prefix (W2-A, D16
    /// micro-design): `None` when the cell is empty or the location does
    /// not exist, matching [`Self::location_legal_entity_id`]'s read
    /// shape — a missing row is a read miss, not an error.
    ///
    /// Normalization happens HERE, at the core boundary: surrounding
    /// whitespace is trimmed and the value is ASCII-uppercased, so
    /// `" kds-a "` and `"KDS-A"` are the SAME prefix — which is what
    /// makes the `(tenant_id, ticket_prefix)` partial unique index
    /// enforce duplicates of normalized values, not raw spellings.
    ///
    /// There is deliberately NO fallback: an empty prefix is "no prefix",
    /// never a walk up to the legal entity's statutory fiscal prefix — a
    /// fiscal re-registration must not retitle kitchen tickets (D16).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn location_ticket_prefix(&self, location_id: &str) -> Result<Option<String>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT ticket_prefix FROM locations WHERE id = ?1")?;
        let mut rows = stmt.query_map(params![location_id], |row| row.get::<_, String>(0))?;
        match rows.next() {
            Some(Ok(raw)) => Ok(normalize_ticket_prefix(&raw)),
            Some(Err(e)) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// Set (or clear) the location's ticket prefix.
    ///
    /// The value is normalized (trim + ASCII-uppercase) BEFORE the write so
    /// the `(tenant_id, ticket_prefix)` partial unique index enforces
    /// normalized uniqueness — storing raw spellings would let `" a "` and
    /// `"A"` coexist and render identically. An empty or whitespace-only
    /// argument clears the prefix (stored as `''`, the no-prefix sentinel).
    ///
    /// Returns `NotFound` when the id does not exist; a duplicate
    /// normalized prefix within the same tenant surfaces the index's
    /// unique violation as an error.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no location has `location_id`,
    /// and [`CoreError::Db`] on database failure (including a duplicate
    /// normalized prefix violating the unique index).
    pub fn set_location_ticket_prefix(
        &self,
        location_id: &str,
        prefix: &str,
    ) -> Result<(), CoreError> {
        let stored = normalize_ticket_prefix(prefix).unwrap_or_default();
        let affected = self.conn.execute(
            "UPDATE locations SET ticket_prefix = ?1,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?2",
            params![stored, location_id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound {
                entity: "location_profile",
                id: location_id.to_owned(),
            });
        }
        Ok(())
    }

    /// Get the primary location profile.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_primary_location(&self) -> Result<Option<LocationProfile>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at
             FROM locations WHERE is_primary = 1 LIMIT 1",
        )?;
        let mut rows = stmt.query_map([], Self::row_to_location_profile)?;
        match rows.next() {
            Some(Ok(profile)) => Ok(Some(profile)),
            Some(Err(e)) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// Count active (non-deleted) location profiles.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn count_locations(&self) -> Result<i64, CoreError> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM locations", [], |row| row.get(0))?;
        Ok(count)
    }

    /// Enforce the subscription tier's location-count limit before creating
    /// a new location profile (C1.2 — §9 pre-launch: prevents revenue
    /// leakage from unlimited multi-location usage on lower tiers).
    ///
    /// When the tier's `max_locations()` cap is reached, returns
    /// [`QuotaError::StoreLimit`](crate::subscription::QuotaError::StoreLimit). Unlimited tiers (`None`) pass.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SubscriptionLimitExceeded`] when the tier's
    /// location cap would be exceeded, and [`CoreError::Db`] if a database
    /// query fails.
    pub fn enforce_location_quota(&self, tier: &SubscriptionTier) -> Result<(), CoreError> {
        // W4-S1: decision centralized in `quota_gate`; same limit source
        // (`max_locations`), same org-wide count, same `StoreLimit` error.
        self.enforce_creation_quota(QuotaDimension::Locations, tier)
    }

    /// Create a new location profile.
    ///
    /// The new store will be **non-primary** by default. Use
    /// [`set_primary_location`](Self::set_primary_location) to promote it after
    /// creation.
    ///
    /// W4-S4: the quota decision rides INSIDE the insert transaction when the
    /// caller's pre-tx gate armed this Store ([`Self::enforce_location_quota`]
    /// does): the row goes in first, then the count is re-read under the same
    /// write lock — under WAL a count read BEFORE the insert only sees the
    /// pre-commit snapshot, so post-insert is the ordering that makes check
    /// and write atomic. Two concurrent IPC creates can no longer both pass at
    /// `current == limit - 1`: the loser's tx sees the winner's committed row
    /// and vetoes with the tier's legacy `StoreLimit` error (reported with
    /// the PRE-insert count, mirroring the gate's contract). Un-armed callers
    /// — programmatic seeds, imports, tests — keep the exact legacy un-gated
    /// behavior; quota policy stays at the gate layer.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SubscriptionLimitExceeded`] if an armed
    /// location quota cap is exceeded, and [`CoreError::Db`] on database
    /// failure.
    pub fn create_location_profile(
        &self,
        profile: &LocationProfile,
    ) -> Result<LocationProfile, CoreError> {
        // LOCATION-CREATE-CURRENCY-UNGATED-01: the third writer of
        // `locations.currency` — after `update_location_profile` (MSL-42) and
        // `provision_device` (MSL-43) — and the only one that skipped the
        // parser. The column is `TEXT NOT NULL` with no CHECK, so "US" was
        // persisted as the money context every report for that location reads.
        // Same parser as the other two doors so all three agree on the
        // vocabulary; a blank value is refused too, because this flat column
        // has no lower layer to inherit from (unlike the regional overrides).
        let currency = parse_location_currency(&profile.currency)?;
        let tx = self.conn.unchecked_transaction()?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let index_id =
            self.allocate_entity_index(&tx, "default", EntityIndexKind::Location, &now)?;
        tx.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at, index_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                profile.id,
                profile.name,
                profile.address,
                profile.tax_id,
                currency,
                profile.timezone,
                i32::from(profile.is_primary),
                profile.created_at,
                profile.updated_at,
                index_id,
            ],
        )?;
        // Authoritative in-tx re-check: current already includes the row just
        // written on THIS connection, so `current > limit` is exactly the
        // legacy `pre-insert current >= limit` predicate.
        let tier = self.take_armed_quota(QuotaDimension::Locations);
        if let Some(limit) = tier
            .as_ref()
            .and_then(|t| QuotaDimension::Locations.limit_for(t))
        {
            let current: i64 = tx.query_row("SELECT COUNT(*) FROM locations", [], |r| r.get(0))?;
            if current > limit {
                tx.rollback()?;
                return Err(crate::subscription::QuotaError::StoreLimit {
                    tier: tier.as_ref().map(|t| t.name().into()).unwrap_or_default(),
                    limit,
                    current: current - 1,
                }
                .into());
            }
        }
        // LOCATIONS-QUOTA-AXIS-INERT-01: the outbox row rides this tx, so a
        // quota veto above (or any later failure) rolls it back with the row.
        ensure_primary_location_queued_in_tx(&tx, &profile.id)?;
        enqueue_location_profile_in_tx(&tx, "location.created", &profile.id)?;
        tx.commit()?;
        Ok(profile.clone())
    }

    /// Read a location's index id (1..=14,776,335).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_location_index_id(&self, location_id: &str) -> Result<Option<i64>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT index_id FROM locations WHERE id = ?1")?;
        let result = stmt.query_row(params![location_id], |row| row.get(0));
        match result {
            Ok(idx) => Ok(idx),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Read a location's Base62 code (e.g. "01", "02", "100").
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_location_code(&self, location_id: &str) -> Result<Option<String>, CoreError> {
        let idx = self.get_location_index_id(location_id)?;
        Ok(idx.map(format_base62_index))
    }

    /// Update a store profile's mutable fields (name, address, tax_id, currency, timezone).
    ///
    /// Returns `NotFound` if the id does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if `currency` is not a 3-letter
    /// ISO-4217 code or a cashier shift is still open at the location;
    /// [`CoreError::NotFound`] if no location has `id`; and
    /// [`CoreError::Db`] on database failure.
    pub fn update_location_profile(
        &self,
        id: &str,
        name: &str,
        address: &str,
        tax_id: &str,
        currency: &str,
        timezone: &str,
    ) -> Result<LocationProfile, CoreError> {
        // MSL-42: validate + canonicalise the currency at the core boundary, via
        // `Currency`'s own parser — the same rule `update_regional_config_for_location`
        // reaches through `validate_regional_axis_value("currency", ..)`.
        //
        // This path wrote the column raw: no check here, and none at the bridge
        // either, whose `update_location_profile_scoped` validates the TIMEZONE
        // beside it but not the currency. The column is
        // `TEXT NOT NULL DEFAULT 'USD'` with no CHECK, and the UI offers a
        // free-text 3-char input (`maxLength={3}`) next to a preset-locked
        // timezone select — so "US" and "" are ordinary keystrokes, not crafted
        // calls. `regional_config_for_location` reads this column straight into
        // the Location layer, so a malformed code becomes a malformed money
        // context for the POS.
        //
        // Deliberately the PARSER rather than `validate_regional_axis_value`:
        // that helper returns `Ok("")` for blank, the "inherit at this scope"
        // sentinel — correct for the regional OVERRIDE columns
        // (`write_blank_clears_each_axis_to_inherit` pins that) and wrong for
        // this flat profile field, which has no lower layer to inherit from.
        // `Currency::from_str` already rejects a blank or wrong-length value
        // with the typed error below, so no separate blank check is needed.
        let currency = parse_location_currency(currency)?;
        let tx = self.conn.unchecked_transaction()?;
        let (old_currency, old_timezone): (String, String) = tx
            .query_row(
                "SELECT currency, timezone FROM locations WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|err| match err {
                rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound {
                    entity: "location_profile",
                    id: id.to_owned(),
                },
                other => CoreError::Db(other),
            })?;

        if old_currency != currency || old_timezone != timezone {
            crate::regional::verify_regional_mutation_allowed(&tx, id)?;
        }

        let affected = tx.execute(
            "UPDATE locations SET name = ?1, address = ?2, tax_id = ?3,
             currency = ?4, timezone = ?5, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?6",
            params![name, address, tax_id, currency, timezone, id],
        )?;
        if affected == 0 {
            tx.rollback()?;
            return Err(CoreError::NotFound {
                entity: "location_profile",
                id: id.to_owned(),
            });
        }
        ensure_primary_location_queued_in_tx(&tx, id)?;
        enqueue_location_profile_in_tx(&tx, "location.updated", id)?;
        let updated = tx.query_row(
            "SELECT id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at
             FROM locations WHERE id = ?1",
            params![id],
            Self::row_to_location_profile,
        )?;
        tx.commit()?;
        Ok(updated)
    }

    /// Promote a store to primary, demoting the current primary.
    ///
    /// Uses an explicit transaction so the `is_primary` invariant
    /// (exactly one row with `is_primary = 1`) is never violated.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no location has `id`, and
    /// [`CoreError::Db`] on database failure.
    pub fn set_primary_location(&self, id: &str) -> Result<LocationProfile, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        // Exact door: never launder a non-boolean stored flag into 1.
        let stored: Option<i32> = tx
            .query_row(
                "SELECT is_primary FROM locations WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(stored) = stored else {
            tx.rollback()?;
            return Err(CoreError::NotFound {
                entity: "location_profile",
                id: id.to_owned(),
            });
        };
        super::exact_bool("is_primary", i64::from(stored))?;
        // Demote the current primary.
        tx.execute(
            "UPDATE locations SET is_primary = 0 WHERE is_primary = 1",
            [],
        )?;
        // Promote the target.
        let affected = tx.execute(
            "UPDATE locations SET is_primary = 1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
            params![id],
        )?;
        if affected == 0 {
            tx.rollback()?;
            return Err(CoreError::NotFound {
                entity: "location_profile",
                id: id.to_owned(),
            });
        }
        tx.commit()?;
        self.get_location_profile(id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "location_profile",
                id: id.to_owned(),
            })
    }

    /// Delete a location profile. The primary location cannot be deleted.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the location is the primary
    /// one, [`CoreError::NotFound`] if no location has `id`, and
    /// [`CoreError::Db`] on database failure.
    pub fn delete_location_profile(&self, id: &str) -> Result<(), CoreError> {
        // Prevent deleting the primary location.
        if let Some(profile) = self.get_location_profile(id)? {
            if profile.is_primary {
                return Err(CoreError::Validation {
                    field: "id",
                    message: "cannot delete the primary location".into(),
                });
            }
        } else {
            return Err(CoreError::NotFound {
                entity: "location_profile",
                id: id.to_owned(),
            });
        }
        // LOC-DELETE-RAW-FK-REFUSAL-01: the RESTRICT constraints that protect
        // a location in use are correct — `workspace_instances`, user access
        // grants, memos, inventory, stock movements and tax scopes all pin it —
        // but the bare DELETE surfaced their refusal as
        // `CoreError::Db("FOREIGN KEY constraint failed")`, a storage fault that
        // names neither the location nor the remedy. COR-23 closed exactly this
        // shape for customers; this is the locations door, and two tests had
        // been PINNING the raw error as expected behaviour, which is how it
        // survived.
        let tx = self.conn.unchecked_transaction()?;
        ensure_primary_location_queued_in_tx(&tx, id)?;
        let deleted = tx.execute("DELETE FROM locations WHERE id = ?1", params![id]);
        if let Err(rusqlite::Error::SqliteFailure(e, _)) = &deleted
            && e.code == rusqlite::ErrorCode::ConstraintViolation
        {
            tx.rollback()?;
            return Err(location_delete_refusal(id));
        }
        deleted?;
        Store::enqueue_offline_in_tx(
            &tx,
            "location.deleted",
            &serde_json::json!({ "id": id }).to_string(),
            "default",
            SyncPriority::Normal,
        )?;
        tx.commit()?;
        self.persist_over_quota_markers()?;
        Ok(())
    }
    /// Pull-side applier for `location.created` / `location.updated`: insert
    /// or update the profile by id inside the caller's transaction (the sync
    /// applier owns the tx so the row and its queue receipt commit together).
    /// Returns `true` when the row was written, `false` when the monotonic
    /// `updated_at` guard made it a no-op (stale or replayed item — a replay
    /// must be harmless, not an error that wedges the pull anchor).
    ///
    /// Primary policy: a remote profile NEVER demotes the local primary, and
    /// a remote `is_primary` is stored only when no local primary exists
    /// (else stored as `0`) — each terminal keeps its own primary; the flag
    /// in the payload describes the ORIGIN terminal. Deliberately enqueues
    /// nothing: echoing an applied row back into the queue would loop.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] for an empty id or a malformed
    /// currency (same parser as the local writers), and [`CoreError::Db`] on
    /// database failure.
    pub fn upsert_location_profile_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        profile: &LocationProfile,
    ) -> Result<bool, CoreError> {
        if profile.id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "id",
                message: "location id must not be empty".into(),
            });
        }
        let currency = parse_location_currency(&profile.currency)?;
        let existing: Option<(i32, String)> = tx
            .query_row(
                "SELECT is_primary, updated_at FROM locations WHERE id = ?1",
                params![profile.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let primary_elsewhere: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM locations WHERE is_primary = 1 AND id <> ?1)",
            params![profile.id],
            |r| r.get(0),
        )?;
        if let Some((existing_primary, existing_updated)) = existing {
            // Exact door before staleness: refuse non-boolean stored
            // flags by name, never hide them behind Ok(false).
            let existing_is_primary = super::exact_bool("is_primary", i64::from(existing_primary))?;
            if !stamp_is_newer(&profile.updated_at, &existing_updated) {
                return Ok(false);
            }
            let is_primary = existing_is_primary || (profile.is_primary && !primary_elsewhere);
            tx.execute(
                "UPDATE locations SET name = ?1, address = ?2, tax_id = ?3,
                 currency = ?4, timezone = ?5, is_primary = ?6, updated_at = ?7
                 WHERE id = ?8",
                params![
                    profile.name,
                    profile.address,
                    profile.tax_id,
                    currency,
                    profile.timezone,
                    i32::from(is_primary),
                    profile.updated_at,
                    profile.id,
                ],
            )?;
        } else {
            let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let index_id =
                self.allocate_entity_index(tx, "default", EntityIndexKind::Location, &now)?;
            tx.execute(
                "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at, index_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    profile.id,
                    profile.name,
                    profile.address,
                    profile.tax_id,
                    currency,
                    profile.timezone,
                    i32::from(profile.is_primary && !primary_elsewhere),
                    profile.created_at,
                    profile.updated_at,
                    index_id,
                ],
            )?;
        }
        Ok(true)
    }

    /// Pull-side applier for `location.deleted`, inside the caller's
    /// transaction. Returns `true` when a row was deleted, `false` when the
    /// id was already gone (replay-safe). Deleting the local primary is
    /// refused with the same [`CoreError::Validation`] as the local door:
    /// the origin terminal could not have deleted ITS primary either, so a
    /// delete naming this terminal's primary is cross-terminal state this
    /// install must not silently lose its boot location to. Enqueues
    /// nothing (no echo loop).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the location is the primary or
    /// still referenced, and [`CoreError::Db`] on database failure.
    pub fn delete_location_profile_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: &str,
    ) -> Result<bool, CoreError> {
        let is_primary: Option<i32> = tx
            .query_row(
                "SELECT is_primary FROM locations WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(stored) = is_primary else {
            return Ok(false);
        };
        // Exact door: refuse non-boolean stored flags by name.
        if super::exact_bool("is_primary", i64::from(stored))? {
            return Err(CoreError::Validation {
                field: "id",
                message: "cannot delete the primary location".into(),
            });
        }
        let deleted = tx.execute("DELETE FROM locations WHERE id = ?1", params![id]);
        if let Err(rusqlite::Error::SqliteFailure(e, _)) = &deleted
            && e.code == rusqlite::ErrorCode::ConstraintViolation
        {
            return Err(location_delete_refusal(id));
        }
        deleted?;
        Ok(true)
    }

    // ── Row mapper ───────────────────────────────────────────────

    fn row_to_location_profile(row: &rusqlite::Row) -> rusqlite::Result<LocationProfile> {
        let is_primary_int: i32 = row.get("is_primary")?;
        Ok(LocationProfile {
            id: row.get("id")?,
            name: row.get("name")?,
            address: row.get("address")?,
            tax_id: row.get("tax_id")?,
            currency: row.get("currency")?,
            timezone: row.get("timezone")?,
            is_primary: super::exact_bool_row("is_primary", i64::from(is_primary_int))?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }
}

/// The one currency door for `locations.currency` writers in this module:
/// parse + canonicalise, refusing blank/malformed with a field-named error.
fn parse_location_currency(raw: &str) -> Result<String, CoreError> {
    raw.trim()
        .parse::<crate::Currency>()
        .map(|c| c.to_string())
        .map_err(|_| CoreError::Validation {
            field: "currency",
            message: format!(
                "currency must be a 3-letter ISO-4217 code, got {:?}",
                raw.trim()
            ),
        })
}

/// LOCATIONS-QUOTA-AXIS-INERT-01 producer: enqueue one `location.*` row for
/// the profile AS STORED (read back inside the caller's tx, so canonicalised
/// currency / stamped `updated_at` are what syncs). Payload is exactly the
/// `LocationProfile` fields — no `tenant_id` key (D9: the tenant is known at
/// the authenticated sync request, never stamped on the terminal) and no
/// version key. The queue row's own tenant column stays `"default"`, the
/// same stamp every other core producer uses.
pub(crate) fn enqueue_location_profile_in_tx(
    tx: &rusqlite::Transaction<'_>,
    action: &str,
    id: &str,
) -> Result<(), CoreError> {
    let profile = tx.query_row(
        "SELECT id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at
         FROM locations WHERE id = ?1",
        params![id],
        Store::row_to_location_profile,
    )?;
    let payload = serde_json::to_string(&profile).unwrap_or_default();
    Store::enqueue_offline_in_tx(tx, action, &payload, "default", SyncPriority::Normal)?;
    Ok(())
}

/// Backfill for installs whose primary was seeded (provisioning placeholder /
/// migration) before the location producer existed and so never emitted:
/// when any location mutation is enqueued, also enqueue `location.created`
/// for the current primary unless the queue already proves it was emitted —
/// a pending OR synced `location.created`/`location.updated` row for that id.
/// The queue is the durable record; there is no marker column to drift. A
/// `failed` row deliberately does not count, so the next mutation re-emits
/// (bounded by mutation frequency, and the apply side upserts, so a repeat
/// is harmless). The install placeholder row itself is never emitted: it is
/// demoted by provisioning and counting it would over-count every install.
fn ensure_primary_location_queued_in_tx(
    tx: &rusqlite::Transaction<'_>,
    exclude_id: &str,
) -> Result<(), CoreError> {
    let primary_id: Option<String> = tx
        .query_row(
            "SELECT id FROM locations WHERE is_primary = 1 LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(primary_id) = primary_id.filter(|id| id != exclude_id) else {
        return Ok(());
    };
    let queued: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM offline_queue
         WHERE action IN ('location.created', 'location.updated')
           AND status IN ('pending', 'synced')
           AND json_extract(payload, '$.id') = ?1)",
        params![primary_id],
        |r| r.get(0),
    )?;
    if queued {
        Ok(())
    } else {
        enqueue_location_profile_in_tx(tx, "location.created", &primary_id)
    }
}

/// The named refusal for deleting a still-referenced location (shared by the
/// local delete and the pull-side delete helper).
fn location_delete_refusal(id: &str) -> CoreError {
    CoreError::Validation {
        field: "id",
        message: format!(
            "location {id} is still referenced and cannot be deleted; workspace \
             instances, user access grants, memos, inventory or tax scopes pin it. \
             Remove or reassign those rows first"
        ),
    }
}

/// Is `remote` strictly newer than `local`? Both spellings in the wild are
/// parsed — RFC 3339 (producer payloads) and the SQLite `CURRENT_TIMESTAMP`
/// default a provisioned row carries (`YYYY-MM-DD HH:MM:SS`, UTC) — because
/// a raw string compare ranks every `T`-separated stamp after every
/// space-separated one on the same day. Unparseable stamps fall back to the
/// string order rather than erroring the pull.
fn stamp_is_newer(remote: &str, local: &str) -> bool {
    fn parse(raw: &str) -> Option<chrono::DateTime<chrono::Utc>> {
        chrono::DateTime::parse_from_rfc3339(raw)
            .map(|d| d.with_timezone(&chrono::Utc))
            .ok()
            .or_else(|| {
                chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f")
                    .ok()
                    .map(|n| n.and_utc())
            })
    }
    match (parse(remote), parse(local)) {
        (Some(r), Some(l)) => r > l,
        _ => remote > local,
    }
}

/// Canonical ticket-prefix form: trimmed, ASCII-uppercased, empty mapped to
/// `None` ("no prefix"). Shared by the reader and the writer so the
/// `(tenant_id, ticket_prefix)` partial unique index sees exactly one
/// spelling per tenant — the index can only enforce what the writer stores.
fn normalize_ticket_prefix(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_uppercase())
    }
}

#[cfg(test)]
#[path = "locations_tests.rs"]
mod tests;
