//! Named, long-lived API keys for the local integration surface
//! (ADR-87 D4/D5, sub-slice 4A: schema + key store).
//!
//! A key is `kasir_` plus 64 hex characters from 32 CSPRNG bytes.
//! Only its SHA-256 hex digest is stored, in the `api_keys` table
//! (`20261229_api_keys.sql`), unique-indexed for the per-request
//! lookup. At 256-bit entropy a slow KDF buys nothing and would be
//! a self-inflicted denial of service on a loopback server; the
//! licence-server and `sync_terminals` precedents hash the same
//! way. The plaintext is returned exactly once, from
//! [`ApiKeyStore::create`]; it is never stored, logged, listed, or
//! `Debug`-printed (see [`CreatedApiKey`]'s manual `Debug`).
//!
//! # Authority and placement
//!
//! The shared migration registry creates `api_keys` in every
//! database file (global, each store, cloud SQLite), but the table
//! is authoritative ONLY in the global DB and stays empty where
//! unused. [`ApiKeyStore::open`] therefore takes the global DB path
//! and opens a dedicated WAL connection on it — the
//! `StoreAuditSink::open` precedent in `audit.rs`: WAL +
//! `busy_timeout(5s)` + foreign keys, so key writes wait for other
//! writers instead of failing `SQLITE_BUSY`, and never queue behind
//! the request handlers' connection. The file must already be
//! migrated by the caller. Keys never travel in exports or
//! restores (ADR-87 D5, sub-slice 4D: backup snapshots are
//! stripped, restore staging wipes the candidate, the kasirpkg
//! package has no api_keys arm), and rotating the install secret
//! revokes every live key via [`ApiKeyStore::revoke_all`].
//!
//! # What this module is not
//!
//! No HTTP surface, no claims synthesis, no IPC door: the verifier
//! wiring (prefix branch before JWT validation, store binding
//! checked fail-closed against the served store, claims with
//! permissions always `Some(list)`) is sub-slice 4B, and the
//! IPC-only mint/list/revoke doors are sub-slice 4C. This module is
//! the store those slices call. There is no positive auth cache, so
//! revocation is effective on the next [`ApiKeyStore::verify`].

use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use foundation::time_verdict::{Boundary, deadline_verdict};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// The bearer prefix that branches key auth before JWT validation
/// (ADR-87 D4). 4B matches on this; [`looks_like_api_key`] is the
/// full shape check.
pub const KEY_PREFIX: &str = "kasir_";

/// Characters of the plaintext kept as the display/audit handle:
/// `kasir_` plus 6 hex. Enough to tell keys apart in a list, far
/// too little to reconstruct one.
pub const KEY_PREFIX_LEN: usize = 12;

/// Longest accepted key name, in chars. A name is a list/audit
/// label, not a description; 64 matches the terminal-id cap
/// precedent and keeps audit rows and UI lists bounded.
pub const MAX_NAME_CHARS: usize = 64;

/// Default key lifetime the creation door (4C) applies when the
/// operator does not choose: 365 days, with explicit never-expire
/// (`expires_at: None`) allowed under warning copy (ADR-87 D4).
pub const DEFAULT_EXPIRY_DAYS: i64 = 365;

/// `last_used_at` writes are throttled to at most one per this
/// window per key (ADR-87 D4: throttled and off the request path;
/// 4B wires [`ApiKeyStore::touch_if_stale`] off-path).
pub const LAST_USED_THROTTLE_MINUTES: i64 = 10;

/// The default expiry for a key created at `now`.
#[must_use]
pub fn default_expires_at(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::days(DEFAULT_EXPIRY_DAYS)
}

/// Whether `presented` has the exact key shape: `kasir_` plus 64
/// lowercase hex characters. Shape only — a well-shaped string can
/// still be unknown, revoked, or expired; that is
/// [`ApiKeyStore::verify`]'s answer.
#[must_use]
pub fn looks_like_api_key(presented: &str) -> bool {
    presented.len() == KEY_PREFIX.len() + 64
        && presented.starts_with(KEY_PREFIX)
        && presented[KEY_PREFIX.len()..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// SHA-256 hex digest of a presented key — the only form ever
/// stored or looked up.
fn hash_api_key(presented: &str) -> String {
    hex::encode(Sha256::digest(presented.as_bytes()))
}

/// Format a timestamp the way the schema's `strftime` defaults do
/// (`2026-12-29T12:00:00.000Z`), so stored strings compare
/// lexicographically in chronological order.
fn fmt_ts(ts: DateTime<Utc>) -> String {
    ts.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Why a key-store operation was refused or failed.
///
/// Refusals name the offending input where it is not secret
/// (permission keys are not secret; a key name is the operator's
/// own label). No variant ever carries a plaintext or a hash.
#[derive(Debug)]
pub enum ApiKeyError {
    /// Name empty after trim, over [`MAX_NAME_CHARS`], or carrying
    /// control characters. The payload says which.
    InvalidName(&'static str),
    /// `store_id` empty after trim or carrying control characters.
    InvalidStoreId,
    /// `created_by` empty after trim or carrying control characters.
    InvalidCreatedBy,
    /// `expires_at` at or before creation time: an already-dead key
    /// is a footgun, refused rather than minted.
    InvalidExpiry,
    /// An empty permissions list. A key granting nothing is a
    /// footgun; keys are stricter here than a scopeless token claim.
    EmptyPermissions,
    /// Permission keys outside the ADR-87 D8 mint allowlist
    /// (never-grantable, wildcard, or unregistered), in request
    /// order, as `read_tiers::validate_keys` reports them.
    RejectedPermissions(Vec<String>),
    /// The generated hash collided with an existing row. The unique
    /// index makes a duplicate hash impossible to store; at 256-bit
    /// entropy this is unreachable in practice and exists so the
    /// constraint failure is named, not a raw SQLite error.
    DuplicateHash,
    /// Stored permissions do not parse, are empty, or name keys
    /// outside the mint allowlist. Verification fails closed: a
    /// tampered or corrupt row never verifies as valid.
    CorruptPermissions,
    /// Stored identity (id, name, or store binding) is blank,
    /// padded, control-carrying, or otherwise not a value mint
    /// could have written. Verification fails closed for the same
    /// reason as [`Self::CorruptPermissions`]: synthesized claims
    /// bypass JWT validation, so a blank id/name would otherwise
    /// authenticate as a blank `jti`/`sub` the JWT door refuses,
    /// and its writes would audit to nobody.
    CorruptIdentity,
    /// The database itself failed.
    Database(rusqlite::Error),
}

impl fmt::Display for ApiKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(why) => write!(f, "invalid API key name: {why}"),
            Self::InvalidStoreId => write!(f, "invalid API key store_id"),
            Self::InvalidCreatedBy => write!(f, "invalid API key created_by"),
            Self::InvalidExpiry => write!(f, "API key expiry must be in the future"),
            Self::EmptyPermissions => {
                write!(f, "API key permissions must not be empty")
            }
            Self::RejectedPermissions(keys) => {
                write!(
                    f,
                    "permissions not grantable to an API key: {}",
                    keys.join(", ")
                )
            }
            Self::DuplicateHash => write!(f, "API key hash already exists"),
            Self::CorruptPermissions => {
                write!(f, "stored API key permissions are corrupt; refusing")
            }
            Self::CorruptIdentity => {
                write!(f, "stored API key identity is corrupt; refusing")
            }
            Self::Database(e) => write!(f, "API key store database error: {e}"),
        }
    }
}

impl std::error::Error for ApiKeyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for ApiKeyError {
    fn from(e: rusqlite::Error) -> Self {
        // The unique hash index is the one constraint a caller can
        // meaningfully distinguish; everything else stays Database.
        if let rusqlite::Error::SqliteFailure(ref ffi, Some(ref msg)) = e
            && ffi.code == rusqlite::ErrorCode::ConstraintViolation
            && msg.contains("api_keys.key_hash")
        {
            return Self::DuplicateHash;
        }
        Self::Database(e)
    }
}

/// Everything needed to mint a key. `now` is explicit so the door
/// layer owns the clock and tests are deterministic; `expires_at`
/// is explicit too — `None` is never-expire, and the 365-day
/// default is the door's choice via [`default_expires_at`], never
/// a silent store default.
#[derive(Debug, Clone)]
pub struct CreateApiKey {
    /// Display label; trimmed, 1..=[`MAX_NAME_CHARS`] chars, no
    /// control characters.
    pub name: String,
    /// The one store this key is bound to.
    pub store_id: String,
    /// Permission keys, validated through the ADR-87 D8 mint
    /// allowlist; duplicates are deduped in request order.
    pub permissions: Vec<String>,
    /// Expiry instant (exclusive), or `None` for never-expire.
    pub expires_at: Option<DateTime<Utc>>,
    /// Who minted the key (user id), for audit.
    pub created_by: String,
    /// Creation instant.
    pub now: DateTime<Utc>,
}

/// A key's metadata — everything a list may show. By construction
/// it cannot carry the plaintext or the hash: neither field exists
/// here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiKeyMetadata {
    /// Key id (UUID v4); the audit handle for write events (D5).
    pub id: String,
    /// Display label.
    pub name: String,
    /// The store the key is bound to.
    pub store_id: String,
    /// First [`KEY_PREFIX_LEN`] characters of the plaintext.
    pub key_prefix: String,
    /// Granted permission keys, as verify would grant them
    /// (deduped). Empty when the stored value is corrupt or
    /// ungrantable: metadata is operator inventory, not
    /// authorization (verify re-validates and fails closed), a
    /// corrupt row must stay listable and revocable instead of
    /// bricking the inventory for every store, and a parseable
    /// but never-grantable list must not read as a live grant.
    pub permissions: Vec<String>,
    /// Creation timestamp, schema format (`...T...Z`).
    pub created_at: String,
    /// Expiry timestamp, or `None` for never-expire.
    pub expires_at: Option<String>,
    /// Revocation timestamp, or `None` while live.
    pub revoked_at: Option<String>,
    /// Last throttled use touch, or `None` if never used.
    pub last_used_at: Option<String>,
    /// Who minted the key.
    pub created_by: String,
}

/// The result of minting: metadata plus the plaintext, shown
/// exactly once. Deliberately not `Serialize` — the door layer
/// decides the one response that carries it — and `Debug` is
/// manual so a stray `{:?}` in a log line cannot leak it.
pub struct CreatedApiKey {
    /// The new key's metadata.
    pub metadata: ApiKeyMetadata,
    /// The full `kasir_...` plaintext. This is the only copy that
    /// will ever exist outside the caller's hands.
    pub plaintext: String,
}

impl fmt::Debug for CreatedApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreatedApiKey")
            .field("metadata", &self.metadata)
            .field("plaintext", &"<redacted>")
            .finish()
    }
}

/// The identity half of a verification outcome, carried by the
/// revoked/expired arms so 4B can audit *which* key was presented
/// without granting anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiKeyIdentity {
    /// Key id.
    pub id: String,
    /// Display label.
    pub name: String,
    /// The store the key is bound to.
    pub store_id: String,
}

/// A verified key: everything 4B needs to synthesize claims
/// (permissions always `Some(list)`, never a `terminal_id`) and to
/// check the store binding fail-closed against the served store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedApiKey {
    /// Key id; write-audit events carry this, not only the name (D5).
    pub id: String,
    /// Display label.
    pub name: String,
    /// The store the key is bound to; 4B refuses a mismatch.
    pub store_id: String,
    /// Granted permission keys, re-validated against the mint
    /// allowlist on every verify.
    pub permissions: Vec<String>,
}

/// The distinct outcomes of presenting a key. `Unknown` covers
/// malformed and well-shaped-but-unminted strings alike — the
/// lookup is by hash either way, so the shape of the refusal does
/// not oracle which part was wrong. Revoked takes precedence over
/// expired: revocation is the operator's act and the more useful
/// audit fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// Live key; synthesize claims from this.
    Valid(VerifiedApiKey),
    /// No such key (or not key-shaped at all).
    Unknown,
    /// The key exists and was revoked.
    Revoked(ApiKeyIdentity),
    /// The key exists, is not revoked, and its expiry has passed.
    Expired(ApiKeyIdentity),
}

/// The key store: one dedicated connection to the global DB,
/// serialized behind a mutex. Verification is one index seek by
/// hash; there is no positive auth cache, so revocation lands on
/// the next verify.
pub struct ApiKeyStore {
    conn: Mutex<Connection>,
}

impl fmt::Debug for ApiKeyStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiKeyStore").finish_non_exhaustive()
    }
}

impl ApiKeyStore {
    /// Open the store on the global DB at `path`, on its own WAL
    /// connection (the `StoreAuditSink::open` precedent). The file
    /// must already be migrated — the caller opens the global DB
    /// through the normal startup path first.
    pub fn open(path: &Path) -> Result<Self, ApiKeyError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // THE setting that makes a second writer safe: without it a
        // concurrent commit fails the key write with SQLITE_BUSY
        // instead of waiting for it.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self::from_connection(conn))
    }

    /// Wrap an existing connection (tests, and callers that already
    /// hold the global DB handle). The connection must be migrated
    /// and is used exclusively by this store afterwards.
    pub fn from_connection(conn: Connection) -> Self {
        Self {
            conn: Mutex::new(conn),
        }
    }

    /// Mint a key. Validates name, store binding, creator, expiry,
    /// and permissions (through the ADR-87 D8 mint allowlist —
    /// never-grantable, wildcard, and unregistered keys are
    /// refused and named; an empty list is refused outright),
    /// generates 32 CSPRNG bytes, stores only the SHA-256 hex, and
    /// returns the plaintext exactly once.
    pub fn create(&self, req: CreateApiKey) -> Result<CreatedApiKey, ApiKeyError> {
        create_on(&self.lock(), req)
    }

    /// Every key's metadata, oldest first. Never the hash, never
    /// the plaintext — [`ApiKeyMetadata`] has no field for either.
    pub fn list(&self) -> Result<Vec<ApiKeyMetadata>, ApiKeyError> {
        list_on(&self.lock())
    }

    /// Revoke one key. Returns `true` when this call transitioned a
    /// live key, `false` for an unknown id or an already-revoked
    /// key (revocation is idempotent; the first timestamp stands).
    pub fn revoke(&self, id: &str, now: DateTime<Utc>) -> Result<bool, ApiKeyError> {
        revoke_on(&self.lock(), id, now)
    }

    /// Revoke every live key; returns how many transitioned. This
    /// is the ADR-87 D5 install-secret-rotation arm: survival of a
    /// key across rotation is never an accident of the hash-lookup
    /// design.
    ///
    /// This is NOT the JWT revoke-all (`kasirmu_api::revocation`):
    /// that records a token cutoff and does not touch `api_keys`,
    /// and this does not touch tokens. Rotation
    /// (`crate::rotate_secret`) does both halves that apply to it —
    /// a new signing secret (old JWTs stop validating) plus this
    /// key revoke-all — in one transaction.
    pub fn revoke_all(&self, now: DateTime<Utc>) -> Result<usize, ApiKeyError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let changed = revoke_all_on(&tx, now)?;
        tx.commit()?;
        Ok(changed)
    }

    /// How many keys are live at `now` (not revoked, not expired) —
    /// the count D5's rotation confirm copy names before revoking.
    /// The expiry verdict is judged in Rust through the seam (the
    /// seam cannot run in SQL) over the unrevoked keys, Exclusive as
    /// mint and verify already judge: at `expires_at` the key is
    /// dead, and NULL is never-expire. An unparseable stored expiry
    /// does not count as live — the old text comparison counted a
    /// garbage value sorting above `now` (say `zzz`) as a live key.
    pub fn active_count(&self, now: DateTime<Utc>) -> Result<usize, ApiKeyError> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT expires_at FROM api_keys WHERE revoked_at IS NULL")?;
        let rows = stmt.query_map([], |row| row.get::<_, Option<String>>(0))?;
        let mut count = 0usize;
        for row in rows {
            let live = foundation::timestamp::stored_deadline_live(
                row?.as_deref(),
                now,
                Boundary::Exclusive,
            );
            if live {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Verify a presented key at `now`. One index seek by SHA-256
    /// hash, whatever the presented shape. Stored permissions are
    /// re-validated against the mint allowlist on every verify, so
    /// a tampered row fails closed instead of granting keys the
    /// allowlist would never mint; the stored identity is
    /// re-validated the same way, before any outcome is named, so
    /// no arm carries a blank/padded id, name, or store binding
    /// into synthesized claims or audit. The store-binding decision
    /// (key's `store_id` vs the served store) is 4B's; this returns
    /// the binding.
    pub fn verify(
        &self,
        presented: &str,
        now: DateTime<Utc>,
    ) -> Result<VerifyOutcome, ApiKeyError> {
        let hash = hash_api_key(presented);
        let conn = self.lock();
        let row = conn
            .query_row(
                "SELECT id, name, store_id, permissions, expires_at, revoked_at \
                 FROM api_keys WHERE key_hash = ?1",
                rusqlite::params![hash],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, name, store_id, permissions, expires_at, revoked_at)) = row else {
            return Ok(VerifyOutcome::Unknown);
        };
        validate_stored_identity(&id, &name, &store_id)?;
        let identity = ApiKeyIdentity { id, name, store_id };
        if revoked_at.is_some() {
            return Ok(VerifyOutcome::Revoked(identity));
        }
        // Judge the stored expiry as the instant it names, the
        // same seam active_count uses: a text compare counted a
        // garbage value sorting after `now` (say `zzz`) as live
        // forever and misjudged offset spellings both ways.
        // Unparseable fails closed as Expired; expiry is
        // exclusive, so at expires_at the key is dead.
        if !foundation::timestamp::stored_deadline_live(
            expires_at.as_deref(),
            now,
            Boundary::Exclusive,
        ) {
            return Ok(VerifyOutcome::Expired(identity));
        }
        let permissions = parse_permissions(&permissions)?;
        validate_permissions(&permissions).map_err(|_| ApiKeyError::CorruptPermissions)?;
        Ok(VerifyOutcome::Valid(VerifiedApiKey {
            id: identity.id,
            name: identity.name,
            store_id: identity.store_id,
            permissions,
        }))
    }

    /// Record use of a key, throttled: writes `last_used_at = now`
    /// only when it is unset or older than
    /// [`LAST_USED_THROTTLE_MINUTES`], and only for a live key.
    /// Returns whether it wrote. 4B calls this off the request
    /// path after a `Valid` verify.
    pub fn touch_if_stale(&self, id: &str, now: DateTime<Utc>) -> Result<bool, ApiKeyError> {
        let stale_before = fmt_ts(now - Duration::minutes(LAST_USED_THROTTLE_MINUTES));
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let changed = tx.execute(
            "UPDATE api_keys SET last_used_at = ?1 \
             WHERE id = ?2 AND revoked_at IS NULL \
               AND (last_used_at IS NULL OR last_used_at <= ?3)",
            rusqlite::params![fmt_ts(now), id, stale_before],
        )?;
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Lock the connection, taking a poisoned lock rather than
    /// stalling the store forever (the audit sink's
    /// `unpoisoned_lock` invariant): a panicked holder cannot have
    /// left a half-written row, because every write here is one
    /// transaction.
    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Mint a key on a caller-owned global-DB connection (the IPC door
/// layer holds that connection already; opening a second one would
/// only add lock contention). Same validation and one-transaction
/// insert as [`ApiKeyStore::create`], which delegates here.
pub(crate) fn create_on(
    conn: &Connection,
    req: CreateApiKey,
) -> Result<CreatedApiKey, ApiKeyError> {
    let name = validate_name(&req.name)?;
    let store_id = validate_identity_field(&req.store_id, ApiKeyError::InvalidStoreId)?;
    let created_by = validate_identity_field(&req.created_by, ApiKeyError::InvalidCreatedBy)?;
    if let Some(expires_at) = req.expires_at
        && deadline_verdict(req.now, expires_at, Boundary::Exclusive).is_expired()
    {
        return Err(ApiKeyError::InvalidExpiry);
    }
    let permissions = validate_permissions(&req.permissions)?;
    let plaintext = generate_plaintext();
    let id = uuid::Uuid::new_v4().to_string();
    let key_prefix = plaintext[..KEY_PREFIX_LEN].to_string();
    let hash = hash_api_key(&plaintext);
    let tx = conn.unchecked_transaction()?;
    insert_row(
        &tx,
        &id,
        &name,
        &store_id,
        &hash,
        &key_prefix,
        &permissions,
        req.now,
        req.expires_at,
        &created_by,
    )?;
    tx.commit()?;
    Ok(CreatedApiKey {
        metadata: ApiKeyMetadata {
            id,
            name,
            store_id,
            key_prefix,
            permissions,
            created_at: fmt_ts(req.now),
            expires_at: req.expires_at.map(fmt_ts),
            revoked_at: None,
            last_used_at: None,
            created_by,
        },
        plaintext,
    })
}

const METADATA_COLUMNS: &str = "id, name, store_id, key_prefix, permissions, created_at, \
                                expires_at, revoked_at, last_used_at, created_by";

fn metadata_from_row(row: &rusqlite::Row<'_>) -> Result<ApiKeyMetadata, ApiKeyError> {
    let permissions: String = row.get(4)?;
    Ok(ApiKeyMetadata {
        id: row.get(0)?,
        name: row.get(1)?,
        store_id: row.get(2)?,
        key_prefix: row.get(3)?,
        // Effective grant only: parseable-but-ungrantable stored
        // permissions fail verify closed as a whole, so listing
        // them verbatim would show a grant (even a wildcard) the
        // key can never exercise.
        permissions: parse_permissions(&permissions)
            .and_then(|parsed| validate_permissions(&parsed))
            .unwrap_or_default(),
        created_at: row.get(5)?,
        expires_at: row.get(6)?,
        revoked_at: row.get(7)?,
        last_used_at: row.get(8)?,
        created_by: row.get(9)?,
    })
}

/// Every key metadata row, oldest first, on a caller-owned
/// connection. See [`ApiKeyStore::list`].
pub(crate) fn list_on(conn: &Connection) -> Result<Vec<ApiKeyMetadata>, ApiKeyError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {METADATA_COLUMNS} FROM api_keys ORDER BY created_at ASC, id ASC"
    ))?;
    let rows = stmt.query_map([], |row| Ok(metadata_from_row(row)))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row??);
    }
    Ok(out)
}

/// One key metadata row by id on a caller-owned connection, or
/// `None` for an unknown id. The revoke door reads this first so it
/// can authorize against the key's bound store before mutating.
pub(crate) fn get_on(conn: &Connection, id: &str) -> Result<Option<ApiKeyMetadata>, ApiKeyError> {
    let row = conn
        .query_row(
            &format!("SELECT {METADATA_COLUMNS} FROM api_keys WHERE id = ?1"),
            rusqlite::params![id],
            |row| Ok(metadata_from_row(row)),
        )
        .optional()?;
    row.transpose()
}

/// Revoke one key on a caller-owned connection. See
/// [`ApiKeyStore::revoke`].
pub(crate) fn revoke_on(
    conn: &Connection,
    id: &str,
    now: DateTime<Utc>,
) -> Result<bool, ApiKeyError> {
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE api_keys SET revoked_at = ?1 WHERE id = ?2 AND revoked_at IS NULL",
        rusqlite::params![fmt_ts(now), id],
    )?;
    tx.commit()?;
    Ok(changed > 0)
}

/// Revoke every live key bound to one store on a caller-owned
/// connection, returning how many transitioned. The store-scoped
/// twin of [`ApiKeyStore::revoke_all`] (which is global, for secret
/// rotation): a branch-scoped operator must not kill another
/// branch's keys from the IPC door.
pub(crate) fn revoke_all_for_store_on(
    conn: &Connection,
    store_id: &str,
    now: DateTime<Utc>,
) -> Result<usize, ApiKeyError> {
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        "UPDATE api_keys SET revoked_at = ?1 \
         WHERE store_id = ?2 AND revoked_at IS NULL",
        rusqlite::params![fmt_ts(now), store_id],
    )?;
    tx.commit()?;
    Ok(changed)
}

/// Revoke every live key on a caller-owned connection or
/// transaction, returning how many transitioned. The rotation path
/// calls this inside the same transaction that persists the new
/// install secret, so the secret and the revocations land or fail
/// together. A database without the table (pre-api_keys install
/// rotating before its migration ran) revokes zero, not an error.
pub(crate) fn revoke_all_on(conn: &Connection, now: DateTime<Utc>) -> Result<usize, ApiKeyError> {
    let table_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master \
         WHERE type = 'table' AND name = 'api_keys')",
        [],
        |row| row.get(0),
    )?;
    if !table_exists {
        return Ok(0);
    }
    let changed = conn.execute(
        "UPDATE api_keys SET revoked_at = ?1 WHERE revoked_at IS NULL",
        rusqlite::params![fmt_ts(now)],
    )?;
    Ok(changed)
}

/// 32 CSPRNG bytes as 64 lowercase hex behind the `kasir_` prefix —
/// the `new_secret` precedent in `lib.rs`, at the same strength.
fn generate_plaintext() -> String {
    use rand::Rng;
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!("{KEY_PREFIX}{}", hex::encode(bytes))
}

/// Longest stored key id verification accepts. The id becomes the
/// synthesized claims `jti`, and the JWT door refuses a `jti` over
/// its revoke-door cap (128) as individually unrevocable; a stored
/// id past that is corruption, not a credential. Mint writes a
/// 36-char UUID, so no minted key is near this.
const MAX_STORED_KEY_ID_LEN: usize = 128;

/// Re-judge a stored row's identity at verify, mint-equivalently:
/// the id must classify as an identity (non-blank, no whitespace or
/// control characters -- it becomes the claims `jti` and the
/// write-audit `key_id`), the name must be exactly what
/// [`validate_name`] would have stored (it becomes `sub`), and the
/// store binding must be exactly what mint's identity validation
/// would have stored. Anything else is a tampered or pre-guard row
/// and fails closed, like corrupt stored permissions.
fn validate_stored_identity(id: &str, name: &str, store_id: &str) -> Result<(), ApiKeyError> {
    if id.len() > MAX_STORED_KEY_ID_LEN
        || foundation::identity::classify_identity(id).is_err()
        || validate_name(name).ok().as_deref() != Some(name)
        || validate_identity_field(store_id, ApiKeyError::InvalidStoreId)
            .ok()
            .as_deref()
            != Some(store_id)
    {
        return Err(ApiKeyError::CorruptIdentity);
    }
    Ok(())
}

/// Trim and validate a key name.
fn validate_name(raw: &str) -> Result<String, ApiKeyError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(ApiKeyError::InvalidName("must not be empty"));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(ApiKeyError::InvalidName("must be at most 64 characters"));
    }
    if name.chars().any(char::is_control) {
        return Err(ApiKeyError::InvalidName(
            "must not contain control characters",
        ));
    }
    Ok(name.to_string())
}

/// Trim and validate an identity-ish field (`store_id`,
/// `created_by`) through the foundation identity seam: padding is
/// paste noise, blank is absent, control characters refuse.
fn validate_identity_field(raw: &str, err: ApiKeyError) -> Result<String, ApiKeyError> {
    foundation::identity::trimmed_identity_strict_control(Some(raw.to_string())).ok_or(err)
}

/// Dedupe (request order) and validate through the ADR-87 D8 mint
/// allowlist. Empty is refused before the allowlist sees it: keys
/// are stricter than a scopeless token claim.
fn validate_permissions(raw: &[String]) -> Result<Vec<String>, ApiKeyError> {
    let mut permissions: Vec<String> = Vec::new();
    for key in raw {
        if !permissions.contains(key) {
            permissions.push(key.clone());
        }
    }
    if permissions.is_empty() {
        return Err(ApiKeyError::EmptyPermissions);
    }
    kasirmu_api::read_tiers::validate_keys(&permissions)
        .map_err(ApiKeyError::RejectedPermissions)?;
    Ok(permissions)
}

/// Parse the stored JSON permission list. Anything that is not a
/// JSON list of strings is corruption, reported as such.
fn parse_permissions(stored: &str) -> Result<Vec<String>, ApiKeyError> {
    serde_json::from_str::<Vec<String>>(stored).map_err(|_| ApiKeyError::CorruptPermissions)
}

/// Insert one key row. Split out of `create` so the duplicate-hash
/// mapping is testable with a fixed hash — a generated key cannot
/// be made to collide on demand.
#[allow(clippy::too_many_arguments)]
fn insert_row(
    conn: &Connection,
    id: &str,
    name: &str,
    store_id: &str,
    key_hash: &str,
    key_prefix: &str,
    permissions: &[String],
    created_at: DateTime<Utc>,
    expires_at: Option<DateTime<Utc>>,
    created_by: &str,
) -> Result<(), ApiKeyError> {
    let permissions_json =
        serde_json::to_string(permissions).map_err(|_| ApiKeyError::CorruptPermissions)?;
    conn.execute(
        "INSERT INTO api_keys \
         (id, name, store_id, key_hash, key_prefix, permissions, \
          created_at, expires_at, revoked_at, last_used_at, created_by) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, NULL, ?9)",
        rusqlite::params![
            id,
            name,
            store_id,
            key_hash,
            key_prefix,
            permissions_json,
            fmt_ts(created_at),
            expires_at.map(fmt_ts),
            created_by,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "api_keys_tests.rs"]
mod tests;
