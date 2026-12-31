//! Property-based tests for the batch byte-budget accounting in
//! `lib.rs` (`estimate_item_bytes` / `build_batches_with_margin`).
//!
//! `lib_tests.rs` samples a worst-case corpus, but every corpus item
//! keeps the non-payload string fields short (a 200-char action, a
//! 500-char `last_error`, 64-char ids) because the envelope constant
//! was measured against those shapes. The fields themselves are
//! unbounded on the wire and in the queue table: a rejection reason
//! stored in `last_error`, a peer-minted tenant/terminal/sale id, or
//! an action carrying characters JSON must escape all ride in the
//! same request body the estimate is supposed to bound. These
//! strategies range over every string field at lengths past the
//! envelope constant, so the bound is checked as a property of the
//! item shape, not of the corpus that happened to be measured.
//!
//! Wired from `lib.rs` via
//! `#[cfg(test)] #[path = "lib_proptests.rs"] mod proptests;`.

use proptest::prelude::*;

use super::{build_batches_with_margin, estimate_item_bytes};
use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};

/// One character from the classes that change JSON size: plain,
/// quote/backslash (2 bytes), short escapes (2), other control
/// characters (6, `\u00XX`), and multi-byte UTF-8 (passes through).
fn wire_char() -> impl Strategy<Value = char> {
    prop_oneof![
        Just('a'),
        Just('"'),
        Just('\\'),
        Just('\n'),
        Just('\t'),
        Just('\u{1}'),
        Just('\u{1f}'),
        Just('é'),
        Just('😀'),
        any::<char>(),
    ]
}

fn wire_string(max_chars: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(wire_char(), 0..=max_chars).prop_map(|chars| chars.into_iter().collect())
}

prop_compose! {
    fn wire_item()(
        id in wire_string(64),
        action in wire_string(128),
        payload in wire_string(256),
        last_error in prop::option::of(wire_string(2048)),
        tenant_id in wire_string(256),
        created_at in wire_string(64),
        synced_at in prop::option::of(wire_string(64)),
        origin_terminal_id in prop::option::of(wire_string(256)),
        sale_id in prop::option::of(wire_string(256)),
        retry_count in any::<i64>(),
        v in any::<u32>(),
        status in 0usize..3,
        priority in 0usize..3,
    ) -> OfflineQueueItem {
        let mut item = OfflineQueueItem::new(action, payload);
        item.id = id;
        item.last_error = last_error;
        item.tenant_id = tenant_id;
        item.created_at = created_at;
        item.synced_at = synced_at;
        item.origin_terminal_id = origin_terminal_id;
        item.sale_id = sale_id;
        item.retry_count = retry_count;
        item.v = v;
        item.status = [
            OfflineQueueStatus::Pending,
            OfflineQueueStatus::Synced,
            OfflineQueueStatus::Failed,
        ][status];
        item.priority = [
            SyncPriority::Critical,
            SyncPriority::Normal,
            SyncPriority::Low,
        ][priority];
        item
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// THE bound batching rests on, over the whole item shape: the
    /// estimate never under-counts the serialised item, however long
    /// or escape-heavy ANY of its string fields is. An under-count
    /// lets `build_batches` fill a request past `MAX_BATCH_BYTES`
    /// (and lets the cloud pull pager hand back an over-budget
    /// page), so the batch the budget exists to prevent is sent.
    #[test]
    fn estimate_never_under_counts_any_string_field(item in wire_item()) {
        let actual = serde_json::to_vec(&item)
            .expect("a queue item always serialises")
            .len();
        let estimate = estimate_item_bytes(&item);
        prop_assert!(
            estimate >= actual,
            "estimate {estimate} < actual {actual} for item {item:?}"
        );
    }

    /// Batch accounting conservation: every item lands in exactly
    /// one batch, no batch is empty, and a multi-item batch's
    /// charged bytes (estimate + per-item margin) never exceed the
    /// budget — only a lone oversized item may.
    #[test]
    fn batches_conserve_items_and_respect_the_charged_budget(
        items in prop::collection::vec(wire_item(), 0..=12),
        max_bytes in 0usize..=32_768,
        margin in 0usize..=256,
    ) {
        let batches = build_batches_with_margin(&items, max_bytes, margin);
        let mut batched_ids: Vec<&str> = batches
            .iter()
            .flat_map(|batch| batch.iter().map(|item| item.id.as_str()))
            .collect();
        let mut expected_ids: Vec<&str> =
            items.iter().map(|item| item.id.as_str()).collect();
        batched_ids.sort_unstable();
        expected_ids.sort_unstable();
        prop_assert_eq!(batched_ids, expected_ids);
        for batch in &batches {
            prop_assert!(!batch.is_empty(), "no empty batches");
            if batch.len() > 1 {
                let charged: usize = batch
                    .iter()
                    .map(|item| estimate_item_bytes(item) + margin)
                    .sum();
                prop_assert!(
                    charged <= max_bytes,
                    "multi-item batch charged {charged} > budget {max_bytes}"
                );
            }
        }
    }
}
