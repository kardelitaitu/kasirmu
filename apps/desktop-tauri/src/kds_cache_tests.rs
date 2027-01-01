use super::*;

/// One plausible cached ticket: `store` decides foreign vs own for
/// the session below (store-a / inst-a).
fn ticket(id: &str, line_id: &str, store: &str) -> crate::lan_server::KdsQueueTicket {
    crate::lan_server::KdsQueueTicket {
        order: kasirmu_core::KdsOrder {
            id: id.to_string(),
            sale_id: "sale-1".to_string(),
            store_id: Some(store.to_string()),
            target_instance_id: None,
            status: "pending".to_string(),
            items_summary: "Soup".to_string(),
            item_count: 1,
            display_number: Some(1),
            ticket_prefix: String::default(),
            received_at: "2026-12-31T00:00:00Z".to_string(),
            started_at: None,
            ready_at: None,
            served_at: None,
            prep_time_seconds: 0,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        },
        line_items: vec![kasirmu_core::KdsLineItem {
            id: line_id.to_string(),
            kds_order_id: id.to_string(),
            sku: "soup".to_string(),
            display_name: "Soup".to_string(),
            qty: 1,
            course: None,
            modifiers: Vec::new(),
            line_position: 0,
            item_status: "pending".to_string(),
            started_at: None,
            ready_at: None,
            served_at: None,
            created_at: "2026-12-31T00:00:00Z".to_string(),
        }],
        stations: vec!["station-1".to_string()],
    }
}

fn session() -> kasirmu_core::session::SessionContext {
    kasirmu_core::session::SessionContext::new(
        "user-1".to_string(),
        "role-1".to_string(),
        "terminal-1".to_string(),
        "store-a".to_string(),
        "inst-a".to_string(),
        "restaurant-pos".to_string(),
        None,
        0,
    )
}

fn cache(
    tickets: Vec<crate::lan_server::KdsQueueTicket>,
) -> std::sync::RwLock<crate::lan_server::KdsQueueSnapshot> {
    std::sync::RwLock::new(crate::lan_server::KdsQueueSnapshot {
        generated_at: "2026-12-31T00:00:00Z".to_string(),
        tickets,
    })
}

/// The snapshot is shared with the setup_lan rebuild, which refuses
/// a duplicate ticket id whole. A scoped refresh must heal the same
/// shape instead of carrying it over: two foreign copies of one id
/// are ambiguous (which store's lines/routing?), so neither may be
/// preserved for a reconnecting peer. A single foreign ticket and
/// this session's own ticket still classify normally.
#[test]
fn duplicate_foreign_tickets_are_dropped_not_carried_over() {
    let own = ticket("kds-a", "line-a", "store-a");
    let foreign = ticket("kds-foreign", "line-f1", "other-store");
    let dupe = ticket("kds-foreign", "line-f2", "other-store");
    let live = vec![own.order.clone()];
    let (reusable, carried) =
        scan_cached_kds_snapshot(&cache(vec![own, foreign, dupe]), Some(&session()), &live);
    assert!(reusable.contains_key("kds-a"), "own ticket stays reusable");
    assert!(
        carried.is_empty(),
        "duplicate foreign id must drop both copies, carried: {:?}",
        carried.iter().map(|t| &t.order.id).collect::<Vec<_>>()
    );
}

/// Order must not decide ambiguity: a foreign copy seen first does
/// not make the same id's own copy reusable. The duplicate is a
/// miss the caller re-reads live, and the foreign copy drops.
#[test]
fn foreign_copy_first_makes_the_same_id_a_miss() {
    let foreign = ticket("kds-a", "line-f1", "other-store");
    let own = ticket("kds-a", "line-a", "store-a");
    let live = vec![own.order.clone()];
    let (reusable, carried) =
        scan_cached_kds_snapshot(&cache(vec![foreign, own]), Some(&session()), &live);
    assert!(
        !reusable.contains_key("kds-a"),
        "a duplicated id is never a reuse source"
    );
    assert!(carried.is_empty(), "the foreign copy drops with the dupe");
}

/// A line id resident on two tickets is the same ambiguity across
/// the foreign boundary: when the foreign ticket is seen first, the
/// later collision must still drop it, or the published snapshot
/// carries one line on two tickets.
#[test]
fn foreign_ticket_sharing_a_line_id_with_a_later_ticket_drops() {
    let foreign = ticket("kds-foreign", "line-shared", "other-store");
    let own = ticket("kds-a", "line-shared", "store-a");
    let live = vec![own.order.clone()];
    let (reusable, carried) =
        scan_cached_kds_snapshot(&cache(vec![foreign, own]), Some(&session()), &live);
    assert!(
        !reusable.contains_key("kds-a"),
        "colliding own ticket is a miss"
    );
    assert!(
        carried.is_empty(),
        "foreign ticket sharing the line id must drop, carried: {:?}",
        carried.iter().map(|t| &t.order.id).collect::<Vec<_>>()
    );
}

/// An unresolvable session preserves nothing -- and that must cover
/// reuse, not just carry-over. Without a session the scan cannot
/// tell this store's tickets from a foreign store's, so classifying
/// every cached ticket as reusable let a same-id foreign ticket
/// lend another store's lines and station routing to a live order
/// (the exact lending the foreign arm exists to refuse), while the
/// foreign ticket itself was evicted. The caller re-reads lines
/// live on a miss, so returning no reuse is the safe heal.
#[test]
fn unresolvable_session_reuses_and_carries_nothing() {
    let own = ticket("kds-a", "line-a", "store-a");
    let foreign = ticket("kds-foreign", "line-f1", "other-store");
    let live = vec![own.order.clone(), foreign.order.clone()];
    let (reusable, carried) = scan_cached_kds_snapshot(&cache(vec![own, foreign]), None, &live);
    assert!(
        reusable.is_empty(),
        "no cached ticket may be a reuse source without a session, got: {:?}",
        reusable.keys().collect::<Vec<_>>()
    );
    assert!(
        carried.is_empty(),
        "an unresolvable session preserves nothing"
    );
}
