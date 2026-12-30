//! `pg::memos` tests.
//!
//! The connection-dependent tests use the disposable-Postgres
//! throwaway-database harness from `pg_tests.rs`
//! (`throwaway_test_pool`), ignored unless the `pg-tests` feature is
//! on, exactly like the `pg_tests.rs` suite.

use super::*;

const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn memo_row(id: &str, title: &str, terminal: &str) -> MemoSyncRow {
    MemoSyncRow {
        id: id.into(),
        author_user_id: "user-manager".into(),
        author_role: "role-manager".into(),
        title: title.into(),
        body: "Close early tonight".into(),
        status: "published".into(),
        duration: "24h".into(),
        revision: 1,
        published_at: Some("2026-09-07T07:00:00.000Z".into()),
        expires_at: Some("2026-09-08T07:00:00.000Z".into()),
        stopped_at: None,
        stopped_by: None,
        archived_at: None,
        created_at: "2026-09-07T06:00:00.000Z".into(),
        updated_at: "2026-09-07T07:00:00.000Z".into(),
        location_ids: vec![],
        recipients: vec![MemoRecipientSyncRow {
            id: format!("recipient-{id}"),
            terminal_id: terminal.into(),
            delivery_status: "pending".into(),
            delivered_at: None,
            acknowledged_at: None,
            acknowledged_by: None,
        }],
    }
}

/// A memo id is only unique inside its tenant's desktop, but the PG
/// primary key is global — so a second tenant pushing a snapshot that
/// happens to carry the SAME memo id must not overwrite the first
/// tenant's memo, replace its targeting, or reconcile away its
/// recipients. The upsert used to conflict on `id` alone and update
/// every content column unconditionally (the row kept the victim's
/// `tenant_id`, so the victim's terminals then served the attacker's
/// title), and the child deletes keyed on `memo_id` alone wiped the
/// victim's recipient rows. The push must refuse as a conflict and
/// leave the victim's memo exactly as pushed.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_memos_sync_refuses_another_tenants_memo_id() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_pgmemos_xtenant").await
    else {
        eprintln!("PG memos cross-tenant test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-memo-{}", uuid::Uuid::now_v7());
    let other_tenant = format!("t-memo-other-{}", uuid::Uuid::now_v7());
    let terminal = format!("term-{}", uuid::Uuid::now_v7());
    let memo_id = format!("memo-{}", uuid::Uuid::now_v7());

    {
        let client = pool.get().await.expect("client");
        client
            .execute(
                "INSERT INTO terminals (id, name, device_id, tenant_id) VALUES ($1, $2, $3, $4)",
                &[
                    &terminal,
                    &"Receiving Terminal",
                    &format!("dev-{terminal}"),
                    &tenant,
                ],
            )
            .await
            .expect("seed terminal");
    }

    let memo = memo_row(&memo_id, "Heads up", &terminal);
    sync_memos(&pool, &tenant, std::slice::from_ref(&memo))
        .await
        .expect("owner push");

    // The other tenant's snapshot carries the same memo id with
    // different content and NO recipients.
    let mut hijack = memo_row(&memo_id, "Hijacked title", &terminal);
    hijack.recipients.clear();
    let refused = sync_memos(&pool, &other_tenant, &[hijack]).await;
    assert!(
        matches!(refused, Err(PgError::Conflict)),
        "another tenant's memo id must refuse as conflict, got: {refused:?}"
    );

    // The victim's memo is untouched: same title, recipient intact.
    let active =
        list_active_memos_for_terminal(&pool, &tenant, &terminal, "2026-09-07T08:00:00.000Z")
            .await
            .expect("victim read");
    assert_eq!(
        active.len(),
        1,
        "victim recipient must survive the hijack push"
    );
    assert_eq!(active[0].title, "Heads up");

    // And the pushing tenant gained nothing readable under that id.
    let cross =
        list_active_memos_for_terminal(&pool, &other_tenant, &terminal, "2026-09-07T08:00:00.000Z")
            .await
            .expect("other tenant read");
    assert!(cross.is_empty());

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A lazily-built pool pointed at an unreachable port: nothing connects
/// until `get()`, which then fails — the storage-error shape.
async fn unreachable_pool() -> Pool {
    use deadpool_postgres::Manager;
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str("postgres://nobody@127.0.0.1:1/none")
        .expect("valid postgres URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .expect("pool build")
}

/// Storage failure must fail closed on every memo door, never read as
/// an answer: a dead pool is not an empty active list (a terminal would
/// clear a live banner), not a successful snapshot reconcile (the
/// desktop would believe its retention deletes propagated), and not a
/// missing recipient (an ack would 404 and the terminal would stop
/// retrying). Each door must surface `PgError::Db` so the REST layer
/// answers a retryable 5xx.
#[tokio::test]
async fn memo_doors_fail_closed_on_storage_errors() {
    let pool = unreachable_pool().await;
    let memo = memo_row("memo-dead-pool", "Heads up", "term-dead-pool");

    assert!(
        matches!(
            sync_memos(&pool, "tenant-test", std::slice::from_ref(&memo)).await,
            Err(PgError::Db(_))
        ),
        "sync_memos on a dead pool must be a storage error, not a reconcile"
    );
    assert!(
        matches!(
            ack_memo(&pool, "tenant-test", &memo.id, "term-dead-pool", None).await,
            Err(PgError::Db(_))
        ),
        "ack_memo on a dead pool must be a storage error, not NotFound"
    );
    assert!(
        matches!(
            list_active_memos_for_terminal(
                &pool,
                "tenant-test",
                "term-dead-pool",
                "2026-09-07T08:00:00.000Z",
            )
            .await,
            Err(PgError::Db(_))
        ),
        "list_active on a dead pool must be a storage error, not an empty list"
    );
}

/// Location targeting is the one `sync_memos` branch no api test had
/// exercised: targeting rows are replaced wholesale, the terminal read
/// stacks Location memos above Organization memos (newest-published
/// first inside each stack), and only published, unexpired memos are
/// served — expiry exactly at `now` is already gone, and draft/stopped
/// memos never display even with a recipient row naming the terminal.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_memos_location_targeting_ordering_and_active_filter() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_pgmemos_loc").await
    else {
        eprintln!("PG memos location test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-memo-loc-{}", uuid::Uuid::now_v7());
    let terminal = format!("term-{}", uuid::Uuid::now_v7());
    let loc_a = format!("loc-a-{}", uuid::Uuid::now_v7());
    let loc_b = format!("loc-b-{}", uuid::Uuid::now_v7());
    {
        let client = pool.get().await.expect("client");
        client
            .execute(
                "INSERT INTO terminals (id, name, device_id, tenant_id) VALUES ($1, $2, $3, $4)",
                &[
                    &terminal,
                    &"Receiving Terminal",
                    &format!("dev-{terminal}"),
                    &tenant,
                ],
            )
            .await
            .expect("seed terminal");
        for loc in [&loc_a, &loc_b] {
            client
                .execute(
                    "INSERT INTO locations (id, name, tenant_id) VALUES ($1, $2, $3)",
                    &[loc, &format!("Location {loc}"), &tenant],
                )
                .await
                .expect("seed location");
        }
    }

    let org_id = format!("memo-org-{}", uuid::Uuid::now_v7());
    let loc_id = format!("memo-loc-{}", uuid::Uuid::now_v7());
    let mut org = memo_row(&org_id, "Organization", &terminal);
    org.published_at = Some("2026-09-07T07:30:00.000Z".into());
    let mut targeted = memo_row(&loc_id, "Targeted", &terminal);
    targeted.location_ids = vec![loc_b.clone(), loc_a.clone()];
    let mut expired = memo_row(
        &format!("memo-exp-{}", uuid::Uuid::now_v7()),
        "Expired at now",
        &terminal,
    );
    expired.published_at = Some("2026-09-07T07:45:00.000Z".into());
    expired.expires_at = Some("2026-09-07T08:00:00.000Z".into());
    let mut draft = memo_row(
        &format!("memo-draft-{}", uuid::Uuid::now_v7()),
        "Draft",
        &terminal,
    );
    draft.status = "draft".into();
    let mut stopped = memo_row(
        &format!("memo-stop-{}", uuid::Uuid::now_v7()),
        "Stopped",
        &terminal,
    );
    stopped.status = "stopped".into();
    stopped.stopped_at = Some("2026-09-07T07:50:00.000Z".into());

    let snapshot = vec![org.clone(), targeted.clone(), expired, draft, stopped];
    let result = sync_memos(&pool, &tenant, &snapshot)
        .await
        .expect("snapshot push");
    assert_eq!(result.upserted, 5);
    assert_eq!(result.deleted, 0);

    let now = "2026-09-07T08:00:00.000Z";
    let active = list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
        .await
        .expect("active read");
    let ids: Vec<&str> = active.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![loc_id.as_str(), org_id.as_str()],
        "Location memo stacks above the newer Organization memo; \
         expired-at-now, draft and stopped memos are not served"
    );
    let mut served_locs = active[0].location_ids.clone();
    served_locs.sort();
    let mut want_locs = vec![loc_a.clone(), loc_b.clone()];
    want_locs.sort();
    assert_eq!(served_locs, want_locs, "targeting round-trips");
    assert!(active[1].location_ids.is_empty(), "Organization memo");

    // Retargeting replaces the set wholesale: loc_b must not linger.
    targeted.location_ids = vec![loc_a.clone()];
    sync_memos(&pool, &tenant, &[org.clone(), targeted.clone()])
        .await
        .expect("retarget push");
    let active = list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
        .await
        .expect("read after retarget");
    assert_eq!(active[0].id, loc_id);
    assert_eq!(active[0].location_ids, vec![loc_a.clone()]);

    // Clearing targeting makes it an Organization memo again, so plain
    // newest-published order decides.
    targeted.location_ids.clear();
    sync_memos(&pool, &tenant, &[org, targeted])
        .await
        .expect("untarget push");
    let active = list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
        .await
        .expect("read after untarget");
    let ids: Vec<&str> = active.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec![org_id.as_str(), loc_id.as_str()]);
    assert!(active.iter().all(|m| m.location_ids.is_empty()));

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// The recipient merge is monotonic in the middle rank too, not only at
/// acknowledged: a desktop push carrying `delivered` advances the row,
/// a later stale `pending` push must not downgrade it (or erase
/// `delivered_at`), an equal-rank push is the desktop's tie-break, and
/// acking a delivered row preserves the original delivery instant.
/// Recipient existence still reconciles by omission: dropping a
/// terminal from the snapshot deletes its row, so it lists nothing and
/// its ack is NotFound, while the kept terminal is untouched.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_memos_delivered_merge_ack_preserves_and_recipient_reconcile() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_pgmemos_deliv").await
    else {
        eprintln!("PG memos delivered test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-memo-deliv-{}", uuid::Uuid::now_v7());
    let term_one = format!("term-one-{}", uuid::Uuid::now_v7());
    let term_two = format!("term-two-{}", uuid::Uuid::now_v7());
    {
        let client = pool.get().await.expect("client");
        for terminal in [&term_one, &term_two] {
            client
                .execute(
                    "INSERT INTO terminals (id, name, device_id, tenant_id) \
                     VALUES ($1, $2, $3, $4)",
                    &[
                        terminal,
                        &"Receiving Terminal",
                        &format!("dev-{terminal}"),
                        &tenant,
                    ],
                )
                .await
                .expect("seed terminal");
        }
    }
    let memo_id = format!("memo-deliv-{}", uuid::Uuid::now_v7());
    let recipient = |terminal: &str, status: &str| MemoRecipientSyncRow {
        id: format!("recipient-{terminal}"),
        terminal_id: terminal.into(),
        delivery_status: status.into(),
        delivered_at: None,
        acknowledged_at: None,
        acknowledged_by: None,
    };
    let mut memo = memo_row(&memo_id, "Heads up", &term_one);
    memo.recipients = vec![
        recipient(&term_one, "pending"),
        recipient(&term_two, "pending"),
    ];
    let now = "2026-09-07T08:00:00.000Z";
    let delivered_at_of = |pool: Pool, terminal: String| {
        let memo_id = memo_id.clone();
        async move {
            let client = pool.get().await.expect("client");
            let row = client
                .query_one(
                    "SELECT delivery_status, delivered_at, acknowledged_by \
                     FROM memo_recipients WHERE memo_id = $1 AND terminal_id = $2",
                    &[&memo_id, &terminal],
                )
                .await
                .expect("recipient row");
            (
                row.get::<_, String>(0),
                row.get::<_, Option<String>>(1),
                row.get::<_, Option<String>>(2),
            )
        }
    };

    sync_memos(&pool, &tenant, std::slice::from_ref(&memo))
        .await
        .expect("pending push");

    // Desktop learns delivery and pushes it; then its own stale pending
    // snapshot must not downgrade the cloud row.
    let mut delivered = memo.clone();
    delivered.recipients[0].delivery_status = "delivered".into();
    delivered.recipients[0].delivered_at = Some("2026-09-07T07:10:00.000Z".into());
    sync_memos(&pool, &tenant, std::slice::from_ref(&delivered))
        .await
        .expect("delivered push");
    sync_memos(&pool, &tenant, std::slice::from_ref(&memo))
        .await
        .expect("stale pending push");
    let (status, delivered_at, _) = delivered_at_of(pool.clone(), term_one.clone()).await;
    assert_eq!(status, "delivered", "stale pending must not downgrade");
    assert_eq!(delivered_at.as_deref(), Some("2026-09-07T07:10:00.000Z"));

    // Equal rank: the desktop is the authoring authority and wins ties.
    delivered.recipients[0].delivered_at = Some("2026-09-07T07:12:00.000Z".into());
    sync_memos(&pool, &tenant, std::slice::from_ref(&delivered))
        .await
        .expect("equal-rank push");
    let (_, delivered_at, _) = delivered_at_of(pool.clone(), term_one.clone()).await;
    assert_eq!(
        delivered_at.as_deref(),
        Some("2026-09-07T07:12:00.000Z"),
        "desktop wins an equal-rank tie"
    );

    // Ack from delivered preserves the delivery instant.
    let acked = ack_memo(&pool, &tenant, &memo_id, &term_one, Some("user-staff"))
        .await
        .expect("ack delivered");
    assert!(acked.changed);
    let (status, delivered_at, acked_by) = delivered_at_of(pool.clone(), term_one.clone()).await;
    assert_eq!(status, "acknowledged");
    assert_eq!(
        delivered_at.as_deref(),
        Some("2026-09-07T07:12:00.000Z"),
        "ack must not restamp delivered_at"
    );
    assert_eq!(acked_by.as_deref(), Some("user-staff"));

    // An incoming acknowledged row advances the other terminal, while a
    // stale pending row for term_one still cannot downgrade its ack.
    let mut ack_snapshot = memo.clone();
    ack_snapshot.recipients[1].delivery_status = "acknowledged".into();
    ack_snapshot.recipients[1].delivered_at = Some("2026-09-07T07:15:00.000Z".into());
    ack_snapshot.recipients[1].acknowledged_at = Some("2026-09-07T07:16:00.000Z".into());
    ack_snapshot.recipients[1].acknowledged_by = Some("user-other".into());
    sync_memos(&pool, &tenant, std::slice::from_ref(&ack_snapshot))
        .await
        .expect("acknowledged push");
    let active_two = list_active_memos_for_terminal(&pool, &tenant, &term_two, now)
        .await
        .expect("term_two read");
    assert_eq!(active_two.len(), 1);
    assert_eq!(active_two[0].delivery_status, "acknowledged");
    let (status, _, acked_by) = delivered_at_of(pool.clone(), term_one.clone()).await;
    assert_eq!(status, "acknowledged", "stale pending cannot downgrade ack");
    assert_eq!(acked_by.as_deref(), Some("user-staff"));

    // Existence reconcile: term_one dropped from the snapshot loses its
    // recipient row entirely; term_two keeps serving.
    ack_snapshot
        .recipients
        .retain(|r| r.terminal_id == term_two);
    sync_memos(&pool, &tenant, std::slice::from_ref(&ack_snapshot))
        .await
        .expect("recipient-omission push");
    assert!(
        list_active_memos_for_terminal(&pool, &tenant, &term_one, now)
            .await
            .expect("term_one read after omission")
            .is_empty(),
        "omitted recipient must list nothing"
    );
    assert!(matches!(
        ack_memo(&pool, &tenant, &memo_id, &term_one, None).await,
        Err(PgError::NotFound)
    ));
    assert_eq!(
        list_active_memos_for_terminal(&pool, &tenant, &term_two, now)
            .await
            .expect("term_two read after omission")
            .len(),
        1
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A garbage snapshot must refuse atomically: CHECK/FK/PK violations
/// (unknown memo status, unknown delivery status, duplicated or
/// unknown targeting location) surface as `PgError::Db` and roll the
/// whole push back, so the previously served memo — content, targeting
/// and recipient — is exactly as before. A partial apply would delete
/// targeting or recipients first and then fail, silently unserving a
/// live memo on a malformed desktop push.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_memos_invalid_snapshot_refuses_atomically() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let Some((pool, db_name, admin_pool)) =
        crate::pg::tests::throwaway_test_pool(&url, "oz_pgmemos_invalid").await
    else {
        eprintln!("PG memos invalid-snapshot test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-memo-invalid-{}", uuid::Uuid::now_v7());
    let terminal = format!("term-{}", uuid::Uuid::now_v7());
    let location = format!("loc-{}", uuid::Uuid::now_v7());
    {
        let client = pool.get().await.expect("client");
        client
            .execute(
                "INSERT INTO terminals (id, name, device_id, tenant_id) VALUES ($1, $2, $3, $4)",
                &[
                    &terminal,
                    &"Receiving Terminal",
                    &format!("dev-{terminal}"),
                    &tenant,
                ],
            )
            .await
            .expect("seed terminal");
        client
            .execute(
                "INSERT INTO locations (id, name, tenant_id) VALUES ($1, $2, $3)",
                &[&location, &"Location", &tenant],
            )
            .await
            .expect("seed location");
    }
    let memo_id = format!("memo-invalid-{}", uuid::Uuid::now_v7());
    let mut good = memo_row(&memo_id, "Heads up", &terminal);
    good.location_ids = vec![location.clone()];
    sync_memos(&pool, &tenant, std::slice::from_ref(&good))
        .await
        .expect("good push");
    let now = "2026-09-07T08:00:00.000Z";
    let assert_intact = |pool: Pool| {
        let tenant = tenant.clone();
        let terminal = terminal.clone();
        let memo_id = memo_id.clone();
        let location = location.clone();
        async move {
            let active = list_active_memos_for_terminal(&pool, &tenant, &terminal, now)
                .await
                .expect("read after refused push");
            assert_eq!(active.len(), 1, "live memo must survive a refused push");
            assert_eq!(active[0].id, memo_id);
            assert_eq!(active[0].title, "Heads up");
            assert_eq!(active[0].location_ids, vec![location]);
            assert_eq!(active[0].delivery_status, "pending");
        }
    };

    // Unknown memo status alongside the good memo: the whole snapshot
    // refuses, the good memo is not deleted by omission either.
    let mut garbage = memo_row(
        &format!("memo-garbage-{}", uuid::Uuid::now_v7()),
        "Garbage",
        &terminal,
    );
    garbage.status = "broadcast".into();
    garbage.recipients.clear();
    assert!(matches!(
        sync_memos(&pool, &tenant, &[good.clone(), garbage]).await,
        Err(PgError::Db(_))
    ));
    assert_intact(pool.clone()).await;

    // Unknown delivery status on the good memo's own recipient.
    let mut bad_delivery = good.clone();
    bad_delivery.recipients[0].delivery_status = "seen".into();
    assert!(matches!(
        sync_memos(&pool, &tenant, std::slice::from_ref(&bad_delivery)).await,
        Err(PgError::Db(_))
    ));
    assert_intact(pool.clone()).await;

    // Duplicated targeting location (primary-key violation after the
    // wholesale delete — rollback must restore the targeting row).
    let mut duplicated = good.clone();
    duplicated.location_ids = vec![location.clone(), location.clone()];
    assert!(matches!(
        sync_memos(&pool, &tenant, std::slice::from_ref(&duplicated)).await,
        Err(PgError::Db(_))
    ));
    assert_intact(pool.clone()).await;

    // Targeting a location PG does not know (foreign-key violation).
    let mut unknown_loc = good.clone();
    unknown_loc.location_ids = vec![format!("loc-missing-{}", uuid::Uuid::now_v7())];
    assert!(matches!(
        sync_memos(&pool, &tenant, std::slice::from_ref(&unknown_loc)).await,
        Err(PgError::Db(_))
    ));
    assert_intact(pool.clone()).await;

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

#[test]
fn stored_deadline_live_boundary_null_unparseable_and_offset() {
    // The PG twin of the core store verdict, without a database:
    // Exclusive boundary, NULL live, garbage fail-closed, offset
    // spellings judged as instants.
    let now = parse_stamp("2026-06-01T00:00:00.000Z").unwrap();
    assert!(
        stored_deadline_live(None, now, Boundary::Exclusive),
        "NULL never expires"
    );
    assert!(stored_deadline_live(
        Some("2026-06-01T00:00:01.000Z"),
        now,
        Boundary::Exclusive
    ));
    assert!(
        !stored_deadline_live(Some("2026-06-01T00:00:00.000Z"), now, Boundary::Exclusive),
        "at the expiry instant the memo is already expired"
    );
    assert!(
        !stored_deadline_live(Some("zzz"), now, Boundary::Exclusive),
        "garbage fails closed"
    );
    assert!(
        !stored_deadline_live(Some("2026-06-01T06:00:00+07:00"), now, Boundary::Exclusive),
        "06:00+07:00 is 23:00Z the previous day, though the text sorts later"
    );
}
