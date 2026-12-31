#[allow(unused_imports)]
use super::super::user::validate_phc_pin_hash;
use super::*;
#[allow(unused_imports)]
use kasirmu_core::ProductType;
#[allow(unused_imports)]
use rusqlite::{Connection, params};

/// CLI-READ-UNMIGRATED-LANE-SCHEMA-01: an EXISTING SQLite file that is not a
/// kasir.mu store passes the missing-path guard and used to fail on the first
/// table it touched with a raw `no such table: ...` chain (product list,
/// customer get, export-csv, stock-variance, sale get). Every read/lane must
/// name the real problem and the remedy instead — and still write nothing.
#[test]
fn read_lanes_refuse_an_existing_unmigrated_sqlite_file_and_write_nothing() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-unmigrated-lane");
    let path = dir.path().join("foreign.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (7);")
            .unwrap();
    }

    let commands: Vec<Command> = vec![
        Command::Product(ProductArgs {
            action: ProductAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::Category(CategoryArgs {
            action: CategoryAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::Inventory(InventoryArgs {
            action: InventoryAction::Get {
                sku: "SKU-1".to_string(),
            },
        }),
        Command::Sale(SaleArgs {
            action: SaleAction::Get {
                id: "sale-1".to_string(),
            },
        }),
        Command::Customer(CustomerArgs {
            action: CustomerAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::User(UserArgs {
            action: UserAction::List {
                limit: None,
                offset: None,
            },
        }),
        Command::ExportCsv {
            kind: "daily-summary".to_string(),
            from: None,
            to: None,
            output: None,
        },
        Command::Backup {
            output: dir.path().join("b.db").to_string_lossy().into_owned(),
            verify: false,
        },
        Command::Export {
            output: dir
                .path()
                .join("pkg.kasirpkg")
                .to_string_lossy()
                .into_owned(),
            types: "all".to_string(),
            password: "secret".to_string(),
        },
        Command::StockVariance(StockVarianceArgs {
            min_difference: 1,
            limit: 100,
        }),
    ];

    for command in &commands {
        let err = match super::open_for_command(command, path.to_str().unwrap()) {
            Ok(_) => panic!(
                "{} must refuse a foreign SQLite file",
                command_label(command)
            ),
            Err(e) => e,
        };
        let msg = format!("{err:#}");
        assert!(
            msg.contains("not a migrated kasir.mu store") && msg.contains("no settings table"),
            "{}: refusal must name the missing schema: {msg}",
            command_label(command)
        );
        assert!(
            msg.contains(&format!("kasir migrate --db {path:?}"))
                || msg.contains(&format!("kasir migrate --db {}", path.display())),
            "{}: refusal must name the migrate remedy for this path: {msg}",
            command_label(command)
        );
    }

    // The file is still a foreign SQLite file: no kasir table was created and
    // the one row that was there is untouched.
    let conn = Connection::open(&path).unwrap();
    let kasir_tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('settings','products','sales','stock_summary')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kasir_tables, 0);
    let value: i64 = conn.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(value, 7);
}

/// The refusal above must not close the README's `import --dry-run` promise:
/// dry-run reads the package, not the target schema, so it still opens an
/// existing unmigrated file.

#[test]
fn product_create_stores_the_requested_product_type() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_product_create(
        &store,
        "RM-CLI",
        "Nasi Goreng",
        25000,
        "IDR",
        None,
        None,
        Some("restaurant"),
    )
    .expect("a restaurant product must be creatable");

    let p = store.get_product("RM-CLI").unwrap().unwrap();
    assert_eq!(
        p.product.product_type,
        ProductType::Restaurant,
        "the requested product type must be stored, not the retail default"
    );

    // Omitted (or empty) keeps the core default, `retail`.
    run_product_create(&store, "RT-CLI", "Widget", 1500, "USD", None, None, None).unwrap();
    let p = store.get_product("RT-CLI").unwrap().unwrap();
    assert_eq!(p.product.product_type, ProductType::Retail);
}

#[test]
fn product_create_refuses_an_unknown_product_type() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    let err = run_product_create(
        &store,
        "BAD-TYPE",
        "Thing",
        100,
        "USD",
        None,
        None,
        Some("bogus"),
    )
    .expect_err("an unknown product type must be refused, not stored");
    assert!(
        format!("{err:#}").contains("retail, restaurant, service"),
        "the refusal must name the accepted types: {err:#}"
    );
    assert!(
        store.get_product("BAD-TYPE").unwrap().is_none(),
        "a refused create must write no row"
    );
}

#[test]
fn run_product_update_refuses_switching_a_stock_holding_product_to_service() {
    // CLI-PRODUCT-TYPE-SWITCH-STOCK-01 through the CLI door: a retail product
    // that still holds stock must not be turned into a service item (its stock
    // would be frozen and invisible); draining it to zero and switching is the
    // supported path, and the result carries no stock rows.
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    run_product_create(
        &store,
        "SW-STOCK",
        "Stocked",
        1000,
        "USD",
        None,
        None,
        Some("retail"),
    )
    .unwrap();
    run_inventory_adjust(&store, "SW-STOCK", 5).unwrap();

    let err = run_product_update(
        &store,
        "SW-STOCK",
        "Stocked",
        1000,
        None,
        None,
        None,
        Some("service"),
    )
    .unwrap_err();
    let msg = format!("{err:#}");
    assert!(
        msg.contains("non-stock product type") || msg.contains("finished-goods stock"),
        "the refusal must explain why and how to drain first, got: {msg}"
    );
    let p = store.get_product("SW-STOCK").unwrap().unwrap();
    assert_eq!(
        p.product.product_type,
        ProductType::Retail,
        "nothing changed"
    );

    // Drain to zero, then the switch is allowed and leaves no stock rows.
    run_inventory_adjust(&store, "SW-STOCK", -5).unwrap();
    run_product_update(
        &store,
        "SW-STOCK",
        "Stocked",
        1000,
        None,
        None,
        None,
        Some("service"),
    )
    .unwrap();
    let p = store.get_product("SW-STOCK").unwrap().unwrap();
    assert_eq!(p.product.product_type, ProductType::Service);
    assert_eq!(p.stock_qty, None, "a service item must have no stock row");
    assert!(p.is_in_stock(), "a service item is orderable by default");
}

#[test]
fn product_update_changes_and_preserves_the_product_type() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_product_create(
        &store,
        "RM-1",
        "Menu Item",
        15000,
        "IDR",
        None,
        None,
        Some("restaurant"),
    )
    .unwrap();

    // Omitted flag leaves the type alone, like category/barcode/currency.
    run_product_update(
        &store,
        "RM-1",
        "Menu Item v2",
        16000,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    let p = store.get_product("RM-1").unwrap().unwrap();
    assert_eq!(
        p.product.product_type,
        ProductType::Restaurant,
        "an omitted --product-type must not reset the type to retail"
    );

    // Explicit value switches it.
    run_product_update(
        &store,
        "RM-1",
        "Menu Item v2",
        16000,
        None,
        None,
        None,
        Some("service"),
    )
    .unwrap();
    let p = store.get_product("RM-1").unwrap().unwrap();
    assert_eq!(p.product.product_type, ProductType::Service);
}

// ── CLI-DB-EMPTY-PATH-01: an empty or in-memory --db path made the
//    provisioning lanes report success against a database that vanished ──

/// `kasir --db '' migrate` and `kasir --db '' init-db` exit 0 with "migrations
/// up to date" / "database initialised successfully" while creating NO file:
/// SQLite treats an empty filename as a private temporary database, and
/// `:memory:` is the same promise with a different spelling. The status line
/// described a store the operator could never reopen. Both spellings are now
/// refused by `open_db` before any lane runs, with the default path named.
#[test]
fn open_db_refuses_a_path_that_names_no_file() {
    for (path, expected) in [
        ("", "empty database path"),
        (":memory:", ":memory:"),
        ("file::memory:", "file::memory:"),
        ("file:", "file:"),
        // CLI-DB-URI-MEMORY-01: SQLite's URI syntax spells the same vanishing
        // store several ways — `mode=memory`, an empty URI path, a cache-shared
        // in-memory URI, percent-encoded values. Each used to pass the guard
        // and exit 0 with "applied 84 migration(s)" and no file on disk.
        ("file:x.db?mode=memory", "mode=memory"),
        ("file:?cache=shared", "file:"),
        ("file::memory:?cache=shared", "file::memory:"),
        ("file:x.db?mode=mem%6fry", "mode=memory"),
        ("file:x.db?cache=shared&mode=memory", "mode=memory"),
        ("file:x.db?mode=memory&cache=shared", "mode=memory"),
        ("file:%3Amemory%3A", "file:"),
    ] {
        let err = match open_db(path) {
            Ok(_) => panic!("open_db({path:?}) must refuse a non-file path"),
            Err(e) => e,
        };
        assert!(
            err.to_string().contains(expected),
            "message for {path:?} should explain the refusal: {err}"
        );
        assert!(
            err.to_string().contains("var/kasir.db"),
            "message for {path:?} should name a real default: {err}"
        );
    }
}

/// CLI-DB-URI-MEMORY-01: none of the refused URI spellings may create a file,
/// directory or sidecar — the guard runs before `create_dir_all` and before
/// the connection is opened.
#[test]
fn open_db_refuses_uri_memory_paths_without_creating_anything() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-uri-memory");
    let absolute_target = dir.path().join("x.db");
    let cases = [
        format!("file:{}?mode=memory", absolute_target.display()),
        format!("file:{}?mode=mem%6fry", absolute_target.display()),
        "file:?cache=shared".to_string(),
        "file::memory:?cache=shared".to_string(),
    ];
    for uri in &cases {
        let err = open_db(uri);
        assert!(err.is_err(), "{uri} must be refused");
        assert!(
            !absolute_target.exists(),
            "{uri} must not create the database file"
        );
    }
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(
        entries.is_empty(),
        "a refused --db must leave the directory untouched, found: {entries:?}"
    );
}

/// CLI-DB-URI-PARENT-01: for a `file:` URI, the parent directory created must
/// be the database's real parent, not a literal `file:` directory under the
/// working directory. Before the fix `file:/tmp/…/newdir/app.db` failed to
/// open ("unable to open database file") while `create_dir_all` had already
/// built a spurious `file:/tmp/…/newdir` tree in the cwd.
#[test]
fn open_db_creates_the_parent_of_a_file_uri_database() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-uri-parent");
    let target = dir.path().join("nested").join("var").join("app.db");
    let uri = format!("file:{}", target.display());
    let conn = open_db(&uri).unwrap_or_else(|e| panic!("{uri} should open: {e:#}"));
    let main: String = conn
        .query_row("PRAGMA database_list", [], |r| r.get::<_, String>(2))
        .unwrap();
    assert_eq!(
        std::fs::canonicalize(&main).unwrap(),
        std::fs::canonicalize(&target).unwrap(),
        "the URI must open the file at its real path"
    );
    assert!(target.exists(), "the database file must exist on disk");
    assert!(
        !std::path::Path::new("file:").exists(),
        "the parent creation must not leave a literal `file:` directory in the cwd"
    );
}

/// Every provisioning lane goes through `open_db`, so the same refusal reaches
/// each of them before anything is migrated or seeded.
#[test]
fn provisioning_lanes_refuse_an_empty_or_in_memory_db_path() {
    for path in ["", ":memory:"] {
        for command in [
            Command::Migrate(MigrateArgs { check: false }),
            Command::InitDb(InitDbArgs {
                preset: "simple-retail".into(),
            }),
            Command::SeedDemo(SeedDemoArgs {
                retail: true,
                restaurant: false,
                all: false,
                days: 1,
            }),
        ] {
            let err = match super::open_for_command(&command, path) {
                Ok(_) => panic!("{command:?} with --db {path:?} must refuse"),
                Err(e) => e,
            };
            assert!(
                err.to_string().contains("empty database path")
                    || err.to_string().contains(":memory:"),
                "unexpected message for {path:?}: {err}"
            );
        }
    }
}

/// CLI-INVENTORY-OVERFLOW-MESSAGE-01: an overflowing adjustment used to be
/// reported as "adjustment would cause negative stock (previous: …, delta: …)"
/// — the opposite of what an overflowing positive delta does.
#[test]
fn run_inventory_adjust_reports_overflow_not_negative_stock() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let currency = Currency::from_str("USD").unwrap();
    let money = Money {
        minor_units: 500,
        currency,
    };
    store
        .create_product("ADJ-OVF", "Adjustable", money, None, None, 10, None)
        .unwrap();
    // Push the legacy aggregate to i64::MAX directly so the next positive
    // delta overflows checked_add.
    conn.execute(
        "UPDATE inventory SET qty = ?1 WHERE product_id = (SELECT id FROM products WHERE sku = 'ADJ-OVF')",
        rusqlite::params![i64::MAX],
    )
    .unwrap();

    let err = run_inventory_adjust(&store, "ADJ-OVF", i64::MAX)
        .expect_err("an overflowing adjustment must be refused");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("overflow"),
        "the refusal must name overflow, got: {msg}"
    );
    assert!(
        !msg.contains("negative stock"),
        "overflow must not be reported as negative stock, got: {msg}"
    );
}

/// CLI-SALE-STATUS-SPELLINGS-01: one state had three spellings — `sale list`
/// printed `done`, `sale get` printed Debug `Completed`, and the stored/JSON
/// value was `completed` — so copying a printed word back into
/// `update-status` failed. Display uses the stored canonical word everywhere,
/// and `update-status` accepts any case plus the legacy `done` alias.
#[test]
fn run_sale_status_display_is_canonical_and_parsing_accepts_any_case() {
    let conn = setup_in_memory_db();
    seed_active_sale_for_void(&conn);
    let store = make_store(&conn);

    assert_eq!(sale_status_word(SaleStatus::Completed), "completed");
    assert_eq!(sale_status_word(SaleStatus::Active), "active");
    assert_eq!(sale_status_word(SaleStatus::Pending), "pending");
    assert_eq!(sale_status_word(SaleStatus::Voided), "voided");

    // `Completed` (the old Debug spelling) and `done` (the old list spelling)
    // both still parse; the stored status stays canonical.
    run_sale_update_status(&store, "sale-1", "Completed").unwrap();
    let sale = store.get_sale("sale-1").unwrap().unwrap();
    assert_eq!(sale.status, SaleStatus::Completed);
    assert_eq!(sale.status.as_stored_str(), "completed");
}

// ── user update / set-pin ─────────────────────────────────────────

#[test]
fn user_update_keeps_fields_the_operator_omitted() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);

    run_user_update(
        &store,
        &created.id,
        None,
        Some("Shift Lead"),
        None,
        Some(false),
    )
    .unwrap();

    let user = store.get_user(&created.id).unwrap().expect("user exists");
    assert_eq!(user.display_name, "Shift Lead");
    assert_eq!(user.username, "jdoe", "the omitted username must survive");
    assert_eq!(user.role_id, "role-staff", "the omitted role must survive");
    assert!(!user.is_active);
}

#[test]
fn user_update_unknown_user_is_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let error = run_user_update(&store, "user-missing", None, Some("Nope"), None, None)
        .expect_err("a missing user cannot be updated");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::NotFound { .. }));
    assert_eq!(cli.exit_code(), 3);
}

/// CLI-USER-UPDATE-BLANK-USERNAME-01: `user update --username "   "` stored
/// an empty username (the core update path trims but never refuses blank,
/// unlike create), leaving an account no login lookup can name; overlong
/// username/display values likewise bypassed the create bounds. The CLI
/// boundary refuses all three before any write, naming the field.
#[test]
fn user_update_refuses_blank_or_overlong_username_and_display_name() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);
    let long_username = "u".repeat(101);
    let long_display = "d".repeat(256);

    for (username, display_name, field) in [
        (Some("   "), None, "username"),
        (Some(long_username.as_str()), None, "username"),
        (None, Some(long_display.as_str()), "display_name"),
    ] {
        let error = run_user_update(&store, &created.id, username, display_name, None, None)
            .expect_err("a blank/overlong update must be refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        match cli {
            CliError::Validation { field: got, .. } => assert_eq!(got, field),
            other => panic!("expected Validation, got {other:?}"),
        }
        let user = store.get_user(&created.id).unwrap().expect("user exists");
        assert_eq!(user.username, "jdoe", "a refused update writes nothing");
        assert_eq!(user.display_name, "John Doe");
    }
}

/// Mutation survivors: the update bounds are `> 100` / `> 255`, so values
/// exactly at the create bounds are accepted. Only overlong values were
/// pinned, so `>=` mutants refusing the boundary itself survived.
#[test]
fn user_update_accepts_username_and_display_name_at_the_length_bounds() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);
    let username = "u".repeat(100);
    let display_name = "d".repeat(255);

    run_user_update(
        &store,
        &created.id,
        Some(&username),
        Some(&display_name),
        None,
        None,
    )
    .unwrap();

    let user = store.get_user(&created.id).unwrap().expect("user exists");
    assert_eq!(user.username, username);
    assert_eq!(user.display_name, display_name);
}

/// Mutation survivor: renaming onto another user's username is a conflict
/// (exit 5), matching create. The pre-check guard was only exercised by
/// renames to free names, so inverting it (`==` for `!=`) skipped the
/// check exactly when it mattered and let the raw UNIQUE fault surface.
#[test]
fn user_update_rename_onto_another_user_is_a_conflict() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);
    let other = store
        .create_user(
            "asmith",
            &kasirmu_core::auth::hash_pin("4321").unwrap(),
            "Ann Smith",
            "role-staff",
        )
        .expect("create the second user");

    // Case/whitespace variants normalise onto the taken name.
    let error = run_user_update(&store, &created.id, Some("  ASmith "), None, None, None)
        .expect_err("renaming onto a taken username must be refused");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Conflict { .. }), "got {cli:?}");
    assert_eq!(cli.exit_code(), 5);
    assert_eq!(
        store.get_user(&created.id).unwrap().unwrap().username,
        "jdoe",
        "a refused rename writes nothing"
    );
    assert_eq!(
        store.get_user(&other.id).unwrap().unwrap().username,
        "asmith"
    );

    // Keeping one's own name (any case) is not a collision.
    run_user_update(&store, &created.id, Some("JDoe"), None, None, None).unwrap();
    assert_eq!(
        store.get_user(&created.id).unwrap().unwrap().username,
        "jdoe"
    );
}

#[test]
fn user_set_pin_stores_a_verifiable_hash_and_never_the_plaintext() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);
    let before = store.get_user(&created.id).unwrap().unwrap().pin_hash;

    run_user_set_pin(&store, &created.id, "9999").unwrap();

    let after = store.get_user(&created.id).unwrap().unwrap().pin_hash;
    assert_ne!(before, after, "the stored hash must change");
    assert!(!after.contains("9999"), "the PIN must not be stored raw");
    assert!(kasirmu_core::auth::verify_pin("9999", &after).unwrap());
    assert!(!kasirmu_core::auth::verify_pin("4321", &after).unwrap());
}

/// CLI-USER-CREATE-VALIDATION-FIELD-01: `user create` rewrote every core
/// validation refusal to field `role_id`, so a blank username or display
/// name was reported to `--format json` consumers as a role problem. The
/// core field must survive; only a genuine role refusal names `role_id`.
#[test]
fn user_create_validation_refusal_names_the_field_that_failed() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("4321").unwrap();

    for (username, display_name, role_id, field) in [
        ("   ", "Bob", "role-staff", "username"),
        ("bob", "   ", "role-staff", "display_name"),
        ("bob", "Bob", "role-nope", "role_id"),
    ] {
        let error = run_user_create(&store, username, &hash, display_name, role_id)
            .expect_err("an invalid create must be refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        match cli {
            CliError::Validation { field: got, .. } => {
                assert_eq!(got, field, "the refusal must name the failing field")
            }
            other => panic!("expected Validation, got {other:?}"),
        }
    }
    assert!(
        store.list_users().unwrap().is_empty(),
        "no refused create may store a user"
    );
}

#[test]
fn user_set_pin_refuses_a_pin_outside_the_length_bounds() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);

    let error = run_user_set_pin(&store, &created.id, "123").expect_err("too short");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "pin", .. }));
    assert_eq!(cli.exit_code(), 4);

    // Mutation survivor: the 64-character ceiling is inclusive. A 65-char
    // PIN is refused and writes nothing; exactly 64 is accepted.
    let before = store.get_user(&created.id).unwrap().unwrap().pin_hash;
    let error = run_user_set_pin(&store, &created.id, &"7".repeat(65)).expect_err("too long");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "pin", .. }));
    assert_eq!(cli.exit_code(), 4);
    assert_eq!(
        store.get_user(&created.id).unwrap().unwrap().pin_hash,
        before,
        "a refused PIN writes nothing"
    );

    let pin64 = "7".repeat(64);
    run_user_set_pin(&store, &created.id, &pin64).unwrap();
    let after = store.get_user(&created.id).unwrap().unwrap().pin_hash;
    assert!(kasirmu_core::auth::verify_pin(&pin64, &after).unwrap());
}

/// The clap dispatcher itself: every `user` arm must reach its handler.
/// A swapped arm (update routed to set-pin, say) would otherwise only
/// surface in the black-box binary.
#[test]
fn user_dispatcher_routes_every_action_to_the_store() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("4321").unwrap();

    run_user(
        &conn,
        UserArgs {
            action: UserAction::Create {
                username: "jdoe".into(),
                pin_hash: hash,
                display_name: "John Doe".into(),
                role_id: "role-staff".into(),
            },
        },
    )
    .unwrap();
    let created = store
        .get_user_by_username("jdoe")
        .unwrap()
        .expect("create arm stored the user");

    run_user(
        &conn,
        UserArgs {
            action: UserAction::List {
                limit: Some(10),
                offset: Some(0),
            },
        },
    )
    .unwrap();
    run_user(
        &conn,
        UserArgs {
            action: UserAction::Get {
                id: created.id.clone(),
            },
        },
    )
    .unwrap();
    run_user(
        &conn,
        UserArgs {
            action: UserAction::Update {
                id: created.id.clone(),
                username: None,
                display_name: Some("Shift Lead".into()),
                role_id: None,
                active: Some(false),
            },
        },
    )
    .unwrap();
    run_user(
        &conn,
        UserArgs {
            action: UserAction::SetPin {
                id: created.id.clone(),
                pin: "9999".into(),
            },
        },
    )
    .unwrap();

    let user = store.get_user(&created.id).unwrap().expect("user exists");
    assert_eq!(user.display_name, "Shift Lead");
    assert!(!user.is_active);
    assert!(kasirmu_core::auth::verify_pin("9999", &user.pin_hash).unwrap());
}

/// A full page is cut with a continuation hint, an exact page is not, and
/// out-of-bounds paging values are typed validation refusals — never a
/// silent unpaged dump.
#[test]
fn user_list_truncates_a_full_page_and_refuses_bad_bounds() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let first = make_user(&store);
    store
        .create_user(
            "asmith",
            &kasirmu_core::auth::hash_pin("4321").unwrap(),
            "Ann Smith",
            "role-staff",
        )
        .unwrap();
    // Deactivate one so the text renderer's inactive arm runs too.
    run_user_update(&store, &first.id, None, None, None, Some(false)).unwrap();
    run_user_get(&store, &first.id).unwrap();

    run_user_list(&store, Some(1), Some(0)).unwrap();
    run_user_list(&store, Some(2), Some(0)).unwrap();
    run_user_list(&store, None, Some(99)).unwrap();

    for (limit, offset, field) in [
        (Some(0), None, "limit"),
        (Some(1001), None, "limit"),
        (None, Some(-1), "offset"),
    ] {
        let error = run_user_list(&store, limit, offset).expect_err("bad bounds refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        match cli {
            CliError::Validation { field: got, .. } => assert_eq!(got, field),
            other => panic!("expected Validation, got {other:?}"),
        }
    }
}

/// CLI-USER-UPDATE-DUPLICATE-USERNAME-01: duplicate usernames are conflicts
/// (exit 5) on both create and update —
/// never a raw database runtime error — and a refused update changes
/// nothing. Case/whitespace variants collide after normalisation.
#[test]
fn user_create_and_update_duplicate_username_is_a_conflict() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let first = make_user(&store);
    let second = store
        .create_user(
            "asmith",
            &kasirmu_core::auth::hash_pin("4321").unwrap(),
            "Ann Smith",
            "role-staff",
        )
        .unwrap();
    let hash = kasirmu_core::auth::hash_pin("4321").unwrap();

    let error = run_user_create(&store, " JDOE ", &hash, "Copy", "role-staff")
        .expect_err("duplicate create refused");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Conflict { .. }), "got {cli:?}");
    assert_eq!(cli.exit_code(), 5);

    let error = run_user_update(&store, &second.id, Some("JDoe"), None, None, None)
        .expect_err("duplicate update refused");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Conflict { .. }), "got {cli:?}");
    assert_eq!(cli.exit_code(), 5);
    assert_eq!(
        store.get_user(&second.id).unwrap().unwrap().username,
        "asmith",
        "a refused rename writes nothing"
    );
    assert_eq!(store.get_user(&first.id).unwrap().unwrap().username, "jdoe");
}

/// Updating to a role that does not exist is a typed validation refusal
/// naming `role_id`, and the stored row is untouched.
#[test]
fn user_update_unknown_role_is_a_validation_refusal() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);

    let error = run_user_update(&store, &created.id, None, None, Some("role-nope"), None)
        .expect_err("unknown role refused");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    match cli {
        CliError::Validation { field, message } => {
            assert_eq!(field, "role_id");
            assert!(message.contains("role-nope"), "{message}");
        }
        other => panic!("expected Validation, got {other:?}"),
    }
    assert_eq!(
        store.get_user(&created.id).unwrap().unwrap().role_id,
        "role-staff"
    );
}

/// Set-pin bounds are on the trimmed PIN: surrounding whitespace is not
/// part of the credential, a whitespace-only PIN is too short, 65 chars
/// is too long, and an unknown id is not-found (exit 3) — with the stored
/// hash untouched by every refusal.
#[test]
fn user_set_pin_trims_and_refuses_out_of_bounds_and_unknown() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);

    run_user_set_pin(&store, &created.id, " 9999 ").unwrap();
    let hash = store.get_user(&created.id).unwrap().unwrap().pin_hash;
    assert!(kasirmu_core::auth::verify_pin("9999", &hash).unwrap());
    assert!(!kasirmu_core::auth::verify_pin(" 9999 ", &hash).unwrap());

    for pin in ["    ".to_string(), "9".repeat(65)] {
        let error = run_user_set_pin(&store, &created.id, &pin).expect_err("refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        assert!(matches!(cli, CliError::Validation { field: "pin", .. }));
    }
    assert_eq!(
        store.get_user(&created.id).unwrap().unwrap().pin_hash,
        hash,
        "refusals leave the stored hash untouched"
    );

    let error = run_user_set_pin(&store, "user-missing", "9999").expect_err("unknown id");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::NotFound { .. }), "got {cli:?}");
    assert_eq!(cli.exit_code(), 3);
}

/// The JSON DTO is the credential boundary: serialising it can never carry
/// `pin_hash`, even though the core `User` row holds one.
#[test]
fn user_json_dto_never_serialises_the_pin_hash() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let created = make_user(&store);

    let value = serde_json::to_value(UserJson::from(&created)).unwrap();
    let object = value.as_object().expect("a JSON object");
    assert!(!object.contains_key("pin_hash"));
    assert_eq!(object["username"], "jdoe");
    assert_eq!(object["is_active"], true);
}

// ── settings lane ─────────────────────────────────────────────────

use super::settings::{run_get, run_list as settings_list, run_set, validate_setting};
use kasirmu_core::settings::Settings;

#[test]
fn settings_set_and_get_round_trip() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_set(&store, "store.name", "  Warung Test  ").unwrap();
    assert_eq!(
        Settings::get(&conn, "store.name").unwrap().as_deref(),
        Some("Warung Test"),
        "store.name is trimmed at the boundary"
    );
    run_get(&store, "store.name").unwrap();
}

#[test]
fn settings_set_upper_cases_the_currency_code() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    run_set(&store, "currency.default", "usd").unwrap();
    assert_eq!(
        Settings::get(&conn, "currency.default").unwrap().as_deref(),
        Some("USD")
    );

    let error = run_set(&store, "currency.default", "us").expect_err("two letters");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "value", .. }));
}

#[test]
fn settings_set_refuses_unknown_and_credential_keys() {
    let error = validate_setting("store.nmae", "x").expect_err("typo key");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    match cli {
        CliError::Validation {
            field: "key",
            message,
        } => {
            assert!(message.contains("unsupported setting"));
            assert!(message.contains("store.name"));
        }
        other => panic!("expected a key validation error, got {other:?}"),
    }

    let error = validate_setting(kasirmu_core::settings::keys::SYNC_API_KEY, "sk-live")
        .expect_err("credential key");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    match cli {
        CliError::Validation {
            field: "key",
            message,
        } => {
            assert!(message.contains("credential"));
        }
        other => panic!("expected a credential refusal, got {other:?}"),
    }
}

#[test]
fn settings_get_refuses_a_credential_key() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    Settings::set(&conn, kasirmu_core::settings::keys::SYNC_API_KEY, "secret").unwrap();

    let error = run_get(&store, kasirmu_core::settings::keys::SYNC_API_KEY)
        .expect_err("credentials are not readable");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "key", .. }));
    assert_eq!(cli.exit_code(), 4);
}

#[test]
fn settings_get_missing_is_not_found() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    let error = run_get(&store, "store.name").expect_err("nothing stored yet");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(
        cli,
        CliError::NotFound {
            entity: "setting",
            ..
        }
    ));
    assert_eq!(cli.exit_code(), 3);
}

/// A blank store name would blank every receipt header, and a currency
/// code with a digit in it is not an ISO code: both are refused as value
/// errors before anything is written, not stored and discovered later.
#[test]
fn settings_validate_refuses_blank_store_name_and_non_letter_currency() {
    for (key, value) in [
        ("store.name", "   "),
        ("store.name", ""),
        ("currency.default", "U1D"),
        ("currency.default", "US$"),
    ] {
        let error = validate_setting(key, value).expect_err("an unusable value must be refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        assert!(
            matches!(cli, CliError::Validation { field: "value", .. }),
            "{key}={value:?} must be a value refusal: {cli}"
        );
    }
}

/// Free-text editable keys are trimmed at the boundary and may be cleared
/// outright (an empty footer/address is a legitimate operator choice,
/// unlike an empty store name); the currency code is trimmed before the
/// upper-casing the store applies.
#[test]
fn settings_validate_trims_free_text_keys_and_allows_clearing_them() {
    assert_eq!(
        validate_setting("store.address", "  Jl. Merdeka 1  ").unwrap(),
        "Jl. Merdeka 1"
    );
    assert_eq!(validate_setting("receipt.footer", "   ").unwrap(), "");
    assert_eq!(
        validate_setting("currency.default", " idr ").unwrap(),
        "IDR"
    );
}

/// Listing a store with no settings rows is a clean answer, not an error,
/// and a key pasted with surrounding whitespace still reaches the
/// allow-list instead of creating a padded typo row.
#[test]
fn settings_list_empty_table_and_padded_key_round_trip() {
    let conn = setup_in_memory_db();
    conn.execute("DELETE FROM settings", []).unwrap();
    let store = make_store(&conn);
    settings_list(&store).unwrap();

    run_set(&store, " store.name ", " Warung Padded ").unwrap();
    assert_eq!(
        Settings::get(&conn, "store.name").unwrap().as_deref(),
        Some("Warung Padded")
    );
    settings_list(&store).unwrap();
}

// ── audit lane ────────────────────────────────────────────────────

use super::audit::{AuditJson, run_list as audit_list};

#[test]
fn audit_list_pages_without_error() {
    let conn = setup_in_memory_db();
    seed_audit_rows(&conn);
    let store = make_store(&conn);
    audit_list(&store, Some(2), Some(2), None, None, None, None, None).unwrap();
    audit_list(
        &store,
        None,
        None,
        Some("2025-01-01T12:03:00Z"),
        None,
        Some("user-1"),
        Some("product"),
        None,
    )
    .unwrap();
}

#[test]
fn audit_list_validates_each_filter() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);

    for (limit, offset, since, outcome, field) in [
        (Some(0), None, None, None, "limit"),
        (Some(201), None, None, None, "limit"),
        (None, Some(-1), None, None, "offset"),
        (None, None, Some("yesterday"), None, "since"),
        (None, None, None, Some("ok"), "outcome"),
    ] {
        let error = audit_list(&store, limit, offset, since, None, None, None, outcome)
            .expect_err("an invalid filter must be refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        match cli {
            CliError::Validation { field: got, .. } => assert_eq!(got, field),
            other => panic!("expected validation for {field}, got {other:?}"),
        }
    }
}

/// An empty audit log lists cleanly, and a page that fills exactly to the
/// limit probes one row past it and reports truncation instead of
/// silently presenting a partial page as the whole log. The page-size
/// ceiling itself is accepted.
#[test]
fn audit_list_empty_and_truncated_pages_are_ok() {
    let conn = setup_in_memory_db();
    let store = make_store(&conn);
    audit_list(&store, None, None, None, None, None, None, None).unwrap();

    seed_audit_rows(&conn);
    // 4 rows, limit 2: the probe row exists, so the truncation branch runs.
    audit_list(&store, Some(2), Some(0), None, None, None, None, None).unwrap();
    // The ceiling and the last single-row page are both in bounds.
    audit_list(&store, Some(200), Some(0), None, None, None, None, None).unwrap();
    audit_list(&store, Some(1), Some(3), None, None, None, None, None).unwrap();
}

/// Blank filter values mean "no filter" (a shell variable that expanded to
/// nothing must not become a window matching zero rows), while a malformed
/// `--until` is refused naming `until`, and the outcome vocabulary stays
/// the exact lowercase pair the table writes.
#[test]
fn audit_list_blank_filters_mean_unfiltered_and_until_is_named() {
    let conn = setup_in_memory_db();
    seed_audit_rows(&conn);
    let store = make_store(&conn);
    audit_list(
        &store,
        None,
        None,
        Some("  "),
        Some(""),
        None,
        None,
        Some(" "),
    )
    .unwrap();

    for (until, outcome, field) in [
        (Some("tomorrow"), None, "until"),
        (None, Some("SUCCESS"), "outcome"),
    ] {
        let error = audit_list(&store, None, None, None, until, None, None, outcome)
            .expect_err("an invalid filter must be refused");
        let cli = error.downcast::<CliError>().expect("typed CliError");
        match cli {
            CliError::Validation { field: got, .. } => assert_eq!(got, field),
            other => panic!("expected validation for {field}, got {other:?}"),
        }
    }
}

/// System-initiated rows carry no target, and older rows may carry only
/// half of one: every combination renders instead of panicking or
/// dropping the row.
#[test]
fn audit_list_renders_rows_with_partial_or_missing_targets() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at) VALUES
            ('aud-t1', 'system', 'system.boot', 'terminal', NULL, '{}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-t2', 'system', 'system.boot', NULL, 'term-1', '{}', 'success', '2025-01-01T12:01:00.000Z'),
            ('aud-t3', 'system', 'system.boot', NULL, NULL, '{}', 'success', '2025-01-01T12:02:00.000Z');",
    )
    .unwrap();
    let store = make_store(&conn);
    audit_list(&store, None, None, None, None, None, None, None).unwrap();
}

/// The details column is TEXT holding JSON; a hand-edited or corrupt row
/// must still be printable in JSON mode, as the raw string, while a valid
/// document is re-emitted parsed and null targets stay null.
#[test]
fn audit_json_details_fall_back_to_raw_string_when_not_json() {
    let entry = |details: &str| kasirmu_core::AuditEntry {
        id: "aud-x".to_string(),
        user_id: "system".to_string(),
        action: "system.boot".to_string(),
        target_type: None,
        target_id: None,
        details: details.to_string(),
        outcome: "success".to_string(),
        created_at: "2025-01-01T12:00:00.000Z".to_string(),
    };

    let corrupt = serde_json::to_value(AuditJson::from(&entry("not-json{"))).unwrap();
    assert_eq!(corrupt["details"], "not-json{");
    assert!(corrupt["target_type"].is_null());
    assert!(corrupt["target_id"].is_null());

    let valid = serde_json::to_value(AuditJson::from(&entry("{\"total\":1000}"))).unwrap();
    assert_eq!(valid["details"]["total"], 1000);
}

// ── export-csv window ─────────────────────────────────────────────

#[test]
fn export_csv_window_rejects_lone_and_inverted_bounds() {
    let conn = setup_in_memory_db();

    let lone = super::run_export_window(&conn, "daily-summary", Some("2026-01-01"), None, None)
        .expect_err("a lone bound must be refused");
    let cli = lone.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "from", .. }));

    let inverted = super::run_export_window(
        &conn,
        "daily-summary",
        Some("2026-01-02"),
        Some("2026-01-01"),
        None,
    )
    .expect_err("from after to must be refused");
    let cli = inverted.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "from", .. }));

    let malformed = super::run_export_window(
        &conn,
        "daily-summary",
        Some("01/02/2026"),
        Some("2026-01-03"),
        None,
    )
    .expect_err("non-ISO dates must be refused");
    let cli = malformed.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "from", .. }));
}

#[test]
fn export_csv_window_writes_the_requested_file_with_a_header() {
    let conn = setup_in_memory_db();
    let dir = kasirmu_test_support::ScratchDir::new("kasir-export-window");
    let path = dir.path().join("report.csv");
    let path_text = path.to_str().unwrap();

    super::run_export_window(
        &conn,
        "sales-by-hour",
        Some("2000-01-01"),
        Some("2000-01-02"),
        Some(path_text),
    )
    .unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written, "hour,currency,total_minor,sale_count\n");
}

/// The remaining bound refusals: a lone `--to` is refused like a lone
/// `--from`, and a malformed `--to` names the `to` field (not `from`), so
/// an operator fixing the command line is pointed at the right flag.
#[test]
fn export_csv_window_rejects_a_lone_to_and_a_malformed_to() {
    let conn = setup_in_memory_db();

    let lone = super::run_export_window(&conn, "daily-summary", None, Some("2026-01-02"), None)
        .expect_err("a lone --to must be refused");
    let cli = lone.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "from", .. }));

    let malformed = super::run_export_window(
        &conn,
        "daily-summary",
        Some("2026-01-01"),
        Some("2026-02-30"),
        None,
    )
    .expect_err("a nonexistent calendar date must be refused");
    let cli = malformed.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "to", .. }));
    assert_eq!(cli.exit_code(), 4);
}

/// Equal bounds are a valid one-day inclusive window: a completed sale on
/// that date is in the daily-summary file, a sale the day after is not.
#[test]
fn export_csv_window_equal_bounds_include_that_day_only() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
         VALUES ('sale-in', 'u1', 'completed', 1150, 'cash', 'USD', 1, 1150, 0,
                 '2026-01-01T10:00:00.000Z', '2026-01-01T10:00:00.000Z'),
                ('sale-out', 'u1', 'completed', 2200, 'cash', 'USD', 1, 2200, 0,
                 '2026-01-02T10:00:00.000Z', '2026-01-02T10:00:00.000Z');",
    )
    .unwrap();
    let dir = kasirmu_test_support::ScratchDir::new("kasir-export-equal-bounds");
    let path = dir.path().join("report.csv");

    super::run_export_window(
        &conn,
        "daily-summary",
        Some("2026-01-01"),
        Some("2026-01-01"),
        Some(path.to_str().unwrap()),
    )
    .unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.starts_with("sale_id,total_minor,currency,line_count,status,created_at\n"),
        "header first: {written}"
    );
    assert!(
        written.contains("sale-in"),
        "the day itself is in: {written}"
    );
    assert!(
        !written.contains("sale-out"),
        "the next day is out: {written}"
    );
}

/// An asymmetric window through the command lane itself: the populated
/// between-window pin calls `render_export_csv_between` directly, and the
/// equal-bounds pin cannot tell the bounds apart, so a bounds swap inside
/// `validate_window` (exporting the empty reversed range) survived mutation
/// testing. Padded bounds are accepted the same way — the trim is part of
/// the command contract, not an accident.
#[test]
fn export_csv_window_asymmetric_bounds_are_honoured_in_order() {
    let conn = setup_in_memory_db();
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
         VALUES ('sale-in', 'u1', 'completed', 1150, 'cash', 'USD', 1, 1150, 0,
                 '2026-01-01T10:00:00.000Z', '2026-01-01T10:00:00.000Z'),
                ('sale-out', 'u1', 'completed', 2200, 'cash', 'USD', 1, 2200, 0,
                 '2026-01-03T10:00:00.000Z', '2026-01-03T10:00:00.000Z');",
    )
    .unwrap();
    let dir = kasirmu_test_support::ScratchDir::new("kasir-export-asymmetric-window");
    let path = dir.path().join("report.csv");

    super::run_export_window(
        &conn,
        "daily-summary",
        Some(" 2026-01-01 "),
        Some(" 2026-01-02 "),
        Some(path.to_str().unwrap()),
    )
    .expect("padded asymmetric bounds are a valid window");

    let written = std::fs::read_to_string(&path).unwrap();
    assert!(
        written.contains("sale-in"),
        "the sale inside the window is reported: {written}"
    );
    assert!(
        !written.contains("sale-out"),
        "the sale after the window is not: {written}"
    );
}

/// `--output` without a window writes today's report to the file (header
/// included) instead of stdout, creating a missing parent directory.
#[test]
fn export_csv_output_without_a_window_writes_todays_file() {
    let conn = setup_in_memory_db();
    let dir = kasirmu_test_support::ScratchDir::new("kasir-export-output-only");
    let path = dir.path().join("nested").join("today.csv");

    super::run_export_window(
        &conn,
        "sales-by-hour",
        None,
        None,
        Some(path.to_str().unwrap()),
    )
    .unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written, "hour,currency,total_minor,sale_count\n");
}

#[test]
fn export_csv_unknown_kind_is_a_validation_error() {
    let conn = setup_in_memory_db();
    let error = super::run_export_window(
        &conn,
        "bogus-kind",
        Some("2026-01-01"),
        Some("2026-01-02"),
        None,
    )
    .expect_err("an unknown kind must be refused");
    let cli = error.downcast::<CliError>().expect("typed CliError");
    assert!(matches!(cli, CliError::Validation { field: "kind", .. }));
    assert_eq!(cli.exit_code(), 4);
}

// ── CLI-DB-BLANK-PATH-01: a whitespace-only --db created a blank-named file ──

/// The empty-path guard refused `""` but not `"   "`: a blank `--db`
/// (an unset shell variable padded with spaces, a copied value with
/// only whitespace) provisioned a real database file whose name is
/// spaces — invisible in listings and unfindable for the operator who
/// meant to name a store. A whitespace-only path, a whitespace-only
/// final component, and their `file:` URI spelling are the same blank
/// input and must refuse before anything is created.
#[test]
fn open_db_refuses_a_blank_whitespace_db_path_without_creating_anything() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-blank-db");
    let blank_file = dir.path().join("   ");
    let cases = [
        "   ".to_string(),
        "\t".to_string(),
        blank_file.display().to_string(),
        format!("file:{}/%20%20", dir.path().display()),
    ];
    for path in &cases {
        let err = match open_db(path) {
            Ok(_) => panic!("open_db({path:?}) must refuse a blank database path"),
            Err(e) => e,
        };
        assert!(
            err.to_string().contains("blank"),
            "message for {path:?} should name the blank path: {err}"
        );
        assert!(
            err.to_string().contains("var/kasir.db"),
            "message for {path:?} should name a real default: {err}"
        );
    }
    assert!(
        !blank_file.exists(),
        "a refused blank --db must not create the blank-named file"
    );
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(
        entries.is_empty(),
        "a refused blank --db must leave the directory untouched, found: {entries:?}"
    );
}

// ── rekey dispatch guard: rotation never provisions its store ──

/// `rekey` is a write lane routed through `open_store_for_rekey`, not
/// the provisioning `open_db`: a mistyped `--db` must refuse before
/// anything is created, because rotating a just-created empty file
/// would report a successful rotation of nothing. An existing file
/// opens through the same dispatch.
#[test]
fn rekey_dispatch_refuses_a_missing_store_without_creating_it() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-cli-rekey-guard");
    let missing = dir.path().join("typo.db");
    let command = Command::Rekey(RekeyArgs { confirm: true });

    let err = match super::open_for_command(&command, missing.to_str().unwrap()) {
        Ok(_) => panic!("rekey must refuse a store it would have to create"),
        Err(e) => e,
    };
    assert!(
        err.to_string()
            .contains("never opens a store it would have to create"),
        "the refusal must name the guard: {err}"
    );
    assert!(
        err.to_string().contains("typo.db"),
        "the refusal must name the path: {err}"
    );
    assert!(!missing.exists(), "a refused rekey must create no file");
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(
        entries.is_empty(),
        "a refused rekey must leave no sidecars, found: {entries:?}"
    );

    // The same dispatch opens an existing store file.
    let existing = dir.path().join("store.db");
    std::fs::write(&existing, b"").unwrap();
    let conn = super::open_for_command(&command, existing.to_str().unwrap())
        .expect("rekey dispatch must open an existing store");
    let foreign_keys: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(foreign_keys, 1, "the opened store carries CLI pragmas");
}
