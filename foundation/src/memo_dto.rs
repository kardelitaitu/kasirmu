//! Memo IPC wire types: the memo DTOs, create/revise argument sets, the
//! display cadence envelope, and the cloud-served active-memo shapes.
//!
//! Pure wire types only — command bodies stay in `kasirmu_bridge::memo`,
//! which re-exports this surface (the `customers_dto` precedent). The
//! domain types they convert from ([`Memo`], [`ActiveMemo`]) already live
//! in [`crate::memo`], and the cloud shapes moved here from
//! `kasirmu_core::sync_client` (which re-exports them) so the
//! `From<ActiveMemoCloud>` conversion can live with the DTO it builds —
//! the orphan rule leaves no other home that both shells can share.
//! Extracted from the bridge 2026-12-27 under the shell-size ratchet
//! (policy E): wire shapes are foundation material, gated command
//! bodies are bridge material.

use serde::{Deserialize, Serialize};

use crate::memo::{ActiveMemo, Memo, MemoStatus};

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
/// Lives with the DTO in foundation rather than in the shell that performs
/// the cloud read: a shell crate cannot implement a foreign trait for two
/// foreign types, and the wire shape must not fork into one DTO per shell.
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
/// 2× the shared base interval" lives in `crate::memo`, not in TypeScript).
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

// ── Cloud-served shapes ─────────────────────────────────────────────

/// One active memo served by the cloud (`GET /api/v1/memos/active`).
///
/// Wire-mirrors `kasirmu_api::pg::ActiveMemoPg` (snake_case field names —
/// that struct carries no serde rename), so the tablet can map it into
/// its display DTO without a serde rename on either side.
#[derive(Debug, Clone, Deserialize)]
pub struct ActiveMemoCloud {
    /// Memo id.
    pub id: String,
    /// Targeted location ids; empty ⇒ Organization Memo.
    pub location_ids: Vec<String>,
    /// Author's user id.
    pub author_user_id: String,
    /// Author's role snapshot.
    pub author_role: String,
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// Display duration.
    pub duration: String,
    /// Current revision.
    pub revision: i64,
    /// Publish instant, if published.
    pub published_at: Option<String>,
    /// Expiry instant, if published.
    pub expires_at: Option<String>,
    /// Creation timestamp.
    pub created_at: String,
    /// This terminal's delivery state.
    pub delivery_status: String,
}

/// Server-issued poll cadence (base + KDS interval in seconds).
#[derive(Debug, Clone, Deserialize)]
pub struct MemoCadenceCloud {
    /// Base notification interval in seconds.
    pub base_interval_secs: i64,
    /// KDS interval in seconds (2 × base).
    pub kds_interval_secs: i64,
}

/// Response envelope for `GET /api/v1/memos/active`.
#[derive(Debug, Clone, Deserialize)]
pub struct ActiveMemosCloudResponse {
    /// The memos this terminal should display.
    pub memos: Vec<ActiveMemoCloud>,
    /// Server-issued poll cadence.
    pub cadence: MemoCadenceCloud,
}

#[cfg(test)]
#[path = "memo_dto_tests.rs"]
mod tests;
