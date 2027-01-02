use super::*;
use crate::revisions::sign_topology_revision_payload;
use rusqlite::Connection;
use serde_json::json;

const TEST_KEY_ID: &str = "key-2026-v1";
const TEST_KEY: &[u8] = b"secret-topology-signing-key-32b!";

fn fresh_conn() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn sample_valid_envelope(branch_id: &str, revision: i64) -> String {
    let envelope = json!({
        "schema_version": 1,
        "revision": revision,
        "nodes": [
            {
                "id": "branch",
                "type": "branch-location",
                "name": "Main Branch",
                "store_profile_id": branch_id
            },
            {
                "id": "pos-1",
                "type": "workspace",
                "name": "Register 1",
                "metadata": {
                    "typeKey": "store-pos"
                }
            }
        ],
        "wires": [
            {
                "id": "wire-1",
                "from_node_id": "branch",
                "to_node_id": "pos-1",
                "direction": "one-way",
                "from_port_id": "location-out",
                "to_port_id": "location-in",
                "relationship_type": "location"
            }
        ]
    });
    serde_json::to_string(&envelope).unwrap()
}

fn create_signed_remote_revision(
    branch_id: &str,
    tenant_id: &str,
    org_id: &str,
    revision: i64,
    base_revision: Option<i64>,
    key_id: &str,
    key_bytes: &[u8],
) -> RemoteTopologyRevision {
    let diagram = sample_valid_envelope(branch_id, revision);
    let canonical = canonical_topology_revision_payload(
        tenant_id,
        org_id,
        branch_id,
        revision,
        base_revision,
        &diagram,
    );
    let signature = sign_topology_revision_payload(key_bytes, &canonical);

    RemoteTopologyRevision {
        id: format!("rev-{revision}"),
        branch_id: branch_id.to_string(),
        revision,
        base_revision,
        change_note: format!("Revision {revision} publish"),
        diagram: Some(diagram),
        workspace_creations: 1,
        workspace_updates: 0,
        workspace_archives: 0,
        node_count: 2,
        wire_count: 1,
        contract_schema_version: 2,
        pinned: false,
        published_at: chrono::Utc::now().to_rfc3339(),
        published_by: "admin-actor".to_string(),
        tenant_id: tenant_id.to_string(),
        org_id: org_id.to_string(),
        actor: "admin-actor".to_string(),
        key_id: Some(key_id.to_string()),
        signature: Some(signature),
    }
}

fn test_config(branch_id: &str, tenant_id: &str) -> TopologyReplicationConfig {
    let trusted_keys = TrustedKeyRegistry::new().with_key(TEST_KEY_ID, TEST_KEY.to_vec());
    TopologyReplicationConfig::new(tenant_id, "org-hq", branch_id, trusted_keys)
}

struct MockTransport {
    revisions: Vec<RemoteTopologyRevision>,
    network_down: bool,
}

impl MockTransport {
    fn new(revisions: Vec<RemoteTopologyRevision>) -> Self {
        Self {
            revisions,
            network_down: false,
        }
    }

    fn network_down() -> Self {
        Self {
            revisions: Vec::new(),
            network_down: true,
        }
    }
}

impl TopologyReplicationTransport for MockTransport {
    async fn fetch_revisions(
        &self,
        branch_id: &str,
        since_revision: u64,
    ) -> Result<Vec<RemoteTopologyRevision>, TopologyReplicationError> {
        if self.network_down {
            return Err(TopologyReplicationError::NetworkUnavailable(
                "connection refused: cloud-server unreachable".to_string(),
            ));
        }
        let filtered = self
            .revisions
            .iter()
            .filter(|r| r.branch_id == branch_id && (r.revision as u64) > since_revision)
            .cloned()
            .collect();
        Ok(filtered)
    }
}

// ── T3: Atomic Apply ──────────────────────────────────────────────────

#[test]
fn single_revision_applies_atomically_to_sqlite() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    let outcome = apply_single_replicated_revision(&mut conn, &rev1, &config)
        .expect("valid revision apply must succeed");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });

    let watermark = get_local_topology_watermark(&conn, "branch-main").unwrap();
    assert_eq!(watermark, 1);

    // Verify settings table updated for offline boot (I1)
    let setting_key = topology_setting_key(Some("branch-main")).unwrap();
    let stored_setting = kasirmu_core::Settings::get(&conn, &setting_key)
        .unwrap()
        .expect("topology setting must exist");
    assert!(stored_setting.contains("\"revision\":1"));

    // Verify topology_revisions row
    let (row_rev, key_id, sig): (i64, String, String) = conn
        .query_row(
            "SELECT revision, key_id, signature FROM topology_revisions WHERE branch_id = 'branch-main'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(row_rev, 1);
    assert_eq!(key_id, TEST_KEY_ID);
    assert_ne!(sig, "");
}

// ── T5: Replay & Out-of-Order Idempotency ──────────────────────────────

#[test]
fn replayed_and_duplicate_revisions_are_skipped_idempotently() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    let outcome1 = apply_single_replicated_revision(&mut conn, &rev1, &config).unwrap();
    assert_eq!(outcome1, RevisionApplyOutcome::Applied { revision: 1 });

    // Replay rev 1 again
    let outcome2 = apply_single_replicated_revision(&mut conn, &rev1, &config).unwrap();
    assert_eq!(
        outcome2,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );

    // Watermark unchanged
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        1
    );
}

// ── T8: Monotonic Gap & Concurrency Detection ──────────────────────────

#[test]
fn revision_sequence_gap_is_refused() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");

    // Local watermark is 0; remote sends revision 2 directly (gap: missing 1)
    let rev2 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        2,
        Some(1),
        TEST_KEY_ID,
        TEST_KEY,
    );

    let err = apply_single_replicated_revision(&mut conn, &rev2, &config).unwrap_err();
    match err {
        TopologyReplicationError::ConcurrencyGap { expected, received } => {
            assert_eq!(expected, 1);
            assert_eq!(received, 2);
        }
        other => panic!("expected ConcurrencyGap, got {other:?}"),
    }

    // Watermark remains 0
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

#[test]
fn mismatched_base_revision_is_refused() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    apply_single_replicated_revision(&mut conn, &rev1, &config).unwrap();

    // Remote claims base_revision is 99 instead of 1
    let mut rev2 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        2,
        Some(99),
        TEST_KEY_ID,
        TEST_KEY,
    );
    // Sign with base_revision = 99
    let canonical = canonical_topology_revision_payload(
        "tenant-1",
        "org-hq",
        "branch-main",
        2,
        Some(99),
        rev2.diagram.as_ref().unwrap(),
    );
    rev2.signature = Some(sign_topology_revision_payload(TEST_KEY, &canonical));

    let err = apply_single_replicated_revision(&mut conn, &rev2, &config).unwrap_err();
    match err {
        TopologyReplicationError::ConcurrencyConflict { expected, received } => {
            assert_eq!(expected, 1);
            assert_eq!(received, Some(99));
        }
        other => panic!("expected ConcurrencyConflict, got {other:?}"),
    }
}

// ── T4: Bad Revision Rejection ─────────────────────────────────────────

#[test]
fn tampered_signature_is_rejected_whole() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let mut rev = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    // Tamper signature
    rev.signature = Some("deadbeefcafebabe0123456789abcdef".to_string());

    let err = apply_single_replicated_revision(&mut conn, &rev, &config).unwrap_err();
    match err {
        TopologyReplicationError::InvalidSignature { key_id, revision } => {
            assert_eq!(key_id, TEST_KEY_ID);
            assert_eq!(revision, 1);
        }
        other => panic!("expected InvalidSignature, got {other:?}"),
    }

    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

#[test]
fn invalid_semantic_graph_is_rejected_and_leaves_db_clean() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");

    // Invalid graph: workspace node without branch location wire
    let invalid_envelope = json!({
        "schema_version": 1,
        "revision": 1,
        "nodes": [
            {
                "id": "orphan-pos",
                "type": "workspace",
                "name": "Orphan",
                "store_profile_id": "branch-main",
                "metadata": { "typeKey": "store-pos" }
            }
        ],
        "wires": []
    })
    .to_string();

    let canonical = canonical_topology_revision_payload(
        "tenant-1",
        "org-hq",
        "branch-main",
        1,
        None,
        &invalid_envelope,
    );
    let signature = sign_topology_revision_payload(TEST_KEY, &canonical);

    let rev = RemoteTopologyRevision {
        id: "rev-1".into(),
        branch_id: "branch-main".into(),
        revision: 1,
        base_revision: None,
        change_note: "Bad graph".into(),
        diagram: Some(invalid_envelope),
        workspace_creations: 1,
        workspace_updates: 0,
        workspace_archives: 0,
        node_count: 1,
        wire_count: 0,
        contract_schema_version: 2,
        pinned: false,
        published_at: chrono::Utc::now().to_rfc3339(),
        published_by: "actor".into(),
        tenant_id: "tenant-1".into(),
        org_id: "org-hq".into(),
        actor: "actor".into(),
        key_id: Some(TEST_KEY_ID.into()),
        signature: Some(signature),
    };

    let err = apply_single_replicated_revision(&mut conn, &rev, &config).unwrap_err();
    assert!(matches!(
        err,
        TopologyReplicationError::InvalidTopology { .. }
    ));
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

// ── T1: Cross-Tenant Isolation ────────────────────────────────────────

#[test]
fn cross_tenant_revision_is_rejected() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-legit");
    let rev = create_signed_remote_revision(
        "branch-main",
        "tenant-attacker",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    let err = apply_single_replicated_revision(&mut conn, &rev, &config).unwrap_err();
    match err {
        TopologyReplicationError::TenantMismatch { expected, received } => {
            assert_eq!(expected, "tenant-legit");
            assert_eq!(received, "tenant-attacker");
        }
        other => panic!("expected TenantMismatch, got {other:?}"),
    }
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

// ── T10: Additive Key Rotation (ADR-66 D4) ────────────────────────────

#[test]
fn retired_key_is_refused_until_new_key_is_registered() {
    let mut conn = fresh_conn();
    let old_key_id = "key-2025-retired";
    let new_key_id = "key-2026-active";
    let new_key_bytes = b"brand-new-2026-signing-secret-key!";

    // Registry holds only old key initially
    let mut registry = TrustedKeyRegistry::new().with_key(old_key_id, b"old-secret-key".to_vec());
    let mut config =
        TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry.clone());

    // Remote revision signed with new key
    let rev = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        new_key_id,
        new_key_bytes,
    );

    // 1. Refused because new key is not trusted yet
    let err = apply_single_replicated_revision(&mut conn, &rev, &config).unwrap_err();
    match err {
        TopologyReplicationError::UntrustedKeyId(key) => assert_eq!(key, new_key_id),
        other => panic!("expected UntrustedKeyId, got {other:?}"),
    }

    // 2. Add new key additively (D4: additive key rotation)
    registry.add_key(new_key_id, new_key_bytes.to_vec());
    config.trusted_keys = registry;

    // 3. Acceptance succeeds without code change
    let outcome = apply_single_replicated_revision(&mut conn, &rev, &config).unwrap();
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        1
    );
}

// ── T2: Offline Autonomy & Complete Replication Cycle ─────────────────

#[tokio::test]
async fn network_unavailability_degrades_gracefully_without_error_propagation() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let transport = MockTransport::network_down();

    let res = run_topology_replication(&mut conn, &transport, &config).await;
    assert!(matches!(
        res,
        Err(TopologyReplicationError::NetworkUnavailable(_))
    ));

    // Terminal SQLite is 100% operational and healthy
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

#[tokio::test]
async fn full_replication_cycle_pulls_and_applies_monotonic_revisions() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");

    let rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    let rev2 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        2,
        Some(1),
        TEST_KEY_ID,
        TEST_KEY,
    );

    let transport = MockTransport::new(vec![rev1, rev2]);

    let report = run_topology_replication(&mut conn, &transport, &config)
        .await
        .expect("replication cycle must succeed");

    assert_eq!(report.initial_watermark, 0);
    assert_eq!(report.final_watermark, 2);
    assert_eq!(report.pulled_count, 2);
    assert_eq!(report.applied_count, 2);
    assert_eq!(report.skipped_count, 0);

    // Second run with same transport yields 0 applied, 0 pulled
    let report2 = run_topology_replication(&mut conn, &transport, &config)
        .await
        .expect("second replication cycle must succeed");
    assert_eq!(report2.initial_watermark, 2);
    assert_eq!(report2.final_watermark, 2);
    assert_eq!(report2.pulled_count, 0);
    assert_eq!(report2.applied_count, 0);
}

// ── s21d: verify doors, registry revocation, atomicity arms ───────────

fn s21d_resign(rev: &mut RemoteTopologyRevision) {
    let diagram = rev.diagram.clone().unwrap_or_default();
    let canonical = canonical_topology_revision_payload(
        &rev.tenant_id,
        &rev.org_id,
        &rev.branch_id,
        rev.revision,
        rev.base_revision,
        &diagram,
    );
    rev.signature = Some(sign_topology_revision_payload(TEST_KEY, &canonical));
}

fn s21d_rev(revision: i64, base_revision: Option<i64>) -> RemoteTopologyRevision {
    create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        revision,
        base_revision,
        TEST_KEY_ID,
        TEST_KEY,
    )
}

#[test]
fn s21d_remote_revision_debug_redacts_the_signature() {
    // The envelope carries a credential-shaped field; Debug must name
    // every other field for diagnosis yet never print the signature.
    let rev = s21d_rev(1, None);
    let signature = rev.signature.clone().unwrap();
    let rendered = format!("{rev:?}");
    assert!(
        !rendered.contains(&signature),
        "signature leaked: {rendered}"
    );
    assert!(rendered.contains("<redacted>"), "{rendered}");
    for field in ["branch-main", "tenant-1", "org-hq", TEST_KEY_ID] {
        assert!(rendered.contains(field), "missing {field}: {rendered}");
    }
}

#[test]
fn s21d_remove_key_revokes_trust_and_reports_the_material() {
    // Key rotation's other half: removing a key returns its material
    // once, a second removal is None, and a revision signed under the
    // removed key is then untrusted rather than verified from cache.
    let mut registry = TrustedKeyRegistry::new().with_key(TEST_KEY_ID, TEST_KEY.to_vec());
    assert_eq!(registry.get(TEST_KEY_ID), Some(TEST_KEY));
    assert_eq!(
        registry.remove_key(TEST_KEY_ID).as_deref(),
        Some(TEST_KEY),
        "removal hands back the retired material"
    );
    assert_eq!(registry.get(TEST_KEY_ID), None);
    assert_eq!(registry.remove_key(TEST_KEY_ID), None);

    let config = TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry);
    let mut conn = fresh_conn();
    let err = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect_err("a removed key must no longer verify");
    assert!(
        matches!(err, TopologyReplicationError::UntrustedKeyId(ref k) if k == TEST_KEY_ID),
        "got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

#[test]
fn s21d_verify_doors_refuse_branch_deflated_and_unsigned_envelopes() {
    // Each containment door answers its own variant, in containment
    // order, and none of them advances the watermark.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();

    let mut other_branch = s21d_rev(1, None);
    other_branch.branch_id = "branch-other".into();
    s21d_resign(&mut other_branch);
    let err = apply_single_replicated_revision(&mut conn, &other_branch, &config)
        .expect_err("a revision for another branch must refuse");
    assert!(
        matches!(
            err,
            TopologyReplicationError::BranchMismatch { ref expected, ref received }
                if expected == "branch-main" && received == "branch-other"
        ),
        "got {err:?}"
    );

    let mut deflated = s21d_rev(1, None);
    deflated.diagram = None;
    let err = verify_remote_topology_revision(&deflated, &config)
        .expect_err("a deflated revision cannot be applied");
    assert!(
        matches!(
            err,
            TopologyReplicationError::DeflatedRevision { revision: 1 }
        ),
        "got {err:?}"
    );

    let mut no_key = s21d_rev(1, None);
    no_key.key_id = None;
    let err = verify_remote_topology_revision(&no_key, &config)
        .expect_err("an envelope without a key id must refuse");
    assert!(
        matches!(err, TopologyReplicationError::MissingKeyId(1)),
        "got {err:?}"
    );

    let mut unsigned = s21d_rev(1, None);
    unsigned.signature = None;
    let err = verify_remote_topology_revision(&unsigned, &config)
        .expect_err("an unsigned envelope must refuse");
    assert!(
        matches!(err, TopologyReplicationError::MissingSignature(1)),
        "got {err:?}"
    );

    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

#[test]
fn s21d_verify_doors_refuse_malformed_and_misprofiled_diagrams() {
    // A valid signature over garbage is still garbage: malformed JSON
    // and a diagram whose semantic branch profile names another branch
    // both refuse as InvalidTopology, never a partial apply.
    let config = test_config("branch-main", "tenant-1");

    let mut malformed = s21d_rev(1, None);
    malformed.diagram = Some("{not json".into());
    s21d_resign(&mut malformed);
    let err = verify_remote_topology_revision(&malformed, &config)
        .expect_err("malformed envelope JSON must refuse");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidTopology { revision: 1, ref reason }
                if reason.contains("malformed envelope JSON")
        ),
        "got {err:?}"
    );

    let mut misprofiled = s21d_rev(1, None);
    misprofiled.diagram = Some(sample_valid_envelope("branch-other", 1));
    s21d_resign(&mut misprofiled);
    let err = verify_remote_topology_revision(&misprofiled, &config)
        .expect_err("a diagram profiled for another branch must refuse");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidTopology { revision: 1, ref reason }
                if reason.contains("branch-other")
        ),
        "got {err:?}"
    );
}

#[test]
fn s21d_cross_org_revision_is_refused() {
    // The config names the expected organization scope; a revision
    // signed for a different org under the same tenant and branch
    // must not apply to this terminal.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    let mut rev = s21d_rev(1, None);
    rev.org_id = "org-attacker".into();
    s21d_resign(&mut rev);
    let err = apply_single_replicated_revision(&mut conn, &rev, &config)
        .expect_err("a cross-org revision must refuse");
    assert!(
        matches!(
            err,
            TopologyReplicationError::OrgMismatch { ref expected, ref received }
                if expected == "org-hq" && received == "org-attacker"
        ),
        "got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
}

#[test]
fn s21d_base_revision_zero_at_genesis_applies() {
    // Publishers spell genesis base as Some(0) as well as None; the
    // first revision must accept that spelling, and the next one
    // chains onto it normally.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(1, Some(0)), &config)
        .expect("genesis base Some(0) must apply");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(2, Some(1)), &config)
        .expect("the chained revision must apply");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 2 });
}

struct S21dTransport {
    revisions: Vec<RemoteTopologyRevision>,
    unauthorized: bool,
}

impl TopologyReplicationTransport for S21dTransport {
    async fn fetch_revisions(
        &self,
        _branch_id: &str,
        _since_revision: u64,
    ) -> Result<Vec<RemoteTopologyRevision>, TopologyReplicationError> {
        if self.unauthorized {
            return Err(TopologyReplicationError::Unauthorized);
        }
        // Deliberately ignores `since_revision`: a replaying transport
        // is exactly what the skipped-duplicate count exists for.
        Ok(self.revisions.clone())
    }
}

#[tokio::test]
async fn s21d_run_counts_replays_and_propagates_gap_and_unauthorized() {
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config).unwrap();

    let replay = S21dTransport {
        revisions: vec![s21d_rev(1, None), s21d_rev(2, Some(1))],
        unauthorized: false,
    };
    let report = run_topology_replication(&mut conn, &replay, &config)
        .await
        .expect("a replaying transport still completes the cycle");
    assert_eq!(report.branch_id, "branch-main");
    assert_eq!(report.initial_watermark, 1);
    assert_eq!(report.final_watermark, 2);
    assert_eq!(report.pulled_count, 2);
    assert_eq!(report.applied_count, 1);
    assert_eq!(
        report.skipped_count, 1,
        "the replay is counted, not applied"
    );

    // A gap mid-cycle propagates; revisions before it stay applied
    // (each apply is its own transaction), the watermark stops there.
    let gapped = S21dTransport {
        revisions: vec![s21d_rev(4, Some(3))],
        unauthorized: false,
    };
    let err = run_topology_replication(&mut conn, &gapped, &config)
        .await
        .expect_err("a sequence gap must refuse the cycle");
    assert!(
        matches!(
            err,
            TopologyReplicationError::ConcurrencyGap {
                expected: 3,
                received: 4
            }
        ),
        "got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        2
    );

    let denied = S21dTransport {
        revisions: Vec::new(),
        unauthorized: true,
    };
    let err = run_topology_replication(&mut conn, &denied, &config)
        .await
        .expect_err("an unauthorized pull must refuse");
    assert!(
        matches!(err, TopologyReplicationError::Unauthorized),
        "got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        2
    );
}

#[test]
fn s21d_missing_revision_table_is_a_database_error_everywhere() {
    // A broken local store is a Database fault on the watermark read,
    // the single apply and the full cycle — never watermark 0, which
    // would re-apply history over a damaged till.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    conn.execute_batch("DROP TABLE topology_revisions;")
        .unwrap();
    assert!(get_local_topology_watermark(&conn, "branch-main").is_err());
    let err = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect_err("apply over a broken store must refuse");
    assert!(
        matches!(err, TopologyReplicationError::Database(_)),
        "got {err:?}"
    );
}

#[tokio::test]
async fn s21d_run_over_missing_revision_table_is_a_database_error() {
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    conn.execute_batch("DROP TABLE topology_revisions;")
        .unwrap();
    let transport = S21dTransport {
        revisions: vec![s21d_rev(1, None)],
        unauthorized: false,
    };
    let err = run_topology_replication(&mut conn, &transport, &config)
        .await
        .expect_err("a cycle over a broken store must refuse before pulling");
    assert!(
        matches!(err, TopologyReplicationError::Database(_)),
        "got {err:?}"
    );
}

#[test]
fn s21d_revision_insert_failure_rolls_back_the_setting() {
    // I2 atomicity: if the immutable revision row cannot land, the
    // live diagram setting must not move either — the till keeps
    // booting the last good revision, and the same revision applies
    // once the fault clears.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    conn.execute_batch(
        "CREATE TRIGGER s21d_block_revision_insert
         BEFORE INSERT ON topology_revisions
         BEGIN SELECT RAISE(ABORT, 's21d insert fault'); END;",
    )
    .unwrap();
    let err = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect_err("a failing revision insert must refuse the apply");
    assert!(
        matches!(err, TopologyReplicationError::Topology(_)),
        "got {err:?}"
    );
    let setting_key = topology_setting_key(Some("branch-main")).unwrap();
    assert_eq!(
        kasirmu_core::Settings::get(&conn, &setting_key).unwrap(),
        None,
        "the setting must roll back with the revision row"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );

    conn.execute_batch("DROP TRIGGER s21d_block_revision_insert;")
        .unwrap();
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect("the same revision applies once the fault clears");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
}

#[test]
fn s21d_settings_failure_and_unkeyable_branch_refuse_whole() {
    // The other half of the transaction: a settings write fault is a
    // Core refusal with no revision row left behind, and a branch id
    // that cannot name a setting key refuses before anything lands.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    conn.execute_batch(
        "CREATE TRIGGER s21d_block_setting_insert
         BEFORE INSERT ON settings
         BEGIN SELECT RAISE(ABORT, 's21d settings fault'); END;
         CREATE TRIGGER s21d_block_setting_update
         BEFORE UPDATE ON settings
         BEGIN SELECT RAISE(ABORT, 's21d settings fault'); END;",
    )
    .unwrap();
    let err = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect_err("a failing settings write must refuse the apply");
    assert!(
        matches!(err, TopologyReplicationError::Core(_)),
        "got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );

    let slash_config = test_config("branch/main", "tenant-1");
    let mut slash_conn = fresh_conn();
    let slash_rev = create_signed_remote_revision(
        "branch/main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    let err = apply_single_replicated_revision(&mut slash_conn, &slash_rev, &slash_config)
        .expect_err("a branch id that cannot key a setting must refuse");
    assert!(
        matches!(err, TopologyReplicationError::Topology(_)),
        "got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&slash_conn, "branch/main").unwrap(),
        0
    );
}

#[test]
fn s21d_apply_inside_an_open_transaction_refuses() {
    // The apply owns its transaction; a caller already holding one
    // gets a Database refusal and nothing lands, then the same
    // revision applies cleanly outside the caller's transaction.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    conn.execute_batch("BEGIN;").unwrap();
    let err = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect_err("a nested apply transaction must refuse");
    assert!(
        matches!(err, TopologyReplicationError::Database(_)),
        "got {err:?}"
    );
    conn.execute_batch("ROLLBACK;").unwrap();
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect("the revision applies outside the caller transaction");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
}

#[test]
fn s21d_error_taxonomy_and_wire_shapes_are_stable() {
    // Operators and the pull client branch on these spellings: every
    // variant renders its identifying fields, the remote revision
    // deserializes from the camelCase pull payload, and the report
    // serializes camelCase for the shell.
    let rendered: Vec<String> = vec![
        TopologyReplicationError::NetworkUnavailable("dns".into()).to_string(),
        TopologyReplicationError::Unauthorized.to_string(),
        TopologyReplicationError::InvalidSignature {
            key_id: "k1".into(),
            revision: 7,
        }
        .to_string(),
        TopologyReplicationError::UntrustedKeyId("k2".into()).to_string(),
        TopologyReplicationError::MissingSignature(3).to_string(),
        TopologyReplicationError::MissingKeyId(4).to_string(),
        TopologyReplicationError::DeflatedRevision { revision: 5 }.to_string(),
        TopologyReplicationError::InvalidTopology {
            revision: 6,
            reason: "orphan".into(),
        }
        .to_string(),
        TopologyReplicationError::ConcurrencyGap {
            expected: 2,
            received: 9,
        }
        .to_string(),
        TopologyReplicationError::ConcurrencyConflict {
            expected: 1,
            received: Some(8),
        }
        .to_string(),
        TopologyReplicationError::TenantMismatch {
            expected: "t-a".into(),
            received: "t-b".into(),
        }
        .to_string(),
        TopologyReplicationError::OrgMismatch {
            expected: "o-a".into(),
            received: "o-b".into(),
        }
        .to_string(),
        TopologyReplicationError::BranchMismatch {
            expected: "b-a".into(),
            received: "b-b".into(),
        }
        .to_string(),
        TopologyReplicationError::from(TopologyError::Invalid("shape".into())).to_string(),
    ];
    // The Topology arm replaced the former Bridge arm in the
    // modules-topology move: the rendered text must not move.
    assert_eq!(
        TopologyReplicationError::from(TopologyError::Invalid("shape".into())).to_string(),
        "bridge error: invalid request: shape"
    );
    assert_eq!(
        TopologyReplicationError::from(TopologyError::Db(rusqlite::Error::InvalidQuery))
            .to_string(),
        format!(
            "bridge error: core error: sqlite: {}",
            rusqlite::Error::InvalidQuery
        )
    );
    for needle in ["dns", "k1", "k2", "orphan", "t-b", "o-b", "b-b", "shape"] {
        assert!(
            rendered.iter().any(|line| line.contains(needle)),
            "no error rendering carries {needle}: {rendered:?}"
        );
    }

    let wire = json!({
        "id": "rev-1", "branchId": "branch-main", "revision": 1,
        "baseRevision": null, "changeNote": "publish", "diagram": "{}",
        "workspaceCreations": 1, "workspaceUpdates": 0, "workspaceArchives": 0,
        "nodeCount": 2, "wireCount": 1, "contractSchemaVersion": 2,
        "pinned": true, "publishedAt": "2026-12-26T00:00:00Z",
        "publishedBy": "actor", "tenantId": "tenant-1", "orgId": "org-hq",
        "actor": "actor", "keyId": TEST_KEY_ID, "signature": "abc"
    });
    let rev: RemoteTopologyRevision = serde_json::from_value(wire).unwrap();
    assert_eq!(rev.branch_id, "branch-main");
    assert_eq!(rev.base_revision, None);
    assert!(rev.pinned);
    assert_eq!(rev.key_id.as_deref(), Some(TEST_KEY_ID));

    let report = TopologyReplicationReport {
        branch_id: "branch-main".into(),
        initial_watermark: 1,
        final_watermark: 2,
        pulled_count: 3,
        applied_count: 1,
        skipped_count: 2,
    };
    let value = serde_json::to_value(&report).unwrap();
    assert_eq!(value["branchId"], "branch-main");
    assert_eq!(value["initialWatermark"], 1);
    assert_eq!(value["skippedCount"], 2);
    assert_eq!(TopologyReplicationReport::default().pulled_count, 0);
}

// ── agent3 property: containment precedes the duplicate shortcut ──────

#[test]
fn stale_cross_boundary_revisions_are_refused_not_skipped_as_duplicates() {
    // Invariant: idempotence (I4) is a property of a revision inside
    // this terminal's tenant/org/branch boundary (I5). A stale
    // revision from outside the boundary must be refused whole,
    // never reported as a successful duplicate skip — otherwise a
    // misdirected or forged replay is indistinguishable from a
    // legitimate one in the replication report.
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config).unwrap();
    apply_single_replicated_revision(&mut conn, &s21d_rev(2, Some(1)), &config).unwrap();

    // Seed a second branch at revision 1 so a cross-branch replay of
    // revision 1 is stale relative to its own branch watermark.
    let other_config = test_config("branch-other", "tenant-1");
    let other_rev1 = create_signed_remote_revision(
        "branch-other",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    apply_single_replicated_revision(&mut conn, &other_rev1, &other_config).unwrap();

    let setting_key = topology_setting_key(Some("branch-main")).unwrap();
    let setting_before = kasirmu_core::Settings::get(&conn, &setting_key)
        .unwrap()
        .expect("topology setting must exist");
    let rows_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
        .unwrap();

    let cross_tenant = create_signed_remote_revision(
        "branch-main",
        "tenant-attacker",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    let err = apply_single_replicated_revision(&mut conn, &cross_tenant, &config)
        .expect_err("stale cross-tenant revision must be refused, not skipped");
    assert!(
        matches!(
            err,
            TopologyReplicationError::TenantMismatch { ref expected, ref received }
                if expected == "tenant-1" && received == "tenant-attacker"
        ),
        "got {err:?}"
    );

    let cross_org = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-other",
        2,
        Some(1),
        TEST_KEY_ID,
        TEST_KEY,
    );
    let err = apply_single_replicated_revision(&mut conn, &cross_org, &config)
        .expect_err("stale cross-org revision must be refused, not skipped");
    assert!(
        matches!(
            err,
            TopologyReplicationError::OrgMismatch { ref expected, ref received }
                if expected == "org-hq" && received == "org-other"
        ),
        "got {err:?}"
    );

    let err = apply_single_replicated_revision(&mut conn, &other_rev1, &config)
        .expect_err("stale cross-branch revision must be refused, not skipped");
    assert!(
        matches!(
            err,
            TopologyReplicationError::BranchMismatch { ref expected, ref received }
                if expected == "branch-main" && received == "branch-other"
        ),
        "got {err:?}"
    );

    // Refusal atomicity: nothing moved.
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        2
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, &setting_key)
            .unwrap()
            .expect("topology setting must still exist"),
        setting_before
    );
    let rows_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows_after, rows_before);

    // The legitimate stale replay inside the boundary still skips.
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect("legitimate stale replay must remain an idempotent skip");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );
}

#[test]
fn signed_malformed_envelope_shape_is_refused_whole_not_applied_as_empty() {
    // Invariant I3 (reject, never half-apply): a valid signature over
    // a diagram that is not a well-formed envelope must refuse. The
    // verify door must not default missing/non-array nodes or wires
    // to empty and apply that as an empty topology: doing so
    // overwrites the live diagram setting, inserts a revision row,
    // and advances the watermark, so the correct revision at the
    // same number is then duplicate-skipped and can never land.
    // An unsupported schema_version is the version-skew spelling of
    // the same fault: a newer publisher's envelope must refuse on
    // this terminal, not be silently reinterpreted.
    let config = test_config("branch-main", "tenant-1");

    let mut future_schema: Value =
        serde_json::from_str(&sample_valid_envelope("branch-main", 1)).unwrap();
    future_schema["schema_version"] = json!(999);

    let diagrams = [
        // nodes present but not an array
        json!({"schema_version": 1, "revision": 1, "nodes": {"id": "branch"}, "wires": []})
            .to_string(),
        // wires absent entirely
        json!({"schema_version": 1, "revision": 1, "nodes": []}).to_string(),
        // envelope is not an object at all
        "[]".to_string(),
        // well-formed graph under an unsupported schema version
        future_schema.to_string(),
    ];

    for diagram in diagrams {
        let mut conn = fresh_conn();
        let mut rev = s21d_rev(1, None);
        rev.diagram = Some(diagram.clone());
        s21d_resign(&mut rev);
        let err = apply_single_replicated_revision(&mut conn, &rev, &config)
            .expect_err("a signed malformed envelope must refuse whole");
        assert!(
            matches!(
                err,
                TopologyReplicationError::InvalidTopology { revision: 1, .. }
            ),
            "diagram {diagram}: got {err:?}"
        );
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "diagram {diagram}: watermark must not advance"
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "diagram {diagram}: no revision row may land");
        let setting_key = topology_setting_key(Some("branch-main")).unwrap();
        assert!(
            kasirmu_core::Settings::get(&conn, &setting_key)
                .unwrap()
                .is_none(),
            "diagram {diagram}: live diagram setting must not be written"
        );
    }
}

#[test]
fn signed_envelope_revision_must_match_outer_revision() {
    // Invariant I3/I4: the diagram envelope carries its own `revision`,
    // and the live setting is stored byte-for-byte, so
    // `current_topology_revision` later reads the INNER number while
    // the replication watermark reads the revision ROW (the outer
    // number). A signed envelope whose inner revision disagrees with
    // the outer revision therefore desyncs the two: inner 999 makes
    // the next local save mint revision 1000 (remote revisions
    // 2..=999 then duplicate-skip forever, lost updates), inner 0
    // makes it mint revision 1 again and collide with the replicated
    // row. The signature covers the diagram hash and the outer
    // revision, so only an explicit equality check catches a
    // producer that signed a mismatched pair. Refuse whole: no
    // setting write, no row, no watermark advance.
    let config = test_config("branch-main", "tenant-1");

    let mut inner_ahead: Value =
        serde_json::from_str(&sample_valid_envelope("branch-main", 1)).unwrap();
    inner_ahead["revision"] = json!(999);
    let mut inner_zero: Value =
        serde_json::from_str(&sample_valid_envelope("branch-main", 1)).unwrap();
    inner_zero["revision"] = json!(0);
    let mut inner_missing: Value =
        serde_json::from_str(&sample_valid_envelope("branch-main", 1)).unwrap();
    inner_missing.as_object_mut().unwrap().remove("revision");
    let mut inner_string: Value =
        serde_json::from_str(&sample_valid_envelope("branch-main", 1)).unwrap();
    inner_string["revision"] = json!("1");

    for diagram in [
        inner_ahead.to_string(),
        inner_zero.to_string(),
        inner_missing.to_string(),
        inner_string.to_string(),
    ] {
        let mut conn = fresh_conn();
        let mut rev = s21d_rev(1, None);
        rev.diagram = Some(diagram.clone());
        s21d_resign(&mut rev);
        let err = apply_single_replicated_revision(&mut conn, &rev, &config)
            .expect_err("inner/outer revision mismatch must refuse whole");
        assert!(
            matches!(
                err,
                TopologyReplicationError::InvalidTopology { revision: 1, .. }
            ),
            "diagram {diagram}: got {err:?}"
        );
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "diagram {diagram}: watermark must not advance"
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "diagram {diagram}: no revision row may land");
        let setting_key = topology_setting_key(Some("branch-main")).unwrap();
        assert!(
            kasirmu_core::Settings::get(&conn, &setting_key)
                .unwrap()
                .is_none(),
            "diagram {diagram}: live diagram setting must not be written"
        );
    }

    // Positive control: the matching pair still applies, so the
    // refusal is the mismatch, not a blanket rejection of revision 1.
    let mut conn = fresh_conn();
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect("matching inner/outer revision must apply");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
}

#[test]
fn same_revision_different_content_is_refused_not_skipped_as_duplicate() {
    // Invariant I4 is idempotence for the SAME revision, not silence
    // for a divergent one: two signed envelopes can carry the same
    // revision number with different diagrams (split-brain publish,
    // restored cloud backup re-minting the number, producer bug).
    // The duplicate shortcut runs before signature verification, so
    // without a content comparison the divergent copy is reported
    // as a successful SkippedDuplicate and the terminal keeps the
    // stale topology forever with no error anywhere. Refuse whole
    // instead; a byte-different but semantically identical replay
    // (re-serialised JSON) must still skip.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config).unwrap();
    apply_single_replicated_revision(&mut conn, &s21d_rev(2, Some(1)), &config).unwrap();
    let setting_key = topology_setting_key(Some("branch-main")).unwrap();
    let setting_before = kasirmu_core::Settings::get(&conn, &setting_key)
        .unwrap()
        .expect("topology setting must exist");

    // Divergent content at the watermark revision, validly signed.
    let mut divergent: Value =
        serde_json::from_str(&sample_valid_envelope("branch-main", 2)).unwrap();
    divergent["nodes"][1]["name"] = json!("Register 99");
    let mut rev = s21d_rev(2, Some(1));
    rev.diagram = Some(divergent.to_string());
    s21d_resign(&mut rev);
    let err = apply_single_replicated_revision(&mut conn, &rev, &config)
        .expect_err("same revision with different content must refuse, not skip");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidTopology { revision: 2, .. }
        ),
        "got {err:?}"
    );

    // Divergent content at a stale revision below the watermark.
    let mut stale: Value = serde_json::from_str(&sample_valid_envelope("branch-main", 1)).unwrap();
    stale["nodes"][1]["name"] = json!("Register 98");
    let mut rev = s21d_rev(1, None);
    rev.diagram = Some(stale.to_string());
    s21d_resign(&mut rev);
    let err = apply_single_replicated_revision(&mut conn, &rev, &config)
        .expect_err("stale revision with different content must refuse, not skip");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidTopology { revision: 1, .. }
        ),
        "got {err:?}"
    );

    // Same diagram, different signed base_revision at the same number.
    let mut rev = s21d_rev(2, Some(1));
    rev.base_revision = None;
    s21d_resign(&mut rev);
    let err = apply_single_replicated_revision(&mut conn, &rev, &config)
        .expect_err("same revision with different base must refuse, not skip");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidTopology { revision: 2, .. }
        ),
        "got {err:?}"
    );

    // Refusal atomicity: watermark, live setting, and rows unchanged.
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        2
    );
    assert_eq!(
        kasirmu_core::Settings::get(&conn, &setting_key)
            .unwrap()
            .expect("topology setting must still exist"),
        setting_before
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 2);

    // Positive controls: exact replay and re-serialised (pretty)
    // replay of the same content still skip idempotently.
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(2, Some(1)), &config)
        .expect("exact replay must skip");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 2 }
    );
    let mut pretty = s21d_rev(2, Some(1));
    let parsed: Value = serde_json::from_str(pretty.diagram.as_deref().unwrap()).unwrap();
    pretty.diagram = Some(serde_json::to_string_pretty(&parsed).unwrap());
    s21d_resign(&mut pretty);
    let outcome = apply_single_replicated_revision(&mut conn, &pretty, &config)
        .expect("re-serialised replay of same content must skip");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 2 }
    );

    // Deflated stored row: the diagram is pruned, but the stored
    // signature under the same key still proves divergence — HMAC
    // is deterministic, so a different signature over the same
    // tenant/org/branch/revision/base can only mean a different
    // diagram hash. Exact replay still skips.
    conn.execute(
        "UPDATE topology_revisions SET diagram = NULL WHERE branch_id = 'branch-main' AND revision = 1",
        [],
    )
    .unwrap();
    let mut rev = s21d_rev(1, None);
    rev.diagram = Some(stale.to_string());
    s21d_resign(&mut rev);
    let err = apply_single_replicated_revision(&mut conn, &rev, &config)
        .expect_err("divergent revision against a deflated row must refuse, not skip");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidTopology { revision: 1, .. }
        ),
        "got {err:?}"
    );
    let outcome = apply_single_replicated_revision(&mut conn, &s21d_rev(1, None), &config)
        .expect("exact replay against a deflated row must skip");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );
}

#[test]
fn same_revision_mutated_unsigned_attribution_is_refused_not_skipped_as_duplicate() {
    // The canonical payload the signature covers is tenant/org/branch/
    // revision/base/diagram-hash only: `actor`, `published_by`,
    // `change_note`, and the workspace counts ride unsigned, yet the
    // apply door persists them verbatim into the immutable revision
    // history. A replay of an applied revision with mutated
    // attribution therefore keeps a valid signature and, without a
    // stored-row comparison, is silently reported as an idempotent
    // duplicate -- the divergence (split-brain publish or a mutated
    // transport copy) is invisible. Refuse whole, exactly like a
    // divergent diagram; an exact replay still skips. This is
    // divergence detection against the stored row, not
    // authentication: first-apply attribution remains unsigned until
    // the canonical payload grows to cover it on both the signing
    // (api publish) and verifying (here) sides.
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    let applied = s21d_rev(1, None);
    apply_single_replicated_revision(&mut conn, &applied, &config).unwrap();

    // Each persisted-but-unsigned field, mutated alone, signature
    // untouched (it still verifies: none of these are signed).
    type Mutation = Box<dyn Fn(&mut RemoteTopologyRevision)>;
    let mutations: Vec<(&str, Mutation)> = vec![
        ("actor", Box::new(|r| r.actor = "mallory".to_string())),
        (
            "published_by",
            Box::new(|r| r.published_by = "mallory".to_string()),
        ),
        (
            "change_note",
            Box::new(|r| r.change_note = "rewritten history".to_string()),
        ),
        (
            "workspace_creations",
            Box::new(|r| r.workspace_creations = 99),
        ),
        ("workspace_updates", Box::new(|r| r.workspace_updates = 99)),
        (
            "workspace_archives",
            Box::new(|r| r.workspace_archives = 99),
        ),
    ];
    for (field, mutate) in mutations {
        let mut rev = applied.clone();
        mutate(&mut rev);
        let err = apply_single_replicated_revision(&mut conn, &rev, &config)
            .expect_err("same revision with mutated unsigned attribution must refuse, not skip");
        assert!(
            matches!(
                err,
                TopologyReplicationError::InvalidTopology { revision: 1, .. }
            ),
            "mutated {field}: got {err:?}"
        );
    }

    // Refusals changed nothing: stored attribution is the applied
    // row's, watermark unmoved, exact replay still skips.
    let (actor, published_by, change_note): (String, String, String) = conn
        .query_row(
            "SELECT actor, published_by, change_note FROM topology_revisions \
             WHERE branch_id = 'branch-main' AND revision = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(actor, applied.actor);
    assert_eq!(published_by, applied.published_by);
    assert_eq!(change_note, applied.change_note);
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        1
    );
    let outcome = apply_single_replicated_revision(&mut conn, &applied, &config)
        .expect("exact replay must skip");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );

    // Legacy row predating the actor column: stored `actor = ''`
    // is the absent sentinel, not recorded attribution, so the
    // exact replay still skips instead of false-refusing.
    conn.execute(
        "UPDATE topology_revisions SET actor = ''          WHERE branch_id = 'branch-main' AND revision = 1",
        [],
    )
    .unwrap();
    let outcome = apply_single_replicated_revision(&mut conn, &applied, &config)
        .expect("replay against a legacy actor-less row must skip");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );
}

// ── First-apply unsigned-field validation ──────────────────────────────
//
// The canonical payload signs tenant/org/branch/revision/base/diagram
// only; `actor`, `published_by`, `change_note`, and the workspace
// counts are persisted verbatim into the immutable history. On a
// duplicate the stored row catches divergence, but on FIRST apply
// there is nothing to compare against: a mutated transport copy
// (signature still valid) could poison the row -- negative counts,
// an over-limit note the local publish door would refuse, blank or
// padded attribution -- and the later legitimate replay would then
// refuse as divergent forever. First apply must therefore refuse
// unsigned values the producer could never have minted, whole,
// leaving the watermark unmoved so the legitimate revision applies.
#[test]
fn first_apply_refuses_poisoned_unsigned_fields_and_legitimate_revision_still_applies() {
    let config = test_config("branch-main", "tenant-1");
    let legitimate = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    type Mutate = fn(&mut RemoteTopologyRevision);
    let poisons: &[(&str, Mutate)] = &[
        ("negative workspace_creations", |r| {
            r.workspace_creations = -1;
        }),
        ("negative workspace_updates", |r| {
            r.workspace_updates = -2;
        }),
        ("negative workspace_archives", |r| {
            r.workspace_archives = -3;
        }),
        ("change_note over the publish-door limit", |r| {
            r.change_note = "x".repeat(501);
        }),
        ("change_note padded past canonical form", |r| {
            r.change_note = format!("  {}  ", r.change_note);
        }),
        // Invisible-only change_note is the blank note with a
        // non-empty spelling: the publish door canonicalises it to
        // "" (it renders as no note), so a first apply storing the
        // invisible spelling poisons the immutable history and the
        // legitimate replay (empty note) refuses as divergent
        // forever -- the change_note twin of invisible attribution.
        ("invisible-only change_note", |r| {
            r.change_note = "\u{200b}\u{feff}".to_string();
        }),
        ("bidi-control-only change_note", |r| {
            r.change_note = "\u{202e}\u{2066}".to_string();
        }),
        ("blank actor", |r| {
            r.actor = String::default();
        }),
        ("padded actor", |r| {
            r.actor = format!(" {} ", r.actor);
        }),
        ("control character in actor", |r| {
            r.actor = "admin\nactor".to_string();
        }),
        ("blank published_by", |r| {
            r.published_by = String::default();
        }),
        ("control character in published_by", |r| {
            r.published_by = "admin\u{7}actor".to_string();
        }),
        // Invisible-only attribution is blank provenance with a
        // non-empty spelling: it survives the empty/trim/control
        // checks (format and bidi controls are neither whitespace
        // nor `char::is_control`), renders as nobody in the
        // immutable history, and -- stored on first apply -- makes
        // the legitimate replay refuse as divergent forever. The
        // mixed case pins that format and bidi characters together
        // still name nobody.
        ("invisible-only actor", |r| {
            r.actor = "\u{200b}\u{feff}".to_string();
        }),
        ("bidi-control-only actor", |r| {
            r.actor = "\u{202e}\u{2066}".to_string();
        }),
        ("invisible-only published_by", |r| {
            r.published_by = "\u{00ad}\u{2060}".to_string();
        }),
        ("mixed invisible and bidi-only published_by", |r| {
            r.published_by = "\u{200d}\u{061c}\u{200f}".to_string();
        }),
    ];

    for (label, mutate) in poisons {
        let mut conn = fresh_conn();
        let mut poisoned = legitimate.clone();
        mutate(&mut poisoned);

        let err = apply_single_replicated_revision(&mut conn, &poisoned, &config)
            .expect_err(&format!("{label}: poisoned first apply must refuse"));
        assert!(
            matches!(err, TopologyReplicationError::InvalidTopology { .. }),
            "{label}: expected InvalidTopology refusal, got {err:?}"
        );
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "{label}: refusal must not advance the watermark"
        );

        let outcome = apply_single_replicated_revision(&mut conn, &legitimate, &config)
            .unwrap_or_else(|e| panic!("{label}: legitimate revision must still apply: {e:?}"));
        assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
    }
}

// ── Canonical-payload delimiter repartition ────────────────────────────
//
// The canonical payload is colon-joined with no escaping or length
// prefix (`tenant:org:branch:revision:base:diagram-hash`), and the
// publish door takes `org_id`/`branch_id` from the request body with
// no delimiter validation. A revision signed for tenant
// `tenant-a:hq` / org `west` therefore has byte-identical canonical
// bytes to tenant `tenant-a` / org `hq:west`: its signature
// transplants across the tenant boundary onto a terminal configured
// for the second scope, containment included. Until the canonical
// format itself is versioned on both signing sides, a scope field
// carrying the delimiter is ambiguous attribution and must refuse
// whole (fail closed), leaving the watermark unmoved.
#[test]
fn canonical_delimiter_repartition_cannot_transplant_signature_across_tenant_org() {
    let trusted_keys = TrustedKeyRegistry::new().with_key(TEST_KEY_ID, TEST_KEY.to_vec());
    let config = TopologyReplicationConfig::new("tenant-a", "hq:west", "branch-main", trusted_keys);

    // Signed for a DIFFERENT tenant/org pair whose colon-joined
    // canonical payload is identical to this terminal's scope.
    let signed_elsewhere = create_signed_remote_revision(
        "branch-main",
        "tenant-a:hq",
        "west",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    let diagram = signed_elsewhere.diagram.as_deref().unwrap();
    assert_eq!(
        canonical_topology_revision_payload("tenant-a:hq", "west", "branch-main", 1, None, diagram,),
        canonical_topology_revision_payload("tenant-a", "hq:west", "branch-main", 1, None, diagram,),
        "precondition: the two scopes share one canonical payload"
    );

    let mut transplanted = signed_elsewhere.clone();
    transplanted.tenant_id = "tenant-a".to_string();
    transplanted.org_id = "hq:west".to_string();

    let mut conn = fresh_conn();
    let err = apply_single_replicated_revision(&mut conn, &transplanted, &config)
        .expect_err("delimiter-repartitioned signature must not transplant across scopes");
    assert!(
        matches!(err, TopologyReplicationError::InvalidTopology { .. }),
        "expected InvalidTopology refusal, got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0,
        "refusal must not advance the watermark"
    );

    // The branch field is part of the same ambiguous join: a
    // delimiter-bearing branch refuses even when signed for exactly
    // this terminal's scope.
    let trusted_keys = TrustedKeyRegistry::new().with_key(TEST_KEY_ID, TEST_KEY.to_vec());
    let branch_config =
        TopologyReplicationConfig::new("tenant-a", "org-hq", "branch:main", trusted_keys);
    let signed_for_branch = create_signed_remote_revision(
        "branch:main",
        "tenant-a",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    let err = apply_single_replicated_revision(&mut conn, &signed_for_branch, &branch_config)
        .expect_err("delimiter-bearing branch_id must refuse whole");
    assert!(
        matches!(err, TopologyReplicationError::InvalidTopology { .. }),
        "expected InvalidTopology refusal, got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch:main").unwrap(),
        0,
        "refusal must not advance the watermark"
    );
}

#[test]
fn watermark_clamps_a_negative_stored_revision_to_zero() {
    // Manual-mutant survivor (2026-12-31, Agent #3): dropping the
    // `.max(0)` clamp passed the suite. A corrupt/legacy negative
    // revision cast straight to u64 becomes a near-infinite
    // watermark, and every legitimate remote revision then reads
    // as already-applied and is skipped forever.
    let conn = fresh_conn();
    conn.execute(
        "INSERT INTO topology_revisions
            (id, branch_id, revision, contract_schema_version, published_at, published_by)
         VALUES ('neg-1', 'branch-main', -5, 2, '2026-01-01T00:00:00Z', 'tester')",
        [],
    )
    .unwrap();
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0
    );
    // A branch with no rows at all is also zero, not an error.
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-other").unwrap(),
        0
    );
}

#[test]
fn replicated_apply_replaces_the_runtime_plan_with_the_new_diagram() {
    // Twin asymmetry: the local save writes diagram + compiled
    // runtime plan + revision row in one transaction, and the KDS /
    // stock-routing consumers read ONLY the runtime plan. A
    // replicated apply that writes the diagram and revision row but
    // leaves a stale (or missing) runtime plan routes sales by the
    // previous topology while the diagram claims the new one.
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let setting_key = topology_setting_key(Some("branch-main")).unwrap();
    let runtime_key = crate::persistence::topology_runtime_setting_key(&setting_key).unwrap();
    kasirmu_core::Settings::set(
        &conn,
        &runtime_key,
        r#"{"schema_version":1,"branch_id":"branch-main","routes":[{"wire_id":"stale","source_instance_id":"pos-1","target_instance_id":"old-kds","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic","target_node_kind":"workspace"}]}"#,
    )
    .unwrap();

    let envelope = json!({
        "schema_version": 1,
        "revision": 1,
        "nodes": [
            {"id": "branch", "type": "branch-location", "name": "Main Branch",
             "store_profile_id": "branch-main"},
            {"id": "pos-1", "type": "workspace", "name": "Register 1",
             "metadata": {"typeKey": "restaurant-pos"}},
            {"id": "kds-1", "type": "workspace", "name": "Kitchen",
             "metadata": {"typeKey": "kds"}}
        ],
        "wires": [
            {"id": "wire-loc", "from_node_id": "branch", "to_node_id": "pos-1",
             "direction": "one-way", "from_port_id": "location-out",
             "to_port_id": "location-in", "relationship_type": "location"},
            {"id": "wire-op", "from_node_id": "pos-1", "to_node_id": "kds-1",
             "direction": "one-way", "from_port_id": "operation-out",
             "to_port_id": "operation-in", "relationship_type": "generic"}
        ]
    });
    let diagram = serde_json::to_string(&envelope).unwrap();
    let mut rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    rev1.signature = Some(sign_topology_revision_payload(
        TEST_KEY,
        &canonical_topology_revision_payload(
            "tenant-1",
            "org-hq",
            "branch-main",
            1,
            None,
            &diagram,
        ),
    ));
    rev1.diagram = Some(diagram);
    rev1.node_count = 3;
    rev1.wire_count = 2;

    let outcome = apply_single_replicated_revision(&mut conn, &rev1, &config).unwrap();
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });

    let plan_raw = kasirmu_core::Settings::get(&conn, &runtime_key)
        .unwrap()
        .expect("runtime plan must exist after replicated apply");
    let plan: Value = serde_json::from_str(&plan_raw).unwrap();
    assert_eq!(plan["branch_id"], "branch-main");
    let routes = plan["routes"].as_array().unwrap();
    assert_eq!(routes.len(), 1, "stale route must be replaced: {plan}");
    assert_eq!(routes[0]["wire_id"], "wire-op");
    assert_eq!(routes[0]["source_instance_id"], "pos-1");
    assert_eq!(routes[0]["target_instance_id"], "kds-1");
}

// A revision pinned on the server is a known-good graph the retention
// sweep must never deflate (ADR #46 section 4). The pull payload carries
// `pinned`, but the apply insert hardcoded `pinned = 0`, so the local
// sweep could null the diagram of a remotely pinned revision and the
// known-good snapshot stopped being restorable on this terminal.
#[test]
fn remotely_pinned_revision_survives_local_retention_sweep() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let mut rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    rev1.pinned = true;

    let outcome = apply_single_replicated_revision(&mut conn, &rev1, &config)
        .expect("valid pinned revision apply must succeed");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });

    let pinned: i64 = conn
        .query_row(
            "SELECT pinned FROM topology_revisions WHERE branch_id = 'branch-main' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned, 1, "remote pin must be stored on apply");

    // Even a zero keep-budget sweep must leave a pinned diagram intact.
    let deflated = crate::revisions::cleanup_old_topology_revisions(&conn, 0).unwrap();
    assert_eq!(deflated, 0, "pinned revision must not deflate");
    let diagram: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE branch_id = 'branch-main' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(diagram.is_some(), "pinned diagram must stay restorable");

    // The converse: an unpinned replicated revision still lands
    // unpinned and deflates under the same zero-budget sweep, so
    // honouring the remote pin cannot degenerate into pinning all.
    let rev2 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        2,
        Some(1),
        TEST_KEY_ID,
        TEST_KEY,
    );
    assert!(!rev2.pinned);
    let outcome = apply_single_replicated_revision(&mut conn, &rev2, &config)
        .expect("valid unpinned revision apply must succeed");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 2 });
    let deflated = crate::revisions::cleanup_old_topology_revisions(&conn, 0).unwrap();
    assert_eq!(deflated, 1, "only the unpinned revision deflates");
    let (pinned_diagram, unpinned_diagram): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT (SELECT diagram FROM topology_revisions WHERE branch_id = 'branch-main' AND revision = 1),
                    (SELECT diagram FROM topology_revisions WHERE branch_id = 'branch-main' AND revision = 2)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(
        pinned_diagram.is_some(),
        "pinned diagram survives both sweeps"
    );
    assert!(unpinned_diagram.is_none(), "unpinned diagram deflated");
}

// The transport contract promises revisions strictly greater than the
// watermark; it does not promise delivery order (the pull endpoint
// orders today, a proxy or a future transport may not). Applying in
// arrival order turns a permuted-but-complete batch into a permanent
// stall: the first item gaps against the watermark, the cycle refuses
// whole, and every retry fetches the same permutation and refuses
// again while the terminal stays on a stale topology forever. The
// cycle must apply in revision order (I4 is the client's invariant,
// not the transport's), while a batch with a genuinely missing
// revision still gaps at the missing number.
#[tokio::test]
async fn permuted_pull_batch_applies_in_revision_order_and_true_gap_still_refuses() {
    let config = test_config("branch-main", "tenant-1");
    let mut conn = fresh_conn();
    let permuted = S21dTransport {
        revisions: vec![
            s21d_rev(3, Some(2)),
            s21d_rev(1, None),
            s21d_rev(2, Some(1)),
        ],
        unauthorized: false,
    };
    let report = run_topology_replication(&mut conn, &permuted, &config)
        .await
        .expect("a permuted but complete batch must apply in revision order");
    assert_eq!(report.pulled_count, 3);
    assert_eq!(report.applied_count, 3);
    assert_eq!(report.skipped_count, 0);
    assert_eq!(report.initial_watermark, 0);
    assert_eq!(report.final_watermark, 3);

    // A duplicate inside a permuted batch still skips idempotently:
    // ordering must not turn a replay into a second apply or a refusal.
    let mut conn = fresh_conn();
    let with_duplicate = S21dTransport {
        revisions: vec![
            s21d_rev(2, Some(1)),
            s21d_rev(1, None),
            s21d_rev(2, Some(1)),
        ],
        unauthorized: false,
    };
    let report = run_topology_replication(&mut conn, &with_duplicate, &config)
        .await
        .expect("a permuted batch with a duplicate must complete");
    assert_eq!(report.applied_count, 2);
    assert_eq!(report.skipped_count, 1);
    assert_eq!(report.final_watermark, 2);

    // Sorting must not mask a genuinely missing revision: revision 2
    // is absent, so the cycle applies the prefix it can prove and
    // gaps at exactly the missing number.
    let mut conn = fresh_conn();
    let gapped = S21dTransport {
        revisions: vec![s21d_rev(3, Some(2)), s21d_rev(1, None)],
        unauthorized: false,
    };
    let err = run_topology_replication(&mut conn, &gapped, &config)
        .await
        .expect_err("a batch missing revision 2 must refuse");
    assert!(
        matches!(
            err,
            TopologyReplicationError::ConcurrencyGap {
                expected: 2,
                received: 3
            }
        ),
        "got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        1,
        "the provable prefix stays applied, the gap stops the cycle"
    );
}

// A pin set on the server after this terminal first applied the
// revision arrives, if it arrives at all, on a duplicate replay:
// the first apply landed unpinned, so honouring the pin only on
// first apply leaves the row sweepable and the retention sweep
// deflates a revision the server marked known-good. Replay must
// converge with first-apply-pinned state (I4), in the fail-safe
// direction only: a pinned duplicate sets the pin, an unpinned
// duplicate never clears a pin already stored (it may be a local
// pin, and the flag is unsigned outer metadata).
#[test]
fn pinned_duplicate_replay_sets_pin_and_unpinned_replay_never_clears_it() {
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    assert!(!rev1.pinned);
    let outcome = apply_single_replicated_revision(&mut conn, &rev1, &config)
        .expect("valid unpinned revision apply must succeed");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });

    // Same signed content, now pinned on the server: duplicate skip,
    // but the pin must land on the stored row.
    let mut pinned_replay = rev1.clone();
    pinned_replay.pinned = true;
    let outcome = apply_single_replicated_revision(&mut conn, &pinned_replay, &config)
        .expect("pinned duplicate replay must skip, not refuse");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );
    let pinned: i64 = conn
        .query_row(
            "SELECT pinned FROM topology_revisions WHERE branch_id = 'branch-main' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned, 1, "remote pin on a duplicate replay must be stored");

    // The stored pin protects the diagram from a zero-budget sweep.
    let deflated = crate::revisions::cleanup_old_topology_revisions(&conn, 0).unwrap();
    assert_eq!(deflated, 0, "pin learned on replay must not deflate");
    let diagram: Option<String> = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE branch_id = 'branch-main' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(diagram.is_some(), "pinned diagram must stay restorable");

    // An unpinned duplicate afterwards must not clear the pin.
    let outcome = apply_single_replicated_revision(&mut conn, &rev1, &config)
        .expect("unpinned duplicate replay must skip, not refuse");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );
    let pinned: i64 = conn
        .query_row(
            "SELECT pinned FROM topology_revisions WHERE branch_id = 'branch-main' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pinned, 1, "unpinned replay must never clear a stored pin");
}

// The contract axis is unsigned outer metadata: the canonical payload
// signs tenant/org/branch/revision/base/diagram only, so a mutated or
// future-producer `contract_schema_version` keeps a valid signature.
// Applying a revision minted under a contract this terminal does not
// understand (or a non-positive version no producer mints) would route
// sales by semantics the semantic validator never promised to check,
// then stamp the row with the local contract version. Refuse whole
// outside 1..=current; an older in-range version still applies so a
// terminal upgraded ahead of the cloud can catch up on old rows.
#[test]
fn replicated_revision_with_unknown_contract_version_refuses_whole() {
    let current = kasirmu_core::topology::TOPOLOGY_CONTRACT_SCHEMA_VERSION as i64;
    for bad in [0, -1, current + 1, i64::MAX] {
        let mut conn = fresh_conn();
        let config = test_config("branch-main", "tenant-1");
        let mut rev1 = create_signed_remote_revision(
            "branch-main",
            "tenant-1",
            "org-hq",
            1,
            None,
            TEST_KEY_ID,
            TEST_KEY,
        );
        rev1.contract_schema_version = bad;
        let err = apply_single_replicated_revision(&mut conn, &rev1, &config)
            .expect_err("unknown contract version must refuse whole");
        assert!(
            matches!(
                err,
                TopologyReplicationError::InvalidTopology { revision: 1, .. }
            ),
            "contract {bad}: got {err:?}"
        );
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "contract {bad}: refused revision must not advance the watermark"
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "contract {bad}: no revision row may be stored");
    }

    // Boundary: the oldest producer version still applies.
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let mut rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    rev1.contract_schema_version = 1;
    let outcome = apply_single_replicated_revision(&mut conn, &rev1, &config)
        .expect("in-range older contract version must still apply");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
}

// The registry holds the HMAC secrets that authenticate replicated
// topology revisions: anyone holding the material can sign a forged
// revision this terminal will apply. Secret-bearing types get a
// redacted hand-written Debug (owner ruling), so neither the registry
// nor the config that embeds it may print key bytes in any form,
// while key ids stay visible for rotation diagnosis.
#[test]
fn trusted_key_registry_debug_never_prints_key_material() {
    let registry = TrustedKeyRegistry::new().with_key(TEST_KEY_ID, TEST_KEY.to_vec());
    let config = TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry);
    for rendered in [format!("{:?}", config.trusted_keys), format!("{config:?}")] {
        assert!(
            !rendered.contains("secret-topology-signing-key"),
            "key material leaked as text: {rendered}"
        );
        assert!(
            !rendered.contains("115, 101, 99, 114, 101, 116"),
            "key material leaked as bytes: {rendered}"
        );
        assert!(
            rendered.contains(TEST_KEY_ID),
            "key id must stay diagnosable: {rendered}"
        );
        assert!(
            rendered.contains("<redacted>"),
            "redaction must be explicit: {rendered}"
        );
    }
}

// An empty HMAC key is a publicly known key: anyone can sign with
// b"" and the signature verifies. If a config loader ever registers
// empty material (unset secret read as empty bytes, a rotation that
// overwrites a good key with nothing), the trust boundary must fail
// closed instead of authenticating forged revisions. Refusal is
// UntrustedKeyId, the same verdict as a key that was never
// registered: empty material is not a key.
#[test]
fn empty_trusted_key_material_never_verifies() {
    let forged = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        b"",
    );

    // Registered empty from the start.
    let registry = TrustedKeyRegistry::new().with_key(TEST_KEY_ID, Vec::new());
    let config = TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry);
    match verify_remote_topology_revision(&forged, &config) {
        Err(TopologyReplicationError::UntrustedKeyId(key_id)) => {
            assert_eq!(key_id, TEST_KEY_ID)
        }
        other => panic!("empty trusted key must refuse as untrusted, got {other:?}"),
    }

    // A rotation overwriting a good key with empty material must not
    // leave the empty key trusted either.
    let mut registry = TrustedKeyRegistry::new().with_key(TEST_KEY_ID, TEST_KEY.to_vec());
    registry.add_key(TEST_KEY_ID, Vec::new());
    let config = TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry);
    match verify_remote_topology_revision(&forged, &config) {
        Err(TopologyReplicationError::UntrustedKeyId(key_id)) => {
            assert_eq!(key_id, TEST_KEY_ID)
        }
        other => panic!("rotated-to-empty trusted key must refuse as untrusted, got {other:?}"),
    }

    // Positive control: the same fixture signed with the real key
    // under the real registry still verifies, so the refusals above
    // are about the empty material, not a broken fixture.
    let genuine = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    assert!(
        verify_remote_topology_revision(&genuine, &test_config("branch-main", "tenant-1")).is_ok()
    );
}

// Revision numbers are minted from 1: 0 is the "nothing applied"
// watermark sentinel and a negative number is one no producer mints.
// Yet revision 0 fell into the duplicate shortcut on a fresh
// terminal (0 <= watermark 0) and reported SkippedDuplicate success
// with no signature check at all, and a validly signed revision-0
// envelope passed verify_remote_topology_revision whole -- a
// wrong-success on the replication trust boundary that a transport
// or producer bug can mint, and that the replication report counts
// as a healthy skip. Negative revisions refused only as a
// misleading ConcurrencyGap via the `as u64` wrap. Both doors must
// refuse revision < 1 whole as InvalidTopology, before idempotence.
#[test]
fn revision_below_one_refuses_at_apply_and_verify_doors() {
    let config = test_config("branch-main", "tenant-1");

    for bad_revision in [0, -3] {
        // Signed correctly, so only the revision number is wrong.
        let signed = create_signed_remote_revision(
            "branch-main",
            "tenant-1",
            "org-hq",
            bad_revision,
            None,
            TEST_KEY_ID,
            TEST_KEY,
        );
        match verify_remote_topology_revision(&signed, &config) {
            Err(TopologyReplicationError::InvalidTopology { revision, .. }) => {
                assert_eq!(revision, bad_revision)
            }
            other => panic!(
                "verify must refuse revision {bad_revision} as InvalidTopology, got {other:?}"
            ),
        }

        // Even unsigned, apply must refuse -- never a duplicate skip.
        let mut unsigned = signed.clone();
        unsigned.key_id = None;
        unsigned.signature = None;
        unsigned.pinned = true;
        let mut conn = fresh_conn();
        match apply_single_replicated_revision(&mut conn, &unsigned, &config) {
            Err(TopologyReplicationError::InvalidTopology { revision, .. }) => {
                assert_eq!(revision, bad_revision)
            }
            other => panic!(
                "apply must refuse revision {bad_revision} as InvalidTopology, got {other:?}"
            ),
        }
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "refused revision {bad_revision} must not move the watermark"
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "refused revision {bad_revision} wrote a row");
    }

    // Positive control: revision 1, the first mintable number, still
    // verifies, so the refusals above are about the number itself.
    let genuine = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    assert!(verify_remote_topology_revision(&genuine, &config).is_ok());
}

// Empty key_id is the absent sentinel, not an identity: every
// revision-row reader maps a stored "" key_id to None (non_empty),
// so a revision applied under Some("") persists with no recorded
// provenance, and the deflated-row divergence proof -- which needs
// a non-empty stored key_id to compare signatures -- is disabled
// for it. Yet verify only refused a missing (None) key_id and
// empty key *material*: a registry holding the secret under ""
// (an unset key-id config value loaded beside a real secret)
// authenticated a revision citing "", the twin of the empty-key
// hole. Empty must refuse as MissingKeyId at both doors, whole,
// before anything is stored.
#[test]
fn empty_key_id_refuses_at_apply_and_verify_doors() {
    let registry = TrustedKeyRegistry::new().with_key("", TEST_KEY.to_vec());
    let config = TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry);
    // Signed correctly under the secret registered to "", so only
    // the empty identity is wrong.
    let signed =
        create_signed_remote_revision("branch-main", "tenant-1", "org-hq", 1, None, "", TEST_KEY);
    match verify_remote_topology_revision(&signed, &config) {
        Err(TopologyReplicationError::MissingKeyId(revision)) => assert_eq!(revision, 1),
        other => panic!("verify must refuse empty key_id as MissingKeyId, got {other:?}"),
    }

    let mut conn = fresh_conn();
    match apply_single_replicated_revision(&mut conn, &signed, &config) {
        Err(TopologyReplicationError::MissingKeyId(revision)) => assert_eq!(revision, 1),
        other => panic!("apply must refuse empty key_id as MissingKeyId, got {other:?}"),
    }
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0,
        "refused empty-key_id revision must not move the watermark"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "refused empty-key_id revision wrote a row");

    // Positive control: the same secret under a real key_id still
    // verifies and applies, so the refusal is about the empty
    // identity, not the secret or the fixture.
    let genuine = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    let config = test_config("branch-main", "tenant-1");
    assert!(verify_remote_topology_revision(&genuine, &config).is_ok());
    assert!(matches!(
        apply_single_replicated_revision(&mut conn, &genuine, &config),
        Ok(RevisionApplyOutcome::Applied { revision: 1 })
    ));
}

// Inexact key_id is the empty-key_id twin one spelling over: a
// whitespace-only or padded identity is not producer-canonical
// (the unsigned-attribution gate already demands that of actor /
// published_by), yet a registry holding the secret under that exact
// spelling -- a config value one loader trimmed and another did
// not -- authenticated it and stored the inexact spelling as the
// revision provenance. Worse, on a deflated duplicate the
// divergence proof compares key_id exactly, so a divergent signed
// replay citing the padded twin of the stored key_id skipped as
// an idempotent duplicate instead of refusing. Present-but-inexact
// must refuse as MissingKeyId at verify, at apply, and before the
// duplicate shortcut; absent (None) keeps its existing meaning.
#[test]
fn inexact_key_id_refuses_at_verify_apply_and_duplicate_doors() {
    for inexact in ["   ", " key-2026-v1 ", "key-2026-v1\t", "\u{200b}\u{feff}"] {
        let registry = TrustedKeyRegistry::new().with_key(inexact, TEST_KEY.to_vec());
        let config = TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry);
        let signed = create_signed_remote_revision(
            "branch-main",
            "tenant-1",
            "org-hq",
            1,
            None,
            inexact,
            TEST_KEY,
        );
        match verify_remote_topology_revision(&signed, &config) {
            Err(TopologyReplicationError::MissingKeyId(revision)) => {
                assert_eq!(revision, 1)
            }
            other => panic!("verify must refuse inexact key_id {inexact:?}, got {other:?}"),
        }
        let mut conn = fresh_conn();
        match apply_single_replicated_revision(&mut conn, &signed, &config) {
            Err(TopologyReplicationError::MissingKeyId(revision)) => {
                assert_eq!(revision, 1)
            }
            other => panic!("apply must refuse inexact key_id {inexact:?}, got {other:?}"),
        }
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "refused inexact-key_id revision must not move the watermark"
        );
    }

    // Duplicate door: apply the genuine revision, deflate its
    // diagram, then replay a divergent signed envelope at the same
    // number citing the padded twin of the stored key_id (same
    // secret registered under both spellings). The exact-match
    // divergence proof cannot see it as the same key, so only the
    // inexact-identity refusal stops a silent SkippedDuplicate.
    let mut conn = fresh_conn();
    let config = test_config("branch-main", "tenant-1");
    let genuine = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    assert!(matches!(
        apply_single_replicated_revision(&mut conn, &genuine, &config),
        Ok(RevisionApplyOutcome::Applied { revision: 1 })
    ));
    conn.execute(
        "UPDATE topology_revisions SET diagram = NULL WHERE branch_id = 'branch-main'",
        [],
    )
    .unwrap();
    let mut divergent = genuine.clone();
    let diagram = divergent
        .diagram
        .as_deref()
        .unwrap()
        .replace("Main Branch", "Divergent Branch");
    let canonical =
        canonical_topology_revision_payload("tenant-1", "org-hq", "branch-main", 1, None, &diagram);
    divergent.signature = Some(sign_topology_revision_payload(TEST_KEY, &canonical));
    divergent.diagram = Some(diagram);
    divergent.key_id = Some(format!(" {TEST_KEY_ID} "));
    let registry = TrustedKeyRegistry::new()
        .with_key(TEST_KEY_ID, TEST_KEY.to_vec())
        .with_key(format!(" {TEST_KEY_ID} "), TEST_KEY.to_vec());
    let config = TopologyReplicationConfig::new("tenant-1", "org-hq", "branch-main", registry);
    match apply_single_replicated_revision(&mut conn, &divergent, &config) {
        Err(TopologyReplicationError::MissingKeyId(revision)) => assert_eq!(revision, 1),
        other => panic!("padded-key divergent duplicate must refuse, not skip, got {other:?}"),
    }
}

// ── Concurrent duplicate apply (I4 under a real race) ─────────────────

/// Two terminals' replication cycles (or a cycle racing a local save)
/// applying the SAME revision concurrently: the loser must report the
/// idempotent `SkippedDuplicate`, never a raw UNIQUE-constraint
/// database error. The watermark read and the insert must be one
/// decision under the write lock (the save door already takes
/// `IMMEDIATE` for this TOCTOU shape); reading the watermark outside
/// the transaction lets both racers pass the duplicate check, and
/// the loser's insert then faults the whole replication cycle --
/// which a retry would report as a clean skip, so the error is pure
/// noise that can mask a real failure in the same cycle.
///
/// Forced, not hoped for: the rival connection stages the identical
/// revision row uncommitted under its write lock and releases it only
/// when the loser's busy handler reports the loser is BLOCKED on that
/// lock (bounded at the production 5 s busy_timeout, so a regression
/// that takes no lock before the watermark read fails here instead
/// of hanging or silently running after the rival's commit).
#[test]
fn concurrent_duplicate_apply_skips_instead_of_unique_constraint_error() {
    static LOSER_IS_WAITING: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    LOSER_IS_WAITING.store(false, std::sync::atomic::Ordering::SeqCst);
    static LOSER_WAITING_TX: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>> =
        std::sync::Mutex::new(None);
    fn note_loser_is_waiting(_attempts: i32) -> bool {
        if !LOSER_IS_WAITING.swap(true, std::sync::atomic::Ordering::SeqCst)
            && let Some(tx) = LOSER_WAITING_TX.lock().unwrap().as_ref()
        {
            let _ = tx.send(());
        }
        true
    }

    let dir = std::env::temp_dir().join(format!(
        "kasirmu-topology-replication-race-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("kasir.db");
    {
        let mut file_conn = Connection::open(&db_path).unwrap();
        {
            let template = fresh_conn();
            let backup = rusqlite::backup::Backup::new(&template, &mut file_conn).unwrap();
            backup
                .run_to_completion(10, std::time::Duration::from_millis(0), None)
                .unwrap();
        }
        file_conn
            .pragma_update(None, "journal_mode", "WAL")
            .unwrap();
    }

    let config = test_config("branch-main", "tenant-1");
    let rev1 = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (loser_waiting_tx, loser_waiting_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        let winner = rev1.clone();
        std::thread::spawn(move || {
            let mut conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            let tx = conn_b
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .unwrap();
            // The winner's row, exactly as its apply would store it.
            tx.execute(
                "INSERT INTO topology_revisions
                    (id, branch_id, tenant_id, revision, change_note, diagram,
                     workspace_creations, workspace_updates, workspace_archives,
                     node_count, wire_count, contract_schema_version,
                     pinned, published_at, published_by,
                     org_id, actor, key_id, signature, base_revision)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                         0, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                rusqlite::params![
                    winner.id,
                    winner.branch_id,
                    winner.tenant_id,
                    winner.revision,
                    winner.change_note,
                    winner.diagram,
                    winner.workspace_creations,
                    winner.workspace_updates,
                    winner.workspace_archives,
                    winner.node_count,
                    winner.wire_count,
                    winner.contract_schema_version,
                    winner.published_at,
                    winner.published_by,
                    winner.org_id,
                    winner.actor,
                    winner.key_id,
                    winner.signature,
                    winner.base_revision,
                ],
            )
            .unwrap();
            locked_tx.send(()).unwrap();
            let _ = loser_waiting_rx.recv_timeout(std::time::Duration::from_secs(5));
            tx.commit().unwrap();
        })
    };
    locked_rx.recv().unwrap();

    let mut conn_a = Connection::open(&db_path).unwrap();
    conn_a.pragma_update(None, "busy_timeout", "5000").unwrap();
    // rusqlite's `busy_handler` takes a function pointer, so it
    // reports through a static mailbox instead of capturing.
    LOSER_WAITING_TX.lock().unwrap().replace(loser_waiting_tx);
    conn_a.busy_handler(Some(note_loser_is_waiting)).unwrap();
    let outcome = apply_single_replicated_revision(&mut conn_a, &rev1, &config);
    rival.join().unwrap();

    assert!(
        LOSER_IS_WAITING.load(std::sync::atomic::Ordering::SeqCst),
        "the losing apply must have BLOCKED on the winner's write lock; \
         it never entered the race window"
    );
    assert_eq!(
        outcome.expect("concurrent duplicate apply must not error"),
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 },
        "the loser of a concurrent duplicate apply is an idempotent skip (I4)"
    );
    let rows: i64 = conn_a
        .query_row(
            "SELECT COUNT(*) FROM topology_revisions WHERE branch_id = 'branch-main'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1, "exactly the winner's revision row survives");
    assert_eq!(
        get_local_topology_watermark(&conn_a, "branch-main").unwrap(),
        1
    );
    drop(conn_a); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uppercase_signature_hex_refuses_first_apply_and_never_false_conflicts_a_deflated_row() {
    // The producer mints signatures with `hex::encode`, whose
    // spelling is lowercase, and the apply door stores the
    // signature verbatim. `hex::decode` also accepts the uppercase
    // spelling of the same HMAC bytes, so a mutated transport copy
    // carrying uppercase hex verified whole and poisoned the
    // immutable row with a non-canonical signature. Once that row
    // deflated, the duplicate divergence proof compared signature
    // STRINGS under the same key: the legitimate lowercase replay
    // of the identical revision then read as different content and
    // refused as a conflict forever, instead of the idempotent
    // skip I4 promises. Refuse the non-canonical spelling whole at
    // verify (watermark unmoved, legitimate revision still
    // applies), and judge the deflated proof on hex content, not
    // case, so a row stored before the gate still replays.
    let config = test_config("branch-main", "tenant-1");
    let legitimate = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );
    let canonical = legitimate.signature.clone().unwrap();
    let uppercase = canonical.to_uppercase();
    assert_ne!(
        uppercase, canonical,
        "precondition: the fixture signature carries hex letters"
    );

    // First apply of the uppercase spelling refuses whole.
    let mut conn = fresh_conn();
    let mut poisoned = legitimate.clone();
    poisoned.signature = Some(uppercase.clone());
    let err = apply_single_replicated_revision(&mut conn, &poisoned, &config)
        .expect_err("uppercase signature hex is not the producer-canonical spelling");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidSignature { revision: 1, .. }
        ),
        "expected InvalidSignature refusal, got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0,
        "refusal must not advance the watermark"
    );

    // The legitimate lowercase revision still applies, and its
    // stored signature is the canonical spelling.
    let outcome = apply_single_replicated_revision(&mut conn, &legitimate, &config)
        .expect("legitimate revision must still apply");
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
    let stored: String = conn
        .query_row(
            "SELECT signature FROM topology_revisions \
             WHERE branch_id = 'branch-main' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, canonical);

    // A row stored with the uppercase spelling before the gate
    // (simulated by rewriting the stored signature), once
    // deflated, must still recognise the legitimate replay as the
    // same content: hex case is spelling, not a different diagram.
    conn.execute(
        "UPDATE topology_revisions SET signature = ?1, diagram = NULL \
         WHERE branch_id = 'branch-main' AND revision = 1",
        rusqlite::params![uppercase],
    )
    .unwrap();
    let outcome = apply_single_replicated_revision(&mut conn, &legitimate, &config)
        .expect("legitimate replay against a deflated uppercase-signed row must skip");
    assert_eq!(
        outcome,
        RevisionApplyOutcome::SkippedDuplicate { revision: 1 }
    );
}

/// The replication watermark keys on exact branch identity, not on
/// whatever collation a rebuilt/restored `topology_revisions` table
/// declares: under `COLLATE NOCASE` another branch's higher revision
/// would otherwise raise this branch's watermark, so its next signed
/// revision reads as a duplicate/gap and replication wedges. The
/// exact spelling still reads its own watermark on the same schema.
#[test]
fn watermark_matches_branch_identity_exactly_not_by_column_collation() {
    let conn = fresh_conn();
    conn.execute_batch(
        "DROP TABLE topology_revisions;
         CREATE TABLE topology_revisions (
             id TEXT PRIMARY KEY,
             branch_id TEXT NOT NULL DEFAULT '' COLLATE NOCASE,
             revision INTEGER NOT NULL,
             UNIQUE (branch_id, revision)
         );
         INSERT INTO topology_revisions (id, branch_id, revision)
             VALUES ('row-1', 'branch-case', 5);",
    )
    .unwrap();

    assert_eq!(
        get_local_topology_watermark(&conn, "BRANCH-CASE").unwrap(),
        0,
        "case-variant branch must not inherit another branch's watermark"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-case").unwrap(),
        5
    );
}

/// The editor load door keys every node and wire by `id` and
/// refuses a stored diagram whose elements carry none
/// (`validate_load_shape`); the semantic gate only judges ids
/// that are PRESENT, so a signed diagram with an id-less (or
/// non-object) extra node, or an id-less wire, verified whole,
/// applied, and advanced the watermark -- after which the live
/// diagram could no longer load in the editor and the corrected
/// revision at the same number could only diverge. Refuse whole
/// at verify, leaving the watermark unmoved so the legitimate
/// revision still applies.
#[test]
fn id_less_diagram_element_refuses_instead_of_bricking_the_live_diagram() {
    let config = test_config("branch-main", "tenant-1");
    let legitimate = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    // Each variant is the legitimate signed diagram with one
    // element the load door cannot key, re-signed so the
    // signature itself is valid.
    type DiagramMutation = Box<dyn Fn(&mut Value)>;
    let variants: Vec<(&str, DiagramMutation)> = vec![
        (
            "node without id",
            Box::new(|envelope: &mut Value| {
                envelope["nodes"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"type": "hardware", "name": "Printer"}));
            }),
        ),
        (
            "non-object node",
            Box::new(|envelope: &mut Value| {
                envelope["nodes"].as_array_mut().unwrap().push(json!(42));
            }),
        ),
        (
            "wire without id",
            Box::new(|envelope: &mut Value| {
                envelope["wires"][0].as_object_mut().unwrap().remove("id");
            }),
        ),
    ];

    for (label, mutate) in variants {
        let mut poisoned = legitimate.clone();
        let mut envelope: Value =
            serde_json::from_str(poisoned.diagram.as_deref().unwrap()).unwrap();
        mutate(&mut envelope);
        let diagram = serde_json::to_string(&envelope).unwrap();
        poisoned.signature = Some(sign_topology_revision_payload(
            TEST_KEY,
            &canonical_topology_revision_payload(
                "tenant-1",
                "org-hq",
                "branch-main",
                1,
                None,
                &diagram,
            ),
        ));
        poisoned.diagram = Some(diagram);

        let mut conn = fresh_conn();
        let err = apply_single_replicated_revision(&mut conn, &poisoned, &config)
            .expect_err(&format!("{label}: id-less element must refuse whole"));
        assert!(
            matches!(
                err,
                TopologyReplicationError::InvalidTopology { revision: 1, .. }
            ),
            "{label}: expected InvalidTopology refusal, got {err:?}"
        );
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "{label}: refusal must not advance the watermark"
        );

        let outcome = apply_single_replicated_revision(&mut conn, &legitimate, &config)
            .unwrap_or_else(|e| panic!("{label}: legitimate revision must still apply: {e:?}"));
        assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
    }
}

/// The local Apply door is the strict semantic boundary
/// (`validate_apply_gate` refuses `semantic-contract-required`):
/// a legacy geometric payload stays readable by the low-level
/// load helpers but must not publish. The replication door ran
/// only `validate_semantic_json`, which deliberately returns Ok
/// for a graph with no semantic fields, and its branch-profile
/// check skipped when no profile resolved -- so a validly signed
/// empty or legacy geometric envelope applied whole, overwrote
/// the live diagram and its runtime plan (routing by nothing),
/// and advanced the watermark past the corrected revision at the
/// same number. No legitimate producer mints such a revision:
/// Apply cannot, and web authoring is semantic by construction.
/// Refuse whole at verify, leaving the watermark unmoved.
#[test]
fn non_semantic_diagram_refuses_instead_of_wiping_the_live_topology() {
    let config = test_config("branch-main", "tenant-1");
    let legitimate = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    let variants: Vec<(&str, Value)> = vec![
        (
            "empty diagram",
            json!({
                "schema_version": 1,
                "revision": 1,
                "nodes": [],
                "wires": []
            }),
        ),
        (
            "legacy geometric diagram",
            json!({
                "schema_version": 1,
                "revision": 1,
                "nodes": [
                    {"id": "store-1", "type": "store", "name": "Main", "x": 0, "y": 0},
                    {"id": "pos-1", "type": "workspace", "name": "Register 1", "x": 10, "y": 0}
                ],
                "wires": [
                    {
                        "id": "wire-1",
                        "from_node_id": "store-1",
                        "to_node_id": "pos-1",
                        "direction": "one-way",
                        "from_port": "right",
                        "to_port": "left"
                    }
                ]
            }),
        ),
    ];

    for (label, envelope) in variants {
        let mut poisoned = legitimate.clone();
        let diagram = serde_json::to_string(&envelope).unwrap();
        poisoned.signature = Some(sign_topology_revision_payload(
            TEST_KEY,
            &canonical_topology_revision_payload(
                "tenant-1",
                "org-hq",
                "branch-main",
                1,
                None,
                &diagram,
            ),
        ));
        poisoned.diagram = Some(diagram);

        let mut conn = fresh_conn();
        let err = apply_single_replicated_revision(&mut conn, &poisoned, &config)
            .expect_err(&format!("{label}: non-semantic diagram must refuse whole"));
        assert!(
            matches!(
                err,
                TopologyReplicationError::InvalidTopology { revision: 1, .. }
            ),
            "{label}: expected InvalidTopology refusal, got {err:?}"
        );
        assert_eq!(
            get_local_topology_watermark(&conn, "branch-main").unwrap(),
            0,
            "{label}: refusal must not advance the watermark"
        );
        let setting_key = topology_setting_key(Some("branch-main")).unwrap();
        assert!(
            kasirmu_core::Settings::get(&conn, &setting_key)
                .unwrap()
                .is_none(),
            "{label}: refusal must not write the live diagram"
        );

        let outcome = apply_single_replicated_revision(&mut conn, &legitimate, &config)
            .unwrap_or_else(|e| panic!("{label}: legitimate revision must still apply: {e:?}"));
        assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
    }
}

/// Structural twin of the local Apply/save doors
/// (`validate_diagram_payloads` refuses `duplicate wire id`): the
/// replication verify ran the load-shape gate (every wire carries
/// an id) and the semantic gate (duplicate NODE ids, unknown
/// endpoints, duplicate location wires), but nothing checked
/// wire-id uniqueness. A validly signed semantic diagram whose
/// location wire and operation wire share one id applied whole:
/// the editor keys wires by id, so one wire shadows the other on
/// load and the next local save silently drops a route, and the
/// runtime plan carries two routes under one `wire_id`. No
/// legitimate producer mints duplicate wire ids -- Apply and
/// save both refuse them. Refuse whole at verify, watermark
/// unmoved, legitimate revision at the same number still applies.
#[test]
fn duplicate_wire_id_refuses_instead_of_shadowing_a_route() {
    let config = test_config("branch-main", "tenant-1");
    let legitimate = create_signed_remote_revision(
        "branch-main",
        "tenant-1",
        "org-hq",
        1,
        None,
        TEST_KEY_ID,
        TEST_KEY,
    );

    let envelope = json!({
        "schema_version": 1,
        "revision": 1,
        "nodes": [
            {"id": "branch", "type": "branch-location", "name": "Main Branch",
             "store_profile_id": "branch-main"},
            {"id": "pos-1", "type": "workspace", "name": "Register 1",
             "metadata": {"typeKey": "restaurant-pos"}},
            {"id": "kds-1", "type": "workspace", "name": "Kitchen",
             "metadata": {"typeKey": "kds"}}
        ],
        "wires": [
            {"id": "wire-1", "from_node_id": "branch", "to_node_id": "pos-1",
             "direction": "one-way", "from_port_id": "location-out",
             "to_port_id": "location-in", "relationship_type": "location"},
            {"id": "wire-1", "from_node_id": "pos-1", "to_node_id": "kds-1",
             "direction": "one-way", "from_port_id": "operation-out",
             "to_port_id": "operation-in", "relationship_type": "generic"}
        ]
    });
    let diagram = serde_json::to_string(&envelope).unwrap();
    let mut poisoned = legitimate.clone();
    poisoned.signature = Some(sign_topology_revision_payload(
        TEST_KEY,
        &canonical_topology_revision_payload(
            "tenant-1",
            "org-hq",
            "branch-main",
            1,
            None,
            &diagram,
        ),
    ));
    poisoned.diagram = Some(diagram);
    poisoned.node_count = 3;
    poisoned.wire_count = 2;

    let mut conn = fresh_conn();
    let err = apply_single_replicated_revision(&mut conn, &poisoned, &config)
        .expect_err("duplicate wire id must refuse whole");
    assert!(
        matches!(
            err,
            TopologyReplicationError::InvalidTopology { revision: 1, .. }
        ),
        "expected InvalidTopology refusal, got {err:?}"
    );
    assert_eq!(
        get_local_topology_watermark(&conn, "branch-main").unwrap(),
        0,
        "refusal must not advance the watermark"
    );
    let setting_key = topology_setting_key(Some("branch-main")).unwrap();
    assert!(
        kasirmu_core::Settings::get(&conn, &setting_key)
            .unwrap()
            .is_none(),
        "refusal must not write the live diagram"
    );

    let outcome = apply_single_replicated_revision(&mut conn, &legitimate, &config)
        .unwrap_or_else(|e| panic!("legitimate revision must still apply: {e:?}"));
    assert_eq!(outcome, RevisionApplyOutcome::Applied { revision: 1 });
}
