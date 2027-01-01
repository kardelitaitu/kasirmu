//! Scoped-write permission coverage for `tables` (T8).
//!
//! This module had **no test file at all** before this pass: the six scoped
//! table writes were unreachable on a real tablet (each demanded a
//! `user_id: String` that `ui/src/api/tables.ts` never sends, so Tauri rejected
//! comment-citation: allow: vendored Tauri macro source, not this tree
//! the call at `tauri-2.11.3/src/ipc/command.rs:100` before any body ran) and
//! nothing in the repository noticed. Not from the Rust side — no test resolves
//! command arguments (the `mock_ipc` / `handle_invoke` idioms match no file in
//! either shell) — and not from the JS side either, where the suite that *does*
//! pin this payload, `ui/src/__tests__/api-tables-contract.test.ts:46`, asserts
//! `{ sessionToken, table }` and stayed green the whole time the signature these
//! cases exercise refused it. A contract test written in the caller's language
//! cannot see the callee's requirements; that asymmetry is T9 in the plan file.
//!
//! The permission split asserted here is not "staff may not touch tables".
//! `platform/core/src/rbac_presets.rs:152-155` grants the built-in Staff role
//! `tables:assign`, `tables:merge`, `tables:split` and `tables:close`, and withholds
//! `tables:create`, `tables:edit` and `tables:delete`. So a cashier putting a table
//! into cleaning is authorized behavior that this file pins as *allowed*, while the
//! same cashier defining the floor plan is refused. Writing the denial case for all
//! six — which is what a first draft of this file did — failed on exactly the three
//! that are supposed to pass, and that failure is the more useful result: it
//! documented the mapping instead of guessing it.
//!
//! The harness is a second copy of the shape in `terminals_tests.rs`; if a third
//! module wants it, that is the moment for a shared `#[cfg(test)]` helper rather
//! than another copy.

use kasirmu_core::Table;
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

use super::*;
use kasirmu_test_support::tempdir;

/// Seed the GLOBAL identity DB: default roles, an owner, and a cashier on
/// `role-staff`.
fn seed_identity(conn: &rusqlite::Connection) {
    Store::new(conn).seed_default_roles().unwrap();
    for (id, role) in [
        ("user-owner", "role-owner"),
        ("user-cashier", "role-staff"),
        ("user-auditor", "role-auditor"),
        ("user-manager", "role-manager"),
        ("user-zero", "role-custom"),
    ] {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active,
                                created_at, updated_at)
             VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z',
                     '2026-07-31T00:00:00.000Z')",
            rusqlite::params![id, role],
        )
        .unwrap();
    }
}

/// A Tauri test app carrying the given (token, user id) sessions, all bound to
/// store `store-tables`. The tempdir travels with the app: it holds the per-store
/// database the `StoreDatabaseManager` opens on demand.
fn tables_app(
    sessions: &[(&str, &str)],
) -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_identity(&conn);
    let temp = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp.path().to_path_buf(), kasirmu_core::migrations::ALL);
    for (token, user_id) in sessions {
        let role = match *user_id {
            "user-owner" => "role-owner",
            "user-auditor" => "role-auditor",
            "user-manager" => "role-manager",
            "user-zero" => "role-custom",
            _ => "role-staff",
        };
        state.session_store.write().unwrap().insert(
            (*token).into(),
            SessionContext::new(
                (*user_id).into(),
                role.into(),
                "terminal-1".into(),
                "store-tables".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, temp)
}

fn table(id: &str) -> Table {
    Table {
        id: id.into(),
        name: format!("Table {id}"),
        capacity: 4,
        pos_x: 10.0,
        pos_y: 20.0,
        shape: "circle".into(),
        width: 10.0,
        height: 10.0,
        status: "available".into(),
        active_sale_id: None,
        section: "Main".into(),
        active: true,
        sort_order: 0,
        created_at: String::default(),
        updated_at: String::default(),
    }
}

/// The three floor-plan writes: `tables:create`, `tables:edit` and
/// `tables:delete` are withheld from Staff, so the gate must refuse this session.
/// Before this pass the refusal depended on whichever `user_id` the caller named;
/// now the session decides.
#[tokio::test]
async fn scoped_table_definition_writes_deny_a_cashier() {
    let (app, _temp) = tables_app(&[("cashier-token", "user-cashier")]);

    assert!(
        matches!(
            create_table_scoped("cashier-token".into(), table("t1"), app.state()).await,
            Err(AppError::PermissionDenied(_))
        ),
        "tables:create is not a Staff grant"
    );
    assert!(
        matches!(
            update_table_scoped("cashier-token".into(), table("t1"), app.state()).await,
            Err(AppError::PermissionDenied(_))
        ),
        "tables:edit is not a Staff grant"
    );
    assert!(
        matches!(
            delete_table_scoped("cashier-token".into(), "t1".into(), app.state()).await,
            Err(AppError::PermissionDenied(_))
        ),
        "tables:delete is not a Staff grant"
    );
}

/// The three service writes ARE Staff grants (`tables:assign`, `tables:close`
/// twice), so a cashier must get to the body. Asserted as "not a permission
/// refusal" because the store under test holds no such tables — NotFound is a
/// body working correctly. This case is what stops a future tightening from
/// passing the suite by refusing everyone.
#[tokio::test]
async fn scoped_table_service_writes_reach_the_body_for_a_cashier() {
    let (app, _temp) = tables_app(&[("cashier-token", "user-cashier")]);

    assert!(!matches!(
        assign_table_order_scoped(
            "cashier-token".into(),
            "t-missing".into(),
            "sale-1".into(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(!matches!(
        update_table_status_scoped(
            "cashier-token".into(),
            "t-missing".into(),
            "cleaning".into(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(!matches!(
        release_table_scoped("cashier-token".into(), "t-missing".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}

/// The functional half, which is what the missing `user_id` actually cost: this
/// sequence is the payload shape `ui/src/api/tables.ts` sends, and before this
/// pass none of it could be attempted on a tablet.
///
/// `cleaning` rather than `occupied` because the store refuses that transition
/// without an active sale — `Store::set_table_status` in
/// `crates/kasirmu-core/src/db/tables.rs` answers "occupied requires an active sale —
/// use assign_table_order_scoped". The tail of that message used to name the bare
/// `assign_table_order`, a command registered in neither shell and since deleted
/// from this one, which is advice with nowhere to go; it is quoted here in its
/// corrected form, and the fn is named rather than a line range because lines move
/// and names do not. The first draft of this
/// test learned that the hard way, which is worth recording: a scoped write that
/// now reaches its body can still be refused by the body, and only a functional
/// test tells those two failures apart.
#[tokio::test]
async fn scoped_table_write_path_actually_writes_for_an_owner() {
    let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);

    let created = create_table_scoped("owner-token".into(), table("t-live"), app.state())
        .await
        .expect("create_table_scoped must succeed for an owner");
    assert_eq!(created.name, "Table t-live");

    let mut renamed = created.clone();
    renamed.name = "Window Two".into();
    let updated = update_table_scoped("owner-token".into(), renamed, app.state())
        .await
        .expect("update_table_scoped must succeed for an owner");
    assert_eq!(updated.name, "Window Two");

    let flipped = update_table_status_scoped(
        "owner-token".into(),
        "t-live".into(),
        "cleaning".into(),
        app.state(),
    )
    .await
    .expect("update_table_status_scoped must succeed for an owner");
    assert_eq!(flipped.status, "cleaning");

    // Read it back through the scoped list command, so the assertion is about
    // what landed on disk rather than about what each command echoed.
    let listed = list_tables_scoped("owner-token".into(), None, app.state())
        .await
        .expect("the owner may list the store's tables");
    assert_eq!(listed.len(), 1, "one table was created");
    assert_eq!(listed[0].name, "Window Two");
    assert_eq!(listed[0].status, "cleaning");

    delete_table_scoped("owner-token".into(), "t-live".into(), app.state())
        .await
        .expect("delete_table_scoped must succeed for an owner");
    assert!(
        list_tables_scoped("owner-token".into(), None, app.state())
            .await
            .expect("list after delete")
            .is_empty(),
        "the delete must take effect in the store, not merely answer Ok"
    );
}

/// Identity seam (desktop parity): a blank/padded tab id or table name must
/// refuse at the door instead of broadcasting a phantom lease no peer can
/// match, and a padded release must not broadcast a phantom LockReleased.
/// An exact human table name with interior spaces stays legitimate.
#[tokio::test]
async fn lease_doors_refuse_inexact_identities() {
    let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);

    for (tab_id, table_number) in [
        ("", Some("Table 7".to_string())),
        (" sale-42 ", Some("Table 7".to_string())),
        ("sale-42", Some("".to_string())),
        ("sale-42", Some(" Table 7 ".to_string())),
    ] {
        let err = claim_table_lease_scoped(
            "owner-token".into(),
            tab_id.into(),
            table_number,
            app.state(),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    }
    let err = release_table_lease_scoped("owner-token".into(), " sale-42 ".into(), app.state())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");

    // Exact identities still claim and release (no LAN uplink in tests: the
    // broadcast is a no-op success, as documented on the command).
    claim_table_lease_scoped(
        "owner-token".into(),
        "sale-42".into(),
        Some("Table 7".to_string()),
        app.state(),
    )
    .await
    .expect("exact lease identities must claim");
    release_table_lease_scoped("owner-token".into(), "sale-42".into(), app.state())
        .await
        .expect("exact lease identity must release");
}

/// Slice A parity: the tablet's inline floor-plan reads carry the same
/// sales:process|sales:view gate as the bridge doors the desktop shim
/// forwards to. A zero-permission session is denied at all three;
/// Staff, Auditor (sales:view) and Manager pass.
#[tokio::test]
async fn table_reads_gate_on_sales_process_or_sales_view_parity() {
    let (app, _temp) = tables_app(&[
        ("owner-token", "user-owner"),
        ("cashier-token", "user-cashier"),
        ("auditor-token", "user-auditor"),
        ("manager-token", "user-manager"),
        ("zero-token", "user-zero"),
    ]);
    let created = create_table_scoped("owner-token".into(), table("t-gated"), app.state())
        .await
        .expect("create_table_scoped must succeed for an owner");

    assert!(matches!(
        list_tables_scoped("zero-token".into(), None, app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_table_scoped("zero-token".into(), created.id.clone(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_sections_scoped("zero-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));

    for token in ["cashier-token", "auditor-token", "manager-token"] {
        assert_eq!(
            list_tables_scoped(token.into(), None, app.state())
                .await
                .unwrap()
                .len(),
            1,
            "{token}"
        );
        assert!(
            get_table_scoped(token.into(), created.id.clone(), app.state())
                .await
                .unwrap()
                .is_some(),
            "{token}"
        );
        assert_eq!(
            list_sections_scoped(token.into(), app.state())
                .await
                .unwrap(),
            ["Main"],
            "{token}"
        );
    }
}
/// The two service doors the floor-plan suite never reached: assigning an open
/// sale to a table and releasing it. The tables:assign and tables:close
/// permissions are held by Staff too, which is why the only owner case covered
/// the definition writes and nothing exercised the service pair.
mod service_doors {
    use super::*;

    /// Seed a store-side sale row: tables.active_sale_id carries a FOREIGN KEY to
    /// sales(id), so a phantom id would fail on the constraint rather than on the
    /// door under test.
    fn seed_sale(app: &tauri::App<tauri::test::MockRuntime>, id: &str, status: &str) {
        let state = app.state::<AppState>();
        let conn = state
            .db_manager
            .open_store("store-tables")
            .expect("the store must open");
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
             VALUES (?1, ?2, 0, 'IDR', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            rusqlite::params![id, status],
        )
        .unwrap();
    }

    #[tokio::test]
    async fn assigning_an_order_occupies_the_table_and_refuses_a_second_sale() {
        let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);
        create_table_scoped("owner-token".into(), table("t-assign"), app.state())
            .await
            .expect("create");
        seed_sale(&app, "sale-open", "active");
        seed_sale(&app, "sale-second", "active");

        let assigned = assign_table_order_scoped(
            "owner-token".into(),
            "t-assign".into(),
            "sale-open".into(),
            app.state(),
        )
        .await
        .expect("an owner may assign an order");
        assert_eq!(assigned.status, "occupied");
        assert_eq!(assigned.active_sale_id.as_deref(), Some("sale-open"));

        let second = assign_table_order_scoped(
            "owner-token".into(),
            "t-assign".into(),
            "sale-second".into(),
            app.state(),
        )
        .await;
        assert!(
            second.is_err(),
            "a table already holding a bill must refuse a second sale: {second:?}"
        );

        let listed = list_tables_scoped("owner-token".into(), None, app.state())
            .await
            .expect("list");
        assert_eq!(listed[0].active_sale_id.as_deref(), Some("sale-open"));
    }

    #[tokio::test]
    async fn releasing_an_assigned_table_clears_the_bill_and_frees_it_again() {
        let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);
        create_table_scoped("owner-token".into(), table("t-release"), app.state())
            .await
            .expect("create");
        seed_sale(&app, "sale-release", "active");
        assign_table_order_scoped(
            "owner-token".into(),
            "t-release".into(),
            "sale-release".into(),
            app.state(),
        )
        .await
        .expect("assign");

        let released = release_table_scoped("owner-token".into(), "t-release".into(), app.state())
            .await
            .expect("an owner may release a table");
        assert_eq!(released.status, "cleaning");
        assert!(released.active_sale_id.is_none());

        let free = update_table_status_scoped(
            "owner-token".into(),
            "t-release".into(),
            "available".into(),
            app.state(),
        )
        .await
        .expect("cleaning back to available");
        assert_eq!(free.status, "available");

        let ghost = release_table_scoped("owner-token".into(), "t-ghost".into(), app.state()).await;
        assert!(ghost.is_err(), "a ghost table must refuse: {ghost:?}");
    }

    #[tokio::test]
    async fn the_service_doors_refuse_a_ghost_table_and_an_unknown_status() {
        let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);
        create_table_scoped("owner-token".into(), table("t-refuse"), app.state())
            .await
            .expect("create");
        seed_sale(&app, "sale-ghost", "active");

        let ghost_assign = assign_table_order_scoped(
            "owner-token".into(),
            "t-missing".into(),
            "sale-ghost".into(),
            app.state(),
        )
        .await;
        assert!(
            ghost_assign.is_err(),
            "a ghost table must refuse: {ghost_assign:?}"
        );

        let unknown_status = update_table_status_scoped(
            "owner-token".into(),
            "t-refuse".into(),
            "on-hold".into(),
            app.state(),
        )
        .await;
        assert!(
            unknown_status.is_err(),
            "an unknown status must refuse rather than persist: {unknown_status:?}"
        );

        let listed = list_tables_scoped("owner-token".into(), None, app.state())
            .await
            .expect("list");
        assert_eq!(
            listed[0].status, "available",
            "neither refusal mutated the row"
        );
    }

    /// Assign and release are status transitions (occupied with the
    /// sale link, then cleaning with it cleared), so they must
    /// publish the same `StatusChanged` uplink the status door
    /// publishes -- the desktop twin publishes all three, and a
    /// peer applies the carried status/sale link verbatim. Without
    /// it a tablet seating or freeing a table answered Ok while
    /// every peer floor plan kept the old occupancy until the next
    /// discovery snapshot. The uplink queue is the observable: the
    /// client dials a refused loopback port and never drains it, so
    /// exactly two queued frames leave room for 254 probes in the
    /// 256-deep queue (the `lib_tests` fill technique).
    #[tokio::test]
    async fn assigning_and_releasing_a_table_publish_status_uplinks() {
        let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);
        create_table_scoped("owner-token".into(), table("t-uplink"), app.state())
            .await
            .expect("create");
        seed_sale(&app, "sale-uplink", "active");

        let (handle, _events) = kasirmu_lan::start_lan_client(kasirmu_lan::LanClientConfig {
            server_addr: "127.0.0.1:1".to_string(),
            psk: None,
            noise_static_secret_hex: Some("ab".repeat(32)),
            device_id: Some("tablet-1".to_string()),
            station_ids: vec![],
            want_queue: true,
            want_tables: true,
        });
        crate::install_lan_client_handle(handle.clone());

        let assigned = assign_table_order_scoped(
            "owner-token".into(),
            "t-uplink".into(),
            "sale-uplink".into(),
            app.state(),
        )
        .await;
        let released =
            release_table_scoped("owner-token".into(), "t-uplink".into(), app.state()).await;

        let mut probes_accepted = 0usize;
        while handle.send("probe".to_string()).is_ok() {
            probes_accepted += 1;
        }
        crate::clear_lan_client_handle();
        handle.stop();

        assert_eq!(
            assigned.expect("assign").status,
            "occupied",
            "the assign itself must land"
        );
        assert_eq!(
            released.expect("release").status,
            "cleaning",
            "the release itself must land"
        );
        assert_eq!(
            probes_accepted, 254,
            "assign and release must each queue one status uplink frame"
        );
    }
}

/// Mobile carries no lease tracker (unlike desktop): the claim door
/// broadcasts `LockAcquired` keyed by the table number while the release
/// door only carries the cart/tab id. Publishing the tab id as the
/// release `table_id` matched nothing on a peer (its tracker keys leases
/// by table id), so the lease lingered until TTL and kept raising
/// conflicts after the bill closed. The claim must remember its table
/// key for the release to publish, a foreign terminal must not resolve
/// another terminal's claim, and a poisoned key map must recover rather
/// than wedge both doors for the session (desktop parity, 7eae368e6).
#[tokio::test]
async fn lease_release_resolves_claimed_table_and_recovers_poison() {
    let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);
    let claim = |tab: &str, table: &str| {
        claim_table_lease_scoped(
            "owner-token".into(),
            tab.into(),
            Some(table.into()),
            app.state(),
        )
    };

    // The claim remembers the table key it broadcast under.
    claim("sale-42", "Table 7").await.expect("claim");
    assert_eq!(
        take_lease_table("local-terminal", "sale-42").as_deref(),
        Some("Table 7"),
        "release must be able to resolve the claimed table key"
    );

    // A release resolved through the remembered key clears a peer lease;
    // the old tab-id key cleared nothing.
    claim("sale-43", "Table 8").await.expect("claim");
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut peer = kasirmu_lan::TableLeaseTracker::default();
    peer.try_acquire(
        kasirmu_lan::TableLockAcquired {
            table_id: "Table 8".into(),
            terminal_id: "local-terminal".into(),
            terminal_label: None,
            held_cart_id: Some("sale-43".into()),
            lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
            acquired_at: chrono::Utc::now().to_rfc3339(),
        },
        now_ms,
    )
    .unwrap();
    let released = kasirmu_lan::TableLockReleased {
        table_id: take_lease_table("local-terminal", "sale-43").unwrap_or_else(|| "sale-43".into()),
        terminal_id: "local-terminal".into(),
        released_at: chrono::Utc::now().to_rfc3339(),
    };
    assert!(
        peer.release(&released),
        "a release keyed by the claimed table must clear the peer lease"
    );
    assert!(peer.get_lease("Table 8", now_ms).is_none());

    // The release door itself consumes the remembered key.
    claim("sale-44", "Table 9").await.expect("claim");
    release_table_lease_scoped("owner-token".into(), "sale-44".into(), app.state())
        .await
        .expect("release");
    assert_eq!(
        take_lease_table("local-terminal", "sale-44"),
        None,
        "the release door must consume the remembered key it published"
    );

    // Another terminal cannot resolve (or consume) this claim, and an
    // unknown tab resolves to nothing so the door falls back to the tab
    // id, which is the claim key when no table number was given.
    remember_lease_table("terminal-a", "sale-45", "Table 10");
    assert_eq!(take_lease_table("terminal-b", "sale-45"), None);
    assert_eq!(
        take_lease_table("terminal-a", "sale-45").as_deref(),
        Some("Table 10")
    );
    assert_eq!(take_lease_table("local-terminal", "sale-never"), None);

    // Poison must not wedge the doors: the map holds whole entries
    // written by single insert/remove steps, so recovery is safe.
    let keys = lease_table_keys();
    std::thread::spawn(move || {
        let _guard = keys.lock().unwrap();
        panic!("poison the lease key map");
    })
    .join()
    .ok();
    claim("sale-46", "Table 11")
        .await
        .expect("claim must recover a poisoned lease key map");
    assert_eq!(
        take_lease_table("local-terminal", "sale-46").as_deref(),
        Some("Table 11")
    );
    release_table_lease_scoped("owner-token".into(), "sale-46".into(), app.state())
        .await
        .expect("release must recover a poisoned lease key map");
}

/// The cached terminal identity can hold a legacy provisioning row
/// verbatim after boot (`state::normalize_terminal_id` documents the
/// health flow adopting one untrimmed), while every peer's lease
/// tracker refuses a blank/padded `terminal_id` outright. A claim
/// published under the verbatim cache therefore raises no conflict
/// warning anywhere yet answers Ok — the lease silently does not
/// exist. The doors must publish (and remember) under the normalised
/// identity, falling back to `local-terminal` when the cache is blank.
#[tokio::test]
async fn lease_doors_normalise_cached_terminal_identity() {
    let (app, _temp) = tables_app(&[("owner-token", "user-owner")]);
    let cached = app.state::<AppState>().terminal_id.clone();

    *cached.lock().await = Some("  tablet-7  ".to_string());
    claim_table_lease_scoped(
        "owner-token".into(),
        "sale-lease-norm-1".into(),
        Some("Table 12".into()),
        app.state(),
    )
    .await
    .expect("claim with padded cached identity");
    assert_eq!(
        take_lease_table("tablet-7", "sale-lease-norm-1").as_deref(),
        Some("Table 12"),
        "claim must be remembered under the trimmed terminal identity peers accept"
    );

    *cached.lock().await = Some("   ".to_string());
    claim_table_lease_scoped(
        "owner-token".into(),
        "sale-lease-norm-2".into(),
        Some("Table 13".into()),
        app.state(),
    )
    .await
    .expect("claim with blank cached identity");
    assert_eq!(
        take_lease_table("local-terminal", "sale-lease-norm-2").as_deref(),
        Some("Table 13"),
        "a blank cached identity is absent, so the fallback identity must publish"
    );
}

/// The remembered-key map is bounded, but hitting the bound must not
/// forget every outstanding claim: each forgotten key makes that
/// tab's release publish the tab id instead of the claimed table
/// key, so the peer lease lingers to TTL still raising conflicts.
/// A re-claim of a tab already remembered needs no eviction at all,
/// and a genuinely new claim at the bound evicts at most one entry.
#[test]
fn lease_key_map_at_bound_evicts_at_most_one_claim() {
    lock_lease_table_keys().clear();
    for i in 0..512 {
        remember_lease_table(
            "cap-terminal",
            &format!("cap-tab-{i}"),
            &format!("Table {i}"),
        );
    }
    // Re-claiming a remembered tab updates its key in place.
    remember_lease_table("cap-terminal", "cap-tab-0", "Table 0 moved");
    {
        let keys = lock_lease_table_keys();
        assert_eq!(keys.len(), 512, "re-claim must not grow or clear the map");
        assert_eq!(
            keys.get("cap-terminal\0cap-tab-0").map(String::as_str),
            Some("Table 0 moved")
        );
        assert!(
            keys.contains_key("cap-terminal\0cap-tab-511"),
            "re-claim at the bound must not forget other outstanding claims"
        );
    }
    // A new claim at the bound evicts one entry, never the whole map.
    remember_lease_table("cap-terminal", "cap-tab-512", "Table 512");
    let keys = lock_lease_table_keys();
    assert_eq!(keys.len(), 512, "map stays bounded");
    assert_eq!(
        keys.get("cap-terminal\0cap-tab-512").map(String::as_str),
        Some("Table 512")
    );
    let survivors = (0..512)
        .filter(|i| keys.contains_key(&format!("cap-terminal\0cap-tab-{i}")))
        .count();
    assert!(
        survivors >= 511,
        "one new claim may evict at most one outstanding claim, {survivors} survived"
    );
}
