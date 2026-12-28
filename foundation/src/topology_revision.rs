//! Pure topology revision types and normalisation rules (ADR #46).
//!
//! Moved from kasirmu-bridge (`topology/revisions.rs`, which keeps
//! re-exports and an error-converting wrapper at the old path) in the
//! bridge-size extraction: the revision context/summary/lookup/pin/graph
//! shapes and the change-note and listing-limit rules are value types and
//! string/number logic with no database or bridge-context types. The
//! row reads and writes that produce and consume these shapes stay in
//! the bridge beside their SQL.

use serde::Serialize;

use crate::topology_envelope::{TopologyEnvelopeError, validation};

/// Everything a revision row records beyond the graph itself (ADR #46 §2).
///
/// The workspace fields are COUNTS, not contents: Apply already has them in
/// hand at `crates/kasirmu-bridge/src/topology/commands.rs:905-907`, and
/// they let a history row explain itself ("this Apply archived 3
/// workspaces") without duplicating another table's
/// rows or growing without bound.
///
/// They are the REQUEST lengths. That is the same thing as what was applied,
/// because Apply is all-or-nothing: either the workspace transaction commits in
/// full and this row is written, or it is compensated and no row exists at all.
/// There is no state where a row describes a partially applied diff.
pub struct TopologyRevisionContext<'a> {
    /// Author-chosen "what changed and why". Empty string when not supplied —
    /// the field is optional at the UI so that an Apply is never blocked on a
    /// merchant writing a note.
    pub change_note: &'a str,
    /// The session user performing the Apply (`session.user_id`).
    pub published_by: &'a str,
    /// Count of workspace instances this Apply created.
    pub workspace_creations: usize,
    /// Count of workspace instances this Apply updated.
    pub workspace_updates: usize,
    /// Count of workspace instances this Apply archived.
    pub workspace_archives: usize,
    /// Organization scope (SaaS-3 / ADR-66). Defaults to "default" if omitted.
    pub org_id: Option<&'a str>,
    /// Staff member / author identity. Defaults to `published_by` if omitted.
    pub actor: Option<&'a str>,
    /// Identifier of the cryptographic signing key used (ADR-66 D4).
    pub key_id: Option<&'a str>,
    /// Hex-encoded cryptographic signature of the revision envelope (ADR-66 D4).
    pub signature: Option<&'a str>,
    /// Base revision this revision was planned against (ADR-66 optimistic concurrency).
    pub base_revision: Option<i64>,
}

impl<'a> TopologyRevisionContext<'a> {
    /// Create a standard local Apply context.
    pub fn new(
        change_note: &'a str,
        published_by: &'a str,
        workspace_creations: usize,
        workspace_updates: usize,
        workspace_archives: usize,
    ) -> Self {
        Self {
            change_note,
            published_by,
            workspace_creations,
            workspace_updates,
            workspace_archives,
            org_id: None,
            actor: None,
            key_id: None,
            signature: None,
            base_revision: None,
        }
    }

    /// Attach authority and cryptographic signature metadata (ADR-66).
    #[must_use]
    pub fn with_signed_metadata(
        mut self,
        org_id: Option<&'a str>,
        actor: Option<&'a str>,
        key_id: Option<&'a str>,
        signature: Option<&'a str>,
        base_revision: Option<i64>,
    ) -> Self {
        self.org_id = org_id;
        self.actor = actor;
        self.key_id = key_id;
        self.signature = signature;
        self.base_revision = base_revision;
        self
    }
}

/// Longest accepted Apply change note, in characters (ADR #46 §6).
///
/// Counted in `char`s, not bytes: a note is merchant-facing free text and will
/// contain non-ASCII, and a byte limit would let the same sentence pass in
/// English and fail in Thai.
pub const TOPOLOGY_CHANGE_NOTE_MAX_CHARS: usize = 500;

/// Validate and normalise a merchant-supplied change note (ADR #46 §6).
///
/// Returns the trimmed note, or `""` when none was given — the field is
/// optional, and an Apply is never blocked on a merchant writing a comment.
///
/// Over-length is REJECTED rather than truncated. Truncation would silently
/// destroy the reason a deploy happened, which is the entire point of the
/// field, and would do so asymmetrically: the merchant's own note would read
/// differently from the one history kept. Rejecting is cheap here because this
/// runs at the top of the command, before the recovery journal or the store
/// transaction, so a too-long note costs a retry rather than a deploy.
pub fn normalize_topology_change_note(raw: Option<&str>) -> Result<String, TopologyEnvelopeError> {
    let note = raw.unwrap_or("").trim();
    let chars = note.chars().count();
    if chars > TOPOLOGY_CHANGE_NOTE_MAX_CHARS {
        return Err(validation(
            "topology-change-note-too-long",
            None,
            None,
            None,
            format!(
                "change note must be {TOPOLOGY_CHANGE_NOTE_MAX_CHARS} characters or fewer (got {chars})"
            ),
        ));
    }
    Ok(note.to_owned())
}

/// Default and ceiling for a history listing. The ceiling exists because the
/// payload is built from an unbounded merchant-facing parameter; the browser
/// paginates by walking backwards through revision numbers, so it never needs
/// more than a screenful at once.
pub const TOPOLOGY_REVISION_LIST_DEFAULT_LIMIT: u32 = 50;
/// Ceiling for a history listing; see
/// [`TOPOLOGY_REVISION_LIST_DEFAULT_LIMIT`].
pub const TOPOLOGY_REVISION_LIST_MAX_LIMIT: u32 = 200;

/// Clamp a caller-supplied limit into the accepted range.
pub fn normalize_topology_revision_limit(raw: Option<u32>) -> u32 {
    raw.unwrap_or(TOPOLOGY_REVISION_LIST_DEFAULT_LIMIT)
        .clamp(1, TOPOLOGY_REVISION_LIST_MAX_LIMIT)
}

/// One row of revision history, metadata only.
///
/// The envelope is deliberately absent: 200 rows of ~5 KB diagram is a
/// megabyte-scale payload for a panel that renders one line per revision.
/// `restorable` tells the browser whether asking for the graph can succeed.
#[derive(Serialize, specta::Type)]
// camelCase, matching the 93 other tauri DTOs in commands/ — and matching
// `TopologyRevisionGraphResult`, which the browser consumes alongside this
// one. Two shapes in one feature is how drift starts.
#[serde(rename_all = "camelCase")]
pub struct TopologyRevisionSummary {
    /// Envelope revision this row records.
    pub revision: i64,
    /// Merchant-authored "what changed and why"; empty when not given.
    pub change_note: String,
    /// ISO-8601 commit time of the Apply.
    pub published_at: String,
    /// Session user who Applied it.
    pub published_by: String,
    /// Exempt from pruning and deflation (ADR #46 §4).
    pub pinned: bool,
    /// Graph size at Apply time.
    pub node_count: i64,
    /// Graph size at Apply time.
    pub wire_count: i64,
    /// Workspace instances the Apply created.
    pub workspace_creations: i64,
    /// Workspace instances the Apply updated.
    pub workspace_updates: i64,
    /// Workspace instances the Apply archived.
    pub workspace_archives: i64,
    /// Contract axis the revision was authored under (ADR #46 §7).
    pub contract_schema_version: i64,
    /// False once the retention sweep has deflated the snapshot (ADR #46 §4).
    /// The record survives; the graph does not. The browser MUST render
    /// "record only — snapshot pruned" rather than offer a restore it cannot
    /// fulfil, which is the one user-visible consequence of choosing to
    /// deflate instead of delete.
    pub restorable: bool,
    /// Organization scope (ADR-66 / SaaS-3).
    pub org_id: String,
    /// Author / actor identity.
    pub actor: String,
    /// Key ID for cryptographic verification (ADR-66 D4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    /// Cryptographic signature of the revision (ADR-66 D4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// Base revision for optimistic concurrency arbitration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<i64>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for TopologyRevisionSummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TopologyRevisionSummary")
            .field("revision", &self.revision)
            .field("change_note", &self.change_note)
            .field("published_at", &self.published_at)
            .field("published_by", &self.published_by)
            .field("pinned", &self.pinned)
            .field("node_count", &self.node_count)
            .field("wire_count", &self.wire_count)
            .field("workspace_creations", &self.workspace_creations)
            .field("workspace_updates", &self.workspace_updates)
            .field("workspace_archives", &self.workspace_archives)
            .field("contract_schema_version", &self.contract_schema_version)
            .field("restorable", &self.restorable)
            .field("org_id", &self.org_id)
            .field("actor", &self.actor)
            .field("key_id", &self.key_id)
            .field("signature", &"<redacted>")
            .field("base_revision", &self.base_revision)
            .finish()
    }
}

/// The three answers a request for one revision's graph can get.
///
/// `NotFound` and `Deflated` MUST stay distinct. Collapsing them would make a
/// pruned deploy read as "never happened", silently rewriting history at the
/// moment a merchant is trying to reconstruct an incident — the exact thing
/// §4's deflate-instead-of-delete decision exists to prevent.
#[derive(Debug)]
pub enum TopologyRevisionLookup {
    /// No row for this `(branch_id, revision)`.
    NotFound,
    /// Recorded, but the retention sweep dropped the snapshot (ADR #46 §4).
    Deflated {
        /// The note survives deflation — that is the point of keeping the row.
        change_note: String,
        /// ISO-8601 commit time.
        published_at: String,
        /// Session user who Applied it.
        published_by: String,
        /// Organization scope (ADR-66).
        org_id: String,
        /// Author / actor identity.
        actor: String,
        /// Key ID for cryptographic verification.
        key_id: Option<String>,
        /// Cryptographic signature.
        signature: Option<String>,
        /// Base revision.
        base_revision: Option<i64>,
    },
    /// Recorded, with a restorable envelope.
    Restorable {
        /// Merchant-authored "what changed and why".
        change_note: String,
        /// ISO-8601 commit time.
        published_at: String,
        /// Session user who Applied it.
        published_by: String,
        /// Contract axis it was authored under, for §7's "why can't this
        /// validate?" message.
        contract_schema_version: i64,
        /// The stored envelope, byte-identical to what `settings` held.
        envelope: String,
        /// Organization scope (ADR-66).
        org_id: String,
        /// Author / actor identity.
        actor: String,
        /// Key ID for cryptographic verification.
        key_id: Option<String>,
        /// Cryptographic signature.
        signature: Option<String>,
        /// Base revision.
        base_revision: Option<i64>,
    },
}

/// The raw row tuple returned by the single-revision SELECT in
/// the single-revision SELECT in the bridge: the deflated `diagram` envelope (if any) and
/// the nine metadata columns in SELECT order, ending with the base revision.
pub type TopologyRevisionRowTuple = (
    Option<String>,
    String,
    String,
    String,
    i64,
    String,
    String,
    String,
    String,
    Option<i64>,
);

/// How many revisions per branch stay restorable before deflation begins
/// (ADR #46 §4).
///
/// Deliberately a constant in one place rather than a setting. §4's argument is
/// that 20 is an informed guess: a busy branch Applies a few times a month, so
/// this is months of history, and deflation means changing the number later is
/// a sweep, not a migration. Promoting it to a merchant-facing setting before
/// evidence says it needs to be would be the "while we're here" kind of scope
/// Rule 3 excludes.
pub const TOPOLOGY_REVISION_RESTORABLE_KEEP: usize = 20;

/// Outcome of a pin/unpin request (ADR #46 §4).
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TopologyRevisionPinResult {
    /// `"updated"` | `"not-found"`.
    pub status: &'static str,
    /// The revision the request named, echoed for keyed rendering.
    pub revision: i64,
    /// The state the row is now in.
    pub pinned: bool,
    /// False when the snapshot was ALREADY deflated. Pinning preserves the
    /// record; it cannot resurrect a graph the sweep dropped. The UI must not
    /// promise a restore just because the pin succeeded.
    pub restorable: bool,
    /// True when unpinning leaves this row outside the retention budget, so
    /// the next sweep will deflate it. Without this the UI says "unpinned"
    /// and the row silently loses its snapshot minutes later.
    pub pruned_by_next_sweep: bool,
}

/// The graph payload of a revision row, plus the two counts recorded beside it.
///
/// Grouped rather than passed positionally: `envelope`, `node_count` and
/// `wire_count` are three descriptions of ONE graph and are never supplied
/// apart from one another, and eight positional parameters at the call sites
/// is where argument-order mistakes become invisible.
pub struct TopologyRevisionGraph<'a> {
    /// The graph envelope serialised as JSON.
    pub envelope: &'a str,
    /// Number of nodes in `envelope`.
    pub node_count: usize,
    /// Number of wires in `envelope`.
    pub wire_count: usize,
}

#[cfg(test)]
#[path = "topology_revision_tests.rs"]
mod tests;
