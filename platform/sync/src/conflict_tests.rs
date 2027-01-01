//! Unit tests for conflict resolution (`conflict.rs`): legacy
//! created-at LWW fallback, version LWW (ties, missing/negative/zero/
//! large versions, extra payload fields), sale status DAG ordering
//! (P3 completed-sale immutability, void/refund precedence), stock
//! CRDT merge edge cases (invalid payloads, retry/last_error/tenant
//! preservation), ADR-21 dispatch prefixes (setting.*, preference.*),
//! and the payload field extractors. Extracted from the inline
//! `mod tests` in `conflict.rs` (F-018).

use super::*;
use kasirmu_core::offline::OfflineQueueStatus;

fn make_item(created_at: &str, action: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: uuid::Uuid::now_v7().to_string(),
        action: action.to_owned(),
        payload: "{}".to_owned(),
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        created_at: created_at.to_owned(),
        synced_at: None,
        tenant_id: "default".into(),
        priority: kasirmu_core::offline::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

fn make_item_with_version(
    created_at: &str,
    action: &str,
    version: i64,
    extra: &str,
) -> OfflineQueueItem {
    let payload = if extra.is_empty() {
        format!(r#"{{"version":{version}}}"#)
    } else {
        format!(r#"{{"version":{version},{extra}}}"#)
    };
    OfflineQueueItem {
        id: uuid::Uuid::now_v7().to_string(),
        action: action.to_owned(),
        payload,
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        created_at: created_at.to_owned(),
        synced_at: None,
        tenant_id: "default".into(),
        priority: kasirmu_core::offline::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

fn make_sale_item(created_at: &str, action: &str, status: &str, version: i64) -> OfflineQueueItem {
    make_item_with_version(
        created_at,
        action,
        version,
        &format!(r#""status":"{status}""#),
    )
}

fn make_stock_item(created_at: &str, action: &str, delta: i64, sku: &str) -> OfflineQueueItem {
    let payload = format!(r#"{{"sku":"{sku}","delta":{delta}}}"#);
    OfflineQueueItem {
        id: uuid::Uuid::now_v7().to_string(),
        action: action.to_owned(),
        payload,
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        created_at: created_at.to_owned(),
        synced_at: None,
        tenant_id: "default".into(),
        priority: kasirmu_core::offline::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

// ── Legacy LWW tests (unchanged) ─────────────────────────────

#[test]
fn lww_local_wins_when_newer() {
    let local = make_item("2025-06-01T12:00:00.000Z", "complete_sale");
    let remote = make_item("2025-06-01T10:00:00.000Z", "complete_sale");
    let resolved = resolve_lww(&local, &remote);
    assert_eq!(resolved.winner.id, local.id);
}

#[test]
fn lww_remote_wins_when_newer() {
    let local = make_item("2025-06-01T10:00:00.000Z", "complete_sale");
    let remote = make_item("2025-06-01T12:00:00.000Z", "complete_sale");
    let resolved = resolve_lww(&local, &remote);
    assert_eq!(resolved.winner.id, remote.id);
}

#[test]
fn lww_remote_wins_on_tie() {
    let local = make_item("2025-06-01T12:00:00.000Z", "complete_sale");
    let remote = make_item("2025-06-01T12:00:00.000Z", "complete_sale");
    let resolved = resolve_lww(&local, &remote);
    assert_eq!(resolved.winner.id, remote.id);
}

/// Created-at LWW must order by the instant a stamp names, not by
/// its spelling — the twin of the anchor fix
/// (`canonical_anchor_stamp`): the ingest gate accepts every
/// RFC 3339 offset and the legacy SQLite naive shape, so an
/// offset-spelled item is a legitimate producer shape, yet
/// comparing the text let wall-clock digits decide. A
/// `12:00+07:00` write (05:00Z) beat a real 10:00Z write, and
/// the mirror pair lost the same way, so the stale side won and
/// the newer local row was marked resolved behind it. Same
/// instant in two spellings is a tie (remote wins), and a stamp
/// naming no instant (garbage, date-only, zone-less `T` form —
/// all shapes the ingest gate refuses) never beats a real one.
#[test]
fn created_at_lww_compares_instants_not_spellings() {
    for (local_ts, remote_ts, local_wins) in [
        // Offset digits ahead, instant behind: 12:00+07:00 is 05:00Z.
        (
            "2025-06-01T12:00:00+07:00",
            "2025-06-01T10:00:00.000Z",
            false,
        ),
        // Mirror: the newer instant must win from the local side too.
        (
            "2025-06-01T10:00:00.000Z",
            "2025-06-01T12:00:00+07:00",
            true,
        ),
        // Offset digits behind, instant ahead: 08:00-05:00 is 13:00Z.
        (
            "2025-06-01T08:00:00-05:00",
            "2025-06-01T12:00:00.000Z",
            true,
        ),
        (
            "2025-06-01T12:00:00.000Z",
            "2025-06-01T08:00:00-05:00",
            false,
        ),
        // Same instant, different spellings: a tie, so remote wins.
        (
            "2025-06-01T17:00:00+07:00",
            "2025-06-01T10:00:00.000Z",
            false,
        ),
        (
            "2025-06-01T10:00:00+00:00",
            "2025-06-01T10:00:00.000Z",
            false,
        ),
        ("2025-06-01T10:00:00.5Z", "2025-06-01T10:00:00.500Z", false),
        // Fractional precision orders within the second.
        ("2025-06-01T10:00:00.500Z", "2025-06-01T10:00:00.250Z", true),
        // Legacy SQLite naive shape reads as UTC; its space
        // separator sorted before every `T` stamp textually.
        ("2025-06-01 12:00:00", "2025-06-01T10:00:00.000Z", true),
        ("2025-06-01T10:00:00.000Z", "2025-06-01 12:00:00", false),
        // A stamp naming no instant never beats a real one,
        // whichever side carries it.
        ("zzzz-not-a-timestamp", "2025-06-01T10:00:00.000Z", false),
        ("2025-06-01T10:00:00.000Z", "zzzz-not-a-timestamp", true),
        ("2025-06-02", "2025-06-01T10:00:00.000Z", false),
        ("2025-06-01T10:00:00.000Z", "2025-06-02", true),
        ("2025-06-01T12:00:00", "2025-06-01T10:00:00.000Z", false),
    ] {
        let local = make_item(local_ts, "payment.recorded");
        let remote = make_item(remote_ts, "payment.recorded");
        let winner = resolve_lww(&local, &remote).winner;
        assert_eq!(
            winner.id == local.id,
            local_wins,
            "created_at {local_ts:?} vs {remote_ts:?}"
        );
        // The dispatched fallback (payment.recorded has no version
        // or status axis) must agree with the bare resolver.
        let winner = resolve_conflict(&local, &remote).winner;
        assert_eq!(
            winner.id == local.id,
            local_wins,
            "dispatched created_at {local_ts:?} vs {remote_ts:?}"
        );
    }

    // The version-LWW missing-version fallback is the same axis:
    // location.* carries no version today, so this is its live rule.
    let local = make_item("2025-06-01T12:00:00+07:00", "location.updated");
    let remote = make_item("2025-06-01T10:00:00.000Z", "location.updated");
    assert_eq!(
        resolve_version_lww(&local, &remote).winner.id,
        remote.id,
        "offset-spelled older instant must lose the version fallback"
    );
    assert_eq!(
        resolve_conflict(&local, &remote).winner.id,
        remote.id,
        "dispatched location conflict must agree"
    );
}

#[test]
fn lww_different_actions() {
    let local = make_item("2025-06-01T12:00:00.000Z", "create_product");
    let remote = make_item("2025-06-01T10:00:00.000Z", "delete_product");
    let resolved = resolve_lww(&local, &remote);
    assert_eq!(resolved.winner.action, "create_product");
}

#[test]
fn lww_empty_payload() {
    let mut local = make_item("2025-06-01T12:00:00.000Z", "test");
    let mut remote = make_item("2025-06-01T10:00:00.000Z", "test");
    local.payload = String::new();
    remote.payload = String::new();
    let resolved = resolve_lww(&local, &remote);
    assert!(resolved.winner.payload.is_empty());
}

// ── Version LWW tests ─────────────────────────────────────────

#[test]
fn version_lww_local_wins_higher_version() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", 5, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "product.update", 3, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "local should win with version 5 > 3"
    );
}

#[test]
fn version_lww_remote_wins_higher_version() {
    let local = make_item_with_version("2025-06-01T12:00:00.000Z", "product.update", 2, "");
    let remote = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", 7, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "remote should win with version 7 > 2"
    );
}

#[test]
fn version_lww_remote_wins_on_tie() {
    let local = make_item_with_version("2025-06-01T12:00:00.000Z", "product.update", 4, "");
    let remote = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", 4, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "remote should win on version tie (server-authoritative)"
    );
}

#[test]
fn version_lww_local_has_version_remote_missing() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", 3, "");
    let remote = make_item("2025-06-01T12:00:00.000Z", "product.update");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "local should win when remote lacks version"
    );
}

#[test]
fn version_lww_remote_has_version_local_missing() {
    let local = make_item("2025-06-01T10:00:00.000Z", "product.update");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "product.update", 3, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "remote should win when local lacks version"
    );
}

#[test]
fn version_lww_both_missing_falls_back_to_created_at() {
    let local = make_item("2025-06-01T12:00:00.000Z", "product.update");
    let remote = make_item("2025-06-01T10:00:00.000Z", "product.update");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "should fall back to created_at when both lack version"
    );
}

#[test]
fn version_lww_applied_to_category_action() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "category.update", 2, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "category.update", 5, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(resolved.winner.id, remote.id);
}

#[test]
fn version_lww_applied_to_tax_action() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "tax.update", 1, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "tax.update", 1, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(resolved.winner.id, remote.id, "tie → remote wins");
}

// ── Sale LWW tests ────────────────────────────────────────────

#[test]
fn sale_lww_completed_wins_over_pending() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "pending", 1);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "completed", 1);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "completed sale should win over pending (even though local is newer)"
    );
}

#[test]
fn sale_lww_voided_wins_over_completed() {
    let local = make_sale_item("2025-06-01T10:00:00.000Z", "void_sale", "voided", 3);
    let remote = make_sale_item("2025-06-01T12:00:00.000Z", "void_sale", "completed", 2);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "voided should win over completed (status DAG)"
    );
}

#[test]
fn sale_lww_refunded_is_highest() {
    let local = make_sale_item("2025-06-01T10:00:00.000Z", "refund_sale", "refunded", 5);
    let remote = make_sale_item("2025-06-01T12:00:00.000Z", "refund_sale", "voided", 4);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "refunded should win over voided"
    );
}

#[test]
fn sale_lww_same_status_falls_back_to_version() {
    let local = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "completed", 10);
    let remote = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "completed", 8);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "same status → higher version (10 > 8) should win"
    );
}

#[test]
fn sale_lww_same_status_same_version_remote_wins() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "completed", 7);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "completed", 7);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "same status + same version → remote wins (server-authoritative)"
    );
}

#[test]
fn sale_lww_active_cannot_override_completed() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "active", 1);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "completed", 5);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "active cannot override completed (status DAG)"
    );
}

#[test]
fn sale_lww_unknown_status_ranked_zero() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "unknown", 1);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "active", 1);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "unknown status (rank 0) should lose to active (rank 1)"
    );
}

#[test]
fn sale_lww_both_unknown_falls_back_to_version() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "weird", 9);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "strange", 5);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "both unknown (rank 0) → higher version (9 > 5) wins"
    );
}

// ── Stock CRDT merge tests ────────────────────────────────────

#[test]
fn stock_crdt_merged_payload_contains_both_deltas() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 10, "COFFEE");
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", -3, "COFFEE");
    let resolved = resolve_stock_crdt(&local, &remote);

    // Winner is a new merged item with both deltas.
    let winner_payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(winner_payload["local"]["delta"], 10);
    assert_eq!(winner_payload["remote"]["delta"], -3);
    assert_eq!(winner_payload["merge_type"], "crdt_delta");
    assert_eq!(resolved.winner.action, "stock.adjusted");
}

#[test]
fn stock_crdt_preserves_local_and_remote_references() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 5, "BAGEL");
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", -2, "BAGEL");
    let resolved = resolve_stock_crdt(&local, &remote);

    assert!(resolved.local.is_some());
    assert!(resolved.remote.is_some());
    assert_eq!(resolved.local.unwrap().id, local.id);
    assert_eq!(resolved.remote.unwrap().id, remote.id);
}

#[test]
fn stock_crdt_winner_has_new_id() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 1, "TEA");
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", 2, "TEA");
    let resolved = resolve_stock_crdt(&local, &remote);

    assert_ne!(resolved.winner.id, local.id);
    assert_ne!(resolved.winner.id, remote.id);
    assert!(!resolved.winner.id.is_empty());
}

#[test]
fn stock_crdt_handles_invalid_payload_gracefully() {
    let mut local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 1, "MILK");
    let mut remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", 2, "MILK");
    local.payload = "not-json".into();
    remote.payload = "also-not-json".into();
    let resolved = resolve_stock_crdt(&local, &remote);

    // Should not panic — an unparseable payload is one null side ("no
    // fact to offer", which the appliers skip). Two unparseable sides
    // collapse to ONE null: keeping both made every self-merge double
    // the null count (see the malformed self-merge pin below).
    let winner_payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(winner_payload["local"], Value::Null);
    assert!(winner_payload.get("remote").is_none(), "{winner_payload}");
}

// ── Resolve conflict dispatch tests ───────────────────────────

#[test]
fn dispatch_uses_version_lww_for_product() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", 5, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "product.update", 3, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "product.* should use version LWW"
    );
}

#[test]
fn dispatch_uses_version_lww_for_category() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "category.update", 2, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "category.update", 5, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "category.* should use version LWW"
    );
}

#[test]
fn dispatch_uses_version_lww_for_tax() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "tax.update", 1, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "tax.update", 1, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "tax.* should use version LWW"
    );
}

#[test]
fn dispatch_uses_version_lww_for_user() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "user.update", 3, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "user.update", 1, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "user.* should use version LWW"
    );
}

#[test]
fn dispatch_uses_version_lww_for_staff() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "staff.update", 2, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "staff.update", 4, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "staff.* should use version LWW"
    );
}

#[test]
fn dispatch_uses_sale_lww_for_complete_sale() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "pending", 1);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "completed", 5);
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "complete_sale should use sale LWW (completed > pending)"
    );
}

#[test]
fn dispatch_uses_sale_lww_for_void_sale() {
    let local = make_sale_item("2025-06-01T10:00:00.000Z", "void_sale", "voided", 3);
    let remote = make_sale_item("2025-06-01T12:00:00.000Z", "void_sale", "completed", 2);
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "void_sale should use sale LWW (voided > completed)"
    );
}

#[test]
fn dispatch_uses_sale_lww_for_refund_sale() {
    let local = make_sale_item("2025-06-01T10:00:00.000Z", "refund_sale", "active", 1);
    let remote = make_sale_item("2025-06-01T12:00:00.000Z", "refund_sale", "refunded", 5);
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "refund_sale should use sale LWW"
    );
}

#[test]
fn dispatch_uses_sale_lww_for_finalize_sale_in_both_directions() {
    // finalize_sale is a sale-family transition (pending -> completed,
    // the cloud webhook producer enqueues {"sale_id": ...}), so a
    // finalize/complete conflict must resolve by the status DAG
    // whichever side is local. It used to fall through to created-at
    // LWW when finalize was the LOCAL action while complete-local
    // used the DAG: the same pair resolved by different strategies
    // depending on direction, and a newer-but-less-advanced complete
    // beat an older finalize.
    let finalize = make_sale_item("2025-06-01T10:00:00.000Z", "finalize_sale", "completed", 1);
    let complete = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "pending", 5);
    let resolved = resolve_conflict(&finalize, &complete);
    assert_eq!(
        resolved.winner.id, finalize.id,
        "finalize local: completed must beat newer pending by the DAG"
    );
    let resolved = resolve_conflict(&complete, &finalize);
    assert_eq!(
        resolved.winner.id, finalize.id,
        "finalize remote: same pair, same winner"
    );
}

#[test]
fn dispatch_uses_sale_lww_for_sale_prefix() {
    let local = make_sale_item("2025-06-01T10:00:00.000Z", "sale.hold", "pending", 1);
    let remote = make_sale_item("2025-06-01T12:00:00.000Z", "sale.hold", "completed", 5);
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "sale.* should use sale LWW (completed > pending)"
    );
}

#[test]
fn dispatch_uses_stock_crdt_for_stock_adjusted() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 10, "COFFEE");
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", -3, "COFFEE");
    let resolved = resolve_conflict(&local, &remote);

    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(
        payload["merge_type"], "crdt_delta",
        "stock.* should use CRDT merge"
    );
}

#[test]
fn dispatch_uses_stock_crdt_for_stock_movement() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.movement", 5, "BAGEL");
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.movement", -1, "BAGEL");
    let resolved = resolve_conflict(&local, &remote);

    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(
        payload["merge_type"], "crdt_delta",
        "stock.movement should use CRDT merge"
    );
}

#[test]
fn dispatch_fallback_to_lww_for_unknown_action() {
    // G3.2: not LWW any more — an unknown action never wins, so the
    // local item is preserved whichever side is newer (see the tie
    // case below, where LWW crowned the remote).
    let local = make_item("2025-06-01T12:00:00.000Z", "unknown.action");
    let remote = make_item("2025-06-01T10:00:00.000Z", "unknown.action");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "unknown action must preserve the local item"
    );
}

#[test]
fn dispatch_unknown_never_wins_even_on_tie() {
    // G3.2 inverted this pin: the fallback tie used to crown the
    // remote (server-authoritative), marking the local row resolved
    // behind an action this build does not implement.
    let local = make_item("2025-06-01T12:00:00.000Z", "mystery.op");
    let remote = make_item("2025-06-01T12:00:00.000Z", "mystery.op");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "unknown action tie → local preserved, never a remote win"
    );
}

// ── Edge cases ───────────────────────────────────────────────

#[test]
fn resolved_item_preserves_both_items() {
    let local = make_item("2025-06-01T10:00:00.000Z", "update");
    let remote = make_item("2025-06-01T12:00:00.000Z", "update");
    let resolved = resolve_lww(&local, &remote);
    assert!(resolved.local.is_some());
    assert!(resolved.remote.is_some());
    assert_eq!(resolved.local.unwrap().id, local.id);
    assert_eq!(resolved.remote.unwrap().id, remote.id);
}

#[test]
fn resolved_item_debug() {
    let local = make_item("2025-06-01T10:00:00.000Z", "update");
    let remote = make_item("2025-06-01T12:00:00.000Z", "update");
    let resolved = resolve_lww(&local, &remote);
    let debug = format!("{resolved:?}");
    assert!(debug.contains(&local.id));
    assert!(debug.contains(&remote.id));
}

#[test]
fn version_lww_preserves_extra_payload_fields() {
    let local = make_item_with_version(
        "2025-06-01T10:00:00.000Z",
        "product.update",
        3,
        r#""name":"Coffee","price":15000"#,
    );
    let remote = make_item_with_version(
        "2025-06-01T12:00:00.000Z",
        "product.update",
        1,
        r#""name":"Tea","price":10000"#,
    );
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(resolved.winner.id, local.id);

    // Winner payload should still contain the extra fields.
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(payload["name"], "Coffee");
    assert_eq!(payload["price"], 15000);
}

#[test]
fn extract_version_from_valid_payload() {
    assert_eq!(extract_version(r#"{"version":5}"#), Some(5));
    assert_eq!(extract_version(r#"{"version":0}"#), Some(0));
    assert_eq!(extract_version(r#"{"version":-1}"#), Some(-1));
}

#[test]
fn extract_version_from_invalid_payload() {
    assert_eq!(extract_version("not-json"), None);
    assert_eq!(extract_version(r#"{"no_version":1}"#), None);
    assert_eq!(extract_version(r#"{"version":"abc"}"#), None);
    assert_eq!(extract_version(""), None);
}

#[test]
fn extract_status_from_valid_payload() {
    assert_eq!(
        extract_status(r#"{"status":"completed"}"#),
        Some("completed".into())
    );
    assert_eq!(
        extract_status(r#"{"status":"pending"}"#),
        Some("pending".into())
    );
}

#[test]
fn extract_status_from_invalid_payload() {
    assert_eq!(extract_status("not-json"), None);
    assert_eq!(extract_status(r#"{"no_status":true}"#), None);
    assert_eq!(extract_status(r#"{"status":123}"#), None);
}

#[test]
fn sale_status_rank_ordering() {
    assert_eq!(sale_status_rank("active"), 1);
    assert_eq!(sale_status_rank("pending"), 2);
    assert_eq!(sale_status_rank("completed"), 3);
    assert_eq!(sale_status_rank("voided"), 4);
    assert_eq!(sale_status_rank("refunded"), 5);
    assert_eq!(sale_status_rank("unknown"), 0);
}

#[test]
fn p3_completed_sale_immutable_over_active_mutation() {
    let completed_sale =
        make_sale_item("2026-07-24T10:00:00.000Z", "complete_sale", "completed", 1);
    let active_mutation = make_sale_item("2026-07-24T12:00:00.000Z", "sale.update", "active", 2);

    let resolved = resolve_conflict(&completed_sale, &active_mutation);
    assert_eq!(
        resolved.winner.id, completed_sale.id,
        "Completed sale must stand immutable over non-terminal active edit"
    );
}

#[test]
fn p3_void_sale_wins_over_completed_sale() {
    let completed_sale =
        make_sale_item("2026-07-24T10:00:00.000Z", "complete_sale", "completed", 1);
    let void_sale = make_sale_item("2026-07-24T10:05:00.000Z", "void_sale", "voided", 1);

    let resolved = resolve_conflict(&completed_sale, &void_sale);
    assert_eq!(
        resolved.winner.id, void_sale.id,
        "Voided status (rank 3) must take precedence over completed status (rank 2)"
    );
}

#[test]
fn p3_refund_sale_wins_over_completed_sale() {
    let completed_sale =
        make_sale_item("2026-07-24T10:00:00.000Z", "complete_sale", "completed", 1);
    let refund_sale = make_sale_item("2026-07-24T10:10:00.000Z", "refund_sale", "refunded", 1);

    let resolved = resolve_conflict(&completed_sale, &refund_sale);
    assert_eq!(
        resolved.winner.id, refund_sale.id,
        "Refunded status (rank 4) must take precedence over completed status (rank 2)"
    );
}

#[test]
fn p3_settings_dispatch_version_lww() {
    let local_setting = make_item_with_version(
        "2026-07-24T10:00:00.000Z",
        "settings.update",
        5,
        r#""store_name":"OZ Store Main""#,
    );
    let remote_setting = make_item_with_version(
        "2026-07-24T12:00:00.000Z",
        "settings.update",
        3,
        r#""store_name":"OZ Store Stale""#,
    );

    let resolved = resolve_conflict(&local_setting, &remote_setting);
    assert_eq!(
        resolved.winner.id, local_setting.id,
        "Settings conflict must use Version LWW (v5 > v3)"
    );
}

#[test]
fn p3_stock_crdt_delta_merge_preserves_both() {
    let local_stock = make_stock_item("2026-07-24T10:00:00.000Z", "stock.adjusted", -5, "SKU-100");
    let remote_stock = make_stock_item("2026-07-24T10:01:00.000Z", "stock.adjusted", -2, "SKU-100");

    let resolved = resolve_conflict(&local_stock, &remote_stock);
    let winner_payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(winner_payload["merge_type"], "crdt_delta");
    assert_eq!(winner_payload["local"]["delta"], -5);
    assert_eq!(winner_payload["remote"]["delta"], -2);
}

// ── NEW TESTS: gaps identified in TDD analysis ───────────────────

// ── setting.* and preference.* dispatch ──────────────────────────

#[test]
fn dispatch_uses_version_lww_for_setting_prefix() {
    let local = make_item_with_version(
        "2025-06-01T10:00:00.000Z",
        "setting.update",
        5,
        r#""store_name":"OZ Main""#,
    );
    let remote = make_item_with_version(
        "2025-06-01T12:00:00.000Z",
        "setting.update",
        3,
        r#""store_name":"OZ Stale""#,
    );
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "setting.* should use version LWW (v5 > v3)"
    );
}

#[test]
fn dispatch_uses_version_lww_for_preference_prefix() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "preference.update", 2, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "preference.update", 4, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "preference.* should use version LWW (v4 > v2)"
    );
}

#[test]
fn dispatch_uses_version_lww_for_user_prefix() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "user.create", 1, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "user.create", 3, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "user.* should use version LWW (v3 > v1)"
    );
}

#[test]
fn dispatch_uses_version_lww_for_staff_prefix() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "staff.update", 7, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "staff.update", 2, "");
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "staff.* should use version LWW (v7 > v2)"
    );
}

// ── Negative and zero version numbers ────────────────────────────

#[test]
fn version_lww_negative_version() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", -1, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "product.update", 0, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "version 0 > -1, remote should win"
    );
}

#[test]
fn version_lww_zero_vs_zero_remote_wins() {
    let local = make_item_with_version("2025-06-01T12:00:00.000Z", "product.update", 0, "");
    let remote = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", 0, "");
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "version 0 == 0 tie → remote wins"
    );
}

// ── CRDT merge edge cases ────────────────────────────────────────

#[test]
fn stock_crdt_mixed_valid_invalid_payloads() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 10, "COFFEE");
    let mut remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", -3, "COFFEE");
    remote.payload = "not-json".into();
    let resolved = resolve_stock_crdt(&local, &remote);

    let winner_payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    // Local is valid JSON, remote is invalid → null.
    assert_eq!(winner_payload["local"]["delta"], 10);
    assert_eq!(winner_payload["remote"], Value::Null);
    assert_eq!(winner_payload["merge_type"], "crdt_delta");
}

#[test]
fn stock_crdt_preserves_retry_count_max() {
    let mut local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 5, "TEA");
    local.retry_count = 3;
    let mut remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", 2, "TEA");
    remote.retry_count = 7;
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(
        resolved.winner.retry_count, 7,
        "winner should have max retry_count"
    );
}

#[test]
fn stock_crdt_preserves_last_error_from_either() {
    let mut local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 5, "MILK");
    local.last_error = Some("local error".into());
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", 2, "MILK");
    // remote has no last_error → local's is preserved.
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(
        resolved.winner.last_error.as_deref(),
        Some("local error"),
        "winner should preserve local last_error when remote has none"
    );
}

#[test]
fn stock_crdt_prefers_local_last_error_when_both_present() {
    let mut local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 5, "MILK");
    local.last_error = Some("local error".into());
    let mut remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", 2, "MILK");
    remote.last_error = Some("remote error".into());
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(
        resolved.winner.last_error.as_deref(),
        Some("local error"),
        "winner should prefer local last_error when both present"
    );
}

#[test]
fn stock_crdt_preserves_tenant_id() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.adjusted", 5, "SUGAR");
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.adjusted", 2, "SUGAR");
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(
        resolved.winner.tenant_id, "default",
        "winner should preserve tenant_id"
    );
}

// ── Sale LWW with missing/empty status ───────────────────────────

#[test]
fn sale_lww_missing_status_falls_back_to_version() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "complete_sale", 5, "");
    let remote = make_item_with_version("2025-06-01T12:00:00.000Z", "complete_sale", 3, "");
    let resolved = resolve_sale_lww(&local, &remote);
    // Both have no status → rank 0 for both → falls back to version LWW.
    assert_eq!(
        resolved.winner.id, local.id,
        "missing status on both → version LWW (v5 > v3)"
    );
}

#[test]
fn sale_lww_empty_status_ranked_zero() {
    let mut local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "completed", 1);
    // Override payload to have empty status string.
    local.payload = r#"{"status":""}"#.into();
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "active", 1);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "empty status (rank 0) loses to active (rank 1)"
    );
}

// ── Sale status rank ordering completeness ────────────────────────

#[test]
fn sale_status_rank_refunded_over_voided() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "refund_sale", "refunded", 1);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "void_sale", "voided", 1);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "refunded (rank 4) > voided (rank 3)"
    );
}

#[test]
fn sale_status_rank_completed_over_pending() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "pending", 1);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "completed", 1);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "completed (rank 2) > pending (rank 1)"
    );
}

#[test]
fn sale_status_rank_pending_over_active() {
    let local = make_sale_item("2025-06-01T10:00:00.000Z", "sale.update", "active", 1);
    let remote = make_sale_item("2025-06-01T12:00:00.000Z", "sale.update", "pending", 1);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "pending (rank 1) > active (rank 0)"
    );
}

// ── CRDT merge action preservation ────────────────────────────────

#[test]
fn stock_crdt_preserves_action() {
    let local = make_stock_item("2025-06-01T10:00:00.000Z", "stock.movement", 5, "WHEAT");
    let remote = make_stock_item("2025-06-01T12:00:00.000Z", "stock.movement", -1, "WHEAT");
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(resolved.winner.action, "stock.movement");
}

// ── Version LWW with very large versions ─────────────────────────

#[test]
fn version_lww_large_version_numbers() {
    let local = make_item_with_version("2025-06-01T10:00:00.000Z", "product.update", i64::MAX, "");
    let remote = make_item_with_version(
        "2025-06-01T12:00:00.000Z",
        "product.update",
        i64::MAX - 1,
        "",
    );
    let resolved = resolve_version_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, local.id,
        "i64::MAX > i64::MAX - 1, local should win"
    );
}

/// When both sides carry the SAME payload, a merge must still yield a
/// consumable envelope holding that one fact - not an empty or malformed one.
/// This is the degenerate input the content-dedupe introduces; it must produce
/// `{local: <fact>, remote: <fact>}` (the same value twice is fine, since the
/// applier collapses it) rather than a missing side.
#[test]
fn crdt_merge_of_two_identical_payloads_stays_consumable() {
    let p = r#"{"sku":"COFFEE","delta":5}"#;
    let local = OfflineQueueItem::new("stock.adjusted", p);
    let remote = OfflineQueueItem::new("stock.adjusted", p);
    let resolved = resolve_stock_crdt(&local, &remote);

    let v: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(v["merge_type"], "crdt_delta");
    assert_eq!(
        v["local"]["delta"], 5,
        "the shared fact must still be present"
    );
    // The envelope need not carry a second side when both inputs are the same
    // fact: the four appliers walk it through envelope_deltas, which iterates
    // only the sides present. What matters is that the one fact is there and
    // the payload is a valid envelope - see the end-to-end apply pin in
    // queue_tests.rs.
}

fn stock_item(payload: &str) -> OfflineQueueItem {
    let mut item = make_item("2025-01-01T00:00:00.000Z", "stock.adjusted");
    item.payload = payload.to_owned();
    item
}

/// A legacy envelope carrying `local_extra`/`remote_extra` (rows written
/// before the `extra` array existed) must keep those deltas on re-merge:
/// dropping one silently loses a stock movement.
#[test]
fn crdt_remerge_keeps_legacy_extra_deltas() {
    let local = stock_item(
        r#"{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"remote":{"sku":"B","delta":2},"local_extra":{"sku":"C","delta":3},"remote_extra":{"sku":"D","delta":4}}"#,
    );
    let remote = stock_item(r#"{"sku":"E","delta":5}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    let mut skus: Vec<&str> = Vec::new();
    for key in ["local", "remote"] {
        skus.push(payload[key]["sku"].as_str().unwrap());
    }
    for extra in payload["extra"].as_array().unwrap() {
        skus.push(extra["sku"].as_str().unwrap());
    }
    skus.sort_unstable();
    assert_eq!(skus, ["A", "B", "C", "D", "E"], "no delta may be dropped");
}

/// A side that is itself an envelope (old rows from before the depth
/// guard) flattens to leaf deltas instead of nesting, so the appliers
/// never receive an envelope where a delta belongs.
#[test]
fn crdt_remerge_flattens_a_nested_envelope_side() {
    let local = stock_item(
        r#"{"merge_type":"crdt_delta","local":{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"remote":{"sku":"B","delta":2}},"remote":{"sku":"C","delta":3}}"#,
    );
    let remote = stock_item(r#"{"sku":"D","delta":4}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_ne!(
        payload["local"].get("merge_type").and_then(|m| m.as_str()),
        Some("crdt_delta"),
        "the winner must be one level deep"
    );
    let mut skus: Vec<&str> = vec![
        payload["local"]["sku"].as_str().unwrap(),
        payload["remote"]["sku"].as_str().unwrap(),
    ];
    for extra in payload["extra"].as_array().unwrap() {
        skus.push(extra["sku"].as_str().unwrap());
    }
    skus.sort_unstable();
    assert_eq!(skus, ["A", "B", "C", "D"]);
}

/// An unknown status must rank BELOW active, not tie with it: with a
/// higher version the unknown side currently wins the version fallback,
/// letting a garbled status override a real active sale.
#[test]
fn sale_lww_unknown_status_loses_to_active_even_with_higher_version() {
    let local = make_sale_item("2025-06-01T12:00:00.000Z", "complete_sale", "unknown", 9);
    let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "active", 1);
    let resolved = resolve_sale_lww(&local, &remote);
    assert_eq!(
        resolved.winner.id, remote.id,
        "unknown status must lose to active regardless of version"
    );
}

/// A re-merge whose input envelope carries a present but non-array
/// `extra` must not silently lose that value in the flatten: the
/// resolver preserves facts and leaves malformed-shape judgement to the
/// applier (which refuses a non-array `extra` on the pull path). The
/// value therefore survives into the winner's `extra` array as a side,
/// where the applier's deserialiser is the authority on it.
#[test]
fn crdt_remerge_preserves_a_non_array_extra_instead_of_dropping_it() {
    let local = stock_item(
        r#"{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"remote":{"sku":"B","delta":2},"extra":{"sku":"C","delta":3}}"#,
    );
    let remote = stock_item(r#"{"sku":"D","delta":4}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    let mut skus: Vec<&str> = vec![
        payload["local"]["sku"].as_str().unwrap(),
        payload["remote"]["sku"].as_str().unwrap(),
    ];
    for extra in payload["extra"].as_array().unwrap() {
        skus.push(extra["sku"].as_str().unwrap());
    }
    skus.sort_unstable();
    assert_eq!(
        skus,
        ["A", "B", "C", "D"],
        "a non-array extra must be preserved, not dropped"
    );
}

// ── Conflict matrix: cells the example tests above do not reach ──────
//
// The tests above pin each resolver's headline outcomes. The cells
// below are the rest of the matrix a second terminal can actually
// present: near-miss action names, mismatched local/remote actions,
// delete-vs-update in the shapes the producers really emit, mistyped
// `version`/`status` fields, and the CRDT merge's algebraic shape
// (commutativity, associativity, exact self-merge) plus where the
// merged winner's metadata comes from.

fn item_with_payload(created_at: &str, action: &str, payload: &str) -> OfflineQueueItem {
    let mut item = make_item(created_at, action);
    item.payload = payload.to_owned();
    item
}

/// The leaf deltas a merged envelope carries, as sorted JSON strings so
/// two envelopes can be compared as SETS (slot order is positional:
/// `local`/`remote`/`extra` follow argument order by design).
fn merged_delta_set(payload: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(payload).unwrap();
    let mut deltas = Vec::new();
    for key in ["local", "remote"] {
        if let Some(side) = value.get(key) {
            deltas.push(side.to_string());
        }
    }
    if let Some(extra) = value.get("extra").and_then(|e| e.as_array()) {
        for side in extra {
            deltas.push(side.to_string());
        }
    }
    deltas.sort();
    deltas
}

/// Dispatch matches whole dotted prefixes, not stems: `sales.`,
/// `stockpile.`, `productivity.` and friends are unknown actions and
/// fall back to created-at LWW. Each pair is arranged so every
/// specialised resolver would pick the REMOTE item (higher version,
/// more advanced status) or invent a merged one (stock), while the
/// fallback picks the newer LOCAL item — so a prefix that loses its
/// dot, or a stem match, flips the winner and fails here.
#[test]
fn dispatch_near_miss_prefixes_fall_back_to_created_at() {
    for action in [
        "sales.updated",
        "stockpile.adjusted",
        "productivity.updated",
        "categoryx.updated",
        "taxation.updated",
        "userland.updated",
        "staffing.updated",
        "settingx.update",
        "settings",
        "preferences.updated",
        "complete_sale_v2",
        "void_sale2",
        "SALE.updated",
    ] {
        let local = item_with_payload(
            "2025-06-01T12:00:00.000Z",
            action,
            r#"{"version":1,"status":"pending","delta":1}"#,
        );
        let remote = item_with_payload(
            "2025-06-01T10:00:00.000Z",
            action,
            r#"{"version":99,"status":"completed","delta":2}"#,
        );
        let resolved = resolve_conflict(&local, &remote);
        assert_eq!(
            resolved.winner.id, local.id,
            "{action} is not a dispatched prefix: created-at LWW must pick the newer local item"
        );
    }
}

/// Cross-family action disagreement is divergence, not a conflict
/// any strategy can resolve. This pin previously recorded the
/// opposite — dispatch keyed on the LOCAL action only, merging a
/// stock delta with a non-stock payload and version-comparing a
/// stock payload — "so a future smarter dispatch has to change it
/// deliberately". That change is this one: mismatched entity
/// families preserve the local item (the queue gate quarantines
/// the remote), in both directions, while same-family cross-action
/// pairs (product.deleted vs product.updated) still resolve.
#[test]
fn dispatch_refuses_cross_family_action_mismatch() {
    // Local unknown, remote versioned product: unknown never wins.
    let local = item_with_payload(
        "2025-06-01T12:00:00.000Z",
        "unknown.action",
        r#"{"version":1}"#,
    );
    let remote = item_with_payload(
        "2025-06-01T10:00:00.000Z",
        "product.updated",
        r#"{"version":99}"#,
    );
    assert_eq!(resolve_conflict(&local, &remote).winner.id, local.id);

    // Same pair, actions swapped: G3.2 overrides the version compare.
    let local = item_with_payload(
        "2025-06-01T12:00:00.000Z",
        "product.updated",
        r#"{"version":1}"#,
    );
    let remote = item_with_payload(
        "2025-06-01T10:00:00.000Z",
        "unknown.action",
        r#"{"version":99}"#,
    );
    assert_eq!(resolve_conflict(&local, &remote).winner.id, local.id);

    // Local stock, remote product: no CRDT merge of a product
    // payload as a stock delta; the local item is preserved.
    let local = item_with_payload(
        "2025-06-01T12:00:00.000Z",
        "stock.adjusted",
        r#"{"sku":"A","delta":5}"#,
    );
    let remote = item_with_payload(
        "2025-06-01T10:00:00.000Z",
        "product.created",
        r#"{"sku":"A","version":99}"#,
    );
    let resolved = resolve_conflict(&local, &remote);
    assert_eq!(resolved.winner.id, local.id);
    assert_eq!(resolved.winner.payload, local.payload);

    // Local product, remote stock: no version compare crowning the
    // stock payload over the product row.
    let local = item_with_payload(
        "2025-06-01T12:00:00.000Z",
        "product.created",
        r#"{"sku":"A","version":1}"#,
    );
    let remote = item_with_payload(
        "2025-06-01T10:00:00.000Z",
        "stock.adjusted",
        r#"{"sku":"A","delta":5,"version":99}"#,
    );
    assert_eq!(resolve_conflict(&local, &remote).winner.id, local.id);
}

/// Delete-vs-update has no tombstone supremacy: `product.deleted`
/// resolves by the same version-LWW rules as any `product.*` action.
/// The producers in this build emit NO `version` on either side
/// (`product.deleted` is `{"sku": …}` from platform/startup, and
/// `product.created` carries no version either), so the in-build
/// matrix is recency with a remote-authoritative tie — a delete and
/// an update at the same instant resurrect or delete according to
/// which side the server holds. A versioned payload from another
/// client beats an unversioned delete at ANY recency, in both
/// directions; that cell is pinned as the current contract and
/// flagged as a risk, not endorsed as desirable.
#[test]
fn product_delete_has_no_tombstone_supremacy_over_version_or_recency() {
    let delete = |ts: &str| item_with_payload(ts, "product.deleted", r#"{"sku":"TEA"}"#);
    let update =
        |ts: &str| item_with_payload(ts, "product.updated", r#"{"sku":"TEA","price_minor":999}"#);
    let versioned_update = |ts: &str| {
        item_with_payload(
            ts,
            "product.updated",
            r#"{"sku":"TEA","price_minor":999,"version":3}"#,
        )
    };
    let newer = "2025-06-01T12:00:00.000Z";
    let older = "2025-06-01T10:00:00.000Z";

    // Both unversioned (the shapes this build emits): recency decides.
    let (local, remote) = (delete(newer), update(older));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, local.id);
    let (local, remote) = (delete(older), update(newer));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, remote.id);

    // Tie: the server's side wins, whichever it is.
    let (local, remote) = (delete(newer), update(newer));
    assert_eq!(
        resolve_conflict(&local, &remote).winner.id,
        remote.id,
        "tie with a remote update resurrects the product"
    );
    let (local, remote) = (update(newer), delete(newer));
    assert_eq!(
        resolve_conflict(&local, &remote).winner.id,
        remote.id,
        "tie with a remote delete deletes the product"
    );

    // A versioned update beats an unversioned delete at any recency.
    let (local, remote) = (delete(newer), versioned_update(older));
    assert_eq!(
        resolve_conflict(&local, &remote).winner.id,
        remote.id,
        "version presence beats a newer unversioned delete"
    );
    let (local, remote) = (versioned_update(older), delete(newer));
    assert_eq!(
        resolve_conflict(&local, &remote).winner.id,
        local.id,
        "version presence beats a newer unversioned delete from either side"
    );
}

/// Only a JSON integer counts as a `version`. A string, float,
/// boolean, null, out-of-i64-range, or nested version is MISSING, so
/// the versioned opponent wins even when the mistyped side is newer
/// and its number looks larger. Coercing any of these (parsing the
/// string, truncating the float) would let a drifted payload outrank
/// a well-formed one.
#[test]
fn version_field_must_be_a_json_integer_to_count() {
    for payload in [
        r#"{"version":"9"}"#,
        r#"{"version":9.0}"#,
        r#"{"version":true}"#,
        r#"{"version":null}"#,
        r#"{"version":9223372036854775808}"#,
        r#"{"data":{"version":9}}"#,
        r#"[{"version":9}]"#,
    ] {
        assert_eq!(extract_version(payload), None, "{payload}");
        let local = item_with_payload("2025-06-01T12:00:00.000Z", "product.updated", payload);
        let remote = item_with_payload(
            "2025-06-01T10:00:00.000Z",
            "product.updated",
            r#"{"version":1}"#,
        );
        assert_eq!(
            resolve_conflict(&local, &remote).winner.id,
            remote.id,
            "mistyped version {payload} must lose to a real version 1"
        );
    }
}

/// Only an exact ladder string counts as a sale status. Case or
/// whitespace drift, a non-string, or a nested status ranks 0 — below
/// `active` — so it loses even carrying a higher version. Normalising
/// the string here would silently promote a garbled status over a
/// real active sale, the failure the rank-0 rule exists to prevent.
#[test]
fn sale_status_must_match_the_ladder_exactly() {
    for payload in [
        r#"{"status":"Completed","version":9}"#,
        r#"{"status":" completed","version":9}"#,
        r#"{"status":"completed ","version":9}"#,
        r#"{"status":123,"version":9}"#,
        r#"{"status":null,"version":9}"#,
        r#"{"data":{"status":"completed"},"version":9}"#,
    ] {
        let local = item_with_payload("2025-06-01T12:00:00.000Z", "complete_sale", payload);
        let remote = make_sale_item("2025-06-01T10:00:00.000Z", "complete_sale", "active", 1);
        assert_eq!(
            resolve_conflict(&local, &remote).winner.id,
            remote.id,
            "drifted status {payload} must rank below active"
        );
    }
}

/// Same status rank falls through to version LWW in full: version
/// presence beats recency in both directions, and with no version on
/// either side recency decides with a remote-authoritative tie.
#[test]
fn sale_same_status_missing_version_falls_through_to_presence_then_recency() {
    let newer = "2025-06-01T12:00:00.000Z";
    let older = "2025-06-01T10:00:00.000Z";
    let completed = |ts: &str| item_with_payload(ts, "complete_sale", r#"{"status":"completed"}"#);

    let local = make_sale_item(older, "complete_sale", "completed", 5);
    let remote = completed(newer);
    assert_eq!(resolve_sale_lww(&local, &remote).winner.id, local.id);

    let local = completed(newer);
    let remote = make_sale_item(older, "complete_sale", "completed", 5);
    assert_eq!(resolve_sale_lww(&local, &remote).winner.id, remote.id);

    let (local, remote) = (completed(newer), completed(older));
    assert_eq!(resolve_sale_lww(&local, &remote).winner.id, local.id);

    let (local, remote) = (completed(newer), completed(newer));
    assert_eq!(
        resolve_sale_lww(&local, &remote).winner.id,
        remote.id,
        "same status, no versions, same instant: remote wins"
    );
}

/// Version presence beats recency in the direction the older tests
/// did not arrange (versioned REMOTE is the older item), and two
/// unversioned items at the same instant resolve to the remote.
#[test]
fn version_presence_beats_recency_and_unversioned_tie_is_remote() {
    let local = make_item("2025-06-01T12:00:00.000Z", "product.updated");
    let remote = make_item_with_version("2025-06-01T10:00:00.000Z", "product.updated", 1, "");
    assert_eq!(resolve_version_lww(&local, &remote).winner.id, remote.id);

    let local = make_item("2025-06-01T12:00:00.000Z", "product.updated");
    let remote = make_item("2025-06-01T12:00:00.000Z", "product.updated");
    assert_eq!(resolve_version_lww(&local, &remote).winner.id, remote.id);
}

/// The settings producers emit no `version`
/// (`{"key","value","terminal_id"}`), so a settings conflict in this
/// build is recency with a remote-authoritative tie — for both the
/// `settings.*` and singular `setting.*` spellings in use.
#[test]
fn settings_without_a_version_resolve_by_recency_then_remote_tie() {
    for action in ["settings.update", "setting.change"] {
        let local = item_with_payload(
            "2025-06-01T12:00:00.000Z",
            action,
            r#"{"key":"store.name","value":"Local","terminal_id":"term-a"}"#,
        );
        let remote = item_with_payload(
            "2025-06-01T10:00:00.000Z",
            action,
            r#"{"key":"store.name","value":"Server","terminal_id":"term-b"}"#,
        );
        assert_eq!(
            resolve_conflict(&local, &remote).winner.id,
            local.id,
            "{action}: newer local setting wins"
        );

        let remote_tie = item_with_payload(
            "2025-06-01T12:00:00.000Z",
            action,
            r#"{"key":"store.name","value":"Server","terminal_id":"term-b"}"#,
        );
        assert_eq!(
            resolve_conflict(&local, &remote_tie).winner.id,
            remote_tie.id,
            "{action}: same-instant settings conflict goes to the server"
        );
    }
}

/// CRDT merge commutes as a SET: swapping the arguments swaps the
/// `local`/`remote` slots but carries exactly the same deltas, with
/// no `extra` appearing in either direction. Two terminals merging
/// the same pair in opposite orders converge on the same stock.
#[test]
fn crdt_merge_is_commutative_in_the_delta_set() {
    let a = stock_item(r#"{"sku":"A","delta":1}"#);
    let b = stock_item(r#"{"sku":"B","delta":-2}"#);

    let forward = resolve_stock_crdt(&a, &b);
    let backward = resolve_stock_crdt(&b, &a);

    assert_eq!(
        merged_delta_set(&forward.winner.payload),
        merged_delta_set(&backward.winner.payload)
    );
    assert_eq!(merged_delta_set(&forward.winner.payload).len(), 2);
    let forward_payload: Value = serde_json::from_str(&forward.winner.payload).unwrap();
    let backward_payload: Value = serde_json::from_str(&backward.winner.payload).unwrap();
    assert_eq!(forward_payload["local"]["sku"], "A");
    assert_eq!(backward_payload["local"]["sku"], "B");
    assert!(forward_payload.get("extra").is_none());
    assert!(backward_payload.get("extra").is_none());
}

/// Re-merging is associative and self-merge is exact: grouping three
/// deltas either way carries each once, merging an envelope with
/// itself reproduces it (no `extra`, no duplicates), and a duplicate
/// parked in `extra` collapses instead of double-counting.
#[test]
fn crdt_remerge_is_associative_and_self_merge_is_exact() {
    let a = stock_item(r#"{"sku":"A","delta":1}"#);
    let b = stock_item(r#"{"sku":"B","delta":2}"#);
    let c = stock_item(r#"{"sku":"C","delta":3}"#);

    let left = resolve_stock_crdt(&resolve_stock_crdt(&a, &b).winner, &c);
    let right = resolve_stock_crdt(&a, &resolve_stock_crdt(&b, &c).winner);
    assert_eq!(
        merged_delta_set(&left.winner.payload),
        merged_delta_set(&right.winner.payload)
    );
    assert_eq!(merged_delta_set(&left.winner.payload).len(), 3);

    let envelope = resolve_stock_crdt(&a, &b).winner;
    let self_merged = resolve_stock_crdt(&envelope, &envelope);
    let payload: Value = serde_json::from_str(&self_merged.winner.payload).unwrap();
    assert_eq!(payload["local"]["sku"], "A");
    assert_eq!(payload["remote"]["sku"], "B");
    assert!(
        payload.get("extra").is_none(),
        "self-merge must not park duplicates in extra: {payload}"
    );
    assert_eq!(merged_delta_set(&self_merged.winner.payload).len(), 2);

    let with_duplicate_extra = stock_item(
        r#"{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"remote":{"sku":"B","delta":2},"extra":[{"sku":"A","delta":1}]}"#,
    );
    let resolved = resolve_stock_crdt(&with_duplicate_extra, &c);
    assert_eq!(
        merged_delta_set(&resolved.winner.payload).len(),
        3,
        "a delta repeated in extra is the same fact, counted once"
    );
}

/// Degenerate envelopes flatten to whatever sides they actually
/// carry, a wrong-case `merge_type` is not an envelope at all (the
/// whole object is one plain delta, preserved verbatim for the
/// applier to judge), and non-object payloads pass through as sides.
#[test]
fn crdt_degenerate_envelopes_and_non_object_payloads_pass_through() {
    // Envelope with no sides: only the remote delta survives, in the
    // first slot, with no fabricated `remote` key.
    let local = stock_item(r#"{"merge_type":"crdt_delta"}"#);
    let remote = stock_item(r#"{"sku":"B","delta":2}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(payload["local"]["sku"], "B");
    assert!(payload.get("remote").is_none(), "{payload}");
    assert!(payload.get("extra").is_none(), "{payload}");

    // Envelope carrying only a `remote` side: it is promoted to the
    // first slot, ahead of the new remote delta.
    let local = stock_item(r#"{"merge_type":"crdt_delta","remote":{"sku":"B","delta":2}}"#);
    let remote = stock_item(r#"{"sku":"C","delta":3}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(payload["local"]["sku"], "B");
    assert_eq!(payload["remote"]["sku"], "C");

    // Wrong-case merge_type: not an envelope, one verbatim delta.
    let local = stock_item(
        r#"{"merge_type":"CRDT_DELTA","local":{"sku":"A","delta":1},"remote":{"sku":"B","delta":2}}"#,
    );
    let remote = stock_item(r#"{"sku":"C","delta":3}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(payload["local"]["merge_type"], "CRDT_DELTA");
    assert_eq!(payload["remote"]["sku"], "C");
    assert!(payload.get("extra").is_none(), "{payload}");

    // Non-object payloads are sides verbatim; the applier judges them.
    let local = stock_item("[1,2]");
    let remote = stock_item(r#""hello""#);
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(payload["local"], serde_json::json!([1, 2]));
    assert_eq!(payload["remote"], "hello");
}

/// The merged winner's identity metadata comes from the LOCAL item —
/// tenant, priority, status, created-at, sale and origin — with
/// `synced_at` cleared, while `retry_count` is the max of both and
/// `last_error` falls back to the remote's when the local has none.
/// Every field differs between the sides here, so taking any of them
/// from the wrong side (or a literal default) fails.
#[test]
fn crdt_winner_metadata_comes_from_the_local_item() {
    let mut local = stock_item(r#"{"sku":"A","delta":1}"#);
    local.tenant_id = "store-a".into();
    local.priority = kasirmu_core::offline::SyncPriority::Critical;
    local.status = OfflineQueueStatus::Failed;
    local.created_at = "2025-06-01T10:00:00.000Z".into();
    local.sale_id = Some("sale-1".into());
    local.origin_terminal_id = Some("term-a".into());
    local.synced_at = Some("2025-06-01T11:00:00.000Z".into());
    local.retry_count = 2;
    local.last_error = None;

    let mut remote = stock_item(r#"{"sku":"B","delta":2}"#);
    remote.tenant_id = "store-b".into();
    remote.priority = kasirmu_core::offline::SyncPriority::Low;
    remote.status = OfflineQueueStatus::Synced;
    remote.created_at = "2025-06-01T12:00:00.000Z".into();
    remote.sale_id = Some("sale-2".into());
    remote.origin_terminal_id = Some("term-b".into());
    remote.synced_at = Some("2025-06-01T12:30:00.000Z".into());
    remote.retry_count = 5;
    remote.last_error = Some("remote error".into());

    let winner = resolve_stock_crdt(&local, &remote).winner;
    assert_eq!(winner.tenant_id, "store-a");
    assert_eq!(
        winner.priority as i32,
        kasirmu_core::offline::SyncPriority::Critical as i32
    );
    assert_eq!(winner.status, OfflineQueueStatus::Failed);
    assert_eq!(winner.created_at, "2025-06-01T10:00:00.000Z");
    assert_eq!(winner.sale_id.as_deref(), Some("sale-1"));
    assert_eq!(winner.origin_terminal_id.as_deref(), Some("term-a"));
    assert_eq!(winner.synced_at, None, "a merged row is unsynced work");
    assert_eq!(winner.retry_count, 5, "retry ceiling is the max");
    assert_eq!(winner.last_error.as_deref(), Some("remote error"));
}

/// Versioned-delete contract (2026-12-25): the consumer side already
/// honours a `version` on `product.deleted` — `resolve_version_lww`
/// compares it like any `product.*` payload, so a delete carrying the
/// deleted row's version + 1 beats the last update it supersedes, a
/// stale delete loses to a newer update, and a tie goes to the remote
/// side. What this build cannot do is PRODUCE that payload: the
/// `ProductDeleted` event is `{sku}` alone (`foundation/src/events.rs`),
/// the bridge publishes it after the row is gone
/// (`crates/kasirmu-bridge/src/products.rs`), and the enqueuer writes
/// `{"sku": …}` (`platform/startup/src/event_handlers.rs`) — all
/// outside platform/sync. Until that producer chain carries the
/// version, the unversioned matrix pinned above is the live contract
/// and a versioned foreign update beats a local delete at any recency.
/// This pin is the contract the producer fix must satisfy; it is not
/// evidence the producer emits it.
#[test]
fn a_versioned_product_delete_resolves_by_version_against_updates() {
    let delete = |ts: &str, version: i64| {
        item_with_payload(
            ts,
            "product.deleted",
            &format!(r#"{{"sku":"TEA","version":{version}}}"#),
        )
    };
    let update = |ts: &str, version: i64| {
        item_with_payload(
            ts,
            "product.updated",
            &format!(r#"{{"sku":"TEA","price_minor":999,"version":{version}}}"#),
        )
    };
    let newer = "2025-06-01T12:00:00.000Z";
    let older = "2025-06-01T10:00:00.000Z";

    // Delete at version 4 (the deleted row was version 3) beats the
    // version-3 update it supersedes, from either side, at any recency.
    let (local, remote) = (delete(older, 4), update(newer, 3));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, local.id);
    let (local, remote) = (update(newer, 3), delete(older, 4));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, remote.id);

    // A stale delete (version 2) loses to the version-3 update even
    // when the delete is the newer item: no tombstone supremacy, so a
    // product legitimately updated after an old delete survives it.
    let (local, remote) = (delete(newer, 2), update(older, 3));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, remote.id);
    let (local, remote) = (update(older, 3), delete(newer, 2));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, local.id);

    // Equal versions tie to the remote side, whichever it is — which is
    // why the producer must emit deleted-version + 1, not the deleted
    // row's own version: at the row's version a remote update would
    // resurrect the product.
    let (local, remote) = (delete(newer, 3), update(older, 3));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, remote.id);
    let (local, remote) = (update(newer, 3), delete(older, 3));
    assert_eq!(resolve_conflict(&local, &remote).winner.id, remote.id);

    // A versioned delete also beats an unversioned update at any
    // recency (version presence), mirroring the pinned reverse cell.
    let unversioned_update = item_with_payload(
        newer,
        "product.updated",
        r#"{"sku":"TEA","price_minor":999}"#,
    );
    let (local, remote) = (delete(older, 1), unversioned_update);
    assert_eq!(resolve_conflict(&local, &remote).winner.id, local.id);
}

// ── Envelope extremes: fuzz-style pins ──────────────────────────────
//
// Generated programmatically with bounds so the suite stays fast:
// nesting depth, delta count, duplicate identities, malformed
// self-merge, and clock/version extremes. Each case is a shape a
// foreign or corrupted peer row can actually present; the producer
// shapes are one envelope level (`resolve_stock_crdt` itself),
// `stock.adjusted` = `{sku, delta, new_qty, reason}` with no id
// (platform/startup event_handlers), `stock.movement` carrying its
// ledger primary key as `id`, and `created_at` minted as UTC
// RFC3339-millis (`OfflineQueueItem::new`).

fn nested_envelope(depth: usize) -> String {
    let mut payload = r#"{"sku":"A","delta":1}"#.to_string();
    for _ in 0..depth {
        payload = format!(r#"{{"merge_type":"crdt_delta","local":{payload}}}"#);
    }
    payload
}

fn movement_item(payload: &str) -> OfflineQueueItem {
    let mut item = stock_item(payload);
    item.action = "stock.movement".into();
    item
}

/// A hundred envelope levels flatten to the leaf delta, and a
/// branching nest (the same inner envelope on both sides, eight
/// levels) collapses to the one fact it carries — no stack blowup,
/// no dropped leaf. Past the JSON parser's own nesting bound the
/// payload is unparseable and becomes the established null side
/// ("no fact"), with the other side intact and self-merge stable:
/// refusing to invent a delta from bytes no parser accepted.
#[test]
fn crdt_deeply_nested_envelopes_flatten_or_collapse_to_null() {
    let local = stock_item(&nested_envelope(100));
    let remote = stock_item(r#"{"sku":"Z","delta":9}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(merged_delta_set(&resolved.winner.payload).len(), 2);
    assert!(resolved.winner.payload.contains(r#""sku":"A""#));

    let mut branching = r#"{"sku":"A","delta":1}"#.to_string();
    for _ in 0..8 {
        branching =
            format!(r#"{{"merge_type":"crdt_delta","local":{branching},"remote":{branching}}}"#);
    }
    let resolved = resolve_stock_crdt(&stock_item(&branching), &remote);
    assert_eq!(
        merged_delta_set(&resolved.winner.payload).len(),
        2,
        "256 copies of one fact are one fact: {}",
        resolved.winner.payload
    );

    let local = stock_item(&nested_envelope(1000));
    let resolved = resolve_stock_crdt(&local, &remote);
    let payload: Value = serde_json::from_str(&resolved.winner.payload).unwrap();
    assert_eq!(payload["local"], Value::Null, "{payload}");
    assert_eq!(payload["remote"]["sku"], "Z");
    let again = resolve_stock_crdt(&resolved.winner, &resolved.winner);
    assert_eq!(again.winner.payload, resolved.winner.payload);
}

/// Self-merge must be idempotent even when the envelope is
/// malformed. Null sides used to bypass the dedupe, so each
/// self-merge of a null-carrying envelope DOUBLED its null count
/// (measured 2026-12-25: 1 → 3 → 7 → 15 → 31 nulls over five
/// rounds) — a converged pair of replicas re-conflicting on the
/// same row grew the payload without bound. One null side is the
/// whole "no fact" signal the appliers need.
#[test]
fn crdt_self_merge_of_malformed_envelopes_is_idempotent() {
    let cases = [
        // Null side beside a real delta.
        stock_item(r#"{"merge_type":"crdt_delta","local":null,"remote":{"sku":"A","delta":1}}"#),
        // Unparseable payload: merges to a null side, then must stop.
        stock_item("not-json"),
        // Non-array extra, preserved as a side (pinned above).
        stock_item(
            r#"{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"extra":{"sku":"C","delta":3}}"#,
        ),
        // Duplicates and nulls parked in extra.
        stock_item(
            r#"{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"extra":[null,null,{"sku":"A","delta":1}]}"#,
        ),
    ];
    for case in cases {
        let mut item = resolve_stock_crdt(&case, &case).winner;
        let settled = item.payload.clone();
        for _ in 0..4 {
            item = resolve_stock_crdt(&item, &item).winner;
            assert_eq!(
                item.payload, settled,
                "self-merge must reach a fixed point, not grow: {}",
                item.payload
            );
        }
        let nulls = merged_delta_set(&item.payload)
            .iter()
            .filter(|d| d.as_str() == "null")
            .count();
        assert!(nulls <= 1, "at most one null side: {}", item.payload);
    }
}

/// A `stock.movement` delta's `id` is its ledger primary key: two
/// sides carrying the same id with DIFFERENT content are divergence,
/// not a replay. The resolver must preserve both so the applier —
/// the authority on the ledger — can refuse the second as a
/// conflict (dead-lettered, first movement standing) instead of the
/// divergence being silently resolved first-wins here. Exact
/// duplicates still collapse (same fact), empty/non-string ids are
/// preserved for the applier to refuse, and `stock.adjusted` has no
/// id identity at all.
#[test]
fn crdt_duplicate_stock_movement_id_is_preserved_for_the_applier() {
    let local = movement_item(
        r#"{"id":"m1","item_id":"i1","delta":5,"store_id":"s","created_at":"2025-01-01T00:00:00.000Z"}"#,
    );
    let remote = movement_item(
        r#"{"id":"m1","item_id":"i1","delta":7,"store_id":"s","created_at":"2025-01-01T00:00:00.000Z"}"#,
    );
    let resolved = resolve_stock_crdt(&local, &remote);
    let deltas = merged_delta_set(&resolved.winner.payload);
    assert_eq!(
        deltas.len(),
        2,
        "conflicting duplicate id must reach the applier: {deltas:?}"
    );

    // An exact replay of the same movement collapses to one fact,
    // including when it arrives inside `extra`.
    let enveloped = movement_item(
        r#"{"merge_type":"crdt_delta","local":{"id":"m1","item_id":"i1","delta":5,"store_id":"s","created_at":"t"},"extra":[{"id":"m1","item_id":"i1","delta":5,"store_id":"s","created_at":"t"},{"id":"m2","item_id":"i1","delta":1,"store_id":"s","created_at":"t"}]}"#,
    );
    let resolved = resolve_stock_crdt(&enveloped, &enveloped);
    assert_eq!(merged_delta_set(&resolved.winner.payload).len(), 2);

    // Empty / non-string ids name nothing: both sides survive for
    // the applier to refuse on their own merits.
    for payload in [
        r#"{"id":"","item_id":"i1","delta":5,"store_id":"s","created_at":"t"}"#,
        r#"{"id":7,"item_id":"i1","delta":5,"store_id":"s","created_at":"t"}"#,
    ] {
        let other = payload.replace(r#""delta":5"#, r#""delta":7"#);
        let resolved = resolve_stock_crdt(&movement_item(payload), &movement_item(&other));
        assert_eq!(
            merged_delta_set(&resolved.winner.payload).len(),
            2,
            "id in {payload} must not collapse distinct sides"
        );
    }

    // stock.adjusted carries no id: an id field there is payload
    // drift the applier ignores, not an identity to dedupe on.
    let local = stock_item(r#"{"id":"m1","sku":"A","delta":5}"#);
    let remote = stock_item(r#"{"id":"m1","sku":"A","delta":7}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(merged_delta_set(&resolved.winner.payload).len(), 2);
}

/// Thousands of deltas in one envelope: every distinct fact
/// survives a self-merge exactly once (no truncation cap, no
/// quadratic collapse), and thousands of copies of one fact
/// collapse to one. Generated, not fixtured, and bounded so the
/// test stays in the millisecond range.
#[test]
fn crdt_huge_delta_counts_are_preserved_and_duplicates_collapse() {
    let extras: Vec<String> = (0..5_000)
        .map(|i| format!(r#"{{"sku":"S{i}","delta":1}}"#))
        .collect();
    let payload = format!(
        r#"{{"merge_type":"crdt_delta","local":{{"sku":"L","delta":1}},"remote":{{"sku":"R","delta":1}},"extra":[{}]}}"#,
        extras.join(",")
    );
    let item = stock_item(&payload);
    let resolved = resolve_stock_crdt(&item, &item);
    let deltas = merged_delta_set(&resolved.winner.payload);
    assert_eq!(deltas.len(), 5_002);
    assert!(deltas.iter().any(|d| d.contains(r#""sku":"S0""#)));
    assert!(deltas.iter().any(|d| d.contains(r#""sku":"S4999""#)));

    let copies = vec![r#"{"sku":"A","delta":1}"#; 5_000].join(",");
    let payload = format!(
        r#"{{"merge_type":"crdt_delta","local":{{"sku":"A","delta":1}},"extra":[{copies}]}}"#
    );
    let resolved = resolve_stock_crdt(
        &stock_item(&payload),
        &stock_item(r#"{"sku":"Z","delta":9}"#),
    );
    assert_eq!(merged_delta_set(&resolved.winner.payload).len(), 2);
}

/// Version and timestamp extremes, pinned as the current contract.
/// `version` is an i64 or it is missing: the full i64 range counts,
/// float spellings (`1e2`, `-0`) do not, and a duplicated JSON key
/// keeps the last value (serde_json map semantics — a producer
/// never emits one). `created_at` comparison is by instant: a
/// far-future clock (year 9999) wins every LWW it enters, a
/// five-digit year names no instant a producer shape can carry
/// and loses to 9999, an offset timestamp compares by the instant
/// it names rather than its wall-clock digits, and an empty
/// timestamp loses to any real one. No clamp is invented here —
/// bounding clock skew is a policy decision for the lane that owns
/// ingest, flagged in the journal.
#[test]
fn version_and_created_at_extremes_are_bounded_and_instant_ordered() {
    assert_eq!(
        extract_version(r#"{"version":-9223372036854775808}"#),
        Some(i64::MIN)
    );
    assert_eq!(
        extract_version(r#"{"version":9223372036854775807}"#),
        Some(i64::MAX)
    );
    assert_eq!(extract_version(r#"{"version":1e2}"#), None);
    assert_eq!(extract_version(r#"{"version":-0}"#), None);
    assert_eq!(extract_version(r#"{"version":1,"version":99}"#), Some(99));
    assert_eq!(extract_version(r#"{"version":99,"version":1}"#), Some(1));

    // i64::MIN is a real version: it beats a missing one and loses
    // to -1, at any recency.
    let local = item_with_payload(
        "2025-06-01T10:00:00.000Z",
        "product.updated",
        r#"{"version":-9223372036854775808}"#,
    );
    let remote = item_with_payload("2025-06-01T12:00:00.000Z", "product.updated", "{}");
    assert_eq!(resolve_version_lww(&local, &remote).winner.id, local.id);
    let remote = item_with_payload(
        "2025-06-01T09:00:00.000Z",
        "product.updated",
        r#"{"version":-1}"#,
    );
    assert_eq!(resolve_version_lww(&local, &remote).winner.id, remote.id);

    for (local_ts, remote_ts, local_wins) in [
        ("9999-12-31T23:59:59.999Z", "2025-06-01T10:00:00.000Z", true),
        (
            "10000-01-01T00:00:00.000Z",
            "9999-12-31T23:59:59.999Z",
            false,
        ),
        // 12:00+07:00 is 05:00Z — earlier than 10:00Z — and the
        // instant is what is compared, not the digits.
        (
            "2025-06-01T12:00:00+07:00",
            "2025-06-01T10:00:00.000Z",
            false,
        ),
        ("", "2025-06-01T10:00:00.000Z", false),
        ("2025-06-01T10:00:00.000Z", "", true),
    ] {
        let local = make_item(local_ts, "unknown.action");
        let remote = make_item(remote_ts, "unknown.action");
        let winner = resolve_lww(&local, &remote).winner;
        assert_eq!(
            winner.id == local.id,
            local_wins,
            "created_at {local_ts:?} vs {remote_ts:?}"
        );
    }
}

/// Locations-quota slice 2: the `location.` family joins the sync
/// vocabulary. It is a known action, created/updated/deleted are one
/// entity (so a delete-vs-update pair resolves instead of
/// quarantining as cross-family), and dispatch is version LWW like
/// the other reference-data families. A near-miss stem stays
/// unknown, a cross-family pair is still refused, and an unknown
/// action still never wins against a location item.
#[test]
fn location_family_is_known_same_entity_and_version_lww() {
    for action in ["location.created", "location.updated", "location.deleted"] {
        assert!(is_known_sync_action(action), "{action} must be known");
        assert_eq!(conflict_entity(action), "location");
    }
    assert!(!is_known_sync_action("locations.created"));
    assert!(!is_known_sync_action("locationx.created"));

    // Created (local, v5, older) vs updated (remote, v3, newer):
    // version decides, not recency and not the verb.
    let local = make_item_with_version(
        "2025-06-01T10:00:00.000Z",
        "location.created",
        5,
        r#""id":"loc-1""#,
    );
    let remote = make_item_with_version(
        "2025-06-01T12:00:00.000Z",
        "location.updated",
        3,
        r#""id":"loc-1""#,
    );
    assert_eq!(
        resolve_conflict(&local, &remote).winner.id,
        local.id,
        "location created-vs-updated must resolve by version LWW"
    );

    // Cross-family: a location local must not version-compare a
    // product payload, however high its version.
    let product = make_item_with_version(
        "2025-06-01T12:00:00.000Z",
        "product.updated",
        99,
        r#""sku":"TEA""#,
    );
    assert_eq!(resolve_conflict(&local, &product).winner.id, local.id);
    assert_eq!(resolve_conflict(&product, &local).winner.id, product.id);

    // Unknown still never wins, in either seat.
    let unknown = make_item_with_version(
        "2025-06-01T12:00:00.000Z",
        "unknown.action",
        99,
        r#""id":"loc-1""#,
    );
    assert_eq!(resolve_conflict(&local, &unknown).winner.id, local.id);
    assert_eq!(resolve_conflict(&unknown, &local).winner.id, unknown.id);
}

// ── Mutation-hunt pins (2026-12-28): surviving mutants ─────────────
// A manual mutation pass over this module (25 mutants: tie-breaks,
// presence arms, status ladder, CRDT dedupe/metadata, dispatch and
// the unknown/cross-family gates) left five survivors. Each pin
// below kills one by asserting the behaviour the mutant changed;
// re-applying the mutant must fail the named test.

/// Survivor: merged winner `v` downgraded to the local envelope
/// version. The merge must carry the NEWEST `v` of its inputs so a
/// receiver that cannot speak that version still refuses the merged
/// row instead of applying a newer envelope laundered down to this
/// build's version (G3.1) — from either side.
#[test]
fn crdt_winner_carries_the_newest_envelope_version() {
    let mut local = stock_item(r#"{"sku":"A","delta":1}"#);
    let mut remote = stock_item(r#"{"sku":"B","delta":2}"#);
    local.v = 2;
    remote.v = 5;
    assert_eq!(resolve_stock_crdt(&local, &remote).winner.v, 5);
    assert_eq!(resolve_stock_crdt(&remote, &local).winner.v, 5);

    local.v = 7;
    remote.v = 3;
    assert_eq!(resolve_stock_crdt(&local, &remote).winner.v, 7);
}

/// Survivor: `payment.recorded` dropped from the known-action list.
/// It has a pull applier but no dispatch family, so it is known,
/// forms its own entity, and resolves by created-at LWW (remote on
/// tie) — while a payment against a sale-family item is cross-family
/// divergence that preserves the local item, never a merge.
#[test]
fn payment_recorded_is_known_own_entity_and_created_at_lww() {
    assert!(is_known_sync_action("payment.recorded"));
    assert_eq!(conflict_entity("payment.recorded"), "payment.recorded");

    let older = "2025-06-01T10:00:00.000Z";
    let newer = "2025-06-01T12:00:00.000Z";
    let local = item_with_payload(older, "payment.recorded", r#"{"amount_minor":100}"#);
    let remote = item_with_payload(newer, "payment.recorded", r#"{"amount_minor":200}"#);
    assert_eq!(resolve_conflict(&local, &remote).winner.id, remote.id);
    assert_eq!(resolve_conflict(&remote, &local).winner.id, remote.id);

    let tied_remote = item_with_payload(older, "payment.recorded", r#"{"amount_minor":300}"#);
    assert_eq!(
        resolve_conflict(&local, &tied_remote).winner.id,
        tied_remote.id,
        "created-at tie goes to the remote side"
    );

    let sale = item_with_payload(newer, "complete_sale", r#"{"status":"completed"}"#);
    assert_eq!(resolve_conflict(&local, &sale).winner.id, local.id);
    assert_eq!(resolve_conflict(&sale, &local).winner.id, sale.id);
}

/// Survivor: `preference.` dropped from the settings entity family.
/// The three spellings in use (`setting.`, `settings.`,
/// `preference.`) are ONE entity: a preference write against a
/// setting write resolves by version LWW instead of quarantining
/// as cross-family divergence.
#[test]
fn settings_family_spellings_are_one_entity() {
    for action in ["setting.update", "settings.update", "preference.update"] {
        assert_eq!(conflict_entity(action), "settings", "{action}");
    }
    let older = "2025-06-01T10:00:00.000Z";
    let newer = "2025-06-01T12:00:00.000Z";
    for other in ["setting.update", "settings.update"] {
        // Higher version wins across spellings, against recency.
        let local = make_item_with_version(older, "preference.update", 5, "");
        let remote = make_item_with_version(newer, other, 3, "");
        assert_eq!(
            resolve_conflict(&local, &remote).winner.id,
            local.id,
            "preference.update vs {other} must resolve by version"
        );
        let local = make_item_with_version(newer, other, 3, "");
        let remote = make_item_with_version(older, "preference.update", 5, "");
        assert_eq!(
            resolve_conflict(&local, &remote).winner.id,
            remote.id,
            "{other} vs preference.update must resolve by version"
        );
    }
}

/// Survivors: either unknown-action gate arm removed. The
/// cross-family gate masks those mutants for most unknown actions
/// (an unknown action is its own entity), but a BARE family name —
/// `sale`, `stock`, `settings` — is unknown yet names the same
/// entity as its dotted family, so only the unknown gate stops it
/// resolving. Arranged so every specialised resolver (and the
/// created-at fallback) would crown the bare-named side or merge
/// it; the gate must preserve the local item in both seats.
#[test]
fn bare_family_name_is_unknown_and_never_resolves() {
    let older = "2025-06-01T10:00:00.000Z";
    let newer = "2025-06-01T12:00:00.000Z";
    for (bare, dotted, bare_payload, dotted_payload) in [
        (
            "sale",
            "sale.updated",
            r#"{"status":"completed","version":99}"#,
            r#"{"status":"pending","version":1}"#,
        ),
        (
            "stock",
            "stock.adjusted",
            r#"{"sku":"A","delta":5}"#,
            r#"{"sku":"B","delta":2}"#,
        ),
        (
            "settings",
            "settings.update",
            r#"{"version":99}"#,
            r#"{"version":1}"#,
        ),
        (
            "product",
            "product.updated",
            r#"{"version":99}"#,
            r#"{"version":1}"#,
        ),
    ] {
        assert!(!is_known_sync_action(bare), "{bare} must be unknown");
        assert_eq!(conflict_entity(bare), conflict_entity(dotted));

        // Bare name remote, newer and stronger: local is preserved.
        let local = item_with_payload(older, dotted, dotted_payload);
        let remote = item_with_payload(newer, bare, bare_payload);
        let resolved = resolve_conflict(&local, &remote);
        assert_eq!(
            resolved.winner.id, local.id,
            "remote {bare} must never win over {dotted}"
        );
        assert_eq!(resolved.winner.payload, local.payload);

        // Bare name local, older: still preserved, never resolved
        // away by the dotted remote however new or strong.
        let local = item_with_payload(older, bare, bare_payload);
        let remote = item_with_payload(newer, dotted, dotted_payload);
        let resolved = resolve_conflict(&local, &remote);
        assert_eq!(
            resolved.winner.id, local.id,
            "local {bare} must be preserved against {dotted}"
        );
        assert_eq!(resolved.winner.payload, local.payload);
    }
}

/// An envelope carrying top-level fields outside the known slots
/// (`merge_type`/`local`/`remote`/`extra`/`local_extra`/`remote_extra`)
/// must not lose them silently on merge. A hybrid envelope that also
/// carries its own `{sku, delta}` is carrying a third stock fact, and
/// an unknown key from a newer client may carry facts this build
/// cannot read: either way the residual fields survive as one side,
/// so the applier — the authority on malformed shapes — applies the
/// hybrid delta or refuses the unknown shape visibly, instead of the
/// merge receipting a union that quietly dropped a movement. This is
/// the same lose-no-fact rule that preserves a non-array `extra`.
#[test]
fn crdt_merge_preserves_unknown_envelope_fields_as_a_side() {
    // Hybrid: the envelope's own sku/delta is a third fact.
    let local = stock_item(
        r#"{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"remote":{"sku":"B","delta":2},"sku":"C","delta":3}"#,
    );
    let remote = stock_item(r#"{"sku":"D","delta":4}"#);
    let resolved = resolve_stock_crdt(&local, &remote);
    assert_eq!(
        merged_delta_set(&resolved.winner.payload),
        vec![
            r#"{"delta":1,"sku":"A"}"#.to_string(),
            r#"{"delta":2,"sku":"B"}"#.to_string(),
            r#"{"delta":3,"sku":"C"}"#.to_string(),
            r#"{"delta":4,"sku":"D"}"#.to_string(),
        ],
        "the hybrid envelope's own delta must survive the merge: {}",
        resolved.winner.payload
    );

    // Unknown key: preserved verbatim as a side for the applier to
    // judge, in either argument order, and re-merging the result is
    // absorbed (the residual does not multiply).
    let local = stock_item(
        r#"{"merge_type":"crdt_delta","local":{"sku":"A","delta":1},"remote":{"sku":"B","delta":2},"future_deltas":[{"sku":"C","delta":3}]}"#,
    );
    let remote = stock_item(r#"{"sku":"D","delta":4}"#);
    for resolved in [
        resolve_stock_crdt(&local, &remote),
        resolve_stock_crdt(&remote, &local),
    ] {
        let set = merged_delta_set(&resolved.winner.payload);
        assert_eq!(set.len(), 4, "{}", resolved.winner.payload);
        assert!(
            set.contains(&r#"{"future_deltas":[{"delta":3,"sku":"C"}]}"#.to_string()),
            "unknown envelope fields must survive as a side: {}",
            resolved.winner.payload
        );
        let again = resolve_stock_crdt(&resolved.winner, &resolved.winner);
        assert_eq!(
            merged_delta_set(&again.winner.payload),
            set,
            "self-merge of a residual-carrying envelope must be absorbed"
        );
    }
}
