//! Token revocation for the API surface: a persisted epoch plus a jti denylist.
//!
//! A JWT validates itself, so before this module `exp` was the ONLY thing that
//! could end a token's life (see [`crate::auth`]). This module adds the other
//! half: a revocation record the server consults on every authenticated request.
//!
//! The record is ONE JSON document in the existing `settings` table (SQLite
//! `settings`; Postgres `settings`) under
//! [`SETTINGS_KEY`](crate::revocation::SETTINGS_KEY). No schema change: a
//! key-value row already exists, and a migration would need owner approval.
//!
//! * `global_cutoff` — every token whose `iat` is at or before this epoch second
//!   is refused ("revoke everything");
//! * `terminals` — the same cutoff per registered `terminal_id` ("revoke one
//!   device");
//! * `denied` — individual `jti`s ("revoke exactly this leaked token"), pruned
//!   once their own `exp` has passed so the document stays bounded.
//!
//! Main functions: [`revoke_all`](crate::revocation::revoke_all),
//! [`revoke_terminal`](crate::revocation::revoke_terminal) and
//! [`revoke_token`](crate::revocation::revoke_token) write the record;
//! [`revoked_reason`](crate::revocation::revoked_reason) reads it. The read
//! runs inside the auth middleware's bearer-token step, so every surface that
//! validates a token is covered — including the cloud server's sync and
//! payment routers, which share that middleware.
//!
//! # Operator procedure
//!
//! All three doors are admin-key gated (`X-Admin-Key`), like token minting:
//!
//! * **Revoke one leaked token** (a pasted web/dashboard key):
//!   `POST /api/v1/tokens/revoke {"jti": "<token_id from the mint response>"}`.
//!   Only that token dies; siblings from the same label/device keep working.
//! * **Revoke one device**: `POST /api/v1/terminals/<terminal_id>/revoke`.
//!   Every token minted for that device before now dies. The device can mint a
//!   NEW token with its device secret unless the secret is rotated too, so
//!   follow with `POST /api/v1/terminals` (re-registration rotates the secret).
//! * **Revoke everything** (signing secret believed compromised):
//!   `POST /api/v1/tokens/revoke-all`. Every outstanding token dies; clients
//!   re-mint. Terminal tokens are NOT spared — re-mint after the call.
//!
//! Named API keys (`kasir_...`, ADR-87 D4/D5) are NOT tokens and this
//! module does not touch them: JWT revoke-all leaves `api_keys`
//! alone, and key revoke-all leaves tokens alone. Rotating the
//! install secret is the operation that does both halves — a new
//! signing secret plus revoking every live key — in the local-api
//! crate, which owns the global-DB key table.
//!
//! # Effect and limits
//!
//! The revoking process applies the change to its in-memory snapshot and to the
//! store in one step, so the next authenticated request in that process is
//! already refused. Other processes re-read the store at most `SNAPSHOT_TTL`
//! after their last read, so a fleet sees a revocation within that window —
//! sufficient for the single-container deployment, and the honest limit if the
//! server is ever scaled out.
//!
//! The record is BOUNDED. A denied `jti` stays until its own `exp`; a
//! per-terminal cutoff stays for [`crate::revocation::TERMINAL_CUTOFF_HORIZON_SECS`] (the terminal
//! token cap), after which every token it covers is past the lifetime cap and
//! refused by `exp` alone — so the document cannot grow one dead entry per
//! revoked device forever. That bound is also why no `token_epoch` column was
//! added to `sync_terminals`: the `iat`-vs-cutoff comparison is the same kill
//! switch without a schema change (see [`crate::revocation::SETTINGS_KEY`]).
//!
//! Cutoffs are epoch SECONDS and a token is revoked when `iat <= cutoff`, so the
//! comparison is coarse by one second in the fail-closed direction: a token
//! minted in the same second as the revoke is also refused (the client simply
//! re-mints). A token minted in a later second is accepted.
//!
//! A revocation is durable: the store is written before the endpoint answers
//! 200, so a restart cannot resurrect a revoked token. A store read failure on
//! the request path keeps the last known snapshot instead of silently
//! un-revoking (a loud `tracing::warn!` names the failure); with no snapshot
//! yet (cold start) it fails closed and retries on the next request, never
//! caching an empty record over a store it could not read.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, RwLock};
use std::time::{Duration, Instant};

use deadpool_postgres::Pool;
use foundation::time_verdict::{Boundary, deadline_verdict};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex as AsyncMutex;

use crate::AppState;
use crate::auth::{ApiTokenClaims, MAX_TERMINAL_TOKEN_HOURS, signing_secret};

/// Settings key holding the whole revocation record as one JSON document.
///
/// The value shape is [`RevocationTable`]. Kept out of the `sync_terminals`
/// table on purpose: adding a column there is a migration, and the
/// per-terminal `iat`-vs-cutoff comparison already gives the same kill switch
/// without one. A cutoff entry expires with the tokens it covers (see
/// [`crate::revocation::TERMINAL_CUTOFF_HORIZON_SECS`]), so the document does not accumulate dead
/// device entries.
pub const SETTINGS_KEY: &str = "auth.token_revocations";

/// How long a per-terminal cutoff must be kept before it can prove nothing.
///
/// A cutoff revokes every token whose `iat` is at or before it, and this
/// server refuses any token whose stated lifetime exceeds the cap
/// ([`MAX_TERMINAL_TOKEN_HOURS`]) — at mint AND again at validation. So once a
/// cutoff is older than that cap, every token it covers has expired on its own
/// and the entry can go: [`RevocationTable::prune`] drops it, which is what
/// keeps `terminals` from growing one dead entry per revoked device forever.
pub const TERMINAL_CUTOFF_HORIZON_SECS: i64 = MAX_TERMINAL_TOKEN_HOURS * 3600;

/// How long a loaded snapshot is served before the store is re-read.
///
/// This is a FLEET-visibility bound, not the revocation latency: a process that
/// performs the revoke updates its own snapshot immediately, so its next
/// authenticated request is already refused.
const SNAPSHOT_TTL: Duration = Duration::from_secs(5);

/// Why a token was refused, for the audit log and the 401 body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RevocationCause {
    /// The global cutoff is at or past this token's `iat`.
    Global,
    /// This token's `terminal_id` has a cutoff at or past its `iat`.
    Terminal,
    /// This token's `jti` is on the denylist.
    Token,
}

impl RevocationCause {
    /// Stable label used in logs and in the 401 response.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Terminal => "terminal",
            Self::Token => "token",
        }
    }
}

/// The persisted revocation record — one JSON document in the settings store.
///
/// Every field defaults, so a document written by an older build still parses
/// (a missing section simply means "nothing revoked in that dimension").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevocationTable {
    /// Epoch second; tokens whose `iat` is at or before it are refused.
    #[serde(default)]
    pub global_cutoff: i64,
    /// Per-terminal cutoffs, same semantics as [`Self::global_cutoff`].
    #[serde(default)]
    pub terminals: BTreeMap<String, i64>,
    /// Denied `jti` → the token's own `exp` (the pruning horizon).
    #[serde(default)]
    pub denied: BTreeMap<String, i64>,
}

impl RevocationTable {
    /// Parse a stored document. An empty value is an empty record.
    ///
    /// # Errors
    ///
    /// Returns the parser message when the stored value is not valid JSON for
    /// this shape. Callers keep their previous snapshot in that case rather
    /// than treating a corrupt row as "nothing is revoked".
    pub fn parse(raw: &str) -> Result<Self, String> {
        serde_json::from_str(raw).map_err(|e| e.to_string())
    }

    /// Serialize the record for the settings store.
    ///
    /// INVARIANT: the record is a flat map of integers and strings, so
    /// `serde_json` cannot fail on it — there is no float, no non-string key
    /// and no type that can reject serialization.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self)
            .expect("INVARIANT: a map of integers and strings always serializes")
    }

    /// Why (if at all) this token is revoked by this record.
    pub fn reason(&self, claims: &ApiTokenClaims) -> Option<RevocationCause> {
        let issued = claims.iat as i64;
        // Inclusive: a token issued AT the cutoff second is revoked.
        // The armed check is not a verdict (0 = never armed), so it
        // stays a range pattern rather than a seam comparison.
        if matches!(self.global_cutoff, 1..)
            && deadline_verdict(issued, self.global_cutoff, Boundary::Inclusive).is_live()
        {
            return Some(RevocationCause::Global);
        }
        if let Some(terminal_id) = claims.terminal_id.as_deref()
            && let Some(&cutoff) = self.terminals.get(terminal_id)
            && deadline_verdict(issued, cutoff, Boundary::Inclusive).is_live()
        {
            return Some(RevocationCause::Terminal);
        }
        if self.denied.contains_key(&claims.jti) {
            return Some(RevocationCause::Token);
        }
        None
    }

    /// Revoke every token minted at or before `now`; returns the cutoff.
    ///
    /// Monotonic: an existing later cutoff is never moved backwards, so calling
    /// this twice can only leave more revoked, never less.
    pub fn revoke_all_at(&mut self, now: i64) -> i64 {
        self.prune(now);
        // Monotonicity: only a strictly later instant moves the
        // cutoff (inclusive deadline not yet passed = no move).
        if deadline_verdict(now, self.global_cutoff, Boundary::Inclusive).is_expired() {
            self.global_cutoff = now;
        }
        self.global_cutoff
    }

    /// Revoke every token minted for one terminal at or before `now`.
    pub fn revoke_terminal_at(&mut self, terminal_id: &str, now: i64) -> i64 {
        self.prune(now);
        let cutoff = self.terminals.entry(terminal_id.to_owned()).or_insert(now);
        if deadline_verdict(now, *cutoff, Boundary::Inclusive).is_expired() {
            *cutoff = now;
        }
        *cutoff
    }

    /// Deny one `jti` until its own `exp`.
    ///
    /// Monotonic, like the cutoff twins: a repeated denial never
    /// shrinks the horizon. Overwriting with a smaller `exp` let the
    /// next [`Self::prune`] drop the entry and resurrect a token
    /// that was still live, breaking the documented idempotence of
    /// denying an already-denied id.
    pub fn deny_at(&mut self, jti: &str, exp: i64) {
        let horizon = self.denied.entry(jti.to_owned()).or_insert(exp);
        if exp > *horizon {
            *horizon = exp;
        }
    }

    /// Drop entries that can no longer revoke anything.
    ///
    /// The denylist keeps an entry until the token's own `exp`. A per-terminal
    /// cutoff keeps its entry for [`crate::revocation::TERMINAL_CUTOFF_HORIZON_SECS`] after the
    /// cutoff, because after that every token it covers is past the lifetime cap
    /// and therefore invalid by `exp` alone — see that constant's safety
    /// argument. Pruning can only ever shorten the record's reach over tokens
    /// that are already expired.
    pub fn prune(&mut self, now: i64) {
        self.denied.retain(|_, exp| *exp > now);
        let horizon = now.saturating_sub(TERMINAL_CUTOFF_HORIZON_SECS);
        self.terminals.retain(|_, cutoff| *cutoff > horizon);
    }

    /// True when the record revokes nothing (the common case).
    pub fn is_empty(&self) -> bool {
        self.global_cutoff == 0 && self.terminals.is_empty() && self.denied.is_empty()
    }
}

/// Where the revocation record is persisted.
///
/// The two branches mirror the two data layers `AppState` already carries:
/// the cloud server's Postgres pool, and the SQLite connection every other
/// mount uses. Both use the EXISTING `settings` table.
#[derive(Clone)]
pub enum Backend {
    /// SQLite `settings` table, guarded by the mount's connection mutex.
    Sqlite(Arc<AsyncMutex<Connection>>),
    /// Postgres `settings` table via the cloud server's pool.
    Pg(Pool),
}

impl Backend {
    /// Read the record (absent row = empty record).
    async fn load(&self) -> Result<RevocationTable, String> {
        let raw = match self {
            Self::Sqlite(db) => {
                let db = db.lock().await;
                kasirmu_core::Settings::get(&db, SETTINGS_KEY).map_err(|e| e.to_string())?
            }
            Self::Pg(pool) => crate::pg::get_setting_pg(pool, SETTINGS_KEY).await?,
        };
        match raw {
            None => Ok(RevocationTable::default()),
            Some(raw) if raw.trim().is_empty() => Ok(RevocationTable::default()),
            Some(raw) => RevocationTable::parse(&raw),
        }
    }

    /// Persist the record; the caller only reports success after this returns.
    async fn store(&self, table: &RevocationTable) -> Result<(), String> {
        let json = table.to_json();
        match self {
            Self::Sqlite(db) => {
                let db = db.lock().await;
                kasirmu_core::Settings::set(&db, SETTINGS_KEY, &json).map_err(|e| e.to_string())
            }
            Self::Pg(pool) => crate::pg::set_setting_pg(pool, SETTINGS_KEY, &json).await,
        }
    }
}

/// The persistence backend for a mount, from the state it already carries.
pub fn state_backend(state: &AppState) -> Backend {
    match &state.pg {
        Some(pool) => Backend::Pg(pool.clone()),
        None => Backend::Sqlite(state.db.clone()),
    }
}

/// What a revoke call changed, for the response body and the audit event.
#[derive(Debug, Clone)]
pub struct RevocationOutcome {
    /// `"all"`, `"terminal"` or `"token"`.
    pub scope: &'static str,
    /// The cutoff that now applies (epoch seconds), or the denial's own time.
    pub cutoff: i64,
    /// The device the cutoff was recorded for, when the scope is per-device.
    pub terminal_id: Option<String>,
    /// The token id denied, when the scope is per-token.
    pub jti: Option<String>,
}

/// A loaded snapshot plus when it was read.
struct CachedTable {
    table: Arc<RevocationTable>,
    loaded_at: Instant,
}

/// Snapshots keyed by the RESOLVED signing secret — the same partition
/// `JWT_CACHE` uses, so two mounts with different secrets never share a record.
static TABLES: LazyLock<RwLock<HashMap<String, CachedTable>>> =
    // skipcq -- RwLock<HashMap> deliberate: tiny per-secret snapshot registry read on every request; whole-map guard keeps snapshot publish atomic with the STATE_LOCK refresh protocol, no sharding benefit
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Persistence handles keyed the same way, registered by the mount that owns
/// the secret (see [`install_backend`]).
static BACKENDS: LazyLock<RwLock<HashMap<String, Backend>>> =
    // skipcq -- RwLock<HashMap> deliberate: tiny per-secret backend registry written once per mount (entry/or_insert first-wins under one lock); no sharding benefit
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Serializes snapshot refreshes and revokes, so a revoke can never be
/// overwritten by a concurrent refresh that read the store before it.
static STATE_LOCK: LazyLock<AsyncMutex<()>> = LazyLock::new(|| AsyncMutex::new(()));

/// One lock, poison-tolerant: a panic elsewhere must not take revocation down.
fn tables() -> std::sync::RwLockReadGuard<'static, HashMap<String, CachedTable>> {
    TABLES.read().unwrap_or_else(|e| e.into_inner())
}

fn tables_mut() -> std::sync::RwLockWriteGuard<'static, HashMap<String, CachedTable>> {
    TABLES.write().unwrap_or_else(|e| e.into_inner())
}

fn backends() -> std::sync::RwLockReadGuard<'static, HashMap<String, Backend>> {
    BACKENDS.read().unwrap_or_else(|e| e.into_inner())
}

fn backends_mut() -> std::sync::RwLockWriteGuard<'static, HashMap<String, Backend>> {
    BACKENDS.write().unwrap_or_else(|e| e.into_inner())
}

/// Register the store a mount persists revocations to.
///
/// Called once per mount at router build time. First registration for a secret
/// wins: a process serves one mount per signing secret, so a later registration
/// would be the same store.
pub fn install_backend(secret: &str, backend: Backend) {
    install_key(signing_secret(Some(secret)), backend);
}

fn install_key(key: String, backend: Backend) {
    backends_mut().entry(key).or_insert(backend);
}

fn cached(key: &str) -> Option<Arc<RevocationTable>> {
    tables().get(key).map(|entry| entry.table.clone())
}

fn fresh(key: &str) -> Option<Arc<RevocationTable>> {
    let guard = tables();
    guard
        .get(key)
        .filter(|entry| {
            deadline_verdict(entry.loaded_at.elapsed(), SNAPSHOT_TTL, Boundary::Exclusive).is_live()
        })
        .map(|entry| entry.table.clone())
}

/// The current snapshot for a signing secret, loading it from the store when
/// the cached copy is missing or older than `SNAPSHOT_TTL`.
async fn snapshot(secret: Option<&str>) -> Arc<RevocationTable> {
    let key = signing_secret(secret);
    if let Some(table) = fresh(&key) {
        return table;
    }
    let _guard = STATE_LOCK.lock().await;
    if let Some(table) = fresh(&key) {
        return table;
    }
    let previous = cached(&key);
    let backend = backends().get(&key).cloned();
    let table = match backend {
        // No backend registered for this secret: an empty record,
        // but NOT cached — a backend installed a moment later (mount
        // wiring order) must take effect on the next request, not
        // after the snapshot TTL.
        None => return Arc::new(RevocationTable::default()),
        Some(backend) => match backend.load().await {
            Ok(loaded) => Arc::new(loaded),
            Err(e) => {
                // A failed read must not un-revoke anything: keep the last
                // snapshot and retry on the next request (loaded_at stays old).
                tracing::warn!(
                    error = %e,
                    "could not read the token revocation record; keeping the last known snapshot"
                );
                match previous {
                    Some(previous) => return previous,
                    // Cold start with an unreadable store: there is no
                    // last-known snapshot, and an empty record would
                    // silently un-revoke every token — then be cached
                    // as fresh, hiding revocations for the whole TTL
                    // after the store recovers. Fail closed instead
                    // (a cutoff past every iat), uncached, so the
                    // next request retries the read.
                    None => {
                        return Arc::new(RevocationTable {
                            global_cutoff: i64::MAX,
                            ..RevocationTable::default()
                        });
                    }
                }
            }
        },
    };
    tables_mut().insert(
        key,
        CachedTable {
            table: table.clone(),
            loaded_at: Instant::now(),
        },
    );
    table
}

/// Why this token is revoked on this server, or `None` when it is not.
///
/// Called on every authenticated request. A process with no registered backend
/// (unit tests, a mount that never revokes) resolves an empty record.
pub async fn revoked_reason(
    secret: Option<&str>,
    claims: &ApiTokenClaims,
) -> Option<RevocationCause> {
    snapshot(secret).await.reason(claims)
}

/// Apply one mutation: read the STORE (the authority), change it, write it,
/// then publish the result as this process's snapshot.
///
/// The store is re-read rather than trusting the snapshot because a revoke that
/// writes back a stale table would resurrect tokens another process revoked.
async fn mutate<F>(backend: &Backend, secret: &str, apply: F) -> Result<RevocationOutcome, String>
where
    F: FnOnce(&mut RevocationTable, i64) -> RevocationOutcome,
{
    let key = signing_secret(Some(secret));
    let _guard = STATE_LOCK.lock().await;
    install_key(key.clone(), backend.clone());
    let mut table = backend.load().await?;
    let now = chrono::Utc::now().timestamp();
    let outcome = apply(&mut table, now);
    backend.store(&table).await?;
    tables_mut().insert(
        key,
        CachedTable {
            table: Arc::new(table),
            loaded_at: Instant::now(),
        },
    );
    Ok(outcome)
}

/// Revoke every token minted up to now (the signing secret is compromised path).
///
/// # Errors
///
/// Returns the store error when the record could not be read or written. The
/// caller must surface it: a revoke that did not persist is not a revoke.
pub async fn revoke_all(backend: &Backend, secret: &str) -> Result<RevocationOutcome, String> {
    mutate(backend, secret, |table, now| RevocationOutcome {
        scope: "all",
        cutoff: table.revoke_all_at(now),
        terminal_id: None,
        jti: None,
    })
    .await
}

/// Revoke every token minted for one registered terminal.
///
/// # Errors
///
/// Same as [`revoke_all`].
pub async fn revoke_terminal(
    backend: &Backend,
    secret: &str,
    terminal_id: &str,
) -> Result<RevocationOutcome, String> {
    let terminal_id = terminal_id.to_owned();
    mutate(backend, secret, move |table, now| RevocationOutcome {
        scope: "terminal",
        cutoff: table.revoke_terminal_at(&terminal_id, now),
        terminal_id: Some(terminal_id),
        jti: None,
    })
    .await
}

/// Deny exactly one token id.
///
/// `exp` is the token's own expiry when the operator knows it; it is only the
/// pruning horizon, never a grant. When it is unknown the entry is kept for the
/// longest lifetime this server can mint, which is the latest moment the token
/// could still be valid.
///
/// # Errors
///
/// Same as [`revoke_all`].
pub async fn revoke_token(
    backend: &Backend,
    secret: &str,
    jti: &str,
    exp: Option<i64>,
) -> Result<RevocationOutcome, String> {
    let jti = jti.to_owned();
    mutate(backend, secret, move |table, now| {
        // A supplied horizon already in the past cannot be the live
        // token's own exp; honouring it would let the next prune
        // drop the denial and resurrect the token. Treat it as
        // unknown, like a missing exp.
        let exp = exp
            .filter(|exp| *exp > now)
            .unwrap_or(now + crate::auth::MAX_TERMINAL_TOKEN_HOURS * 3600);
        table.deny_at(&jti, exp);
        RevocationOutcome {
            scope: "token",
            cutoff: now,
            terminal_id: None,
            jti: Some(jti),
        }
    })
    .await
}

/// Drop one secret's in-memory snapshot, as a process restart would.
///
/// The store registration is kept, so the next read reloads from the store —
/// that is what proves a revocation survives a restart.
#[cfg(test)]
pub fn forget_cache(secret: &str) {
    tables_mut().remove(&signing_secret(Some(secret)));
}

/// Drop one secret's snapshot AND store registration (test isolation only).
#[cfg(test)]
pub fn forget_all(secret: &str) {
    let key = signing_secret(Some(secret));
    tables_mut().remove(&key);
    backends_mut().remove(&key);
}

#[cfg(test)]
#[path = "revocation_tests.rs"]
mod tests;
