//! Unit tests for the platform-sync crate root (`lib.rs`): batch
//! building (P-1/P-2), the SyncError taxonomy display impls, engine
//! construction, ADR #11 server-migration propagation through the pull
//! and snapshot paths, SYNC-01 engine replay safety + durable anchor
//! advancement, dead-letter anchor retention, AnchorExpired snapshot
//! recovery + anchor reset, and RUST-04 import_snapshot validation,
//! idempotency, and rollback semantics. Extracted from the inline
//! `mod tests` in `lib.rs` (F-018).

use super::*;
use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::sync_client::SyncConfig;

// ── build_batches ────────────────────────────────────────────

#[test]
fn build_batches_empty() {
    let batches = build_batches(&[], MAX_BATCH_BYTES);
    assert_eq!(
        batches,
        [] as [std::vec::Vec<kasirmu_core::OfflineQueueItem>; 0]
    );
}

#[test]
fn build_batches_single_item() {
    let items = vec![OfflineQueueItem::new("test", "{}")];
    let batches = build_batches(&items, MAX_BATCH_BYTES);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].len(), 1);
}

#[test]
fn build_batches_multiple_items_one_batch() {
    let items: Vec<_> = (0..5)
        .map(|i| OfflineQueueItem::new("test", format!("{{\"n\":{i}}}")))
        .collect();
    // 5 tiny items should fit in one 64 KB batch.
    let batches = build_batches(&items, MAX_BATCH_BYTES);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].len(), 5);
}

#[test]
fn build_batches_respects_byte_limit() {
    // Create payloads that force splitting: each item serialises to
    // ~33 KB (payload + JSON envelope overhead). Two items exceed the
    // 64 KB budget, forcing a split after the first item.
    let big_payload = "x".repeat(33 * 1024);
    let small = "{}";
    let items = vec![
        OfflineQueueItem::new("a", &big_payload),
        OfflineQueueItem::new("b", &big_payload),
        OfflineQueueItem::new("c", small),
    ];
    let batches = build_batches(&items, MAX_BATCH_BYTES);
    assert!(
        batches.len() >= 2,
        "large items should cause splitting, got {} batches",
        batches.len()
    );
    // Each batch should have at least 1 item.
    for batch in &batches {
        assert!(!batch.is_empty(), "no empty batches allowed");
    }
}

#[test]
fn build_batches_sorts_by_priority() {
    use kasirmu_core::offline::SyncPriority;

    let critical = OfflineQueueItem::with_priority("a", "{}", SyncPriority::Critical);
    let normal = OfflineQueueItem::with_priority("b", "{}", SyncPriority::Normal);
    let low = OfflineQueueItem::with_priority("c", "{}", SyncPriority::Low);
    // Put them in reverse priority order to verify sorting.
    let items = vec![low.clone(), normal.clone(), critical.clone()];
    let batches = build_batches(&items, MAX_BATCH_BYTES);
    // All 3 small items should fit in one batch, but Critical must be first.
    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    assert_eq!(batch[0].priority, SyncPriority::Critical);
    assert_eq!(batch[1].priority, SyncPriority::Normal);
    assert_eq!(batch[2].priority, SyncPriority::Low);
}

#[test]
fn build_batches_minimum_one_item_per_batch() {
    // An item larger than the byte limit still gets its own batch
    // (minimum 1 item per batch, no empty requests).
    let huge = "x".repeat(128 * 1024); // 128 KB payload
    let items = vec![OfflineQueueItem::new("huge", &huge)];
    let batches = build_batches(&items, MAX_BATCH_BYTES);
    assert_eq!(batches.len(), 1, "single huge item still gets a batch");
    assert_eq!(batches[0].len(), 1);
}

// ── O-M34: the size estimate must never under-count ──────────────
//
// `build_batches` used to serialise every item with `serde_json::to_vec` just
// to measure it. It now charges a conservative estimate, which is only safe if
// the estimate is an UPPER bound: an under-count silently pushes a batch past
// MAX_BATCH_BYTES, which defeats the body limit the batching exists for. The
// tests below pin that bound (measured, printing the margin on failure) and
// the request-level consequence of it.

/// A worst-case corpus for the estimate: every shape that can make the JSON
/// LARGER than the payload bytes, plus the shapes that only inflate the
/// envelope.
///
/// `serde_json` escapes `"`, `\\`, `\b`, `\f`, `\n`, `\r`, `\t` and every
/// other control character to two bytes each, while non-ASCII UTF-8 passes
/// through unescaped — so quotes and control characters are the payloads that
/// break a naive `payload.len() + constant` estimate, and they are here.
fn estimate_corpus() -> Vec<(&'static str, OfflineQueueItem)> {
    let mut corpus: Vec<(&'static str, OfflineQueueItem)> = vec![
        ("empty payload", OfflineQueueItem::new("a", "")),
        (
            "small json",
            OfflineQueueItem::new("complete_sale", r#"{"total":150000}"#),
        ),
        (
            "small json multi-field",
            OfflineQueueItem::new(
                "void_sale",
                r#"{"sale_id":"0190f5c0-0000-7000-8000-000000000000","reason":"customer changed mind","total":1234}"#,
            ),
        ),
        ("4096 quotes", OfflineQueueItem::new("a", "\"".repeat(4096))),
        (
            "4096 backslashes",
            OfflineQueueItem::new("a", "\\".repeat(4096)),
        ),
        ("4096 tabs", OfflineQueueItem::new("a", "\t".repeat(4096))),
        (
            "4480 control chars",
            OfflineQueueItem::new(
                "a",
                (0u8..32).map(|b| b as char).collect::<String>().repeat(140),
            ),
        ),
        (
            "4096 bytes accented",
            OfflineQueueItem::new("a", "é".repeat(2048)),
        ),
        (
            "4096 bytes CJK",
            OfflineQueueItem::new("a", "亜".repeat(1365)),
        ),
        (
            "4096 bytes emoji",
            OfflineQueueItem::new("a", "😀".repeat(1024)),
        ),
        (
            "lone surrogate escapes",
            OfflineQueueItem::new("a", "\\ud800".repeat(600)),
        ),
        (
            "33 KB payload",
            OfflineQueueItem::new("b", "x".repeat(33 * 1024)),
        ),
        (
            "128 KB payload",
            OfflineQueueItem::new("huge", "x".repeat(128 * 1024)),
        ),
        (
            "24 KB ascii + 4 KB accents",
            OfflineQueueItem::new("a", format!("{}{}", "x".repeat(24000), "é".repeat(2048))),
        ),
    ];

    // A long ACTION — it rides the wire beside the payload.
    corpus.push(("long action", OfflineQueueItem::new("a".repeat(200), "{}")));

    // A long `last_error` — an envelope field a failed item carries.
    let mut with_error = OfflineQueueItem::new("complete_sale", "{}");
    with_error.last_error = Some("e".repeat(500));
    corpus.push(("long last_error", with_error));

    // Several long string fields at once: the measured worst envelope.
    let mut many_strings = OfflineQueueItem::new("c".repeat(200), "{}");
    many_strings.last_error = Some("e".repeat(500));
    many_strings.origin_terminal_id = Some("t".repeat(64));
    many_strings.tenant_id = "u".repeat(64);
    corpus.push(("long action + last_error + ids", many_strings));

    corpus
}

/// THE invariant the whole change rests on: the estimate is never smaller than
/// the real serialised length. An under-count here means `build_batches` fills
/// a request past MAX_BATCH_BYTES, which is exactly what the 30 s transport
/// ceiling and the server body limit exist to prevent.
///
/// The failure message prints the measured margin for every case, so a future
/// change that erodes it (a shorter constant, a dropped term) fails with the
/// number rather than a bare inequality.
#[test]
fn build_batches_estimate_never_under_estimates_the_wire() {
    let mut failures: Vec<String> = Vec::new();
    let mut margins: Vec<String> = Vec::new();

    for (label, item) in estimate_corpus() {
        let actual = serde_json::to_vec(&item)
            .expect("a queue item always serialises")
            .len();
        let estimate = estimate_item_bytes(&item);
        if estimate < actual {
            failures.push(format!(
                "{label}: estimate {estimate} < actual {actual} (payload {} bytes)",
                item.payload.len()
            ));
        }
        margins.push(format!(
            "{label}: estimate {estimate} / actual {actual} (+{})",
            estimate.saturating_sub(actual)
        ));
    }

    assert!(
        failures.is_empty(),
        "the estimate must NEVER under-count the serialised item:\n  {}\nfull margins:\n  {}",
        failures.join("\n  "),
        margins.join("\n  ")
    );
}

/// The escaping term is what covers payloads JSON must escape. This pins the
/// two measured shapes where `payload.len() + constant` alone under-counts,
/// so a future edit that "simplifies" the estimate back to the naive form
/// fails here instead of on a live queue: 4096 quotes serialise to 8441 bytes
/// and 4480 control characters to 24329, both more than a flat
/// `payload.len() + envelope`.
#[test]
fn build_batches_estimate_covers_json_escaping_a_flat_constant_would_miss() {
    for (label, payload) in [
        ("quotes", "\"".repeat(4096)),
        ("backslashes", "\\".repeat(4096)),
        (
            "control characters",
            (0u8..32).map(|b| b as char).collect::<String>().repeat(140),
        ),
    ] {
        let item = OfflineQueueItem::new("a", &payload);
        let actual = serde_json::to_vec(&item).unwrap().len();
        let flat = payload.len() + BATCH_ITEM_ENVELOPE_BYTES;
        assert!(
            actual > flat,
            "{label}: this case is meant to DEFEAT a flat estimate; it did not (actual {actual}, flat {flat})"
        );
        assert!(
            estimate_item_bytes(&item) >= actual,
            "{label}: the shipped estimate must still cover it (actual {actual}, estimate {})",
            estimate_item_bytes(&item)
        );
    }
}

/// The REQUEST bound, end to end: after batching with the real transport
/// margins subtracted, every batch's serialised body — as
/// `SyncTransport::push_items` sends it — fits in one MAX_BATCH_BYTES request.
///
/// Both arms are checked because a stamped push regrows every payload with
/// `_terminal`/`_vector` before it goes on the wire, and the body is a bare
/// JSON array the per-item estimate never charged for.
#[test]
fn build_batches_wire_body_respects_the_transport_budget() {
    use kasirmu_core::offline::SyncPriority;

    // A mix: many tiny items (envelope-dominated), a few large ones
    // (payload-dominated), an escaping-heavy one, and a non-ASCII one.
    let mut items: Vec<OfflineQueueItem> = Vec::new();
    for i in 0..200 {
        items.push(OfflineQueueItem::with_priority(
            "complete_sale",
            format!(r#"{{"seq":{i},"total":{}}}"#, i * 100),
            SyncPriority::Critical,
        ));
    }
    for i in 0..12 {
        items.push(OfflineQueueItem::new(
            "complete_sale",
            format!(r#"{{"seq":{i},"pad":"{}"}}"#, "x".repeat(6000)),
        ));
    }
    items.push(OfflineQueueItem::new("void_sale", "\"".repeat(4096)));
    items.push(OfflineQueueItem::new("void_sale", "é".repeat(4096)));

    for stamps in [false, true] {
        let budget = MAX_BATCH_BYTES
            .saturating_sub(transport_margin_per_item(stamps) * items.len())
            .saturating_sub(TRANSPORT_MARGIN_BASE_BYTES);
        let batches = build_batches(&items, budget);

        // Every item accounted for, exactly once.
        assert_eq!(
            batches.iter().map(Vec::len).sum::<usize>(),
            items.len(),
            "every item must land in exactly one batch (stamps={stamps})"
        );

        for (i, batch) in batches.iter().enumerate() {
            let wire: Vec<OfflineQueueItem> = if stamps {
                batch
                    .iter()
                    .map(|item| {
                        let mut copy = item.clone();
                        copy.payload = crate::crdt::stamp_payload(
                            &item.payload,
                            "0123456789abcdef0123456789abcdef",
                            7,
                        );
                        copy
                    })
                    .collect()
            } else {
                batch.clone()
            };
            let body = serde_json::to_vec(&wire)
                .expect("a batch always serialises")
                .len();
            assert!(
                body <= MAX_BATCH_BYTES,
                "batch {i} body {body} bytes exceeds MAX_BATCH_BYTES {MAX_BATCH_BYTES} (stamps={stamps}, {} items)",
                batch.len()
            );
        }
    }
}

/// The order `build_batches` produces is still THE shared rule — computed, as
/// of O-M34, without copying the backlog. Pinned here because the clone that
/// used to carry the order is gone: a lift that dropped the `id` tie-break
/// would look right on tier-sorted input and reshuffle same-millisecond items.
#[test]
fn build_batches_order_uses_the_shared_rule_without_cloning_the_backlog() {
    use kasirmu_core::offline::SyncPriority;

    const AT: &str = "2026-01-01T00:00:00.000Z";
    let mk = |action: &str, priority: SyncPriority, at: &str| {
        let mut item = OfflineQueueItem::with_priority(action, "{}", priority);
        item.created_at = at.to_owned();
        item
    };
    // Low first, and two Criticals sharing one millisecond.
    let items = vec![
        mk("bulk", SyncPriority::Low, "2025-12-31T00:00:00.000Z"),
        mk("crit-a", SyncPriority::Critical, AT),
        mk("catalog", SyncPriority::Normal, AT),
        mk("crit-b", SyncPriority::Critical, AT),
    ];

    let batches = build_batches(&items, MAX_BATCH_BYTES);
    assert_eq!(
        batches.len(),
        1,
        "all four are tiny and belong in one batch"
    );
    let got: Vec<&str> = batches[0].iter().map(|i| i.action.as_str()).collect();

    let mut expected: Vec<OfflineQueueItem> = items.clone();
    kasirmu_core::offline::order_for_push(&mut expected);
    let expected: Vec<&str> = expected.iter().map(|i| i.action.as_str()).collect();

    assert_eq!(
        got, expected,
        "batch order must be the order_for_push order"
    );
    assert_eq!(got[0], "crit-a");
    assert_eq!(
        got[1], "crit-b",
        "same millisecond is broken by id, ascending"
    );
    assert_eq!(got[3], "bulk", "Low transmits last");
}

// ── SyncError ────────────────────────────────────────────────

#[test]
fn sync_error_transport_display() {
    let err = SyncError::Transport("connection timeout".into());
    assert_eq!(err.to_string(), "transport error: connection timeout");
}

#[test]
fn sync_error_queue_display() {
    let err = SyncError::Queue("item not found".into());
    assert_eq!(err.to_string(), "queue error: item not found");
}

#[test]
fn sync_error_replication_display() {
    let err = SyncError::Replication("push failed".into());
    assert_eq!(err.to_string(), "replication error: push failed");
}

#[test]
fn sync_error_conflict_display() {
    let err = SyncError::Conflict("version mismatch".into());
    assert_eq!(err.to_string(), "conflict error: version mismatch");
}

#[test]
fn sync_error_config_display() {
    let err = SyncError::Config("missing server URL".into());
    assert_eq!(err.to_string(), "configuration error: missing server URL");
}

#[test]
fn sync_error_database_display() {
    let err = SyncError::Database(kasirmu_core::CoreError::NotFound {
        entity: "item",
        id: "x".into(),
    });
    let msg = err.to_string();
    assert!(
        msg.contains("database error"),
        "expected database error, got: {msg}"
    );
    assert!(
        msg.contains("not found"),
        "expected 'not found' in message, got: {msg}"
    );
}

#[test]
fn sync_error_server_migrated_display() {
    let err = SyncError::ServerMigrated {
        new_url: "https://new.example.com".into(),
    };
    assert_eq!(
        err.to_string(),
        "server migrated to https://new.example.com"
    );
}

#[test]
fn sync_error_server_migrated_debug() {
    let err = SyncError::ServerMigrated {
        new_url: "https://new.example.com".into(),
    };
    let debug = format!("{err:?}");
    assert!(debug.contains("ServerMigrated"));
    assert!(debug.contains("https://new.example.com"));
}

#[test]
fn sync_error_debug() {
    let err = SyncError::Transport("e".into());
    assert_ne!(format!("{err:?}"), "");
}

#[test]
fn sync_error_from_requwest_error() {
    // Verify the From<reqwest::Error> impl compiles by checking the
    // conversion function signature at compile time.
    fn assert_convert(_e: reqwest::Error) -> SyncError {
        SyncError::from(_e)
    }
    let _ = assert_convert;
}

// ── SyncEngine ───────────────────────────────────────────────

#[test]
fn sync_engine_new_creates_transport() {
    let config = SyncConfig {
        server_url: "http://localhost:3099".into(),
        api_key: None,
    };
    let engine = SyncEngine::new(config);
    assert_eq!(engine.config.server_url, "http://localhost:3099");
}

#[test]
fn sync_engine_new_with_api_key() {
    let config = SyncConfig {
        server_url: "http://localhost:3099".into(),
        api_key: Some("sk-key".into()),
    };
    let engine = SyncEngine::new(config);
    assert_eq!(engine.config.api_key, Some("sk-key".into()));
}

// ── Embedder stamping contract (doc + debug_assert on run_sync_cycle) ──

/// An engine built without a stamping seed reports NO counter. This is the
/// state run_sync_cycle's `debug_assert!` fires on: an embedder that calls
/// the cycle without seeding would push `_vector`-less payloads, and the
/// server would skip conflict detection for this terminal.
#[test]
fn sync_engine_without_stamping_seed_reports_no_counter() {
    let engine = SyncEngine::new(SyncConfig {
        server_url: "http://localhost:3099".into(),
        api_key: None,
    });
    assert_eq!(
        engine.last_stamped_counter(),
        None,
        "a fresh engine stamps nothing until with_vector_stamping is called"
    );
}

/// Seeding the engine stamps it: the counter is now Some, so the
/// run_sync_cycle `debug_assert!` is satisfied and the push will carry a
/// `_vector`.
#[test]
fn sync_engine_with_stamping_seed_reports_a_counter() {
    let engine = SyncEngine::new(SyncConfig {
        server_url: "http://localhost:3099".into(),
        api_key: None,
    })
    .with_vector_stamping("term-embed", 40);
    assert_eq!(
        engine.last_stamped_counter(),
        Some(40),
        "the seed value is the highest counter stamped so far"
    );
}

// ── SyncResult ───────────────────────────────────────────────

#[test]
fn sync_result_ok() {
    let result: SyncResult<i32> = Ok(42);
    assert_eq!(result.unwrap(), 42);
}

#[test]
fn sync_result_err() {
    let result: SyncResult<i32> = Err(SyncError::Config("bad config".into()));
    assert!(result.is_err());
    assert_eq!(
        result.unwrap_err().to_string(),
        "configuration error: bad config"
    );
}

// ── ADR #11: run_sync_cycle snapshot redirect propagation ─

#[tokio::test]
async fn run_sync_cycle_propagates_snapshot_server_migrated() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let new_url = "https://snapshot-propagated.example.com";
    // Server returns 410 on pull → triggers AnchorExpired → snapshot
    // path. Snapshot returns 421 → ServerMigrated should propagate.
    let server_url = crate::test_helpers::spawn_anchor_then_redirect_server(new_url).await;

    let db = migrations::fresh_db();
    let store = Store::new(&db);
    // Enqueue one item so push succeeds (server accepts everything),
    // then pull gets 410 → snapshot gets 421.
    store
        .enqueue_offline("test_action", r#"{"val":1}"#)
        .unwrap();

    let config = SyncConfig {
        server_url: server_url.clone(),
        api_key: None,
    };
    let engine = SyncEngine::new(config);

    let result = engine.run_sync_cycle(&store).await;

    match result {
        Err(SyncError::ServerMigrated { new_url: url }) => {
            assert_eq!(url, new_url, "ServerMigrated should carry the new_url");
        }
        other => panic!("expected SyncError::ServerMigrated from snapshot path, got {other:?}"),
    }
}

#[tokio::test]
async fn run_sync_cycle_propagates_pull_server_migrated() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let new_url = "https://pull-propagated.example.com";
    // Server returns 421 on all endpoints — pull gets it directly.
    let server_url = crate::test_helpers::spawn_redirect_server(new_url).await;

    let db = migrations::fresh_db();
    let store = Store::new(&db);

    let config = SyncConfig {
        server_url: server_url.clone(),
        api_key: None,
    };
    let engine = SyncEngine::new(config);

    let result = engine.run_sync_cycle(&store).await;

    match result {
        Err(SyncError::ServerMigrated { new_url: url }) => {
            assert_eq!(url, new_url, "ServerMigrated should carry the new_url");
        }
        other => panic!("expected SyncError::ServerMigrated from pull path, got {other:?}"),
    }
}

// ── SYNC-01 parity: engine pull is replay-safe + anchor-advanced ─

/// Spawn a mock server whose pull endpoint ALWAYS returns the same
/// remote `stock.adjusted` item regardless of the `since`/`cursor`
/// request params — simulates a server that replays history or a
/// client whose anchor was lost. `/api/health` is served so the
/// engine's pre-sync health check passes.
async fn spawn_replaying_engine_server() -> String {
    use crate::transport::{PullResponse, PushOutcome, PushResponse};
    use axum::{
        Json, Router,
        routing::{get, post},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":10}"#,
        );
        // Fixed id + timestamp so the SAME remote item is returned on
        // every pull — exactly the replay scenario SYNC-01 targets.
        // Deliberately ignores the since/cursor params, like a server
        // that no longer retains history past its anchor.
        item.id = "remote-engine-replay-1".into();
        item.created_at = "2026-01-01T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/health", get(|| async { axum::http::StatusCode::OK }))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// SYNC-01 regression at the ENGINE level: the immediate/manual sync
/// path must apply a replayed remote item exactly once and persist the
/// durable pull anchor, matching the daemon. Previously the engine
/// derived `since` from the local queue's synced timestamps — which
/// pulled remote items never move — so every cycle re-fetched and
/// re-applied the same remote mutations (silent inventory corruption).
#[tokio::test]
async fn engine_applies_replayed_remote_item_only_once() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let server_url = spawn_replaying_engine_server().await;
    let db = migrations::fresh_db();
    let store = Store::new(&db);

    // Seed product + inventory so the remote +10 adjustment has a target.
    db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();

    let engine = SyncEngine::new(SyncConfig {
        server_url: server_url.clone(),
        api_key: None,
    });

    // Cycle 1: applies the +10 delta (50 → 60) and advances the anchor.
    let result_1 = engine.run_sync_cycle(&store).await.unwrap();
    assert_eq!(result_1.pulled, 1, "first cycle must pull the remote item");
    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);

    let pull_state = store.get_sync_pull_state().unwrap();
    assert_eq!(
        pull_state.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "durable pull anchor must be persisted after the first cycle"
    );

    // Cycle 2: the server replays the SAME item. The idempotency
    // ledger must skip it — stock stays 60, not 70.
    let result_2 = engine.run_sync_cycle(&store).await.unwrap();
    assert_eq!(
        result_2.pulled, 1,
        "second cycle re-pulls the replayed item"
    );
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        60,
        "replayed remote item must NOT be applied a second time (SYNC-01)"
    );

    let ledger_rows: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE item_id = 'remote-engine-replay-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ledger_rows, 1, "ledger must hold exactly one receipt");
}

/// Spawn a mock server whose FIRST pull returns a garbled page (no
/// items, but a `next_cursor`) and every later pull returns a
/// genuinely empty page (no cursor).
async fn spawn_empty_page_cursor_engine_server() -> String {
    use crate::transport::{PullResponse, PushOutcome, PushResponse};
    use axum::{
        Json, Router,
        extract::State,
        routing::{get, post},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pulls = Arc::new(AtomicUsize::new(0));

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(
        State(pulls): State<Arc<AtomicUsize>>,
        Json(_req): Json<serde_json::Value>,
    ) -> Json<PullResponse> {
        // The producer only emits a cursor when a full page overflowed,
        // so an empty page carrying one is garbled: following it can
        // never advance the anchor, and a server minting a fresh cursor
        // per empty page would keep this loop pulling forever.
        let first = pulls.fetch_add(1, Ordering::SeqCst) == 0;
        Json(PullResponse {
            items: Vec::new(),
            next_cursor: first.then(|| "garbled-cursor".to_string()),
        })
    }

    let app = Router::new()
        .route("/api/health", get(|| async { axum::http::StatusCode::OK }))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state(pulls);

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Engine parity with both daemons' empty-page stall
/// (`http_harness_empty_pull_page_with_cursor_surfaces_stall`,
/// `harness_empty_pull_page_with_cursor_surfaces_stall_not_clean_cycle`):
/// an empty pull page carrying a `next_cursor` must surface as the
/// cycle error with the durable anchor retained, never be followed
/// (persisting the garbled cursor could skip rows on the next cycle)
/// and never report a clean cycle. A genuinely empty page stays clean.
#[tokio::test]
async fn engine_empty_pull_page_with_cursor_surfaces_stall() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let server_url = spawn_empty_page_cursor_engine_server().await;
    let db = migrations::fresh_db();
    let store = Store::new(&db);

    let engine = SyncEngine::new(SyncConfig {
        server_url: server_url.clone(),
        api_key: None,
    });

    // Timeout-guarded: following ever-advancing garbled cursors is a
    // livelock, and a regression must fail this test, not hang it.
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        engine.run_sync_cycle(&store),
    )
    .await
    .expect("empty page with a cursor must not livelock the pull loop");
    match result {
        Err(SyncError::Transport(msg)) => {
            assert!(
                msg.contains("empty pull page"),
                "stall must be named, got: {msg}"
            );
        }
        other => panic!("expected Transport stall error, got {other:?}"),
    }
    let pull_state = store.get_sync_pull_state().unwrap();
    assert_eq!(
        pull_state.since, None,
        "garbled page must not move the anchor"
    );
    assert_eq!(
        pull_state.cursor, None,
        "garbled cursor must not be persisted"
    );

    // Recovery: a genuinely empty page (no cursor) is a clean cycle.
    let recovered = engine.run_sync_cycle(&store).await.unwrap();
    assert_eq!(recovered.pulled, 0, "empty page pulls nothing");
}

/// Spawn a mock server whose pull endpoint ALWAYS returns a malformed
/// remote sale (a line referencing a product that does not exist), so
/// `apply_remote_atomic` fails on every attempt.
async fn spawn_poison_engine_server() -> String {
    use crate::transport::{PullResponse, PushOutcome, PushResponse};
    use axum::{
        Json, Router,
        routing::{get, post},
    };

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        // A malformed payload is PERMANENT now (quarantined on the first
        // attempt — it can never parse on a replay), so the transient fiction
        // is a Db-class FOREIGN KEY violation on the location instead. The
        // engine's store must carry the COFFEE product or the sku lookup
        // would answer NotFound — also permanent.
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":5,"location_id":"00000000-0000-0000-0000-000000000000"}"#,
        );
        item.id = "remote-engine-poison-1".into();
        item.created_at = "2026-01-03T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }

    let app = Router::new()
        .route("/api/health", get(|| async { axum::http::StatusCode::OK }))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Engine-level dead-letter test (parity with the daemon's
/// `daemon_retains_anchor_until_remote_item_is_dead_lettered`): a
/// TRANSIENTLY failing remote item (a Db FOREIGN KEY violation) must
/// retain the durable anchor while it is retryable, then allow the anchor
/// to advance after the third failed attempt dead-letters it.
#[tokio::test]
async fn engine_retains_anchor_until_remote_item_is_dead_lettered() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let server_url = spawn_poison_engine_server().await;
    let db = migrations::fresh_db();
    // The poison payload targets a missing COFFEE product *location*; the
    // product itself must exist so the failure lands on the FOREIGN KEY (Db,
    // transient) and not on the sku lookup (NotFound, permanent).
    db.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency)
             VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD')",
        [],
    )
    .unwrap();
    let store = Store::new(&db);

    let engine = SyncEngine::new(SyncConfig {
        server_url: server_url.clone(),
        api_key: None,
    });

    for attempt in 1..=3 {
        let result = engine.run_sync_cycle(&store).await.unwrap();
        assert_eq!(
            result.pulled, 1,
            "cycle {attempt} must pull the poison item"
        );

        let pull_state = store.get_sync_pull_state().unwrap();
        let dead_lettered = store
            .is_remote_failure_dead_lettered("remote-engine-poison-1")
            .unwrap();

        if attempt < 3 {
            assert!(
                pull_state.since.is_none(),
                "retryable failure must retain the anchor (attempt {attempt})"
            );
            assert!(!dead_lettered);
        } else {
            assert!(
                pull_state.since.is_some(),
                "dead-lettered item may advance the anchor"
            );
            assert!(dead_lettered);
        }
    }

    let attempts: i64 = db
        .query_row(
            "SELECT attempts FROM sync_remote_failures WHERE item_id = 'remote-engine-poison-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(attempts, 3);
}

// ── AnchorExpired snapshot recovery: durable anchor reset ───────

/// Spawn a mock server whose pull endpoint mirrors the real cloud
/// server's P-1 retention check: it returns 410 `anchor_expired` ONLY
/// when the client's `since` predates the server's oldest retained row
/// (`2026-02-01`), and otherwise serves a remote `stock.adjusted` item.
/// The snapshot endpoint returns a valid reference-data snapshot and
/// counts every hit via the shared [`std::sync::atomic::AtomicUsize`].
async fn spawn_anchor_expired_then_healthy_server()
-> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use crate::transport::{PullResponse, PushOutcome, PushResponse};
    use axum::{
        Json, Router,
        extract::State,
        http::StatusCode,
        response::IntoResponse,
        routing::{get, post},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    const OLDEST_AVAILABLE: &str = "2026-02-01T00:00:00.000Z";

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let snapshot_hits = std::sync::Arc::new(AtomicUsize::new(0));

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }

    // 410 only when `since` predates the retention floor; a reset anchor
    // (== oldest_available) flows items normally.
    async fn handle_pull(Json(req): Json<crate::transport::PullRequest>) -> impl IntoResponse {
        if let Some(ref since) = req.since
            && since.as_str() < OLDEST_AVAILABLE
        {
            return (
                StatusCode::GONE,
                Json(serde_json::json!({
                    "error": "anchor_expired",
                    "oldest_available": OLDEST_AVAILABLE,
                })),
            )
                .into_response();
        }
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":5}"#,
        );
        item.id = "post-snapshot-item".into();
        item.created_at = "2026-03-01T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
        .into_response()
    }

    async fn handle_snapshot(
        State(hits): State<std::sync::Arc<AtomicUsize>>,
    ) -> Json<crate::transport::SyncSnapshotResponse> {
        hits.fetch_add(1, Ordering::SeqCst);
        Json(crate::transport::SyncSnapshotResponse {
            version: 1,
            products: vec![crate::transport::SnapshotProduct {
                id: "p-snap".into(),
                sku: "SNAPSHOT-COFFEE".into(),
                name: "Snapshot Coffee".into(),
                price_minor: 350,
                currency: "USD".into(),
                category_id: None,
                barcode: None,
                created_at: None,
                updated_at: None,
                price_updated_at: None,
                track_serial: false,
                store_id: None,
                ..crate::transport::SnapshotProduct::default()
            }],
            tax_rates: vec![],
            users: vec![],
        })
    }

    async fn handle_health() -> impl IntoResponse {
        (StatusCode::OK, Json(serde_json::json!({"status": "ok"})))
    }

    let app = Router::new()
        .route("/api/health", get(handle_health))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .route("/api/sync/snapshot", get(handle_snapshot))
        .with_state(snapshot_hits.clone());

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    (format!("http://localhost:{port}"), snapshot_hits)
}

/// Regression: after an `AnchorExpired` snapshot import succeeds, the
/// durable pull anchor must be reset (to the server's oldest retained
/// row, or cleared) so the next cycle is not expired again. Previously
/// the stale anchor was kept, so every cycle re-triggered AnchorExpired
/// and re-fetched the whole snapshot.
#[tokio::test]
async fn engine_resets_anchor_after_snapshot_import() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;
    use std::sync::atomic::Ordering;

    let (server_url, snapshot_hits) = spawn_anchor_expired_then_healthy_server().await;
    let db = migrations::fresh_db();
    let store = Store::new(&db);

    // Seed product + inventory so the post-reset +5 adjustment has a
    // target.
    db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();

    // A pre-existing stale anchor, older than the server's oldest
    // retained row — P-1 retention has pruned the gap.
    store
        .set_sync_pull_state(Some("2025-01-01T00:00:00.000Z"), None)
        .unwrap();

    let engine = SyncEngine::new(SyncConfig {
        server_url: server_url.clone(),
        api_key: None,
    });

    // Cycle 1: stale anchor → 410 → snapshot fetched + imported.
    let result_1 = engine.run_sync_cycle(&store).await.unwrap();
    assert_eq!(result_1.pulled, 0, "cycle 1 expires before pulling items");
    assert_eq!(
        snapshot_hits.load(Ordering::SeqCst),
        1,
        "snapshot fetched exactly once in cycle 1"
    );
    // The snapshot import must have actually landed — the anchor reset
    // is conditional on a successful import.
    assert!(
        store
            .product_id_by_sku("SNAPSHOT-COFFEE")
            .unwrap()
            .is_some(),
        "snapshot reference data must be imported before the anchor resets"
    );
    // The durable anchor must be reset to the server's oldest retained
    // row so the next pull is not expired again.
    let state = store.get_sync_pull_state().unwrap();
    assert_eq!(
        state.since.as_deref(),
        Some("2026-02-01T00:00:00.000Z"),
        "durable anchor must advance to oldest_available after snapshot import"
    );
    assert_eq!(
        state.cursor, None,
        "cursor must be cleared after snapshot import"
    );

    // Cycle 2: the reset anchor is no longer expired — items flow, and
    // the snapshot is NOT fetched again.
    let result_2 = engine.run_sync_cycle(&store).await.unwrap();
    assert_eq!(result_2.pulled, 1, "cycle 2 pulls the post-snapshot item");
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        55,
        "post-snapshot +5 adjustment must apply"
    );
    assert_eq!(
        snapshot_hits.load(Ordering::SeqCst),
        1,
        "snapshot must NOT be re-fetched after the anchor reset"
    );
}

// ── P1-4: import_snapshot tests ───────────────────────────────

/// Seed a role so user FK constraints are satisfied.
fn seed_role(conn: &rusqlite::Connection, id: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name) VALUES (?1, ?2)",
        rusqlite::params![id, format!("Role {id}")],
    )
    .unwrap();
}

fn verify_product_sku_exists(sku: &str, store: &Store<'_>) -> bool {
    store.product_id_by_sku(sku).ok().flatten().is_some()
}

/// Build a typed snapshot product (RUST-04) with valid defaults.
fn product(sku: &str, name: &str, price_minor: i64) -> transport::SnapshotProduct {
    transport::SnapshotProduct {
        id: format!("id-{sku}"),
        sku: sku.to_owned(),
        name: name.to_owned(),
        price_minor,
        currency: "USD".to_owned(),
        category_id: None,
        barcode: None,
        created_at: None,
        updated_at: None,
        price_updated_at: None,
        track_serial: false,
        store_id: None,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
    }
}

/// Build a typed snapshot tax rate (RUST-04) with valid defaults.
///
/// Unscoped: every field of the scope/window block is `None`, which is the
/// tenant-global legacy shape — what a payload from a pre-20260921 server
/// deserializes to. Scoped tests set the fields explicitly.
fn tax_rate(id: &str, name: &str, rate_bps: i64) -> transport::SnapshotTaxRate {
    transport::SnapshotTaxRate {
        id: id.to_owned(),
        name: name.to_owned(),
        rate_bps,
        is_default: false,
        is_inclusive: false,
        created_at: None,
        updated_at: None,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: String::default(),
    }
}

/// Build a typed snapshot user (RUST-04) with valid defaults.
fn user(username: &str, display_name: &str, role_id: &str) -> transport::SnapshotUser {
    transport::SnapshotUser {
        id: format!("id-{username}"),
        username: username.to_owned(),
        display_name: display_name.to_owned(),
        role_id: role_id.to_owned(),
        is_active: true,
        created_at: None,
        updated_at: None,
    }
}

#[test]
fn import_snapshot_empty_returns_zero() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![],
    };
    let count = import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(count, 0, "empty snapshot should import 0 rows");
}

#[test]
fn import_snapshot_single_product() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-1".into(),
            sku: "COFFEE-001".into(),
            name: "Coffee Beans".into(),
            price_minor: 15000,
            currency: "IDR".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };
    let count = import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(count, 1, "one product should import 1 row");

    // Verify the product was created.
    assert!(store.product_id_by_sku("COFFEE-001").unwrap().is_some());
}

#[test]
fn import_snapshot_rejects_blank_sku() {
    // RUST-04: blank required fields must be rejected BEFORE the
    // transaction opens (previously they imported with defaults).
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-bad".into(),
            sku: "  ".into(),
            name: "No SKU Product".into(),
            price_minor: 100,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "product with blank sku must be rejected (RUST-04)"
    );
    assert!(!verify_product_sku_exists("", &store));
}

#[test]
fn import_snapshot_rejects_blank_name() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-bad".into(),
            sku: "NO-NAME".into(),
            name: String::default(),
            price_minor: 100,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "product with blank name must be rejected (RUST-04)"
    );
    assert!(!verify_product_sku_exists("NO-NAME", &store));
}

#[test]
fn import_snapshot_rejects_negative_price() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-bad".into(),
            sku: "NEG-PRICE".into(),
            name: "Negative Price".into(),
            price_minor: -100,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "product with negative price_minor must be rejected (RUST-04)"
    );
}

#[test]
fn import_snapshot_rejects_blank_tax_rate() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![transport::SnapshotTaxRate {
            id: String::default(),
            name: "Blank Tax".into(),
            rate_bps: 1000,
            is_default: false,
            is_inclusive: false,
            created_at: None,
            updated_at: None,
            legal_entity_id: None,
            location_id: None,
            effective_from: None,
            effective_to: None,
            rounding_mode: String::default(),
        }],
        users: vec![],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "tax rate with blank id must be rejected (RUST-04)"
    );
}

#[test]
fn import_snapshot_rejects_blank_user_fields() {
    // RUST-04: users must carry username/display_name/role_id;
    // previously a missing role_id imported as the empty string
    // (masking a malformed snapshot).
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "role-real");
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![transport::SnapshotUser {
            id: "u-corrupt".into(),
            username: "corrupted-staff".into(),
            display_name: "Corrupted Staff".into(),
            role_id: String::default(),
            is_active: true,
            created_at: None,
            updated_at: None,
        }],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "user with blank role_id must be rejected (RUST-04)"
    );
    let users = store.list_users().unwrap();
    assert!(!users.iter().any(|u| u.username == "corrupted-staff"));
}

#[test]
fn import_snapshot_rejects_newer_schema_version() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 999,
        products: vec![product("V-TOO-NEW", "Too New", 100)],
        tax_rates: vec![],
        users: vec![],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "snapshot with unsupported schema version must be rejected (RUST-04)"
    );
    assert!(!verify_product_sku_exists("V-TOO-NEW", &store));
}

#[test]
fn import_snapshot_idempotent_second_call_same_count() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "role-1");
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![product("IDEMPOTENT-1", "Idempotent Product", 5000)],
        tax_rates: vec![tax_rate("tax-vat-10", "VAT 10%", 1000)],
        users: vec![user("admin", "Admin", "role-1")],
    };
    let first = import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(first, 3, "first import: 3 rows");

    let second = import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(
        second, 3,
        "second import should also return 3 (ON CONFLICT upserts)"
    );
}

#[test]
fn import_snapshot_overwrites_existing_product() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot_v1 = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![product("UPDATABLE", "Old Name", 1000)],
        tax_rates: vec![],
        users: vec![],
    };
    import_snapshot(&store, &snapshot_v1).unwrap();

    let snapshot_v2 = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![product("UPDATABLE", "New Name", 2000)],
        tax_rates: vec![],
        users: vec![],
    };
    import_snapshot(&store, &snapshot_v2).unwrap();

    assert!(store.product_id_by_sku("UPDATABLE").unwrap().is_some());
}

#[test]
fn import_snapshot_overwrites_existing_user() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "role-admin");
    let store = Store::new(&conn);
    let snapshot_v1 = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![transport::SnapshotUser {
            id: "u-staff".into(),
            username: "staff-1".into(),
            display_name: "Old Display".into(),
            role_id: "role-admin".into(),
            is_active: true,
            created_at: None,
            updated_at: None,
        }],
    };
    import_snapshot(&store, &snapshot_v1).unwrap();

    let snapshot_v2 = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![transport::SnapshotUser {
            id: "u-staff".into(),
            username: "staff-1".into(),
            display_name: "New Display".into(),
            role_id: "role-admin".into(),
            is_active: false,
            created_at: None,
            updated_at: None,
        }],
    };
    import_snapshot(&store, &snapshot_v2).unwrap();

    let users = store.list_users().unwrap();
    let user = users.into_iter().find(|u| u.username == "staff-1").unwrap();
    // SYNC-06: pin_hash is NEVER read from the snapshot. The first
    // import writes the non-verifiable placeholder, and the second
    // import preserves it (the UPDATE clause omits pin_hash) — even
    // though the snapshot carried "new-hash", it must not land in DB.
    assert_eq!(user.pin_hash, "!snapshot-no-credential!");
    assert_ne!(user.pin_hash, "new-hash");
    assert_eq!(user.display_name, "New Display");
    assert!(!user.is_active);
}

#[test]
fn import_snapshot_never_reactivates_a_trashed_local_user() {
    // Twin of the core sync_pull pin: the snapshot carries no
    // deleted_at, so an active snapshot row conflicting with a
    // locally trashed user used to set is_active = 1 over the
    // tombstone, manufacturing a trashed-but-active holder.
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "role-admin");
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, deleted_at) \
         VALUES ('u-trashed', 'staff-1', 'REAL-LOCAL-HASH', 'Old Display', 'role-admin', 0, \
                 '2026-12-29T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![transport::SnapshotUser {
            id: "u-remote".into(),
            username: "staff-1".into(),
            display_name: "New Display".into(),
            role_id: "role-admin".into(),
            is_active: true,
            created_at: None,
            updated_at: None,
        }],
    };
    import_snapshot(&store, &snapshot).unwrap();

    let (active, deleted_at, display, hash): (i64, Option<String>, String, String) = conn
        .query_row(
            "SELECT is_active, deleted_at, display_name, pin_hash FROM users WHERE username = 'staff-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        active, 0,
        "a trashed user must not be reactivated by a pull"
    );
    assert_eq!(deleted_at.as_deref(), Some("2026-12-29T00:00:00.000Z"));
    assert_eq!(display, "New Display", "profile fields still sync");
    assert_eq!(hash, "REAL-LOCAL-HASH", "the local credential is preserved");
}

#[test]
fn import_snapshot_rejects_corrupted_product() {
    // RUST-04: a corrupted row (missing required fields) is rejected at
    // deserialization; a blank name is rejected here before the
    // transaction opens — never imported with defaults.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-corrupt".into(),
            sku: "CORRUPTED".into(),
            name: String::default(),
            price_minor: 100,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "corrupted product must be rejected, not imported with defaults (RUST-04)"
    );
    assert!(!verify_product_sku_exists("CORRUPTED", &store));
}

#[test]
fn import_snapshot_out_of_schema_fields_ignored() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "role-1");
    let store = Store::new(&conn);
    // RUST-04: unknown/extra fields stay wire-compatible — serde drops
    // them during deserialization (no deny_unknown_fields), so a server
    // that adds forward-compatible fields does not break the client.
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-extra".into(),
            sku: "EXTRA-FIELDS".into(),
            name: "Has Extra".into(),
            price_minor: 100,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![tax_rate("tax-extra", "Extra Tax", 500)],
        users: vec![user("extra-user", "Extra User", "role-1")],
    };
    // Also assert the wire shape tolerates unknown keys at the serde
    // boundary (unknown fields are ignored, matching the DTO derives).
    let wire = serde_json::json!({
        "version": 1,
        // Same producer-shape note as tax_rates below: `track_serial` and
        // `is_active` are required baseline columns, always travelled.
        "products": [{"id":"p-extra","sku":"EXTRA-FIELDS","name":"Has Extra","price_minor":100,"currency":"USD","track_serial":false,"is_active":true,"future_field":"kept"}],
        // `future_flag` is this test's subject (unknown keys must be tolerated).
        // The two flags are required and always travelled -- baseline columns,
        // `20260813_init.sql:885,888` -- so omitting them would test a shape no
        // server produced rather than the unknown-key tolerance under test.
        "tax_rates": [{"id":"tax-extra","name":"Extra Tax","rate_bps":500,"is_default":false,"is_inclusive":false,"future_flag":true}],
        "users": [{"id":"u-extra","username":"extra-user","display_name":"Extra User","role_id":"role-1","is_active":true,"metadata":"ignored"}]
    });
    let _rt: transport::SyncSnapshotResponse =
        serde_json::from_value(wire).expect("unknown fields are tolerated");
    let count = import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(count, 3, "all 3 entities with extra fields should import");
}

#[test]
fn import_snapshot_all_types_multiple_entities() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "r1");
    seed_role(&conn, "r2");
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![
            product("A", "Product A", 100),
            product("B", "Product B", 200),
            product("C", "Product C", 300),
        ],
        tax_rates: vec![tax_rate("tax-ppn", "PPN", 1100)],
        users: vec![user("user-a", "A", "r1"), user("user-b", "B", "r2")],
    };
    let count = import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(count, 6, "3 products + 1 tax rate + 2 users = 6 rows");

    // Verify all products exist.
    assert!(verify_product_sku_exists("A", &store));
    assert!(verify_product_sku_exists("B", &store));
    assert!(verify_product_sku_exists("C", &store));

    // Verify tax rate exists.
    let tax = store.get_tax_rate("tax-ppn").unwrap().unwrap();
    assert_eq!(tax.rate_bps, 1100);

    // Verify users exist.
    let users = store.list_users().unwrap();
    assert!(users.iter().any(|u| u.username == "user-a"));
    assert!(users.iter().any(|u| u.username == "user-b"));
}

#[test]
fn import_snapshot_partial_rollback_on_error() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);

    // First import valid product data.
    let valid = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![product("VALID", "Valid", 100)],
        tax_rates: vec![],
        users: vec![],
    };
    import_snapshot(&store, &valid).unwrap();
    assert!(verify_product_sku_exists("VALID", &store));

    // Now try to import a user with a non-existent role_id (FK violation).
    let invalid = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![],
        users: vec![user("broken-user", "Broken", "nonexistent-role")],
    };
    let result = import_snapshot(&store, &invalid);
    assert!(result.is_err(), "FK violation should cause error");

    // The invalid user should NOT be in the DB (transaction rolled back).
    let users = store.list_users().unwrap();
    assert!(
        !users.iter().any(|u| u.username == "broken-user"),
        "broken user should not exist after rollback"
    );

    // Previously valid product should still exist (separate transaction).
    assert!(
        verify_product_sku_exists("VALID", &store),
        "previously imported product should survive"
    );
}

#[test]
fn import_snapshot_null_barcode_stored_as_null() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-nobc".into(),
            sku: "NO-BARCODE".into(),
            name: "No Barcode".into(),
            price_minor: 100,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };
    import_snapshot(&store, &snapshot).unwrap();

    let exists = verify_product_sku_exists("NO-BARCODE", &store);
    assert!(exists, "product with null barcode should be created");
}

#[test]
fn import_snapshot_preserves_store_scoping() {
    // Phase B: the snapshot import must land store-tagged rows scoped.
    // A product tagged with store-a stays visible only to store-a (plus
    // the global catalog) — never store-b's — exercising the ?13
    // store_id write-through in the products upsert.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES \
             ('store-a', 'Store A'), ('store-b', 'Store B')",
    )
    .unwrap();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![
            transport::SnapshotProduct {
                id: "p-a".into(),
                sku: "SKU-A".into(),
                name: "Prod A".into(),
                price_minor: 100,
                currency: "USD".into(),
                category_id: None,
                barcode: None,
                created_at: None,
                updated_at: None,
                price_updated_at: None,
                track_serial: false,
                store_id: Some("store-a".into()),
                ..transport::SnapshotProduct::default()
            },
            transport::SnapshotProduct {
                id: "p-b".into(),
                sku: "SKU-B".into(),
                name: "Prod B".into(),
                price_minor: 200,
                currency: "USD".into(),
                category_id: None,
                barcode: None,
                created_at: None,
                updated_at: None,
                price_updated_at: None,
                track_serial: false,
                store_id: Some("store-b".into()),
                ..transport::SnapshotProduct::default()
            },
            transport::SnapshotProduct {
                id: "p-g".into(),
                sku: "SKU-G".into(),
                name: "Prod Global".into(),
                price_minor: 300,
                currency: "USD".into(),
                category_id: None,
                barcode: None,
                created_at: None,
                updated_at: None,
                price_updated_at: None,
                track_serial: false,
                store_id: None,
                ..transport::SnapshotProduct::default()
            },
        ],
        tax_rates: vec![],
        users: vec![],
    };
    import_snapshot(&store, &snapshot).unwrap();

    let a = store.list_products_for_store("store-a").unwrap();
    let mut a_ids: Vec<&str> = a.iter().map(|p| p.product.sku.as_str()).collect();
    a_ids.sort_unstable();
    assert_eq!(
        a_ids,
        vec!["SKU-A", "SKU-G"],
        "store-a must see its own imported row plus the global row"
    );

    let b = store.list_products_for_store("store-b").unwrap();
    let mut b_ids: Vec<&str> = b.iter().map(|p| p.product.sku.as_str()).collect();
    b_ids.sort_unstable();
    assert_eq!(
        b_ids,
        vec!["SKU-B", "SKU-G"],
        "store-b must see its own imported row plus the global row"
    );
}

#[test]
fn import_snapshot_unknown_store_id_fails_closed_and_rolls_back() {
    // Phase B: a snapshot row tagged with a store the local DB does not
    // know must fail the FK and roll back the WHOLE import (no partial
    // products) — the same fail-closed contract as the kasirmu-core path.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![
            transport::SnapshotProduct {
                id: "p-ok".into(),
                sku: "SKU-OK".into(),
                name: "Valid".into(),
                price_minor: 100,
                currency: "USD".into(),
                category_id: None,
                barcode: None,
                created_at: None,
                updated_at: None,
                price_updated_at: None,
                track_serial: false,
                store_id: Some("store-a".into()),
                ..transport::SnapshotProduct::default()
            },
            transport::SnapshotProduct {
                id: "p-ghost".into(),
                sku: "SKU-GHOST".into(),
                name: "Ghost".into(),
                price_minor: 200,
                currency: "USD".into(),
                category_id: None,
                barcode: None,
                created_at: None,
                updated_at: None,
                price_updated_at: None,
                track_serial: false,
                store_id: Some("ghost-store".into()),
                ..transport::SnapshotProduct::default()
            },
        ],
        tax_rates: vec![],
        users: vec![],
    };
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "snapshot row for an unknown store must fail the FK"
    );

    // No partial import — the whole transaction rolled back.
    let count: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        count, 0,
        "failed import must leave no products behind (transaction rolled back)"
    );
}

// ── Scoped tax rates over the sync channel ───────────────────────
//
// The four columns added by 20260921_tax_rate_scoping.sql must travel with the
// rate. A scoped row that arrives WITHOUT its scope lands as NULL, and NULL
// scope IS the tenant-global answer — one location's rate would then price
// every location that pulled it. Absence is not neutral in this table.

fn seed_scope(conn: &rusqlite::Connection, entity: &str, location: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name) VALUES (?1, 'default', ?1)",
        rusqlite::params![entity],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO locations (id, name) VALUES (?1, ?1)",
        rusqlite::params![location],
    )
    .unwrap();
}

/// Read back the scope + window of one stored rate.
fn stored_scope(
    store: &Store<'_>,
    id: &str,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    store
        .conn()
        .query_row(
            "SELECT legal_entity_id, location_id, effective_from, effective_to \
             FROM tax_rates WHERE id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
}

fn scoped_rate(id: &str, bps: i64) -> transport::SnapshotTaxRate {
    transport::SnapshotTaxRate {
        location_id: Some("loc-a".into()),
        effective_from: Some("2026-01-01".into()),
        effective_to: Some("2027-01-01".into()),
        ..tax_rate(id, "Scoped", bps)
    }
}

#[test]
fn import_snapshot_lands_a_scoped_tax_rate_as_scoped() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    seed_scope(&conn, "ent-a", "loc-a");
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![scoped_rate("r-scoped", 1100)],
        users: vec![],
    };
    assert_eq!(import_snapshot(&store, &snapshot).unwrap(), 1);
    assert_eq!(
        stored_scope(&store, "r-scoped"),
        (
            None,
            Some("loc-a".into()),
            Some("2026-01-01".into()),
            Some("2027-01-01".into())
        ),
        "scope and window must survive the wire verbatim"
    );
}

#[test]
fn import_snapshot_lands_an_unscoped_tax_rate_as_tenant_global() {
    // The back-compat direction, pinned: a payload with NO scope keys — which
    // is every payload a pre-20260921 server sends — lands as the tenant-global
    // legacy row, exactly as it did before the columns existed.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![tax_rate("r-legacy", "Legacy", 1000)],
        users: vec![],
    };
    import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(
        stored_scope(&store, "r-legacy"),
        (None, None, None, None),
        "no scope keys means tenant-global"
    );
}

#[test]
fn import_snapshot_refuses_a_scoped_rate_whose_target_is_absent_locally() {
    // The deliberate DEVIATION from the products convention above: an
    // unresolvable scope does NOT roll back the import. The two alternatives
    // were "fail every pull for this tenant" and "flatten the scope", and
    // flattening is the money bug this whole path exists to close. Refusing one
    // row degrades to "no scoped rate here", which is what the branch had.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    seed_scope(&conn, "ent-a", "loc-a");
    let mut ghost = scoped_rate("r-ghost", 1500);
    ghost.location_id = Some("loc-ghost".into());
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![
            ghost,
            tax_rate("r-global", "Global", 1000),
            scoped_rate("r-scoped", 1100),
        ],
        users: vec![],
    };
    let written = import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(
        written, 2,
        "the unresolvable row is skipped, its two siblings still import"
    );
    let ghost_present: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 'r-ghost'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ghost_present, 0, "a refused row is not written at all");
    // And critically: it was NOT flattened into a tenant-global rate.
    assert_eq!(
        stored_scope(&store, "r-scoped").1,
        Some("loc-a".into()),
        "the sibling scoped row keeps its scope"
    );
}

#[test]
fn import_snapshot_refuses_a_rate_scoped_to_both_columns() {
    // Ambiguous, not narrower. The branch refuses rather than picking whichever
    // column it read first — the same rule TaxRateScope encodes.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    seed_scope(&conn, "ent-a", "loc-a");
    let mut both = scoped_rate("r-both", 1500);
    both.legal_entity_id = Some("ent-a".into());
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![both],
        users: vec![],
    };
    assert_eq!(
        import_snapshot(&store, &snapshot).unwrap(),
        0,
        "an ambiguous scope is never applied"
    );
}

#[test]
fn import_snapshot_lands_a_legal_entity_scoped_rate_and_refuses_a_ghost_entity() {
    // The legal-entity half of the scope rule: a rate scoped to an
    // entity this store has lands AS entity-scoped (never flattened
    // to tenant-global), and a rate scoped to an entity this store
    // does not have is skipped whole, exactly like a ghost location.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    seed_scope(&conn, "ent-a", "loc-a");
    let mut entity_rate = tax_rate("r-entity", "Entity", 1100);
    entity_rate.legal_entity_id = Some("ent-a".into());
    let mut ghost = tax_rate("r-entity-ghost", "Ghost", 1500);
    ghost.legal_entity_id = Some("ent-ghost".into());
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![entity_rate, ghost],
        users: vec![],
    };
    assert_eq!(
        import_snapshot(&store, &snapshot).unwrap(),
        1,
        "the resolvable entity rate lands, the ghost entity rate skips"
    );
    assert_eq!(
        stored_scope(&store, "r-entity"),
        (Some("ent-a".into()), None, None, None),
        "entity scope survives the wire, not flattened to tenant-global"
    );
    let ghost_present: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 'r-entity-ghost'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ghost_present, 0, "a ghost-entity row is not written at all");
}

#[test]
fn import_snapshot_clears_a_stale_scope_when_the_server_row_is_unscoped() {
    // The ON CONFLICT clause assigns the four columns UNCONDITIONALLY, not via
    // COALESCE. The server is the authoritative copy in a pull, so a scope
    // removed at the hub must clear at the branch — COALESCE would keep a dead
    // scope alive forever.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    seed_scope(&conn, "ent-a", "loc-a");
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active, location_id) \
         VALUES ('r-x', 'Was scoped', 1100, 0, 0, 1, 'loc-a')",
        [],
    )
    .unwrap();
    assert_eq!(stored_scope(&store, "r-x").1, Some("loc-a".into()));

    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![tax_rate("r-x", "Now global", 1100)],
        users: vec![],
    };
    import_snapshot(&store, &snapshot).unwrap();
    assert_eq!(
        stored_scope(&store, "r-x"),
        (None, None, None, None),
        "the hub cleared the scope, so the branch must too"
    );
}

// ── apply_push_outcomes: the third applier ───────────────────
//
// C45: `lib.rs` routed EVERY `Rejected` outcome to `mark_failed`, with no
// duplicate-id predicate — unlike `sync_client::apply_sync_outcomes` and
// `daemon::apply_push_results`, which both classify it. These tests pin the
// third applier to the same rule so the divergence cannot come back.

/// A `Rejected` whose reason carries the duplicate-id prefix marks the row
/// SYNCED, not failed.
///
/// This is the crash-then-repush case: the server already holds the item, so
/// the mutation landed and only the local mark was lost. Marking it `failed`
/// is silently terminal — push-side failed rows are never requeued — so the
/// item would be stranded locally while durably present on the server.
///
/// Pre-fix this test FAILS: the bare `Rejected` arm called `mark_failed`, so
/// the row read `failed` with the duplicate-id text as its error.
#[test]
fn apply_push_outcomes_duplicate_id_replay_marks_synced() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = store
        .enqueue_offline("sale.create", "{\"total\":100}")
        .unwrap();

    let results = vec![transport::PushOutcome::Rejected {
        reason: format!(
            "{}{}",
            kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
            item.id
        ),
    }];
    apply_push_outcomes(&queue, &store, std::slice::from_ref(&item), &results).unwrap();

    let stored = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|i| i.id == item.id)
        .unwrap();
    assert_eq!(
        stored.status,
        kasirmu_core::offline::OfflineQueueStatus::Synced,
        "a duplicate-id replay is a successful earlier push, not a rejection"
    );
    assert!(
        stored.synced_at.is_some(),
        "the replay must be recorded as synced, with a timestamp"
    );
}

/// A genuine rejection still dead-letters the row. The duplicate-id carve-out
/// must not swallow real failures.
#[test]
fn apply_push_outcomes_genuine_rejection_marks_failed() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = store
        .enqueue_offline("sale.create", "{\"total\":100}")
        .unwrap();

    let results = vec![transport::PushOutcome::Rejected {
        reason: "invalid id: not-a-uuid".into(),
    }];
    apply_push_outcomes(&queue, &store, std::slice::from_ref(&item), &results).unwrap();

    let stored = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|i| i.id == item.id)
        .unwrap();
    assert_eq!(
        stored.status,
        kasirmu_core::offline::OfflineQueueStatus::Failed,
        "a real rejection must stay terminal"
    );
    assert_eq!(stored.last_error.as_deref(), Some("invalid id: not-a-uuid"));
}

/// The prefix must be matched as a prefix of the reason, not as a substring
/// anywhere in it — otherwise an error message that merely MENTIONS a
/// duplicate id would be misread as a replay.
#[test]
fn apply_push_outcomes_duplicate_prefix_is_anchored() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = store
        .enqueue_offline("sale.create", "{\"total\":100}")
        .unwrap();

    let results = vec![transport::PushOutcome::Rejected {
        reason: "validation failed: duplicate id: suffix".into(),
    }];
    apply_push_outcomes(&queue, &store, std::slice::from_ref(&item), &results).unwrap();

    let stored = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|i| i.id == item.id)
        .unwrap();
    assert_eq!(
        stored.status,
        kasirmu_core::offline::OfflineQueueStatus::Failed,
        "the prefix is anchored: a reason that only mentions a duplicate id is still a rejection"
    );
}

/// `Accepted` is unchanged: the row is marked synced.
#[test]
fn apply_push_outcomes_accepted_marks_synced() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = store
        .enqueue_offline("sale.create", "{\"total\":100}")
        .unwrap();

    let results = vec![transport::PushOutcome::Accepted];
    apply_push_outcomes(&queue, &store, std::slice::from_ref(&item), &results).unwrap();

    let stored = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|i| i.id == item.id)
        .unwrap();
    assert_eq!(
        stored.status,
        kasirmu_core::offline::OfflineQueueStatus::Synced
    );
}

/// The reverse stale order: a genuine rejection applied first, then
/// the acceptance from the cycle whose push actually landed. The
/// server holds the item, so the row must converge to synced —
/// leaving it `failed` strands a landed mutation behind a terminal
/// marker purely because of apply order.
#[test]
fn apply_push_outcomes_acceptance_after_rejection_converges_to_synced() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = store
        .enqueue_offline("sale.create", "{\"total\":100}")
        .unwrap();
    queue
        .mark_failed(&store, &item.id, "pg insert failed: deadlock detected")
        .unwrap();

    let results = vec![transport::PushOutcome::Accepted];
    apply_push_outcomes(&queue, &store, std::slice::from_ref(&item), &results).unwrap();

    let stored = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|i| i.id == item.id)
        .unwrap();
    assert_eq!(
        stored.status,
        kasirmu_core::offline::OfflineQueueStatus::Synced,
        "an acceptance landing after a rejection must converge to synced"
    );
    assert!(stored.synced_at.is_some());
}

/// `Conflict` is unchanged: it still goes through the shared ADR #21 resolver
/// (`apply_push_conflict`), which marks the row resolved with an auditable tag
/// rather than dead-lettering it.
#[test]
fn apply_push_outcomes_conflict_uses_shared_resolver() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = store
        .enqueue_offline("sale.create", "{\"total\":100}")
        .unwrap();
    // The server's copy of the same action, with a newer timestamp so the
    // resolver has a defined winner — relative and within the 24h future
    // clock-skew tolerance, or the push-conflict gate quarantines it
    // instead of resolving (a fixed far-future stamp did exactly that).
    let mut server_item = item.clone();
    server_item.id = "server-copy".into();
    server_item.created_at = (chrono::Utc::now() + chrono::Duration::hours(1))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();

    let results = vec![transport::PushOutcome::Conflict(server_item)];
    apply_push_outcomes(&queue, &store, std::slice::from_ref(&item), &results).unwrap();

    let stored = store
        .list_all_offline()
        .unwrap()
        .into_iter()
        .find(|i| i.id == item.id)
        .unwrap();
    assert_eq!(
        stored.status,
        kasirmu_core::offline::OfflineQueueStatus::Synced,
        "a conflict is resolved, not dead-lettered"
    );
    assert!(
        stored
            .last_error
            .as_deref()
            .is_some_and(|e| e.starts_with("resolved: conflict")),
        "the resolution must leave an auditable marker, got {:?}",
        stored.last_error
    );
}

/// A truncated server response (fewer outcomes than items sent) must:
/// 1. Apply the outcomes it has — item A gets the server's Accepted verdict.
/// 2. Leave the trailing items PENDING — item B has no outcome and must NOT
///    inherit A's verdict.
/// 3. Return `Err` so the caller knows the batch was not fully acknowledged,
///    rather than letting the cycle appear successful with a silent tail.
#[test]
fn apply_push_outcomes_truncated_results_leave_trailing_items_pending() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let a = store.enqueue_offline("sale.create", "{\"n\":1}").unwrap();
    let b = store.enqueue_offline("sale.create", "{\"n\":2}").unwrap();

    let results = vec![transport::PushOutcome::Accepted];
    // The truncated response is an error — the cycle must not appear successful.
    let err = apply_push_outcomes(&queue, &store, &[a.clone(), b.clone()], &results)
        .expect_err("a truncated response must be reported as an error");
    let msg = err.to_string();
    assert!(
        msg.contains("1 item(s) left unacknowledged"),
        "error message must name how many items were unacknowledged, got: {msg}"
    );

    let all = store.list_all_offline().unwrap();
    // OfflineQueueStatus is Copy, so the closure returns it by value.
    let got = |id: &str| all.iter().find(|i| i.id == id).unwrap().status;
    assert_eq!(
        got(&a.id),
        kasirmu_core::offline::OfflineQueueStatus::Synced,
        "items that DID get a server outcome must still be applied"
    );
    assert_eq!(
        got(&b.id),
        kasirmu_core::offline::OfflineQueueStatus::Pending,
        "an item with no outcome must stay pending, never inherit a neighbour's"
    );
}

/// Failure injection, twin parity: one item whose outcome write fails
/// must not abort the batch. The daemon (`apply_push_results`) and PG
/// (`pg_daemon::apply_push_outcomes`) appliers continue past a failed
/// per-item write and return the first error; this applier used `?`, so
/// a poison row mid-batch left every Accepted sibling before it
/// unmarked (their ids were still only in `synced_ids`) and every
/// outcome after it unprocessed. On replay the same poison row blocks
/// the same batch again, so the accepted items re-push forever and
/// the tail never resolves. The failed row stays pending, siblings
/// resolve, and the error still surfaces.
#[test]
fn apply_push_outcomes_unwritable_row_does_not_abort_batch() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let before = store.enqueue_offline("sale.create", "{\"n\":1}").unwrap();
    let poison = store.enqueue_offline("sale.create", "{\"n\":2}").unwrap();
    let after = store.enqueue_offline("sale.create", "{\"n\":3}").unwrap();

    // Fail ONLY the poison row's outcome write.
    conn.execute_batch(&format!(
        "CREATE TRIGGER lib_push_outcome_block_poison \
             BEFORE UPDATE ON offline_queue WHEN NEW.id = '{}' \
             BEGIN SELECT RAISE(ABORT, 'push outcome write blocked'); END;",
        poison.id
    ))
    .unwrap();

    let results = vec![
        transport::PushOutcome::Accepted,
        transport::PushOutcome::Rejected {
            reason: "server refused".into(),
        },
        transport::PushOutcome::Accepted,
    ];
    let err = apply_push_outcomes(
        &queue,
        &store,
        &[before.clone(), poison.clone(), after.clone()],
        &results,
    )
    .expect_err("the unwritable row must surface, not report a clean batch");
    assert!(
        err.to_string().contains("push outcome write blocked"),
        "the surfaced error carries the write failure, got: {err}"
    );

    let all = store.list_all_offline().unwrap();
    let got = |id: &str| all.iter().find(|i| i.id == id).unwrap().status;
    assert_eq!(
        got(&before.id),
        kasirmu_core::offline::OfflineQueueStatus::Synced,
        "an Accepted sibling before the poison row must still be marked synced"
    );
    assert_eq!(
        got(&poison.id),
        kasirmu_core::offline::OfflineQueueStatus::Pending,
        "the unwritable row stays pending for retry"
    );
    assert_eq!(
        got(&after.id),
        kasirmu_core::offline::OfflineQueueStatus::Synced,
        "outcomes after the poison row must still be processed"
    );
}

/// TAX-CEIL-01 follow-up: the platform APPLY path re-validates the authoring
/// ceiling. A snapshot rate above `MAX_TAX_RATE_BPS` is skipped, the valid
/// sibling still imports.
#[test]
fn import_snapshot_refuses_a_tax_rate_above_the_authoring_ceiling() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![
            tax_rate(
                "r-over",
                "Too High",
                kasirmu_core::db::tax::MAX_TAX_RATE_BPS + 1,
            ),
            tax_rate("r-ok", "VAT", 1100),
        ],
        users: vec![],
    };
    import_snapshot(&store, &snapshot).expect("the valid row must still import");
    let over: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 'r-over'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(over, 0, "the over-ceiling rate must be skipped");
    let ok: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 'r-ok'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ok, 1);
}

// ── Forward progress: a non-advancing cursor must not spin the pull ────

/// A server that hands back the cursor it was given would be re-fetched on
/// every iteration; the engine must stop after the page instead of looping
/// for ever. Without the guard this test times out (the mock never changes its
/// cursor), which is exactly the failure a shop till would show: a sync cycle
/// that never returns.
#[tokio::test]
async fn engine_stops_pulling_when_the_server_repeats_the_cursor() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let server_url = crate::test_helpers::spawn_stuck_cursor_server().await;
    let db = migrations::fresh_db();
    {
        db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let store = Store::new(&db);
    let engine = SyncEngine::new(SyncConfig {
        server_url,
        api_key: None,
    });

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        engine.run_sync_cycle(&store),
    )
    .await
    .expect("the engine must stop on a non-advancing cursor instead of looping for ever");

    assert!(
        matches!(result, Err(SyncError::Transport(_))),
        "page applied, but the stall must surface, not report clean: {result:?}"
    );
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        51,
        "the page applied exactly once — the ledger absorbed any repeat"
    );
}

/// The longer form of the stall above: cursors cycle A -> B -> A,
/// never repeating the one just sent, so an immediate-repeat guard
/// alone paginates for ever inside one cycle. Revisiting any
/// cursor already seen this cycle must stop the pull and surface.
#[tokio::test]
async fn engine_stops_pulling_when_the_server_cycles_the_cursor() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let server_url = crate::test_helpers::spawn_cycling_cursor_server().await;
    let db = migrations::fresh_db();
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&db);
    let engine = SyncEngine::new(SyncConfig {
        server_url,
        api_key: None,
    });

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        engine.run_sync_cycle(&store),
    )
    .await
    .expect("the engine must stop on a cycling cursor instead of looping for ever");

    assert!(
        matches!(result, Err(SyncError::Transport(_))),
        "pages applied, but the cycle must surface, not report clean: {result:?}"
    );
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        51,
        "the replayed page item applied exactly once"
    );
}

/// The regressing-but-unseen form of the stall: page 2 hands back
/// a cursor BEHIND the one it was fetched from, but one this cycle
/// never stood on, so the revisit guard alone does not fire. A
/// server minting a fresh earlier cursor per page would paginate
/// for ever inside one cycle (and persist a regressing anchor each
/// page); the position check the HTTP daemon uses across ticks
/// (`cursor_stalled`) must stop this lane on the regressing page
/// itself, before a third page is requested.
#[tokio::test]
async fn engine_stops_pulling_when_the_server_regresses_to_an_unseen_cursor() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let (server_url, pulls) = crate::test_helpers::spawn_regressing_cursor_server().await;
    let db = migrations::fresh_db();
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&db);
    let engine = SyncEngine::new(SyncConfig {
        server_url,
        api_key: None,
    });

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        engine.run_sync_cycle(&store),
    )
    .await
    .expect("the engine must stop on a regressing cursor instead of looping for ever");

    assert!(
        matches!(result, Err(SyncError::Transport(_))),
        "pages applied, but the regression must surface, not report clean: {result:?}"
    );
    assert_eq!(
        pulls.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "the regressing cursor stops the pull after page 2"
    );
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        65,
        "the two fetched pages applied; the third never did"
    );
}

#[test]
fn cursor_stalled_is_true_for_a_repeated_or_regressing_non_null_cursor() {
    assert!(
        crate::cursor_stalled(Some("c1"), Some("c1")),
        "the same cursor is a stall"
    );
    assert!(
        !crate::cursor_stalled(Some("c1"), Some("c2")),
        "a new cursor is progress"
    );
    assert!(
        !crate::cursor_stalled(None, None),
        "no cursor at all ends the stream; that is the caller's break, not a stall"
    );
    assert!(
        !crate::cursor_stalled(Some("c1"), None),
        "the server ending the stream is not a stall"
    );
    // The A -> B -> A cycle across ticks: the third page hands
    // back a position behind the cursor it was fetched from.
    assert!(
        crate::cursor_stalled(
            Some("2026-01-03T00:00:00.000Z|remote-2"),
            Some("2026-01-02T00:00:00.000Z|remote-1")
        ),
        "a cursor behind the one sent is a stall, though it is not a repeat"
    );
    assert!(
        crate::cursor_stalled(
            Some("2026-01-03T00:00:00.000Z|remote-2"),
            Some("2026-01-03T00:00:00.000Z|remote-1")
        ),
        "the same instant with an earlier id is behind"
    );
    assert!(
        !crate::cursor_stalled(
            Some("2026-01-03T00:00:00.000Z|remote-2"),
            Some("2026-01-03T00:00:00.000Z|remote-3")
        ),
        "the same instant with a later id advances"
    );
    assert!(
        crate::cursor_stalled(
            Some("2026-01-03T00:00:00.000Z|remote-2"),
            Some("2026-01-03T13:00:00.000+14:00|remote-9")
        ),
        "an offset spelling of an earlier instant cannot sort past a later Z stamp"
    );
    assert!(
        !crate::cursor_stalled(Some("2026-01-03T00:00:00.000Z|remote-2"), Some("opaque")),
        "an unparseable next cursor is opaque: only an exact repeat stalls"
    );
}

#[test]
fn cursor_revisited_records_each_cursor_and_flags_only_repeats() {
    let mut seen: std::collections::HashSet<String> = ["seed".to_string()].into_iter().collect();
    assert!(
        crate::cursor_revisited(&mut seen, Some("seed")),
        "handing back the resume cursor is a revisit"
    );
    assert!(
        !crate::cursor_revisited(&mut seen, Some("a")),
        "a fresh cursor is progress"
    );
    assert!(
        !crate::cursor_revisited(&mut seen, Some("b")),
        "another fresh cursor is progress"
    );
    assert!(
        crate::cursor_revisited(&mut seen, Some("a")),
        "A -> B -> A revisits, though no step repeated the cursor just sent"
    );
    assert!(
        !crate::cursor_revisited(&mut seen, None),
        "ending the stream is not a revisit"
    );
}

// ── Batching: a large backlog must not become one request per item ──────

/// The transport's per-item stamp margin is charged PER ITEM inside the
/// chunker. The old accounting subtracted `margin * backlog_len` from the
/// budget before batching, so at ~`MAX_BATCH_BYTES / STAMP_GROWTH_BYTES` (≈504)
/// queued items the budget hit zero and EVERY item became its own POST — the
/// drain collapsing exactly when a reconnect makes the queue largest.
#[tokio::test]
async fn engine_batches_a_large_backlog_instead_of_one_request_per_item() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let (server_url, requests) = crate::test_helpers::spawn_counting_push_server().await;
    let db = migrations::fresh_db();
    let store = Store::new(&db);
    for i in 0..600 {
        store
            .enqueue_offline(
                "settings.update",
                &format!(r#"{{"key":"k{i}","value":"{i}"}}"#),
            )
            .unwrap();
    }
    // STAMPED — the margin only exists for a stamping transport, which is the
    // shape this test is about (both shipped push paths stamp). Without this
    // the old accounting would be invisible and the assertion vacuous.
    let engine = SyncEngine::new(SyncConfig {
        server_url,
        api_key: None,
    })
    .with_vector_stamping("terminal-round-48", 1);
    engine
        .run_sync_cycle(&store)
        .await
        .expect("the cycle must drain the backlog");

    let sent = requests.load(std::sync::atomic::Ordering::SeqCst);
    assert!(sent > 0, "the backlog must have been pushed");
    assert!(
        sent <= 60,
        "600 queued items must batch, not send one request per item (sent {sent})"
    );
    assert_eq!(
        store.pending_offline_count().unwrap(),
        0,
        "the whole backlog synced"
    );
}

/// The chunker's own contract with a margin: every item is charged
/// `estimate_item_bytes + margin`, so a budget that fits K items yields
/// ceil(n/K) batches even when is the backlog is far larger than the budget.
#[test]
fn build_batches_charges_the_margin_per_item_not_per_backlog() {
    let items: Vec<kasirmu_core::offline::OfflineQueueItem> = (0..2000)
        .map(|i| {
            kasirmu_core::offline::OfflineQueueItem::new(
                "settings.update",
                format!(r#"{{"key":"k{i}","value":"{i}"}}"#),
            )
        })
        .collect();
    let margin = transport_margin_per_item(true);
    let batches = build_batches_with_margin(&items, push_batch_budget(), margin);
    let total: usize = batches.iter().map(|b| b.len()).sum();
    assert_eq!(total, items.len(), "no item is dropped or duplicated");
    assert!(
        batches.len() < 200,
        "2000 items must not become 2000 single-item batches (got {})",
        batches.len()
    );
}

/// SNAPSHOT-IMPORT-DROPS-PRODUCT-COLUMNS-01: the wire DTO carries
/// `brand`, `rack_location`, `notes`, `unit` and `is_active`
/// (`platform/sync/src/transport.rs:100-131`), and the core mirror
/// (`crates/kasirmu-core/src/sync_pull.rs`, `upsert_products`) writes all five.
/// This applier's product upsert named only nine columns, so a snapshot that
/// RETIRED a product (`is_active: false`) left the branch row active — a
/// retired product stayed sellable at the till — and the four catalog columns
/// never moved.
#[test]
fn import_snapshot_carries_the_retirement_and_catalog_columns() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![transport::SnapshotProduct {
            id: "p-retire".into(),
            sku: "RETIRED-001".into(),
            name: "Old Beans".into(),
            price_minor: 15000,
            currency: "IDR".into(),
            brand: Some("Acme".into()),
            rack_location: Some("A-12".into()),
            notes: Some("discontinued".into()),
            unit: Some("pcs".into()),
            is_active: false,
            ..transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };
    import_snapshot(&store, &snapshot).unwrap();

    let row: (String, Option<String>, Option<String>, Option<String>, i64) = store
        .conn()
        .query_row(
            "SELECT COALESCE(brand, ''), rack_location, notes, unit, is_active
             FROM products WHERE sku = 'RETIRED-001'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(row.0, "Acme", "brand must travel");
    assert_eq!(row.1.as_deref(), Some("A-12"), "rack_location must travel");
    assert_eq!(row.2.as_deref(), Some("discontinued"), "notes must travel");
    assert_eq!(row.3.as_deref(), Some("pcs"), "unit must travel");
    assert_eq!(row.4, 0, "the retirement must travel: is_active = false");
}

/// SNAPSHOT-IMPORT-ROUNDING-MODE-POISONS-PULL-01: `tax_rates.rounding_mode`
/// carries `CHECK (rounding_mode IN ('', 'half_up', 'truncate'))`
/// (20260929_tax_rate_rounding_mode.sql:29), and the core mirror skips a row
/// outside that alphabet so the rest of the snapshot still imports
/// (`kasirmu-core/src/sync_pull.rs::upsert_tax_rates`, "E1: a directive outside
/// the statutory alphabet would fail the schema CHECK mid-pull"). This applier
/// wrote the value straight through, so ONE such row rolled back the whole
/// import: the branch kept a stale catalog and the daemon retried forever.
#[test]
fn import_snapshot_skips_a_tax_rate_outside_the_rounding_alphabet() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![],
        tax_rates: vec![
            transport::SnapshotTaxRate {
                id: "t-future".into(),
                name: "From A Newer Server".into(),
                rate_bps: 1100,
                is_default: false,
                is_inclusive: false,
                created_at: None,
                updated_at: None,
                legal_entity_id: None,
                location_id: None,
                effective_from: None,
                effective_to: None,
                rounding_mode: "half_even".into(),
            },
            transport::SnapshotTaxRate {
                id: "t-ok".into(),
                name: "VAT".into(),
                rate_bps: 1100,
                is_default: false,
                is_inclusive: false,
                created_at: None,
                updated_at: None,
                legal_entity_id: None,
                location_id: None,
                effective_from: None,
                effective_to: None,
                rounding_mode: "half_up".into(),
            },
        ],
        users: vec![],
    };
    let imported = import_snapshot(&store, &snapshot)
        .expect("one unusable directive must not poison the whole snapshot");
    assert_eq!(imported, 1, "the usable rate lands, the other is skipped");

    let landed: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 't-ok'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(landed, 1);
    let refused: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM tax_rates WHERE id = 't-future'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        refused, 0,
        "the unknown directive is refused, never flattened"
    );
}

// ── Snapshot import audit (2026-12-25, slice 2) ──────────────────
//
// Producer evidence: both snapshot producers (cloud-server
// sqlite/pg_snapshot_* and pg_transport::fetch_snapshot) select one
// tenant's rows (`WHERE tenant_id = ?`) with NO tenant_id, stock, or
// pin_hash field on the wire, and the server tables carry
// UNIQUE(tenant_id, sku) / UNIQUE(tenant_id, username) / PK(id). So a
// duplicate identity inside one snapshot cannot come from an honest
// single-tenant producer — it is tenant mixing or corruption, and
// last-wins would silently pick one tenant's price/role. Currency is
// a free TEXT column server-side, so garbage can travel; every queue
// arm parses it through foundation::Currency and stores the canonical
// code, and this bulk path must not be the one door that stores the
// payload bytes verbatim.

fn audit_snapshot(
    products: Vec<transport::SnapshotProduct>,
    tax_rates: Vec<transport::SnapshotTaxRate>,
    users: Vec<transport::SnapshotUser>,
) -> transport::SyncSnapshotResponse {
    transport::SyncSnapshotResponse {
        version: 1,
        products,
        tax_rates,
        users,
    }
}

fn table_count(store: &Store<'_>, table: &str) -> i64 {
    store
        .conn()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn import_snapshot_rejects_invalid_currency_and_rolls_back_whole_snapshot() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "cashier");
    let store = Store::new(&conn);
    let mut bad = product("BAD-CUR", "Bad Currency", 100);
    bad.currency = "RP".into();
    let snapshot = audit_snapshot(
        vec![product("GOOD-1", "Good", 100), bad],
        vec![],
        vec![user("alice", "Alice", "cashier")],
    );
    let result = import_snapshot(&store, &snapshot);
    assert!(
        result.is_err(),
        "a non-ISO-4217 currency must refuse the snapshot, got {result:?}"
    );
    assert_eq!(
        table_count(&store, "products"),
        0,
        "one bad row mid-snapshot: all-or-nothing, never silently partial"
    );
    assert_eq!(table_count(&store, "users"), 0);
}

#[test]
fn import_snapshot_canonicalizes_currency_spelling() {
    // The queue arms store the PARSED code (parse_pull_currency trims and
    // uppercases), so a spelling variant must land canonical here too —
    // exact-match SQL reads would otherwise miss the row's own currency.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut p = product("IDR-1", "Rupiah Item", 15_000);
    p.currency = " idr ".into();
    import_snapshot(&store, &audit_snapshot(vec![p], vec![], vec![])).unwrap();
    let stored: String = store
        .conn()
        .query_row(
            "SELECT currency FROM products WHERE sku = 'IDR-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, "IDR");
}

#[test]
fn import_snapshot_rejects_blank_product_and_user_ids() {
    // Tax-rate id blankness was already refused; product/user ids were
    // not, so a blank id landed as the row's primary key.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut p = product("NO-ID", "No Id", 100);
    p.id = "  ".into();
    assert!(
        import_snapshot(&store, &audit_snapshot(vec![p], vec![], vec![])).is_err(),
        "blank product id must refuse"
    );
    assert_eq!(table_count(&store, "products"), 0);

    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "cashier");
    let store = Store::new(&conn);
    let mut u = user("bob", "Bob", "cashier");
    u.id = String::default();
    assert!(
        import_snapshot(&store, &audit_snapshot(vec![], vec![], vec![u])).is_err(),
        "blank user id must refuse"
    );
    assert_eq!(table_count(&store, "users"), 0);
}

#[test]
fn import_snapshot_rejects_oversize_sku_and_name() {
    // The local door and the queue arm (via create_product_if_absent)
    // refuse sku > 50 chars and name > 255 chars; the bulk path must
    // not smuggle in rows no other door would accept.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let long_sku = "S".repeat(51);
    assert!(
        import_snapshot(
            &store,
            &audit_snapshot(vec![product(&long_sku, "Ok", 100)], vec![], vec![])
        )
        .is_err(),
        "51-char sku must refuse"
    );
    let long_name = "N".repeat(256);
    assert!(
        import_snapshot(
            &store,
            &audit_snapshot(vec![product("OK-SKU", &long_name, 100)], vec![], vec![])
        )
        .is_err(),
        "256-char name must refuse"
    );
    assert_eq!(table_count(&store, "products"), 0);
}

#[test]
fn import_snapshot_rejects_padded_identities() {
    // A whitespace-padded identity names no stored row: the upsert
    // lands it verbatim as a distinct product/user/rate no reader
    // exact-matches, while the real row never arrives and the
    // import counts it as written. The queue arms refuse padded
    // identities for exactly this reason; the bulk path must too,
    // before the transaction opens.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    assert!(
        import_snapshot(
            &store,
            &audit_snapshot(vec![product(" TEA ", "Tea", 100)], vec![], vec![])
        )
        .is_err(),
        "padded product sku must refuse"
    );
    assert_eq!(table_count(&store, "products"), 0);

    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut p = product("TEA", "Tea", 100);
    p.id = " id-TEA ".into();
    assert!(
        import_snapshot(&store, &audit_snapshot(vec![p], vec![], vec![])).is_err(),
        "padded product id must refuse"
    );
    assert_eq!(table_count(&store, "products"), 0);

    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    assert!(
        import_snapshot(
            &store,
            &audit_snapshot(vec![], vec![tax_rate(" t-1 ", "VAT", 1100)], vec![])
        )
        .is_err(),
        "padded tax-rate id must refuse"
    );
    assert_eq!(table_count(&store, "tax_rates"), 0);

    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "cashier");
    let store = Store::new(&conn);
    assert!(
        import_snapshot(
            &store,
            &audit_snapshot(vec![], vec![], vec![user(" bob ", "Bob", "cashier")])
        )
        .is_err(),
        "padded username must refuse"
    );
    assert_eq!(table_count(&store, "users"), 0);

    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "cashier");
    let store = Store::new(&conn);
    let mut u = user("bob", "Bob", "cashier");
    u.id = " id-bob ".into();
    assert!(
        import_snapshot(&store, &audit_snapshot(vec![], vec![], vec![u])).is_err(),
        "padded user id must refuse"
    );
    assert_eq!(table_count(&store, "users"), 0);
}

#[test]
fn import_snapshot_rejects_noncanonical_reference_identities() {
    // Twin parity with core `apply_snapshot_rejects_noncanonical_reference_identities`,
    // and with the queue arms' `optional_payload_str`: a present-but-blank,
    // padded, or control-bearing reference identity names no stored row.
    // The tax-scope pair is the silent one — the scope-applicability probe
    // exact-matches, so a padded `legal_entity_id`/`location_id` reads as
    // "scope not synced yet" and the rate is SKIPPED while the import
    // reports success, leaving the tenant-global rate to price that
    // location's sales. The product/user references are FK columns: with
    // `foreign_keys` ON they fail the whole transaction as an opaque DB
    // error, and on a connection where the pragma is off (it is
    // per-connection) they land verbatim — a padded `store_id` is neither
    // NULL-global nor the store it almost names, so the product is
    // invisible to every store-scoped reader while counted as imported.
    // Refuse before the transaction opens, like the padded primary
    // identities above; FK is turned OFF here to prove the guard does
    // not depend on the pragma.
    let check = |snapshot: transport::SyncSnapshotResponse, label: &str| {
        let conn = kasirmu_core::migrations::fresh_db();
        conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
        seed_role(&conn, "cashier");
        let store = Store::new(&conn);
        assert!(
            import_snapshot(&store, &snapshot).is_err(),
            "{label} must refuse"
        );
        assert_eq!(table_count(&store, "products"), 0, "{label}");
        assert_eq!(table_count(&store, "tax_rates"), 0, "{label}");
        assert_eq!(table_count(&store, "users"), 0, "{label}");
    };
    // Control-bearing primary identity (merged identity check).
    check(
        audit_snapshot(vec![product("TE\u{7}A", "Tea", 100)], vec![], vec![]),
        "control-bearing sku",
    );
    let mut p = product("TEA", "Tea", 100);
    p.category_id = Some(" cat-1 ".into());
    check(
        audit_snapshot(vec![p], vec![], vec![]),
        "padded category_id",
    );
    let mut p = product("TEA", "Tea", 100);
    p.category_id = Some(String::default());
    check(audit_snapshot(vec![p], vec![], vec![]), "blank category_id");
    let mut p = product("TEA", "Tea", 100);
    p.store_id = Some(" store-1 ".into());
    check(audit_snapshot(vec![p], vec![], vec![]), "padded store_id");
    let mut p = product("TEA", "Tea", 100);
    p.store_id = Some("store\u{7}-1".into());
    check(
        audit_snapshot(vec![p], vec![], vec![]),
        "control-bearing store_id",
    );
    let mut r = tax_rate("t-1", "VAT", 1100);
    r.legal_entity_id = Some(" ent-1 ".into());
    check(
        audit_snapshot(vec![], vec![r], vec![]),
        "padded legal_entity_id",
    );
    let mut r = tax_rate("t-1", "VAT", 1100);
    r.location_id = Some(" loc-1 ".into());
    check(
        audit_snapshot(vec![], vec![r], vec![]),
        "padded location_id",
    );
    let mut r = tax_rate("t-1", "VAT", 1100);
    r.legal_entity_id = Some(String::default());
    check(
        audit_snapshot(vec![], vec![r], vec![]),
        "blank legal_entity_id",
    );
    check(
        audit_snapshot(vec![], vec![], vec![user("bob", "Bob", " cashier ")]),
        "padded role_id",
    );
}

#[test]
fn import_snapshot_rejects_duplicate_rows_within_snapshot() {
    // Duplicate SKU with different prices: last-wins silently picks a
    // price and inflates the imported count past the rows written.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let dup_sku = audit_snapshot(
        vec![
            product("DUP", "First", 100),
            transport::SnapshotProduct {
                id: "id-other".into(),
                ..product("DUP", "Second", 200)
            },
        ],
        vec![],
        vec![],
    );
    assert!(
        import_snapshot(&store, &dup_sku).is_err(),
        "duplicate sku within one snapshot must refuse"
    );
    assert_eq!(table_count(&store, "products"), 0);

    // Duplicate username with different roles: last-wins picks a role.
    let conn = kasirmu_core::migrations::fresh_db();
    seed_role(&conn, "cashier");
    seed_role(&conn, "admin");
    let store = Store::new(&conn);
    let dup_user = audit_snapshot(
        vec![],
        vec![],
        vec![
            user("carol", "Carol", "cashier"),
            transport::SnapshotUser {
                id: "id-carol-2".into(),
                ..user("carol", "Carol", "admin")
            },
        ],
    );
    assert!(
        import_snapshot(&store, &dup_user).is_err(),
        "duplicate username within one snapshot must refuse"
    );
    assert_eq!(table_count(&store, "users"), 0);

    // Duplicate tax-rate id with different rates.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let dup_tax = audit_snapshot(
        vec![],
        vec![
            tax_rate("t-dup", "VAT", 1100),
            tax_rate("t-dup", "VAT", 500),
        ],
        vec![],
    );
    assert!(
        import_snapshot(&store, &dup_tax).is_err(),
        "duplicate tax-rate id within one snapshot must refuse"
    );
    assert_eq!(table_count(&store, "tax_rates"), 0);

    // Duplicate product id under different SKUs (previously an opaque
    // mid-transaction PK abort; now refused before the tx opens).
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let dup_id = audit_snapshot(
        vec![
            product("SKU-1", "One", 100),
            transport::SnapshotProduct {
                id: "id-SKU-1".into(),
                ..product("SKU-2", "Two", 100)
            },
        ],
        vec![],
        vec![],
    );
    assert!(
        import_snapshot(&store, &dup_id).is_err(),
        "duplicate product id within one snapshot must refuse"
    );
    assert_eq!(table_count(&store, "products"), 0);

    // Duplicate non-blank barcode under different SKUs.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut a = product("BC-1", "One", 100);
    a.barcode = Some("8990001".into());
    let mut b = product("BC-2", "Two", 100);
    b.barcode = Some("8990001".into());
    assert!(
        import_snapshot(&store, &audit_snapshot(vec![a, b], vec![], vec![])).is_err(),
        "duplicate barcode within one snapshot must refuse"
    );
    assert_eq!(table_count(&store, "products"), 0);
}

#[test]
fn import_snapshot_blank_barcodes_do_not_occupy_the_unique_slot() {
    // The local door normalises a blank barcode to NULL (MSL-45) so it
    // cannot occupy the UNIQUE barcode slot while reading back absent.
    // A server row carrying '' travels as Some(""), and two such rows
    // used to abort the whole anchor-recovery import on that index.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut a = product("NB-1", "One", 100);
    a.barcode = Some(String::default());
    let mut b = product("NB-2", "Two", 100);
    b.barcode = Some("   ".into());
    let mut c = product("NB-3", "Three", 100);
    c.barcode = Some(" 8990002 ".into());
    let imported = import_snapshot(&store, &audit_snapshot(vec![a, b, c], vec![], vec![])).unwrap();
    assert_eq!(imported, 3);
    let blanks: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM products WHERE barcode IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        blanks, 2,
        "blank barcodes land as NULL, like the local door"
    );
    let padded: String = store
        .conn()
        .query_row("SELECT barcode FROM products WHERE sku = 'NB-3'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(padded, "8990002", "barcode is stored trimmed");
}

#[test]
fn import_snapshot_barcode_swap_between_snapshot_products_lands() {
    // A barcode reassigned between two products server-side is a
    // legitimate baseline: each row's new barcode is the other's old
    // one. Upserting in snapshot order collided with the UNIQUE
    // barcode index on the first row, aborting the whole import --
    // and every retry served the same order, so the catalog, tax
    // rates and users stayed stale forever behind one barcode swap.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut a = product("SWAP-1", "One", 100);
    a.barcode = Some("8991001".into());
    let mut b = product("SWAP-2", "Two", 200);
    b.barcode = Some("8991002".into());
    import_snapshot(&store, &audit_snapshot(vec![a, b], vec![], vec![])).unwrap();

    // Another tenant's row sharing the SKU is not this snapshot's to
    // rewrite: its barcode must survive the release below.
    store
        .conn()
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, barcode)
             VALUES ('id-other-tenant', 'SWAP-1', 'Other', 100, 'USD', 'other-tenant', '8999999')",
            [],
        )
        .unwrap();

    let mut a2 = product("SWAP-1", "One", 100);
    a2.barcode = Some("8991002".into());
    let mut b2 = product("SWAP-2", "Two", 200);
    b2.barcode = Some("8991001".into());
    let imported = import_snapshot(&store, &audit_snapshot(vec![a2, b2], vec![], vec![])).unwrap();
    assert_eq!(imported, 2);
    let barcode_of = |sku: &str| -> String {
        store
            .conn()
            .query_row(
                "SELECT barcode FROM products WHERE tenant_id = 'default' AND sku = ?1",
                [sku],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(barcode_of("SWAP-1"), "8991002");
    assert_eq!(barcode_of("SWAP-2"), "8991001");
    let other_tenant: String = store
        .conn()
        .query_row(
            "SELECT barcode FROM products WHERE tenant_id = 'other-tenant'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(other_tenant, "8999999", "other tenant's barcode untouched");
}

#[test]
fn import_snapshot_skips_a_tax_rate_with_a_malformed_or_inverted_window() {
    // Authoring refuses a malformed date and an empty period
    // (TaxRateWindow::validate); the resolver treats an unparseable
    // window as "does not cover". Importing one over a good local row
    // would silently disable that rate, so the row is skipped and
    // warned about — the tax arm's existing convention (scope,
    // ceiling, rounding) — while the rest of the snapshot lands.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut good = tax_rate("t-vat", "VAT", 1100);
    good.effective_from = Some("2026-01-01".into());
    import_snapshot(&store, &audit_snapshot(vec![], vec![good], vec![])).unwrap();

    let mut malformed = tax_rate("t-vat", "VAT", 1100);
    malformed.effective_from = Some("2026-13-01".into());
    let mut inverted = tax_rate("t-inv", "Inverted", 500);
    inverted.effective_from = Some("2027-01-01".into());
    inverted.effective_to = Some("2026-01-01".into());
    let snapshot = audit_snapshot(
        vec![product("WIN-1", "Window Item", 100)],
        vec![malformed, inverted, tax_rate("t-ok", "OK", 500)],
        vec![],
    );
    let imported = import_snapshot(&store, &snapshot)
        .expect("one bad window must not poison the whole snapshot");
    assert_eq!(imported, 2, "product + usable rate land, bad windows skip");
    let kept: Option<String> = store
        .conn()
        .query_row(
            "SELECT effective_from FROM tax_rates WHERE id = 't-vat'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        kept.as_deref(),
        Some("2026-01-01"),
        "the local copy keeps its window"
    );
    assert_eq!(
        table_count(&store, "tax_rates"),
        2,
        "t-vat (kept) + t-ok; the inverted row never lands"
    );
}

#[test]
fn import_snapshot_skips_tax_rates_with_misshapen_or_empty_windows() {
    // The window guard's remaining arms: a bound that is not even
    // YYYY-MM-DD shaped, an impossible calendar date as the END
    // bound, and an empty window (from == to, exclusive end) are all
    // skipped like the malformed-start case, while a usable sibling
    // still lands.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let mut misshapen = tax_rate("t-shape", "Shape", 500);
    misshapen.effective_from = Some("2026/01/01".into());
    let mut impossible_end = tax_rate("t-end", "End", 500);
    impossible_end.effective_from = Some("2026-01-01".into());
    impossible_end.effective_to = Some("2026-02-30".into());
    let mut empty = tax_rate("t-empty", "Empty", 500);
    empty.effective_from = Some("2026-06-01".into());
    empty.effective_to = Some("2026-06-01".into());
    let snapshot = audit_snapshot(
        vec![],
        vec![
            misshapen,
            impossible_end,
            empty,
            tax_rate("t-ok", "OK", 500),
        ],
        vec![],
    );
    assert_eq!(
        import_snapshot(&store, &snapshot).unwrap(),
        1,
        "only the usable rate lands"
    );
    assert_eq!(
        table_count(&store, "tax_rates"),
        1,
        "misshapen, impossible-end and empty windows never land"
    );
}

#[test]
fn import_snapshot_empty_does_not_delete_existing_rows() {
    // Pin: import is upsert-only. An empty (but valid) snapshot from a
    // tenant with no reference data must not wipe the local catalog —
    // absent is not a delete instruction on this path.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    import_snapshot(
        &store,
        &audit_snapshot(vec![product("KEEP", "Keep", 100)], vec![], vec![]),
    )
    .unwrap();
    let imported = import_snapshot(&store, &audit_snapshot(vec![], vec![], vec![])).unwrap();
    assert_eq!(imported, 0);
    assert!(
        verify_product_sku_exists("KEEP", &store),
        "empty snapshot deletes nothing"
    );
}

#[test]
fn import_snapshot_large_catalog_imports_every_row() {
    // Pin: no artificial row cap — a whole tenant catalog is the
    // legitimate payload on this path.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let products: Vec<_> = (0..2000)
        .map(|i| product(&format!("BULK-{i:04}"), "Bulk", 100))
        .collect();
    let imported = import_snapshot(&store, &audit_snapshot(products, vec![], vec![])).unwrap();
    assert_eq!(imported, 2000);
    assert_eq!(table_count(&store, "products"), 2000);
}

#[test]
fn money_ceiling_import_snapshot_rejects_over_ceiling_price_boundary_accepted() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let over = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![product("HUGE-PRICE", "Huge Price", 1_000_000_000_001)],
        tax_rates: vec![],
        users: vec![],
    };
    let result = import_snapshot(&store, &over);
    assert!(
        result.is_err(),
        "product with over-ceiling price_minor must be rejected"
    );
    assert!(!verify_product_sku_exists("HUGE-PRICE", &store));

    let at_max = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![product("MAX-PRICE", "Max Price", 1_000_000_000_000)],
        tax_rates: vec![],
        users: vec![],
    };
    assert_eq!(import_snapshot(&store, &at_max).unwrap(), 1);
    assert!(verify_product_sku_exists("MAX-PRICE", &store));
}

#[test]
fn import_snapshot_refuses_out_of_bounds_stamps_and_normalizes_offsets() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    for bad in [
        "not-a-stamp",
        "9999-01-01T00:00:00Z",
        "1999-01-01T00:00:00Z",
    ] {
        let mut p = product("STAMP-BAD", "Bad Stamp", 100);
        p.updated_at = Some(bad.into());
        let snapshot = transport::SyncSnapshotResponse {
            version: 1,
            products: vec![p],
            tax_rates: vec![],
            users: vec![],
        };
        assert!(
            import_snapshot(&store, &snapshot).is_err(),
            "updated_at={bad} must refuse"
        );
    }
    let mut p = product("STAMP-OK", "Offset Stamp", 100);
    p.created_at = Some("2026-01-01T07:00:00+07:00".into());
    p.updated_at = Some("2026-01-02T07:00:00+07:00".into());
    let snapshot = transport::SyncSnapshotResponse {
        version: 1,
        products: vec![p],
        tax_rates: vec![],
        users: vec![],
    };
    import_snapshot(&store, &snapshot).unwrap();
    let (created, updated): (String, String) = conn
        .query_row(
            "SELECT created_at, updated_at FROM products WHERE sku = 'STAMP-OK'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(created, "2026-01-01T00:00:00.000Z");
    assert_eq!(updated, "2026-01-02T00:00:00.000Z");
}

/// SYNC-APPLY-IGNORES-ITEM-TENANT-01, engine lane: the PG and HTTP
/// daemons quarantine a pulled row claiming another tenant before the
/// applier can resolve it by bare SKU under the local tenant. The
/// embedder engine applied whatever a page carried, so a tampered or
/// mis-scoped page moved this catalog's stock. The foreign row must
/// dead-letter on the first attempt, its same-tenant sibling must
/// still apply, and the page anchor must advance past both.
#[tokio::test]
async fn engine_refuses_a_pulled_item_from_another_tenant() {
    use crate::transport::{PullResponse, PushOutcome, PushResponse};
    use axum::{
        Json, Router,
        routing::{get, post},
    };
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        let mut foreign = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":10}"#,
        );
        foreign.id = "remote-engine-foreign-1".into();
        foreign.created_at = "2026-01-03T00:00:00.000Z".into();
        foreign.tenant_id = "tenant-b".into();
        let mut own = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":5}"#,
        );
        own.id = "remote-engine-own-1".into();
        own.created_at = "2026-01-03T00:00:01.000Z".into();
        own.tenant_id = "tenant-a".into();
        Json(PullResponse {
            items: vec![foreign, own],
            next_cursor: None,
        })
    }

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new()
        .route("/api/health", get(|| async { axum::http::StatusCode::OK }))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let db = migrations::fresh_db();
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
    )
    .unwrap();
    kasirmu_core::Settings::set(&db, "license.tenant_id", "tenant-a").unwrap();
    let store = Store::new(&db);
    let engine = SyncEngine::new(SyncConfig {
        server_url: format!("http://localhost:{port}"),
        api_key: None,
    });

    let result = engine.run_sync_cycle(&store).await.unwrap();
    assert_eq!(result.pulled, 2);
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        55,
        "only the same-tenant delta may move this catalog's stock"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("remote-engine-foreign-1")
            .unwrap(),
        "the foreign row is quarantined on the first attempt, not retried"
    );
    assert!(
        !store
            .is_remote_failure_dead_lettered("remote-engine-own-1")
            .unwrap(),
        "the same-tenant sibling applied cleanly"
    );
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-03T00:00:01.000Z"),
        "the anchor advances past the quarantined row"
    );
}

// ── AGENT3-1608-SYNC-ENGINE-TWINS-01: ADR #6 rebuild + SYNC-09 ──

/// Spawn a mock server whose pull endpoint returns one remote
/// `stock.movement` item (+40 for `prod-coffee`). A movement writes
/// ONLY the raw delta-ledger row; the materialized `stock_summary`
/// cache is rebuilt by the pull lane, never by the applier.
async fn spawn_movement_engine_server() -> String {
    use crate::transport::{PullResponse, PushOutcome, PushResponse};
    use axum::{
        Json, Router,
        routing::{get, post},
    };

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(Json(_req): Json<serde_json::Value>) -> Json<PullResponse> {
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.movement",
            r#"{"id":"sm-engine-1","item_id":"prod-coffee","delta":40,"reason":"restock","store_id":"default","created_at":"2026-01-05T00:00:00.000Z"}"#,
        );
        item.id = "remote-engine-movement-1".into();
        item.created_at = "2026-01-05T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new()
        .route("/api/health", get(|| async { axum::http::StatusCode::OK }))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    format!("http://localhost:{port}")
}

/// Seed `prod-coffee` with a ledger-backed opening balance of 50, so a
/// summary total is arithmetic on ledger deltas (50 + pulled delta).
fn seed_engine_coffee_with_opening_balance(db: &rusqlite::Connection) {
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');
         INSERT INTO stock_movements (id, item_id, location_id, delta, reason, created_at)
         VALUES ('seed-opening-balance', 'prod-coffee', '01926b3a-0000-7000-8000-000000000001', 50, 'opening-balance', '2026-01-01T00:00:00.000Z');",
    )
    .unwrap();
}

/// ADR #6, engine lane: both daemons rebuild `stock_summary` after a
/// page carrying a `stock.movement` (daemon_tick per page, pg_daemon
/// once per tick) because the applier writes only the ledger row. The
/// engine advanced its anchor past the movement with the summary cache
/// the app reads left permanently stale.
#[tokio::test]
async fn engine_rebuilds_stock_summary_after_a_stock_movement_page() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let server_url = spawn_movement_engine_server().await;
    let db = migrations::fresh_db();
    seed_engine_coffee_with_opening_balance(&db);
    let store = Store::new(&db);
    let engine = SyncEngine::new(SyncConfig {
        server_url,
        api_key: None,
    });

    let result = engine.run_sync_cycle(&store).await.unwrap();
    assert_eq!(result.pulled, 1);

    let summary: Option<i64> = db
        .query_row(
            "SELECT SUM(qty) FROM stock_summary WHERE item_id = 'prod-coffee'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        summary,
        Some(90),
        "the pulled +40 movement must reach stock_summary (50 opening + 40), \
         not only the delta ledger"
    );
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-05T00:00:00.000Z"),
        "the anchor advances once the page and its rebuild succeed"
    );
}

/// ADR #6 failure arm, engine lane: when the rebuild fails the anchor
/// must NOT advance past the movement page (both daemons retain /
/// restore it), so the next cycle re-pulls and retries the rebuild —
/// the ledger receipt makes that replay safe. The failure must also
/// surface as the cycle's error, not a clean report.
#[tokio::test]
async fn engine_retains_anchor_when_stock_summary_rebuild_fails() {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;

    let server_url = spawn_movement_engine_server().await;
    let db = migrations::fresh_db();
    seed_engine_coffee_with_opening_balance(&db);
    db.execute_batch("DROP TABLE stock_summary").unwrap();
    let store = Store::new(&db);
    store
        .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
        .unwrap();
    let engine = SyncEngine::new(SyncConfig {
        server_url,
        api_key: None,
    });

    let result = engine.run_sync_cycle(&store).await;
    assert!(
        matches!(result, Err(SyncError::Database(_))),
        "a failed rebuild must surface as the cycle error, got {result:?}"
    );
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor must be retained so the next cycle retries the rebuild"
    );
    let ledger_rows: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE id = 'sm-engine-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        ledger_rows, 1,
        "the movement itself landed; only the derived cache failed"
    );
}

/// SYNC-09, engine lane: an operator rewind (`requeue_remote_failure`
/// nulls `sync_pull_state.since` to force a full re-pull) landing
/// while a pull page is in flight must survive the engine's anchor
/// advance, exactly as on both daemon lanes. The engine wrote its
/// computed `new_since` blindly, clobbering the rewind so the
/// requeued dead-lettered item was never re-fetched.
#[tokio::test]
async fn engine_pull_does_not_clobber_operator_rewind() {
    use crate::transport::{PullResponse, PushOutcome, PushResponse};
    use axum::{
        Json, Router,
        extract::State,
        routing::{get, post},
    };
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;
    use std::sync::Arc;
    use tokio::sync::Notify;

    async fn handle_push(Json(items): Json<Vec<serde_json::Value>>) -> Json<PushResponse> {
        Json(PushResponse {
            results: vec![PushOutcome::Accepted; items.len()],
        })
    }
    async fn handle_pull(
        State((arrived, release)): State<(Arc<Notify>, Arc<Notify>)>,
        Json(_req): Json<serde_json::Value>,
    ) -> Json<PullResponse> {
        // The engine has captured the durable anchor by the time its
        // pull request reaches here; block until the test rewinds it.
        arrived.notify_one();
        release.notified().await;
        let mut item = kasirmu_core::offline::OfflineQueueItem::new(
            "stock.adjusted",
            r#"{"sku":"COFFEE","delta":10}"#,
        );
        item.id = "remote-engine-rewind-1".into();
        item.created_at = "2026-01-02T00:00:00.000Z".into();
        Json(PullResponse {
            items: vec![item],
            next_cursor: None,
        })
    }

    let listener = tokio::net::TcpListener::bind("localhost:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let arrived = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let app = Router::new()
        .route("/api/health", get(|| async { axum::http::StatusCode::OK }))
        .route("/api/sync/push", post(handle_push))
        .route("/api/sync/pull", post(handle_pull))
        .with_state((arrived.clone(), release.clone()));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let db = migrations::fresh_db();
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('prod-coffee', 50, '2026-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&db);
    // A durable anchor for the engine to capture at pull start.
    store
        .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
        .unwrap();
    let engine = SyncEngine::new(SyncConfig {
        server_url: format!("http://localhost:{port}"),
        api_key: None,
    });

    // Poll the cycle and the operator rewind on the same task: the
    // engine borrows the connection, so the rewind shares it through a
    // second Store while the pull request is blocked in the handler.
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(engine.run_sync_cycle(&store), async {
            arrived.notified().await;
            Store::new(&db).set_sync_pull_state(None, None).unwrap();
            release.notify_one();
        })
    })
    .await
    .expect("engine cycle must reach the pull phase and complete");

    let result = result.unwrap();
    assert_eq!(result.pulled, 1);
    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        60,
        "the page must still apply despite the rewind"
    );
    let anchor = store.get_sync_pull_state().unwrap();
    assert!(
        anchor.since.is_none(),
        "operator rewind must survive the engine's anchor advance (since = {:?})",
        anchor.since
    );
    assert!(
        anchor.cursor.is_none(),
        "rewound cursor must survive the engine's anchor advance (cursor = {:?})",
        anchor.cursor
    );
}
