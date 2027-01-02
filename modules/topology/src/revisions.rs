//! Topology revision history (ADR #46): database-backed read/write of
//! `topology_revisions` rows, revision signing, pinning, retention
//! cleanup, and the Apply audit record.
//!
//! Apply already maintained a monotonic `revision` inside the graph
//! envelope, but it overwrote the previous envelope — a revision NUMBER
//! with no revision HISTORY. This module turns the number into rows.
//! The INSERT belongs in Apply's transaction: before it, a compensated
//! Apply leaves a row for a deploy that never happened; after commit, a
//! crash loses the row for an Apply that DID happen. The envelope write,
//! runtime-plan write, request ledger, and recovery-journal clear
//! already share one `IMMEDIATE` transaction; the revision insert joins
//! them, so history and current state commit or roll back together.
//!
//! The pure revision shapes and normalisation rules live in
//! `foundation::topology_revision`; this module re-exports them and
//! keeps every database-backed read/write beside its SQL. Moved from
//! `kasirmu_bridge::topology::revisions` (2026-12-28).

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::error::TopologyError;

// The pure revision shapes and normalisation rules live in
// `foundation::topology_revision`; this module re-exports them at the old
// path and keeps every database-backed read/write beside its SQL.
pub use foundation::topology_revision::{
    TOPOLOGY_CHANGE_NOTE_MAX_CHARS, TOPOLOGY_REVISION_RESTORABLE_KEEP, TopologyRevisionContext,
    TopologyRevisionGraph, TopologyRevisionLookup, TopologyRevisionPinResult,
    TopologyRevisionRowTuple, TopologyRevisionSummary, normalize_topology_revision_limit,
};

/// Tenant default, following the per-command-module convention in
/// `apps/desktop-tauri/src/commands/memo.rs:46` and
/// `apps/desktop-tauri/src/commands/legal_entities.rs:13-15`.
///
/// `topology_revisions.tenant_id` is stamped but the table is deliberately NOT
/// in `RLS_TABLES` yet — exactly where `memo_revisions` sits. Enabling RLS is a
/// policy decision the repo keeps separate from schema (ADR #46 §9).
const DEFAULT_TENANT_ID: &str = "default";

/// Whether `value` renders as blank despite a non-empty spelling:
/// every character is invisible (format characters judged through
/// the foundation blank seam, plus the bidi marks/controls that
/// seam omits). Any visible character makes it real text again.
/// Shared by the change-note canonical form below and the
/// replication unsigned-attribution gate, so the publish door and
/// the terminal judge blankness by one predicate.
pub(crate) fn renders_as_blank(value: &str) -> bool {
    value.chars().all(|c| {
        let mut buf = [0u8; 4];
        foundation::identity::is_blank_identity(c.encode_utf8(&mut buf))
            || matches!(
                c,
                '\u{061c}'
                    | '\u{200e}'
                    | '\u{200f}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2066}'..='\u{2069}'
            )
    })
}

/// Validate and normalise a merchant-supplied change note (ADR #46 §6);
/// pure body in `foundation::topology_revision`, plus the blank
/// canonical form: an invisible-only note renders as no note, so it
/// stores as the empty note -- never as a non-empty spelling the
/// replication door would refuse as non-canonical, and never as
/// blank-looking history a legitimate empty-note replay then
/// diverges from forever.
pub fn normalize_topology_change_note(raw: Option<&str>) -> Result<String, TopologyError> {
    let note = foundation::topology_revision::normalize_topology_change_note(raw)
        .map_err(TopologyError::from)?;
    if renders_as_blank(&note) {
        Ok(String::default())
    } else {
        Ok(note)
    }
}

// ── Reading history back ───────────────────────────────────────

/// An authority column's stored form: empty means absent. The insert
/// writes `""` for a missing key/signature (the columns are NOT NULL),
/// and every reader must agree that empty is absence, never a key
/// whose name happens to be blank.
fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

/// Exact boolean from a row integer (stored `pinned`, computed
/// `restorable`): refuse outside {0, 1} naming the field, on the
/// rusqlite channel the row mappers already use — the pin door maps
/// it to `TopologyError::Db` like every other row fault
/// (Boolean B slices 4-5).
fn exact_bool_row(
    field: &'static str,
    r: &rusqlite::Row<'_>,
    idx: usize,
) -> rusqlite::Result<bool> {
    foundation::boolean::exact(field, r.get(idx)?).map_err(|e| {
        rusqlite::Error::ToSqlConversionFailure(
            std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()).into(),
        )
    })
}

/// Map one `topology_revisions` row to its summary, in the SELECT
/// column order both listings share. One mapper, so the unscoped and
/// tenant/org-scoped histories cannot drift in shape or in which
/// corrupt column faults the listing.
fn summary_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TopologyRevisionSummary> {
    let key_id: String = r.get(14)?;
    let signature: String = r.get(15)?;
    Ok(TopologyRevisionSummary {
        revision: r.get(0)?,
        change_note: r.get(1)?,
        published_at: r.get(2)?,
        published_by: r.get(3)?,
        pinned: exact_bool_row("pinned", r, 4)?,
        node_count: r.get(5)?,
        wire_count: r.get(6)?,
        workspace_creations: r.get(7)?,
        workspace_updates: r.get(8)?,
        workspace_archives: r.get(9)?,
        contract_schema_version: r.get(10)?,
        restorable: exact_bool_row("restorable", r, 11)?,
        org_id: r.get(12)?,
        actor: r.get(13)?,
        key_id: non_empty(key_id),
        signature: non_empty(signature),
        base_revision: r.get(16)?,
    })
}

/// The summary SELECT both listings share. The column order is the
/// contract `summary_from_row` indexes by, so it lives in one place:
/// a column added to one listing but not the other would silently
/// shift every index after it in that listing alone.
const SUMMARY_SELECT: &str = "SELECT revision, change_note, published_at, published_by, pinned,
                node_count, wire_count, workspace_creations, workspace_updates,
                workspace_archives, contract_schema_version,
                (diagram IS NOT NULL) AS restorable,
                org_id, actor, key_id, signature, base_revision
         FROM topology_revisions";

/// Run one summary listing: prepare, map, collect. A corrupt row
/// faults the collect (see `summary_from_row`); it never yields a
/// partial history.
fn query_revision_summaries(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<TopologyRevisionSummary>, TopologyError> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params, summary_from_row)?;
    rows.collect::<Result<_, _>>().map_err(Into::into)
}

/// Read history newest-first for one branch. `branch_id` is `""` for the
/// unscoped legacy graph, matching the write path.
pub fn list_topology_revision_summaries(
    conn: &Connection,
    branch_id: &str,
    limit: u32,
) -> Result<Vec<TopologyRevisionSummary>, TopologyError> {
    query_revision_summaries(
        conn,
        &format!(
            "{SUMMARY_SELECT} WHERE branch_id = ?1 COLLATE BINARY \
             ORDER BY revision DESC LIMIT ?2"
        ),
        params![branch_id, limit as i64],
    )
}

/// Read history newest-first for one branch, strictly isolated by tenant and org.
///
/// Implements §4.1 / §7 T1 tenant and organization isolation.
pub fn list_topology_revision_summaries_scoped(
    conn: &Connection,
    branch_id: &str,
    tenant_id: &str,
    org_id: &str,
    limit: u32,
) -> Result<Vec<TopologyRevisionSummary>, TopologyError> {
    query_revision_summaries(
        conn,
        &format!(
            "{SUMMARY_SELECT} WHERE branch_id = ?1 COLLATE BINARY \
             AND tenant_id = ?2 COLLATE BINARY AND org_id = ?3 COLLATE BINARY \
             ORDER BY revision DESC LIMIT ?4"
        ),
        params![branch_id, tenant_id, org_id, limit as i64],
    )
}

/// Canonical payload string used for signing and verifying a topology revision (ADR-66).
pub fn canonical_topology_revision_payload(
    tenant_id: &str,
    org_id: &str,
    branch_id: &str,
    revision: i64,
    base_revision: Option<i64>,
    envelope: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let envelope_hash = hex::encode(Sha256::digest(envelope.as_bytes()));
    let base_str = base_revision.map_or_else(|| "none".to_string(), |b| b.to_string());
    format!("{tenant_id}:{org_id}:{branch_id}:{revision}:{base_str}:{envelope_hash}")
}

/// Compute HMAC-SHA256 signature for a topology revision payload (ADR-66 D4).
pub fn sign_topology_revision_payload(key: &[u8], canonical_payload: &str) -> String {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    // INVARIANT: HMAC accepts a key of ANY length -- RFC 2104 defines no minimum or
    // maximum for the key, and the hmac crate's `new_from_slice` returns Err only for
    // algorithms with a fixed-size key (e.g. SipHash). The error message is the
    // invariant stated in the one place a maintainer would look.
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key)
        .expect("HMAC-SHA256 accepts any key length");
    mac.update(canonical_payload.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Verify HMAC-SHA256 signature for a topology revision payload in constant time (ADR-66 D4).
pub fn verify_topology_revision_signature(
    key: &[u8],
    canonical_payload: &str,
    hex_signature: &str,
) -> bool {
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let Ok(sig_bytes) = hex::decode(hex_signature) else {
        return false;
    };
    // INVARIANT: as in `sign_topology_revision_payload` above, HMAC
    // accepts a key of any length, so this construction cannot fail;
    // the former `else { return false }` arm was unreachable and read
    // as if a bad key were a signature verdict.
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(key)
        .expect("HMAC-SHA256 accepts any key length");
    mac.update(canonical_payload.as_bytes());
    mac.verify_slice(&sig_bytes).is_ok()
}

/// Fetch one revision, preserving the distinction between "absent" and
/// "present but pruned".
///
/// Named `_row` rather than sharing the command's name: `commands.rs`
/// glob-imports this module, and a local definition shadows a glob import —
/// so an identically-named command would have resolved its own data call back
/// to itself rather than here.
pub fn load_topology_revision_row(
    conn: &Connection,
    branch_id: &str,
    revision: i64,
) -> Result<TopologyRevisionLookup, TopologyError> {
    // `diagram` is read as Option<String>; the row's existence is probed
    // separately, so a deflated row is not mistaken for a missing one.
    // The branch match pins `COLLATE BINARY`, the twin of the staff/crm
    // exact-id lookups: identity must not loosen to whatever collation
    // a rebuilt/restored table declares, or a case-variant (NOCASE) or
    // padded (RTRIM) branch spelling would list, restore, pin, and
    // retention-rank another branch's history as its own. Every
    // `branch_id`/`tenant_id`/`org_id` predicate in this module and in
    // replication carries the same pin for the same reason. Two rows
    // for one (branch, revision) — possible only without the UNIQUE
    // constraint — refuse as ambiguous instead of first-row-wins: the
    // rows can disagree on the diagram a restore would publish.
    let mut stmt = conn.prepare(
        "SELECT diagram, change_note, published_at, published_by,
                contract_schema_version, org_id, actor, key_id, signature, base_revision
         FROM topology_revisions
         WHERE branch_id = ?1 COLLATE BINARY AND revision = ?2
         LIMIT 2",
    )?;
    let mut rows = stmt.query_map(params![branch_id, revision], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
            r.get(7)?,
            r.get(8)?,
            r.get(9)?,
        ))
    })?;
    let row: Option<TopologyRevisionRowTuple> = rows.next().transpose()?;
    if rows.next().transpose()?.is_some() {
        return Err(TopologyError::Invalid(format!(
            "topology revision {revision} for branch {branch_id} matches more than one row; identity is ambiguous"
        )));
    }

    let Some((
        diagram,
        change_note,
        published_at,
        published_by,
        contract_version,
        org_id,
        actor,
        key_id,
        signature,
        base_revision,
    )) = row
    else {
        return Ok(TopologyRevisionLookup::NotFound);
    };
    let key_id = non_empty(key_id);
    let signature = non_empty(signature);

    match diagram {
        Some(envelope) => Ok(TopologyRevisionLookup::Restorable {
            change_note,
            published_at,
            published_by,
            contract_schema_version: contract_version,
            envelope,
            org_id,
            actor,
            key_id,
            signature,
            base_revision,
        }),
        None => Ok(TopologyRevisionLookup::Deflated {
            change_note,
            published_at,
            published_by,
            org_id,
            actor,
            key_id,
            signature,
            base_revision,
        }),
    }
}

/// The revision at which deflation begins for one branch, or `None` when the
/// branch is inside its budget.
///
/// Extracted so the sweep and the pin result ask the SAME question. If they
/// each re-derived the rule, a future change to one would let the UI promise
/// retention the sweep then took back.
fn unpinned_cutoff_revision(
    conn: &Connection,
    branch_id: &str,
    keep_restorable: usize,
) -> Result<Option<i64>, TopologyError> {
    // Saturate, never wrap: a budget above `i64::MAX` cast `as i64` goes
    // negative, SQLite treats a negative OFFSET as 0, and the newest
    // revision becomes the cutoff — deflating every unpinned snapshot
    // instead of keeping them all. `i64::MAX` as OFFSET matches no row,
    // so an unbounded budget correctly reports "inside its budget".
    let offset = i64::try_from(keep_restorable).unwrap_or(i64::MAX);
    Ok(conn
        .query_row(
            "SELECT revision FROM topology_revisions
             WHERE branch_id = ?1 COLLATE BINARY AND pinned = 0
             ORDER BY revision DESC
             LIMIT 1 OFFSET ?2",
            params![branch_id, offset],
            |r| r.get(0),
        )
        .optional()?)
}

/// A revision number carried by more than one row of one branch, if
/// any — the ambiguous identity only a table rebuilt/restored
/// without its UNIQUE constraint can hold. Extracted so the
/// retention sweep and the pin result ask the SAME question: the
/// sweep refuses such a branch whole and deflates nothing, so a
/// pin prediction that ranked the rows without this probe would
/// warn of pruning the sweep then refuses to perform. The branch
/// match pins `COLLATE BINARY`, so a case-variant branch under a
/// rebuilt `COLLATE NOCASE` table is a different branch, not a
/// duplicate of this one.
fn branch_duplicate_revision(
    conn: &Connection,
    branch_id: &str,
) -> Result<Option<i64>, TopologyError> {
    Ok(conn
        .query_row(
            "SELECT revision FROM topology_revisions
             WHERE branch_id = ?1 COLLATE BINARY
             GROUP BY revision
             HAVING COUNT(*) > 1
             LIMIT 1",
            params![branch_id],
            |r| r.get(0),
        )
        .optional()?)
}

/// Pin or unpin one revision (ADR #46 §4).
///
/// # Why this exists at all
///
/// §4 makes a pin what turns a revision table into a DEPLOY history: "a
/// known-good graph stays restorable however busy the branch gets after it."
/// Until this had a caller, `pinned` could only ever be 0 — the exemption
/// logic was real and tested, but nothing in production could reach it, so the
/// protection was inert.
///
/// # Pinning a deflated row succeeds
///
/// Marking the record is a legitimate thing to want, and the result reports
/// `restorable: false`. Refusing would imply the snapshot could come back.
///
/// # The budget is recomputed, not assumed
///
/// Pins are additive (§4), so removing one re-ranks the branch and can push a
/// DIFFERENT, older row out of the window. `pruned_by_next_sweep` answers only
/// about the row named here.
pub fn set_topology_revision_pinned(
    conn: &Connection,
    branch_id: &str,
    revision: i64,
    pinned: bool,
) -> Result<TopologyRevisionPinResult, TopologyError> {
    // One transaction: the update and the read-backs that describe
    // it commit or roll back together, so a fault after the UPDATE
    // cannot report failure over a pin that silently took effect.
    let tx = conn.unchecked_transaction()?;
    // Duplicate-identity refusal, the mutation twin of
    // `load_topology_revision_row`: two rows for one
    // (branch_id, revision) — possible only without the UNIQUE
    // constraint — must refuse before any write, or the UPDATE
    // below pins (or unpins) BOTH ambiguous rows and the
    // `restorable` read-back reports whichever row it visits
    // first, while the rows can disagree on the diagram.
    {
        let mut stmt = tx.prepare(
            "SELECT 1 FROM topology_revisions
             WHERE branch_id = ?1 COLLATE BINARY AND revision = ?2
             LIMIT 2",
        )?;
        let mut rows = stmt.query_map(params![branch_id, revision], |r| r.get::<_, i64>(0))?;
        let _first = rows.next().transpose()?;
        if rows.next().transpose()?.is_some() {
            return Err(TopologyError::Invalid(format!(
                "topology revision {revision} for branch {branch_id} matches more than one row; identity is ambiguous"
            )));
        }
    }
    let changed = tx.execute(
        "UPDATE topology_revisions SET pinned = ?1
         WHERE branch_id = ?2 COLLATE BINARY AND revision = ?3",
        params![pinned as i64, branch_id, revision],
    )?;
    if changed == 0 {
        return Ok(TopologyRevisionPinResult {
            status: "not-found",
            revision,
            pinned,
            restorable: false,
            pruned_by_next_sweep: false,
        });
    }

    let restorable: bool = tx.query_row(
        "SELECT (diagram IS NOT NULL) FROM topology_revisions
         WHERE branch_id = ?1 COLLATE BINARY AND revision = ?2",
        params![branch_id, revision],
        |r| exact_bool_row("restorable", r, 0),
    )?;

    // Predict what the PRODUCTION sweep will do, so this must use the
    // production budget rather than the parameter the tests pass to
    // `cleanup_old_topology_revisions`.
    //
    // A row being PINNED is exempt from deflation by definition (§4), so it
    // can never be pruned — asking the cutoff question anyway reported a
    // successful pin as "this will be deleted", which is the opposite of what
    // a pin is for. Caught by a_pin_protects_a_row_the_sweep_would_otherwise_deflate.
    // Already-deflated rows have nothing left for the sweep to
    // prune, so they never warn: the warning is a biconditional
    // with what the next sweep actually drops. The same
    // biconditional covers the sweep's duplicate-identity refusal:
    // duplicate rows at OTHER revisions of this branch make the
    // sweep refuse the branch whole and deflate nothing, however
    // far past the budget this row sits, so no warning fires while
    // the branch is ambiguous.
    let pruned_by_next_sweep = !pinned
        && restorable
        && branch_duplicate_revision(&tx, branch_id)?.is_none()
        && matches!(
            unpinned_cutoff_revision(&tx, branch_id, TOPOLOGY_REVISION_RESTORABLE_KEEP)?,
            Some(cutoff) if revision <= cutoff
        );

    tx.commit()?;
    Ok(TopologyRevisionPinResult {
        status: "updated",
        revision,
        pinned,
        restorable,
        pruned_by_next_sweep,
    })
}

/// Deflate revision snapshots older than the newest `keep_restorable` per
/// branch (ADR #46 §4).
///
/// # Deflate, do not delete
///
/// The only mutation is `diagram = NULL`. The row survives with its
/// who/when/why intact, which separates the two questions a day window
/// conflates: "what happened here?" is answered forever (a ~200-byte metadata
/// row), "can I restore this?" only for the recent window and anything pinned.
///
/// # Pinned rows are additive, not a substitution
///
/// Pinned rows are excluded from the ranking entirely, so pinning one does NOT
/// consume a slot from the `keep_restorable` budget. A branch with 20 unpinned
/// revisions plus 3 pinned keeps 23 restorable. A pin means "keep this one
/// too", which is the only reading consistent with §4's claim that pinning is
/// what makes the table a deploy history rather than a scratch pad.
///
/// # Idempotent and unlocked by design
///
/// The `diagram IS NOT NULL` guard makes a re-run a no-op, so no transaction
/// wraps the per-branch loop: a failure partway through leaves some branches
/// deflated and the next tick finishes the job. The cadence is 300s and the
/// work is a few hundred bytes per branch, which does not justify holding the
/// global write lock across all of it.
///
/// # One corrupt branch never wedges the others
///
/// A branch whose stored `branch_id` no longer converts to text
/// (a BLOB or invalid-UTF-8 spelling, only possible in a
/// rebuilt/restored table) is refused the same way: the fault
/// surfaces as the sweep error and that branch keeps its
/// snapshots, but every readable branch still sweeps. Faulting
/// the branch enumeration whole would let one corrupt row grow
/// every branch's snapshots forever behind an error that names
/// no branch. Per-branch faults below (a corrupt revision
/// spelling at the cutoff, a faulting deflation UPDATE) isolate
/// identically: first refusal wins, remaining branches sweep.
///
/// # A branch with duplicate revision rows is refused, not ranked
///
/// Two rows carrying one (branch_id, revision) identity — possible only
/// without the UNIQUE constraint — are the ambiguous identity the load
/// and pin doors already refuse. Ranking the twins as separate revisions
/// lets a duplicate of the newest revision consume the whole keep
/// budget, landing the cutoff on the newest revision itself so the
/// deflation UPDATE destroys every snapshot in the branch, both copies
/// of the revision the budget exists to keep included; a deflated twin
/// likewise puts the only surviving diagram copy on the block. Deflation
/// is irreversible, so the ambiguous branch loses nothing and the
/// refusal surfaces as an error after the remaining branches have swept
/// — one corrupt branch must neither be silently skipped as retention
/// done nor wedge retention for every other branch.
pub fn cleanup_old_topology_revisions(
    conn: &Connection,
    keep_restorable: usize,
) -> Result<usize, TopologyError> {
    // Only branches with something left to deflate are visited, so a steady
    // state costs one cheap indexed scan rather than a loop over every branch
    // that has ever Applied. The branch identity is read as raw bytes plus
    // its stored type, BEFORE any TEXT decode: decoding in the enumeration
    // would fault the whole sweep on one corrupt branch_id and wedge
    // retention for every healthy branch behind it (see the doc above).
    // A missing table still faults here, whole: that is not one corrupt
    // branch, it is no history at all.
    let raw_branches: Vec<(Vec<u8>, String)> = {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT COALESCE(CAST(branch_id AS BLOB), X''), typeof(branch_id)
             FROM topology_revisions
             WHERE diagram IS NOT NULL AND pinned = 0",
        )?;
        stmt.query_map([], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<_, _>>()?
    };

    let mut deflated = 0usize;
    let mut first_refusal: Option<TopologyError> = None;
    let record_refusal = |first: &mut Option<TopologyError>, err: TopologyError| {
        if first.is_none() {
            *first = Some(err);
        }
    };
    for (branch_bytes, branch_type) in raw_branches {
        // A branch_id that is not stored TEXT, or does not decode as
        // UTF-8, names no branch this sweep can rank: refuse that
        // branch alone (its snapshots stay), surface the fault, and
        // keep sweeping the readable branches.
        let branch_id = match (branch_type.as_str(), std::str::from_utf8(&branch_bytes)) {
            ("text", Ok(branch_id)) => branch_id.to_owned(),
            ("text", Err(e)) => {
                record_refusal(
                    &mut first_refusal,
                    TopologyError::Db(rusqlite::Error::ToSqlConversionFailure(
                        std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()).into(),
                    )),
                );
                continue;
            }
            (stored, _) => {
                let stored_type = match stored {
                    "blob" => rusqlite::types::Type::Blob,
                    "integer" => rusqlite::types::Type::Integer,
                    "real" => rusqlite::types::Type::Real,
                    _ => rusqlite::types::Type::Null,
                };
                record_refusal(
                    &mut first_refusal,
                    TopologyError::Db(rusqlite::Error::InvalidColumnType(
                        0,
                        "branch_id".to_string(),
                        stored_type,
                    )),
                );
                continue;
            }
        };

        // One branch's sweep as a single fallible step, so any fault
        // in it (duplicate identity, corrupt cutoff spelling,
        // faulting deflation UPDATE) isolates to that branch: the
        // first refusal surfaces after the remaining branches have
        // swept, exactly like the duplicate-identity refusal.
        let sweep_branch = |branch_id: &str| -> Result<usize, TopologyError> {
            // Duplicate-identity refusal, per branch, before any ranking
            // or write for that branch (see the doc above), through the
            // same probe the pin prediction consults.
            if let Some(revision) = branch_duplicate_revision(conn, branch_id)? {
                return Err(TopologyError::Invalid(format!(
                    "topology revision {revision} for branch {branch_id} matches more than one row; identity is ambiguous"
                )));
            }

            // The (keep+1)-th newest UNPINNED revision is the oldest one
            // that must survive; everything at or below it goes. `None`
            // means the branch is still inside its budget, which is the
            // common case.
            let Some(cutoff) = unpinned_cutoff_revision(conn, branch_id, keep_restorable)? else {
                return Ok(0);
            };

            Ok(conn.execute(
                "UPDATE topology_revisions
                 SET diagram = NULL
                 WHERE branch_id = ?1 COLLATE BINARY AND pinned = 0
                   AND diagram IS NOT NULL AND revision <= ?2",
                params![branch_id, cutoff],
            )?)
        };
        match sweep_branch(&branch_id) {
            Ok(count) => deflated += count,
            Err(err) => record_refusal(&mut first_refusal, err),
        }
    }
    // Clean branches have swept; an ambiguous branch still reports
    // its refusal instead of a deflated count that would read as
    // retention done. The count is recomputed next tick, when the
    // already-deflated rows no longer match the UPDATE guard.
    if let Some(refusal) = first_refusal {
        return Err(refusal);
    }
    Ok(deflated)
}

/// Write the operator-facing audit record for a SUCCESSFUL Apply (ADR #46 §6).
///
/// # Why audit at all, when the revision row already exists
///
/// The revision row is the durable history; this is the one the audit screen
/// shows, and topology Apply wrote no audit record whatsoever before §6. Both
/// are kept because they answer different audiences and live in different
/// databases: `audit_log` is PER-STORE (`resolve_scope` -> `open_store`,
/// `state.rs:601`) and the audit screen reads the store its viewer is scoped
/// to, while `topology_revisions` is in the GLOBAL database keyed by branch.
/// Writing here means an operator looking at a branch's audit log finds its
/// topology changes without knowing the revision table exists.
///
/// # Redaction: what `SENSITIVE_DETAIL_KEYS` does and does not do
///
/// `log_audit` sanitises `details` by matching KEY NAMES case-insensitively
/// against a fixed list (`db/audit.rs:16-37`), which includes `pin`, `token`,
/// `secret`, and `password`. None of the keys below collide, so nothing here is
/// redacted — worth stating because topology has PIN-pad hardware nodes and a
/// key literally named `pin` would be silently blanked.
///
/// The corollary is the real limit: matching is by key, never by VALUE. A
/// merchant who types "reset the back register's password to hunter2" into the
/// change note has that stored verbatim, because `change_note` is not a
/// sensitive key name. §6 accepts that — the note exists so history is
/// readable, and it is written by staff who can already see the things they
/// describe. Truncation to `MAX_DETAIL_LEN` still applies.
pub fn audit_topology_apply(
    store_conn: &Connection,
    branch_id: &str,
    revision: u64,
    node_count: usize,
    wire_count: usize,
    ctx: &TopologyRevisionContext<'_>,
) -> Result<(), TopologyError> {
    let details = serde_json::json!({
        "branch_id": branch_id,
        "revision": revision,
        "change_note": ctx.change_note,
        "nodes": node_count,
        "wires": wire_count,
        "workspace_creations": ctx.workspace_creations,
        "workspace_updates": ctx.workspace_updates,
        "workspace_archives": ctx.workspace_archives,
    });
    kasirmu_core::Store::new(store_conn).log_audit(&kasirmu_core::AuditEntry::new(
        ctx.published_by,
        "topology.apply",
        Some("topology"),
        // target_id is the branch, so the audit screen's entity filter can
        // find every change to one branch's graph. `""` is the unscoped
        // legacy graph, matching the revision row's own convention.
        Some(branch_id),
        Some(details.to_string()),
        "success",
    ))?;
    Ok(())
}

/// Insert one immutable revision row, inside the caller's transaction.
///
/// `branch_id` is `""` for the unscoped legacy graph, NOT null — `UNIQUE`
/// ignores NULLs in both SQLite and Postgres, so a nullable branch would let
/// the unscoped graph store one revision number twice (migration header
/// explains the constraint this protects).
///
/// Rows are inserted unpinned; pinning is a Phase 2 UI action. Nothing here
/// ever UPDATEs `diagram`, `change_note`, or `revision` — prior revisions are
/// immutable, and the only permitted mutation is deflation by the retention
/// sweep (ADR #46 §4), which lives beside the sweep itself.
pub fn insert_topology_revision(
    tx: &Transaction<'_>,
    branch_id: &str,
    revision: u64,
    graph: &TopologyRevisionGraph<'_>,
    ctx: &TopologyRevisionContext<'_>,
) -> Result<(), TopologyError> {
    insert_topology_revision_scoped(tx, branch_id, DEFAULT_TENANT_ID, revision, graph, ctx)
}

/// Insert an immutable revision row scoped to an explicit tenant (ADR-66).
pub fn insert_topology_revision_scoped(
    tx: &Transaction<'_>,
    branch_id: &str,
    tenant_id: &str,
    revision: u64,
    graph: &TopologyRevisionGraph<'_>,
    ctx: &TopologyRevisionContext<'_>,
) -> Result<(), TopologyError> {
    // Refuse, never wrap: a revision above `i64::MAX` cast `as i64`
    // lands negative, where it sorts oldest, escapes the watermark,
    // and is deflated first by the retention sweep. The save door
    // refuses to mint past the ceiling; this guard keeps direct
    // callers of the insert on the same invariant.
    let revision = i64::try_from(revision).map_err(|_| {
        TopologyError::Invalid(format!(
            "topology revision {revision} exceeds the i64 revision ceiling"
        ))
    })?;
    // Refuse the sentinel and impossible predecessors, the floor
    // twin of the ceiling guard above: revisions are minted from
    // 1 (0 is the "nothing applied" watermark, and the replication
    // door refuses a remote revision below 1 whole), and a present
    // base is the predecessor counter, so it must satisfy
    // 0 <= base < revision. Landing either shape stores history
    // no producer minted; a poisoned base then makes the
    // legitimate replay diverge from the stored row forever.
    // Absent base stays legitimate: legacy rows carry none.
    if revision == 0 {
        return Err(TopologyError::Invalid(
            "topology revision must be at least 1".into(),
        ));
    }
    if let Some(base) = ctx.base_revision
        && (base < 0 || base >= revision)
    {
        return Err(TopologyError::Invalid(format!(
            "topology base revision {base} is not a predecessor of revision {revision}"
        )));
    }
    let published_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let org_id = ctx.org_id.unwrap_or("default");
    let actor = ctx.actor.unwrap_or(ctx.published_by);
    let key_id = ctx.key_id.unwrap_or("");
    let signature = ctx.signature.unwrap_or("");
    tx.execute(
        "INSERT INTO topology_revisions
            (id, branch_id, tenant_id, revision, change_note, diagram,
             workspace_creations, workspace_updates, workspace_archives,
             node_count, wire_count, contract_schema_version,
             pinned, published_at, published_by,
             org_id, actor, key_id, signature, base_revision)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6,
                 ?7, ?8, ?9,
                 ?10, ?11, ?12,
                 0, ?13, ?14,
                 ?15, ?16, ?17, ?18, ?19)",
        params![
            uuid::Uuid::now_v7().to_string(),
            branch_id,
            tenant_id,
            revision,
            ctx.change_note,
            graph.envelope,
            ctx.workspace_creations as i64,
            ctx.workspace_updates as i64,
            ctx.workspace_archives as i64,
            graph.node_count as i64,
            graph.wire_count as i64,
            // The CONTRACT axis, not the envelope axis — foundation/src/topology_model.rs:273-285
            // is explicit that the two must never be conflated, and ADR #46 §7's
            // "can this still be restored?" question is answered by this one.
            kasirmu_core::topology::TOPOLOGY_CONTRACT_SCHEMA_VERSION as i64,
            published_at,
            ctx.published_by,
            org_id,
            actor,
            key_id,
            signature,
            ctx.base_revision,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "topology_revision_tests.rs"]
mod topology_revision_tests;
