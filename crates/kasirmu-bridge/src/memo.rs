//! Memo command bodies (Wave F) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/memo.rs`.
//!
//! Memos are a tenant-level resource (Organization Memos span every location;
//! Location Memos target one), stored in the global identity database
//! alongside `locations` and `terminals` — the same database the Legal Entity
//! commands use. The staged tenant sentinel is `default`.
//!
//! Gate order: resolve the session, enforce the permission (`memo:write`
//! for authoring, `memo:stop` for a non-author early stop), re-read the
//! holder on the live roster where no permission gate stands (consumption
//! and the stop author short-circuit — session revalidation is windowed,
//! so a trashed/deactivated holder must refuse directly), then take the
//! global connection lock and read or write.
//!
//! Authorization split, deliberately:
//! - Authoring (`create`, `publish`, `revise`) requires `memo:write`.
//! - Consumption (`list_active`, `acknowledge`) is scoped to the caller's own
//!   terminal via the session and requires no extra permission, only a
//!   live holder.
//! - Early stop (`stop`) is the 2026-09-07 A2 ruling: the AUTHOR of the memo
//!   may always stop it; anyone else must hold `memo:stop`. Either way the
//!   holder must be live.
//!
//! Terminal identity has one rule, not one per leg: sessions carry the DEVICE
//! identity (the hostname) while every recipient row — local or cloud — keys on
//! `terminals.id`, so the read, the ack and the tablet's cloud query all resolve
//! through [`resolve_recipient_terminal_id`](crate::memo::resolve_recipient_terminal_id) rather than each translating the
//! session value themselves.
//!
//! The cloud ack's identity is the same rule applied to the credential:
//! [`resolve_ack_client_credentials`](crate::memo::resolve_ack_client_credentials) pairs the device with its resolved row id
//! as the pairing's `client_id`, so the token the server mints carries a
//! `terminal_id` claim the ack endpoint can key a recipient row on.

use chrono::Utc;
use kasirmu_core::memo::{
    ActiveMemo, Memo, MemoStatus, NOTIFICATION_BASE_INTERVAL_SECS, NewMemo,
    kds_notification_interval_secs,
};
use kasirmu_core::session::SessionContext;
use kasirmu_core::settings::Settings;
use kasirmu_core::sync_client::ActiveMemoCloud;
use kasirmu_core::{CoreError, Store, Terminal, permissions, sync_client};
use serde::{Deserialize, Serialize};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// The staged tenant sentinel every memo command reads and writes against.
pub const DEFAULT_TENANT_ID: &str = "default";

/// JSON representation of a memo returned to the front-end.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoDto {
    /// Stable memo identifier.
    pub id: String,
    /// Organization/Tenant owner.
    pub tenant_id: String,
    /// Locations the memo targets (wire: `locationIds`); empty ⇒ Organization
    /// Memo (organization-wide audience), non-empty ⇒ Location Memo for
    /// exactly those locations.
    pub location_ids: Vec<String>,
    /// Author's user id.
    pub author_user_id: String,
    /// Author's role snapshot at publish time.
    pub author_role: String,
    /// Memo title.
    pub title: String,
    /// Memo body.
    pub body: String,
    /// Lifecycle status (`draft`/`published`/`expired`/`stopped`/`archived`).
    pub status: String,
    /// Display duration (`12h`/`24h`/`3d`/`7d`/`30d`).
    pub duration: String,
    /// Current published revision.
    pub revision: i64,
    /// ISO-8601 publish instant, if published.
    pub published_at: Option<String>,
    /// ISO-8601 expiry instant, if published.
    pub expires_at: Option<String>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

impl From<Memo> for MemoDto {
    fn from(m: Memo) -> Self {
        Self {
            id: m.id,
            tenant_id: m.tenant_id,
            location_ids: m.location_ids,
            author_user_id: m.author_user_id,
            author_role: m.author_role,
            title: m.title,
            body: m.body,
            status: m.status.as_str().to_string(),
            duration: m.duration.as_str().to_string(),
            revision: m.revision,
            published_at: m.published_at,
            expires_at: m.expires_at,
            created_at: m.created_at,
        }
    }
}

/// A memo plus this terminal's delivery state.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ActiveMemoDto {
    /// The memo.
    pub memo: MemoDto,
    /// This terminal's delivery/acknowledgement state.
    pub delivery_status: String,
}

impl From<ActiveMemo> for ActiveMemoDto {
    fn from(a: ActiveMemo) -> Self {
        Self {
            memo: MemoDto::from(a.memo),
            delivery_status: a.delivery_status.as_str().to_string(),
        }
    }
}

/// Map a cloud-served memo into the display DTO. The cloud read is
/// claim-scoped (it echoes no tenant) and its query only returns `published`
/// rows, so those two DTO fields are filled from the read's own invariants —
/// the same values the local-read path derives.
///
/// Lives here rather than in the shell that performs the cloud read because
/// this DTO is defined here: a shell crate cannot implement a foreign trait for
/// two foreign types, and the wire shape must not fork into one DTO per shell.
impl From<ActiveMemoCloud> for ActiveMemoDto {
    fn from(m: ActiveMemoCloud) -> Self {
        Self {
            memo: MemoDto {
                id: m.id,
                tenant_id: DEFAULT_TENANT_ID.to_string(),
                location_ids: m.location_ids,
                author_user_id: m.author_user_id,
                author_role: m.author_role,
                title: m.title,
                body: m.body,
                status: MemoStatus::Published.as_str().to_string(),
                duration: m.duration,
                revision: m.revision,
                published_at: m.published_at,
                expires_at: m.expires_at,
                created_at: m.created_at,
            },
            delivery_status: m.delivery_status,
        }
    }
}

/// Display cadence served with the memo list. The backend is the single
/// source of truth for the notification intervals — the UI schedules its polls
/// from these values and never duplicates the literals (the spec's "coded as
/// 2× the shared base interval" lives in `kasirmu_core::memo`, not in TypeScript).
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoCadenceDto {
    /// Base notification interval in seconds (all non-KDS surfaces).
    pub base_interval_secs: i64,
    /// KDS interval in seconds — derived as 2 × base, never tuned separately.
    pub kds_interval_secs: i64,
}

/// Response envelope for the memo display read: the memos this terminal
/// should display plus the cadence to poll them on.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MemoDisplayDto {
    /// Memos this terminal should display (Location stacked above Organization).
    pub memos: Vec<ActiveMemoDto>,
    /// The server-issued poll cadence.
    pub cadence: MemoCadenceDto,
}

/// Arguments for creating a memo draft.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CreateMemoArgs {
    /// Targeted location ids; empty/omitted ⇒ Organization Memo (the empty
    /// set is the organization-wide audience). One or more ⇒ the memo targets
    /// exactly those locations. Duplicates and whitespace-only entries are
    /// normalized away by the store.
    #[serde(default)]
    pub location_ids: Vec<String>,
    /// Memo title (optional in the display contract — blank renders a
    /// text-only bubble, owner direction 2026-09-08).
    pub title: String,
    /// Memo body (must be non-blank — content is the memo).
    pub body: String,
    /// Display duration; defaults to `24h` when omitted.
    #[serde(default)]
    pub duration: Option<String>,
}

/// Arguments for revising a published memo.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviseMemoArgs {
    /// Corrected title (optional in the display contract; a correction may
    /// blank it).
    pub title: String,
    /// Corrected body (must be non-blank — content is the memo).
    pub body: String,
}

/// Resource-gate memo targeting (argument-trust residual): every named
/// location must sit inside the caller's assignment coverage, and the
/// empty set — the organization-wide audience — requires organization
/// coverage, so a location-scoped author cannot broadcast org-wide by
/// omitting `location_ids`. Normalization mirrors the store's
/// (trim, drop blanks, dedupe) so whitespace cannot smuggle an
/// org-wide memo past the gate as a "location" memo. Legacy users
/// without an assignment row stay unrestricted (the resource gate's
/// documented carve-out).
async fn authorize_memo_targeting(
    ctx: &BridgeCtx<'_>,
    session: &SessionContext,
    location_ids: &[String],
) -> Result<(), BridgeError> {
    use kasirmu_core::db::assignments::ScopeType;
    let mut normalized: Vec<&str> = Vec::new();
    for id in location_ids {
        let id = id.trim();
        if !id.is_empty() && !normalized.contains(&id) {
            normalized.push(id);
        }
    }
    if normalized.is_empty() {
        return ctx
            .require_permission_for_session_resource(
                session,
                permissions::MEMO_WRITE,
                ScopeType::Organization,
                "",
            )
            .await;
    }
    for location_id in normalized {
        ctx.require_permission_for_session_resource(
            session,
            permissions::MEMO_WRITE,
            ScopeType::Location,
            location_id,
        )
        .await?;
    }
    Ok(())
}

/// Create a memo draft as the authenticated author. Requires `memo:write`.
pub async fn create_memo_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: CreateMemoArgs,
) -> Result<MemoDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::MEMO_WRITE)
        .await?;
    authorize_memo_targeting(ctx, &session, &args.location_ids).await?;
    let duration = match args.duration.as_deref() {
        Some(s) => s
            .parse()
            .map_err(|_| BridgeError::Invalid(format!("invalid memo duration '{s}'")))?,
        None => kasirmu_core::memo::DEFAULT_MEMO_DURATION,
    };
    let new = NewMemo {
        tenant_id: DEFAULT_TENANT_ID.into(),
        location_ids: args.location_ids,
        author_user_id: session.user_id,
        author_role: session.role_id,
        title: args.title,
        body: args.body,
        duration,
    };
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(MemoDto::from(store.create_memo_draft(&new)?))
}

/// The terminals the publishing store has registered, each with its location
/// binding — read from the database `register_terminal_scoped` writes them to.
///
/// The store connection is a `std::sync::Mutex`, so this is a synchronous read
/// and no guard is held across an await; the caller locks the global DB after it
/// returns.
///
/// A store database that does not exist means the store has no registered
/// terminals, and the answer is an empty list — deliberately not `open_store`,
/// which would CREATE the file as a side effect of publishing a memo. A store
/// database that exists but cannot be read is an error rather than an empty
/// list: publishing without it would under-deliver silently down to (and
/// possibly past) the zero-recipient refusal.
fn store_registered_terminals(
    ctx: &BridgeCtx<'_>,
    session: &SessionContext,
) -> Result<Vec<(Terminal, Option<String>)>, BridgeError> {
    if !ctx.db_manager.store_db_exists(&session.store_id) {
        return Ok(Vec::new());
    }
    let conn = ctx.db_manager.open_store(&session.store_id)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let mut registered = Vec::new();
    for terminal in store.list_terminals()? {
        let bound_location_id = store.get_terminal_bound_location(&terminal.id)?;
        registered.push((terminal, bound_location_id));
    }
    Ok(registered)
}

/// Publish a draft memo. Requires `memo:write`.
///
/// Terminal registration has two homes and the memo tables can only address one
/// of them: `register_terminal_scoped` writes the terminal into the per-store
/// database, while the MultiTerminal auto-register path (`set_features`) writes
/// it into the global identity DB where the memo tables live and where
/// `memo_recipients.terminal_id` carries an enforced FK to `terminals(id)`. So
/// before publishing, this store's registered terminals are made addressable in
/// the global table — otherwise a device registered through Settings → Terminals
/// fans out to nobody and the publish reports the success of a memo no terminal
/// can receive (see `Store::ensure_terminal_addressable`).
///
pub async fn publish_memo_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    memo_id: &str,
) -> Result<MemoDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::MEMO_WRITE)
        .await?;
    // Authorship + stored-targeting gate: `memo:write` alone must not
    // let a peer publish another author's draft, and a draft targeting
    // locations outside the author's current coverage (created before
    // an assignment narrowing, or seeded past the create gate) must
    // not fan out. A missing memo skips both checks so the store still
    // produces its exact not-found refusal below.
    let existing = {
        let conn = ctx.lock_global().await;
        Store::new(&conn).get_memo(DEFAULT_TENANT_ID, memo_id)?
    };
    if let Some(memo) = existing {
        if memo.author_user_id != session.user_id {
            return Err(BridgeError::PermissionDenied(
                "only the memo author may publish this memo".into(),
            ));
        }
        authorize_memo_targeting(ctx, &session, &memo.location_ids).await?;
    }
    let store_terminals = store_registered_terminals(ctx, &session)?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    let mut mirrored = 0_usize;
    for (terminal, bound_location_id) in &store_terminals {
        if store.ensure_terminal_addressable(
            terminal,
            DEFAULT_TENANT_ID,
            bound_location_id.as_deref(),
        )? {
            mirrored += 1;
        }
    }
    if mirrored > 0 {
        tracing::info!(
            mirrored,
            store_id = %session.store_id,
            "memo publish: made this store's registered terminals addressable"
        );
    }
    Ok(MemoDto::from(
        store.publish_memo(DEFAULT_TENANT_ID, memo_id)?,
    ))
}

/// List the memos the caller's terminal should display, newest tier-stacked,
/// plus the server-issued display cadence. Authenticated-only: the recipient
/// set is already terminal-scoped.
pub async fn list_active_memos_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<MemoDisplayDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    list_active_memos_local(ctx, &session).await
}

/// The `memo_recipients.terminal_id` a session's device delivers as — the ONE
/// device→row translation every memo leg shares.
///
/// Two different values are both called "terminal id" here, and every leg that
/// touches a recipient row has to agree on which one it means: a session
/// carries the DEVICE identity (`WorkspaceContext` persists what `get_device_id`
/// returned — the hostname), while the fan-out, the local read, the local ack,
/// the cloud push and therefore the cloud read all key on `terminals.id` (the
/// row's UUID; see `Store::resolve_terminal_row_id` for the rule itself).
///
/// Lives here, and is called by both halves of the tablet's read (the cloud
/// query and the local fallback) plus the local ack, so the rule cannot fork
/// into "the identity the display asked for" and "the identity the ack wrote
/// to". A tablet that asked the cloud under its device identity asked under a
/// value no recipient row can carry — the reason memos were delivered and
/// still invisible.
///
/// `None` means the device has no terminal row in this tenant, and therefore no
/// recipient rows either: a value that cannot resolve cannot match a foreign
/// key, so callers must not send it anywhere as a terminal id.
pub async fn resolve_recipient_terminal_id(
    ctx: &BridgeCtx<'_>,
    session: &SessionContext,
) -> Result<Option<String>, BridgeError> {
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(store.resolve_terminal_row_id(DEFAULT_TENANT_ID, &session.terminal_id)?)
}

/// The local half of the display read, for a shell that reaches memos by another
/// route first: the tablet's local `memos` table is structurally empty, so it
/// reads the cloud and only falls back to this. Taking an already-resolved
/// session is what lets that fallback reuse the device→row translation instead
/// of copying it.
pub async fn list_active_memos_local(
    ctx: &BridgeCtx<'_>,
    session: &SessionContext,
) -> Result<MemoDisplayDto, BridgeError> {
    ctx.require_holder_live(session).await?;
    let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    // Translate the session's DEVICE identity into the terminal ROW id the
    // recipient table keys on before reading: the fan-out writes one
    // `memo_recipients` row per `terminals.id`, so querying the raw session
    // value would match nothing even for a device that has memos waiting.
    // An unresolved device demonstrably has no recipient rows — serve an empty
    // list (with the cadence, so the banner keeps polling) rather than erroring.
    let memos = match resolve_recipient_terminal_id(ctx, session).await? {
        Some(terminal_id) => {
            let conn = ctx.lock_global().await;
            let store = Store::new(&conn);
            store
                .list_active_for_terminal(DEFAULT_TENANT_ID, &terminal_id, &now)?
                .into_iter()
                .map(ActiveMemoDto::from)
                .collect()
        }
        None => {
            tracing::debug!(
                device = %session.terminal_id,
                "memo read: this device has no terminal row, so it has no memos"
            );
            Vec::new()
        }
    };
    Ok(MemoDisplayDto {
        memos,
        cadence: MemoCadenceDto {
            base_interval_secs: NOTIFICATION_BASE_INTERVAL_SECS,
            kds_interval_secs: kds_notification_interval_secs(),
        },
    })
}

/// Acknowledge a memo on the caller's terminal. Authenticated-only.
pub async fn acknowledge_memo_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    memo_id: &str,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    acknowledge_memo_local(ctx, &session, memo_id).await
}

/// The local half of the ack, the counterpart of [`list_active_memos_local`]
/// for a shell whose durable ack first travels through the cloud.
pub async fn acknowledge_memo_local(
    ctx: &BridgeCtx<'_>,
    session: &SessionContext,
    memo_id: &str,
) -> Result<(), BridgeError> {
    ctx.require_holder_live(session).await?;
    // The same device→row translation the display read performs, or the ack
    // would target a recipient row that cannot exist. An unresolved device has
    // nothing to acknowledge: report the store's own unknown-recipient error
    // instead of succeeding silently, because the caller drops the memo from
    // view optimistically and would never learn the ack never landed.
    let terminal_id = resolve_recipient_terminal_id(ctx, session)
        .await?
        .ok_or_else(|| CoreError::NotFound {
            entity: "memo_recipient",
            id: format!("{memo_id}/{}", session.terminal_id),
        })?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    store.acknowledge_memo(DEFAULT_TENANT_ID, memo_id, &terminal_id, &session.user_id)?;
    Ok(())
}

/// Resolve this device's terminal-scoped cloud credential, pairing it with the
/// sync server on first use (ADR sync-auth-hardening P3, the tablet's leg).
///
/// `POST /api/v1/memos/{id}/ack` keys the caller's recipient row off the
/// token's `terminal_id` CLAIM and refuses a token that has none — so unlike
/// the display read (which asks under the resolved row id in its query) the
/// ack's terminal identity is a property of the CREDENTIAL. An admin-minted
/// paste-a-JWT token carries no claim, which is why the tablet's cloud ack has
/// been falling back to the local write on every such install.
///
/// The claim the server binds on the client-credentials path is the PAIRING's
/// `client_id` (`verify_terminal_credentials` → `create_token_full(..,
/// Some(&terminal.terminal_id), ..)`), so the fix is not a different parameter
/// but a different mint: pair with `client_id` set to the SAME resolved row id
/// the read and the local ack already use, then mint with those credentials.
/// One terminal identity across the whole leg — the push, the read, the local
/// write and now the cloud ack all name the same `terminals.id`.
///
/// Falls back to the stored API key (`Some(None)`) when the device has no
/// terminal row (nothing to ack under any claim — the caller's cloud attempt
/// will 403 and the local write, which resolves the same way, is the answer)
/// or when pairing/minting fails against the configured server (a legacy
/// server without the registration endpoints keeps today's behaviour). The
/// distinction matters only for the log: no path here invents a token.
///
/// The secret is stored in the settings table next to the sync credentials it
/// belongs to (`sync_terminal_id`/`sync_terminal_secret` — the same pair the
/// desktop's `sync_bootstrap` uses for its own leg), plaintext like every
/// other local credential in this threat model.
pub async fn resolve_ack_client_credentials(
    ctx: &BridgeCtx<'_>,
    session: &SessionContext,
    server_url: &str,
) -> Result<Option<(String, String)>, BridgeError> {
    // The resolved row id this device delivers as — read BEFORE the settings,
    // in its own scope, because [`resolve_recipient_terminal_id`] takes the
    // global lock itself (tokio mutexes are not re-entrant, so nothing here
    // may hold that guard across the call) and because no guard may be alive
    // across any await below: the tauri command future must stay `Send`.
    let terminal_row_id = resolve_recipient_terminal_id(ctx, session).await?;

    // Already paired with THIS row id — reuse the stored credentials.
    let stored = {
        let conn = ctx.lock_global().await;
        let store = Store::new(&conn);
        (
            Settings::get_sync_terminal_id(store.conn())?,
            Settings::get_sync_terminal_secret(store.conn())?,
        )
    }; // guard dropped here before the awaits below
    if let (Some(paired_id), Some(secret)) = (&stored.0, &stored.1) {
        // The row id the pairing was made under must still be the row id the
        // session resolves to: a re-registration that produced a new row
        // invalidates the old pairing's claim, so it is dropped and re-paired
        // rather than minting a token bound to a recipient row that no longer
        // answers for this device.
        if Some(paired_id) == terminal_row_id.as_ref() {
            return Ok(Some((paired_id.clone(), secret.clone())));
        }
        tracing::info!(
            paired = %paired_id,
            device = %session.terminal_id,
            "memo ack: stored pairing no longer matches this device's terminal row — re-pairing"
        );
    }

    // Fresh pair: client_id IS the resolved row id, so the minted claim and
    // the read/local identity agree by construction. An unresolved device has
    // no claim to mint for — fall back to the stored API key.
    let Some(terminal_row_id) = terminal_row_id else {
        tracing::debug!(
            device = %session.terminal_id,
            "memo ack: device has no terminal row — no client credentials to pair"
        );
        return Ok(None);
    };

    let registration = sync_client::register_terminal(
        server_url,
        sync_client::admin_key_from_env().as_deref(),
        &terminal_row_id,
        "pos-terminal",
    )
    .await;
    let Some((client_id, client_secret)) = registration_credentials(registration) else {
        return Ok(None);
    };

    let token =
        sync_client::request_token_client_credentials(server_url, &client_id, &client_secret).await;
    if !token.ok {
        tracing::info!(
            status = %token.status,
            "memo ack: client-credentials mint refused — falling back to the stored API key"
        );
        return Ok(None);
    }

    // Persist the pairing ONLY once a token was actually minted with it, so a
    // half-finished pair never looks like a good one on the next run.
    {
        let conn = ctx.lock_global().await;
        let store = Store::new(&conn);
        Settings::set_sync_terminal_id(store.conn(), &client_id)?;
        Settings::set_sync_terminal_secret(store.conn(), &client_secret)?;
    }
    Ok(Some((client_id, client_secret)))
}

/// The pairing a registration answer actually carries, if any. Split
/// from [`resolve_ack_client_credentials`] so the ok-without-
/// credentials refusal is a reachable decision: the sync client only
/// reports `ok` with both fields present today, so that arm could
/// otherwise only fire if the client's contract diverged — and
/// pairing with half a credential would mint a claim no recipient
/// row can answer for.
fn registration_credentials(
    registration: sync_client::TerminalRegistrationResult,
) -> Option<(String, String)> {
    if !registration.ok {
        tracing::info!(
            status = %registration.status,
            "memo ack: terminal registration refused — falling back to the stored API key"
        );
        return None;
    }
    match (registration.terminal_id, registration.device_secret) {
        (Some(client_id), Some(client_secret)) => Some((client_id, client_secret)),
        _ => {
            tracing::warn!("memo ack: registration answered ok without credentials — ignoring it");
            None
        }
    }
}

/// List every memo authored by the session user, newest first — the
/// management read behind the authoring screen. Requires `memo:write`; the
/// store deliberately filters on authorship rather than org-wide authority
/// (a "manage all Memos" view waits for Phase 1 scoped authorization).
pub async fn list_authored_memos_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<MemoDto>, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::MEMO_WRITE)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(store
        .list_memos_authored_by(DEFAULT_TENANT_ID, &session.user_id)?
        .into_iter()
        .map(MemoDto::from)
        .collect())
}

/// Early-stop a published memo (`published → stopped`): it leaves every
/// display surface immediately and `stopped_by` records who ended it.
///
/// Authorization is the 2026-09-07 A2 ruling, enforced here rather than in
/// the store: the memo's AUTHOR may always stop their own (a manager author
/// keeps that right even without the new key); any other actor must hold
/// `memo:stop` (Owner/Admin presets — a peer manager cannot stop another
/// manager's memo, the property the old strict-`>` rank rule pinned). The
/// gate is evaluated against the global identity DB like every other
/// permission check, so a tampered client cannot forge the author match —
/// `author_user_id` comes from the memo row, the actor from the session.
pub async fn stop_memo_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    memo_id: &str,
) -> Result<MemoDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    // Live holder first: the author short-circuit below names no
    // permission, so without this a trashed/deactivated author (or
    // `memo:stop` holder) could stop a memo on first resolve.
    ctx.require_holder_live(&session).await?;
    // Scope-checked read first so the author comparison below runs on the
    // tenant's own row. The lock guard and the `Store` borrow are dropped
    // BEFORE the permission gate, which re-locks the global connection —
    // holding the mutex (a `RefCell`-backed rusqlite connection) across that
    // `.await` would make the command future non-`Send`.
    let is_author = {
        let conn = ctx.lock_global().await;
        let store = Store::new(&conn);
        let memo = store
            .get_memo(DEFAULT_TENANT_ID, memo_id)?
            .ok_or_else(|| BridgeError::Invalid(format!("memo not found: {memo_id}")))?;
        memo.author_user_id == session.user_id
    };
    if !is_author {
        ctx.require_session_permission(&session, permissions::MEMO_STOP)
            .await?;
    }
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(MemoDto::from(store.stop_memo(
        DEFAULT_TENANT_ID,
        memo_id,
        &session.user_id,
    )?))
}

/// Revise a published memo (the spec's "corrections create a new revision"):
/// inserts a NEW immutable `memo_revisions` row and bumps `memos.revision`;
/// prior revisions and the memo's lifetime are never touched. Requires
/// `memo:write` — matching authoring, since a correction is authorship of
/// new content (ruled in scope 2026-09-07; the store's TOCTOU guard rejects
/// a memo the expiry sweep ended mid-transaction). Non-blank validation
/// mirrors the create path.
pub async fn revise_memo_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    memo_id: &str,
    args: ReviseMemoArgs,
) -> Result<MemoDto, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::MEMO_WRITE)
        .await?;
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    Ok(MemoDto::from(store.revise_memo(
        DEFAULT_TENANT_ID,
        memo_id,
        &session.user_id,
        &args.title,
        &args.body,
    )?))
}

#[cfg(test)]
#[path = "memo_tests.rs"]
mod tests;
