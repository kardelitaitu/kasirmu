//! Scoped tax-rate authoring and effective-rate resolution.
//!
//! The tax-separation P1 cluster: the scope/window model (`TaxRateScope`,
//! `TaxRateWindow`, `TaxRateScopeInfo`, `TaxSaleScope`), the scoped write
//! doors (`create_tax_rate_scoped` / `update_tax_rate_scoped`), the
//! Location → LegalEntity → Global resolver walk, the applicability filter
//! the sale path consults, and the private support types the walk reads
//! through. Plain rate-record CRUD lives in [`super::rates`]; the tier
//! default-clear and last-coverage guard defined here are called from both
//! write paths.
//!
//! Split from `db/tax.rs` 13-09-26, behaviour unchanged — pure module
//! decomposition, no logic edits.

use rusqlite::{OptionalExtension, params};

use crate::db::Store;
use crate::error::CoreError;
use crate::tax_rate::TaxRate;

impl Store<'_> {
    /// Insert a tax rate at an explicit scope and window.
    ///
    /// This is the authoring half of tax-separation P1: [`Self::create_tax_rate`]
    /// can only write a tenant-global row, and since 20260921 the table has
    /// carried scope and window columns nothing in core could fill. Under the
    /// adopted Option B design [`TaxRate`] keeps its seven fields, so scope and
    /// window arrive as arguments here and leave through
    /// [`Self::tax_rate_scope`] / [`Self::tax_rate_window`].
    ///
    /// Everything is checked before the row is written — name and rate bounds,
    /// a strict `YYYY-MM-DD` window with `effective_from < effective_to`, and a
    /// scope target that is non-empty and actually exists
    /// (`Self::validate_scope_target`). The wrapper opens its transaction first
    /// and lets [`Self::create_tax_rate_scoped_in_tx`] validate inside it; a
    /// refused input rolls the (empty) transaction back.
    ///
    /// # Overlapping windows in one tier are legal
    ///
    /// Two rows for one location with touching or even overlapping periods is
    /// how a rate change gets authored; the resolver breaks the tie by newest
    /// `effective_from` (see
    /// [`Self::within_a_level_the_newest_effective_from_wins` in tests]).
    /// Refusing overlap here would make the ordinary case — replace a 2025 rate
    /// with a 2026 one before the year ends — impossible.
    ///
    /// # Errors
    ///
    /// [`CoreError::Validation`] for a bad name, rate, window or scope target. A
    /// second `is_default` row inside one tier is refused by that tier's partial
    /// unique index and surfaces as [`CoreError::Db`] — the writer clears the
    /// tier first, so reaching it means a concurrent author won the same tier.
    pub fn create_tax_rate_scoped(
        &self,
        name: &str,
        rate_bps: i64,
        is_default: bool,
        is_inclusive: bool,
        scope: &TaxRateScope,
        window: &TaxRateWindow,
    ) -> Result<TaxRate, CoreError> {
        Self::validate_tax_rate_input(name, rate_bps)?;
        window.validate()?;
        self.validate_scope_target(scope)?;

        let tx = self.conn.unchecked_transaction()?;
        let rate = Self::create_tax_rate_scoped_in_tx(
            &tx,
            name,
            rate_bps,
            is_default,
            is_inclusive,
            scope,
            window,
        )?;
        tx.commit()?;
        Ok(rate)
    }

    /// [`Self::create_tax_rate_scoped`] without its transaction: the caller
    /// must already hold one on this connection.
    ///
    /// Split out for the hub's `POST /api/v1/tax-rates`, which has to write the
    /// row *and* two columns core's signature has no parameter for — `tenant_id`
    /// from the JWT and a hub-authored `rounding_mode` (E1-9, D61 ruling 3). The
    /// plain door commits before it returns, so a failed stamp could only be
    /// compensated after the fact (delete the row — round 86's first fix) rather
    /// than rolled back. Same shape as
    /// the `Store::create_user_in_tx` precedent (a crate-private body the
    /// caller's transaction owns),
    /// which exists for the identical nested-BEGIN reason.
    ///
    /// The validations run here, not only in the wrapper, because a caller that
    /// opened its own transaction would otherwise reach the INSERT unchecked.
    ///
    /// # Errors
    ///
    /// Anything the validations or the INSERT refuse. The caller owns the
    /// rollback: an `Err` return leaves the transaction open, and dropping it is
    /// the rollback.
    #[allow(clippy::too_many_arguments)]
    pub fn create_tax_rate_scoped_in_tx(
        tx: &rusqlite::Transaction<'_>,
        name: &str,
        rate_bps: i64,
        is_default: bool,
        is_inclusive: bool,
        scope: &TaxRateScope,
        window: &TaxRateWindow,
    ) -> Result<TaxRate, CoreError> {
        Self::validate_tax_rate_input(name, rate_bps)?;
        window.validate()?;
        Store::new(tx).validate_scope_target(scope)?;

        if is_default {
            Self::clear_tier_default(tx, scope)?;
        }

        let id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let (entity, location) = scope.scope_columns();
        tx.execute(
            "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive,
                                    created_at, updated_at,
                                    legal_entity_id, location_id, effective_from, effective_to)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                name.trim(),
                rate_bps,
                is_default,
                is_inclusive,
                now,
                now,
                entity,
                location,
                window.effective_from,
                window.effective_to
            ],
        )?;

        Ok(TaxRate {
            id,
            name: name.trim().to_owned(),
            rate_bps,
            is_default,
            is_inclusive,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Re-scope, re-window, rename or re-price an existing tax rate.
    ///
    /// Same pre-write validation as [`Self::create_tax_rate_scoped`], the TAX-03
    /// rule that an archived rate is immutable (`NotFound`, identical to a
    /// missing id so the two are not distinguishable), and `created_at` carried
    /// over unchanged — unlike [`Self::update_tax_rate`], which returns an empty
    /// one, this read is already inside the transaction so the truth is free.
    ///
    /// Moving a row between tiers is allowed, with one consequence worth naming
    /// to whoever builds the screen: a row that WAS its tier's default and moves
    /// elsewhere leaves the old tier without a default. That is correct — no row
    /// of that tier claims to be the default any more — and [`Self::list_
    /// tax_rate_scopes`] shows it, but nothing undoes it.
    #[allow(clippy::too_many_arguments)]
    pub fn update_tax_rate_scoped(
        &self,
        id: &str,
        name: &str,
        rate_bps: i64,
        is_default: bool,
        is_inclusive: bool,
        scope: &TaxRateScope,
        window: &TaxRateWindow,
    ) -> Result<TaxRate, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let rate = Self::update_tax_rate_scoped_in_tx(
            &tx,
            id,
            name,
            rate_bps,
            is_default,
            is_inclusive,
            scope,
            window,
        )?;
        tx.commit()?;
        Ok(rate)
    }

    /// [`Self::update_tax_rate_scoped`] without its transaction: the caller must
    /// already hold one on this connection.
    ///
    /// Split out for the hub's `PATCH /api/v1/tax-rates/{id}`, which writes a
    /// hub-authored `rounding_mode` core's signature has no parameter for
    /// (E1-9, D61 ruling 3). The plain door commits before it returns, so a failed
    /// stamp could only be reported over an already-changed row. Same shape and
    /// same reason as [`Self::create_tax_rate_scoped_in_tx`].
    ///
    /// # Errors
    ///
    /// [`CoreError::NotFound`] when the id is missing or archived,
    /// [`CoreError::Validation`] for a bad name, rate, window or scope target,
    /// and [`CoreError::Db`] for the tier's default-claim conflict. The caller
    /// owns the rollback: an `Err` return leaves the transaction open, and
    /// dropping it is the rollback.
    #[allow(clippy::too_many_arguments)]
    pub fn update_tax_rate_scoped_in_tx(
        tx: &rusqlite::Transaction<'_>,
        id: &str,
        name: &str,
        rate_bps: i64,
        is_default: bool,
        is_inclusive: bool,
        scope: &TaxRateScope,
        window: &TaxRateWindow,
    ) -> Result<TaxRate, CoreError> {
        Self::validate_tax_rate_input(name, rate_bps)?;
        window.validate()?;
        Store::new(tx).validate_scope_target(scope)?;

        // MSL-27: `.optional()?`, NOT `.ok()`. A bare `.ok()` collapses EVERY
        // rusqlite error to `None`, so a genuine DB failure here was reported to
        // the caller as `NotFound` -- "no such tax rate" while the database was
        // actually failing. That is a wrong diagnosis on the money path, and it
        // hides a real fault. `optional()` maps ONLY `QueryReturnedNoRows` to
        // `None` and propagates anything else, which is the crate's standard
        // idiom (38 uses against this file's zero before this change).
        let existing: Option<String> = tx
            .query_row(
                "SELECT created_at FROM tax_rates WHERE id = ?1 AND is_active = 1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(created_at) = existing else {
            return Err(CoreError::NotFound {
                entity: "tax_rate",
                id: id.to_owned(),
            });
        };

        if is_default {
            Self::clear_tier_default(tx, scope)?;
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let (entity, location) = scope.scope_columns();
        // The clear must precede this UPDATE: the tier's unique index is
        // immediate, so claiming the flag while a peer still holds it fails.
        tx.execute(
            "UPDATE tax_rates SET name = ?1, rate_bps = ?2, is_default = ?3, is_inclusive = ?4,
                                    legal_entity_id = ?5, location_id = ?6,
                                    effective_from = ?7, effective_to = ?8, updated_at = ?9
             WHERE id = ?10 AND is_active = 1",
            params![
                name.trim(),
                rate_bps,
                is_default,
                is_inclusive,
                entity,
                location,
                window.effective_from,
                window.effective_to,
                now,
                id
            ],
        )?;

        Ok(TaxRate {
            id: id.to_owned(),
            name: name.trim().to_owned(),
            rate_bps,
            is_default,
            is_inclusive,
            created_at,
            updated_at: now,
        })
    }

    /// Clear `is_default` inside ONE tier only — the tier of the row being made
    /// default.
    ///
    /// THE BUG THIS CLOSES. [`Self::create_tax_rate`] and
    /// [`Self::update_tax_rate`] clear `WHERE is_default = 1` across the whole
    /// table, which was coherent only while the table could hold one default.
    /// Once 20260926 made defaults unique PER TIER, that clear stopped being a
    /// no-op and became silent damage: authoring a legal-entity default un-
    /// defaulted the tenant-global row, i.e. every location that has no row of
    /// its own loses the rate it was pricing on. Each arm below is the exact
    /// predicate of the tier's own partial unique index — the set the index
    /// says may hold one default is the set this clears.
    pub(super) fn clear_tier_default(
        tx: &rusqlite::Transaction<'_>,
        scope: &TaxRateScope,
    ) -> Result<(), CoreError> {
        match scope {
            TaxRateScope::Global => tx.execute(
                "UPDATE tax_rates SET is_default = 0
                 WHERE is_default = 1 AND legal_entity_id IS NULL AND location_id IS NULL",
                [],
            ),
            TaxRateScope::LegalEntity(entity) => tx.execute(
                "UPDATE tax_rates SET is_default = 0
                 WHERE is_default = 1 AND legal_entity_id = ?1 AND location_id IS NULL",
                params![entity],
            ),
            TaxRateScope::Location(location) => tx.execute(
                "UPDATE tax_rates SET is_default = 0
                 WHERE is_default = 1 AND location_id = ?1",
                params![location],
            ),
        }?;
        Ok(())
    }

    /// Refuse a scope that names nothing, or names a row that does not exist.
    ///
    /// NULL already means "not scoped at this tier", so an empty string would
    /// store a scope that is simultaneously set and meaningless. And a missing
    /// entity or location would fail on its `ON DELETE RESTRICT` foreign key
    /// with a bare constraint error that names neither the column nor the typo —
    /// checked before any write instead, the same role the `role_id` existence
    /// guard plays in `db/staff.rs`.
    fn validate_scope_target(&self, scope: &TaxRateScope) -> Result<(), CoreError> {
        let (table, column, id) = match scope {
            TaxRateScope::Global => return Ok(()),
            TaxRateScope::LegalEntity(id) => ("legal_entities", "legal_entity_id", id.as_str()),
            TaxRateScope::Location(id) => ("locations", "location_id", id.as_str()),
        };
        if id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: column,
                message: format!("{column} must not be empty; NULL means unscoped"),
            });
        }
        // MSL-27: `.optional()?` for the same reason as the existence probe in
        // `update_tax_rate_scoped`. A `.ok()` here turned a DB failure into
        // "no such {table} row", so an operator whose scope target DID exist was
        // told it did not -- a wrong validation message that also swallowed the
        // real error.
        let exists: Option<i64> = self
            .conn
            .query_row(
                &format!("SELECT 1 FROM {table} WHERE id = ?1"),
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(CoreError::Validation {
                field: column,
                message: format!(
                    "no {table} {id:?}: the rate would be scoped to a row that does not exist"
                ),
            });
        }
        Ok(())
    }

    /// The stored window of one rate row, verbatim.
    ///
    /// `Ok(None)` means no such ACTIVE row — the convention
    /// [`Self::tax_rate_scope`] uses, so a missing and an archived rate read the
    /// same way. Values are not parsed here: a stored date that does not parse
    /// is a fact about the data, and the resolver skipping such a row is exactly
    /// what a screen should be able to show.
    pub fn tax_rate_window(&self, rate_id: &str) -> Result<Option<TaxRateWindow>, CoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT effective_from, effective_to FROM tax_rates
                 WHERE id = ?1 AND is_active = 1",
                params![rate_id],
                |row| {
                    Ok(TaxRateWindow {
                        effective_from: row.get(0)?,
                        effective_to: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Every active rate's scope and window, in one read.
    ///
    /// Option B means a list of rates has no scope on the row it is holding,
    /// so the authoring surface needs this join: per-rate
    /// [`Self::tax_rate_scope`] + [`Self::tax_rate_window`] is 2N queries for
    /// columns that live in the same table, one read away.
    ///
    /// # An ambiguous row fails the batch
    ///
    /// Since 20260926's CHECK a both-set row cannot be written, so this error is
    /// unreachable on a migrated database — it stays an error rather than a
    /// skipped row because a list that quietly omits a rate the operator can see
    /// in the table would claim no such rate exists.
    pub fn list_tax_rate_scopes(&self) -> Result<Vec<TaxRateScopeInfo>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, legal_entity_id, location_id, effective_from, effective_to
             FROM tax_rates WHERE is_active = 1 ORDER BY name",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, entity, location, effective_from, effective_to) in rows {
            let Some(scope) = TaxRateScope::classify(entity.as_deref(), location.as_deref()) else {
                return Err(CoreError::Validation {
                    field: "tax_rate_scope",
                    message: format!(
                        "tax rate {id} is scoped to both a legal entity and a location; \
                        the two columns are one-or-the-other-or-neither"
                    ),
                });
            };
            out.push(TaxRateScopeInfo {
                id,
                scope,
                window: TaxRateWindow {
                    effective_from,
                    effective_to,
                },
            });
        }
        Ok(out)
    }

    // ── Scoped resolution ─────────────────────────────────────────────
    //
    // tax-separation P1 (todo-global-saas-2.md, "Separate business tax
    // configuration from application defaults"). The four columns added by
    // 20260921_tax_rate_scoping.sql (`legal_entity_id`, `location_id`,
    // `effective_from`, `effective_to`) are resolved here into one answer per
    // (location, entity, business date).
    //
    // The comment here used to say the columns were "read here and nowhere
    // else" and that "nothing in the sale computation path calls this yet,
    // because nothing can author a scoped row until the write-side slice
    // lands". Both halves have since become false and are corrected rather
    // than left to mislead: the authoring doors landed
    // ([`Self::create_tax_rate_scoped`] / [`Self::update_tax_rate_scoped`]), and
    // [`Store::resolve_tax_rate_for_location`] is now the sale path's own
    // level-3 lookup (`db/sales_tax.rs:577`, documented at `:487`). Writes to
    // the window columns also arrive through `sync_pull`. What that old note
    // was protecting against is still true and still the reason resolution is
    // centralised here: one resolver, so the sale, the authoring UI and the
    // diagnostic surfaces cannot disagree about which rate applies on a day.

    /// Resolve the tax rate that applies at one location on one business date.
    ///
    /// Walks the three applicability levels most-specific-first and returns the
    /// first level that yields a live row:
    ///
    /// 1. the row scoped to `location_id`;
    /// 2. the row scoped to `legal_entity_id` (every location under the entity);
    /// 3. the **tenant-global** row — both scope columns NULL, which is what
    ///    every row in this table is today.
    ///
    /// That last level is the fail-closed answer, and it is why this slice can
    /// land before any writer exists: an unscoped database resolves to exactly
    /// the row it resolves to now. Passing `None` for `legal_entity_id` skips
    /// level 2 rather than matching rows whose entity is NULL — a NULL entity
    /// means "not scoped to an entity", never "matches any entity".
    ///
    /// Within a level the winner is `is_default` first (the operator's explicit
    /// pick, and the only applicability signal that predates scoping), then the
    /// newest `effective_from`, then the id — so the answer never depends on
    /// SQLite's row order.
    ///
    /// A row that cannot be trusted is SKIPPED, not guessed at, and the walk
    /// continues to the next level: an ambiguous scope (both columns set), a
    /// malformed `effective_from` / `effective_to`, or an empty-string date.
    /// Same ruling as the signed payload's `features` block in
    /// [`crate::subscription::TenantSubscription::payload_features`] — silence
    /// is the only safe reading of data that cannot be trusted, and a corrupt
    /// expiry must not get to decide a money question.
    ///
    /// `as_of` must be a business date, `YYYY-MM-DD`. A malformed `as_of` is
    /// the CALLER's bug and returns `CoreError::Validation` rather than
    /// resolving to nothing: `Ok(None)` here means "no rate is configured", so
    /// swallowing a bad argument would make a typo look like an unconfigured
    /// tenant.
    ///
    /// Returns `Ok(None)` when no level matches — the same "no tax configured"
    /// answer [`Self::get_default_tax_rate`] gives, which the callers' existing
    /// zero-rate path handles unchanged.
    pub fn resolve_tax_rate_for_location(
        &self,
        location_id: &str,
        legal_entity_id: Option<&str>,
        as_of: &str,
    ) -> Result<Option<TaxRate>, CoreError> {
        let as_of = parse_effective_date(as_of).ok_or_else(|| CoreError::Validation {
            field: "as_of",
            message: format!("expected a business date 'YYYY-MM-DD', got {as_of:?}"),
        })?;

        let mut stmt = self.conn.prepare(
            "SELECT id, name, rate_bps, is_default, is_inclusive, created_at, updated_at,
                    legal_entity_id, location_id, effective_from, effective_to
             FROM tax_rates
             WHERE is_active = 1
               AND ( location_id = ?1
                  OR (location_id IS NULL AND legal_entity_id = ?2)
                  OR (location_id IS NULL AND legal_entity_id IS NULL) )",
        )?;
        let candidates = stmt
            .query_map(params![location_id, legal_entity_id], |row| {
                Ok(TaxRateCandidate {
                    rate: TaxRate {
                        id: row.get("id")?,
                        name: row.get("name")?,
                        rate_bps: row.get("rate_bps")?,
                        is_default: row.get("is_default")?,
                        is_inclusive: row.get("is_inclusive")?,
                        created_at: row.get("created_at")?,
                        updated_at: row.get("updated_at")?,
                    },
                    legal_entity_id: row.get("legal_entity_id")?,
                    location_id: row.get("location_id")?,
                    effective_from: row.get("effective_from")?,
                    effective_to: row.get("effective_to")?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        for tier in [
            ScopeTier::Location,
            ScopeTier::LegalEntity,
            ScopeTier::Global,
        ] {
            let mut best: Option<&TaxRateCandidate> = None;
            for c in candidates
                .iter()
                .filter(|c| c.in_tier(tier, location_id, legal_entity_id) && c.is_live(as_of))
            {
                let replace = match best {
                    None => true,
                    Some(b) => c.is_better_than(b),
                };
                if replace {
                    best = Some(c);
                }
            }
            if let Some(winner) = best {
                return Ok(Some(winner.rate.clone()));
            }
        }

        Ok(None)
    }

    /// The scope one stored rate row carries, as a type that cannot express the
    /// ambiguous "both columns set" case.
    ///
    /// Outer `None` means there is no such active row (missing or archived). An
    /// ambiguous row is an ERROR, not a silent downgrade to one of the two
    /// scopes: the caller is told which rate is unresolvable instead of being
    /// handed a guess about money.
    pub fn tax_rate_scope(&self, rate_id: &str) -> Result<Option<TaxRateScope>, CoreError> {
        let pair: Option<(Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT legal_entity_id, location_id FROM tax_rates
                 WHERE id = ?1 AND is_active = 1",
                params![rate_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((entity, location)) = pair else {
            return Ok(None);
        };
        match TaxRateScope::classify(entity.as_deref(), location.as_deref()) {
            Some(scope) => Ok(Some(scope)),
            None => Err(CoreError::Validation {
                field: "tax_rate_scope",
                message: format!(
                    "tax rate {rate_id} is scoped to both a legal entity and a location; \
                     the two columns are one-or-the-other-or-neither"
                ),
            }),
        }
    }

    /// The legal entity a location sits under, from the location row itself.
    ///
    /// Derived rather than passed, so a caller cannot claim an entity its
    /// location does not have — the walk's level 2 must be the entity the
    /// branch actually belongs to, not whichever one the request named.
    /// `Ok(None)` covers both "no such location" and "location with no entity
    /// assigned" (`legal_entity_id` is still nullable per
    /// 20260908_legal_entities.sql), and in both cases the entity level is
    /// skipped rather than wildcarded.
    pub fn location_legal_entity(&self, location_id: &str) -> Result<Option<String>, CoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT legal_entity_id FROM locations WHERE id = ?1",
                rusqlite::params![location_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// Whether one rate row may price a sale at `scope`.
    ///
    /// This is the filter the product- and category-assigned levels need, and
    /// it is the same two questions the scoped walk asks of its own candidates:
    /// does the row's scope cover this location, and is its window open on this
    /// date. An assignment is an instruction to USE a rate, not a licence to
    /// ignore where that rate says it applies — a product pinned to a
    /// Jakarta-only rate must not pay Jakarta tax in Bali, and a rate whose
    /// period has ended must not price anything at all.
    ///
    /// Returns `true` for a tenant-global row with an open (or absent) window,
    /// which is every row written before 20260921 — so filtering an
    /// assignment list changes nothing for an unscoped tenant.
    ///
    /// A missing or archived row is `false`: it cannot price a sale, and
    /// "not found" and "not applicable" have the same money answer.
    pub(crate) fn tax_rate_applies_at(
        &self,
        rate_id: &str,
        scope: &TaxSaleScope,
        entity_of_scope: Option<&str>,
    ) -> Result<bool, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT legal_entity_id, location_id, effective_from, effective_to \
                 FROM tax_rates WHERE id = ?1 AND is_active = 1",
                rusqlite::params![rate_id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((entity, location, from, to)) = row else {
            return Ok(false);
        };
        let Some(mine) = TaxRateScope::classify(entity.as_deref(), location.as_deref()) else {
            // Ambiguous scope: no tier may claim it, same refusal as the walk.
            return Ok(false);
        };
        let in_scope = match mine {
            TaxRateScope::Global => true,
            TaxRateScope::Location(l) => l == scope.location_id,
            TaxRateScope::LegalEntity(e) => entity_of_scope == Some(e.as_str()),
        };
        if !in_scope {
            return Ok(false);
        }
        Ok(window_covers(
            from.as_deref(),
            to.as_deref(),
            scope.as_date()?,
        ))
    }

    /// Refuse to archive the last row covering a location that was scoped.
    ///
    /// # Why the tenant-global tier is deliberately NOT guarded
    ///
    /// [`Self::resolve_tax_rate_for_location`] returning `Ok(None)` is a
    /// legitimate answer — "this tenant configures no tax" — and for a
    /// single-rate tenant the ONLY row it has is a tenant-global one. Guarding
    /// that tier would mean an operator can never turn tax off, which is a
    /// feature removed, not protection added. A location or entity row is
    /// different in kind: somebody authored a scope for a branch, and
    /// archiving its last row silently relocates that branch onto a fallback
    /// three tiers away, or onto nothing at all.
    ///
    /// # The predicate is the resolver's walk, not a table count
    ///
    /// "Covered" is a question about a specific location, and only the
    /// Location -> Entity -> Global walk says which rows answer for it — so
    /// the EXISTS arms below are the same three tiers, with this row excluded.
    /// A validity WINDOW is not consulted: an expired row still covers its
    /// location on other dates, and refusing on `effective_to` would make a
    /// rate whose period ended permanently undeletable.
    ///
    /// Takes the connection so [`Self::delete_tax_rate`] can ask INSIDE its
    /// transaction — the read that justifies the write must see what the write
    /// will change. A missing or already-archived row is `Ok(())`: that case
    /// is `NotFound`'s to report, and this guard does not compete with it.
    pub(super) fn ensure_scoped_coverage_survives(
        conn: &rusqlite::Connection,
        id: &str,
    ) -> Result<(), CoreError> {
        let stored = conn
            .query_row(
                "SELECT legal_entity_id, location_id FROM tax_rates
                 WHERE id = ?1 AND is_active = 1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                    ))
                },
            )
            .optional()?;
        let Some((entity, location)) = stored else {
            return Ok(());
        };
        // Tenant-global (and the ambiguous both-set row, which the schema has
        // refused since 20260926): nothing scoped is being erased.
        if entity.is_none() && location.is_none() {
            return Ok(());
        }

        if let Some(loc) = location.as_deref() {
            let covering: i64 = conn.query_row(
                "SELECT COUNT(*) FROM tax_rates t
                  WHERE t.is_active = 1 AND t.id != ?1
                    AND (   t.location_id = ?2
                       OR (t.location_id IS NULL AND t.legal_entity_id =
                             (SELECT legal_entity_id FROM locations WHERE id = ?2))
                       OR (t.location_id IS NULL AND t.legal_entity_id IS NULL) )",
                params![id, loc],
                |row| row.get(0),
            )?;
            if covering == 0 {
                return Err(CoreError::Validation {
                    field: "tax_rate",
                    message: format!(
                        "cannot archive tax rate {id}: it is the last row covering location {loc:?} at the location, entity or global tier; author a replacement for that scope first"
                    ),
                });
            }
            return Ok(());
        }

        if let Some(ent) = entity.as_deref() {
            // Live locations of THIS entity that no other row answers for at any
            // tier. `locations` has no is_active column, so a row there IS a live
            // location.
            let uncovered: i64 = conn.query_row(
                "SELECT COUNT(*) FROM locations l
                  WHERE l.legal_entity_id = ?2
                    AND NOT EXISTS (SELECT 1 FROM tax_rates t WHERE t.is_active = 1
                                    AND t.id != ?1 AND t.location_id = l.id)
                    AND NOT EXISTS (SELECT 1 FROM tax_rates t WHERE t.is_active = 1
                                    AND t.id != ?1 AND t.location_id IS NULL
                                    AND t.legal_entity_id = l.legal_entity_id)
                    AND NOT EXISTS (SELECT 1 FROM tax_rates t WHERE t.is_active = 1
                                    AND t.id != ?1 AND t.location_id IS NULL
                                    AND t.legal_entity_id IS NULL)",
                params![id, ent],
                |row| row.get(0),
            )?;
            if uncovered > 0 {
                return Err(CoreError::Validation {
                    field: "tax_rate",
                    message: format!(
                        "cannot archive tax rate {id}: it is the last entity-tier row for {ent:?} and {uncovered} live location(s) under it would be left with no covering row at any tier; author a replacement first"
                    ),
                });
            }
        }
        Ok(())
    }
}

// ── Scoped-resolution support types ─────────────────────────────────────────

/// Which applicability level a tax-rate row belongs to.
///
/// The point of this enum is what it CANNOT hold: a row scoped to both a legal
/// entity and a location is not a third, narrower scope — it is an ambiguous
/// one, and there is no variant for it. SQLite cannot add a CHECK constraint by
/// `ALTER TABLE`, so this type is where the one-or-the-other-or-neither rule
/// lives until the write-side slice can put a guard on the only path able to
/// create such a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaxRateScope {
    /// Both scope columns NULL — the tenant-global legacy default, which is
    /// what every row in this table is today.
    Global,
    /// Applies to every location under this legal entity.
    LegalEntity(String),
    /// Applies to this location only; outranks the entity row above it.
    Location(String),
}

impl TaxRateScope {
    /// Classify a stored scope pair, or return `None` when the pair is
    /// ambiguous (both set).
    #[must_use]
    pub fn classify(legal_entity_id: Option<&str>, location_id: Option<&str>) -> Option<Self> {
        match (legal_entity_id, location_id) {
            (None, None) => Some(Self::Global),
            (Some(e), None) => Some(Self::LegalEntity(e.to_owned())),
            (None, Some(l)) => Some(Self::Location(l.to_owned())),
            (Some(_), Some(_)) => None,
        }
    }

    /// Whether this is the tenant-global legacy row.
    #[must_use]
    pub fn is_global(&self) -> bool {
        matches!(self, Self::Global)
    }
    /// The `(legal_entity_id, location_id)` pair this scope stores as.
    ///
    /// The inverse of [`Self::classify`], and total: every variant produces a
    /// pair `classify` accepts, so a scoped write cannot mint the ambiguous row
    /// the enum cannot name — and, since migration
    /// 20260926_tax_rate_scoped_authoring, neither can anything else.
    #[must_use]
    pub fn scope_columns(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Global => (None, None),
            Self::LegalEntity(id) => (Some(id.as_str()), None),
            Self::Location(id) => (None, Some(id.as_str())),
        }
    }
}

/// The validity window stored on a rate row, exactly as written.
///
/// `None` on both arms is the pre-scoping shape: no lower bound, never
/// expires — which is every row a database written before 20260921 holds.
/// The arms stay strings rather than parsed dates on purpose: a stored value
/// that does not parse is data the write path must not silently rewrite, and
/// the resolver SKIPS such a row instead of trusting it. An authoring screen
/// has to tell "no expiry" apart from "expiry I cannot read", so the shape
/// is reported here, not repaired.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaxRateWindow {
    /// Inclusive first business date, `YYYY-MM-DD`. `None` = no lower bound.
    pub effective_from: Option<String>,
    /// EXCLUSIVE last business date, `YYYY-MM-DD`. `None` = does not expire.
    pub effective_to: Option<String>,
}

impl TaxRateWindow {
    /// Refuse a window that cannot be honoured: a malformed date, or an empty
    /// period. An exclusive end on or before the start matches no day at all,
    /// and silently writing a row that can never price a sale is worse than an
    /// error at the keyboard.
    fn validate(&self) -> Result<(), CoreError> {
        for (field, value) in [
            ("effective_from", &self.effective_from),
            ("effective_to", &self.effective_to),
        ] {
            if let Some(v) = value
                && parse_effective_date(v).is_none()
            {
                return Err(CoreError::Validation {
                    field,
                    message: format!("expected a business date 'YYYY-MM-DD', got {v:?}"),
                });
            }
        }
        if let (Some(from), Some(to)) = (&self.effective_from, &self.effective_to) {
            // Both arms parsed above, so these defaults are unreachable.
            let from = parse_effective_date(from).unwrap_or(chrono::NaiveDate::MIN);
            let to = parse_effective_date(to).unwrap_or(chrono::NaiveDate::MAX);
            if from >= to {
                return Err(CoreError::Validation {
                    field: "effective_to",
                    message: format!(
                        "effective_to {to:?} must fall after effective_from {from:?}; \
                        the end date is exclusive, so equal dates cover no period at all"
                    ),
                });
            }
        }
        Ok(())
    }
}

/// One rate row's scope and window together, as [`Store::list_tax_rate_scopes`]
/// reports them — the shape an authoring surface joins onto a `TaxRate`
/// (Option B: the struct the sale path carries stays at its seven fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxRateScopeInfo {
    /// The rate row's id.
    pub id: String,
    /// Its stored scope.
    pub scope: TaxRateScope,
    /// Its stored window, unmodified.
    pub window: TaxRateWindow,
}

/// Where and when a sale is being priced — the input the tax read path needs
/// before it can honour a scoped rate.
///
/// Both fields are REQUIRED, deliberately: an optional date would silently
/// degrade every scoped row to "as if today", and "today" is the exact value
/// this table windows on. A caller that does not know the location or the
/// business date passes `None` for the whole scope and gets the tenant-global
/// answer, not a guessed one.
///
/// `as_of` is a business date, `YYYY-MM-DD`. **Who owns that date is a live
/// question, not a solved one:** `sale.created_at` is a UTC RFC3339 stamp and
/// `locations.timezone` is written as an IANA name but read as a fixed offset —
/// the defect recorded in todo-global-saas-2.md §Regional configuration, open
/// question 1. Converting here would invent a timezone policy inside money
/// math, so the CALLER supplies the date and this layer stays honest: a sale
/// rung up at 20:00 UTC on 31 December in Jakarta is 03:00 on 1 January
/// locally, and only the caller knows which one it means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxSaleScope {
    /// The location pricing the sale — the branch the customer stands in.
    pub location_id: String,
    /// Business date the sale is priced on, `YYYY-MM-DD`.
    pub as_of: String,
}

impl TaxSaleScope {
    /// Parse `as_of`, or a `Validation` error.
    ///
    /// A bad date is the caller's bug and errors rather than resolving to
    /// "nothing applies": silently dropping every scoped rate because of a
    /// typo'd date would price the sale on the tenant-global row and look like
    /// a configuration answer rather than a crash.
    pub(crate) fn as_date(&self) -> Result<chrono::NaiveDate, CoreError> {
        let as_of = self.as_of.as_str();
        // Same `field` name as [`Store::resolve_tax_rate_for_location`] uses for
        // the same mistake, so a bad business date has ONE error vocabulary
        // whichever door the caller came through.
        parse_effective_date(as_of).ok_or_else(|| CoreError::Validation {
            field: "as_of",
            message: format!("expected a business date 'YYYY-MM-DD', got {as_of:?}"),
        })
    }
}

/// Whether a validity window covers `as_of`.
///
/// Extracted so the rule is stated ONCE for both readers: the scoped resolver
/// walking the levels, and the applicability filter applied to
/// product/category assignments. `effective_to` is EXCLUSIVE — a period and
/// its successor cannot both match on the boundary day. A date that does not
/// parse makes the row untrusted, so it does NOT cover.
pub(crate) fn window_covers(
    effective_from: Option<&str>,
    effective_to: Option<&str>,
    as_of: chrono::NaiveDate,
) -> bool {
    let lower_ok = match effective_from {
        None => true,
        Some(v) => parse_effective_date(v).is_some_and(|d| d <= as_of),
    };
    if !lower_ok {
        return false;
    }
    match effective_to {
        None => true,
        Some(v) => parse_effective_date(v).is_some_and(|d| as_of < d),
    }
}

/// One candidate row, deliberately kept out of [`TaxRate`].
///
/// Folding the four new columns into `TaxRate` would rewrite ten literal
/// constructions across `kasirmu-api`, `modules/tax` and `platform/sync` for a slice
/// that changes no wire shape — and `TaxRate` is serialized straight into both
/// clients' tax screens. Scope and window are resolution inputs, not part of a
/// rate's published identity.
struct TaxRateCandidate {
    rate: TaxRate,
    legal_entity_id: Option<String>,
    location_id: Option<String>,
    effective_from: Option<String>,
    effective_to: Option<String>,
}

/// The three levels of the walk, most specific first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeTier {
    Location,
    LegalEntity,
    Global,
}

impl TaxRateCandidate {
    /// Whether this row belongs to `tier` for the requested location / entity.
    ///
    /// Every arm goes through [`TaxRateScope::classify`], so an ambiguous row
    /// matches no tier and is skipped by the walk rather than being claimed by
    /// whichever column happened to be read first.
    fn in_tier(&self, tier: ScopeTier, location_id: &str, legal_entity_id: Option<&str>) -> bool {
        let mine =
            TaxRateScope::classify(self.legal_entity_id.as_deref(), self.location_id.as_deref());
        match tier {
            ScopeTier::Location => mine == Some(TaxRateScope::Location(location_id.to_owned())),
            ScopeTier::LegalEntity => match legal_entity_id {
                // No entity in the request means level 2 is skipped entirely —
                // never "matches every entity-scoped row".
                None => false,
                Some(entity) => mine == Some(TaxRateScope::LegalEntity(entity.to_owned())),
            },
            ScopeTier::Global => mine == Some(TaxRateScope::Global),
        }
    }

    /// Whether the row's validity window covers `as_of`.
    ///
    /// `effective_to` is EXCLUSIVE, so a period and its successor cannot both
    /// match on the boundary day. A stored date that does not parse returns
    /// false: the row is skipped, never trusted.
    fn is_live(&self, as_of: chrono::NaiveDate) -> bool {
        window_covers(
            self.effective_from.as_deref(),
            self.effective_to.as_deref(),
            as_of,
        )
    }

    /// Ordering within one tier: explicit default, then newest start, then id.
    fn is_better_than(&self, other: &Self) -> bool {
        if self.rate.is_default != other.rate.is_default {
            return self.rate.is_default;
        }
        let mine = self
            .effective_from
            .as_deref()
            .and_then(parse_effective_date)
            .unwrap_or(chrono::NaiveDate::MIN);
        let theirs = other
            .effective_from
            .as_deref()
            .and_then(parse_effective_date)
            .unwrap_or(chrono::NaiveDate::MIN);
        if mine != theirs {
            return mine > theirs;
        }
        self.rate.id < other.rate.id
    }
}

/// Parse a business date, strictly: exactly `YYYY-MM-DD`.
///
/// Rejects RFC3339 timestamps, `YYYY-M-D`, trailing whitespace and the empty
/// string. The window comparison is only meaningful while every stored value
/// shares one shape, and [`chrono::NaiveDate`] ordering (not string ordering)
/// is what decides, so a month 13 or a leap-day typo fails here instead of
/// comparing as text.
pub fn parse_effective_date(value: &str) -> Option<chrono::NaiveDate> {
    let b = value.as_bytes();
    let shape_ok = b.len() == 10
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..].iter().all(u8::is_ascii_digit);
    if !shape_ok {
        return None;
    }
    chrono::NaiveDate::from_ymd_opt(
        value.get(0..4)?.parse().ok()?,
        value.get(5..7)?.parse().ok()?,
        value.get(8..10)?.parse().ok()?,
    )
}
