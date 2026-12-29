//! Terminal Management — register, list, update, ping, delete terminals.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 6)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: clean CRUD + HMAC binding signature for tamper detection; terminal_secret stored plaintext (acceptable local-POS threat model, same note as COR-17 — revisit for cloud sync)
next: none | perf: N/A
*/

use foundation::identity::{classify_identity, trimmed_identity_strict_control};
use rusqlite::{OptionalExtension, Result as DbResult, params};

use crate::Terminal;
use crate::db::receipt_code::{EntityIndexKind, format_base62_index};
use crate::downgrade::QuotaDimension;
use crate::error::CoreError;
use crate::subscription::SubscriptionTier;

use super::Store;

impl Store<'_> {
    /// List all registered terminals.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if a stored identity is
    /// inexact and [`CoreError::Db`] if the database query fails.
    pub fn list_terminals(&self) -> Result<Vec<Terminal>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, device_id, terminal_secret, is_active,
                    last_seen_at, metadata, created_at, updated_at
             FROM terminals ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], Self::row_to_terminal)?;
        rows.map(|r| exact_stored_terminal(r?)).collect()
    }

    /// Get a terminal by id.
    ///
    /// A well-formed id naming no row returns `Ok(None)`. A blank,
    /// whitespace-padded, or control-bearing id is refused instead:
    /// mint doors refuse such identities, so a row carrying one is
    /// legacy/mirrored material, and resolving it would hand every
    /// blank-id caller the same shared terminal identity — secret
    /// included. Interior plain space stays allowed so a stored
    /// legacy id carrying one can still exact-match. Same refusal
    /// shape as the modules-terminal lookup.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] for an inexact id or stored
    /// identity and [`CoreError::Db`] if the database query fails.
    pub fn get_terminal(&self, id: &str) -> Result<Option<Terminal>, CoreError> {
        self.terminal_by("id", id)
    }

    /// Get a terminal by device_id.
    ///
    /// Same inexact-identity refusal as [`Store::get_terminal`]: a
    /// blank/padded/control device identity must never resolve the
    /// shared legacy row (secret included) that carries one.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] for an inexact `device_id`
    /// or stored identity and [`CoreError::Db`] on query failure.
    pub fn get_terminal_by_device_id(
        &self,
        device_id: &str,
    ) -> Result<Option<Terminal>, CoreError> {
        self.terminal_by("device_id", device_id)
    }

    /// One exact-identity terminal projection by the named column
    /// (`id` or `device_id`, the only callers): the claimed identity
    /// and the stored row both refuse inexact spellings, so the two
    /// lookup doors cannot drift apart.
    fn terminal_by(
        &self,
        column: &'static str,
        value: &str,
    ) -> Result<Option<Terminal>, CoreError> {
        refuse_inexact_terminal_identity(column, value)?;
        let sql = format!(
            "SELECT id, name, device_id, terminal_secret, is_active,
                    last_seen_at, metadata, created_at, updated_at
             FROM terminals WHERE {column} = ?1"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        projected_terminal(stmt.query_row(params![value], Self::row_to_terminal))
    }

    /// Resolve the `terminals.id` ROW id behind an identity string a session
    /// may carry.
    ///
    /// Two different values are both called "terminal id" in this codebase,
    /// and dependent tables key on one while sessions carry the other:
    /// `terminals.id` is the row's UUID ([`Terminal::new`]) and is what
    /// dependent foreign keys store, whereas a session's `terminal_id` is the
    /// DEVICE identity the renderer derived from the `get_device_id` command
    /// (the machine's hostname) — `create_session` persists that verbatim.
    /// The two coincide only by accident, so a dependent read that queries the
    /// raw session value matches no row at all, and does so silently.
    ///
    /// Either form resolves. `None` means the device has no terminal row in
    /// `tenant_id`, and therefore no dependent rows either — there is
    /// deliberately no "hand the input back unchanged" fallback, because a
    /// value that cannot resolve is a value that cannot match a foreign key.
    /// The id form is matched first (`ORDER BY (id = ?2) DESC`): an id always
    /// beats another row's `device_id`, and ids are what dependents store.
    ///
    /// Tenant-scoped to agree with the writers that fan out against this table:
    /// resolving a terminal another tenant owns would hand the caller an id
    /// whose dependent rows cannot exist.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] for a padded/control
    /// `tenant_id` or identity, or a stored row whose id/`device_id`
    /// is inexact (the projection doors refuse that row, so resolving
    /// it would hand back a usable identity they withhold), and
    /// [`CoreError::Db`] if the database query fails. A blank identity
    /// stays the absent spelling and resolves to `None`.
    pub fn resolve_terminal_row_id(
        &self,
        tenant_id: &str,
        identity: &str,
    ) -> Result<Option<String>, CoreError> {
        if identity.trim().is_empty() {
            return Ok(None);
        }
        refuse_inexact_terminal_identity("tenant_id", tenant_id)?;
        refuse_inexact_terminal_identity("identity", identity)?;
        let mut stmt = self.conn.prepare(
            "SELECT id, device_id FROM terminals
             WHERE tenant_id = ?1 AND (id = ?2 OR device_id = ?2)
             ORDER BY (id = ?2) DESC
             LIMIT 1",
        )?;
        let result = stmt.query_row(params![tenant_id, identity], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        });
        match result {
            Ok((id, device_id)) => {
                refuse_inexact_terminal_identity("id", &id)?;
                refuse_inexact_terminal_identity("device_id", &device_id)?;
                Ok(Some(id))
            }
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The location a terminal is bound to, if any.
    ///
    /// `list_terminals`/`get_terminal` deliberately project the terminal's
    /// display fields only, so the binding has to be read by name when a caller
    /// needs it (the memo fan-out targets Location Memos through it).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] for an inexact `id`, stored
    /// `device_id`, or stored bound location, and [`CoreError::Db`]
    /// if the database query fails.
    pub fn get_terminal_bound_location(&self, id: &str) -> Result<Option<String>, CoreError> {
        refuse_inexact_terminal_identity("id", id)?;
        let found: Option<(Option<String>, String)> = self
            .conn
            .query_row(
                "SELECT bound_location_id, device_id FROM terminals WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((bound, device_id)) = found else {
            return Ok(None);
        };
        refuse_inexact_terminal_identity("device_id", &device_id)?;
        if let Some(bound) = &bound {
            refuse_inexact_terminal_identity("bound_location_id", bound)?;
        }
        Ok(bound)
    }

    /// Make a terminal that was registered in ANOTHER database addressable to
    /// the tables here that key on `terminals.id` — the memo fan-out and the
    /// memo display read.
    ///
    /// Terminal registration has two homes: `register_terminal_scoped` writes
    /// the row into the per-store database (`store-<id>.sqlite`), while the
    /// MultiTerminal auto-register path writes it into this (global) one. The
    /// memo tables live here and `memo_recipients.terminal_id` carries an
    /// enforced FK to `terminals(id)`, so a memo can only be delivered to a
    /// terminal this table holds a row for — and the recipient's read resolves
    /// through this table too, which is why the mirror is what makes both ends
    /// agree instead of merely one.
    ///
    /// Idempotent, and addressability is per DEVICE: a row already present for
    /// the id, or for the device identity, makes this a no-op — if the device is
    /// already known here under another id, that row is the one delivery must
    /// use, because the session carries the device identity, not the id.
    ///
    /// Deliberately NOT a general terminal re-home: it writes only what delivery
    /// and the read have to agree on (id, device identity, name, activity,
    /// metadata, own tenant, and the location binding Location Memos target). No
    /// `terminal_secret` rides along — a credential belongs to the database that
    /// minted it. Returns whether it inserted.
    ///
    /// On an existing row it refreshes the location binding and nothing else.
    /// That refresh is what makes a Location Memo deliverable at all: the row
    /// delivery resolves may already have been mirrored (the sync bootstrap
    /// mirrors the device before any location is known), and a Location Memo
    /// fans out through `bound_location_id` — so a row that was mirrored without
    /// one could never be bound later and every publish to it refused with no
    /// recipients. `COALESCE` keeps a caller that does not know a location yet
    /// (passing `None`) from wiping a binding that is already there.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the source id,
    /// `device_id`, `tenant_id` or bound location is blank, padded or
    /// control-bearing — a blank device identity would match and
    /// re-bind the shared legacy row, a blank id would mint the
    /// mirror blank callers resolve through, and a padded tenant
    /// would mint a phantom mirror no exact tenant claim resolves
    /// whose device UNIQUE blocks the correct mirror — if the row
    /// already covering the device or id belongs to another tenant
    /// or carries an inexact stored identity (rebinding it would
    /// steal that tenant's binding while this tenant's resolve still
    /// finds no row), and [`CoreError::Db`] if the query fails.
    pub fn ensure_terminal_addressable(
        &self,
        source: &Terminal,
        tenant_id: &str,
        bound_location_id: Option<&str>,
    ) -> Result<bool, CoreError> {
        refuse_inexact_terminal_identity("id", &source.id)?;
        refuse_inexact_terminal_identity("device_id", &source.device_id)?;
        refuse_inexact_terminal_identity("tenant_id", tenant_id)?;
        bound_location_id
            .map(|bound| refuse_inexact_terminal_identity("bound_location_id", bound))
            .transpose()?;
        let tx = self.conn.unchecked_transaction()?;
        // TERMINAL-LOOKUP-AMBIGUOUS-OR-01: the two arms can match
        // DIFFERENT rows — a device re-registered under a new id is
        // exactly that — so a bare `OR ... LIMIT 1` let SQLite pick
        // whichever row its scan reached first and the binding could
        // land on another device's terminal. The ORDER BY is what
        // disambiguates, in the order the doc above states: the
        // DEVICE identity first (it is what the session carries),
        // the id only when no row owns that device — the same
        // device-first ordering `resolve_terminal_row_id` uses for
        // its id arm.
        let existing: Option<(String, String, String)> = tx
            .query_row(
                "SELECT id, device_id, tenant_id FROM terminals
                 WHERE device_id = ?1 OR id = ?2
                 ORDER BY (device_id = ?1) DESC LIMIT 1",
                params![source.device_id, source.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        if let Some((row_id, device_id, row_tenant)) = existing {
            refuse_inexact_terminal_identity("id", &row_id)?;
            refuse_inexact_terminal_identity("device_id", &device_id)?;
            if row_tenant != tenant_id {
                let message = "terminal row belongs to another tenant".into();
                return Err(CoreError::Validation {
                    field: "tenant_id",
                    message,
                });
            }
            tx.execute(
                "UPDATE terminals SET
                    bound_location_id = COALESCE(?1, bound_location_id),
                    updated_at = ?2
                 WHERE id = ?3",
                params![bound_location_id, now, row_id],
            )?;
            tx.commit()?;
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active,
                                    last_seen_at, metadata, created_at, updated_at,
                                    tenant_id, bound_location_id)
             VALUES (?1, ?2, ?3, NULL, ?4, NULL, ?5, ?6, ?6, ?7, ?8)",
            params![
                source.id,
                source.name,
                source.device_id,
                i64::from(source.is_active),
                source.metadata,
                now,
                tenant_id,
                bound_location_id,
            ],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Enforce the subscription tier's terminal/register limit before registering
    /// a new terminal.
    ///
    /// When the tier's `max_pos_instances()` cap is reached, returns
    /// [`QuotaError::RegisterLimit`](crate::subscription::QuotaError::RegisterLimit). Unlimited tiers (`None`) pass.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SubscriptionLimitExceeded`] when the tier's
    /// register cap would be exceeded, and [`CoreError::Db`] if a database
    /// query fails.
    pub fn enforce_terminal_quota(&self, tier: &SubscriptionTier) -> Result<(), CoreError> {
        // W4-S1: decision centralized in `quota_gate`; same limit source
        // (`max_pos_instances`), same count, same `RegisterLimit` error.
        self.enforce_creation_quota(QuotaDimension::PosRegisters, tier)
    }

    /// Count all registered terminals in the store.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn count_terminals(&self) -> Result<i64, CoreError> {
        let sql = "SELECT COUNT(*) FROM terminals";
        Ok(self.conn.query_row(sql, [], |r| r.get(0))?)
    }

    /// Register a new terminal.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if id, name or `device_id` is
    /// blank, padded or control-bearing; [`CoreError::SubscriptionLimitExceeded`]
    /// if an armed register quota cap is exceeded; [`CoreError::Db`] on failure.
    pub fn create_terminal(&self, terminal: &Terminal) -> Result<(), CoreError> {
        // Exact only: a padded device_id would persist beside the real
        // one (UNIQUE sees two spellings; boot/binding lookups trim the
        // candidate and exact-match, so the padded row is a phantom and
        // the duplicate-device guard is bypassed), and a control spelling
        // is garbled material no mint door produces. The seam's strict-
        // control trim must round-trip; interior spaces (display name,
        // hostname-style device id) are part of the value and kept, so
        // every identity the mint doors produce can be stored exactly.
        refuse_inexact_terminal_identities(terminal)?;
        // W7-B: the write moved into a transaction so the armed quota verdict
        // (armed by enforce_terminal_quota through the central gate) can be
        // re-checked against the row it just inserted, atomically. Post-insert
        // veto rather than a pre-insert count, because under WAL a pre-insert
        // count reads only this connection snapshot: current > limit here is the
        // same predicate the pre-tx gate applied (current >= limit before its own
        // insert), which is what closes the race where two concurrent
        // registrations both pass at limit-1. An un-armed Store (a programmatic
        // create, the pre-auth provisioning path) keeps the legacy un-gated
        // behaviour — no arm, no veto.
        let tx = self.conn.unchecked_transaction()?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let index_id =
            self.allocate_entity_index(&tx, "default", EntityIndexKind::Terminal, &now)?;
        tx.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active,
                                    last_seen_at, metadata, created_at, updated_at, index_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                terminal.id,
                terminal.name,
                terminal.device_id,
                present_terminal_secret(terminal.terminal_secret.as_deref()),
                i64::from(terminal.is_active),
                terminal.last_seen_at,
                terminal.metadata,
                terminal.created_at,
                terminal.updated_at,
                index_id,
            ],
        )?;
        let tier = self.take_armed_quota(QuotaDimension::PosRegisters);
        if let Some(limit) = tier
            .as_ref()
            .and_then(|t| QuotaDimension::PosRegisters.limit_for(t))
        {
            let current: i64 = tx.query_row("SELECT COUNT(*) FROM terminals", [], |r| r.get(0))?;
            if current > limit {
                tx.rollback()?;
                return Err(crate::subscription::QuotaError::RegisterLimit {
                    tier: tier.as_ref().map(|t| t.name().into()).unwrap_or_default(),
                    limit,
                    current: current - 1,
                }
                .into());
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Read a terminal's index id (1..=14,776,335).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] for an inexact `terminal_id`
    /// or stored `device_id`, and [`CoreError::Db`] on query failure.
    pub fn get_terminal_index_id(&self, terminal_id: &str) -> Result<Option<i64>, CoreError> {
        refuse_inexact_terminal_identity("id", terminal_id)?;
        let found: Option<(Option<i64>, String)> = self
            .conn
            .query_row(
                "SELECT index_id, device_id FROM terminals WHERE id = ?1",
                params![terminal_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((index_id, device_id)) = found else {
            return Ok(None);
        };
        refuse_inexact_terminal_identity("device_id", &device_id)?;
        Ok(index_id)
    }

    /// Read a terminal's Base62 code (e.g. "01", "02", "100").
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_terminal_code(&self, terminal_id: &str) -> Result<Option<String>, CoreError> {
        let index = self.get_terminal_index_id(terminal_id)?;
        Ok(index.map(format_base62_index))
    }

    /// Update an existing terminal.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if id, name or `device_id` is
    /// blank, padded or control-bearing (the same exact guard as
    /// [`Store::create_terminal`]), [`CoreError::NotFound`] if no terminal
    /// has `terminal.id`, and [`CoreError::Db`] on database failure.
    pub fn update_terminal(&self, terminal: &Terminal) -> Result<(), CoreError> {
        // The update door must not write what the create door refuses: a
        // padded device_id would replace the real identity with a phantom
        // spelling exact-match lookups cannot resolve, and a blank/control
        // name or id is garbled material no mint door produces.
        refuse_inexact_terminal_identities(terminal)?;
        let affected = self.conn.execute(
            "UPDATE terminals SET name = ?1, device_id = ?2, terminal_secret = ?3,
                                   is_active = ?4, last_seen_at = ?5, metadata = ?6,
                                   updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?7",
            params![
                terminal.name,
                terminal.device_id,
                present_terminal_secret(terminal.terminal_secret.as_deref()),
                i64::from(terminal.is_active),
                terminal.last_seen_at,
                terminal.metadata,
                terminal.id,
            ],
        )?;
        terminal_write_result(affected, &terminal.id)
    }

    /// Update a terminal's last_seen_at timestamp.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no terminal has `id`, and
    /// [`CoreError::Db`] on database failure.
    pub fn ping_terminal(&self, id: &str) -> Result<(), CoreError> {
        self.terminal_id_write(
            "UPDATE terminals SET last_seen_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                                   updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
            id,
        )
    }

    /// Delete a terminal by id.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no terminal has `id`, and
    /// [`CoreError::Db`] on database failure.
    pub fn delete_terminal(&self, id: &str) -> Result<(), CoreError> {
        self.terminal_id_write("DELETE FROM terminals WHERE id = ?1", id)
    }

    /// Update a terminal's device binding (store + instance).
    ///
    /// Also stores the HMAC signature for tamper detection.
    /// `store_id` must exist in `locations` (enforced by FK).
    /// `instance_id` is a logical reference validated at boot.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if any identity is blank or
    /// carries whitespace/control characters, [`CoreError::NotFound`] if
    /// no terminal has `terminal_id`, and [`CoreError::Db`] on database
    /// failure (including a foreign-key violation when `bound_store_id`
    /// names no location).
    pub fn update_terminal_binding(
        &self,
        terminal_id: &str,
        bound_store_id: &str,
        bound_instance_id: &str,
        binding_signature: &str,
    ) -> Result<(), CoreError> {
        // Every binding column is matched verbatim at boot, so classify
        // before SQL: a padded/blank/control spelling can never name the
        // terminal, store, instance or signature it almost spells, and
        // storing it would bind the terminal to a phantom.
        for (field, value) in [
            ("terminal_id", terminal_id),
            ("bound_store_id", bound_store_id),
            ("bound_instance_id", bound_instance_id),
            ("binding_signature", binding_signature),
        ] {
            classify_identity(value).map_err(|_| CoreError::Validation {
                field,
                message: format!(
                    "{field} must not be empty or contain whitespace/control characters"
                ),
            })?;
        }
        let affected = self.conn.execute(
            "UPDATE terminals SET
                bound_location_id = ?1,
                bound_instance_id = ?2,
                binding_signature = ?3,
                updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?4",
            params![
                bound_store_id,
                bound_instance_id,
                binding_signature,
                terminal_id
            ],
        )?;
        terminal_write_result(affected, terminal_id)
    }

    /// Read a terminal's device binding columns.
    ///
    /// Returns `(bound_store_id, bound_instance_id, binding_signature)`
    /// or `None` if the terminal has no binding.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] for an inexact `terminal_id`,
    /// stored `device_id`, or stored binding column (a blank binding
    /// pair would match a blank session claim, which compares
    /// store/instance only), [`CoreError::NotFound`] if no terminal
    /// has `terminal_id`, and [`CoreError::Db`] on database failure.
    pub fn get_terminal_binding(
        &self,
        terminal_id: &str,
    ) -> Result<Option<(String, String, String)>, CoreError> {
        refuse_inexact_terminal_identity("id", terminal_id)?;
        type BindingRow = (Option<String>, Option<String>, Option<String>, String);
        let found: Option<BindingRow> = self
            .conn
            .query_row(
                "SELECT bound_location_id, bound_instance_id, binding_signature, device_id
                 FROM terminals WHERE id = ?1",
                params![terminal_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((store, instance, sig, device_id)) = found else {
            return Err(CoreError::NotFound {
                entity: "terminal",
                id: terminal_id.to_owned(),
            });
        };
        refuse_inexact_terminal_identity("device_id", &device_id)?;
        match (store, instance, sig) {
            (Some(s), Some(i), Some(g)) => {
                for (field, value) in [
                    ("bound_location_id", &s),
                    ("bound_instance_id", &i),
                    ("binding_signature", &g),
                ] {
                    refuse_inexact_terminal_identity(field, value)?;
                }
                Ok(Some((s, i, g)))
            }
            _ => Ok(None),
        }
    }

    /// Clear a terminal's device binding (remove store+instance binding).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no terminal has `terminal_id`,
    /// and [`CoreError::Db`] on database failure.
    pub fn clear_terminal_binding(&self, terminal_id: &str) -> Result<(), CoreError> {
        self.terminal_id_write(
            "UPDATE terminals SET bound_location_id = NULL, bound_instance_id = NULL,
                    binding_signature = NULL,
                    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
            terminal_id,
        )
    }

    /// One id-keyed terminal write: no row touched is `NotFound`,
    /// identically for ping, delete and binding-clear.
    fn terminal_id_write(&self, sql: &str, id: &str) -> Result<(), CoreError> {
        terminal_write_result(self.conn.execute(sql, params![id])?, id)
    }

    fn row_to_terminal(row: &rusqlite::Row) -> DbResult<(Terminal, i64)> {
        let terminal = Terminal {
            id: row.get("id")?,
            name: row.get("name")?,
            device_id: row.get("device_id")?,
            // A blank stored secret is no secret (the modules-terminal
            // twin reads it absent): presenting Some("") would hand
            // callers an empty credential any blank presentation
            // matches. A padded real secret is exact credential
            // material and round-trips verbatim.
            terminal_secret: row
                .get::<_, Option<String>>("terminal_secret")?
                .filter(|secret| present_terminal_secret(Some(secret)).is_some()),
            is_active: row.get::<_, i64>("is_active")? == 1,
            last_seen_at: row.get("last_seen_at")?,
            metadata: row.get("metadata")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        };
        Ok((terminal, row.get("is_active")?))
    }
}

/// A terminal write that touched no row names a terminal that does
/// not exist; every id-keyed write door reports it identically.
fn terminal_write_result(affected: usize, id: &str) -> Result<(), CoreError> {
    (affected > 0)
        .then_some(())
        .ok_or_else(|| CoreError::NotFound {
            entity: "terminal",
            id: id.to_owned(),
        })
}

/// A blank secret is the absent/clear spelling, never a stored
/// credential: create/update land it as NULL so no door can mint the
/// empty credential the read doors refuse to present. A padded real
/// secret is exact material and is stored verbatim.
fn present_terminal_secret(secret: Option<&str>) -> Option<&str> {
    // The seam judges blankness; the exact spelling is what is kept.
    foundation::identity::trimmed_identity_ref(secret).and(secret)
}

/// The exact identity guard shared by the terminal create and update
/// doors: id, name and `device_id` must round-trip the strict-control
/// trim unchanged, so blank, padded and control spellings refuse while
/// interior spaces (display name, hostname-style device id) are kept.
fn refuse_inexact_terminal_identities(terminal: &Terminal) -> Result<(), CoreError> {
    [
        ("id", &terminal.id),
        ("name", &terminal.name),
        ("device_id", &terminal.device_id),
    ]
    .into_iter()
    .try_for_each(|(field, value)| refuse_inexact_terminal_identity(field, value))
}

/// One optional terminal projection: no row is `None`, a stored
/// inexact identity refuses, a database failure propagates.
fn projected_terminal(result: DbResult<(Terminal, i64)>) -> Result<Option<Terminal>, CoreError> {
    match result {
        Ok(t) => Ok(Some(exact_stored_terminal(t)?)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Stored rows project exact identities only: mint doors refuse
/// blank/padded/control id/`device_id`, so such a row is legacy
/// material whose projection (secret included) must refuse, as
/// must a stored `is_active` outside {0, 1} (CHECKed since 20261229;
/// `= 1` eligibility gates treat such a row as inactive).
fn exact_stored_terminal((terminal, is_active): (Terminal, i64)) -> Result<Terminal, CoreError> {
    refuse_inexact_terminal_identity("id", &terminal.id)?;
    refuse_inexact_terminal_identity("device_id", &terminal.device_id)?;
    let message = format!("terminal is_active must be 0 or 1, got {is_active}");
    let field = "is_active";
    matches!(is_active, 0 | 1)
        .then_some(terminal)
        .ok_or_else(|| CoreError::Validation { field, message })
}

/// One identity value must round-trip the seam's strict-control trim
/// exactly: blank, padded, or control-bearing spellings are refused,
/// interior plain space is part of the value and kept.
fn refuse_inexact_terminal_identity(field: &'static str, value: &str) -> Result<(), CoreError> {
    let message = format!("terminal {field} must be exact, not blank/padded/control");
    trimmed_identity_strict_control(Some(value.to_owned()))
        .is_some_and(|t| t == value)
        .then_some(())
        .ok_or_else(|| CoreError::Validation { field, message })
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "terminals_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "multi_terminal_tests.rs"]
mod multi_terminal_tests;
