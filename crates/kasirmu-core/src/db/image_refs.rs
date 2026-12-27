//! Cloud image content spine — refcount maintenance, missing-hash computation,
//! GC, and push-queue management (spec 0046b §3.7, §3.6).
//!
//! `image_refs` tracks per-tenant hash refcounts so `GET /api/v1/images/{hash}`
//! can verify the requesting tenant actually references the hash (closing
//! cross-tenant fetch). `missing_hashes` drives the server-side nudge that
//! tells the desktop which hashes the cloud still needs.
//! `image_push_queue` persists pending desktop→cloud uploads.

use super::Store;
use crate::error::CoreError;
use rusqlite::OptionalExtension;

/// A validated image content hash: exactly 16 lowercase hex characters
/// (the first 16 hex chars of the SHA-256 of the transcoded WebP bytes).
///
/// This is the shared grammar every image-hash consumer assumes: the
/// value is interpolated into filesystem paths (`{hash}.webp`) and URLs
/// (`/api/v1/images/{hash}`), so anything outside the grammar — a
/// traversal-shaped string, an uppercase variant, a truncated digest —
/// must be refused at the setter that would STORE it, not discovered by
/// whichever consumer later builds a path from it. The core setters that
/// write hash strings (`ref_image`, `enqueue_image_push`,
/// `set_product_image`, `set_user_avatar`, profile writes) all parse
/// through here; read-side lookups deliberately do not, so a legacy or
/// synced row outside the grammar still answers "absent" instead of
/// erroring a whole listing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hash16(String);

impl Hash16 {
    /// Parse `value` as a hash16, refusing anything outside the grammar.
    ///
    /// The refused value is deliberately NOT echoed into the error: it is
    /// caller-controlled and may carry control characters or be
    /// arbitrarily long, and the error reaches logs and the wire.
    pub fn parse(value: &str) -> Result<Self, CoreError> {
        if Self::is_valid(value) {
            Ok(Self(value.to_owned()))
        } else {
            Err(CoreError::Validation {
                field: "hash",
                message: "hash must be 16 lowercase hex characters".into(),
            })
        }
    }

    /// Whether `value` is inside the hash16 grammar, without allocating.
    pub fn is_valid(value: &str) -> bool {
        value.len() == 16
            && value
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    }

    /// The hash as a string slice, for binding into SQL / paths / URLs.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Hash16 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::ops::Deref for Hash16 {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Hash16 {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for Hash16 {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for Hash16 {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, CoreError> {
        Self::parse(value)
    }
}

impl std::str::FromStr for Hash16 {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, CoreError> {
        Self::parse(value)
    }
}

/// The smallest SQLite ceiling this module must keep working on:
/// `SQLITE_MAX_VARIABLE_NUMBER` is 32 766 on the bundled rusqlite
/// 3.4x engine but **999** on any pre-3.32 build, so a data-driven statement
/// has to fit under 999 to be portable across the engines this crate ships on.
const SQLITE_MAX_VARIABLES: usize = 999;

/// Parameters a chunked `IN` statement binds BESIDES the chunk — the
/// leading `?1` tenant id in `Store::missing_hashes`.
/// Placeholder numbering starts at `1 + IMAGE_REFS_LEAD_PARAMS`, so
/// the ceiling check counts them too.
const IMAGE_REFS_LEAD_PARAMS: usize = 1;

/// How many values one data-driven `IN (…)` list in this module may
/// bind at a time.
///
/// `Store::missing_hashes`'s candidate hashes bind ONE PARAMETER PER
/// HASH, and the list length comes from DATA — every distinct image hash in a
/// tenant's catalog on `GET /api/v1/products` (its
/// `list_products` has no LIMIT), or a caller-supplied
/// `?hashes=a,b,c` on `GET /api/v1/images:missing` — not
/// from a fixed schema. Above the SQLite ceiling
/// ([`SQLITE_MAX_VARIABLES`]) the statement stops executing: the
/// handler answers 500, or — where the caller swallows the error with
/// `unwrap_or_default()` — silently answers the empty set. 900 plus
/// the lead parameter stays under even the historical 999 ceiling; see
/// `missing_hashes_survives_a_list_longer_than_the_chunk`.
///
/// This is a CHUNK SIZE, never a threshold that switches the filter off: a
/// long list is read in MORE chunks, not in an unscoped sweep that would
/// return rows outside the tenant or the whole table.
const IMAGE_REFS_IN_CHUNK: usize = 900;

/// Pin the invariant at COMPILE time: a chunk plus the leading parameters it
/// also binds must stay under the smallest supported ceiling, or the chunking
/// is itself the bug. A `const` assert fails every build, not only a
/// test run someone remembers.
const _: () = assert!(
    IMAGE_REFS_IN_CHUNK + IMAGE_REFS_LEAD_PARAMS < SQLITE_MAX_VARIABLES,
    "IMAGE_REFS_IN_CHUNK must stay below SQLite's 999-variables-per-statement ceiling (pre-3.32 builds)"
);

// ── Image refs (cloud content spine) ─────────────────────────────────

impl Store<'_> {
    /// Increment the refcount for `(tenant_id, hash)`, recording `bytes` on
    /// first insert. Idempotent when the (tenant, hash) pair already exists
    /// (refcount simply increases).
    pub fn ref_image(&self, tenant_id: &str, hash: &str, bytes: i64) -> Result<(), CoreError> {
        let hash = Hash16::parse(hash)?;
        // `bytes` is the quota accounting `image_bytes_used` sums: a
        // negative value would subtract from the tenant's total and mint
        // headroom, and the column carries no CHECK. Refuse before the
        // upsert, like the hash grammar above (mirror of the pg
        // `ref_image` refusal). Zero stays legitimate (an empty upload's
        // bookkeeping row costs nothing).
        if bytes < 0 {
            return Err(CoreError::Validation {
                field: "bytes",
                message: "bytes must be ≥ 0".into(),
            });
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.conn.execute(
            "INSERT INTO image_refs (tenant_id, hash, refcount, bytes, updated_at)
             VALUES (?1, ?2, 1, ?3, ?4)
             ON CONFLICT(tenant_id, hash) DO UPDATE SET
                 refcount = refcount + 1,
                 bytes = excluded.bytes,
                 updated_at = excluded.updated_at",
            rusqlite::params![tenant_id, hash.as_str(), bytes, now],
        )?;
        Ok(())
    }

    /// Decrement the refcount for `(tenant_id, hash)`.
    ///
    /// If the refcount reaches zero the row is kept for the grace window
    /// (cloud GC sweeps refcount=0 rows older than the configured grace).
    /// Returns the number of rows affected (0 means the pair did not exist).
    ///
    /// The decrement is the literal `1`, not a caller-supplied amount, so the
    /// negative-input class that `MAX(total_spent_minor - ?1, 0)` was vulnerable
    /// to (`e29c7b050`) cannot reach this clamp: there is no parameter to make
    /// negative.
    pub fn unref_image(&self, tenant_id: &str, hash: &str) -> Result<usize, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let affected = self.conn.execute(
            "UPDATE image_refs SET refcount = MAX(refcount - 1, 0), updated_at = ?1
             WHERE tenant_id = ?2 AND hash = ?3",
            rusqlite::params![now, tenant_id, hash],
        )?;
        Ok(affected)
    }

    /// Check whether a tenant has an active reference to `hash`.
    pub fn image_ref_exists(&self, tenant_id: &str, hash: &str) -> Result<bool, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM image_refs WHERE tenant_id = ?1 AND hash = ?2 AND refcount > 0",
            rusqlite::params![tenant_id, hash],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    /// Whether ANY tenant still holds an active reference to `hash`.
    ///
    /// **IMG-01.** The image files are content-addressed in ONE shared
    /// directory (`{hash16}.webp`) while the refcounts here are PER TENANT:
    /// two tenants that upload the same bytes get one file and two rows.
    /// The cloud GC sweeps one tenant at a time, so before it deletes a file
    /// it has to ask this question — otherwise tenant A retiring its last
    /// product that used a shared photo deletes the file tenant B is still
    /// serving, and B's `GET /api/v1/images/{hash}` never recovers (its ref
    /// still exists, so `missing_hashes` will not ask the terminal to
    /// re-push it).
    ///
    /// Deliberately NOT tenant-scoped: the caller has already deleted its own
    /// row, so any `refcount > 0` row left is somebody else's.
    pub fn image_hash_still_referenced(&self, hash: &str) -> Result<bool, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM image_refs WHERE hash = ?1 AND refcount > 0",
            rusqlite::params![hash],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    /// Which of `hashes` the tenant has an ACTIVE reference to (`refcount > 0`).
    ///
    /// The batched form of calling [`Store::image_ref_exists`] once per hash:
    /// the same predicate, ONE statement per chunk inside ONE transaction, and
    /// the per-hash answers mapped back to the caller's list. The answer is a
    /// `Vec<bool>` parallel to `hashes` (including any hash repeated in it),
    /// so an order-sensitive caller — the pack frames run in request order —
    /// needs no side map to put the answers back.
    ///
    /// Shares `missing_hashes`'s data-driven chunking (`IMAGE_REFS_IN_CHUNK`):
    /// the list length comes from the caller, never from the schema, so a long
    /// list is read in MORE chunks rather than in an unscoped sweep. Absent
    /// hashes default to `false`, which is what makes a chunk that lost a row
    /// indistinguishable from a genuinely-unreferenced hash — the chunking is
    /// pinned by `image_refs_present_survives_a_list_longer_than_the_chunk`.
    ///
    /// One transaction, not one auto-commit per chunk: every chunk reads the
    /// same snapshot, so a concurrent ref/unref cannot make two hashes of the
    /// same pack disagree about which snapshot they were read from.
    pub fn image_refs_present(
        &self,
        tenant_id: &str,
        hashes: &[&str],
    ) -> Result<Vec<bool>, CoreError> {
        use std::collections::HashSet;
        if hashes.is_empty() {
            return Ok(vec![]);
        }
        // A pack repeats hashes routinely (the client's catalog is deduped per
        // product, not per request), so the `IN` list is built from the DISTINCT
        // set — chunk count scales with distinct hashes, not with the raw list.
        let distinct: HashSet<&str> = hashes.iter().copied().collect();
        let distinct: Vec<&str> = distinct.into_iter().collect();
        let tx = self.conn.unchecked_transaction()?;
        let mut present: HashSet<&str> = HashSet::with_capacity(distinct.len());
        for chunk in distinct.chunks(IMAGE_REFS_IN_CHUNK) {
            let placeholders: Vec<String> = (1..=chunk.len())
                .map(|i| format!("?{}", i + IMAGE_REFS_LEAD_PARAMS)) // ?1 = tenant_id, ?2.. = hashes
                .collect();
            let sql = format!(
                "SELECT hash FROM image_refs WHERE tenant_id = ?1 AND hash IN ({}) AND refcount > 0",
                placeholders.join(", ")
            );
            let mut stmt = tx.prepare(&sql)?;
            let mut param_refs: Vec<&dyn rusqlite::types::ToSql> =
                Vec::with_capacity(chunk.len() + IMAGE_REFS_LEAD_PARAMS);
            param_refs.push(&tenant_id as &dyn rusqlite::types::ToSql);
            for c in chunk {
                param_refs.push(c);
            }
            let rows: Vec<String> = stmt
                .query_map(param_refs.as_slice(), |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            // Map the rows back onto the caller's BORROWED hashes so the set
            // keeps the caller's lifetimes (no `String` kept past the loop, no
            // per-hash clone) — the chunk is the only thing a row can match.
            for row in rows {
                if let Some(found) = chunk.iter().find(|c| **c == row.as_str()) {
                    present.insert(*found);
                }
            }
        }
        tx.commit()?;
        Ok(hashes.iter().map(|h| present.contains(h)).collect())
    }

    /// Given a list of candidate hashes, return the subset that the tenant
    /// does NOT have an active reference for (set-difference: candidates -
    /// present). Used by the server to compute `missing_hashes` on the
    /// catalog snapshot response.
    ///
    /// The candidate list is data-driven and unbounded (see
    /// `IMAGE_REFS_IN_CHUNK`), so it is read in chunks inside ONE
    /// transaction: each chunk rebuilds its placeholders and argument vector
    /// and feeds the same `present` set, and the result is projected
    /// at the end in the CALLER'S candidate order. The statement never ordered
    /// or deduplicated rows (no `ORDER BY`, no `DISTINCT` —
    /// the single-statement version had neither), so chunking changes no
    /// result shape: a hash duplicated in the input still flows through
    /// duplicated, exactly as before; both real callers dedup upstream.
    pub fn missing_hashes<'a>(
        &self,
        tenant_id: &str,
        candidates: &[&'a str],
    ) -> Result<Vec<&'a str>, CoreError> {
        if candidates.is_empty() {
            return Ok(vec![]);
        }
        use std::collections::HashSet;
        // ONE transaction around the whole chunk loop: every chunk reads the
        // same snapshot, so a concurrent ref/unref between chunks cannot split
        // the answer.
        let tx = self.conn.unchecked_transaction()?;
        // THE CHUNK LOOP, and the ACCUMULATOR the chunks feed. Chunks are
        // DISJOINT by hash and this query is a pure filter, so the union of
        // the per-chunk hits is exactly the set one query over the whole list
        // returns — there is no fallback to a tenant-wide statement when the
        // list is long; that would be the hole the filter exists to close.
        let mut present: HashSet<String> = HashSet::new();
        for chunk in candidates.chunks(IMAGE_REFS_IN_CHUNK) {
            let placeholders: Vec<String> = (1..=chunk.len())
                .map(|i| format!("?{}", i + IMAGE_REFS_LEAD_PARAMS)) // ?1 = tenant_id, ?2.. = hashes
                .collect();
            let sql = format!(
                "SELECT hash FROM image_refs WHERE tenant_id = ?1 AND hash IN ({}) AND refcount > 0",
                placeholders.join(", ")
            );
            let mut stmt = tx.prepare(&sql)?;
            let mut param_refs: Vec<&dyn rusqlite::types::ToSql> =
                Vec::with_capacity(chunk.len() + IMAGE_REFS_LEAD_PARAMS);
            param_refs.push(&tenant_id as &dyn rusqlite::types::ToSql);
            for c in chunk {
                param_refs.push(c);
            }
            let rows: Vec<String> = stmt
                .query_map(param_refs.as_slice(), |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            present.extend(rows);
        }
        tx.commit()?;
        Ok(candidates
            .iter()
            .filter(|c| !present.contains(**c))
            .copied()
            .collect())
    }

    /// Sweep rows where refcount = 0 and updated_at is older than
    /// `grace_secs`. Returns the deleted hashes so the caller can remove
    /// the corresponding files.
    pub fn gc_images(&self, tenant_id: &str, grace_secs: i64) -> Result<Vec<String>, CoreError> {
        let cutoff = format!("-{grace_secs} seconds");
        let mut stmt = self.conn.prepare(
            "DELETE FROM image_refs
             WHERE tenant_id = ?1 AND refcount = 0
               AND datetime(updated_at) <= datetime('now', ?2)
             RETURNING hash",
        )?;
        let hashes: Vec<String> = stmt
            .query_map(rusqlite::params![tenant_id, cutoff], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(hashes)
    }

    /// Sum of `bytes` for all active refs (refcount > 0) for the tenant.
    /// Used for the 4 GB soft-alert metric (§3.7).
    pub fn image_bytes_used(&self, tenant_id: &str) -> Result<i64, CoreError> {
        self.conn
            .query_row(
                "SELECT COALESCE(SUM(bytes), 0) FROM image_refs WHERE tenant_id = ?1 AND refcount > 0",
                rusqlite::params![tenant_id],
                |r| r.get(0),
            )
            .map_err(CoreError::from)
    }

    // ── Push queue management (desktop) ───────────────────────────────

    /// Enqueue a hash for upload. Idempotent: if the hash is already in the
    /// queue, the existing row is kept (no-op).
    pub fn enqueue_image_push(&self, hash: &str, size_bytes: i64) -> Result<(), CoreError> {
        let hash = Hash16::parse(hash)?;
        // `size_bytes` is the stored size accounting for the pending
        // upload (producer: the transcoded WebP's byte length) and the
        // column carries no CHECK: a negative value is corrupt accounting
        // that any sum over the queue would subtract. Refuse before the
        // insert — including the INSERT OR IGNORE duplicate path, which
        // would otherwise silently accept it (mirror of the `ref_image`
        // bytes refusal). Zero stays legitimate (empty bookkeeping row).
        if size_bytes < 0 {
            return Err(CoreError::Validation {
                field: "size_bytes",
                message: "size_bytes must be ≥ 0".into(),
            });
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.conn.execute(
            "INSERT OR IGNORE INTO image_push_queue (hash, size_bytes, next_attempt_at, enqueued_at)
             VALUES (?1, ?2, ?3, ?3)",
            rusqlite::params![hash.as_str(), size_bytes, now],
        )?;
        Ok(())
    }

    /// Peek the next batch of up to `limit` images ready for upload (rows
    /// whose `next_attempt_at` is due). Returns (hash, size_bytes, attempts).
    pub fn peek_push_batch(&self, limit: usize) -> Result<Vec<(String, i64, i32)>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT hash, size_bytes, attempts FROM image_push_queue
             WHERE datetime(next_attempt_at) <= datetime('now')
             ORDER BY next_attempt_at ASC, enqueued_at ASC
             LIMIT ?1",
        )?;
        // `try_from` rather than `as i64`: `limit` is caller-supplied and
        // reaches a SQL `LIMIT`, so a value beyond `i64` should be refused
        // rather than wrapped into a small (or negative) page size.
        let limit_i64 = i64::try_from(limit).map_err(|_| CoreError::Validation {
            field: "limit",
            message: format!("batch limit {limit} exceeds i64"),
        })?;
        let rows = stmt.query_map(rusqlite::params![limit_i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Record a push attempt for a hash. On success the row is deleted; on
    /// failure the attempt counter is bumped and `next_attempt_at` is set
    /// with AWS full-jitter backoff: delay = uniform(1, min(30 min, 60 s *
    /// 2^attempts)). The failure that would take the counter past 8
    /// dead-letters the entry (deleted) instead of bumping it.
    ///
    /// IMG-WORKER-RACE-01: the bump is ONE atomic `UPDATE ... SET
    /// attempts = attempts + 1`, jitter included, so there is no
    /// read-modify-write window for two retry workers racing the same hash
    /// to both read attempts=N and both write N+1 - a silent lost update
    /// that under-counts the backoff schedule. It replaces a
    /// `BEGIN IMMEDIATE` read-modify-write that was already correct but
    /// held the write lock across a SELECT, a jitter draw, and an UPDATE;
    /// under the coverage job's saturated runner that longer lock hold,
    /// queued eight deep behind FULL-synchronous commits, could push a
    /// waiter past its 5 s `busy_timeout`. That failure was never a lost
    /// update - the waiter got `database is locked` and the counter still
    /// equalled the number of workers that landed - but the race test
    /// counted both alike. The single statement holds the write lock only
    /// for its own commit, and the test now reports which failure it saw.
    pub fn mark_push_attempt(&self, hash: &str, success: bool) -> Result<(), CoreError> {
        if success {
            self.conn.execute(
                "DELETE FROM image_push_queue WHERE hash = ?1",
                rusqlite::params![hash],
            )?;
            return Ok(());
        }
        // The jitter cap is `min(1800, 60 * 2^attempts)`: at attempts >= 5
        // the exponential already exceeds the 30-minute cap (60 * 32 =
        // 1920), so the CASE never shifts by more than 4 and a corrupt
        // huge/negative count cannot overflow anything. Negative attempts
        // (a hand-edited row) clamp to the attempts=0 cap, as before.
        // `random() & i64::MAX` is the non-negative draw; `abs(random())`
        // would overflow on the single i64::MIN value. The `1 +` lower
        // bound guarantees the row leaves the immediate due window - a
        // 0-second draw would spin the retry loop.
        //
        // `typeof(attempts) = 'integer'` keeps a corrupt non-integer
        // counter (blob/text) out of the arithmetic: SQLite would happily
        // compute `X'FFFF' + 1 = 1` and silently reset the schedule. Such
        // a row falls through to the read below, which surfaces the same
        // `CoreError::Db` the old read-modify-write raised.
        let bumped = self
            .conn
            .query_row(
                "UPDATE image_push_queue
                 SET attempts = attempts + 1,
                     next_attempt_at = strftime(
                         '%Y-%m-%dT%H:%M:%fZ', 'now',
                         '+' || (1 + ((random() & 9223372036854775807) % (
                             CASE
                                 WHEN attempts <= 0 THEN 60
                                 WHEN attempts >= 5 THEN 1800
                                 ELSE 60 << attempts
                             END
                         ))) || ' seconds'
                     )
                 WHERE hash = ?1 AND attempts < 8 AND typeof(attempts) = 'integer'
                 RETURNING attempts",
                rusqlite::params![hash],
                |r| r.get::<_, i64>(0),
            )
            .optional()?;
        if bumped.is_some() {
            return Ok(());
        }
        // No row bumped: the hash is absent (a no-op, as before), the
        // counter already reached 8 (dead-letter it), or the counter is
        // corrupt. The conditional DELETE keeps the dead-letter atomic
        // against a racing worker; if it deletes nothing, the read
        // distinguishes absent (Ok) from corrupt (the Db error reading
        // the counter as an integer raises).
        let deleted = self.conn.execute(
            "DELETE FROM image_push_queue
             WHERE hash = ?1 AND attempts >= 8 AND typeof(attempts) = 'integer'",
            rusqlite::params![hash],
        )?;
        if deleted == 0 {
            let _: Option<i32> = self
                .conn
                .query_row(
                    "SELECT attempts FROM image_push_queue WHERE hash = ?1",
                    rusqlite::params![hash],
                    |r| r.get(0),
                )
                .optional()?;
        }
        Ok(())
    }

    /// Delete a dead-lettered (or manually cleared) push entry.
    pub fn clear_push_entry(&self, hash: &str) -> Result<(), CoreError> {
        self.conn.execute(
            "DELETE FROM image_push_queue WHERE hash = ?1",
            rusqlite::params![hash],
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "image_refs_tests.rs"]
mod tests;
