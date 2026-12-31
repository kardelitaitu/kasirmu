//! Property-based tests for conflict resolution (`conflict.rs`).
//!
//! `conflict_tests.rs` samples specific cases — ties, missing versions,
//! the status DAG, invalid payloads. Those pin the *examples*; they cannot
//! say anything about the space the examples sit in, which is where a
//! multi-location sync engine actually lives: two terminals editing the
//! same sale, arriving in either order, with payloads neither author
//! anticipated.
//!
//! These properties close that gap for the three obligations ADR-21's
//! resolvers carry. Each was **measured before it was asserted** — one of
//! the four candidate properties does NOT hold, and the section that
//! records that is the most useful part of this file.
//!
//! # What is asserted
//!
//! 1. **Winner is drawn from the inputs, never invented.** True for the
//!    three LWW resolvers. False for the CRDT merge, which constructs a
//!    new item — so the property is scoped to the resolvers it describes
//!    rather than stated globally.
//! 2. **Sale status never regresses.** A completed sale cannot be reverted
//!    to pending by a stale remote item. This is the property the whole
//!    status-DAG exists for, and it is order-independent.
//! 3. **Resolution is symmetric in outcome rank.** Swapping the arguments
//!    can change *which* item wins (ties are remote-authoritative, so it
//!    must), but it cannot change the winning item's *rank* on the
//!    deciding axis.
//!
//! # What is NOT asserted, and why
//!
//! `resolve_stock_crdt` is **not idempotent in identity** — it mints a
//! fresh `uuid::Uuid::now_v7()` per call, so resolving the same pair
//! twice yields two different winner ids. Its *payload* is idempotent:
//! exact-duplicate leaf deltas collapse, so a self-merge or re-merge
//! carries each delta once (section 5). Both halves are pinned; neither
//! may be read as the other.
//!
//! Wired from `conflict.rs` via
//! `#[cfg(test)] #[path = "conflict_proptests.rs"] mod proptests;`.

use super::*;
use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};
use proptest::prelude::*;

/// The status ladder, in the order `conflict.rs` ranks it.
///
/// Duplicated deliberately rather than imported: `SALE_STATUS_ORDER` is
/// private to `conflict.rs`. If the two ever disagree, the sale-status
/// properties below fail — which is the signal wanted, since a silent
/// divergence would mean the tests were grading a ladder the code does
/// not walk.
const LADDER: &[&str] = &["active", "pending", "completed", "voided", "refunded"];

/// An ISO-8601-ish timestamp drawn from a small ordered set.
///
/// The set is small and lexicographically ordered on purpose: `created_at`
/// is compared as a STRING (`local.created_at > remote.created_at`), so
/// the only thing the resolver can distinguish is lexical order. Random
/// ISO strings would add entropy the comparison discards while making
/// ties vanishingly rare — and ties are exactly where the
/// remote-authoritative rule lives.
fn timestamps() -> impl Strategy<Value = String> {
    (0u8..6).prop_map(|n| format!("2026-09-{:02}T00:00:00Z", n + 1))
}

/// An arbitrary offline queue item for a given action.
///
/// `payload` is built by the caller's strategy so version- and
/// status-carrying items can be generated precisely.
fn item(action: String, payload: String, created_at: String) -> OfflineQueueItem {
    OfflineQueueItem {
        id: uuid::Uuid::now_v7().to_string(),
        action,
        payload,
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        created_at,
        synced_at: None,
        tenant_id: "default".into(),
        priority: SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

/// A payload carrying a `version`, sometimes alongside junk fields.
///
/// Returned as a `BoxedStrategy` rather than `impl Strategy` because it is
/// used twice in the same tuple below, and `impl Strategy` is not `Clone`.
/// Proptest offers no cheap way around that; boxing is the documented one.
fn versioned_payload() -> BoxedStrategy<String> {
    (any::<i64>(), any::<bool>())
        .prop_map(|(v, junk)| {
            if junk {
                format!(r#"{{"version":{v},"note":"ignored"}}"#)
            } else {
                format!(r#"{{"version":{v}}}"#)
            }
        })
        .boxed()
}

/// A payload carrying a `status`, drawn from the real ladder.
fn status_payload() -> BoxedStrategy<String> {
    prop::sample::select(LADDER.to_vec())
        .prop_map(|s| format!(r#"{{"status":"{s}"}}"#))
        .boxed()
}

/// A stock delta payload.
fn delta_payload() -> BoxedStrategy<String> {
    (any::<i32>(), any::<bool>())
        .prop_map(|(qty, junk)| {
            if junk {
                format!(r#"{{"qty":{qty},"reason":"adjust"}}"#)
            } else {
                format!(r#"{{"qty":{qty}}}"#)
            }
        })
        .boxed()
}

/// Build a pair of same-action items from two payload strategies.
fn pair(
    action: &'static str,
    payloads: BoxedStrategy<String>,
) -> impl Strategy<Value = (OfflineQueueItem, OfflineQueueItem)> {
    (payloads.clone(), payloads, timestamps(), timestamps()).prop_map(move |(lp, rp, lt, rt)| {
        (
            item(action.to_owned(), lp, lt),
            item(action.to_owned(), rp, rt),
        )
    })
}

/// The rank of an item if it is the winner, or `None` when the resolver
/// invented an item that matches neither input.
fn winner_rank(res: &ResolvedItem, w: &OfflineQueueItem) -> Option<usize> {
    if w.id == res.local.as_ref()?.id {
        return Some(0);
    }
    if w.id == res.remote.as_ref()?.id {
        return Some(1);
    }
    None
}

// ── 1. The LWW resolvers pick an input; they never invent one ────────

proptest! {
    /// `resolve_lww` returns one of the two items it was given.
    ///
    /// A resolver that fabricated a winner would silently discard a
    /// terminal's mutation — and with `sync_applied_items` keyed on the
    /// item id, a fabricated id would make the replay ledger miss.
    #[test]
    fn lww_winner_is_always_one_of_the_inputs(
        (local, remote) in pair("unknown.action", versioned_payload())
    ) {
        let res = resolve_lww(&local, &remote);
        prop_assert_eq!(res.local.as_ref().unwrap().id.as_str(), local.id.as_str());
        prop_assert_eq!(res.remote.as_ref().unwrap().id.as_str(), remote.id.as_str());
        let wid = res.winner.id.as_str();
        prop_assert!(
            wid == local.id.as_str() || wid == remote.id.as_str(),
            "winner {} is neither input", wid
        );
    }

    /// Version LWW never invents a winner either, for any payload shape.
    #[test]
    fn version_lww_winner_is_always_one_of_the_inputs(
        (local, remote) in pair("product.updated", versioned_payload())
    ) {
        let res = resolve_version_lww(&local, &remote);
        let wid = res.winner.id.as_str();
        prop_assert!(wid == local.id.as_str() || wid == remote.id.as_str());
        prop_assert!(winner_rank(&res, &res.winner).is_some());
    }
}

// ── 2. The property the sale DAG exists for ──────────────────────────

proptest! {
    /// **A completed sale is never reverted to pending by a stale remote.**
    ///
    /// This is the critical POS property and the reason `resolve_sale_lww`
    /// ranks by status instead of timestamp. A terminal that completed a
    /// sale and then receives an older "pending" row for the same sale
    /// must not un-complete it — that is a customer walking out with goods
    /// the system believes were never sold.
    ///
    /// Order-independent by construction: the assertion is on the winner's
    /// rank, not on which argument carried it.
    #[test]
    fn a_more_advanced_status_always_wins_over_a_less_advanced_one(
        low in 0usize..LADDER.len(),
        high in 0usize..LADDER.len(),
        lt in timestamps(),
        rt in timestamps(),
    ) {
        prop_assume!(low < high);
        let local = item("sale.updated".into(), format!(r#"{{"status":"{}"}}"#, LADDER[low]), lt);
        let remote = item("sale.updated".into(), format!(r#"{{"status":"{}"}}"#, LADDER[high]), rt);
        let res = resolve_sale_lww(&local, &remote);

        // The winner must carry the higher rank, whichever side held it.
        let winner_status = extract_status(&res.winner.payload).unwrap_or_default();
        prop_assert_eq!(
            sale_status_rank(&winner_status),
            high + 1,
            "advanced status {} lost to {}", LADDER[high], LADDER[low]
        );
    }

    /// Swapping the arguments cannot change the winning status RANK.
    ///
    /// Ties are remote-authoritative, so `f(a,b)` and `f(b,a)` legitimately
    /// return different *items* when ranks are equal — but they can never
    /// disagree about how advanced the surviving state is. If they could,
    /// two terminals applying the same pair in different orders would
    /// converge on different sale states.
    #[test]
    fn sale_resolution_is_symmetric_in_outcome_rank(
        (local, remote) in pair("sale.updated", status_payload())
    ) {
        let forward = resolve_sale_lww(&local, &remote);
        let backward = resolve_sale_lww(&remote, &local);

        let f = sale_status_rank(&extract_status(&forward.winner.payload).unwrap_or_default());
        let b = sale_status_rank(&extract_status(&backward.winner.payload).unwrap_or_default());
        prop_assert_eq!(f, b, "order changed the surviving rank");
    }

    /// The same symmetry holds for version LWW on reference data.
    #[test]
    fn version_resolution_is_symmetric_in_outcome_version(
        (local, remote) in pair("product.updated", versioned_payload())
    ) {
        let forward = resolve_version_lww(&local, &remote);
        let backward = resolve_version_lww(&remote, &local);

        let f = extract_version(&forward.winner.payload);
        let b = extract_version(&backward.winner.payload);
        prop_assert_eq!(f, b, "order changed the surviving version");
    }
}

// ── 3. Dispatch routing is total and prefix-correct ──────────────────

proptest! {
    /// `resolve_conflict` never panics, for any action string at all.
    ///
    /// The dispatcher is the one entry point every queued action reaches,
    /// so a panic here is a panic in the sync daemon. Actions arriving
    /// from a newer client are exactly the inputs nobody enumerated.
    #[test]
    fn dispatch_never_panics_on_an_arbitrary_action(
        action in "[a-zA-Z_.\\-]{0,40}",
        (lp, rp) in (delta_payload(), delta_payload()),
        (lt, rt) in (timestamps(), timestamps()),
    ) {
        let local = item(action.clone(), lp, lt);
        let remote = item(action.clone(), rp, rt);
        let res = resolve_conflict(&local, &remote);
        prop_assert!(res.local.is_some());
        prop_assert!(res.remote.is_some());
        prop_assert!(!res.winner.id.is_empty());
    }

    /// A `sale.*` action routes to the sale resolver, not the fallback.
    ///
    /// Without this, a rename that dropped a prefix would silently demote
    /// money-moving resolution to created-at LWW — and the completed-sale
    /// property above would stop being enforced while its test still
    /// passed, because that test calls `resolve_sale_lww` directly.
    #[test]
    fn sale_prefix_routes_to_the_sale_resolver(
        low in 0usize..LADDER.len(),
        high in 0usize..LADDER.len(),
        lt in timestamps(),
        rt in timestamps(),
    ) {
        prop_assume!(low < high);
        // Local is the ADVANCED item but the OLDER timestamp: created-at
        // LWW would pick remote, status ranking must pick local.
        let local = item("sale.updated".into(), format!(r#"{{"status":"{}"}}"#, LADDER[high]), lt.clone());
        let remote = item("sale.updated".into(), format!(r#"{{"status":"{}"}}"#, LADDER[low]), rt);
        let res = resolve_conflict(&local, &remote);
        prop_assert_eq!(
            res.winner.id.as_str(),
            local.id.as_str(),
            "the dispatcher did not route sale.* to the status-DAG resolver"
        );
    }
}

// ── 4. The CRDT merge, stated as it actually behaves ─────────────────

proptest! {
    /// The stock CRDT merge **preserves both deltas** rather than picking one.
    ///
    /// This is what makes it safe for concurrent adjustments: discarding
    /// either side would lose a stock movement, which is a silent
    /// inventory error no later reconciliation can reconstruct.
    ///
    /// The assertion is on the VALUES, not merely on the keys existing.
    /// An earlier version of this test checked only that `local` and
    /// `remote` were present, and it survived a mutation that replaced the
    /// remote payload with `Value::Null` — the key was still there, so the
    /// test passed while the delta was gone. Comparing against the parsed
    /// inputs is what makes the property bite.
    #[test]
    fn crdt_merge_preserves_two_distinct_deltas_rather_than_deduplicating(
        (lp, rp) in (delta_payload(), delta_payload()),
        (lt, rt) in (timestamps(), timestamps()),
    ) {
        let local = item("stock.adjusted".into(), lp.clone(), lt);
        let remote = item("stock.adjusted".into(), rp.clone(), rt);
        let res = resolve_stock_crdt(&local, &remote);

        let merged: Value = serde_json::from_str(&res.winner.payload).expect("merged payload is JSON");

        // Each side must survive with its own CONTENT, not just its key.
        let want_local: Value = serde_json::from_str(&lp).expect("local payload is JSON");
        let want_remote: Value = serde_json::from_str(&rp).expect("remote payload is JSON");
        prop_assert_eq!(
            merged.get("local"),
            Some(&want_local),
            "the local delta's content was altered or dropped"
        );
        prop_assert_eq!(
            merged.get("remote"),
            Some(&want_remote),
            "the remote delta's content was altered or dropped"
        );
        prop_assert_eq!(merged.get("merge_type").and_then(|v| v.as_str()), Some("crdt_delta"));
    }

    /// A CRDT merge is **NOT idempotent**, and this pins that rather than
    /// hiding it.
    ///
    /// `resolve_stock_crdt` mints a fresh `Uuid::now_v7()` per call, so
    /// merging the same pair twice yields two different winner ids. That is
    /// correct for a delta merge — each merge IS a new row carrying both
    /// deltas — but it means the resolver must never be treated as a pure
    /// function of its inputs by a caller that dedupes on the result id.
    /// The property is asserted in the direction that holds: ids differ.
    #[test]
    fn crdt_merge_mints_a_fresh_winner_id_each_call(
        (lp, rp) in (delta_payload(), delta_payload()),
        (lt, rt) in (timestamps(), timestamps()),
    ) {
        let local = item("stock.adjusted".into(), lp, lt);
        let remote = item("stock.adjusted".into(), rp, rt);
        let first = resolve_stock_crdt(&local, &remote);
        let second = resolve_stock_crdt(&local, &remote);
        prop_assert_ne!(
            first.winner.id, second.winner.id,
            "if these ever match, the merge became idempotent and callers \
             deduping on the winner id would silently drop a delta"
        );
    }

    /// The merged item keeps the LOCAL origin, which the self-origin gate reads.
    ///
    /// C3's double-deduction guard compares `origin_terminal_id` to decide
    /// whether a push is a terminal's own mutation. A merge that lost or
    /// rewrote this field would either suppress a legitimate stock
    /// deduction (silent loss) or fail to suppress a duplicate (double
    /// deduction).
    #[test]
    fn crdt_merge_keeps_the_local_origin_terminal(
        (lp, rp) in (delta_payload(), delta_payload()),
        (lt, rt) in (timestamps(), timestamps()),
        origin in prop::option::of("[A-Za-z0-9\\-]{1,20}"),
    ) {
        let mut local = item("stock.adjusted".into(), lp, lt);
        let mut remote = item("stock.adjusted".into(), rp, rt);
        local.origin_terminal_id = origin.clone();
        // Deliberately different, so "kept local" is distinguishable from
        // "kept whichever was non-None".
        remote.origin_terminal_id = Some("other-terminal".into());

        let res = resolve_stock_crdt(&local, &remote);
        prop_assert_eq!(res.winner.origin_terminal_id, origin);
    }
}

// ── 5. CRDT convergence over the generated space ─────────────────────
//
// `conflict_tests.rs` pins commutativity/associativity/self-merge on
// two or three hand-picked distinct deltas. The space a second terminal
// actually presents also contains duplicates (the same adjustment
// re-delivered, or already parked in `extra`) and inputs that are
// themselves envelopes. These properties range over that space: leaf
// deltas drawn from a deliberately tiny pool so collisions are common,
// presented bare or pre-merged into an envelope.

/// One stock leaf from a tiny pool (3 skus x 5 deltas), so generated
/// pairs collide often — duplicates are the case under test, not an
/// accident to avoid.
fn stock_leaf() -> BoxedStrategy<String> {
    (0usize..3, -2i64..=2)
        .prop_map(|(sku, delta)| {
            format!(
                r#"{{"sku":"{}","delta":{delta},"location_id":"L1"}}"#,
                ["A", "B", "C"][sku]
            )
        })
        .boxed()
}

/// A stock payload in a shape the producer writes: a bare leaf, or an
/// envelope carrying two leaves, or three with the surplus in `extra`.
fn stock_payload() -> BoxedStrategy<String> {
    prop_oneof![
        stock_leaf(),
        (stock_leaf(), stock_leaf()).prop_map(|(a, b)| format!(
            r#"{{"merge_type":"crdt_delta","local":{a},"remote":{b}}}"#
        )),
        (stock_leaf(), stock_leaf(), stock_leaf()).prop_map(|(a, b, c)| format!(
            r#"{{"merge_type":"crdt_delta","local":{a},"remote":{b},"extra":[{c}]}}"#
        )),
    ]
    .boxed()
}

/// The leaf deltas a payload carries, as a sorted MULTISET (duplicates
/// kept): an output that double-counts a delta must fail against the
/// deduplicated union expectation, not be masked by deduplicating here.
/// Written independently of `flatten_stock_deltas` so the property is
/// not the implementation grading itself.
fn leaf_multiset(payload: &str) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        if value.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta") {
            for key in ["local", "remote"] {
                if let Some(side) = value.get(key) {
                    walk(side, out);
                }
            }
            if let Some(extra) = value.get("extra") {
                match extra.as_array() {
                    Some(extras) => extras.iter().for_each(|side| walk(side, out)),
                    None => walk(extra, out),
                }
            }
        } else {
            out.push(value.to_string());
        }
    }
    let value: Value = serde_json::from_str(payload).unwrap_or(Value::Null);
    let mut leaves = Vec::new();
    walk(&value, &mut leaves);
    leaves.sort();
    leaves
}

/// The deduplicated union of two payloads' leaves: what a merge of the
/// two must carry, each fact exactly once.
fn leaf_union(a: &str, b: &str) -> Vec<String> {
    let mut leaves = leaf_multiset(a);
    leaves.extend(leaf_multiset(b));
    leaves.sort();
    leaves.dedup();
    leaves
}

fn stock_item(payload: String, v: u32, retry_count: i64) -> OfflineQueueItem {
    let mut it = item(
        "stock.adjusted".into(),
        payload,
        "2026-09-01T00:00:00Z".into(),
    );
    it.v = v;
    it.retry_count = retry_count;
    it
}

proptest! {
    /// Merge commutes and conserves facts: whichever order two
    /// terminals merge the same pair in, the winner carries exactly
    /// the deduplicated union of both sides' leaf deltas — nothing
    /// lost, nothing double-counted — and the order-independent
    /// metadata (`v`, `retry_count`) converges on the max, never on
    /// whichever side happened to be local. A lost or doubled delta
    /// is stock silently wrong on one replica.
    #[test]
    fn crdt_merge_commutes_and_carries_the_deduplicated_union(
        (lp, rp) in (stock_payload(), stock_payload()),
        (lv, rv) in (0u32..=5, 0u32..=5),
        (lr, rr) in (0i64..=9, 0i64..=9),
    ) {
        let local = stock_item(lp.clone(), lv, lr);
        let remote = stock_item(rp.clone(), rv, rr);
        let forward = resolve_stock_crdt(&local, &remote);
        let backward = resolve_stock_crdt(&remote, &local);

        let want = leaf_union(&lp, &rp);
        prop_assert_eq!(leaf_multiset(&forward.winner.payload), want.clone());
        prop_assert_eq!(leaf_multiset(&backward.winner.payload), want);
        prop_assert_eq!(forward.winner.v, lv.max(rv));
        prop_assert_eq!(backward.winner.v, lv.max(rv));
        prop_assert_eq!(forward.winner.retry_count, lr.max(rr));
        prop_assert_eq!(backward.winner.retry_count, lr.max(rr));
    }

    /// Re-applying a merge is absorbed: merging a merged envelope with
    /// itself, or with either original side again (the re-delivery a
    /// converged replica presents), carries the same leaf multiset —
    /// `adjust_stock` is not idempotent, so a repeat here is a double
    /// deduction, not a no-op.
    #[test]
    fn crdt_remerge_and_self_merge_are_absorbed(
        (lp, rp) in (stock_payload(), stock_payload()),
    ) {
        let local = stock_item(lp, 1, 0);
        let remote = stock_item(rp, 1, 0);
        let merged = resolve_stock_crdt(&local, &remote).winner;
        let want = leaf_multiset(&merged.payload);

        for again in [
            resolve_stock_crdt(&merged, &merged).winner,
            resolve_stock_crdt(&merged, &local).winner,
            resolve_stock_crdt(&remote, &merged).winner,
        ] {
            prop_assert_eq!(leaf_multiset(&again.payload), want.clone());
        }
    }

    /// Convergence under arrival order: folding the same leaves into a
    /// merge in different orders (as-arrived, reversed, rotated — the
    /// groupings different replicas produce) converges on one leaf
    /// multiset, and the summed stock delta is conserved: the total
    /// movement applied is the deduplicated inputs' total, in every
    /// order.
    #[test]
    fn crdt_fold_converges_under_arrival_order_and_conserves_the_sum(
        leaves in prop::collection::vec(stock_leaf(), 2..=5),
    ) {
        let fold = |order: &[String]| {
            let mut acc = stock_item(order[0].clone(), 1, 0);
            for leaf in &order[1..] {
                acc = resolve_stock_crdt(&acc, &stock_item(leaf.clone(), 1, 0)).winner;
            }
            acc
        };
        let mut reversed = leaves.clone();
        reversed.reverse();
        let mut rotated = leaves.clone();
        rotated.rotate_left(1);

        let mut want: Vec<String> = leaves
            .iter()
            .map(|leaf| {
                serde_json::from_str::<Value>(leaf)
                    .expect("generated leaf is JSON")
                    .to_string()
            })
            .collect();
        want.sort();
        want.dedup();
        let want_sum: i64 = want
            .iter()
            .map(|leaf| {
                serde_json::from_str::<Value>(leaf)
                    .expect("leaf is JSON")
                    .get("delta")
                    .and_then(|d| d.as_i64())
                    .expect("leaf carries a delta")
            })
            .sum();

        for order in [&leaves, &reversed, &rotated] {
            let merged = fold(order);
            let got = leaf_multiset(&merged.payload);
            prop_assert_eq!(&got, &want);
            let got_sum: i64 = got
                .iter()
                .map(|leaf| {
                    serde_json::from_str::<Value>(leaf)
                        .expect("leaf is JSON")
                        .get("delta")
                        .and_then(|d| d.as_i64())
                        .expect("leaf carries a delta")
                })
                .sum();
            prop_assert_eq!(got_sum, want_sum, "stock movement not conserved");
        }
    }
}

// ── 6. Envelope residual fields are facts, not decoration ────────────
//
// Section 5 ranges over the envelope shapes this build writes. A peer
// row can also present a HYBRID envelope: the known slots plus its own
// top-level `{sku, delta, location_id}` fields — a third stock fact
// riding on the envelope itself. Conservation must cover it: merging
// may not receipt a union that silently dropped that movement, in
// either argument order, and re-merging the result must be absorbed.

proptest! {
    /// A hybrid envelope's own delta survives merge and re-merge: the
    /// winner carries exactly the deduplicated union of the slot
    /// leaves, the envelope's own leaf, and the other side's leaf.
    #[test]
    fn crdt_hybrid_envelope_own_delta_is_conserved(
        (a, b, own, other) in (stock_leaf(), stock_leaf(), stock_leaf(), stock_leaf()),
    ) {
        let own_value: Value = serde_json::from_str(&own).expect("generated leaf is JSON");
        let hybrid = format!(
            r#"{{"merge_type":"crdt_delta","local":{a},"remote":{b},"sku":{},"delta":{},"location_id":{}}}"#,
            own_value["sku"], own_value["delta"], own_value["location_id"],
        );
        let local = stock_item(hybrid, 1, 0);
        let remote = stock_item(other.clone(), 1, 0);

        let mut want: Vec<String> = [a, b, own, other]
            .iter()
            .map(|leaf| {
                serde_json::from_str::<Value>(leaf)
                    .expect("generated leaf is JSON")
                    .to_string()
            })
            .collect();
        want.sort();
        want.dedup();

        for merged in [
            resolve_stock_crdt(&local, &remote).winner,
            resolve_stock_crdt(&remote, &local).winner,
        ] {
            prop_assert_eq!(leaf_multiset(&merged.payload), want.clone());
            let again = resolve_stock_crdt(&merged, &merged).winner;
            prop_assert_eq!(leaf_multiset(&again.payload), want.clone());
        }
    }
}

// ── 7. The erasure tombstone converges instead of quarantining ──────
//
// `customer.erased` is the one customer fact that syncs: the producer
// enqueues it in the same transaction as the scrub, both pull
// dispatchers apply it, and the effect key names it
// (`customer:<id>:erase`). It was nevertheless absent from
// `is_known_sync_action`, so the push-conflict lane treated this
// build's own tombstone as an action from a newer client: two
// terminals erasing the same customer never converged — the local
// tombstone stayed pending (re-pushing into the same conflict) and
// the server's tombstone dead-lettered. Every other applier action
// is in the known vocabulary; this section pins the missing one and
// the three-way convergence the pairwise examples cannot state.

fn erased_item(created_at: String) -> OfflineQueueItem {
    item(
        "customer.erased".into(),
        format!(r#"{{"customer_id":"cust-1","erased_at":"{created_at}"}}"#),
        created_at,
    )
}

#[test]
fn customer_erased_is_known_own_entity_and_created_at_lww() {
    assert!(is_known_sync_action("customer.erased"));
    assert_eq!(conflict_entity("customer.erased"), "customer.erased");
    // The audit-only hard-delete spelling is not a sync action and
    // must keep quarantining, as must any other customer.* drift.
    assert!(!is_known_sync_action("customer.deleted"));
    assert!(!is_known_sync_action("customer.updated"));

    let older = "2026-09-01T00:00:00Z".to_string();
    let newer = "2026-09-02T00:00:00Z".to_string();
    let local = erased_item(older.clone());
    let remote = erased_item(newer.clone());
    assert_eq!(resolve_conflict(&local, &remote).winner.id, remote.id);
    assert_eq!(resolve_conflict(&remote, &local).winner.id, remote.id);

    // Same instant: the server's tombstone wins, like every other
    // created-at tie in this module.
    let tied_remote = erased_item(older);
    assert_eq!(
        resolve_conflict(&local, &tied_remote).winner.id,
        tied_remote.id,
        "created-at tie goes to the remote side"
    );

    // Against any other family it is still divergence, never a merge.
    let sale = item(
        "complete_sale".into(),
        r#"{"status":"completed"}"#.into(),
        newer,
    );
    assert_eq!(resolve_conflict(&local, &sale).winner.id, local.id);
    assert_eq!(resolve_conflict(&sale, &local).winner.id, sale.id);
}

proptest! {
    /// Three terminals erase the same customer; whichever order and
    /// grouping their tombstones are folded in, the surviving
    /// tombstone is the latest one — payload included, so every
    /// replica agrees on the `erased_at` stamp it converges to.
    /// (Exact-instant ties carry identical payloads here because the
    /// producer stamps `erased_at` with the item's own instant; the
    /// tie itself is remote-authoritative, pinned above.)
    #[test]
    fn customer_erased_tombstones_converge_under_any_fold(
        stamps in prop::collection::vec(timestamps(), 3..=3),
    ) {
        let items: Vec<OfflineQueueItem> =
            stamps.iter().cloned().map(erased_item).collect();
        let want_stamp = stamps.iter().max().expect("three stamps").clone();
        let want_payload = format!(
            r#"{{"customer_id":"cust-1","erased_at":"{want_stamp}"}}"#
        );

        // Every permutation, folded left; plus the right-grouped fold
        // of the as-arrived order.
        for perm in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let mut acc = items[perm[0]].clone();
            for &idx in &perm[1..] {
                acc = resolve_conflict(&acc, &items[idx]).winner;
            }
            prop_assert_eq!(&acc.created_at, &want_stamp, "perm {:?}", perm);
            prop_assert_eq!(&acc.payload, &want_payload, "perm {:?}", perm);
        }
        let grouped = resolve_conflict(
            &items[0],
            &resolve_conflict(&items[1], &items[2]).winner,
        )
        .winner;
        prop_assert_eq!(&grouped.created_at, &want_stamp);
        prop_assert_eq!(&grouped.payload, &want_payload);
    }
}

// ── 8. A respelled replay is the same fact, not a second delta ──────
//
// A relay that re-serialises through a float-typed layer (or PG
// `jsonb`, which reorders keys) respells a leaf: `10` comes back as
// `10.0`, keys in another order. The pull applier and the ADR-78
// effect key already treat that as the same fact — both dedupe on a
// canonical form (sorted keys, integral floats folded to the integer
// they equal). The merge walk must agree: if `resolve_stock_crdt`
// dedupes on the verbatim serialisation, merging a delta with its
// own respelled replay carries the fact TWICE in the winner, so the
// merge is not idempotent under respelling and two replicas that
// merged the same pair through different relays hold different
// winner payloads for one union. Downstream canonical dedupe saves
// the applied total today; the winner itself must not carry a
// duplicate fact for any present or future consumer to apply.

/// The leaf slots a merged winner carries, in slot order.
fn winner_leaf_slots(payload: &str) -> Vec<Value> {
    let value: Value = serde_json::from_str(payload).expect("winner payload is JSON");
    let mut slots = Vec::new();
    for key in ["local", "remote"] {
        if let Some(side) = value.get(key) {
            slots.push(side.clone());
        }
    }
    if let Some(extra) = value.get("extra").and_then(|e| e.as_array()) {
        slots.extend(extra.iter().cloned());
    }
    slots
}

#[test]
fn crdt_merge_collapses_a_respelled_replay_of_the_same_delta() {
    let plain = stock_item(r#"{"sku":"A","delta":10,"location_id":"L1"}"#.into(), 1, 0);
    // Same fact after a float-typed relay: integral float spelling,
    // keys reordered.
    let respelled = stock_item(
        r#"{"location_id":"L1","delta":10.0,"sku":"A"}"#.into(),
        1,
        0,
    );
    for merged in [
        resolve_stock_crdt(&plain, &respelled).winner,
        resolve_stock_crdt(&respelled, &plain).winner,
    ] {
        assert_eq!(
            winner_leaf_slots(&merged.payload).len(),
            1,
            "a respelled replay must collapse to the one fact it is: {}",
            merged.payload
        );
        // Re-merging the winner with the replay again is absorbed too.
        let again = resolve_stock_crdt(&merged, &respelled).winner;
        assert_eq!(winner_leaf_slots(&again.payload).len(), 1);
    }

    // `-0.0` is the same zero the producer wrote as `0`.
    let zero = stock_item(r#"{"sku":"A","delta":0,"location_id":"L1"}"#.into(), 1, 0);
    let neg_zero = stock_item(
        r#"{"sku":"A","delta":-0.0,"location_id":"L1"}"#.into(),
        1,
        0,
    );
    assert_eq!(
        winner_leaf_slots(&resolve_stock_crdt(&zero, &neg_zero).winner.payload).len(),
        1,
        "-0.0 and 0 are one fact"
    );

    // Distinct quantities never collapse, however they are spelled:
    // a different integral float, and a large integer against the
    // nearest float (folding must not merge two different deltas).
    let eleven = stock_item(
        r#"{"sku":"A","delta":11.0,"location_id":"L1"}"#.into(),
        1,
        0,
    );
    assert_eq!(
        winner_leaf_slots(&resolve_stock_crdt(&plain, &eleven).winner.payload).len(),
        2,
        "10 and 11.0 are two movements"
    );
    let big = stock_item(
        r#"{"sku":"A","delta":9007199254740993,"location_id":"L1"}"#.into(),
        1,
        0,
    );
    let big_float = stock_item(
        r#"{"sku":"A","delta":9007199254740992.0,"location_id":"L1"}"#.into(),
        1,
        0,
    );
    assert_eq!(
        winner_leaf_slots(&resolve_stock_crdt(&big, &big_float).winner.payload).len(),
        2,
        "9007199254740993 and its float neighbour are different deltas"
    );
}

proptest! {
    /// For any generated leaf, merging it with its float-respelled
    /// replay — in either argument order — carries the fact once.
    #[test]
    fn crdt_merge_absorbs_a_respelled_replay_of_any_leaf(
        leaf in stock_leaf(),
    ) {
        let value: Value = serde_json::from_str(&leaf).expect("generated leaf is JSON");
        let delta = value["delta"].as_i64().expect("leaf carries a delta");
        let respelled = format!(
            r#"{{"location_id":"L1","delta":{delta}.0,"sku":{}}}"#,
            value["sku"]
        );
        let plain = stock_item(leaf, 1, 0);
        let replay = stock_item(respelled, 1, 0);
        for merged in [
            resolve_stock_crdt(&plain, &replay).winner,
            resolve_stock_crdt(&replay, &plain).winner,
        ] {
            prop_assert_eq!(
                winner_leaf_slots(&merged.payload).len(),
                1,
                "respelled replay doubled the fact: {}",
                merged.payload
            );
        }
    }
}
