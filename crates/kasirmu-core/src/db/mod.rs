/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B1: db facade)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: RUST-08 transaction contract verified in the field (22 files, ~70 unchecked_transaction sites; no nesting violations surfaced by the 2,536-test suite); all format!-built SQL verified injection-safe (whitelist columns + bound ?N params, escaped LIKE); backup uses online Backup API not VACUUM INTO (RUST-02/03); tenant integrity check fails loud; UNIQUE idx_payments_idempotency_key closes the create_payments dedup race
next: B2 aggregate stores (sales/products/inventory deep read) | perf: backup chunking 512 pages/10ms documented and reasoned
*/
//! Database facade — typed CRUD for every domain entity.
//!
//! The [`Store`] is a lightweight borrow-wrapper around a
//! `&rusqlite::Connection`. It holds no state of its own; callers
//! create a `Store` on the fly and call methods that map directly to
//! SQL queries. All writes that touch more than one row use
//! `unchecked_transaction` for atomicity.
//!
//! Domain methods are organised into sub-modules, each one implementing
//! `impl Store<'_>` for a logical domain (products, sales, customers, etc.).
//!
//! # Repository transaction contract (RUST-08)
//!
//! The facade deliberately uses [`rusqlite::Connection::unchecked_transaction`]
//! rather than the checked `Connection::transaction` because [`Store`] borrows
//! `&Connection` (checked transactions require `&mut Connection`, which would
//! force callers to hold a mutable borrow of the shared pool for the whole
//! write). The contract for every method in this module is:
//!
//! 1. **Standalone atomic commands own their transaction.** Any method that
//!    must write multiple rows atomically opens its own
//!    `unchecked_transaction()` and commits it before returning. Callers rely
//!    on this: a single `Store::method(...)` call is always all-or-nothing.
//! 2. **Composable methods never nest.** A method that calls another `Store`
//!    method which itself opens a transaction MUST NOT wrap that call in an
//!    outer transaction — SQLite rejects nested transactions, and the inner
//!    `unchecked_transaction()` would fail with "cannot start a transaction
//!    within a transaction". See `db/settings.rs` workspace tests which
//!    pin this boundary. If true cross-method atomicity is required, implement
//!    a dedicated method that performs all writes inside one transaction.
//! 3. **Read-only methods never open a transaction.** Queries run directly on
//!    the connection; a reader must never hold a write lock.
//! 4. **Error paths roll back.** Every `unchecked_transaction()` result is
//!    mapped with `?`/`map_err` so a failure drops the transaction (rollback)
//!    instead of committing a partial write.
//!
//! Adding a new database method that opens a transaction internally is a
//! review point: confirm it is standalone-atomic (not composable), confirm it
//! cannot be invoked from inside another transaction, and document any
//! deliberate exception here.

use rusqlite::Connection;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::Money;
use crate::cache::Cache;
use crate::error::CoreError;
use crate::money::Currency;

/// Audit log queries (read / write).
pub mod analytics;
pub mod assignments;
pub mod audit;
/// Basic security events on the auth paths — the authentication-outcome
/// class of the audit baseline. Writes through the same append-only
/// `audit_log` path as `audit`, gated on the tier retention entitlement.
pub mod audit_security;
/// Active cart persistence (survives restarts).
pub mod cart;
/// Cash payout CRUD (open / close / list).
pub mod cash_payouts;
/// Customer CRUD and lookups.
pub mod customers;
/// Downgrade assessment gatherer — reads live per-dimension counts.
pub mod downgrade;
/// Gift cards — issue, redeem, top-up, freeze, balance checks.
pub mod gift_cards;
/// Inventory management CRUD (locations, shifts, thresholds, transaction logs).
pub mod inventory;
pub mod inventory_seam;
/// Kitchen Display System order CRUD.
pub mod kds;
/// KDS routing rules CRUD — per-restaurant explicit station assignments.
pub mod kds_rules;
/// Loyalty points / rewards CRUD.
pub mod loyalty;
/// Offline queue and sync state.
pub mod offline;
pub mod plans;
pub mod stripe;
pub use offline::RemoteSyncFailure;
/// EDC terminal configuration CRUD.
pub mod edc_terminals;
/// The `ReportingFacade` trait — the sanctioned cross-vertical read path
/// (Phase 4 P4.2, ADR-62 D5).
pub mod facade;
/// Indonesian e-Faktur compliance repository (DJP Coretax / PER-11/PJ/2025).
pub mod faktur_pajak;
/// Fiscalization and statutory numbering — legal-entity schemes and the
/// race-free document-number claim (slice 5).
pub mod fiscal;
/// Cloud image content spine — refcount + push queue (spec 0046b §3.7).
pub mod image_refs;
/// Organization/Tenant-scoped Legal Entity CRUD and location assignment.
pub mod legal_entities;
/// Location profile CRUD.
pub mod locations;
/// Memo lifecycle repository — create/publish/stop, revisions, recipients.
pub mod memos;
/// A module-scoped, runtime-checked view over the shared connection (plan §7 Phase 2).
pub mod namespaced;
/// The generated table-ownership map (plan §7 single source).
pub mod ownership;
/// Accounts Payable (Hutang) repository — create/settle/age supplier debts.
pub mod payables;
/// Payment gateway configuration CRUD.
pub mod payment_gateways;
/// Local payment methods — the market rail surface with entity→location
/// inheritance and the tier/credential separations (slice 6).
pub mod payment_methods;
/// Payment CRUD (tenders, transactions).
pub mod payments;
/// Popularity recompute (ADR #37) — sale/activity aggregation + score writes.
pub mod popularity;
/// CRUD for product bundles (group selling).
pub mod product_bundles;
/// Product CRUD and search.
pub mod products;
pub mod profile;
/// Promotion / discount CRUD.
pub mod promotions;
/// First-run provisioning records (ADR #56 §2.1).
pub mod provisioning;
/// CRUD for purchase orders.
pub mod purchase_orders;
/// Central creation-quota gate (W4-S1) — one decision point for every
/// dimension gate, with the batch-aware `ensure_quota_allows` variant.
pub mod quota_gate;
/// Receipt formats — statutory content on the entity, presentational layout
/// on workspace/terminal, with the pinned legacy-settings fallback (the last
/// missing L167 axis).
pub mod receipt_code;
pub mod receipt_formats;
/// Accounts Receivable (Piutang / Kasbon) repository — create/collect/age customer debts.
pub mod receivables;
/// Recipe / modifier CRUD.
pub mod recipes;
/// Restore-candidate validation and the atomic restore swap (C8, slice S2).
pub mod recovery;
/// Refund CRUD.
pub mod refunds;
/// Regional-configuration reads — the effective locale / timezone / currency
/// for a location, resolved across the §H scopes.
pub mod regional;
/// Report generation queries.
pub mod reports;
/// Role authoring — update / delete for custom roles (ADR #47 ruling 4).
pub mod roles;
/// Sale CRUD (transactions, lines, taxes).
pub mod sales;
/// Settings key/value CRUD.
pub mod settings;
/// Shift CRUD (open, close, reports).
pub mod shifts;
/// Staff / employee CRUD.
pub mod staff;
/// CRUD for stock counts / cycle counting.
pub mod stock_counts;
/// CRUD for stock transfers between terminals/stores.
pub mod stock_transfers;
/// CRUD for suppliers.
pub mod suppliers;
/// CRUD for restaurant tables (floor plan, status management).
pub mod tables;
/// Tax rate CRUD.
pub mod tax;
/// Terminal override CRUD.
pub mod terminal_overrides;
/// Terminal profile CRUD.
pub mod terminal_profiles;
/// Terminal CRUD (registration, status).
pub mod terminals;
/// Workspace CRUD.
pub mod workspaces;

// ── Re-exports ──────────────────────────────────────────────────────

pub use customers::{CustomerDeletion, CustomerErasure};
pub use image_refs::Hash16;
pub use products::{CreateProductAttributes, ProductWithDetails, UpdateProductAttributes};
pub use recovery::{
    CandidateReport, CandidateVerdict, MAX_CANDIDATE_BYTES, candidate_sha256,
    pre_restore_snapshot_path, restore_from, validate_candidate,
};
pub use reports::{
    CategoryBreakdownRow, DailyRevenueRow, HourlyHeatmapRow, LowStockAlert, MonthlyRevenueRow,
    TopProductRow, WeeklyRevenueRow,
};
pub use sales::{
    CartLineTaxInput, CartTaxResult, DailySummaryRow, EodBreakdownRow, EodReceivableCollectionRow,
    EodVoidRow, HeldCartFull, HeldCartRow, ProductMarginRow, SalesByHourRow,
};
pub use shifts::{ShiftExpectedCash, ShiftPaymentBreakdown, ShiftReport, ShiftSalesByHour};

// ── Store ────────────────────────────────────────────────────────────

/// Typed CRUD facade for the kasir.mu database.
///
/// > **ADR #30 Modularization Note**: New code should prefer invoking dedicated
/// > domain repositories (e.g. `SalesRepository`, `InventoryRepository`, `CrmRepository`,
/// > `LoyaltyRepository`, `StaffRepository`, `TerminalRepository`, `SettingsRepository`,
/// > `TaxRepository`, `ReportingRepository`) directly on `&Connection` / `&Transaction`.
///
/// All methods borrow `&self` and operate on the underlying
/// [`Connection`] directly. The caller is responsible for
/// synchronisation (e.g. `Mutex<Connection>`) and transaction
/// boundaries for multi-statement workflows.
pub struct Store<'a> {
    /// Underlying SQLite connection.
    pub(crate) conn: &'a Connection,
    /// Optional caching layer for product and inventory lookups.
    /// Uses `Arc` so multiple `Store` instances can share the same
    /// cache backend (e.g. Redis).
    pub(crate) cache: Option<Arc<dyn Cache>>,
    /// Terminal ID for pub/sub message tagging (multi-terminal).
    /// Passed through to `Cache::publish_inventory_change` so other
    /// terminals can skip their own messages.
    pub(crate) terminal_id: Option<String>,
    /// W4-S4 TOCTOU closure: the tier a pre-tx quota gate armed for the NEXT
    /// creation on this Store, consumed inside the create transaction (so the
    /// check and the write commit atomically). Mutex keeps `Store` Sync;
    /// un-armed stores behave exactly as before W4-S4.
    armed_quota: std::sync::Mutex<
        Option<(
            crate::downgrade::QuotaDimension,
            crate::subscription::SubscriptionTier,
        )>,
    >,
}

impl<'a> Store<'a> {
    /// Wrap an existing connection with no cache.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            conn,
            cache: None,
            terminal_id: None,
            armed_quota: std::sync::Mutex::new(None),
        }
    }

    /// Wrap an existing connection with a cache backend.
    pub fn with_cache(conn: &'a Connection, cache: Arc<dyn Cache>) -> Self {
        Self {
            conn,
            cache: Some(cache),
            terminal_id: None,
            armed_quota: std::sync::Mutex::new(None),
        }
    }

    /// Set the terminal ID for pub/sub message tagging.
    #[must_use]
    pub fn with_terminal_id(mut self, terminal_id: Option<String>) -> Self {
        self.terminal_id = terminal_id;
        self
    }

    /// Return a reference to the underlying connection.
    pub fn conn(&self) -> &'a Connection {
        self.conn
    }

    /// Return the optional cache layer.
    pub fn cache(&self) -> Option<&Arc<dyn Cache>> {
        self.cache.as_ref()
    }

    /// Return the terminal ID for pub/sub message tagging.
    pub fn terminal_id(&self) -> Option<&str> {
        self.terminal_id.as_deref()
    }
}

// ── Backup / Export ────────────────────────────────────────────────────

/// How many snapshot generations a single destination path keeps, the
/// destination itself included — defined in `foundation::data_paths`
/// (whose `protected_db_paths` enumerates exactly these generations)
/// and re-exported here at its historical path.
pub use foundation::data_paths::BACKUP_GENERATIONS;

impl Store<'_> {
    /// Create a snapshot of the database to a file at `output_path`.
    ///
    /// RUST-02: uses rusqlite's online backup API (the SQLite Backup API),
    /// so the source connection can remain in use during the copy and the
    /// destination path is handled as a filesystem path by the API rather
    /// than being interpolated into a `VACUUM INTO` SQL statement.
    ///
    /// C8 (durability): the snapshot is written to a temporary file in the
    /// destination's own directory, integrity-checked, and only then promoted.
    /// A failure at any point leaves the previous snapshot untouched, and the
    /// previous snapshot survives at generation 1 — see [`BACKUP_GENERATIONS`].
    pub fn backup(&self, output_path: &str) -> Result<(), CoreError> {
        let destination = Path::new(output_path);
        // A backup whose destination IS the live database is not a backup: the
        // promotion below rotates the old destination to generation 1 and
        // renames the snapshot over the live path. The open source connection
        // then keeps writing to the rotated file while readers open the new
        // one, splitting one store into two. Refuse before writing anything.
        // Compared by canonicalized path so `./live.db`, a symlink to the live
        // file and an absolute spelling are all caught, not just equal strings.
        if self.destination_is_source(destination) {
            return Err(CoreError::Validation {
                field: "backup destination",
                message: format!(
                    "backup destination '{}' is the same file as the live database; write the backup to a different path",
                    destination.display()
                ),
            });
        }
        let snapshot = self.write_verified_snapshot(destination)?;
        // Owner-only before promotion: the rename preserves the mode, so
        // the destination is never briefly world-readable.
        if let Err(e) = platform_core::file_hardening::harden_file(&snapshot) {
            let _ = std::fs::remove_file(&snapshot);
            return Err(CoreError::Internal(format!(
                "failed to harden backup snapshot permissions: {e}"
            )));
        }
        // The verified snapshot exists, so the old destination can be moved out
        // of the way. A rotation failure discards the new snapshot and leaves
        // the previous one exactly where it was.
        if let Err(e) = Self::rotate_generations(destination) {
            let _ = std::fs::remove_file(&snapshot);
            return Err(e);
        }
        // Same-directory rename: an atomic replace on one filesystem. Should
        // this still fail, the previous snapshot is intact as generation 1 —
        // degraded, never lost.
        std::fs::rename(&snapshot, destination).map_err(|e| {
            let _ = std::fs::remove_file(&snapshot);
            CoreError::Internal(format!(
                "failed to move the verified backup into place at '{output_path}': {e}"
            ))
        })?;
        // Repair rotated generations created before hardening existed.
        for generation in 1..BACKUP_GENERATIONS {
            let _ = platform_core::file_hardening::harden_file(&Self::backup_generation_path(
                destination,
                generation,
            ));
        }
        Ok(())
    }

    /// Whether `destination` names the database file this connection reads.
    ///
    /// Two paths can name one file: `./live.db` vs `live.db`, a symlink, or
    /// case-insensitive names on macOS. The source path is what SQLite
    /// reports for the open connection; resolve both sides with
    /// `canonicalize` when destination exists, or compare the canonicalized
    /// parent plus the file name when it does not exist yet. An in-memory
    /// connection has no source path, so nothing is refused.
    fn destination_is_source(&self, destination: &Path) -> bool {
        let Some(source) = self.conn.path().filter(|p| !p.is_empty()) else {
            return false;
        };
        // The main file, `./live.db`, a symlink, and the live `-wal` / `-shm`
        // sidecars all resolve through the one shared predicate.
        recovery::path_targets_live_database(Path::new(source), destination)
    }

    /// Write a verified snapshot of the live database to a temporary file
    /// beside `destination`, returning that temporary path.
    ///
    /// C8: `destination` itself is never touched here, so a full disk, a
    /// permission failure or a crash mid-copy can only ever leave the previous
    /// snapshot intact. The temporary file is created **in the destination's
    /// own directory**, which makes the caller's final rename same-filesystem
    /// (atomic) by construction, and `PRAGMA integrity_check` runs on the
    /// written snapshot so a truncated copy is never promoted.
    ///
    /// Any failure removes the temporary file and returns a typed error.
    fn write_verified_snapshot(&self, destination: &Path) -> Result<PathBuf, CoreError> {
        let dest_str = destination.to_string_lossy();
        // RUST-03 semantics kept: a destination that exists and is not a file
        // is a typed error, not a rename that silently replaces a directory.
        if destination.exists() && !destination.is_file() {
            return Err(CoreError::Internal(format!(
                "backup destination '{dest_str}' exists and is not a file"
            )));
        }
        if destination.file_name().is_none() {
            return Err(CoreError::Internal(format!(
                "backup destination '{dest_str}' is not a file path"
            )));
        }

        let temp_path = destination.with_file_name({
            let mut name = destination.file_name().unwrap_or_default().to_os_string();
            name.push(format!(".tmp-{}", uuid::Uuid::now_v7()));
            name
        });

        let copy = (|| -> Result<(), CoreError> {
            let mut dst = rusqlite::Connection::open(&temp_path).map_err(|e| {
                CoreError::Internal(format!(
                    "failed to open backup temporary file '{}': {e}",
                    temp_path.display()
                ))
            })?;
            // rusqlite 0.31: `Backup::new` takes the two distinct connections;
            // `run_to_completion` copies the whole source database in chunks.
            // 512 pages (~2 MB) per chunk with a 10 ms pause yields to concurrent
            // writers between chunks (the online-backup contract) without the
            // ~250 ms × chunks sleep that made small backups take ~18 s.
            let backup = rusqlite::backup::Backup::new(self.conn, &mut dst).map_err(|e| {
                CoreError::Internal(format!(
                    "failed to start online backup to '{dest_str}': {e}"
                ))
            })?;
            backup
                .run_to_completion(512, std::time::Duration::from_millis(10), None)
                .map_err(|e| {
                    CoreError::Internal(format!("online backup to '{dest_str}' failed: {e}"))
                })?;
            drop(backup); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

            // Verify the SNAPSHOT, not the live database: a copy that came out
            // truncated must never be promoted over a good generation.
            let errors = Self::integrity_errors(&dst).map_err(|e| {
                CoreError::Internal(format!(
                    "failed to verify the backup snapshot for '{dest_str}': {e}"
                ))
            })?;
            if !errors.is_empty() {
                return Err(CoreError::Internal(format!(
                    "backup snapshot for '{dest_str}' failed integrity_check: {}",
                    errors.join("; ")
                )));
            }
            // Close the temporary connection before the rename — Windows keeps
            // an open handle on the file until the connection drops.
            drop(dst); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
            Ok(())
        })();

        match copy {
            Ok(()) => Ok(temp_path),
            Err(e) => {
                let _ = std::fs::remove_file(&temp_path);
                Err(e)
            }
        }
    }

    /// Rotate the backup generations beside `destination`.
    ///
    /// Called only once a verified snapshot exists: `destination` becomes
    /// generation 1, each older generation shifts one slot down, and the oldest
    /// is dropped, so [`BACKUP_GENERATIONS`] files survive in total. A failed
    /// backup never reaches this point, so it never rotates.
    ///
    /// Dropping the oldest generation and shifting the middle ones are
    /// best-effort (they only cost history); moving `destination` to
    /// generation 1 is fatal, because the new snapshot must not take its place
    /// before the old one has been preserved.
    fn rotate_generations(destination: &Path) -> Result<(), CoreError> {
        let last = BACKUP_GENERATIONS - 1;
        if last == 0 || !destination.exists() {
            return Ok(());
        }
        let oldest = Self::backup_generation_path(destination, last);
        if oldest.exists()
            && let Err(e) = std::fs::remove_file(&oldest)
        {
            tracing::warn!(
                event = "backup_rotation_failed",
                path = %oldest.display(),
                error = %e,
                "could not drop the oldest backup generation"
            );
        }
        for generation in (1..last).rev() {
            let from = Self::backup_generation_path(destination, generation);
            if !from.exists() {
                continue;
            }
            let to = Self::backup_generation_path(destination, generation + 1);
            if let Err(e) = std::fs::rename(&from, &to) {
                tracing::warn!(
                    event = "backup_rotation_failed",
                    from = %from.display(),
                    to = %to.display(),
                    error = %e,
                    "could not shift an older backup generation"
                );
            }
        }
        let first = Self::backup_generation_path(destination, 1);
        std::fs::rename(destination, &first).map_err(|e| {
            CoreError::Internal(format!(
                "failed to rotate the previous backup to '{}': {e}",
                first.display()
            ))
        })
    }

    /// Path of backup generation `generation` for `destination`.
    ///
    /// Generation 0 is `destination` itself (`<db>.backup.db`); generation 1
    /// is its sibling `<db>.backup.1.db`, and so on — the generation number
    /// goes before the extension, so every generation shares the `.db` suffix
    /// the backup family is recognised by. `generation` must be below
    /// [`BACKUP_GENERATIONS`].
    fn backup_generation_path(destination: &Path, generation: usize) -> PathBuf {
        debug_assert!(generation < BACKUP_GENERATIONS);
        if generation == 0 {
            return destination.to_path_buf();
        }
        let mut name = destination.file_stem().unwrap_or_default().to_os_string();
        name.push(format!(".{generation}"));
        let extension = destination.extension().unwrap_or_default().to_os_string();
        if !extension.is_empty() {
            name.push(".");
            name.push(extension);
        }
        destination.with_file_name(name)
    }

    /// Check database integrity using SQLite's `PRAGMA integrity_check`.
    ///
    /// Returns `Ok(())` if the database passes all integrity checks.
    /// Returns `Err(CoreError)` with a detailed message if corruption
    /// is detected (the error message includes the specific failures
    /// reported by SQLite).
    ///
    /// # Performance
    ///
    /// `integrity_check` scans every page in the database. On large
    /// databases (>1 GB), this may take several seconds. Call this at
    /// startup or on a background thread, not in a hot path.
    pub fn check_integrity(&self) -> Result<(), CoreError> {
        let errors = Self::integrity_errors(self.conn)?;

        if errors.is_empty() {
            Ok(())
        } else {
            Err(CoreError::Internal(format!(
                "database corruption detected: {}",
                errors.join("; ")
            )))
        }
    }

    /// Run `PRAGMA integrity_check` on `conn` and return SQLite findings.
    ///
    /// A healthy database reports the single row `ok`; anything else is a
    /// corruption message. Split out of [`Self::check_integrity`] so the same
    /// check can run against the freshly written backup snapshot, which is not
    /// reachable through `&self`.
    fn integrity_errors(conn: &Connection) -> Result<Vec<String>, CoreError> {
        let mut stmt = conn.prepare("PRAGMA integrity_check")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;

        let mut errors = Vec::new();
        for row in rows {
            let msg = row?;
            if msg != "ok" {
                errors.push(msg);
            }
        }
        Ok(errors)
    }

    /// Check for tenant-foreign rows in a desktop store database.
    ///
    /// Desktop POS databases are scoped by construction to a single store
    /// (`default` tenant) — every `products` / `users` row is expected to
    /// carry `tenant_id = 'default'`. A row with any other tenant means a
    /// sync/restore mishap planted another tenant's data into this store
    /// (the audit in the plan doc: don't sprinkle 40+ `WHERE tenant_id`
    /// clauses; scope by construction + fail loudly if a foreign row ever
    /// appears).
    ///
    /// Returns `Ok(())` when no foreign rows exist (the normal state).
    /// Returns `Err(CoreError)` naming the offending table(s) — the caller
    /// should refuse to start until the data is reconciled.
    ///
    /// # Performance
    ///
    /// Two indexed COUNT queries (`idx_products_tenant` / `idx_users_tenant`)
    /// — effectively O(log n) each, so safe to call at every startup.
    pub fn check_tenant_integrity(&self) -> Result<(), CoreError> {
        let mut violations: Vec<String> = Vec::new();

        for (table, index) in [
            ("products", "idx_products_tenant"),
            ("users", "idx_users_tenant"),
        ] {
            let count: i64 = self.conn.query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE tenant_id != 'default'"),
                [],
                |row| row.get(0),
            )?;
            if count > 0 {
                violations.push(format!(
                    "{table}: {count} row(s) with tenant_id != 'default' (index {index} exists)"
                ));
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(CoreError::Internal(format!(
                "foreign-tenant rows detected in desktop store database — refusing to start: {}",
                violations.join("; ")
            )))
        }
    }

    /// Attempt to repair a corrupted database by rebuilding it via `VACUUM INTO`.
    ///
    /// Creates a clean copy of the database at `output_path`. The original
    /// database is not modified. **The output file is overwritten if it
    /// already exists.** After repair, callers should:
    /// 1. Verify the output with `check_integrity()` on the new connection
    /// 2. Replace the original file with the repaired copy
    /// 3. Re-open the database
    ///
    /// # Errors
    ///
    /// Returns `CoreError` if the backup fails (e.g., the database is too
    /// corrupt to read, the output path is not writable, or an existing
    /// destination could not be removed — RUST-03).
    pub fn repair_to(&self, output_path: &str) -> Result<(), CoreError> {
        // C8: the destination is prepared, written and verified by `backup`
        // itself, which owns the RUST-03 destination checks (permission denied,
        // directory target) and never destroys the previous snapshot on failure.
        self.backup(output_path).map_err(|e| {
            CoreError::Internal(format!(
                "database repair failed — backup to '{output_path}': {e}"
            ))
        })
    }
}

// ── Default helpers for row mapping ──────────────────────────────────

/// Map a row's `currency` column, refusing a value the domain does not know.
///
/// The parse-and-wrap-into-a-rusqlite-error dance is identical at every money
/// row mapper; it used to be copied by hand at twelve of them.
pub(crate) fn row_currency(row: &rusqlite::Row<'_>) -> rusqlite::Result<crate::Currency> {
    let text: String = row.get("currency")?;
    text.parse::<crate::Currency>().map_err(|e| {
        rusqlite::Error::ToSqlConversionFailure(
            std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()).into(),
        )
    })
}

/// Exact booleans only: no schema CHECK on `is_active`, so a stored value
/// outside {0, 1} is legacy/imported/mirrored material — refuse it here
/// instead of reporting a 2 / -1 row as active and sellable.
pub(crate) fn exact_bool(field: &'static str, value: i64) -> Result<bool, CoreError> {
    let message = format!("0 or 1, got {value}");
    matches!(value, 0 | 1)
        .then_some(value == 1)
        .ok_or(CoreError::Validation { field, message })
}

pub(crate) fn exact_stored_is_active<T>((value, is_active): (T, i64)) -> Result<T, CoreError> {
    exact_bool("is_active", is_active).map(|_| value)
}

/// Build a [`crate::Product`] from a `rusqlite::Row`, plus its raw
/// `is_active` for [`exact_stored_is_active`]. All `products` columns
/// must be present in the result set.
pub(crate) fn row_to_product(row: &rusqlite::Row) -> rusqlite::Result<(crate::Product, i64)> {
    let sku_str: String = row.get("sku")?;
    let cur_str: String = row.get("currency")?;
    let barcode_raw: Option<String> = row.get("barcode")?;
    // Use Option<String> for nullable column — reads NULL as None
    // rather than swallowing errors via .ok().
    let product_type_str: Option<String> = row.get("product_type")?;
    // One bad row must not take a listing down: keep mapping it and let
    // parse_stored_or_default warn (its docs carry why the Retail fallback is
    // ambiguous). Parsed here rather than in the literal below because
    // `sku_str` moves into `Sku::new` there.
    let product_type = crate::ProductType::parse_stored_or_default(
        product_type_str.as_deref(),
        &sku_str,
        "db::row_to_product",
    );
    let is_active: i64 = row.get("is_active")?;
    let product = crate::Product {
        id: row.get("id")?,
        sku: crate::Sku::new(sku_str),
        name: row.get("name")?,
        price: Money {
            minor_units: row.get("price_minor")?,
            currency: cur_str.parse::<Currency>().map_err(|e| {
                rusqlite::Error::ToSqlConversionFailure(
                    std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()).into(),
                )
            })?,
        },
        category_id: row.get("category_id")?,
        barcode: barcode_raw.and_then(|s| foundation::Barcode::new(&s).ok()),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        price_updated_at: row.get("price_updated_at")?,
        // Every column the `products` table declares NOT NULL ... DEFAULT is read
        // with `?`, not `unwrap_or`. rusqlite maps NULL to `None` for an
        // `Option<T>` target and to the target's own type otherwise, so the
        // `.unwrap_or(..)` forms bought nothing for a NULL — they only ever
        // fired on a real error (a missing column, a type mismatch, a corrupt
        // page) and replaced it with a plausible default. That is the worst
        // shape in this family: `row_to_product` maps EVERY product in every
        // listing, so one bad read would have produced a product silently
        // carrying `cost_minor: 0` or `is_active: false` rather than an error.
        // The nullable TEXT columns likewise need no help — `Option<String>`
        // already reads NULL as `None`, which the comment above already says.
        track_serial: row.get::<_, i64>("track_serial")? != 0,
        product_type,
        version: row.get("version")?,
        cost_minor: row.get("cost_minor")?,
        brand: row.get("brand")?,
        rack_location: row.get("rack_location")?,
        notes: row.get("notes")?,
        unit: row.get("unit")?,
        is_active: is_active == 1,
        default_supplier_id: row.get("default_supplier_id")?,
        image_hash: row.get("image_hash")?,
    };
    Ok((product, is_active))
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod recovery_tests;
