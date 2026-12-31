//! Unit tests for the category command bodies (Wave-A test relocation: moved
//! out of `apps/desktop-client/src/commands/categories_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `categories.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs, `run_list_categories` and the scoped
//! operations exactly as the desktop sibling module did.
//!
//! Harness mapping: the desktop file built a Tauri mock app over
//! `AppState::for_test_with_conn` and reassigned `db_manager` to a
//! `tempfile::tempdir()`; here `TestBridge::new().with_conn(conn)` supplies the
//! same shape headlessly, and the harness's own unique store directory stands
//! in for the temp dir (so `tempfile` is not needed). Sessions are seeded
//! through `TestBridge::sessions()`, the shared `Arc` the context reads.
//! `AppError::` maps 1:1 onto `BridgeError::` with the message text unchanged.

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::session::SessionContext;

// ── CategoryDto ─────────────────────────────────────────────────────

#[test]
fn category_dto_debug() {
    let dto = CategoryDto {
        id: "cat1".into(),
        name: "Drinks".into(),
        colour: "#06b6d4".into(),
        icon: "coffee".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Drinks"));
    assert!(d.contains("#06b6d4"));
}

#[test]
fn category_dto_serialize() {
    let dto = CategoryDto {
        id: "cat2".into(),
        name: "Bakery".into(),
        colour: "#f59e0b".into(),
        icon: String::default(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "Bakery");
    assert_eq!(json["icon"], "");
}

// ── CreateCategoryArgs ──────────────────────────────────────────────

#[test]
fn create_category_args_deserialize() {
    let json = r##"{"id":"cat-drinks","name":"Drinks","colour":"#06b6d4","icon":"coffee"}"##;
    let args: CreateCategoryArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "cat-drinks");
    assert_eq!(args.name, "Drinks");
}

#[test]
fn create_category_args_debug() {
    let args = CreateCategoryArgs {
        id: "c".into(),
        name: "N".into(),
        colour: "#fff".into(),
        icon: "".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains('N'));
}

// ── CreateCategoryResult ────────────────────────────────────────────

#[test]
fn create_category_result_debug() {
    let result = CreateCategoryResult { id: "cat-1".into() };
    let d = format!("{result:?}");
    assert!(d.contains("cat-1"));
}

#[test]
fn create_category_result_serialize() {
    let result = CreateCategoryResult { id: "cat-2".into() };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["id"], "cat-2");
}

// ── UpdateCategoryArgs ──────────────────────────────────────────────

#[test]
fn update_category_args_deserialize() {
    let json = r##"{"id":"cat-1","name":"Updated","colour":"#111","icon":"cup"}"##;
    let args: UpdateCategoryArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Updated");
    assert_eq!(args.icon, "cup");
}

#[test]
fn update_category_args_debug() {
    let args = UpdateCategoryArgs {
        id: "x".into(),
        name: "Y".into(),
        colour: "#000".into(),
        icon: "".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains('Y'));
}

// ── UpdateCategoryResult ────────────────────────────────────────────

#[test]
fn update_category_result_serialize() {
    let result = UpdateCategoryResult { id: "cat-3".into() };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["id"], "cat-3");
}

// ── DeleteCategoryArgs ──────────────────────────────────────────────

#[test]
fn delete_category_args_deserialize() {
    let json = r#"{"id":"cat-del"}"#;
    let args: DeleteCategoryArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "cat-del");
}

#[test]
fn delete_category_args_debug() {
    let args = DeleteCategoryArgs { id: "x".into() };
    let d = format!("{args:?}");
    assert!(d.contains('x'));
}

// ── Scoped-command permission + isolation (CAT-01) ─────────────────

/// Seed the GLOBAL identity DB with an owner user (all permissions).
fn seed_owner_user(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn create_args(id: &str) -> CreateCategoryArgs {
    CreateCategoryArgs {
        id: id.into(),
        name: format!("Category {id}"),
        colour: "#06b6d4".into(),
        icon: "coffee".into(),
    }
}

#[tokio::test]
async fn scoped_category_command_rejects_invalid_session() {
    let bridge = TestBridge::new();

    let result = create_scoped(&bridge.ctx(), "missing-token", &create_args("c")).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_category_command_denies_user_without_permission() {
    // A narrow custom role (no products:* grants) — the new role-staff
    // preset includes products:create/update/delete, so a limited user
    // must use a custom role instead (0048 retirement sweep).
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();

    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "cashier-token".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-cashier".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = create_scoped(&bridge.ctx(), "cashier-token", &create_args("c")).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_category_write_command_targets_only_the_session_store() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);

    let bridge = TestBridge::new().with_conn(conn);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        bridge.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    // Create a category ONLY in store A's database.
    create_scoped(&bridge.ctx(), "store-a-token", &create_args("cat-a"))
        .await
        .unwrap();

    let store_a = list_scoped(&bridge.ctx(), "store-a-token").await.unwrap();
    let store_b = list_scoped(&bridge.ctx(), "store-b-token").await.unwrap();
    assert_eq!(store_a.len(), 1);
    assert_eq!(store_a[0].id, "cat-a");
    assert!(
        store_b.is_empty(),
        "store B must not see store A category data"
    );
}

// ── Slice 6: DTO validation sweep ───────────────────────────────────

fn slice6_owner_bridge() -> TestBridge {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "owner-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

#[tokio::test]
async fn slice6_create_category_scoped_refuses_blank_and_bad_colour() {
    let bridge = slice6_owner_bridge();
    create_scoped(&bridge.ctx(), "owner-token", &create_args("cat-s6-ok"))
        .await
        .expect("valid category must land");

    let mut cases: Vec<(&str, CreateCategoryArgs)> = Vec::new();
    let mut a = create_args("");
    a.name = "Blank id".into();
    cases.push(("blank id", a));
    let mut a = create_args("cat-s6-blank-name");
    a.name = "   ".into();
    cases.push(("blank name", a));
    for (label, colour) in [
        ("blank colour", ""),
        ("named colour", "red"),
        ("short hex", "#12"),
        ("non-hex", "#gggggg"),
    ] {
        let mut a = create_args(&format!("cat-s6-{label}"));
        a.colour = colour.into();
        cases.push((label, a));
    }

    for (label, args) in &cases {
        let err = create_scoped(&bridge.ctx(), "owner-token", args)
            .await
            .expect_err("invalid category DTO must be refused");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "{label} must refuse on validation, got {err:?}"
        );
    }
    // None of the refused rows landed.
    let listed = list_scoped(&bridge.ctx(), "owner-token").await.unwrap();
    assert_eq!(listed.len(), 1, "only the valid category may exist");
}

#[tokio::test]
async fn slice6_update_category_scoped_refuses_blank_and_bad_colour() {
    let bridge = slice6_owner_bridge();
    create_scoped(&bridge.ctx(), "owner-token", &create_args("cat-s6-upd"))
        .await
        .expect("seed category must land");

    for (label, name, colour) in [
        ("blank name", "  ", "#06b6d4"),
        ("blank colour", "Renamed", ""),
        ("bad colour", "Renamed", "blue"),
    ] {
        let err = update_scoped(
            &bridge.ctx(),
            "owner-token",
            &UpdateCategoryArgs {
                id: "cat-s6-upd".into(),
                name: name.into(),
                colour: colour.into(),
                icon: "coffee".into(),
            },
        )
        .await
        .expect_err("invalid update DTO must be refused");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "{label} must refuse on validation, got {err:?}"
        );
    }
}

// ── Slice 26a: category doors — CRUD truth, exact gates, faults, scope ──
//
// delete_scoped and a successful update_scoped were never exercised
// through the bridge, nor were any door's poisoned-lock closure or a
// broken categories table. The write doors also gated through the
// non-scope-aware helper while list_scoped (and every products /
// product-image door, and the tablet shell's category writes) use
// the scope-aware session gate: a member assigned to one store
// could not list another store's categories but could create,
// rename and delete them.

fn s26a_seed_linked_product(bridge: &TestBridge, store: &str, id: &str, sku: &str, cat: &str) {
    let conn = bridge.db_manager().open_store(store).unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type, version, category_id)
         VALUES (?1, ?2, 'Linked Product', 1000, 'IDR', 'retail', 1, ?3)",
        rusqlite::params![id, sku, cat],
    )
    .unwrap();
}

fn s26a_store_scalar(bridge: &TestBridge, store: &str, sql: &str) -> i64 {
    let conn = bridge.db_manager().open_store(store).unwrap();
    let db = conn.lock().unwrap();
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn s26a_category_result_dtos_debug_and_serialize() {
    let updated = UpdateCategoryResult {
        id: "cat-upd".into(),
    };
    assert!(format!("{updated:?}").contains("cat-upd"));
    let deleted = DeleteCategoryResult {
        affected_products: 7,
    };
    assert!(format!("{deleted:?}").contains('7'));
    let json = serde_json::to_value(&deleted).unwrap();
    assert_eq!(json["affected_products"], 7);
}

#[tokio::test]
async fn s26a_category_crud_round_trip_unlinks_products_on_delete() {
    let bridge = slice6_owner_bridge();
    let ctx = bridge.ctx();

    let created = create_scoped(&ctx, "owner-token", &create_args("cat-s26a"))
        .await
        .unwrap();
    assert_eq!(created.id, "cat-s26a");
    // Duplicate id and duplicate name are conflicts, not silent upserts,
    // and neither refused row lands.
    for (label, args) in [
        ("duplicate id", {
            let mut a = create_args("cat-s26a");
            a.name = "Another Name".into();
            a
        }),
        ("duplicate name", create_args("cat-s26a-other")),
    ] {
        // create_args names the row "Category {id}", so the duplicate-name
        // case needs the first row's name spelled out.
        let mut args = args;
        if label == "duplicate name" {
            args.name = "Category cat-s26a".into();
        }
        let err = create_scoped(&ctx, "owner-token", &args)
            .await
            .expect_err("duplicate category must refuse");
        assert!(
            matches!(
                err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Conflict,
                    ..
                }
            ),
            "{label} must conflict, got {err:?}"
        );
    }
    assert_eq!(list_scoped(&ctx, "owner-token").await.unwrap().len(), 1);

    // A successful update lands field-for-field and reports its id.
    let updated = update_scoped(
        &ctx,
        "owner-token",
        &UpdateCategoryArgs {
            id: "cat-s26a".into(),
            name: "Renamed Drinks".into(),
            colour: "#f59e0b".into(),
            icon: "cup-soda".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.id, "cat-s26a");
    let listed = list_scoped(&ctx, "owner-token").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "cat-s26a");
    assert_eq!(listed[0].name, "Renamed Drinks");
    assert_eq!(listed[0].colour, "#f59e0b");
    assert_eq!(listed[0].icon, "cup-soda");

    // Ghost update/delete are NotFound, never a phantom success.
    for err in [
        update_scoped(
            &ctx,
            "owner-token",
            &UpdateCategoryArgs {
                id: "cat-ghost".into(),
                name: "Ghost".into(),
                colour: "#06b6d4".into(),
                icon: String::default(),
            },
        )
        .await
        .expect_err("ghost update must refuse"),
        delete_scoped(
            &ctx,
            "owner-token",
            &DeleteCategoryArgs {
                id: "cat-ghost".into(),
            },
        )
        .await
        .map(|_| ())
        .expect_err("ghost delete must refuse"),
    ] {
        assert!(
            matches!(
                err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                    ..
                }
            ),
            "ghost category must be NotFound, got {err:?}"
        );
    }

    // Delete unlinks every referencing product in the same operation
    // and reports exactly how many it unlinked.
    s26a_seed_linked_product(&bridge, "store-a", "prod-s26a-1", "SKU-S26A-1", "cat-s26a");
    s26a_seed_linked_product(&bridge, "store-a", "prod-s26a-2", "SKU-S26A-2", "cat-s26a");
    let deleted = delete_scoped(
        &ctx,
        "owner-token",
        &DeleteCategoryArgs {
            id: "cat-s26a".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(deleted.affected_products, 2);
    assert!(list_scoped(&ctx, "owner-token").await.unwrap().is_empty());
    assert_eq!(
        s26a_store_scalar(
            &bridge,
            "store-a",
            "SELECT COUNT(*) FROM products WHERE category_id IS NOT NULL"
        ),
        0,
        "deleted category leaves no product pointing at it"
    );
    assert_eq!(
        s26a_store_scalar(&bridge, "store-a", "SELECT COUNT(*) FROM products"),
        2,
        "unlinking never deletes the products themselves"
    );
}

#[tokio::test]
async fn s26a_category_doors_exact_gates_and_bogus_tokens() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    let ctx = bridge.ctx();

    create_scoped(&ctx, &create, &create_args("cat-s26a-gates"))
        .await
        .unwrap();

    // Each door answers only to its own permission: every other
    // single-permission token is denied and nothing moves.
    let rename = UpdateCategoryArgs {
        id: "cat-s26a-gates".into(),
        name: "Gate Renamed".into(),
        colour: "#111111".into(),
        icon: "coffee".into(),
    };
    for (door, denied) in [
        (
            "list with create",
            list_scoped(&ctx, &create).await.map(|_| ()),
        ),
        (
            "list with update",
            list_scoped(&ctx, &update).await.map(|_| ()),
        ),
        (
            "list with delete",
            list_scoped(&ctx, &delete).await.map(|_| ()),
        ),
        (
            "create with read",
            create_scoped(&ctx, &read, &create_args("cat-s26a-nope"))
                .await
                .map(|_| ()),
        ),
        (
            "create with update",
            create_scoped(&ctx, &update, &create_args("cat-s26a-nope"))
                .await
                .map(|_| ()),
        ),
        (
            "create with delete",
            create_scoped(&ctx, &delete, &create_args("cat-s26a-nope"))
                .await
                .map(|_| ()),
        ),
        (
            "update with read",
            update_scoped(&ctx, &read, &rename).await.map(|_| ()),
        ),
        (
            "update with create",
            update_scoped(&ctx, &create, &rename).await.map(|_| ()),
        ),
        (
            "update with delete",
            update_scoped(&ctx, &delete, &rename).await.map(|_| ()),
        ),
        (
            "delete with read",
            delete_scoped(
                &ctx,
                &read,
                &DeleteCategoryArgs {
                    id: "cat-s26a-gates".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "delete with create",
            delete_scoped(
                &ctx,
                &create,
                &DeleteCategoryArgs {
                    id: "cat-s26a-gates".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "delete with update",
            delete_scoped(
                &ctx,
                &update,
                &DeleteCategoryArgs {
                    id: "cat-s26a-gates".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "{door} must deny, got {denied:?}"
        );
    }
    // Bogus tokens are InvalidSession on every door, never a denial
    // the UI would read as "ask an admin".
    for (door, refused) in [
        ("list", list_scoped(&ctx, "bogus").await.map(|_| ())),
        (
            "create",
            create_scoped(&ctx, "bogus", &create_args("cat-s26a-nope"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_scoped(&ctx, "bogus", &rename).await.map(|_| ()),
        ),
        (
            "delete",
            delete_scoped(
                &ctx,
                "bogus",
                &DeleteCategoryArgs {
                    id: "cat-s26a-gates".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(refused, Err(BridgeError::InvalidSession)),
            "{door} with a bogus token must be InvalidSession, got {refused:?}"
        );
    }

    // The one seeded row survived every refusal, then the right
    // tokens drive update and delete to completion.
    let listed = list_scoped(&ctx, &read).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Category cat-s26a-gates");
    update_scoped(&ctx, &update, &rename).await.unwrap();
    assert_eq!(
        list_scoped(&ctx, &read).await.unwrap()[0].name,
        "Gate Renamed"
    );
    let deleted = delete_scoped(
        &ctx,
        &delete,
        &DeleteCategoryArgs {
            id: "cat-s26a-gates".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(deleted.affected_products, 0);
    assert!(list_scoped(&ctx, &read).await.unwrap().is_empty());
}

#[tokio::test]
async fn s26a_poisoned_store_lock_refuses_every_category_door() {
    let bridge = slice6_owner_bridge();
    let ctx = bridge.ctx();
    create_scoped(&ctx, "owner-token", &create_args("cat-s26a-poison"))
        .await
        .unwrap();

    let conn = bridge.db_manager().open_store("store-a").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().expect("store lock");
        panic!("s26a deliberate poison");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let rename = UpdateCategoryArgs {
        id: "cat-s26a-poison".into(),
        name: "Poison Renamed".into(),
        colour: "#111111".into(),
        icon: "coffee".into(),
    };
    for (door, refused) in [
        ("list", list_scoped(&ctx, "owner-token").await.map(|_| ())),
        (
            "create",
            create_scoped(&ctx, "owner-token", &create_args("cat-s26a-poison-2"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_scoped(&ctx, "owner-token", &rename)
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_scoped(
                &ctx,
                "owner-token",
                &DeleteCategoryArgs {
                    id: "cat-s26a-poison".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
    ] {
        match refused {
            Err(BridgeError::Internal(msg)) => {
                assert!(msg.contains("store db lock"), "{door}: {msg}")
            }
            other => panic!("{door}: a poisoned store lock must fault, got {other:?}"),
        }
    }

    // Nothing moved behind the fault: read the store file directly,
    // since its mutex is the poisoned one.
    let path = bridge
        .db_manager()
        .checked_store_db_path("store-a")
        .unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let name: String = db
        .query_row(
            "SELECT name FROM categories WHERE id = 'cat-s26a-poison'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Category cat-s26a-poison");
    let count: i64 = db
        .query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1, "refused create/delete leave the one row standing");
}

#[tokio::test]
async fn s26a_broken_categories_table_refuses_not_empty_or_deleted() {
    let bridge = slice6_owner_bridge();
    let ctx = bridge.ctx();
    create_scoped(&ctx, "owner-token", &create_args("cat-s26a-broken"))
        .await
        .unwrap();
    s26a_seed_linked_product(
        &bridge,
        "store-a",
        "prod-s26a-broken",
        "SKU-S26A-BROKEN",
        "cat-s26a-broken",
    );
    {
        let conn = bridge.db_manager().open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE categories;")
            .unwrap();
    }

    let rename = UpdateCategoryArgs {
        id: "cat-s26a-broken".into(),
        name: "Broken Renamed".into(),
        colour: "#111111".into(),
        icon: "coffee".into(),
    };
    for (door, refused) in [
        ("list", list_scoped(&ctx, "owner-token").await.map(|_| ())),
        (
            "create",
            create_scoped(&ctx, "owner-token", &create_args("cat-s26a-broken-2"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_scoped(&ctx, "owner-token", &rename)
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_scoped(
                &ctx,
                "owner-token",
                &DeleteCategoryArgs {
                    id: "cat-s26a-broken".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(
                refused,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                })
            ),
            "{door} without categories must surface as Db, got {refused:?}"
        );
    }
    // The refused delete unlinks first inside its transaction, so
    // the rollback is the invariant: the product still points at
    // the category the operator was told could not be deleted.
    assert_eq!(
        s26a_store_scalar(
            &bridge,
            "store-a",
            "SELECT COUNT(*) FROM products WHERE category_id = 'cat-s26a-broken'"
        ),
        1,
        "a refused delete must not strand the unlink"
    );
}

#[tokio::test]
async fn s26a_broken_identity_db_faults_every_category_door() {
    let bridge = slice6_owner_bridge();
    let ctx = bridge.ctx();
    create_scoped(&ctx, "owner-token", &create_args("cat-s26a-identity"))
        .await
        .unwrap();
    {
        let db = ctx.lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
            .unwrap();
    }

    // An unreadable identity DB is a fault, never a permission
    // denial (which would send the operator to an admin) and never
    // a pass (which would open the store ungated).
    let rename = UpdateCategoryArgs {
        id: "cat-s26a-identity".into(),
        name: "Identity Renamed".into(),
        colour: "#111111".into(),
        icon: "coffee".into(),
    };
    for (door, refused) in [
        ("list", list_scoped(&ctx, "owner-token").await.map(|_| ())),
        (
            "create",
            create_scoped(&ctx, "owner-token", &create_args("cat-s26a-identity-2"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_scoped(&ctx, "owner-token", &rename)
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_scoped(
                &ctx,
                "owner-token",
                &DeleteCategoryArgs {
                    id: "cat-s26a-identity".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(refused, Err(BridgeError::Core { .. })),
            "{door} with a broken identity DB must fault as Core, got {refused:?}"
        );
    }
    assert_eq!(
        s26a_store_scalar(&bridge, "store-a", "SELECT COUNT(*) FROM categories"),
        1,
        "no write lands past a faulted gate"
    );
}

#[tokio::test]
async fn s26a_scoped_member_cannot_write_another_stores_categories() {
    // A member whose assignment covers store-a only, holding a role
    // that grants every products permission. List already refused
    // store-b through the scope-aware gate; the write doors must
    // refuse it too — otherwise the member can create, rename and
    // delete categories in a store they cannot even read.
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-scoped', 'scoped', 'hash', 'Scoped', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO locations (id, name) VALUES ('store-a', 'Store A'), ('store-b', 'Store B');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-scoped', 'role-owner', 'scoped', 'list', 'list', 'location', 'store-a');
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES ('user-scoped', 'store-a');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES ('user-scoped', 'retail-pos');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    for (token, user, store) in [
        ("scoped-a-token", "user-scoped", "store-a"),
        ("scoped-b-token", "user-scoped", "store-b"),
        ("owner-b-token", "user-owner", "store-b"),
    ] {
        bridge.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                user.into(),
                "role-owner".into(),
                "terminal-1".into(),
                store.into(),
                "instance-1".into(),
                "retail-pos".into(),
                None,
                0,
            ),
        );
    }
    let ctx = bridge.ctx();

    // Controls: the scoped member works in their own store, and a
    // legacy (unassigned) owner seeds the category store-b holds.
    create_scoped(&ctx, "scoped-a-token", &create_args("cat-s26a-a"))
        .await
        .expect("scoped member creates in their own store");
    create_scoped(&ctx, "owner-b-token", &create_args("cat-s26a-b"))
        .await
        .expect("legacy owner creates in store-b");

    let rename_b = UpdateCategoryArgs {
        id: "cat-s26a-b".into(),
        name: "Cross Store Rename".into(),
        colour: "#111111".into(),
        icon: "coffee".into(),
    };
    let verdicts = [
        (
            "list",
            list_scoped(&ctx, "scoped-b-token").await.map(|_| ()),
        ),
        (
            "create",
            create_scoped(&ctx, "scoped-b-token", &create_args("cat-s26a-cross"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_scoped(&ctx, "scoped-b-token", &rename_b)
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_scoped(
                &ctx,
                "scoped-b-token",
                &DeleteCategoryArgs {
                    id: "cat-s26a-b".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
    ];
    for (door, verdict) in verdicts {
        assert!(
            matches!(verdict, Err(BridgeError::PermissionDenied(_))),
            "scoped member must be denied {door} in store-b, got {verdict:?}"
        );
    }

    // Store-b is untouched and the member's own store still works.
    let store_b = list_scoped(&ctx, "owner-b-token").await.unwrap();
    assert_eq!(store_b.len(), 1);
    assert_eq!(store_b[0].name, "Category cat-s26a-b");
    assert_eq!(list_scoped(&ctx, "scoped-a-token").await.unwrap().len(), 1);
}
