use super::*;
use crate::migrations;
use crate::subscription::SubscriptionTier;

/// The caller owns the connection, so this no longer `Box::leak`s a
/// database per test to manufacture a `'static` (O-T03).
fn setup(db: &rusqlite::Connection) -> (Store<'_>, String) {
    let store = Store::new(db);

    // ADR #56 §2.6 removed the seeded 'Default Store' row: a store with no
    // merchant should have no location, so the baseline no longer ships one
    // and the test creates what it needs. Inserting is also what
    // provision_device does, so the fixture matches production.
    db.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8)",
        rusqlite::params![
            "default",
            "Main Store",
            "123 Main St",
            "TAX-001",
            "USD",
            "America/New_York",
            "2026-06-30T12:00:00Z",
            "2026-06-30T12:00:00Z",
        ],
    )
    .unwrap();
    (store, "default".into())
}

#[test]
fn list_returns_seeded_primary() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let profiles = store.list_locations().unwrap();
    assert_eq!(profiles.len(), 1);
    assert!(profiles[0].is_primary);
}

#[test]
fn get_returns_seeded_primary() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    let profile = store.get_location_profile(&id).unwrap().unwrap();
    assert_eq!(profile.name, "Main Store");
}

// ── MSL-42: the location update must validate the currency like its sibling ──

/// Two store methods write `locations.currency`, and only one validated it.
///
/// `update_regional_config_for_location` routes the value through
/// `regional::validate_regional_axis_value("currency", ..)`, which parses it as a
/// `Currency` and canonicalises it. `update_location_profile` wrote the same
/// column raw — no check here, and none at the bridge either, whose
/// `update_location_profile_scoped` validates the TIMEZONE beside it but not the
/// currency. The column is `TEXT NOT NULL DEFAULT 'USD'` with no CHECK.
///
/// **What the contract actually is, measured rather than assumed:** `Currency`'s
/// `FromStr` (`foundation/src/money.rs:119`) checks SHAPE — exactly three ASCII
/// alphabetic bytes, uppercased — and has no ISO-4217 membership table. So
/// `"XYZ"` is a legal value by design and `"US"`, `"USDD"` and `""` are not.
/// The doc comment on `validate_regional_axis_value` saying "ISO-4217 alpha-3"
/// describes that shape, not a registry lookup.
///
/// The UI makes the difference reachable: the inspector renders timezone as a
/// three-option preset `<select>` with a client-side guard, and currency as a
/// free-text `<input>` whose only constraint is `maxLength={3}` — so `""` is an
/// ordinary keystroke (clear the field and blur), not a hand-crafted payload.
#[test]
fn update_location_profile_rejects_a_malformed_currency() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);

    let before = store.get_location_profile(&id).unwrap().unwrap();
    assert_eq!(before.currency, "USD");

    // An empty field is the reachable bad case: the input has no required rule.
    let err = store
        .update_location_profile(&id, "Main Store", "123 Main St", "TAX-001", "", "UTC")
        .expect_err("a blank currency must be refused, not persisted");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "currency",
                ..
            }
        ),
        "a malformed currency is a VALIDATION error; got {err:?}"
    );

    // A wrong-length code too.
    assert!(
        store
            .update_location_profile(&id, "Main Store", "123 Main St", "TAX-001", "US", "UTC")
            .is_err(),
        "a two-letter code is malformed"
    );

    // The row must be untouched: a refused update changes nothing.
    let after = store.get_location_profile(&id).unwrap().unwrap();
    assert_eq!(
        after.currency, before.currency,
        "the refused value must not land"
    );
}

/// Both write paths must agree on the shape rule and the canonical form. This is
/// the property the fix establishes, stated independently of any one bad value.
#[test]
fn both_currency_write_paths_agree_on_what_is_legal() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);

    // Lowercase is accepted by the regional path and canonicalised upward.
    store
        .update_regional_config_for_location(&id, "", "UTC", "idr", "")
        .unwrap();
    assert_eq!(
        store.get_location_profile(&id).unwrap().unwrap().currency,
        "IDR",
        "the regional path canonicalises to uppercase"
    );

    // The plain update path must end at the same place for the same input.
    store
        .update_location_profile(&id, "Main Store", "123 Main St", "TAX-001", "usd", "UTC")
        .unwrap();
    assert_eq!(
        store.get_location_profile(&id).unwrap().unwrap().currency,
        "USD",
        "and so must the plain update path — same rule, same canonical form"
    );

    // They agree on the SHAPE rule: a non-blank malformed code fails on both.
    assert!(
        store
            .update_regional_config_for_location(&id, "", "UTC", "US", "")
            .is_err(),
        "the regional path rejects a malformed currency"
    );
    assert!(
        store
            .update_location_profile(&id, "Main Store", "123 Main St", "TAX-001", "US", "UTC")
            .is_err(),
        "and so must the plain update path"
    );

    // They deliberately DIFFER on blank, and that difference is the point.
    //
    // `update_regional_config_for_location` writes the OVERRIDE layer: blank is
    // the "inherit from the entity/organization layer" sentinel, and
    // `write_blank_clears_each_axis_to_inherit` pins that clearing each axis
    // really does fall through. `update_location_profile` writes the flat profile
    // the inspector edits, where a blank currency is simply an empty field the
    // user left behind — there is no lower layer for it to inherit from, and the
    // read side (`regional_config_for_location`) takes the Location layer's value
    // as-is before `RegionalLayer::blank` maps blank to "not set here".
    //
    // So the two writers have DIFFERENT blank semantics on purpose, and pinning
    // both directions stops a later refactor from "unifying" them into whichever
    // one it happens to read first. (I got this wrong on the first attempt and
    // wrote a fix that made blank preserve on the regional path too; the existing
    // test caught it, which is the system working.)
    assert!(
        store
            .update_regional_config_for_location(&id, "", "UTC", "", "")
            .is_ok(),
        "the regional override path treats blank as the inherit sentinel"
    );
    assert_eq!(
        store.get_location_profile(&id).unwrap().unwrap().currency,
        "",
        "and cloning that contract onto the profile path would erase the setting"
    );
    assert!(
        store
            .update_location_profile(&id, "Main Store", "123 Main St", "TAX-001", "", "UTC")
            .is_err(),
        "the profile path has no inherit layer, so blank is a validation error"
    );
}

#[test]
fn get_returns_none_for_missing() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let profile = store.get_location_profile("nonexistent").unwrap();
    assert!(profile.is_none());
}

#[test]
fn get_primary_returns_seeded() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let profile = store.get_primary_location().unwrap().unwrap();
    assert_eq!(profile.id, "default");
    assert!(profile.is_primary);
}

#[test]
fn create_second_store() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let second = LocationProfile {
        id: uuid::Uuid::now_v7().to_string(),
        name: "Branch 2".into(),
        address: "456 Oak Ave".into(),
        tax_id: "TAX-002".into(),
        currency: "USD".into(),
        timezone: "America/Chicago".into(),
        is_primary: false,
        created_at: "2026-06-30T13:00:00Z".into(),
        updated_at: "2026-06-30T13:00:00Z".into(),
    };
    store.create_location_profile(&second).unwrap();
    let profiles = store.list_locations().unwrap();
    assert_eq!(profiles.len(), 2);
}

#[test]
fn update_location_profile() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    let updated = store
        .update_location_profile(&id, "Updated Store", "456 New St", "TAX-999", "USD", "UTC")
        .unwrap();
    assert_eq!(updated.name, "Updated Store");
    assert_eq!(updated.address, "456 New St");
}

#[test]
fn update_nonexistent_returns_not_found() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let err = store
        .update_location_profile("nonexistent", "X", "", "", "USD", "UTC")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn set_primary_location_promotes_and_demotes() {
    let store_db = migrations::fresh_db();
    let (store, primary_id) = setup(&store_db);
    let second = LocationProfile {
        id: uuid::Uuid::now_v7().to_string(),
        name: "Branch 2".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-06-30T13:00:00Z".into(),
        updated_at: "2026-06-30T13:00:00Z".into(),
    };
    store.create_location_profile(&second).unwrap();

    // Promote branch 2 to primary.
    let promoted = store.set_primary_location(&second.id).unwrap();
    assert!(promoted.is_primary);

    // Original primary should now be non-primary.
    let original = store.get_location_profile(&primary_id).unwrap().unwrap();
    assert!(!original.is_primary);

    // Only one primary.
    let primaries: Vec<_> = store
        .list_locations()
        .unwrap()
        .into_iter()
        .filter(|p| p.is_primary)
        .collect();
    assert_eq!(primaries.len(), 1);
}

#[test]
fn set_primary_nonexistent_returns_not_found() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let err = store.set_primary_location("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn delete_second_store() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let second = LocationProfile {
        id: uuid::Uuid::now_v7().to_string(),
        name: "Branch 2".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-06-30T13:00:00Z".into(),
        updated_at: "2026-06-30T13:00:00Z".into(),
    };
    store.create_location_profile(&second).unwrap();
    store.delete_location_profile(&second.id).unwrap();
    let profiles = store.list_locations().unwrap();
    assert_eq!(profiles.len(), 1);
}

#[test]
fn delete_primary_store_rejected() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    let err = store.delete_location_profile(&id).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "id", .. }));
}

#[test]
fn delete_nonexistent_returns_not_found() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let err = store.delete_location_profile("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

/// ADR #6: Deleting a store that has workspace instances must be rejected
/// by the ON DELETE RESTRICT foreign key constraint.
#[test]
fn delete_store_with_workspace_instances_rejected() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let second = LocationProfile {
        id: "store-branch".into(),
        name: "Branch".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-06-30T13:00:00Z".into(),
        updated_at: "2026-06-30T13:00:00Z".into(),
    };
    store.create_location_profile(&second).unwrap();

    // Create a workspace instance referencing this store.
    store.conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name) VALUES (?1, 'store-pos', ?2, 'Branch POS')",
        rusqlite::params!["wi-branch-pos", "store-branch"],
    ).unwrap();

    // LOC-DELETE-RAW-FK-REFUSAL-01: the FK RESTRICT correctly refuses the
    // delete, but the refusal used to reach the client as
    // `CoreError::Db("FOREIGN KEY constraint failed")` — a storage fault that
    // names neither the location nor what holds it. COR-23 mapped exactly this
    // shape for customers; this is the locations door.
    let err = store.delete_location_profile("store-branch").unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "id");
            assert!(
                message.contains("referenced"),
                "the refusal must say the location is still referenced: {message}"
            );
        }
        other => panic!("expected a named refusal, got {other:?}"),
    }

    // Clean up the workspace instance first, then deletion works.
    store
        .conn
        .execute(
            "DELETE FROM workspace_instances WHERE id = ?1",
            rusqlite::params!["wi-branch-pos"],
        )
        .unwrap();
    store.delete_location_profile("store-branch").unwrap();
}

/// ADR #6: user_location_access FK also enforces ON DELETE RESTRICT.
#[test]
fn delete_store_with_user_access_rejected() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let second = LocationProfile {
        id: "store-b2".into(),
        name: "Branch 2".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-06-30T14:00:00Z".into(),
        updated_at: "2026-06-30T14:00:00Z".into(),
    };
    store.create_location_profile(&second).unwrap();

    // Seed a user and assign store access.
    store.conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-cashier', 'Cashier', '', '[]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('u-cashier', 'cash', 'hash', 'Cash', 'r-cashier');
         INSERT INTO user_location_access (user_id, location_id, access_level) VALUES ('u-cashier', 'store-b2', 'operator');"
    ).unwrap();

    // Same door, different referrer (ADR #6's `user_location_access`), and the
    // same named refusal.
    let err = store.delete_location_profile("store-b2").unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "id");
            assert!(message.contains("referenced"), "{message}");
        }
        other => panic!("expected a named refusal, got {other:?}"),
    }

    // Clean up the user access, then deletion works.
    store
        .conn
        .execute(
            "DELETE FROM user_location_access WHERE location_id = ?1",
            rusqlite::params!["store-b2"],
        )
        .unwrap();
    store.delete_location_profile("store-b2").unwrap();
}

// ── Additional coverage: field roundtrip, ordering, edge cases ──

/// Helper: create a non-primary location with full fields.
fn make_second(store: &Store<'_>, id: &str, name: &str) -> LocationProfile {
    let p = LocationProfile {
        id: id.into(),
        name: name.into(),
        address: "456 Oak Ave".into(),
        tax_id: "TAX-002".into(),
        currency: "IDR".into(),
        timezone: "Asia/Jakarta".into(),
        is_primary: false,
        created_at: "2026-07-01T10:00:00Z".into(),
        updated_at: "2026-07-01T10:00:00Z".into(),
    };
    store.create_location_profile(&p).unwrap();
    p
}

#[test]
fn update_all_fields_roundtrip() {
    // Verify every mutable field (name, address, tax_id, currency,
    // timezone) is persisted and returned. The existing test only
    // checks name + address.
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    let updated = store
        .update_location_profile(
            &id,
            "New Name",
            "New Address",
            "TAX-NEW",
            "EUR",
            "Europe/Berlin",
        )
        .unwrap();
    assert_eq!(updated.name, "New Name");
    assert_eq!(updated.address, "New Address");
    assert_eq!(updated.tax_id, "TAX-NEW");
    assert_eq!(updated.currency, "EUR");
    assert_eq!(updated.timezone, "Europe/Berlin");
    assert_eq!(updated.id, id);
    assert!(updated.is_primary, "is_primary must not change on update");

    // Re-fetch to confirm persistence.
    let fetched = store.get_location_profile(&id).unwrap().unwrap();
    assert_eq!(fetched.name, "New Name");
    assert_eq!(fetched.tax_id, "TAX-NEW");
    assert_eq!(fetched.currency, "EUR");
    assert_eq!(fetched.timezone, "Europe/Berlin");
}

#[test]
fn list_orders_primary_first() {
    // list_locations orders by is_primary DESC, created_at ASC.
    // The primary must appear before any non-primary locations.
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    make_second(&store, "branch-a", "Branch A");
    make_second(&store, "branch-b", "Branch B");

    let profiles = store.list_locations().unwrap();
    assert_eq!(profiles.len(), 3);
    assert!(
        profiles[0].is_primary,
        "primary location must be listed first"
    );
    assert!(
        !profiles[1].is_primary && !profiles[2].is_primary,
        "non-primary locations must follow"
    );
}

#[test]
fn create_store_with_is_primary_true_rejected_by_db() {
    // The locations table has a partial unique index on
    // is_primary=1 (migration 025). Creating a second store with
    // is_primary=true is rejected at the DB level, so the
    // single-primary invariant is enforced by the schema, not by
    // create_location_profile. This test documents that enforcement.
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let second = LocationProfile {
        id: "branch-p".into(),
        name: "Branch P".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: true, // would create a second primary
        created_at: "2026-07-01T10:00:00Z".into(),
        updated_at: "2026-07-01T10:00:00Z".into(),
    };
    let result = store.create_location_profile(&second);
    assert!(
        result.is_err(),
        "DB must reject a second primary location via the partial unique index"
    );
    assert!(matches!(result.unwrap_err(), CoreError::Db(_)));
}

#[test]
fn set_primary_on_already_primary_is_noop() {
    // set_primary_location on the location that's already primary should
    // succeed and leave the state unchanged (demote then re-promote).
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    let result = store.set_primary_location(&id).unwrap();
    assert!(result.is_primary);
    // Still exactly one primary.
    let primaries: Vec<_> = store
        .list_locations()
        .unwrap()
        .into_iter()
        .filter(|p| p.is_primary)
        .collect();
    assert_eq!(primaries.len(), 1);
    assert_eq!(primaries[0].id, id);
}

#[test]
fn set_primary_rolls_back_on_nonexistent() {
    // set_primary_location demotes the current primary BEFORE
    // promoting the target. If the target doesn't exist, the
    // rollback (tx.rollback()) must restore the original primary.
    // This test verifies the transaction is rolled back correctly.
    let store_db = migrations::fresh_db();
    let (store, original_id) = setup(&store_db);
    let err = store.set_primary_location("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));

    // The original primary must STILL be primary — the demote was
    // rolled back.
    let original = store.get_location_profile(&original_id).unwrap().unwrap();
    assert!(
        original.is_primary,
        "original primary must be restored after rollback"
    );
    let primaries: Vec<_> = store
        .list_locations()
        .unwrap()
        .into_iter()
        .filter(|p| p.is_primary)
        .collect();
    assert_eq!(primaries.len(), 1, "exactly one primary after rollback");
}

#[test]
fn create_and_delete_cycle() {
    // Full lifecycle: create, verify, delete, verify gone.
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let p = make_second(&store, "temp-store", "Temp");
    assert_eq!(store.list_locations().unwrap().len(), 2);

    store.delete_location_profile(&p.id).unwrap();
    assert_eq!(store.list_locations().unwrap().len(), 1);
    assert!(store.get_location_profile(&p.id).unwrap().is_none());
}

#[test]
fn update_does_not_change_is_primary() {
    // Updating a non-primary location must not promote it.
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let p = make_second(&store, "branch-u", "Branch U");
    store
        .update_location_profile(&p.id, "Renamed", "", "", "USD", "UTC")
        .unwrap();
    let fetched = store.get_location_profile(&p.id).unwrap().unwrap();
    assert!(!fetched.is_primary, "update must not change is_primary");
}

#[test]
fn get_primary_returns_none_when_no_primary() {
    // Edge case: if no store is marked primary (corrupted state),
    // get_primary_location returns None rather than erroring.
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Demote the only primary to simulate corruption.
    store
        .conn
        .execute("UPDATE locations SET is_primary = 0", [])
        .unwrap();
    let result = store.get_primary_location().unwrap();
    assert!(result.is_none(), "no primary must return None, not error");
}

#[test]
fn multiple_locations_distinct_currencies() {
    // Verify locations with different currencies coexist.
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let p1 = LocationProfile {
        id: "usd-store".into(),
        name: "USD Branch".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-07-02T00:00:00Z".into(),
        updated_at: "2026-07-02T00:00:00Z".into(),
    };
    store.create_location_profile(&p1).unwrap();

    let p2 = LocationProfile {
        id: "eur-store".into(),
        name: "EUR Branch".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "EUR".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-07-02T00:00:00Z".into(),
        updated_at: "2026-07-02T00:00:00Z".into(),
    };
    store.create_location_profile(&p2).unwrap();

    let profiles = store.list_locations().unwrap();
    let currencies: Vec<&str> = profiles.iter().map(|p| p.currency.as_str()).collect();
    assert!(currencies.contains(&"USD"));
    assert!(currencies.contains(&"EUR"));
}

// ── Store quota enforcement (C1.2, §9 pre-launch) ─────────

#[test]
fn count_locations_returns_seeded() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    assert_eq!(store.count_locations().unwrap(), 1);
}

#[test]
fn enforce_location_quota_allows_within_limit() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Free allows 1 store; we have 1 seeded → adding another must
    // NOT be blocked here (the quota check counts BEFORE the new
    // insert, so current=1, limit=1 → current >= limit → blocked).
    // But Plus also allows 1, Pro allows 2, Premium allows 10.
    assert!(store.enforce_location_quota(&SubscriptionTier::Pro).is_ok());
    assert!(
        store
            .enforce_location_quota(&SubscriptionTier::Premium)
            .is_ok()
    );
    assert!(
        store
            .enforce_location_quota(&SubscriptionTier::Enterprise)
            .is_ok()
    );
}

#[test]
fn create_location_profile_tx_veto_closes_limit_race() {
    // W4-S4: the gate arms the tier; the create consumes it inside its own
    // transaction, so the second create at the cap is refused IN-TX and the
    // over-cap row never commits.
    fn profile(id: &str, name: &str) -> LocationProfile {
        LocationProfile {
            id: id.into(),
            name: name.into(),
            address: "456 Oak Ave".into(),
            tax_id: "TAX-002".into(),
            currency: "IDR".into(),
            timezone: "Asia/Jakarta".into(),
            is_primary: false,
            created_at: "2026-07-01T10:00:00Z".into(),
            updated_at: "2026-07-01T10:00:00Z".into(),
        }
    }
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let tier = SubscriptionTier::Pro; // limit 2; the seed is location #1.
    store.arm_creation_quota(QuotaDimension::Locations, tier.clone());
    store
        .create_location_profile(&profile("store-2", "Branch 2"))
        .unwrap();
    assert_eq!(store.count_locations().unwrap(), 2);
    // Re-arm (one-shot by design) — now at the cap, the next create vetoes.
    store.arm_creation_quota(QuotaDimension::Locations, tier.clone());
    let err = store
        .create_location_profile(&profile("store-3", "Branch 3"))
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Pro at 2/2 must be refused in-tx: {err:?}"
    );
    assert_eq!(
        store.count_locations().unwrap(),
        2,
        "the over-cap row must not persist"
    );
}

#[test]
fn create_location_profile_unarmed_is_ungated() {
    // The race closure arms only through the central gate; direct
    // programmatic creates keep the exact legacy un-gated behavior (quota
    // policy stays at the gate layer).
    fn profile(id: &str, name: &str) -> LocationProfile {
        LocationProfile {
            id: id.into(),
            name: name.into(),
            address: "456 Oak Ave".into(),
            tax_id: "TAX-002".into(),
            currency: "IDR".into(),
            timezone: "Asia/Jakarta".into(),
            is_primary: false,
            created_at: "2026-07-01T10:00:00Z".into(),
            updated_at: "2026-07-01T10:00:00Z".into(),
        }
    }
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    store
        .create_location_profile(&profile("store-2", "Branch 2"))
        .unwrap();
    assert_eq!(store.count_locations().unwrap(), 2);
}

#[test]
fn enforce_location_quota_blocks_at_limit() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Free allows 1 store; we already have 1 → must be blocked.
    let err = store
        .enforce_location_quota(&SubscriptionTier::Free)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Free with 1 store must be blocked: {err:?}"
    );
}

#[test]
fn enforce_location_quota_blocks_plus_at_limit() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Plus allows 1 store; we already have 1 → must be blocked.
    let err = store
        .enforce_location_quota(&SubscriptionTier::Plus)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Plus with 1 store must be blocked: {err:?}"
    );
}

#[test]
fn enforce_location_quota_pro_allows_two_locations() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Pro allows 2 locations; we have 1 → adding a second is OK.
    let second = LocationProfile {
        id: "store-2".into(),
        name: "Branch 2".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-07-02T00:00:00Z".into(),
        updated_at: "2026-07-02T00:00:00Z".into(),
    };
    store.create_location_profile(&second).unwrap();
    assert_eq!(store.count_locations().unwrap(), 2);
    // Now at 2 locations → Pro must be blocked.
    let err = store
        .enforce_location_quota(&SubscriptionTier::Pro)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Pro with 2 locations must be blocked: {err:?}"
    );
    // Premium (10) still allows it.
    assert!(
        store
            .enforce_location_quota(&SubscriptionTier::Premium)
            .is_ok()
    );
}

#[test]
fn enforce_location_quota_error_message_includes_tier_and_count() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let err = store
        .enforce_location_quota(&SubscriptionTier::Free)
        .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("Free"), "message should name the tier: {msg}");
    assert!(msg.contains('1'), "message should show the limit: {msg}");
}

#[test]
fn enforce_location_quota_premium_allows_four() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Premium allows up to 5 locations (limit is exclusive: >= blocks).
    // We have 1 seeded; add 3 more = 4 total → OK.
    for i in 0..3 {
        let p = LocationProfile {
            id: format!("store-{i}"),
            name: format!("Branch {i}"),
            address: String::default(),
            tax_id: String::default(),
            currency: "USD".into(),
            timezone: "UTC".into(),
            is_primary: false,
            created_at: "2026-07-02T00:00:00Z".into(),
            updated_at: "2026-07-02T00:00:00Z".into(),
        };
        store.create_location_profile(&p).unwrap();
    }
    assert_eq!(store.count_locations().unwrap(), 4);
    assert!(
        store
            .enforce_location_quota(&SubscriptionTier::Premium)
            .is_ok()
    );
    // Add 1 more = 5 total → must be blocked.
    let p = LocationProfile {
        id: "store-3".into(),
        name: "Branch 3".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-07-02T00:00:00Z".into(),
        updated_at: "2026-07-02T00:00:00Z".into(),
    };
    store.create_location_profile(&p).unwrap();
    assert_eq!(store.count_locations().unwrap(), 5);
    let err = store
        .enforce_location_quota(&SubscriptionTier::Premium)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Premium with 5 locations must be blocked: {err:?}"
    );
}

#[test]
fn enforce_location_quota_enterprise_unlimited() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Enterprise has no location limit (None) — always passes.
    for i in 0..15 {
        let p = LocationProfile {
            id: format!("store-{i}"),
            name: format!("Branch {i}"),
            address: String::default(),
            tax_id: String::default(),
            currency: "USD".into(),
            timezone: "UTC".into(),
            is_primary: false,
            created_at: "2026-07-02T00:00:00Z".into(),
            updated_at: "2026-07-02T00:00:00Z".into(),
        };
        store.create_location_profile(&p).unwrap();
    }
    assert!(
        store
            .enforce_location_quota(&SubscriptionTier::Enterprise)
            .is_ok()
    );
}

// -- ticket prefix (W2-A, D16) ----------------------------------------

#[test]
fn ticket_prefix_empty_resolves_to_none() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    // '' is the no-prefix sentinel: no inheritance from the entity's
    // statutory fiscal prefix, and no default spelling either.
    assert_eq!(store.location_ticket_prefix(&id).unwrap(), None);
    assert_eq!(
        store.location_ticket_prefix("no-such-location").unwrap(),
        None,
        "a missing location is a read miss, not an error"
    );
}

#[test]
fn ticket_prefix_normalizes_trim_and_case_at_the_boundary() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    store.set_location_ticket_prefix(&id, "  kds-a  ").unwrap();
    assert_eq!(
        store.location_ticket_prefix(&id).unwrap(),
        Some("KDS-A".to_string()),
        "trim + ASCII-uppercase normalization at the core boundary"
    );
    // Clearing through whitespace-only resolves back to no prefix.
    store.set_location_ticket_prefix(&id, "   ").unwrap();
    assert_eq!(store.location_ticket_prefix(&id).unwrap(), None);
    assert!(
        store
            .set_location_ticket_prefix("no-such-location", "A")
            .is_err(),
        "setting on a missing location must be NotFound, not a silent no-op"
    );
}

#[test]
fn ticket_prefix_duplicate_within_tenant_refused_by_index() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    store
        .set_location_ticket_prefix("default", "KDS-A")
        .unwrap();
    let second = LocationProfile {
        id: "loc-2".into(),
        name: "Second".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-09-26T00:00:00Z".into(),
        updated_at: "2026-09-26T00:00:00Z".into(),
    };
    store.create_location_profile(&second).unwrap();
    // The partial unique index (tenant_id, ticket_prefix) refuses the
    // second "KDS-A" in the SAME tenant -- even across a case/trim
    // variant, because the writer normalizes before the write.
    assert!(
        store.set_location_ticket_prefix("loc-2", "kds-a").is_err(),
        "duplicate normalized prefix within one tenant must be refused"
    );
}

#[test]
fn ticket_prefix_same_prefix_allowed_across_tenants() {
    // The f4a763aca lesson applied at design time: tenant-keying the
    // partial unique index means tenant B's "A" never refuses tenant
    // A's "A" (a plain UNIQUE (ticket_prefix) would couple them in the
    // shared cloud database).
    let conn = migrations::fresh_db();
    conn.execute(
        "INSERT INTO locations (id, name, tenant_id) VALUES ('t1-loc', 'T1', 'tenant-1')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO locations (id, name, tenant_id) VALUES ('t2-loc', 'T2', 'tenant-2')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    store.set_location_ticket_prefix("t1-loc", "A").unwrap();
    store
        .set_location_ticket_prefix("t2-loc", "A")
        .expect("the SAME prefix on two tenants must be allowed");
    assert_eq!(
        store.location_ticket_prefix("t1-loc").unwrap(),
        Some("A".to_string())
    );
    assert_eq!(
        store.location_ticket_prefix("t2-loc").unwrap(),
        Some("A".to_string())
    );
}

#[test]
fn update_location_profile_currency_and_timezone_blocked_by_open_shift() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);

    // Seed role, user, and terminal bound to this location
    store_db
        .execute(
            "INSERT OR IGNORE INTO roles (id, name) VALUES ('r-cashier', 'Cashier')",
            [],
        )
        .unwrap();
    store_db
        .execute(
            "INSERT OR IGNORE INTO users (id, username, pin_hash, display_name, role_id)
             VALUES ('user-loc-shift', 'cashier', 'hash', 'Cashier', 'r-cashier')",
            [],
        )
        .unwrap();
    store_db
        .execute(
            "INSERT OR IGNORE INTO terminals (id, name, device_id, bound_location_id, created_at, updated_at)
             VALUES ('term-loc-1', 'POS 1', 'dev-loc-1', ?1, '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
            rusqlite::params![id],
        )
        .unwrap();

    // Open shift
    store_db
        .execute(
            "INSERT INTO shifts (id, user_id, terminal_id, status)
             VALUES ('shift-loc-open', 'user-loc-shift', 'term-loc-1', 'open')",
            [],
        )
        .unwrap();

    // Updating non-financial metadata (name, address, tax_id) while shift is open SUCCEEDS
    let updated = store
        .update_location_profile(&id, "Renamed Store", "456 New St", "TAX-002", "USD", "America/New_York")
        .expect("updating name/address with unchanged currency and timezone must succeed during open shift");
    assert_eq!(updated.name, "Renamed Store");

    // Attempting to change currency while shift is open MUST be blocked
    let err = store
        .update_location_profile(
            &id,
            "Renamed Store",
            "456 New St",
            "TAX-002",
            "IDR",
            "America/New_York",
        )
        .expect_err("mutating currency while shift is open must be blocked");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "regional_settings",
                ..
            }
        ),
        "expected CoreError::Validation on regional_settings, got {err:?}"
    );

    // Attempting to change timezone while shift is open MUST be blocked
    let err_tz = store
        .update_location_profile(
            &id,
            "Renamed Store",
            "456 New St",
            "TAX-002",
            "USD",
            "Asia/Jakarta",
        )
        .expect_err("mutating timezone while shift is open must be blocked");
    assert!(
        matches!(
            err_tz,
            CoreError::Validation {
                field: "regional_settings",
                ..
            }
        ),
        "expected CoreError::Validation on regional_settings, got {err_tz:?}"
    );

    // Close the shift
    store_db
        .execute(
            "UPDATE shifts SET closed_at = '2026-10-02T12:00:00.000Z', status = 'closed'
             WHERE id = 'shift-loc-open'",
            [],
        )
        .unwrap();

    // After shift is closed, currency & timezone changes SUCCEED
    let final_profile = store
        .update_location_profile(
            &id,
            "Renamed Store",
            "456 New St",
            "TAX-002",
            "IDR",
            "Asia/Jakarta",
        )
        .expect("after shift is closed, currency/timezone mutation must succeed");
    assert_eq!(final_profile.currency, "IDR");
    assert_eq!(final_profile.timezone, "Asia/Jakarta");
}

#[test]
fn creating_a_location_refuses_a_malformed_currency() {
    // LOCATION-CREATE-CURRENCY-UNGATED-01: the THREE writers of
    // `locations.currency` disagree. `update_location_profile` parses it as a
    // `Currency` (MSL-42) and `provision_device` does too (MSL-43), but
    // `create_location_profile` wrote whatever the caller passed into an
    // unconstrained `TEXT NOT NULL` column — and the bridge's create door
    // defaults it (`unwrap_or_else(|| "USD")`) without validating either. A
    // location created as "US" then becomes the money context every report for
    // that site reads, and the operator learns it from totals rather than from
    // a field-named error.
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let bad = LocationProfile {
        id: uuid::Uuid::now_v7().to_string(),
        name: "Branch Bad Currency".into(),
        address: String::default(),
        tax_id: String::default(),
        currency: "US".into(),
        timezone: "UTC".into(),
        is_primary: false,
        created_at: "2026-06-30T13:00:00Z".into(),
        updated_at: "2026-06-30T13:00:00Z".into(),
    };
    let err = store
        .create_location_profile(&bad)
        .expect_err("a two-letter currency must not be persisted");
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "currency"),
        other => panic!("expected a Validation on `currency`, got {other:?}"),
    }
    assert_eq!(
        store.list_locations().unwrap().len(),
        1,
        "the refused location must not be written"
    );
}

// ── LOCATIONS-QUOTA-AXIS-INERT-01 slice 1: sync producer + pull applier ──
//
// Locations never reached the offline queue, so nothing could materialize
// them in PostgreSQL and the cloud quota detector counted 0 forever. These
// pin the producer seat (create/update/delete enqueue in the SAME tx as the
// mutation), the primary backfill for installs whose primary was seeded
// before this producer existed, and the pull-side upsert/delete helpers
// (which must NOT enqueue — that would echo-loop).

fn sync_profile(id: &str, name: &str) -> LocationProfile {
    LocationProfile {
        id: id.into(),
        name: name.into(),
        address: "456 Oak Ave".into(),
        tax_id: "TAX-002".into(),
        currency: "IDR".into(),
        timezone: "Asia/Jakarta".into(),
        is_primary: false,
        created_at: "2026-07-01T10:00:00Z".into(),
        updated_at: "2026-07-01T10:00:00Z".into(),
    }
}

/// Pending `location.*` queue rows as `(action, payload-json)`, enqueue order.
fn pending_location_rows(db: &rusqlite::Connection) -> Vec<(String, serde_json::Value)> {
    let mut stmt = db
        .prepare(
            "SELECT action, payload FROM offline_queue
             WHERE status = 'pending' AND action LIKE 'location.%' ORDER BY rowid",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .unwrap();
    rows.map(|r| {
        let (action, payload) = r.unwrap();
        (action, serde_json::from_str(&payload).unwrap())
    })
    .collect()
}

#[test]
fn creating_a_location_enqueues_location_created_and_backfills_the_primary() {
    let store_db = migrations::fresh_db();
    let (store, primary_id) = setup(&store_db);
    // The seeded primary was written directly (provisioning/migration seat),
    // so the queue starts empty — the existing-install shape.
    assert_eq!(pending_location_rows(&store_db), []);

    store
        .create_location_profile(&sync_profile("branch-2", "Branch 2"))
        .unwrap();

    let rows = pending_location_rows(&store_db);
    assert_eq!(rows.len(), 2, "branch created + primary backfill: {rows:?}");
    let created: Vec<_> = rows
        .iter()
        .filter(|(a, p)| a == "location.created" && p["id"] == "branch-2")
        .collect();
    assert_eq!(created.len(), 1, "exactly one created row for the branch");
    let payload = &created[0].1;
    assert_eq!(payload["name"], "Branch 2");
    assert_eq!(payload["address"], "456 Oak Ave");
    assert_eq!(payload["tax_id"], "TAX-002");
    assert_eq!(payload["currency"], "IDR");
    assert_eq!(payload["timezone"], "Asia/Jakarta");
    assert_eq!(payload["is_primary"], false);
    assert_eq!(payload["created_at"], "2026-07-01T10:00:00Z");
    assert_eq!(payload["updated_at"], "2026-07-01T10:00:00Z");
    // D9: no terminal tenant stamp, and no invented version key.
    assert!(payload.get("tenant_id").is_none(), "{payload}");
    assert!(payload.get("version").is_none(), "{payload}");
    assert!(payload.get("v").is_none(), "{payload}");
    // The backfill carries the primary's own profile, flagged primary.
    let backfill: Vec<_> = rows
        .iter()
        .filter(|(a, p)| a == "location.created" && p["id"] == primary_id.as_str())
        .collect();
    assert_eq!(backfill.len(), 1, "primary backfilled exactly once");
    assert_eq!(backfill[0].1["is_primary"], true);
    assert_eq!(backfill[0].1["name"], "Main Store");
}

#[test]
fn primary_backfill_is_emitted_once_across_mutations_and_sync() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    store
        .create_location_profile(&sync_profile("branch-2", "Branch 2"))
        .unwrap();
    store
        .create_location_profile(&sync_profile("branch-3", "Branch 3"))
        .unwrap();
    let rows = pending_location_rows(&store_db);
    assert_eq!(
        rows.iter().filter(|(_, p)| p["id"] == "default").count(),
        1,
        "a still-pending backfill is not duplicated: {rows:?}"
    );
    // Drain the queue, then mutate again: a synced backfill also counts as
    // emitted, so only the mutation's own row appears.
    store_db
        .execute(
            "UPDATE offline_queue SET status = 'synced', synced_at = '2026-07-02T00:00:00Z'",
            [],
        )
        .unwrap();
    store
        .update_location_profile("branch-2", "Branch Two", "1 St", "T", "IDR", "Asia/Jakarta")
        .unwrap();
    let rows = pending_location_rows(&store_db);
    assert_eq!(rows.len(), 1, "only the update row: {rows:?}");
    assert_eq!(rows[0].0, "location.updated");
    assert_eq!(rows[0].1["id"], "branch-2");
}

#[test]
fn updating_the_primary_enqueues_exactly_one_location_updated() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    let updated = store
        .update_location_profile(&id, "Renamed", "9 New St", "TAX-9", "idr", "Asia/Jakarta")
        .unwrap();
    let rows = pending_location_rows(&store_db);
    assert_eq!(
        rows.len(),
        1,
        "the primary's own update covers it: {rows:?}"
    );
    assert_eq!(rows[0].0, "location.updated");
    let payload = &rows[0].1;
    assert_eq!(payload["id"], id.as_str());
    assert_eq!(payload["name"], "Renamed");
    assert_eq!(
        payload["currency"], "IDR",
        "canonicalised like the stored row"
    );
    assert_eq!(payload["is_primary"], true);
    assert_eq!(payload["updated_at"], updated.updated_at.as_str());
    assert!(payload.get("tenant_id").is_none(), "{payload}");
}

#[test]
fn a_quota_refused_create_enqueues_nothing() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    // Free caps at 1 and the seed is that 1: the in-tx veto must roll the
    // queue rows back with the location row (atomicity, not cleanup).
    store.arm_creation_quota(QuotaDimension::Locations, SubscriptionTier::Free);
    let err = store
        .create_location_profile(&sync_profile("branch-2", "Branch 2"))
        .unwrap_err();
    assert!(matches!(err, CoreError::SubscriptionLimitExceeded(_)));
    assert_eq!(store.count_locations().unwrap(), 1);
    assert!(
        pending_location_rows(&store_db).is_empty(),
        "no created row and no primary backfill survive the rollback"
    );
}

#[test]
fn deleting_a_location_enqueues_location_deleted_with_id_only() {
    let store_db = migrations::fresh_db();
    let (store, primary_id) = setup(&store_db);
    store
        .create_location_profile(&sync_profile("branch-2", "Branch 2"))
        .unwrap();
    store_db
        .execute(
            "UPDATE offline_queue SET status = 'synced', synced_at = '2026-07-02T00:00:00Z'",
            [],
        )
        .unwrap();
    store.delete_location_profile("branch-2").unwrap();
    let rows = pending_location_rows(&store_db);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "location.deleted");
    assert_eq!(rows[0].1, serde_json::json!({ "id": "branch-2" }));
    // Refused deletes enqueue nothing.
    assert!(store.delete_location_profile(&primary_id).is_err());
    assert!(store.delete_location_profile("missing").is_err());
    assert_eq!(pending_location_rows(&store_db).len(), 1);
}

#[test]
fn provisioning_enqueues_location_created_for_the_provisioned_location() {
    use crate::db::provisioning::{
        LocationKind, ProvisionDeviceArgs, ProvisioningMode, provision_device,
    };
    let store_db = migrations::fresh_db();
    let args = ProvisionDeviceArgs {
        terminal_id: "dev-loc-quota-01".into(),
        location_name: "Sunset Cafe".into(),
        currency: "IDR".into(),
        timezone: "Asia/Jakarta".into(),
        owner_username: "Owner".into(),
        owner_display_name: "Adi".into(),
        owner_pin: "1234".into(),
        preset: "cafe".into(),
        features: vec!["store-pos".into()],
        location_kind: LocationKind::Restaurant,
        mode: ProvisioningMode::Local,
        tenant_id: None,
        device_credential_id: None,
        tax_preset: None,
        seed_sample_products: None,
    };
    let out = provision_device(&store_db, &args).unwrap();
    assert!(out.created);
    let rows = pending_location_rows(&store_db);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "location.created");
    assert_eq!(rows[0].1["id"], out.location_id.as_str());
    assert_eq!(rows[0].1["name"], "Sunset Cafe");
    assert_eq!(rows[0].1["currency"], "IDR");
    assert_eq!(rows[0].1["is_primary"], true);
    assert!(rows[0].1.get("tenant_id").is_none(), "{}", rows[0].1);
    // A replayed provisioning call emits nothing new.
    let replay = provision_device(&store_db, &args).unwrap();
    assert!(!replay.created);
    assert_eq!(pending_location_rows(&store_db).len(), 1);
}
#[test]
fn upsert_inserts_a_remote_location_without_enqueueing_or_stealing_primary() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let mut remote = sync_profile("branch-remote", "Remote Branch");
    remote.is_primary = true;
    remote.currency = "idr".into();
    let tx = store_db.unchecked_transaction().unwrap();
    assert!(store.upsert_location_profile_in_tx(&tx, &remote).unwrap());
    tx.commit().unwrap();
    let stored = store
        .get_location_profile("branch-remote")
        .unwrap()
        .unwrap();
    assert_eq!(stored.name, "Remote Branch");
    assert_eq!(stored.currency, "IDR", "canonicalised at the applier door");
    assert!(
        !stored.is_primary,
        "a local primary exists, so the remote primary flag is not stored"
    );
    assert!(store.get_primary_location().unwrap().unwrap().is_primary);
    assert!(
        pending_location_rows(&store_db).is_empty(),
        "the applier must not echo back into the queue"
    );
}

#[test]
fn upsert_stores_remote_primary_only_when_no_local_primary_exists() {
    let store_db = migrations::fresh_db();
    let store = Store::new(&store_db);
    let mut first = sync_profile("remote-main", "Remote Main");
    first.is_primary = true;
    let tx = store_db.unchecked_transaction().unwrap();
    assert!(store.upsert_location_profile_in_tx(&tx, &first).unwrap());
    tx.commit().unwrap();
    assert!(
        store
            .get_location_profile("remote-main")
            .unwrap()
            .unwrap()
            .is_primary
    );
    // A second remote primary (another terminal's) lands non-primary.
    let mut second = sync_profile("remote-other", "Remote Other");
    second.is_primary = true;
    let tx = store_db.unchecked_transaction().unwrap();
    assert!(store.upsert_location_profile_in_tx(&tx, &second).unwrap());
    tx.commit().unwrap();
    assert!(
        !store
            .get_location_profile("remote-other")
            .unwrap()
            .unwrap()
            .is_primary
    );
    assert_eq!(
        store
            .list_locations()
            .unwrap()
            .iter()
            .filter(|p| p.is_primary)
            .count(),
        1
    );
}

#[test]
fn upsert_never_demotes_the_local_primary_and_ignores_stale_updates() {
    let store_db = migrations::fresh_db();
    let (store, id) = setup(&store_db);
    let mut remote = sync_profile(&id, "Renamed Remotely");
    remote.is_primary = false;
    remote.updated_at = "2026-07-05T10:00:00Z".into();
    let tx = store_db.unchecked_transaction().unwrap();
    assert!(store.upsert_location_profile_in_tx(&tx, &remote).unwrap());
    tx.commit().unwrap();
    let stored = store.get_location_profile(&id).unwrap().unwrap();
    assert_eq!(stored.name, "Renamed Remotely");
    assert!(
        stored.is_primary,
        "remote non-primary must not demote local primary"
    );
    // Stale and replayed (equal-stamp) updates are no-ops, not errors.
    let mut stale = sync_profile(&id, "Stale Name");
    stale.updated_at = "2026-07-04T10:00:00Z".into();
    let tx = store_db.unchecked_transaction().unwrap();
    assert!(!store.upsert_location_profile_in_tx(&tx, &stale).unwrap());
    tx.commit().unwrap();
    let mut replay = sync_profile(&id, "Replay Name");
    replay.updated_at = "2026-07-05T10:00:00Z".into();
    let tx = store_db.unchecked_transaction().unwrap();
    assert!(!store.upsert_location_profile_in_tx(&tx, &replay).unwrap());
    tx.commit().unwrap();
    assert_eq!(
        store.get_location_profile(&id).unwrap().unwrap().name,
        "Renamed Remotely"
    );
    assert_eq!(pending_location_rows(&store_db), []);
}

#[test]
fn upsert_refuses_a_malformed_currency_and_writes_nothing() {
    let store_db = migrations::fresh_db();
    let (store, _) = setup(&store_db);
    let mut remote = sync_profile("branch-remote", "Remote Branch");
    remote.currency = "US".into();
    let tx = store_db.unchecked_transaction().unwrap();
    let err = store
        .upsert_location_profile_in_tx(&tx, &remote)
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "currency",
            ..
        }
    ));
    tx.rollback().unwrap();
    assert!(
        store
            .get_location_profile("branch-remote")
            .unwrap()
            .is_none()
    );
}

#[test]
fn delete_in_tx_applies_remote_delete_but_refuses_the_primary() {
    let store_db = migrations::fresh_db();
    let (store, primary_id) = setup(&store_db);
    store
        .create_location_profile(&sync_profile("branch-2", "Branch 2"))
        .unwrap();
    store_db.execute("DELETE FROM offline_queue", []).unwrap();
    let tx = store_db.unchecked_transaction().unwrap();
    assert!(
        store
            .delete_location_profile_in_tx(&tx, "branch-2")
            .unwrap()
    );
    // Replay of the same delete is an idempotent no-op.
    assert!(
        !store
            .delete_location_profile_in_tx(&tx, "branch-2")
            .unwrap()
    );
    tx.commit().unwrap();
    assert!(store.get_location_profile("branch-2").unwrap().is_none());
    assert!(
        pending_location_rows(&store_db).is_empty(),
        "the applier must not echo back into the queue"
    );
    // Remote delete of the primary mirrors the local refusal.
    let tx = store_db.unchecked_transaction().unwrap();
    let err = store
        .delete_location_profile_in_tx(&tx, &primary_id)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "id", .. }));
    tx.rollback().unwrap();
    assert!(store.get_location_profile(&primary_id).unwrap().is_some());
}

#[test]
fn non_boolean_is_primary_refuses_instead_of_projecting_primary() {
    // Twin/parity: every primary gate reads `is_primary = 1`
    // (get_primary_location, delete_location_profile_in_tx,
    // primary_elsewhere), so a stored 2/-1 is NOT primary there.
    // The projection must not disagree: `!= 0` reported it primary
    // (list sorted it first, local delete refused it as the
    // primary) and the sync upsert laundered it into a real
    // primary. Boolean B added a CHECK, so planting bypasses it to
    // prove the exact doors still refuse tampered/restored rows.
    for corrupt in [2, -1] {
        let store_db = migrations::fresh_db();
        let (store, primary_id) = setup(&store_db);
        store_db
            .execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        store_db
            .execute(
                "INSERT INTO locations (id, name, is_primary) VALUES ('corrupt', 'Corrupt', ?1)",
                [corrupt],
            )
            .unwrap();
        store_db
            .execute_batch("PRAGMA ignore_check_constraints = OFF;")
            .unwrap();
        // The = 1 gate twin: the seeded row is still THE primary.
        assert_eq!(
            store.get_primary_location().unwrap().unwrap().id,
            primary_id
        );
        let err = store.list_locations().unwrap_err();
        assert!(
            matches!(err, CoreError::Db(_)) && err.to_string().contains("is_primary"),
            "list must refuse stored {corrupt} by name, got {err:?}"
        );
        let err = store.get_location_profile("corrupt").unwrap_err();
        assert!(
            matches!(err, CoreError::Db(_)) && err.to_string().contains("is_primary"),
            "get must refuse stored {corrupt} by name, got {err:?}"
        );
        // Not "cannot delete the primary": the corrupt row is not
        // primary to any = 1 gate, so the refusal names the stored
        // value itself.
        let err = store.delete_location_profile("corrupt").unwrap_err();
        assert!(
            matches!(err, CoreError::Db(_)) && err.to_string().contains("is_primary"),
            "delete must refuse stored {corrupt} by name, got {err:?}"
        );
        // Pull-side delete must not treat the corrupt row as an
        // ordinary non-primary branch and delete it.
        let tx = store_db.unchecked_transaction().unwrap();
        let err = store
            .delete_location_profile_in_tx(&tx, "corrupt")
            .unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "is_primary",
                    ..
                }
            ),
            "pull delete must refuse stored {corrupt}, got {err:?}"
        );
        tx.rollback().unwrap();
        // Promoting the corrupt row must not launder it into a real
        // primary by overwriting the flag with 1, and the seeded
        // primary must survive the refusal.
        let err = store.set_primary_location("corrupt").unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "is_primary",
                    ..
                }
            ),
            "set-primary must refuse stored {corrupt}, got {err:?}"
        );
        assert_eq!(
            store.get_primary_location().unwrap().unwrap().id,
            primary_id
        );
        // Sync upsert must not launder the corrupt flag into a real
        // primary (with no other primary, `existing != 0` wrote 1).
        store_db
            .execute(
                "UPDATE locations SET is_primary = 0 WHERE id = 'default'",
                [],
            )
            .unwrap();
        let mut remote = sync_profile("corrupt", "Renamed");
        remote.updated_at = "2027-01-01T00:00:00Z".into();
        let tx = store_db.unchecked_transaction().unwrap();
        let err = store
            .upsert_location_profile_in_tx(&tx, &remote)
            .unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::Validation {
                    field: "is_primary",
                    ..
                }
            ),
            "upsert must refuse stored {corrupt}, got {err:?}"
        );
        tx.rollback().unwrap();
        let stored: i64 = store_db
            .query_row(
                "SELECT is_primary FROM locations WHERE id = 'corrupt'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, corrupt, "refusal must not rewrite the row");
    }
}
