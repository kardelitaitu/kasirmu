use super::*;
use kasirmu_core::offline::{OfflineQueueStatus, SyncPriority};

fn sample_item(id: &str, action: &str, payload: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.into(),
        action: action.into(),
        payload: payload.into(),
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: "default".into(),
        created_at: "2026-10-07T01:00:00Z".into(),
        synced_at: None,
        priority: SyncPriority::Normal,
        origin_terminal_id: Some("tablet-a".into()),
        sale_id: None,
        v: 1,
    }
}

#[test]
fn crdt_delta_broadcast_serde_roundtrip() {
    let item = sample_item(
        "q-1",
        "stock.adjusted",
        r#"{"sku":"COFFEE","qty_delta":-2}"#,
    );
    let event = CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
        batch: vec![item],
        origin_terminal_id: "tablet-a".into(),
        occurred_at: "2026-10-07T01:00:00Z".into(),
    });

    let json = serde_json::to_string(&event).unwrap();
    assert!(json.starts_with(CRDT_EVENT_TAG_PREFIX));
    assert!(json.contains("crdt.delta_broadcast"));
    assert!(json.contains("COFFEE"));

    let back: CrdtSyncEvent = serde_json::from_str(&json).unwrap();
    match back {
        CrdtSyncEvent::DeltaBroadcast(b) => {
            assert_eq!(b.origin_terminal_id, "tablet-a");
            assert_eq!(b.batch.len(), 1);
            assert_eq!(b.batch[0].action, "stock.adjusted");
            assert_eq!(b.batch[0].payload, r#"{"sku":"COFFEE","qty_delta":-2}"#);
        }
    }
}

#[tokio::test]
async fn crdt_sync_handler_broadcasts_json() {
    let (tx, mut rx) = broadcast::channel(16);
    let handler = CrdtSyncHandler { tx };

    let item = sample_item("q-2", "stock.adjusted", r#"{"sku":"TEA","qty_delta":5}"#);
    let event = CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
        batch: vec![item],
        origin_terminal_id: "tablet-b".into(),
        occurred_at: "2026-10-07T01:05:00Z".into(),
    });

    handler.handle(&event).unwrap();

    let received = rx.recv().await.unwrap();
    assert!(received.starts_with(CRDT_EVENT_TAG_PREFIX));
    assert!(received.contains("TEA"));
}

/// A delta batch belongs to exactly one store. Applying it to every open store
/// let store A's mutations land in store B and carried the wire's tenant into
/// B's outbox — the `LAN-DELTA-APPLIED-TO-EVERY-STORE-01` defect.
#[test]
fn a_delta_belongs_only_to_a_store_with_the_same_tenant() {
    use crate::crdt_sync::delta_belongs_to_store;

    assert!(
        delta_belongs_to_store(Some("tenant-a"), Some("tenant-a")),
        "the owning store must receive its own delta"
    );
    assert!(
        !delta_belongs_to_store(Some("tenant-b"), Some("tenant-a")),
        "another tenant's store must not receive it"
    );
    // Legacy shapes keep replicating: an unstamped store, an unstamped batch, and
    // an empty string read as "unknown" rather than as a tenant called "".
    assert!(delta_belongs_to_store(None, Some("tenant-a")));
    assert!(delta_belongs_to_store(Some("tenant-a"), None));
    assert!(delta_belongs_to_store(None, None));
}

/// The tag fn and the domain-event name are the demux keys peers and the
/// event bus route on; pin both spellings, plus the handler classification.
#[test]
fn crdt_tag_event_name_and_handler_type_are_pinned() {
    let event = CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
        batch: vec![],
        origin_terminal_id: String::default(),
        occurred_at: "2026-12-25T00:00:00Z".into(),
    });
    assert_eq!(event.tag(), EVENT_CRDT_DELTA_BROADCAST);
    assert_eq!(event.tag(), "crdt.delta_broadcast");
    assert_eq!(event.event_name(), "crdt.sync");
    let (tx, _rx) = broadcast::channel(1);
    assert_eq!(
        CrdtSyncHandler { tx }.handler_type(),
        HandlerType::PluginBridge
    );
}

/// An empty tenant string is "not stamped", not a tenant named `""`. Both
/// production callers filter empties to `None` before calling, and the
/// legacy-replication rule documented on the fn must hold even if a future
/// caller forgets: an unstamped side never refuses a batch.
#[test]
fn an_empty_tenant_counts_as_unstamped_not_as_a_tenant() {
    assert!(delta_belongs_to_store(Some(""), Some("tenant-a")));
    assert!(delta_belongs_to_store(Some("tenant-a"), Some("")));
    assert!(delta_belongs_to_store(Some(""), Some("")));
    // Genuinely different stamped tenants still refuse.
    assert!(!delta_belongs_to_store(Some("tenant-b"), Some("tenant-a")));
}

/// Surrounding whitespace is paste noise on either side of the
/// single-delta gate too, exactly as the batch gate already treats
/// it: a padded stored/wire tenant names the same tenant, and a
/// whitespace-only tenant is unstamped, not a tenant named spaces
/// that refuses (or is refused by) every real batch.
#[test]
fn a_padded_or_blank_tenant_is_trimmed_before_the_delta_gate() {
    assert!(delta_belongs_to_store(Some(" tenant-a "), Some("tenant-a")));
    assert!(delta_belongs_to_store(
        Some("tenant-a"),
        Some("\ttenant-a\n")
    ));
    assert!(delta_belongs_to_store(Some("   "), Some("tenant-a")));
    assert!(delta_belongs_to_store(Some("tenant-a"), Some("  ")));
    assert!(!delta_belongs_to_store(
        Some(" tenant-b "),
        Some("tenant-a")
    ));
}
