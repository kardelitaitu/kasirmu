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

use rusqlite::params;

use super::Store;
use crate::db::receipt_code::{EntityIndexKind, format_base62_index};
use crate::downgrade::QuotaDimension;
use crate::subscription::SubscriptionTier;
use crate::{CoreError, LocationProfile};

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
        let currency = profile
            .currency
            .trim()
            .parse::<crate::Currency>()
            .map_err(|_| CoreError::Validation {
                field: "currency",
                message: format!(
                    "currency must be a 3-letter ISO-4217 code, got {:?}",
                    profile.currency.trim()
                ),
            })?;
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
                currency.to_string(),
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
        let currency = currency
            .trim()
            .parse::<crate::Currency>()
            .map_err(|_| CoreError::Validation {
                field: "currency",
                message: format!(
                    "currency must be a 3-letter ISO-4217 code, got {:?}",
                    currency.trim()
                ),
            })?
            .to_string();
        let (old_currency, old_timezone): (String, String) = self
            .conn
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
            crate::regional::verify_regional_mutation_allowed(self.conn, id)?;
        }

        let affected = self.conn.execute(
            "UPDATE locations SET name = ?1, address = ?2, tax_id = ?3,
             currency = ?4, timezone = ?5, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?6",
            params![name, address, tax_id, currency, timezone, id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound {
                entity: "location_profile",
                id: id.to_owned(),
            });
        }
        self.get_location_profile(id)?
            .ok_or_else(|| CoreError::NotFound {
                entity: "location_profile",
                id: id.to_owned(),
            })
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
        let deleted = self
            .conn
            .execute("DELETE FROM locations WHERE id = ?1", params![id]);
        if let Err(rusqlite::Error::SqliteFailure(e, _)) = &deleted
            && e.code == rusqlite::ErrorCode::ConstraintViolation
        {
            return Err(CoreError::Validation {
                field: "id".into(),
                message: format!(
                    "location {id} is still referenced and cannot be deleted; workspace \
                     instances, user access grants, memos, inventory or tax scopes pin it. \
                     Remove or reassign those rows first"
                ),
            });
        }
        deleted?;
        self.persist_over_quota_markers()?;
        Ok(())
    }

    /// Deprecated compatibility alias for list_locations.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    #[deprecated(note = "use list_locations")]
    pub fn list_store_profiles(&self) -> Result<Vec<LocationProfile>, CoreError> {
        self.list_locations()
    }

    /// Deprecated compatibility alias for get_location_profile.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    #[deprecated(note = "use get_location_profile")]
    pub fn get_store_profile(&self, id: &str) -> Result<Option<LocationProfile>, CoreError> {
        self.get_location_profile(id)
    }

    /// Deprecated compatibility alias for get_primary_location.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    #[deprecated(note = "use get_primary_location")]
    pub fn get_primary_store(&self) -> Result<Option<LocationProfile>, CoreError> {
        self.get_primary_location()
    }

    /// Deprecated compatibility alias for count_locations.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    #[deprecated(note = "use count_locations")]
    pub fn count_store_profiles(&self) -> Result<i64, CoreError> {
        self.count_locations()
    }

    /// Deprecated compatibility alias for enforce_location_quota.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SubscriptionLimitExceeded`] when the tier's
    /// location cap would be exceeded, and [`CoreError::Db`] if a database
    /// query fails.
    #[deprecated(note = "use enforce_location_quota")]
    pub fn enforce_store_quota(&self, tier: &SubscriptionTier) -> Result<(), CoreError> {
        self.enforce_location_quota(tier)
    }

    /// Deprecated compatibility alias for create_location_profile.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SubscriptionLimitExceeded`] if an armed
    /// location quota cap is exceeded, and [`CoreError::Db`] on database
    /// failure.
    #[deprecated(note = "use create_location_profile")]
    pub fn create_store_profile(
        &self,
        profile: &LocationProfile,
    ) -> Result<LocationProfile, CoreError> {
        self.create_location_profile(profile)
    }

    /// Deprecated compatibility alias for update_location_profile.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if `currency` is not a 3-letter
    /// ISO-4217 code or a cashier shift is still open at the location;
    /// [`CoreError::NotFound`] if no location has `id`; and
    /// [`CoreError::Db`] on database failure.
    #[deprecated(note = "use update_location_profile")]
    pub fn update_store_profile(
        &self,
        id: &str,
        name: &str,
        address: &str,
        tax_id: &str,
        currency: &str,
        timezone: &str,
    ) -> Result<LocationProfile, CoreError> {
        self.update_location_profile(id, name, address, tax_id, currency, timezone)
    }

    /// Deprecated compatibility alias for set_primary_location.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no location has `id`, and
    /// [`CoreError::Db`] on database failure.
    #[deprecated(note = "use set_primary_location")]
    pub fn set_primary_store(&self, id: &str) -> Result<LocationProfile, CoreError> {
        self.set_primary_location(id)
    }

    /// Deprecated compatibility alias for delete_location_profile.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the location is the primary
    /// one, [`CoreError::NotFound`] if no location has `id`, and
    /// [`CoreError::Db`] on database failure.
    #[deprecated(note = "use delete_location_profile")]
    pub fn delete_store_profile(&self, id: &str) -> Result<(), CoreError> {
        self.delete_location_profile(id)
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
            is_primary: is_primary_int != 0,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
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
