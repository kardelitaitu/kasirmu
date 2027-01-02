//! Topology replication client for physical terminals (ADR-66 / docs/plans/_done/done-plan-topology-web-authoring.md Phase 3).
//!
//! Provides the transport abstraction, cryptographic verification, watermark tracking,
//! and atomic application pipeline for synchronizing web-authored topology revisions to physical terminals.
//!
//! # Core Invariants
//! - **I1 (Offline Autonomy):** Replication is strictly network-optional. When cloud transport is
//!   unreachable, the till operates without disruption on its last known good revision.
//! - **I2 (Atomic Apply):** Revision application executes within a single SQLite transaction, updating
//!   the diagram setting, its compiled runtime plan, and the immutable
//!   `topology_revisions` log.
//! - **I3 (Reject, Never Half-Apply):** Invalid, malformed, or untrusted revisions are rejected whole.
//! - **I4 (Monotonic Ordering & Idempotency):** Duplicate or replayed revisions are ignored idempotently;
//!   gaps in the monotonic revision sequence trigger an immediate refusal.
//! - **I5 (Cryptographic Scoping):** Revisions must pass constant-time signature verification against
//!   a trusted `key_id` registry before application. Cross-tenant revisions are denied.
//!
//! Moved from `kasirmu_bridge::topology::replication` (2026-12-28);
//! the bridge keeps a re-export shim at the old path. Callers gate
//! first: nothing here resolves a session or checks a permission.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use kasirmu_core::error::CoreError;
use kasirmu_core::topology::{
    TOPOLOGY_CONTRACT_SCHEMA_VERSION, has_semantic_fields, semantic_branch_profile_id,
    validate_semantic_json,
};

use crate::error::TopologyError;
use crate::persistence::{
    compile_topology_runtime_plan, serialize_json, topology_runtime_setting_key,
    topology_setting_key,
};
use crate::revisions::{
    TopologyRevisionContext, TopologyRevisionGraph, canonical_topology_revision_payload,
    insert_topology_revision_scoped, normalize_topology_change_note, renders_as_blank,
    verify_topology_revision_signature,
};

// ── Replication Error Taxonomy ─────────────────────────────────────────

/// Errors encountered during the topology replication and application cycle.
#[derive(Debug, thiserror::Error)]
pub enum TopologyReplicationError {
    /// Remote cloud transport was unreachable or timed out (offline-first fallback).
    #[error("network unavailable: {0}")]
    NetworkUnavailable(String),

    /// Cloud server rejected authentication or subscription plan.
    #[error("authentication or authorization denied by cloud server")]
    Unauthorized,

    /// Revision signature verification failed against trusted key.
    #[error("signature verification failed for revision {revision} under key {key_id}")]
    InvalidSignature {
        /// Key identifier cited by the revision.
        key_id: String,
        /// Revision sequence number.
        revision: i64,
    },

    /// Key cited in revision envelope is missing from trusted key registry.
    #[error("untrusted or missing key id `{0}`")]
    UntrustedKeyId(String),

    /// Revision signature header or envelope is missing.
    #[error("revision {0} is missing cryptographic signature")]
    MissingSignature(i64),

    /// Revision key_id is missing.
    #[error("revision {0} is missing key_id")]
    MissingKeyId(i64),

    /// Revision diagram snapshot is deflated / pruned and cannot be restored.
    #[error("revision {revision} is deflated and cannot be applied")]
    DeflatedRevision {
        /// Revision sequence number.
        revision: i64,
    },

    /// Desired topology failed semantic validation on the local terminal.
    #[error("invalid topology in revision {revision}: {reason}")]
    InvalidTopology {
        /// Revision sequence number.
        revision: i64,
        /// Semantic validation failure explanation.
        reason: String,
    },

    /// Non-monotonic revision gap encountered (out of order delivery).
    #[error("concurrency gap detected: expected revision {expected}, received {received}")]
    ConcurrencyGap {
        /// Expected next monotonic revision.
        expected: u64,
        /// Received remote revision number.
        received: i64,
    },

    /// Predecessor base revision mismatch against current terminal watermark.
    #[error("concurrency conflict detected: expected base {expected}, received {received:?}")]
    ConcurrencyConflict {
        /// Expected local base revision.
        expected: u64,
        /// Base revision declared by remote.
        received: Option<i64>,
    },

    /// Tenant boundary violation (cross-tenant leak attempt).
    #[error("tenant mismatch: expected `{expected}`, received `{received}`")]
    TenantMismatch {
        /// Expected tenant ID.
        expected: String,
        /// Remote tenant ID in revision.
        received: String,
    },

    /// Organization boundary violation.
    #[error("org mismatch: expected `{expected}`, received `{received}`")]
    OrgMismatch {
        /// Expected organization ID.
        expected: String,
        /// Remote organization ID in revision.
        received: String,
    },

    /// Branch boundary violation.
    #[error("branch mismatch: expected `{expected}`, received `{received}`")]
    BranchMismatch {
        /// Expected branch ID.
        expected: String,
        /// Remote branch ID in revision.
        received: String,
    },

    /// Underlying SQLite storage error.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    /// Core domain validation error.
    #[error("core domain error: {0}")]
    Core(#[from] CoreError),

    /// Topology persistence/revision failure. This arm carried
    /// `BridgeError` before the move to modules-topology; the
    /// `bridge error: ` Display prefix is kept and `TopologyError`
    /// renders arm-for-arm like the `BridgeError` it replaces, so
    /// the rendered text is byte-for-byte unchanged. Boxed: the
    /// unboxed arm pushed this enum over clippy's large-Err threshold.
    #[error("bridge error: {0}")]
    Topology(Box<TopologyError>),
}

impl From<TopologyError> for TopologyReplicationError {
    fn from(e: TopologyError) -> Self {
        Self::Topology(Box::new(e))
    }
}

// ── Replication Models ─────────────────────────────────────────────────

/// Remote revision item fetched from `/api/v1/topology/revisions/pull`.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTopologyRevision {
    /// Revision row ID.
    pub id: String,
    /// Target branch identifier.
    pub branch_id: String,
    /// Monotonically increasing revision sequence number.
    pub revision: i64,
    /// Predecessor base revision for concurrency verification.
    pub base_revision: Option<i64>,
    /// Human-readable explanation of changes.
    pub change_note: String,
    /// Serialized JSON diagram envelope (None if deflated).
    pub diagram: Option<String>,
    /// Workspace creation count.
    pub workspace_creations: i64,
    /// Workspace update count.
    pub workspace_updates: i64,
    /// Workspace archive count.
    pub workspace_archives: i64,
    /// Total node count.
    pub node_count: i64,
    /// Total wire count.
    pub wire_count: i64,
    /// Contract schema version.
    pub contract_schema_version: i64,
    /// Whether revision is pinned against retention sweeps.
    pub pinned: bool,
    /// ISO-8601 publication timestamp.
    pub published_at: String,
    /// Publishing user or service.
    pub published_by: String,
    /// Tenant identifier.
    pub tenant_id: String,
    /// Organization scope.
    pub org_id: String,
    /// Actor identifier.
    pub actor: String,
    /// Cryptographic key identifier.
    pub key_id: Option<String>,
    /// Cryptographic signature.
    pub signature: Option<String>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for RemoteTopologyRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteTopologyRevision")
            .field("id", &self.id)
            .field("branch_id", &self.branch_id)
            .field("revision", &self.revision)
            .field("base_revision", &self.base_revision)
            .field("change_note", &self.change_note)
            .field("diagram", &self.diagram)
            .field("workspace_creations", &self.workspace_creations)
            .field("workspace_updates", &self.workspace_updates)
            .field("workspace_archives", &self.workspace_archives)
            .field("node_count", &self.node_count)
            .field("wire_count", &self.wire_count)
            .field("contract_schema_version", &self.contract_schema_version)
            .field("pinned", &self.pinned)
            .field("published_at", &self.published_at)
            .field("published_by", &self.published_by)
            .field("tenant_id", &self.tenant_id)
            .field("org_id", &self.org_id)
            .field("actor", &self.actor)
            .field("key_id", &self.key_id)
            .field("signature", &"<redacted>")
            .finish()
    }
}

/// Trusted signing key registry for additive key rotation (ADR-66 D4 & T10).
#[derive(Clone, Default)]
pub struct TrustedKeyRegistry {
    keys: HashMap<String, Vec<u8>>,
}

/// Redacted: the registry holds the HMAC secrets that authenticate
/// replicated revisions, so key ids print for rotation diagnosis and
/// key material never does -- in the registry or in any config that
/// embeds it.
impl std::fmt::Debug for TrustedKeyRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        struct RedactedKeys<'a>(&'a [&'a str]);
        impl std::fmt::Debug for RedactedKeys<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let mut map = f.debug_map();
                for key_id in self.0 {
                    map.entry(key_id, &"<redacted>");
                }
                map.finish()
            }
        }
        let mut key_ids: Vec<&str> = self.keys.keys().map(String::as_str).collect();
        key_ids.sort_unstable();
        f.debug_struct("TrustedKeyRegistry")
            .field("keys", &RedactedKeys(&key_ids))
            .finish()
    }
}

impl TrustedKeyRegistry {
    /// Create an empty key registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a trusted key to the registry (builder pattern).
    pub fn with_key(mut self, key_id: impl Into<String>, key: Vec<u8>) -> Self {
        self.keys.insert(key_id.into(), key);
        self
    }

    /// Register a trusted key identifier and its secret material.
    pub fn add_key(&mut self, key_id: impl Into<String>, key: Vec<u8>) {
        self.keys.insert(key_id.into(), key);
    }

    /// Remove a retired key identifier.
    pub fn remove_key(&mut self, key_id: &str) -> Option<Vec<u8>> {
        self.keys.remove(key_id)
    }

    /// Lookup key material by identifier.
    pub fn get(&self, key_id: &str) -> Option<&[u8]> {
        self.keys.get(key_id).map(Vec::as_slice)
    }
}

/// Terminal replication configuration.
#[derive(Debug, Clone)]
pub struct TopologyReplicationConfig {
    /// Expected tenant identifier for multi-tenant containment (I5).
    pub tenant_id: String,
    /// Expected organization scope.
    pub org_id: String,
    /// Target branch profile identifier.
    pub branch_id: String,
    /// Trusted key registry for signature verification (D4).
    pub trusted_keys: TrustedKeyRegistry,
}

impl TopologyReplicationConfig {
    /// Create a new replication configuration for a specific tenant branch.
    pub fn new(
        tenant_id: impl Into<String>,
        org_id: impl Into<String>,
        branch_id: impl Into<String>,
        trusted_keys: TrustedKeyRegistry,
    ) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            org_id: org_id.into(),
            branch_id: branch_id.into(),
            trusted_keys,
        }
    }
}

/// Outcome of processing an individual remote revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionApplyOutcome {
    /// Revision was verified and applied atomically to local SQLite.
    Applied {
        /// Applied revision number.
        revision: u64,
    },
    /// Revision was an already-applied duplicate or stale revision (idempotent no-op).
    SkippedDuplicate {
        /// Skipped revision number.
        revision: u64,
    },
}

/// Comprehensive report produced at the end of a replication cycle.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopologyReplicationReport {
    /// Branch identifier.
    pub branch_id: String,
    /// Local watermark before replication began.
    pub initial_watermark: u64,
    /// Local watermark after replication completed.
    pub final_watermark: u64,
    /// Number of revisions received from remote.
    pub pulled_count: usize,
    /// Number of new revisions verified and applied.
    pub applied_count: usize,
    /// Number of duplicate/stale revisions skipped.
    pub skipped_count: usize,
}

// ── Transport Abstraction ──────────────────────────────────────────────

/// Trait abstracting transport communication with the remote topology API.
pub trait TopologyReplicationTransport: Send + Sync {
    /// Fetch revisions strictly greater than `since_revision` for `branch_id`.
    fn fetch_revisions(
        &self,
        branch_id: &str,
        since_revision: u64,
    ) -> impl std::future::Future<
        Output = Result<Vec<RemoteTopologyRevision>, TopologyReplicationError>,
    > + Send;
}

// ── Watermark & Queries ────────────────────────────────────────────────

/// Read the current highest applied revision number for a branch on the local terminal.
pub fn get_local_topology_watermark(
    conn: &Connection,
    branch_id: &str,
) -> Result<u64, rusqlite::Error> {
    let rev: Option<i64> = conn
        .query_row(
            // Exact branch identity, not the column's declared
            // collation (see `load_topology_revision_row`): a loosened
            // match would let another branch's revisions raise this
            // branch's watermark and wedge its replication.
            "SELECT revision FROM topology_revisions
             WHERE branch_id = ?1 COLLATE BINARY
             ORDER BY revision DESC LIMIT 1",
            params![branch_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(rev.unwrap_or(0).max(0) as u64)
}

// ── Verification Pipeline ──────────────────────────────────────────────

/// Tenant/org/branch containment (I5): a revision outside this
/// terminal's boundary is refused whole. Checked before the
/// duplicate shortcut in `apply_single_replicated_revision` as well
/// as here, so a stale cross-boundary replay is never reported as a
/// successful idempotent skip.
fn check_revision_containment(
    item: &RemoteTopologyRevision,
    config: &TopologyReplicationConfig,
) -> Result<(), TopologyReplicationError> {
    // 1. Tenant containment check (I5 & T1)
    if item.tenant_id != config.tenant_id {
        return Err(TopologyReplicationError::TenantMismatch {
            expected: config.tenant_id.clone(),
            received: item.tenant_id.clone(),
        });
    }

    // 2. Organization containment check: the config names the expected
    // org scope, so a same-tenant revision signed for another org is
    // still outside this terminal's boundary.
    if item.org_id != config.org_id {
        return Err(TopologyReplicationError::OrgMismatch {
            expected: config.org_id.clone(),
            received: item.org_id.clone(),
        });
    }

    // 3. Branch containment check (D6 & T9)
    if item.branch_id != config.branch_id {
        return Err(TopologyReplicationError::BranchMismatch {
            expected: config.branch_id.clone(),
            received: item.branch_id.clone(),
        });
    }

    // 4. Canonical-payload delimiter check (I5): the signed payload
    // is colon-joined with no escaping or length prefix
    // (`tenant:org:branch:revision:base:diagram-hash`, mirrored on
    // the api signing side), so a scope field carrying ':' makes
    // the attribution ambiguous -- tenant `a:b`/org `c` and tenant
    // `a`/org `b:c` share one canonical payload, and a signature
    // minted for the first scope verifies for the second. The
    // publish door takes org/branch from the request body with no
    // delimiter validation, so containment equality alone cannot
    // distinguish the scopes. Until the canonical format is
    // versioned on both signing sides, refuse whole any
    // delimiter-bearing scope field (fail closed); colon-free
    // scopes keep verifying against existing signatures unchanged.
    // The reason names the field, never the value.
    for (field, value) in [
        ("tenant_id", &item.tenant_id),
        ("org_id", &item.org_id),
        ("branch_id", &item.branch_id),
    ] {
        if value.contains(':') {
            return Err(TopologyReplicationError::InvalidTopology {
                revision: item.revision,
                reason: format!(
                    "signed scope field `{field}` contains the canonical payload delimiter"
                ),
            });
        }
    }

    Ok(())
}

/// Revision-number floor (I3/I4): revisions are minted from 1, so 0
/// is the "nothing applied" watermark sentinel and a negative
/// number is one no producer mints. Without this gate revision 0
/// fell into the duplicate shortcut on a fresh terminal
/// (0 <= watermark 0) and reported `SkippedDuplicate` success with
/// no signature check, a validly signed revision-0 envelope passed
/// verification whole, and a negative revision refused only as a
/// misleading `ConcurrencyGap` via the `as u64` wrap. Refuse whole
/// before idempotence at both doors; a revision below 1 was never
/// legitimately applied, so no idempotent replay is lost.
fn check_revision_at_least_one(
    item: &RemoteTopologyRevision,
) -> Result<(), TopologyReplicationError> {
    if item.revision < 1 {
        return Err(TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: "revision must be at least 1".to_string(),
        });
    }
    Ok(())
}

/// Present-but-inexact `key_id` refusal (I5): the empty spelling
/// is the absent sentinel, and its twins -- whitespace-only or
/// invisible-only (names nothing), padded (a spelling no producer
/// mints, the same canonical form the unsigned-attribution gate
/// demands of `actor`/`published_by`), or control-bearing
/// (garbled) -- are not identities either. A registry holding the
/// secret under that exact spelling (a config value one loader
/// trimmed and another did not) must not authenticate it or store
/// it as the revision provenance; and on a deflated duplicate the
/// divergence proof compares `key_id` exactly, so a divergent
/// replay citing the padded twin of the stored key would skip as
/// idempotent. Refuse whole as `MissingKeyId` (the value is
/// attacker-controlled and never echoed) at verify, and in apply
/// before the duplicate shortcut. Absent (`None`) keeps its
/// existing meaning: refused at verify, an idempotent skip on a
/// duplicate that changes no state.
fn check_key_id_exact_if_present(
    item: &RemoteTopologyRevision,
) -> Result<(), TopologyReplicationError> {
    if let Some(key_id) = item.key_id.as_deref()
        && (foundation::identity::validate_identity_exact("key_id", key_id).is_err()
            || foundation::identity::is_blank_identity(key_id))
    {
        return Err(TopologyReplicationError::MissingKeyId(item.revision));
    }
    Ok(())
}

/// Unsigned-but-persisted field validation (I3): the canonical
/// payload signs tenant/org/branch/revision/base/diagram only, yet
/// the apply door stores `actor`, `published_by`, `change_note`,
/// and the workspace counts verbatim into the immutable history.
/// A duplicate is protected by the stored-row divergence check,
/// but first apply has nothing to compare against, so a mutated
/// transport copy (signature still valid) could poison the row --
/// negative counts, a change note over the publish door limit,
/// blank or padded attribution -- and the legitimate replay would
/// then refuse as divergent forever. Refuse whole any unsigned
/// value the producer could never have minted: counts are `usize`
/// at the producer, the change note is stored in the publish
/// door canonical (trimmed, length-capped) form, and attribution
/// identities name somebody visible: non-blank (invisible-only
/// included), unpadded, and control-free. Reasons name the field,
/// never the attacker-controlled value.
fn check_unsigned_attribution_fields(
    item: &RemoteTopologyRevision,
) -> Result<(), TopologyReplicationError> {
    let refuse = |field: &str| TopologyReplicationError::InvalidTopology {
        revision: item.revision,
        reason: format!("unsigned field `{field}` is not in producer-canonical form"),
    };
    if item.workspace_creations < 0 {
        return Err(refuse("workspace_creations"));
    }
    if item.workspace_updates < 0 {
        return Err(refuse("workspace_updates"));
    }
    if item.workspace_archives < 0 {
        return Err(refuse("workspace_archives"));
    }
    match normalize_topology_change_note(Some(&item.change_note)) {
        Ok(canonical) if canonical == item.change_note => {}
        _ => return Err(refuse("change_note")),
    }
    for (field, value) in [("actor", &item.actor), ("published_by", &item.published_by)] {
        // Invisible-only attribution names nobody, however
        // non-empty its spelling: format characters are neither
        // whitespace nor `char::is_control`, so they survive the
        // empty/trim/control checks, render as blank provenance
        // in the immutable history, and stored on first apply
        // make the legitimate replay refuse as divergent forever.
        // The change note above is judged by the same predicate
        // through its canonical form: the publish door stores an
        // invisible-only note as "", so that spelling arriving
        // here is non-canonical and refuses the same way.
        if renders_as_blank(value)
            || value.trim() != value.as_str()
            || value.chars().any(char::is_control)
        {
            return Err(refuse(field));
        }
    }
    Ok(())
}

/// Verify cryptographic signature, tenant containment, and semantic graph invariants.
pub fn verify_remote_topology_revision<'a>(
    item: &'a RemoteTopologyRevision,
    config: &TopologyReplicationConfig,
) -> Result<(&'a str, Vec<Value>, Vec<Value>), TopologyReplicationError> {
    check_revision_containment(item, config)?;
    check_revision_at_least_one(item)?;

    // 3b. Unsigned-but-persisted fields must be producer-canonical
    // before anything is stored (see the helper): first apply has
    // no stored row for the divergence check to compare against.
    check_unsigned_attribution_fields(item)?;

    // 3c. Contract-axis gate: `contract_schema_version` is unsigned
    // outer metadata (the canonical payload signs
    // tenant/org/branch/revision/base/diagram only), so a mutated
    // transport copy -- or a cloud producer ahead of this terminal --
    // keeps a valid signature. A version above the contract this
    // terminal implements may carry semantics the validator below
    // never promised to check, and a non-positive version is one no
    // producer mints; either would apply whole and then be stamped
    // with the local contract version, falsifying the history.
    // Older in-range versions still apply: a terminal upgraded ahead
    // of the cloud must be able to catch up on rows minted before
    // the upgrade, and the semantic gate below still judges the
    // diagram itself.
    let current_contract = TOPOLOGY_CONTRACT_SCHEMA_VERSION as i64;
    if !(1..=current_contract).contains(&item.contract_schema_version) {
        return Err(TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: format!(
                "contract_schema_version {} is outside the supported range 1..={current_contract}",
                item.contract_schema_version
            ),
        });
    }

    // 4. Diagram presence (deflated revisions cannot be applied)
    let diagram = item
        .diagram
        .as_deref()
        .ok_or(TopologyReplicationError::DeflatedRevision {
            revision: item.revision,
        })?;

    // 5. Key trust check (ADR-66 D4 & T10)
    // An empty key_id is the absent sentinel, not an identity:
    // every revision-row reader maps a stored "" to None, so a
    // revision applied under Some("") would persist with no
    // recorded provenance and lose the deflated-row divergence
    // proof that needs a non-empty stored key_id. A registry
    // holding a secret under "" (an unset key-id config value
    // loaded beside a real secret) must not authenticate it --
    // the identity twin of the empty-material refusal below.
    check_key_id_exact_if_present(item)?;
    let key_id = item
        .key_id
        .as_deref()
        .ok_or(TopologyReplicationError::MissingKeyId(item.revision))?;
    // Empty key material is not a key: HMAC accepts b"" and anyone
    // can sign with it, so a registry entry holding empty bytes
    // (an unset secret loaded as empty, a rotation overwriting a
    // good key with nothing) must fail closed as untrusted rather
    // than authenticate forged revisions.
    let trusted_key = config
        .trusted_keys
        .get(key_id)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| TopologyReplicationError::UntrustedKeyId(key_id.to_string()))?;

    // 6. Signature verification (ADR-66 D4 & T4)
    let signature = item
        .signature
        .as_deref()
        .ok_or(TopologyReplicationError::MissingSignature(item.revision))?;
    // Producer-canonical spelling only: the signing side mints
    // `hex::encode` output (lowercase), and the apply door stores
    // the signature verbatim into the immutable history.
    // `hex::decode` also accepts the uppercase spelling of the
    // same HMAC bytes, so without this gate a mutated transport
    // copy verifies whole and poisons the row with a spelling no
    // producer mints -- which the deflated-row divergence proof
    // then reads as different content from the legitimate replay.
    // Refuse whole as the invalid signature it is, leaving the
    // watermark unmoved for the legitimate revision.
    if signature.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err(TopologyReplicationError::InvalidSignature {
            key_id: key_id.to_string(),
            revision: item.revision,
        });
    }
    let canonical = canonical_topology_revision_payload(
        &item.tenant_id,
        &item.org_id,
        &item.branch_id,
        item.revision,
        item.base_revision,
        diagram,
    );
    if !verify_topology_revision_signature(trusted_key, &canonical, signature) {
        return Err(TopologyReplicationError::InvalidSignature {
            key_id: key_id.to_string(),
            revision: item.revision,
        });
    }

    // 7. Semantic deserialization & invariant validation (I3 & T4)
    let parsed: Value =
        serde_json::from_str(diagram).map_err(|e| TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: format!("malformed envelope JSON: {e}"),
        })?;

    // Envelope shape gate, shared with every other envelope reader:
    // a non-object payload, missing/non-array nodes or wires, or an
    // unsupported schema_version refuses whole (I3). Defaulting a
    // malformed shape to empty nodes/wires would apply it as an
    // empty topology, overwrite the live diagram, and advance the
    // watermark past the correct revision at the same number.
    let (nodes, wires) = crate::semantics::validate_topology_envelope(&parsed).map_err(|e| {
        TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: e.to_string(),
        }
    })?;
    let nodes: Vec<Value> = nodes.to_vec();
    let wires: Vec<Value> = wires.to_vec();

    // Load-shape gate (I3): the editor load door keys every node
    // and wire by `id` and refuses a stored diagram whose elements
    // carry none, while the semantic gate below only judges ids
    // that are present -- an id-less or non-object extra element
    // is invisible to it. Applying such a signed diagram whole
    // would overwrite the live diagram with one the editor can no
    // longer load and advance the watermark past the corrected
    // revision at the same number. Refuse whole here, where the
    // refusal still leaves the watermark unmoved; every diagram
    // the editor itself can load carries these ids by
    // construction, so no legitimate publish is wedged.
    crate::semantics::validate_load_shape(&nodes, &wires).map_err(|e| {
        TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: e.to_string(),
        }
    })?;

    // Wire-id uniqueness (I3), the structural twin of the local
    // Apply/save doors: `validate_diagram_payloads` refuses a
    // duplicate wire id, and the semantic gate below checks
    // duplicate node ids but never wire ids. The editor keys
    // wires by `id`, so two wires sharing one id shadow each
    // other on load and the next local save silently drops a
    // route, while the runtime plan carries both routes under
    // one `wire_id`. Applying such a signed diagram whole would
    // also advance the watermark past the corrected revision at
    // the same number. The load-shape gate above guarantees
    // every wire carries a non-empty string id, so this is a
    // plain uniqueness check; no legitimate producer mints
    // duplicates, since Apply and save both refuse them.
    let mut wire_ids = std::collections::HashSet::new();
    for wire in &wires {
        let wire_id = wire.get("id").and_then(Value::as_str).unwrap_or_default();
        if !wire_ids.insert(wire_id) {
            return Err(TopologyReplicationError::InvalidTopology {
                revision: item.revision,
                reason: format!("duplicate wire id: {wire_id}"),
            });
        }
    }

    // Inner/outer revision equality (I3/I4): the envelope carries its
    // own `revision` and the live setting is stored byte-for-byte, so
    // `current_topology_revision` reads the inner number while the
    // replication watermark reads the revision row (the outer
    // number). A signed pair that disagrees desyncs the two — inner
    // ahead makes the next local save mint a far-future revision and
    // every intervening remote revision duplicate-skips forever;
    // inner behind re-mints an existing row number. The signature
    // covers the diagram hash and the outer revision separately, so
    // it cannot catch a producer that signed a mismatched pair; only
    // this comparison can. A missing/non-integer inner revision
    // reads as no revision at all and refuses the same way.
    let inner_revision = parsed.get("revision").and_then(Value::as_u64);
    if u64::try_from(item.revision).ok() != inner_revision || inner_revision.is_none() {
        return Err(TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: format!(
                "envelope revision {inner_revision:?} does not match outer revision {}",
                item.revision
            ),
        });
    }

    // Semantic-contract gate (I3), the replication twin of the
    // local Apply door's `semantic-contract-required` refusal in
    // `validate_apply_gate`: `validate_semantic_json` deliberately
    // returns Ok for a legacy geometric graph (readable during
    // migration), and the branch-profile check below skips when no
    // profile resolves, so a validly signed empty or legacy
    // envelope would apply whole here -- overwriting the live
    // diagram and its runtime plan with a graph that routes
    // nothing, bound to no branch profile, and advancing the
    // watermark past the corrected revision at the same number.
    // No legitimate producer mints a non-semantic revision: local
    // Apply refuses one and web authoring is semantic by
    // construction. Refuse whole, watermark unmoved.
    if !has_semantic_fields(&nodes, &wires) {
        return Err(TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: "semantic-contract-required: replicated topology requires                      canonical semantic node and wire fields"
                .to_string(),
        });
    }

    if let Err(e) = validate_semantic_json(&nodes, &wires) {
        return Err(TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: e.to_string(),
        });
    }

    if let Some(branch_profile_id) = semantic_branch_profile_id(&nodes, &wires)
        && branch_profile_id != config.branch_id
    {
        return Err(TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: format!(
                "semantic branch profile `{branch_profile_id}` does not match target branch `{}`",
                config.branch_id
            ),
        });
    }

    Ok((diagram, nodes, wires))
}

// ── Atomic Application ─────────────────────────────────────────────────

/// Same-revision content check behind the duplicate shortcut (I4):
/// idempotence covers a replay of the SAME revision, never silence
/// for a divergent one. Two signed envelopes can carry one revision
/// number with different diagrams (split-brain publish, a restored
/// cloud backup re-minting the number, a producer bug); reporting
/// the second as `SkippedDuplicate` keeps the stale topology on
/// this terminal forever with a success report and no error
/// anywhere. Refuse whole when divergence is provable from the
/// stored row:
///
/// - stored and incoming diagrams both present and semantically
///   different (parsed comparison, so a re-serialised replay of
///   the same content still skips);
/// - the signed `base_revision` differs (`None` and `Some(0)` are
///   the same predecessor, matching the apply door);
/// - the stored diagram is deflated but the stored signature
///   under the same `key_id` differs from the incoming one: HMAC
///   is deterministic, so with tenant/org/branch/revision/base
///   already equal a different signature can only mean a
///   different diagram hash. A different `key_id` proves nothing
///   (key rotation re-signs identical content), so it skips;
/// - the persisted-but-unsigned attribution metadata differs:
///   the canonical payload covers tenant/org/branch/revision/
///   base/diagram-hash only, yet the apply door stores `actor`,
///   `published_by`, `change_note`, and the workspace counts
///   verbatim into the immutable history. A replay carrying
///   different values keeps a valid signature, so without this
///   comparison a split-brain publish (or a mutated transport
///   copy) at an applied number is silently reported as an
///   idempotent duplicate. This is divergence detection against
///   the stored row, not authentication: first-apply attribution
///   stays unsigned until the canonical payload grows to cover
///   it on both the signing and verifying sides. Fields the
///   terminal recomputes or ignores on apply (`id`,
///   `published_at`, node/wire counts, contract version) are
///   not compared -- a legitimate replay differs there by
///   construction. `pinned` is honoured on apply but likewise
///   not compared: a pin set on the server after this terminal
///   applied the revision makes a replay differ legitimately.
///
/// No stored row or an absent incoming diagram prove nothing
/// and keep the idempotent skip: the shortcut changes no state
/// either way.
fn check_duplicate_revision_content(
    conn: &Connection,
    item: &RemoteTopologyRevision,
) -> Result<(), TopologyReplicationError> {
    let Some(stored) = load_stored_duplicate_row(conn, item)? else {
        return Ok(());
    };
    check_duplicate_base_revision(&stored, item)?;
    check_duplicate_attribution(&stored, item)?;
    check_duplicate_diagram(&stored, item)
}

/// The applied row a duplicate replay is compared against: exactly
/// the fields the apply door persisted for this revision.
struct StoredDuplicateRow {
    diagram: Option<String>,
    base_revision: Option<i64>,
    key_id: Option<String>,
    signature: Option<String>,
    actor: String,
    published_by: String,
    change_note: String,
    workspace_creations: i64,
    workspace_updates: i64,
    workspace_archives: i64,
}

/// Load the applied row for the incoming (branch, revision)
/// identity, refusing an ambiguous one. Exact branch identity
/// (COLLATE BINARY, see `load_topology_revision_row`), and at most
/// two rows read: a duplicate (branch, revision) identity —
/// possible only without the UNIQUE constraint — must refuse
/// rather than let the first row vouch for a divergent second row
/// as a duplicate skip.
fn load_stored_duplicate_row(
    conn: &Connection,
    item: &RemoteTopologyRevision,
) -> Result<Option<StoredDuplicateRow>, TopologyReplicationError> {
    let mut stmt = conn.prepare(
        "SELECT diagram, base_revision, key_id, signature,
                actor, published_by, change_note,
                workspace_creations, workspace_updates, workspace_archives
         FROM topology_revisions
         WHERE branch_id = ?1 COLLATE BINARY AND revision = ?2
         LIMIT 2",
    )?;
    let mut rows = stmt.query_map(params![item.branch_id, item.revision], |row| {
        Ok(StoredDuplicateRow {
            diagram: row.get(0)?,
            base_revision: row.get(1)?,
            key_id: row.get(2)?,
            signature: row.get(3)?,
            actor: row.get(4)?,
            published_by: row.get(5)?,
            change_note: row.get(6)?,
            workspace_creations: row.get(7)?,
            workspace_updates: row.get(8)?,
            workspace_archives: row.get(9)?,
        })
    })?;
    let stored = rows.next().transpose()?;
    if rows.next().transpose()?.is_some() {
        return Err(TopologyReplicationError::InvalidTopology {
            revision: item.revision,
            reason: format!(
                "revision {} matches more than one applied row; identity is ambiguous",
                item.revision
            ),
        });
    }
    Ok(stored)
}

/// The divergent-duplicate refusal, naming the revision and the
/// diverging aspect but never any compared values.
fn duplicate_content_conflict(
    item: &RemoteTopologyRevision,
    reason: &str,
) -> TopologyReplicationError {
    TopologyReplicationError::InvalidTopology {
        revision: item.revision,
        reason: format!(
            "revision {} already applied with different content: {reason}",
            item.revision
        ),
    }
}

/// The signed predecessor must match the applied row's, with
/// `None` and `Some(0)` the same predecessor (see the caller).
fn check_duplicate_base_revision(
    stored: &StoredDuplicateRow,
    item: &RemoteTopologyRevision,
) -> Result<(), TopologyReplicationError> {
    if stored.base_revision.unwrap_or(0) != item.base_revision.unwrap_or(0) {
        return Err(duplicate_content_conflict(
            item,
            "base_revision differs from the applied row",
        ));
    }
    Ok(())
}

/// Persisted-but-unsigned attribution (see the caller): compare
/// exactly the fields the apply door stores verbatim. The reason
/// names no values -- attribution strings are attacker-controlled
/// on this path and do not belong in an error that may be logged
/// or surfaced.
fn check_duplicate_attribution(
    stored: &StoredDuplicateRow,
    item: &RemoteTopologyRevision,
) -> Result<(), TopologyReplicationError> {
    if duplicate_attribution_diverges(stored, item) {
        return Err(duplicate_content_conflict(
            item,
            "unsigned attribution metadata differs from the applied row",
        ));
    }
    Ok(())
}

/// Whether any persisted-but-unsigned attribution field differs.
/// A stored empty `actor` is the pre-metadata-column absent
/// sentinel (the readers' `non_empty` convention), not a recorded
/// attribution: it proves no divergence.
fn duplicate_attribution_diverges(
    stored: &StoredDuplicateRow,
    item: &RemoteTopologyRevision,
) -> bool {
    (!stored.actor.is_empty() && stored.actor != item.actor)
        || stored.published_by != item.published_by
        || stored.change_note != item.change_note
        || stored.workspace_creations != item.workspace_creations
        || stored.workspace_updates != item.workspace_updates
        || stored.workspace_archives != item.workspace_archives
}

/// The diagram proof: both diagrams present and semantically
/// different refuses; a deflated stored diagram falls back to the
/// deterministic-signature proof. Any other combination proves
/// nothing and keeps the idempotent skip.
fn check_duplicate_diagram(
    stored: &StoredDuplicateRow,
    item: &RemoteTopologyRevision,
) -> Result<(), TopologyReplicationError> {
    match (&stored.diagram, &item.diagram) {
        (Some(stored_diagram), Some(incoming))
            if diagram_content_diverges(stored_diagram, incoming) =>
        {
            Err(duplicate_content_conflict(
                item,
                "diagram differs from the applied row",
            ))
        }
        (None, Some(_)) if deflated_signature_diverges(stored, item) => {
            Err(duplicate_content_conflict(
                item,
                "signature differs from the applied (deflated) row under the same key",
            ))
        }
        _ => Ok(()),
    }
}

/// Semantic diagram divergence: parsed comparison, so a
/// re-serialised replay of the same content still skips; an
/// unparseable side cannot prove sameness and diverges.
fn diagram_content_diverges(stored: &str, incoming: &str) -> bool {
    if stored == incoming {
        return false;
    }
    match (
        serde_json::from_str::<Value>(stored),
        serde_json::from_str::<Value>(incoming),
    ) {
        (Ok(a), Ok(b)) => a != b,
        _ => true,
    }
}

/// Deflated-row divergence proof: the deterministic signature,
/// only when every other canonical field is known equal (raw base
/// included) and the key is the same. A different `key_id` proves
/// nothing (key rotation re-signs identical content).
fn deflated_signature_diverges(stored: &StoredDuplicateRow, item: &RemoteTopologyRevision) -> bool {
    let same_key = matches!(
        (&stored.key_id, &item.key_id),
        (Some(a), Some(b)) if !a.is_empty() && a == b
    );
    if same_key
        && stored.base_revision == item.base_revision
        && let (Some(stored_sig), Some(incoming_sig)) = (&stored.signature, &item.signature)
        && !stored_sig.is_empty()
        // Hex case is spelling, not content: a row stored with
        // the uppercase spelling before the verify gate refused
        // it carries the same HMAC bytes as the legitimate
        // lowercase replay, and must not false-conflict against
        // it once deflated.
        && !stored_sig.eq_ignore_ascii_case(incoming_sig)
    {
        return true;
    }
    false
}

/// Monotonic next-revision gate (I4 & T5): past the duplicate
/// shortcut, only the immediate successor of the watermark may
/// apply, and only on the base that watermark implies -- a gap
/// refuses as a gap, a wrong predecessor as a conflict. The
/// genesis watermark accepts an explicit base of 0 alongside no
/// predecessor.
fn check_next_revision_order(
    item: &RemoteTopologyRevision,
    incoming_rev: u64,
    local_watermark: u64,
) -> Result<(), TopologyReplicationError> {
    if incoming_rev != local_watermark + 1 {
        return Err(TopologyReplicationError::ConcurrencyGap {
            expected: local_watermark + 1,
            received: item.revision,
        });
    }

    let expected_base = if local_watermark == 0 {
        None
    } else {
        Some(local_watermark as i64)
    };
    if item.base_revision != expected_base
        && !(local_watermark == 0 && item.base_revision == Some(0))
    {
        return Err(TopologyReplicationError::ConcurrencyConflict {
            expected: local_watermark,
            received: item.base_revision,
        });
    }
    Ok(())
}

/// Honour a server-set pin inside the caller's transaction, on
/// both the duplicate-replay and first-apply paths: set, never
/// clear, so an unpinned replay cannot drop a pin stored
/// locally or remotely. Exact branch identity (`COLLATE BINARY`,
/// see `load_topology_revision_row`): under a loosened column
/// collation the update would also pin a case-variant branch's
/// row at the same revision.
fn honour_remote_pin(
    conn: &Connection,
    item: &RemoteTopologyRevision,
    revision: i64,
) -> Result<(), TopologyReplicationError> {
    if item.pinned {
        conn.execute(
            "UPDATE topology_revisions SET pinned = 1
             WHERE branch_id = ?1 COLLATE BINARY AND revision = ?2",
            params![item.branch_id, revision],
        )?;
    }
    Ok(())
}

/// Apply a single verified remote revision within an atomic SQLite transaction (I2 & T3).
pub fn apply_single_replicated_revision(
    conn: &mut Connection,
    item: &RemoteTopologyRevision,
    config: &TopologyReplicationConfig,
) -> Result<RevisionApplyOutcome, TopologyReplicationError> {
    // 0. Containment before idempotence: a stale revision from
    // outside the tenant/org/branch boundary is refused, never
    // skipped as a duplicate (I5 precedes I4).
    check_revision_containment(item, config)?;
    check_revision_at_least_one(item)?;
    // Inexact key identity before idempotence, for the same reason
    // containment precedes it: a padded twin of the stored key_id
    // must not slip a divergent deflated replay past the
    // exact-match divergence proof as a duplicate skip.
    check_key_id_exact_if_present(item)?;

    // The watermark read and the write it authorises are one
    // decision (I2/I4): take the write lock BEFORE reading the
    // watermark, exactly as the local save door does. Reading it
    // outside a deferred transaction let two concurrent applies of
    // the same revision both pass the duplicate check -- a WAL
    // reader does not block on the winner's uncommitted row -- and
    // the loser's insert then faulted the whole cycle with a raw
    // UNIQUE-constraint error instead of the idempotent skip a
    // sequential replay reports. Under `IMMEDIATE` the loser waits
    // out the production busy_timeout at BEGIN, then reads the
    // winner's committed watermark and skips (or refuses a
    // divergent row) through the same duplicate path. Every early
    // return below drops the transaction, rolling back any pin
    // update with it.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let local_watermark = get_local_topology_watermark(&tx, &item.branch_id)?;

    // 1. Monotonic ordering and idempotency check (I4 & T5)
    let incoming_rev = item.revision as u64;
    if incoming_rev <= local_watermark {
        // Idempotence is for the same content: a divergent envelope
        // at an applied number refuses instead of skipping silently.
        check_duplicate_revision_content(&tx, item)?;
        // A pin set on the server after this terminal first applied
        // the revision can only arrive on a duplicate replay, so
        // honour it here too or the retention sweep deflates a
        // known-good snapshot the first-apply path would have kept.
        // Fail-safe direction only: set, never clear -- an unpinned
        // replay must not drop a pin stored locally or remotely.
        honour_remote_pin(&tx, item, item.revision)?;
        tx.commit()?;
        return Ok(RevisionApplyOutcome::SkippedDuplicate {
            revision: incoming_rev,
        });
    }

    check_next_revision_order(item, incoming_rev, local_watermark)?;

    // 2. Cryptographic signature and semantic graph validation (I3, I5, T4)
    let (diagram_str, nodes, wires) = verify_remote_topology_revision(item, config)?;

    // 3. The atomic transaction began above, before the watermark
    // read; verification ran inside it so no writer can interleave
    // between the decision and the writes below.

    // 4. Update live settings table for runtime offline boot (I1).
    // The compiled runtime plan is part of the same live state: the
    // local save writes diagram + plan + revision row in one
    // transaction, and the KDS / stock-routing consumers read only
    // the plan. Writing the diagram alone would leave a stale (or
    // missing) plan routing sales by the previous topology while
    // the diagram claims the new one.
    let setting_key = topology_setting_key(Some(&item.branch_id))?;
    kasirmu_core::Settings::set(&tx, &setting_key, diagram_str)?;
    let runtime_key = topology_runtime_setting_key(&setting_key)?;
    let runtime_plan = compile_topology_runtime_plan(&nodes, &wires, Some(item.branch_id.clone()));
    let runtime_json = serialize_json(&runtime_plan, "topology runtime plan")?;
    kasirmu_core::Settings::set(&tx, &runtime_key, &runtime_json)?;

    // 5. Append immutable revision row in topology_revisions
    let rev_ctx = TopologyRevisionContext::new(
        &item.change_note,
        &item.published_by,
        item.workspace_creations as usize,
        item.workspace_updates as usize,
        item.workspace_archives as usize,
    )
    .with_signed_metadata(
        Some(&item.org_id),
        Some(&item.actor),
        item.key_id.as_deref(),
        item.signature.as_deref(),
        item.base_revision,
    );

    let graph = TopologyRevisionGraph {
        envelope: diagram_str,
        node_count: nodes.len(),
        wire_count: wires.len(),
    };
    insert_topology_revision_scoped(
        &tx,
        &item.branch_id,
        &item.tenant_id,
        incoming_rev,
        &graph,
        &rev_ctx,
    )?;

    // The shared insert always lands unpinned (local Apply pinning is a
    // later UI action), but a revision pinned on the server is a
    // known-good graph the retention sweep must never deflate
    // (ADR #46 section 4). Honour the remote pin in the same
    // transaction, or the local sweep can null this diagram and the
    // pinned snapshot stops being restorable on this terminal. The
    // flag is unsigned outer metadata, yet honouring it only ever
    // preserves a snapshot -- the fail-safe direction.
    honour_remote_pin(&tx, item, incoming_rev as i64)?;

    // 6. Commit atomic transaction
    tx.commit()?;

    Ok(RevisionApplyOutcome::Applied {
        revision: incoming_rev,
    })
}

/// Execute a complete replication cycle over a transport, fetching and applying all new revisions.
pub async fn run_topology_replication<T: TopologyReplicationTransport>(
    conn: &mut Connection,
    transport: &T,
    config: &TopologyReplicationConfig,
) -> Result<TopologyReplicationReport, TopologyReplicationError> {
    let initial_watermark = get_local_topology_watermark(conn, &config.branch_id)?;
    let mut revisions = transport
        .fetch_revisions(&config.branch_id, initial_watermark)
        .await?;

    // Apply in revision order, never arrival order (I4): the transport
    // contract promises revisions past the watermark, not their
    // delivery order, and a permuted-but-complete batch applied as
    // delivered gaps on its first item and refuses whole -- then
    // every retry fetches the same permutation and refuses again,
    // stalling this terminal on a stale topology forever. The sort
    // is stable, so same-revision items keep arrival order and a
    // divergent duplicate still meets the stored-row check in the
    // order it was delivered; a genuinely missing revision still
    // gaps at the missing number.
    revisions.sort_by_key(|rev| rev.revision);

    let pulled_count = revisions.len();
    let mut applied_count = 0;
    let mut skipped_count = 0;

    for rev in revisions {
        match apply_single_replicated_revision(conn, &rev, config)? {
            RevisionApplyOutcome::Applied { .. } => {
                applied_count += 1;
            }
            RevisionApplyOutcome::SkippedDuplicate { .. } => {
                skipped_count += 1;
            }
        }
    }

    let final_watermark = get_local_topology_watermark(conn, &config.branch_id)?;

    Ok(TopologyReplicationReport {
        branch_id: config.branch_id.clone(),
        initial_watermark,
        final_watermark,
        pulled_count,
        applied_count,
        skipped_count,
    })
}

#[cfg(test)]
#[path = "replication_tests.rs"]
mod tests;
