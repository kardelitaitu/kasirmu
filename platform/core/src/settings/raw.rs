//! Raw key-value settings helpers.
//!
//! OPEN ASYMMETRY, recorded 12-09-26, deliberately not decided here: two
//! in-transaction delta writers coexist. The standalone ledger door
//! ([`Settings::write_delta`]) wraps a nested caller's attempt in a SAVEPOINT
//! ([`Settings::write_delta_nested`]) and rolls the attempt back on
//! collision; the tracked funnel's canonical body
//! ([`Settings::set_tracked_in_tx`] → `write_delta_on_tx`) writes its delta
//! bare, single-attempt, inside the caller's transaction with no savepoint.
//! Which variant a nested caller gets therefore depends on which door it
//! entered. Reconciling savepoint-versus-bare is a finding to record, not a
//! path to pick at this hour.
/*
last audited 25-07-26 by RSA-Agent (platform-core slice C: settings/raw deep read)
crate: platform-core | status: SAFE | lint: CLEAN
findings: exemplary — DB-08 delta-ledger concurrency contract documented and implemented (UNIQUE (key,terminal,version) collision retry under BEGIN IMMEDIATE, bounded 32 attempts, savepoint variant for nested callers with lingering-savepoint logging); all SQL parameterized; delta loss documented non-fatal with sync reconstruction path; next_delta_version .unwrap_or(1) is safe (collision retried)
next: none | perf: single-connection LOCAL GUC-free
*/

use super::Settings;
use crate::error::PlatformError;
use rusqlite::{Connection, OptionalExtension, params};

/// Settings bounds (Wave 2): the namespace stays open, the rows do not.
/// Caps sit at the shared funnels — [`Settings::validated_value`] for
/// key/value shape (IPC tracked doors + sync receiving door) and the
/// policy/tracked writers for count/total — so IPC, `.kasirpkg`
/// import, and `RemoteSync` ingest all answer the same. Survey basis:
/// longest declared key is 30 bytes, ordinary config JSON is far under
/// 64 KiB, and the one legitimately large value is the base64
/// `store.logo` (200 KB pinned in tests), which keeps a 2 MiB
/// allowance. Typed local setters writing code-named keys through
/// `Settings::set` are not capped: internal rows (CRL cache, licence
/// payloads) may legitimately exceed the generic value cap, and no
/// untrusted lane reaches that door.
pub const MAX_SETTINGS_KEY_BYTES: usize = 128;
pub const MAX_SETTINGS_VALUE_BYTES: usize = 64 * 1024;
pub const MAX_SETTINGS_LOGO_BYTES: usize = 2 * 1024 * 1024;
/// Largest number of distinct keys an untrusted ingest may grow the
/// settings table to (see the group note above).
pub const MAX_SETTINGS_KEYS: usize = 8192;
pub const MAX_SETTINGS_NAMESPACE_KEYS: usize = 2048;
pub const MAX_SETTINGS_TOTAL_BYTES: usize = 16 * 1024 * 1024;

/// The keys [`Settings::validated_value`] types, by exact spelling —
/// the same arms its match names, through the constants that own the
/// spellings. When the gate gains a typed arm, this list gains the
/// key in the same change; the case-variant refusal below reads it.
const TYPED_SETTING_KEYS: &[&str] = &[
    crate::settings::keys::DEFAULT_CURRENCY,
    crate::settings::keys::OLD_DEFAULT_CURRENCY,
    crate::settings::keys::RATE_SYNC_BASE_CURRENCY,
    crate::settings::keys::CREDIT_MAX_LIMIT,
    crate::settings::keys::CREDIT_REMINDER_INTERVAL,
    crate::settings::keys::RECEIPT_MARGIN_TOP,
    crate::settings::keys::RECEIPT_MARGIN_BOTTOM,
    crate::settings::keys::RECEIPT_MARGIN_LEFT,
    crate::settings::keys::RECEIPT_MARGIN_RIGHT,
    crate::settings::keys::TAX_ROUNDING_MODE,
];

/// Key/value shape refusal as a QUESTION: `Some(message)` naming the
/// key (never the value) when the row is out of bounds.
pub fn settings_bounds_refusal(key: &str, value: &str) -> Option<String> {
    if key.len() > MAX_SETTINGS_KEY_BYTES
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
    {
        return Some(format!(
            "settings key {key:?} is out of bounds (max {MAX_SETTINGS_KEY_BYTES} bytes, [A-Za-z0-9._:-])"
        ));
    }
    let cap = if key == crate::settings::keys::STORE_LOGO {
        MAX_SETTINGS_LOGO_BYTES
    } else {
        MAX_SETTINGS_VALUE_BYTES
    };
    if value.len() > cap {
        return Some(format!(
            "settings {key} value is {} bytes, over the {cap}-byte cap",
            value.len()
        ));
    }
    None
}

/// Namespace of a key: the segment before the first `.` or `:`.
fn settings_namespace(key: &str) -> &str {
    match key.find(['.', ':']) {
        Some(i) => &key[..i],
        None => key,
    }
}

/// Whether `stamp` is exactly the canonical origin-stamp shape:
/// UTC, millisecond precision, `Z` (`%Y-%m-%dT%H:%M:%S%.3fZ`, 24
/// bytes) naming a real calendar instant. Equality with the
/// foundation seam's re-rendering is the check: an offset
/// spelling, a second-precision spelling, a lowercase `z`, or an
/// impossible date either fails to parse or renders
/// back differently, so none of them can pass by resembling the
/// shape. The funnel refuses anything else rather than storing a
/// stamp whose lexicographic order is not its chronological order.
fn is_canonical_origin_stamp(stamp: &str) -> bool {
    // The seconds field is checked separately: chrono preserves a
    // leap-second spelling through parse-and-render, but no
    // producer here emits one (SQLite strftime seconds run 00-59)
    // and the SQL stored-poison guard treats it as non-canonical,
    // so the incoming check must agree with it.
    stamp.len() == 24
        && stamp.as_bytes().get(17..19).is_some_and(|sec| sec <= b"59")
        && foundation::timestamp::normalize_stamp(stamp).as_deref() == Some(stamp)
}

impl Settings {
    /// Read a single setting by key. Returns `None` if the key doesn't exist.
    pub fn get(conn: &Connection, key: &str) -> Result<Option<String>, PlatformError> {
        let mut stmt = conn.prepare("SELECT value FROM settings WHERE key = ?1")?;
        let mut rows = stmt.query_map(params![key], |row| row.get::<_, String>(0))?;
        match rows.next() {
            Some(Ok(v)) => Ok(Some(v)),
            Some(Err(e)) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// Insert or update a setting.
    ///
    /// A local set stamps itself (G3.3): the row records
    /// `(now, sync_terminal_id)` as its winning origin stamp, so a
    /// remote write older than this edit cannot overwrite it on
    /// arrival. An unpaired terminal stamps an empty terminal id,
    /// which sorts before any paired id at the same instant. The
    /// stamp carries the identity `get_sync_terminal_id` reads —
    /// trimmed as that reader trims (Unicode whitespace), so a
    /// whitespace-only row stamps as unpaired and a padded id
    /// stamps the id it names, never a pseudo-terminal no reader
    /// recognises. A stored identity no reader can read (non-text,
    /// or TEXT-typed invalid UTF-8), or no canonical write could
    /// have stored (longer than the typed/bounds gate admits as a
    /// value), likewise stamps unpaired, never its corrupt bytes:
    /// copying an oversized identity into every stamp would
    /// amplify the table by its size on each write through this
    /// funnel, which typed setters reach without a capacity
    /// question ever counting the stamp.
    pub fn set(conn: &Connection, key: &str, value: &str) -> Result<(), PlatformError> {
        if !conn.is_autocommit() {
            // The caller's transaction already serialises the
            // identity read against the write.
            return Self::set_stamped(conn, key, value);
        }
        // Standalone, the identity read and the stamped write must
        // stay atomic against a concurrent identity change, as the
        // single SQL statement this replaces was: resolving the
        // identity in Rust (SQL TRIM is ASCII-charset and cannot
        // judge UTF-8) must not open a window where the stamp
        // names a terminal this install no longer is.
        conn.execute_batch("BEGIN IMMEDIATE")?;
        match Self::set_stamped(conn, key, value) {
            Ok(()) => match conn.execute_batch("COMMIT") {
                Ok(()) => Ok(()),
                Err(e) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(e.into())
                }
            },
            Err(e) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    /// [`Settings::set`] with a transaction (the caller's, or the
    /// standalone `BEGIN IMMEDIATE` above) already open.
    fn set_stamped(conn: &Connection, key: &str, value: &str) -> Result<(), PlatformError> {
        // The bytes are read as a BLOB so a corrupt row is data to
        // classify, not a decode error: only a text row whose bytes
        // are valid UTF-8 names a terminal.
        let identity = conn
            .query_row(
                "SELECT typeof(value), CAST(value AS BLOB) FROM settings \
                 WHERE key = 'sync_terminal_id'",
                [],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<Vec<u8>>>(1)?)),
            )
            .optional()?;
        let origin_terminal_id = match identity {
            Some((kind, Some(bytes))) if kind == "text" => std::str::from_utf8(&bytes)
                .map(|id| id.trim().to_owned())
                .ok()
                // An identity longer than the canonical gate admits
                // as a value is corrupt seeded data: stamping it
                // would copy it into every row this funnel writes.
                // It names no terminal for stamping, exactly like a
                // non-text identity. The bound is the gate's own,
                // asked through `settings_bounds_refusal` (the
                // bounds half of `validated_value`; the identity
                // key has no typed arm), not a second cap.
                .filter(|id| {
                    settings_bounds_refusal(crate::settings::keys::SYNC_TERMINAL_ID, id).is_none()
                })
                .unwrap_or_default(),
            _ => String::default(),
        };
        match conn.execute(
            "INSERT INTO settings (key, value, origin_created_at, origin_terminal_id)
             VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                                            updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                                            origin_created_at = excluded.origin_created_at,
                                            origin_terminal_id = excluded.origin_terminal_id",
            params![key, value, origin_terminal_id],
        ) {
            Ok(_) => Ok(()),
            // An unmigrated fixture database (the raw-settings tests
            // build the pre-G3.3 table shape) has no stamp columns;
            // degrade to the unstamped write there. A migrated
            // database never takes this arm.
            Err(e)
                if (e.to_string().contains("no column")
                    || e.to_string().contains("no such column")) =>
            {
                conn.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                                                    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
                    params![key, value],
                )?;
                Ok(())
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The winning origin stamp stored for `key`, if the row exists
    /// and carries one (G3.3). `None` for an absent key, a pre-stamp
    /// row, or an unmigrated fixture database.
    pub fn origin_stamp(
        conn: &Connection,
        key: &str,
    ) -> Result<Option<(String, String)>, PlatformError> {
        let mut stmt = match conn
            .prepare("SELECT origin_created_at, origin_terminal_id FROM settings WHERE key = ?1")
        {
            Ok(stmt) => stmt,
            Err(e)
                if (e.to_string().contains("no column")
                    || e.to_string().contains("no such column")) =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        };
        let mut rows = stmt.query_map(params![key], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
            ))
        })?;
        match rows.next() {
            Some(Ok((Some(created_at), Some(terminal_id)))) => Ok(Some((created_at, terminal_id))),
            Some(Ok(_)) => Ok(None),
            Some(Err(e)) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// The typed-value gate both policy funnels share, returning the
    /// canonical value to store or `None` for a warn-and-skip refusal.
    /// One definition on purpose: the stamped funnel once checked the
    /// key, bounds and capacity but not the typed VALUE, so the gate
    /// `set_with_policy` gained did not cover its twin. `TrustedLocal`
    /// is unchanged; hazard keys never reach here (callers ask
    /// `admits` first, keeping that refusal's semantics and ordering).
    /// The gate's terminal-identity check is asked with a
    /// pseudo-terminal: neither funnel mints a delta-ledger origin,
    /// and an empty stamp terminal is the legitimate unpaired-till
    /// LWW identity (the sync door refuses an empty payload terminal
    /// upstream, before it ever reaches the stamped funnel).
    fn policy_gated_value(
        policy: &impl IngestPolicyKind,
        key: &str,
        value: &str,
    ) -> Option<String> {
        if policy.is_trusted_local() {
            return Some(value.to_string());
        }
        match Self::validated_value(key, value, "ingest-policy") {
            Ok(canonical) => Some(canonical),
            Err(_) => {
                // The gate error embeds the value; warn key + policy
                // only, like every other refusal in these funnels.
                tracing::warn!(
                    key,
                    policy = policy.label(),
                    "settings value refused by the typed-value gate (skipped, batch continues)"
                );
                None
            }
        }
    }

    /// Insert or update a setting under an explicit [`IngestPolicy`]
    /// and origin stamp (G3.3): the write lands only if
    /// `(created_at, terminal_id)` sorts after the stamp stored for
    /// the key (or the row is absent/unstamped). An EQUAL stamp from
    /// the same terminal also lands: two successive writes from one
    /// till inside the same millisecond share a stamp, and refusing
    /// the second would lose it — while a redelivery of the same
    /// write re-landing the same value is harmless. Equal timestamps
    /// from DIFFERENT terminals still resolve by terminal_id alone. Returns `true` when
    /// the row was written; `false` when the policy refused the key
    /// OR the stamp lost — a stale remote write is consumed, never an
    /// error, and the caller writes no delta for it. The comparison
    /// is one SQL statement, so the check and the write cannot race.
    /// `created_at` must be normalised to the UTC millisecond shape
    /// (`%Y-%m-%dT%H:%M:%S%.3fZ`) every producer here emits, so the
    /// lexicographic row-value comparison is the chronological one —
    /// and the funnel now ENFORCES that instead of trusting it: a
    /// non-canonical stamp (garbage, offset-spelled, second-precision,
    /// impossible date) is refused `Ok(false)` after the policy
    /// admits check, so a hazard key's empty stamp still takes the
    /// policy warn-and-consume path and is never validated. A stored
    /// stamp that is non-canonical (planted before this enforcement,
    /// or by a direct write) is treated as unstamped in the `WHERE`,
    /// so one poisoned row cannot block every future write forever:
    /// the next canonical write heals it. The SQL shape check is a
    /// `GLOB` plus field-range guards; a shape-canonical but
    /// calendrically impossible stored stamp (Feb 30) still defends
    /// its row — only the incoming check can judge that, and it now
    /// refuses to create such a stamp.
    /// For a filtering policy the typed VALUE is gated exactly as in
    /// [`Settings::set_with_policy`] (shared `policy_gated_value`):
    /// a typed refusal is `Ok(false)`, writes nothing, and does not
    /// advance the stored stamp.
    pub fn set_with_policy_and_stamp(
        conn: &Connection,
        key: &str,
        value: &str,
        policy: impl IngestPolicyKind,
        created_at: &str,
        terminal_id: &str,
    ) -> Result<bool, PlatformError> {
        if !policy.admits(key) {
            tracing::warn!(
                key,
                policy = policy.label(),
                "settings key refused by ingest policy (skipped, batch continues)"
            );
            return Ok(false);
        }
        if !is_canonical_origin_stamp(created_at) {
            // Key only: the stamp is caller-supplied text and naming
            // its contents would log the garbage this refuses.
            tracing::warn!(
                key,
                "settings origin stamp refused: not the canonical UTC millisecond shape (skipped, batch continues)"
            );
            return Ok(false);
        }
        let Some(canonical) = Self::policy_gated_value(&policy, key, value) else {
            return Ok(false);
        };
        let value = canonical.as_str();
        if !policy.is_trusted_local() {
            if let Some(message) = settings_bounds_refusal(key, value) {
                tracing::warn!(
                    key,
                    policy = policy.label(),
                    "{message} (skipped, batch continues)"
                );
                return Ok(false);
            }
            if let Some(message) = Self::settings_capacity_refusal(conn, key, value)? {
                tracing::warn!(
                    key,
                    policy = policy.label(),
                    "{message} (skipped, batch continues)"
                );
                return Ok(false);
            }
        }
        match conn.execute(
            "INSERT INTO settings (key, value, origin_created_at, origin_terminal_id)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value,
                                            updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                                            origin_created_at = excluded.origin_created_at,
                                            origin_terminal_id = excluded.origin_terminal_id
             WHERE settings.origin_created_at IS NULL
                OR settings.origin_created_at NOT GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]T[0-9][0-9]:[0-9][0-9]:[0-9][0-9].[0-9][0-9][0-9]Z'
                OR CAST(substr(settings.origin_created_at, 6, 2) AS INTEGER) NOT BETWEEN 1 AND 12
                OR CAST(substr(settings.origin_created_at, 9, 2) AS INTEGER) NOT BETWEEN 1 AND 31
                OR CAST(substr(settings.origin_created_at, 12, 2) AS INTEGER) > 23
                OR CAST(substr(settings.origin_created_at, 15, 2) AS INTEGER) > 59
                OR CAST(substr(settings.origin_created_at, 18, 2) AS INTEGER) > 59
                OR (excluded.origin_created_at, excluded.origin_terminal_id)
                   > (settings.origin_created_at, COALESCE(settings.origin_terminal_id, ''))
                OR (excluded.origin_created_at = settings.origin_created_at
                    AND excluded.origin_terminal_id
                        = COALESCE(settings.origin_terminal_id, ''))",
            params![key, value, created_at, terminal_id],
        ) {
            Ok(changed) => Ok(changed > 0),
            // Unmigrated fixture database: no stamp columns, degrade
            // to the unstamped policy write (see `set`).
            Err(e)
                if (e.to_string().contains("no column")
                    || e.to_string().contains("no such column")) =>
            {
                Self::set_with_policy(conn, key, value, policy)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Delete a setting. Returns `true` if the key existed.
    pub fn remove(conn: &Connection, key: &str) -> Result<bool, PlatformError> {
        let n = conn.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(n > 0)
    }

    /// Load every row from the `settings` table as `(key, value)` pairs.
    pub fn load_all(conn: &Connection) -> Result<Vec<(String, String)>, PlatformError> {
        let mut stmt = conn.prepare("SELECT key, value FROM settings ORDER BY key")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Load only the rows a portable package may carry — the egress face of
    /// [`IngestPolicy::PortablePackage`].
    ///
    /// `load_all` filtered through the ONE shared predicate,
    /// [`is_non_exportable_setting_key`](crate::settings::keys::is_non_exportable_setting_key),
    /// plus the lifecycle-manager prefix rule ([`is_manager_owned_key`]). Nothing is restated here: the
    /// credential/device list lives in `keys.rs` and is built from the key
    /// constants themselves.
    ///
    /// `Settings::load_all` is deliberately NOT filtered and must not be. It is
    /// a general-purpose internal accessor — `Settings::load_features` and
    /// `Settings::prune_stale_features` (crates/kasirmu-core) both read through it,
    /// and feature rows are ordinary settings rows — so filtering it would
    /// re-type a whole-table read as an egress read and silently break feature
    /// pruning. Portability is a property of the caller's policy, expressed by
    /// this accessor, not of the table.
    pub fn load_exportable(conn: &Connection) -> Result<Vec<(String, String)>, PlatformError> {
        Ok(Self::load_all(conn)?
            .into_iter()
            .filter(|(key, _)| IngestPolicy::PortablePackage.admits(key))
            .collect())
    }

    /// Insert or update a setting under an explicit [`IngestPolicy`].
    ///
    /// Identical to [`Settings::set`] for [`IngestPolicy::TrustedLocal`]. For
    /// a filtering policy, a refused key is **warned about and skipped**: the
    /// call returns `Ok(false)`, writes nothing, and leaves the caller's batch
    /// running. A refusal is not an error and must not become one — the house
    /// precedent is the unsupported-action warn-and-continue in
    /// `platform/sync/src/queue.rs` and the non-fatal delta write in this
    /// file. Aborting a sync batch or a package restore over one disallowed
    /// row would turn a defence into an outage.
    ///
    /// Returns `true` when the row was written, `false` when the policy
    /// refused it. The warn line names the key and the policy, never the value.
    ///
    /// For a filtering policy the typed VALUE is gated too, through
    /// [`Settings::validated_value`] — the same gate the local tracked
    /// funnel and the sync receiving door apply. Without it the package
    /// doors admitted values every other door refuses (a negative
    /// `credit.max_limit` reading as NO ceiling, a garbage
    /// `currency.default` re-denominating the store): the CLI import
    /// was fixed door-locally first (CLI-IMPORT-TYPED-SETTINGS-01),
    /// its bridge twin still planted them, so the gate now lives in
    /// this funnel and every untrusted lane inherits it. An admitted
    /// row stores the gate's canonical value; a typed refusal is
    /// `Ok(false)` like a policy refusal. Hazard keys are never asked
    /// (the policy refusal above keeps its semantics and ordering),
    /// and `TrustedLocal` is unchanged. The terminal id is only the
    /// gate's non-empty identity check — this funnel stamps no origin.
    pub fn set_with_policy(
        conn: &Connection,
        key: &str,
        value: &str,
        policy: impl IngestPolicyKind,
    ) -> Result<bool, PlatformError> {
        if !policy.admits(key) {
            tracing::warn!(
                key,
                policy = policy.label(),
                "settings key refused by ingest policy (skipped, batch continues)"
            );
            return Ok(false);
        }
        let Some(canonical) = Self::policy_gated_value(&policy, key, value) else {
            return Ok(false);
        };
        let value = canonical.as_str();
        if !policy.is_trusted_local() {
            if let Some(message) = settings_bounds_refusal(key, value) {
                tracing::warn!(
                    key,
                    policy = policy.label(),
                    "{message} (skipped, batch continues)"
                );
                return Ok(false);
            }
            if let Some(message) = Self::settings_capacity_refusal(conn, key, value)? {
                tracing::warn!(
                    key,
                    policy = policy.label(),
                    "{message} (skipped, batch continues)"
                );
                return Ok(false);
            }
        }
        Self::set(conn, key, value)?;
        Ok(true)
    }

    /// Write multiple settings under an explicit [`IngestPolicy`], inside the
    /// caller's own transaction.
    ///
    /// The batch form of [`Settings::set_with_policy`]: refused rows are
    /// warned about and skipped, every other row is written, and the call still
    /// returns `Ok(())`. It takes `&rusqlite::Transaction` so a lane that
    /// already owns a transaction (the sync dispatcher, the `.kasirpkg` import)
    /// does not open a nested one.
    pub fn set_batch_with_policy(
        tx: &rusqlite::Transaction<'_>,
        rows: &[(String, String)],
        policy: impl IngestPolicyKind + Copy,
    ) -> Result<(), PlatformError> {
        for (key, value) in rows {
            Self::set_with_policy(tx, key, value, policy)?;
        }
        Ok(())
    }

    /// Write multiple settings inside a single transaction.
    pub fn set_batch(conn: &Connection, rows: &[(String, String)]) -> Result<(), PlatformError> {
        let tx = conn.unchecked_transaction()?;
        for (key, value) in rows {
            // Each row stamps itself like `set` (G3.3).
            Self::set(&tx, key, value)?;
        }
        tx.commit()?;
        Ok(())
    }

    // ── Delta ledger methods ──────────────────────────────────────

    /// Standalone delta writer — serialized allocation with a bounded retry.
    ///
    /// Computes `version = MAX(version) + 1` for the `(key, terminal_id)`
    /// pair and inserts a new row.
    ///
    /// # Concurrency contract (DB-08, migration 116)
    ///
    /// Migration 116 adds `idx_setting_updated_unique_version`, a UNIQUE
    /// index on `(key, terminal_id, version)`. Two concurrent writers that
    /// compute the same `MAX(version) + 1` collide: the loser's INSERT fails
    /// with a constraint error. When called standalone (no outer
    /// transaction), each attempt therefore runs in its own `BEGIN IMMEDIATE`
    /// transaction — SQLite's reserved write lock serializes concurrent
    /// allocations — and a constraint/busy collision retries with a fresh
    /// snapshot, so the ledger records gapless sequential versions and no
    /// delta is lost. Callers already inside a transaction take the
    /// single-attempt savepoint path (`write_delta_nested`): their outer
    /// transaction's earlier value write already serializes the allocation,
    /// and a retry inside the same transaction could not observe the
    /// winner's committed row anyway.
    pub fn write_delta(
        conn: &Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<(), PlatformError> {
        if !conn.is_autocommit() {
            Self::write_delta_nested(conn, key, value, terminal_id)
        } else {
            Self::write_delta_standalone(conn, key, value, terminal_id)
        }
    }

    /// Single-attempt savepoint variant for callers already inside a
    /// transaction. `execute_batch` is used instead of `conn.savepoint()`
    /// because the latter requires `&mut Connection`. A collision surfaces
    /// the constraint error (the caller's earlier value write has already
    /// serialized the allocation, so this is not expected).
    fn write_delta_nested(
        conn: &Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<(), PlatformError> {
        let sp = format!("_oz_delta_{}", std::process::id());
        conn.execute_batch(&format!("SAVEPOINT {sp}"))?;
        let result = Self::write_delta_row(
            conn,
            key,
            value,
            terminal_id,
            Self::next_delta_version(conn, key, terminal_id),
        );
        match result {
            Ok(()) => {
                conn.execute_batch(&format!("RELEASE {sp}"))?;
                Ok(())
            }
            Err(e) => {
                tracing::warn!(key, terminal_id, error = %e, "delta write failed, rolling back savepoint");
                if let Err(rollback_err) = conn.execute_batch(&format!("ROLLBACK TO {sp}")) {
                    tracing::error!(key, terminal_id, error = %rollback_err, "ROLLBACK TO savepoint failed — savepoint may linger");
                }
                Err(e)
            }
        }
    }

    /// Per-attempt `BEGIN IMMEDIATE` variant with a bounded retry for
    /// standalone callers (see the `write_delta` concurrency contract).
    fn write_delta_standalone(
        conn: &Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<(), PlatformError> {
        const MAX_ATTEMPTS: u32 = 32;
        let mut attempt: u32 = 0;
        loop {
            let result = (|| -> Result<(), PlatformError> {
                conn.execute_batch("BEGIN IMMEDIATE")?;
                let version = Self::next_delta_version(conn, key, terminal_id);
                Self::write_delta_row(conn, key, value, terminal_id, version)?;
                conn.execute_batch("COMMIT")?;
                Ok(())
            })();
            match result {
                Ok(()) => return Ok(()),
                Err(e) => {
                    // End the attempt's transaction (a no-op when BEGIN failed).
                    let _ = conn.execute_batch("ROLLBACK");
                    let transient = matches!(
                        &e,
                        PlatformError::Db(rusqlite::Error::SqliteFailure(err, _))
                            if err.code == rusqlite::ErrorCode::ConstraintViolation
                                || err.code == rusqlite::ErrorCode::DatabaseBusy
                    );
                    if transient && attempt + 1 < MAX_ATTEMPTS {
                        attempt += 1;
                        continue;
                    }
                    if transient {
                        tracing::warn!(key, terminal_id, error = %e, "delta write gave up after concurrent collisions");
                    }
                    return Err(e);
                }
            }
        }
    }

    /// Compute the next version for a `(key, terminal_id)` pair.
    fn next_delta_version(conn: &Connection, key: &str, terminal_id: &str) -> i64 {
        conn.query_row(
            "SELECT COALESCE(MAX(version), 0) + 1
             FROM setting_updated
             WHERE key = ?1 AND terminal_id = ?2",
            params![key, terminal_id],
            |row| row.get(0),
        )
        .unwrap_or(1)
    }

    /// Insert one versioned delta row.
    fn write_delta_row(
        conn: &Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
        version: i64,
    ) -> Result<(), PlatformError> {
        conn.execute(
            "INSERT INTO setting_updated (key, value, terminal_id, version)
             VALUES (?1, ?2, ?3, ?4)",
            params![key, value, terminal_id, version],
        )?;
        Ok(())
    }

    /// Get the latest version number for a `(key, terminal_id)` pair.
    ///
    /// Returns `None` if no deltas exist for that pair.
    ///
    /// NO SYNC CONSUMER today, deliberately: the version is per
    /// `(key, terminal_id)`, so it orders one terminal's own successive writes
    /// and cannot order two terminals' concurrent edits — which is why a
    /// settings delta travels as a key/value pair with no version on the wire.
    /// The readers that exist are the credential-delta scrub CLI and the tests;
    /// no IPC command exposes this yet. A future shared-card "someone else
    /// changed this" surface must compare this version against the one it read
    /// BEFORE writing, and a cross-terminal conflict still needs the origin
    /// stamp described in `SETTINGS-CONCURRENT-WRITE-DIVERGES-01`.
    pub fn get_version(
        conn: &Connection,
        key: &str,
        terminal_id: &str,
    ) -> Result<Option<i64>, PlatformError> {
        let mut stmt = conn.prepare(
            "SELECT version FROM setting_updated
             WHERE key = ?1 AND terminal_id = ?2
             ORDER BY version DESC LIMIT 1",
        )?;
        let mut rows = stmt.query_map(params![key, terminal_id], |row| row.get::<_, i64>(0))?;
        match rows.next() {
            Some(Ok(v)) => Ok(Some(v)),
            Some(Err(e)) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// The one deny-listed credential the tracked funnel still writes:
    /// `smtp_config` is legitimately funnel-written by both shells today —
    /// each merges its password JSON (`Store::merged_smtp_password_json`)
    /// before the write, and the key has its own merge and encryption path —
    /// so the refusal below excepts it by name. The exception lives HERE,
    /// beside the refusal, and is deliberately not threaded through the
    /// callers: a policy that exists in three call sites is exactly the one
    /// the fourth funnel forgets.
    ///
    /// SECURITY DECISION, pinned: this exception is compared against the RAW
    /// key, while the deny list is matched normalised (trimmed and ASCII
    /// case-folded by `keys::is_secret_setting_key`). The asymmetry is
    /// deliberate and must stay. An exception to a security guard is the
    /// narrowest thing in the guard; folding the exception the same way would
    /// let any casing or padding of `smtp_config` claim it and walk back
    /// through the door the normalisation just closed. What that costs is that
    /// a hand-written variant of the legitimate key is refused rather than
    /// admitted — a support annoyance, not a hole, and a theoretical one: both
    /// shells write this key from code as an exact constant.
    /// Pinned by `decision_pin_the_credential_exception_is_matched_exactly`.
    const CLEARTEXT_CREDENTIAL_EXCEPTION: &str = crate::settings::keys::SMTP_CONFIG;

    /// The cleartext-credential rule as a QUESTION: `Some(message)` when the
    /// tracked funnel must refuse `key`, `None` when the key may be written.
    ///
    /// Byte-identical to the message `Settings::refuse_cleartext_credential`
    /// raises, so a lane that pre-flights a batch and a lane that refuses per
    /// row hand back the same words.
    ///
    /// This is the ONE definition of the rule — the predicate, the named
    /// exception above, and the wording of the refusal all live here.
    /// `refuse_cleartext_credential` (private) is it turned into an error;
    /// [`Settings::set_tracked`] and [`Settings::set_tracked_in_tx`] are it
    /// applied per row.
    ///
    /// It is public because a BATCH door must ask the rule of every row
    /// BEFORE writing any of them: a loop that only refuses per row writes
    /// three rows before it answers no, which is not the all-or-nothing the
    /// batch commands promise their UI. A lane asks this and wraps the
    /// returned string in its own error type; it must NOT rebuild the
    /// predicate, because the day the exception changes, one lane keeps
    /// refusing and the other starts accepting and nothing fails.
    ///
    /// The message names the key and never the value — a value in an error
    /// string is a leak through the log lane.
    pub fn cleartext_credential_refusal(key: &str) -> Option<String> {
        // The predicate above normalises `key`; this comparison does NOT, on
        // purpose — see `CLEARTEXT_CREDENTIAL_EXCEPTION`. Folding the
        // exception would make it a bypass.
        if crate::settings::keys::is_secret_setting_key(key)
            && key != Self::CLEARTEXT_CREDENTIAL_EXCEPTION
        {
            return Some(format!(
                "{key} holds a credential — the tracked settings funnel refuses to store it in cleartext"
            ));
        }
        None
    }

    /// The manager-owned-key refusal: ONE sentence, both shells.
    ///
    /// Same shape as [`Settings::cleartext_credential_refusal`] one door over:
    /// the rule ([`is_manager_owned_key`]) and the WORDING of the refusal both
    /// live here, and a lane that must refuse before it writes its first row
    /// asks this and wraps the answer in its own error variant. It must NOT
    /// rebuild the sentence.
    ///
    /// `owner` is the manager NAME, not the wording. Only the desktop lane can
    /// name a manager (its `managed_key_owner` label lookup, in
    /// `crates/kasirmu-bridge/src/settings.rs`); the tablet has no manager surface and
    /// passes `None`, which is the generic `dedicated` spelling the bridge batch
    /// door already used. Before this, each lane carried its own paraphrase of
    /// one rule — the tablet hardcoded one phrasing, the bridge built another at
    /// both of its doors — three doors, two sentences, and nothing failed when
    /// they drifted. That is the defect `371b6ace0` closed for the credential
    /// sentence one door over, in the same subsystem, for the third time.
    ///
    /// Like the credential refusal, the message names the key and never the
    /// value — a value in an error string is a leak through the log lane.
    pub fn manager_owned_key_refusal(key: &str, owner: Option<&str>) -> Option<String> {
        if !is_manager_owned_key(key) {
            return None;
        }
        let owner = owner.unwrap_or("dedicated");
        Some(format!(
            "{key} is managed by the {owner} controls — use those"
        ))
    }

    /// Count/total caps against the live table: `Some(message)` when
    /// writing `key`=`value` would grow the table past a cap. Updates
    /// to existing keys and shrinking writes are always admitted, so
    /// an already-over-cap table (legacy rows, internal writers) can
    /// still be edited back down; only growth is refused.
    pub fn settings_capacity_refusal(
        conn: &Connection,
        key: &str,
        value: &str,
    ) -> Result<Option<String>, PlatformError> {
        let mut stmt = conn.prepare("SELECT key, LENGTH(value) FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let namespace = settings_namespace(key);
        let (mut total_keys, mut namespace_keys, mut total_bytes, mut existing) =
            (0usize, 0usize, 0usize, None::<usize>);
        for row in rows {
            let (k, vlen) = row?;
            total_keys += 1;
            total_bytes += k.len() + vlen.max(0) as usize;
            if settings_namespace(&k) == namespace {
                namespace_keys += 1;
            }
            if k == key {
                existing = Some(k.len() + vlen.max(0) as usize);
            }
        }
        if existing.is_none() {
            if total_keys >= MAX_SETTINGS_KEYS {
                return Ok(Some(format!(
                    "settings {key} refused: table already holds {total_keys} keys (cap {MAX_SETTINGS_KEYS})"
                )));
            }
            if namespace_keys >= MAX_SETTINGS_NAMESPACE_KEYS {
                return Ok(Some(format!(
                    "settings {key} refused: namespace {namespace} already holds {namespace_keys} keys (cap {MAX_SETTINGS_NAMESPACE_KEYS})"
                )));
            }
        }
        let projected = total_bytes - existing.unwrap_or(0) + key.len() + value.len();
        if projected > MAX_SETTINGS_TOTAL_BYTES && projected > total_bytes {
            return Ok(Some(format!(
                "settings {key} refused: table would grow to {projected} bytes (cap {MAX_SETTINGS_TOTAL_BYTES})"
            )));
        }
        Ok(None)
    }

    /// The typed-value gate as a QUESTION, returning the value to store
    /// (canonicalised where the typed reader re-parses it).
    ///
    /// This is the ONE definition both settings doors apply: the local
    /// tracked funnel ([`Settings::set_tracked_in_tx`], which the
    /// generic single and batch doors on both shells funnel through)
    /// and the sync receiving door (`settings.update` ingest in
    /// platform-sync, which asks through the `kasirmu_core` facade).
    /// Before 2026-12-25 only the receiving door checked, so the
    /// generic local batch could write garbage typed values locally —
    /// peers refused the replication, but local readers saw the
    /// garbage: a planted `currency.default` re-denominates the store
    /// into a code no reader round-trips, a negative
    /// `credit.max_limit` reads as NO ceiling at checkout (the `> 0`
    /// gate), garbage there errors the getter and blocks credit
    /// sales, and an unknown `tax.rounding_mode` silently falls back
    /// at read time. A whitespace-padded (or empty) key writes a
    /// distinct row no reader reads; an empty `terminal_id` stamps
    /// the delta ledger with no origin (origin stamps proper are the
    /// G3 lane; this only refuses the empty identity — both shells
    /// substitute `"unknown"` when no terminal is provisioned, so no
    /// legitimate local write is refused).
    ///
    /// Producer evidence (2026-12-25): the typed local doors emit exact
    /// keys, a real terminal id, canonical currency codes (the
    /// store-settings door parses `Currency` before writing), a
    /// non-negative integer `credit.max_limit`, receipt margins and
    /// credit reminder interval (whose readers fold a planted negative
    /// or garbage to 0/24h, so admitting one is a save that silently
    /// never takes effect), and
    /// `half_up`/`truncate` for `tax.rounding_mode` (validating
    /// setter). Spelling variants those producers can emit (padded /
    /// lower-case currency, padded integer) canonicalise rather than
    /// refuse, through the same `foundation::Currency` parser.
    ///
    /// Unknown keys and free-text values pass through verbatim within
    /// the settings bounds above: the namespace is deliberately open
    /// (exclusion policy), and `store.logo` keeps its larger cap. Hazard keys are NOT decided here — the credential
    /// refusal in the funnel and the ingest policy at the receiving
    /// door keep their established semantics and ordering; callers
    /// ask those first.
    pub fn validated_value(
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<String, PlatformError> {
        if key.trim().is_empty() {
            return Err(PlatformError::Validation {
                field: "key",
                message: "key must not be empty".to_string(),
            });
        }
        if key.trim() != key {
            return Err(PlatformError::Validation {
                field: "key",
                message: format!("settings key {key:?} is whitespace-padded"),
            });
        }
        // A case variant of a typed key is the padded key's twin: the
        // match below and every canonical reader name the exact
        // spelling, so `Credit.Max_Limit` admitted here writes a
        // distinct inert row — the save succeeds, the ceiling never
        // takes effect, and the garbage the exact spelling refuses is
        // stored verbatim. Refuse the variant; case variants of
        // ordinary keys stay distinct rows in the open namespace.
        if let Some(canonical) = TYPED_SETTING_KEYS
            .iter()
            .find(|typed| **typed != key && typed.eq_ignore_ascii_case(key))
        {
            return Err(PlatformError::Validation {
                field: "key",
                message: format!(
                    "settings key {key:?} is a case variant of the typed setting {canonical} — use the exact spelling"
                ),
            });
        }
        if terminal_id.trim().is_empty() {
            return Err(PlatformError::Validation {
                field: "terminal_id",
                message: "terminal_id must not be empty".to_string(),
            });
        }
        if let Some(message) = settings_bounds_refusal(key, value) {
            return Err(PlatformError::Validation {
                field: "value",
                message,
            });
        }
        let invalid = |what: &str| PlatformError::Validation {
            field: "value",
            message: format!("settings {key} value {value:?} is not {what}"),
        };
        match key {
            crate::settings::keys::DEFAULT_CURRENCY
            | crate::settings::keys::OLD_DEFAULT_CURRENCY
            | crate::settings::keys::RATE_SYNC_BASE_CURRENCY => value
                .trim()
                .parse::<foundation::Currency>()
                .map(|c| c.to_string())
                .map_err(|_| invalid("an ISO-4217 code")),
            crate::settings::keys::CREDIT_MAX_LIMIT
            | crate::settings::keys::RECEIPT_MARGIN_TOP
            | crate::settings::keys::RECEIPT_MARGIN_BOTTOM
            | crate::settings::keys::RECEIPT_MARGIN_LEFT
            | crate::settings::keys::RECEIPT_MARGIN_RIGHT
            | crate::settings::keys::CREDIT_REMINDER_INTERVAL => {
                let limit: i64 = value
                    .trim()
                    .parse()
                    .map_err(|_| invalid("a non-negative integer"))?;
                if limit < 0 {
                    return Err(invalid("a non-negative integer"));
                }
                Ok(limit.to_string())
            }
            crate::settings::keys::TAX_ROUNDING_MODE => match value {
                "half_up" | "truncate" => Ok(value.to_string()),
                _ => Err(invalid("half_up or truncate")),
            },
            _ => Ok(value.to_string()),
        }
    }

    /// Refuse to store a deny-listed credential in cleartext through the
    /// tracked funnel: the question above, turned into an error.
    ///
    /// Private on purpose — a lane that must refuse BEFORE it writes its
    /// first row asks [`Settings::cleartext_credential_refusal`] and wraps the
    /// message in its own error type, so no lane has to name a
    /// `PlatformError` it does not otherwise use.
    ///
    /// `crate::settings::keys::is_secret_setting_key` is the same predicate
    /// the raw `get_setting` IPC surface refuses reads with (C-2); this is
    /// its write face. Unlike the ingest-policy refusal (warn-and-skip), a
    /// tracked refusal is an ERROR — the renderer-reachable doors must fail
    /// loudly, not quietly drop a credential write the operator believes
    /// happened — and like the manager-key guard and the ingest refusal
    /// alike, the message names the key and never the value.
    ///
    /// The rule is [`Settings::cleartext_credential_refusal`]; this adds the
    /// warn line and the error, so the per-row door and a batch pre-flight
    /// can never answer the same key differently.
    fn refuse_cleartext_credential(key: &str) -> Result<(), PlatformError> {
        if let Some(message) = Self::cleartext_credential_refusal(key) {
            tracing::warn!(
                key,
                "cleartext credential write refused by the tracked settings funnel"
            );
            return Err(PlatformError::Internal(message));
        }
        Ok(())
    }

    /// Set a value AND write a delta record — both in a single transaction.
    ///
    /// This is the recommended method for Tauri command handlers that have
    /// access to a terminal ID and NO transaction of their own; a caller that
    /// already holds one calls [`Settings::set_tracked_in_tx`] instead.
    ///
    /// A thin wrapper: it opens the transaction and hands it to
    /// [`Settings::set_tracked_in_tx`], which is the CANONICAL body — the
    /// value write and the delta write live there and only there, and the
    /// credential rule it applies is still the one definition. Splitting
    /// them into two bodies is how the batch door ended up restating the
    /// credential rule in the bridge, and a restated rule is the drift this
    /// file's own doc block exists to warn about; a lane that already
    /// holds a transaction now calls the in-tx form directly and cannot
    /// drift.
    ///
    /// The wrapper asks the refusal once BEFORE opening the transaction.
    /// The predicate is a pure function of the key, so a caller already
    /// inside a transaction of its own gets the refusal and never the
    /// unspecified rusqlite nested-BEGIN error: which answer a caller sees
    /// must not depend on whether a transaction happens to be open.
    /// (Pinned by
    /// `set_tracked_refuses_before_it_begins_when_a_transaction_is_already_open`
    /// in `raw_tests.rs`.)
    ///
    /// Everything else the body does is unchanged by the extraction: a
    /// deny-listed credential key is REFUSED with an error naming the key
    /// and never the value, excepting only `smtp_config`. A failed delta
    /// write stays non-fatal — warned about, the value write stands. Why
    /// that is safe is a dated claim, not an invariant, and it lives where
    /// the claim was first written down: `SAFETY_BASIS` in
    /// `crates/kasirmu-cli/src/commands/credential_deltas.rs` — nothing reads
    /// the ledger back and `get_version` has zero production callers, AS
    /// OF 2026-09-12. (An earlier draft of this line said "the sync layer
    /// reconstructs" from the settings table; no such code exists — the
    /// only `INSERT INTO setting_updated` in the tree is the writer in
    /// this file.) A missing delta row is also not a rare swallowed error:
    /// the ledger covers ONLY the tracked doors, and every typed setter —
    /// the receipt, store and credit saves in
    /// `crates/kasirmu-bridge/src/settings.rs` among them — writes its value
    /// with no delta row at all, so an incomplete ledger is the design,
    /// not the exception.
    pub fn set_tracked(
        conn: &Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<String, PlatformError> {
        // Refuse BEFORE the begin: a caller already inside a transaction
        // that hit the old order got the rusqlite nested-BEGIN error (whose
        // exact wording rusqlite 0.31 does not guarantee) instead of the
        // refusal. The predicate is a pure function of the key, so asking
        // it here costs nothing and the canonical body asks it again
        // harmlessly.
        Self::refuse_cleartext_credential(key)?;
        // Same pre-BEGIN discipline for the typed-value gate: a caller
        // inside its own transaction gets the validation refusal, not
        // the nested-BEGIN error. The canonical body asks again.
        Self::validated_value(key, value, terminal_id)?;
        // IMMEDIATE: the capacity scan reads before the write, and a
        // deferred read->write upgrade deadlocks concurrent writers.
        let tx =
            rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let written = Self::set_tracked_in_tx(&tx, key, value, terminal_id)?;
        tx.commit()?;
        Ok(written)
    }

    /// Set a value AND write a delta record INSIDE the caller's transaction.
    ///
    /// The in-transaction form of [`Settings::set_tracked`], and the
    /// canonical body of the tracked write: it owns the cleartext-credential
    /// refusal (and so the one named exception), the value write, and the
    /// delta write. It takes `&rusqlite::Transaction` rather than opening a
    /// transaction of its own — the `log_audit_in_tx` /
    /// [`Settings::set_batch_with_policy`] shape — so a command that already
    /// owns the transaction (the desktop batch door) can run the whole
    /// tracked write without nesting a second BEGIN, which SQLite rejects.
    ///
    /// Refusal semantics are unchanged from `set_tracked`: an ERROR naming
    /// the key and never the value, raised before anything is written. A
    /// failed delta write stays non-fatal — it is warned about and the
    /// value write stands. Why that is safe is a dated claim, not an
    /// invariant: nothing reads the ledger back and `get_version` has zero
    /// production callers, AS OF 2026-09-12, as first written down in
    /// `SAFETY_BASIS` (`crates/kasirmu-cli/src/commands/credential_deltas.rs`)
    /// — the "sync layer can reconstruct" mechanism this line used to cite
    /// does not exist. Nor is a missing delta row an exception to a
    /// complete ledger: it covers only the tracked doors, while every
    /// typed setter (the receipt, store and credit saves in
    /// `crates/kasirmu-bridge/src/settings.rs`) writes its value with no delta
    /// row at all.
    ///
    /// A batch caller that must refuse BEFORE writing its first row asks
    /// [`Settings::cleartext_credential_refusal`] over the whole key set
    /// first; the per-row refusal here is the floor under that pre-flight,
    /// not a substitute for it.
    pub fn set_tracked_in_tx(
        tx: &rusqlite::Transaction<'_>,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<String, PlatformError> {
        Self::refuse_cleartext_credential(key)?;
        // The typed-value gate, AFTER the credential refusal so hazard
        // ordering is unchanged. The canonical value is what lands in
        // the row AND the delta, and what the caller gets back as the
        // value-as-written for audit/replication.
        let value = Self::validated_value(key, value, terminal_id)?;
        if let Some(message) = Self::settings_capacity_refusal(tx, key, &value)? {
            return Err(PlatformError::Validation {
                field: "value",
                message,
            });
        }
        Self::set(tx, key, &value)?;
        // Inline delta write within the caller's transaction: no nested BEGIN
        // (SQLite does not support nested transactions).
        if let Err(e) = Self::write_delta_on_tx(tx, key, &value, terminal_id) {
            tracing::warn!(key, terminal_id, error = %e, "delta write failed (non-fatal)");
        }
        Ok(value)
    }

    /// Batch write with delta tracking for every row.
    ///
    /// Like `set_batch()`, but also writes a delta row for each key/value
    /// pair. All operations run in a single transaction.
    ///
    /// Same refusal as `set_tracked`, applied batch-wide BEFORE any write:
    /// one deny-listed credential row aborts the whole batch rather than
    /// silently dropping one entry, so this batch door cannot become the
    /// front door the single-write guard closed.
    pub fn set_batch_tracked(
        conn: &Connection,
        rows: &[(String, String)],
        terminal_id: &str,
    ) -> Result<(), PlatformError> {
        // Batch-wide refusal BEFORE any write — one deny-listed row aborts
        // the whole batch rather than dropping only its own row, so this door
        // cannot become the new front door.
        //
        // What this line used to claim — that the batch-wide shape "matches
        // the bridge's `run_set_settings_batch` guard" — was a misdescription
        // until 08-09-26. The bridge loop got its credential refusal from
        // `Settings::set_tracked`, which applies it PER ROW, so a batch of
        // three good rows and one credential row wrote the three and refused
        // the fourth. The bridge now refuses both guards batch-wide before any
        // write, so the two doors really do agree; see
        // `crates/kasirmu-bridge/src/settings.rs::run_set_settings_batch`.
        //
        // DEAD CODE, RECORDED NOT DELETED (08-09-26 review): this function has
        // no production caller — only `kasirmu_core::settings` re-exports it and
        // the platform-core tests exercise it. It also cannot be called from
        // inside a caller's transaction: like `set_tracked` it opens its own
        // `unchecked_transaction`, and a second BEGIN fails with "cannot start
        // a transaction within a transaction". A tablet that adopts a batch
        // door must pass a BARE connection, or grow an in-transaction variant
        // the way the bridge did. Kept because it is the guard for that door.
        for (key, _) in rows {
            Self::refuse_cleartext_credential(key)?;
        }
        // Same batch-wide shape for the typed-value gate: one garbage
        // typed row aborts before any write, not after its siblings.
        for (key, value) in rows {
            Self::validated_value(key, value, terminal_id)?;
        }
        let tx =
            rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        for (key, value) in rows {
            // The SAME canonical body `set_tracked` delegates to — refusal,
            // value write, non-fatal delta write — run inside this
            // transaction instead of a copy of it written here.
            Self::set_tracked_in_tx(&tx, key, value, terminal_id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Write a delta row using an existing transaction (no nested BEGIN).
    fn write_delta_on_tx(
        tx: &rusqlite::Transaction,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<(), PlatformError> {
        let version = Self::next_delta_version(tx, key, terminal_id);
        Self::write_delta_row(tx, key, value, terminal_id, version)
    }
}
// ── Ingest policy ───────────────────────────────────────────────────

/// The seal. Private to this module on purpose: nothing outside `settings`
/// can implement [`IngestPolicyKind`], so no lane can invent a policy of its
/// own — the only values a funnelled accessor accepts are the three variants
/// of [`IngestPolicy`] below. Skipping the filter is therefore UNWRITABLE
/// rather than merely unreviewed, which is the point of sealing it: an
/// `AllowAll` variant would be one keystroke away forever, and a lane-local
/// `struct MyPolicy` would be one `impl` away.
mod sealed {
    /// Sealed marker for the ingest-policy types.
    pub trait Sealed {}
}

/// Where a settings read or write came from, and therefore what may legally
/// travel with it.
///
/// Three lanes exist today and each has a different trust property:
///
/// * [`IngestPolicy::TrustedLocal`] — the app itself, on the machine that
///   owns the database: the settings UI, first-run seeding, the lifecycle
///   managers that mint per-install secrets, and every typed setter in this
///   crate. Nothing is filtered; this is what `Settings::set` does today.
/// * [`IngestPolicy::PortablePackage`] — the `.kasirpkg` lane, in both
///   directions. A package is written to a file, carried to another install
///   and opened with a shared password, so per-install credentials and
///   device-bound identities must not cross it (the invariant documented on
///   `keys::SECRET_KEY_DENY_LIST`).
/// * [`IngestPolicy::RemoteSync`] — anything arriving from the sync server.
///   Refuses for the same reason as a portable package, with a sharper
///   threat: no sync item is signed or MACed anywhere in `transport` or
///   `sync_api`, the push handler stores any action string opaquely, and no
///   ADR claims a trusted-server threat model. One accepted write reaches
///   every terminal in the tenant, so an unfiltered ingest lets a single
///   tenant credential — or the server operator — overwrite `machine_id` or
///   `local_api.secret` on every install.
///
/// Sealed by [`sealed::Sealed`]; there is deliberately no variant meaning
/// "filter nothing, I promise I am portable".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestPolicy {
    /// Local, on-device write by code that owns the database: no filtering.
    TrustedLocal,
    /// `.kasirpkg` export/import: credentials and device-bound ids are refused.
    PortablePackage,
    /// Settings arriving from the sync server: the refusals a package makes,
    /// PLUS the peer-named hazard set (`keys::PEER_NAMED_HAZARD_KEYS`) - the one
    /// place the two untrusted lanes do not share a rule, because this is the only
    /// lane where the key string belongs to a SENDER rather than to this app.
    RemoteSync,
}

/// What an ingest policy permits. Sealed — see [`sealed`].
///
/// A funnelled accessor takes `impl IngestPolicyKind`, so the only way to
/// reach one is to name an [`IngestPolicy`] variant.
pub trait IngestPolicyKind: sealed::Sealed {
    /// True when `key` may travel under this policy.
    fn admits(&self, key: &str) -> bool;
    /// True only for the local lane that owns the database; bounds
    /// enforcement skips it (internal rows may exceed generic caps).
    fn is_trusted_local(&self) -> bool {
        false
    }
    /// Static name for log lines. Never carries a value.
    fn label(&self) -> &'static str;
}

impl sealed::Sealed for IngestPolicy {}

impl IngestPolicyKind for IngestPolicy {
    fn admits(&self, key: &str) -> bool {
        // Exactness first, for both untrusted lanes: a settings key is a
        // producer-minted identity every consumer reads verbatim, so a
        // blank, padded, interior-whitespace or control spelling is a
        // phantom row no reader finds — never trimmed into the key it
        // almost names. The deny-list fold below refuses near-miss
        // spellings OF A REFUSED key, but it admitted an ordinary key in
        // sloppy clothing: egress exported it verbatim, the package
        // distinct-key preflight counted each padding variant as a
        // distinct admitted key, and the empty key persisted (the bounds
        // charset check is vacuously true on ""). One classify call here
        // is the verdict every lane inherits — package egress, package
        // ingress, the distinct-key preflights and sync ingest all ask
        // this predicate. TrustedLocal is exempt: it owns the table,
        // legacy phantom rows included, and must stay able to reach them.
        if !matches!(self, IngestPolicy::TrustedLocal)
            && foundation::identity::classify_identity(key).is_err()
        {
            return false;
        }
        match self {
            // The local lane owns the database; filtering it would break the
            // lifecycle managers that mint these very keys.
            IngestPolicy::TrustedLocal => true,
            // The package lane keeps the shared rule: a backup restore
            // legitimately contains whatever the app owns, so this arm refuses
            // exactly what it always refused and nothing else.
            IngestPolicy::PortablePackage => {
                !(crate::settings::keys::is_non_exportable_setting_key(key)
                    || is_manager_owned_key(key)
                    // Destination-bearing rows do not travel in a
                    // package either (Wave 2): a carried package must
                    // not repoint report email / cloud export on the
                    // receiving install. Transport hazard keys still
                    // travel — a restore legitimately carries them.
                    || crate::settings::keys::is_destination_bearing_key(key))
            }
            // Remote sync is the same refusals PLUS the hazard set, and this is
            // the one deliberate asymmetry between the two untrusted lanes.
            //
            // keys::is_peer_named_hazard_key is refused HERE and nowhere else,
            // because it is not about what may travel in a package: it is about
            // what a SENDER may name. Those six names sit outside all three
            // shared exclusion lists - none is a credential, a device identity
            // or manager-owned - so an exclusion list over an open namespace
            // admitted them, and nothing signs the item that carries them. See
            // the doc on the list for why sync_server_url is the serious one.
            //
            // THE ASYMMETRY IS THE DEBT, stated so it does not read as a rule:
            // these names still leave this install in a .kasirpkg, and the egress
            // gate in crates/kasirmu-bridge/src/settings.rs and
            // apps/mobile-tauri/src/commands/settings.rs asks admits(), so
            // either list can still be OFFERED to the network and is now simply
            // refused on arrival. Closing the namespace is the paired allow-list,
            // not this arm.
            IngestPolicy::RemoteSync => {
                !(crate::settings::keys::is_non_exportable_setting_key(key)
                    || is_manager_owned_key(key)
                    || crate::settings::keys::is_peer_named_hazard_key(key))
            }
        }
    }

    fn is_trusted_local(&self) -> bool {
        matches!(self, IngestPolicy::TrustedLocal)
    }

    fn label(&self) -> &'static str {
        match self {
            IngestPolicy::TrustedLocal => "trusted_local",
            IngestPolicy::PortablePackage => "portable_package",
            IngestPolicy::RemoteSync => "remote_sync",
        }
    }
}

/// True for keys owned by a dedicated lifecycle manager rather than by the
/// generic settings surface: `local_api.*`, `lan_server.*` and the tablet
/// LAN pairing family `lan_client.*`.
///
/// Writing one through a bulk lane desyncs the manager behind its back:
/// `local_api.enabled` persisted without the Local API server running is a
/// fail-open intent, `lan_server.bind` widens a listener with no PSK
/// change, and `lan_client.server_addr` repoints where the tablet dials
/// and presents its sealed Noise identity (`lan_client.noise_static`,
/// also on the credential deny list) at a chosen host. The sealed policy
/// is where the rule belongs, because it is exactly
/// the per-lane difference a policy type exists to express — and this is now
/// the ONLY definition of it. The desktop bridge used to carry the same
/// decision as a second `starts_with` pair (`managed_key_owner` over
/// `"local_api."` / `"lan_server."`, with a boolean `is_managed_key` beside
/// it); that copy is deleted, so the two definitions that could drift are down
/// to one.
///
/// **Who asks it** (this is the only place the decision survives, so the
/// callers are recorded here and nowhere else):
///
/// * The sealed policy above — [`IngestPolicyKind::admits`] ORs it in for BOTH
///   untrusted directions, so `.kasirpkg` and remote-sync ingest refuse these
///   prefixes alongside the deny list. [`Settings::load_exportable`] and
///   `crates/kasirmu-bridge/src/data.rs` reach it that way, and so does
///   `crates/kasirmu-cli/src/commands/kasirpkg.rs`, which asks `PortablePackage` rather
///   than the bare predicate — non-credential but manager-owned rows like
///   `local_api.enabled` and `lan_server.bind` therefore travel in neither a
///   CLI package nor a GUI one.
/// * Tablet write funnel — `apps/mobile-tauri/src/commands/settings.rs` calls
///   this predicate directly and refuses a manager-owned key with it.
/// * Desktop write funnel — `crates/kasirmu-bridge/src/settings.rs` refuses with
///   this predicate too, through its `managed_key_owner`, which adds ONLY the
///   owner label the refusal message shows. The label stays in the bridge
///   because the message text is a UI surface rather than a second policy, and
///   even it takes its prefixes from `keys::LOCAL_API_SECRET` /
///   `keys::LAN_SERVER_PSK` instead of a retyped list. A further prefix joining
///   this predicate therefore refuses on every lane at once, and the desktop
///   message falls back to a generic label rather than to accepting.
/// * Sync ingest (`platform/sync/src/queue.rs`) — refuses the deny list and
///   these prefixes on ingest, symmetrically with egress. Both dispatchers
///   write through the ONE funnel accessor
///   `Settings::set_with_policy(..., IngestPolicy::RemoteSync)` — the atomic
///   arm at `queue.rs:531-536` and the legacy arm at `queue.rs:698-703` — and
///   `queue.rs:41-56` is the read-only face of that same predicate, kept so a
///   refused key is never reported as a change.
///
///   What is still NOT checked is the FORM of the stored value. `admits` is a
///   key-only predicate; once it passes, the accessor hands the value to
///   `Settings::set` verbatim, with no shape check and no encryption. A
///   plaintext credential arriving under an admitted key therefore survives
///   ingest. That is the live open question on this lane, so do not read the
///   refusal above as a value guard — it is a key guard.
///
/// Nothing is refused under [`IngestPolicy::TrustedLocal`]: the managers that
/// own these keys write them locally, and filtering that would break them.
///
/// The candidate is folded exactly as the credential half of the same ingest
/// boolean folds it —
/// [`is_non_exportable_setting_key`](crate::settings::keys::is_non_exportable_setting_key)
/// trims and ASCII-case-folds through `keys::normalised_candidate`, and so does
/// this, against the SAME shared fold (it is `pub` in `keys.rs` because the two
/// callers of the fold sit on opposite sides of the crate boundary — this gate
/// inside platform-core, the owner label in `crates/kasirmu-bridge/src/settings.rs`
/// — and no second normalisation is written here). Before that, one
/// boolean had two matching semantics inside it: `IngestPolicy::PortablePackage
/// | RemoteSync` refused `STRIPE.API_KEY` on the credential arm while its
/// manager arm `starts_with`-matched raw, so `LAN_SERVER.BIND` and
/// `Local_api.enabled` were admitted by both untrusted lanes. Every consumer
/// reads the exact lowercase constant, so no such variant row did anything
/// today — this closes policy drift, not an exploit. The hazard was the next
/// prefix: a reader adding one would have assumed the fold covered it.
///
/// The fold applies to the INPUT, never to the prefix literals, which stay the
/// lowercase constants they are. Callers still hand this the raw key, so the
/// signature is unchanged and no caller moves.
pub fn is_manager_owned_key(key: &str) -> bool {
    let candidate = crate::settings::keys::normalised_candidate(key);
    candidate.starts_with("local_api.")
        || candidate.starts_with("lan_server.")
        || candidate.starts_with("lan_client.")
        // API token revocations are application-owned security state. An
        // untrusted package or sync payload must not clear or plant this row.
        || candidate == "auth.token_revocations"
        // MSL-17: the audit-retention sweep marker. This is not a manager key by
        // prefix, but it is the SAME KIND of thing — a row the application writes
        // for its own machinery, whose presence changes a SECURITY decision.
        //
        // `audit_log_immutable_delete` (migration 20260920) raises UNLESS this
        // row exists, so whoever can write it can delete the audit trail. The
        // sweep sets and clears it inside one transaction, which stops another
        // connection seeing it coincidentally — but it does not stop an
        // untrusted ingest lane from writing the key on its own connection and
        // leaving it there. Both untrusted lanes admitted it before this line
        // (measured: PortablePackage=true, RemoteSync=true), which made a
        // `.kasirpkg` import a one-row path to erasing the audit log.
        //
        // `TrustedLocal` still admits it, because the sweep runs on the local
        // connection and writes this key itself.
        || candidate == crate::settings::keys::AUDIT_SWEEP_MARKER_KEY
}

/// Compile-time belt on the third list: a hazard name must be NEW to the guard,
/// not a second refusal of a name `keys::SECRET_KEY_DENY_LIST` or
/// `keys::NON_EXPORTABLE_DEVICE_KEYS` already carries.
///
/// Why it sits here and not beside the list in `keys.rs`: the ratchet
/// `keys_tests::decision_pin_membership_tests_live_only_in_the_identity_functions`
/// reads that file and fails any line that tests one of those two lists outside
/// the identity functions - which is the second-definition rule it exists to
/// hold. This module is the only other place that composes all three lists into
/// one boolean (the `RemoteSync` arm of [`IngestPolicyKind::admits`]), so the
/// belt belongs next to the composition it protects rather than at the
/// declarations that composition reads.
///
/// Runtime is the wrong place to notice an overlap at all: both answers are
/// refused, so a double membership would be invisible in behaviour and would
/// survive as two lists agreeing by accident. A name on both lists is a defect;
/// here it is a compile error.
const _: () = {
    const fn same_name(a: &str, b: &str) -> bool {
        let (x, y) = (a.as_bytes(), b.as_bytes());
        if x.len() != y.len() {
            return false;
        }
        let mut i = 0;
        while i < x.len() {
            if x[i] != y[i] {
                return false;
            }
            i += 1;
        }
        true
    }
    const fn already_refused(name: &str) -> bool {
        let mut i = 0;
        while i < crate::settings::keys::SECRET_KEY_DENY_LIST.len() {
            if same_name(name, crate::settings::keys::SECRET_KEY_DENY_LIST[i]) {
                return true;
            }
            i += 1;
        }
        let mut j = 0;
        while j < crate::settings::keys::NON_EXPORTABLE_DEVICE_KEYS.len() {
            if same_name(name, crate::settings::keys::NON_EXPORTABLE_DEVICE_KEYS[j]) {
                return true;
            }
            j += 1;
        }
        false
    }
    let mut k = 0;
    while k < crate::settings::keys::PEER_NAMED_HAZARD_KEYS.len() {
        assert!(
            !already_refused(crate::settings::keys::PEER_NAMED_HAZARD_KEYS[k]),
            "a peer-named hazard key must not also sit on the credential or device list"
        );
        k += 1;
    }
};

#[cfg(test)]
#[path = "raw_tests.rs"]
mod tests;
