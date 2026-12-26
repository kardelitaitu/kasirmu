//! Unit tests for workspace CRUD and quota enforcement in topology Apply.
//!
//! Covers KDS screen quota, POS instance quota, archive recycling,
//! `quota_suspended` status, update-only skip path, Enterprise unlimited.

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::subscription::SubscriptionTier;
use kasirmu_core::workspace_type::KDS;

/// Seed a workspace instance directly in the store DB for quota-setup fixtures.
fn seed_workspace(
    ctx: &BridgeCtx<'_>,
    id: &str,
    type_key: &str,
    store_id: &str,
    name: &str,
    status: &str,
) {
    let conn = ctx
        .db_manager
        .open_store(store_id)
        .expect("open store for seeding");
    let db = conn.lock().expect("store db lock for seeding");
    db.execute(
        "INSERT OR IGNORE INTO workspace_instances \
         (id, type_key, location_id, name, status, last_accessed_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        rusqlite::params![id, type_key, store_id, name, status],
    )
    .expect("seed workspace instance");
}

#[test]
fn apply_workspace_crud_enforces_kds_screen_quota_on_pro() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    // `TestBridge::new()` seeds 1 default `store-pos` and 1 default `kds` screen in "default".
    // On Pro tier, max_kds_screens is 2.
    // 1. Creating 1 additional KDS screen brings total to 2 -> succeeds.
    let one_kds = vec![CreateInstanceRequest {
        id: "kds-second".into(),
        type_key: KDS.to_string(),
        store_id: store_id.into(),
        name: "Kitchen Display 2".into(),
        description: None,
        colour: None,
        purpose_key: None,
    }];
    let result = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Pro, &one_kds, &[], &[]);
    assert!(
        result.is_ok(),
        "Pro allows up to 2 KDS screens (current 1 + requested 1 = 2): {result:?}"
    );

    // 2. Attempting to create 2 additional KDS screens (projected 1 + 2 = 3) -> rejected by KDS quota.
    let two_more_kds = vec![
        CreateInstanceRequest {
            id: "kds-overflow-1".into(),
            type_key: KDS.to_string(),
            store_id: store_id.into(),
            name: "Kitchen Display 3".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "kds-overflow-2".into(),
            type_key: KDS.to_string(),
            store_id: store_id.into(),
            name: "Kitchen Display 4".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
    ];
    let err = apply_workspace_crud(
        &ctx,
        store_id,
        SubscriptionTier::Pro,
        &two_more_kds,
        &[],
        &[],
    )
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("KDS screen quota exceeded: limit 2"),
        "expected KDS quota error, got: {err}"
    );

    // 3. Premium tier allows unlimited KDS screens -> succeeds with 2 more KDS.
    let result_premium = apply_workspace_crud(
        &ctx,
        store_id,
        SubscriptionTier::Premium,
        &two_more_kds,
        &[],
        &[],
    );
    assert!(
        result_premium.is_ok(),
        "Premium tier has unlimited KDS screens: {result_premium:?}"
    );
}

#[test]
fn apply_workspace_crud_kds_creation_does_not_consume_pos_register_quota() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    // `TestBridge::new()` seeds baseline workspaces into "default":
    // 2 POS instances (store-pos, restaurant-pos) and 1 KDS screen.
    // On Pro tier:
    // - max_pos_instances is 5. With 2 current, 3 more POS registers reach the exact limit (2 + 3 = 5).
    // - max_kds_screens is 2. With 1 current, 1 more KDS screen reaches the exact limit (1 + 1 = 2).
    //
    // If KDS creations were mistakenly counted in POS quota (the prior bug),
    // requested POS would be 3 POS + 1 KDS = 4, bringing projected POS to 2 + 4 = 6 > 5 and failing.
    // With KDS separated from POS, both quotas are satisfied (projected POS = 5, projected KDS = 2).
    let mixed_batch = vec![
        CreateInstanceRequest {
            id: "pos-reg-3".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "Register 3".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "pos-reg-4".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "Register 4".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "pos-reg-5".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "Register 5".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "kds-2".into(),
            type_key: KDS.to_string(),
            store_id: store_id.into(),
            name: "Kitchen Display 2".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
    ];

    let result = apply_workspace_crud(
        &ctx,
        store_id,
        SubscriptionTier::Pro,
        &mixed_batch,
        &[],
        &[],
    );
    assert!(
        result.is_ok(),
        "mixed batch of 3 POS registers and 1 KDS screen should succeed without quota collision: {result:?}"
    );

    // Adding one MORE POS register now exceeds the Pro POS quota (5 current + 1 requested = 6 > 5).
    let fourth_pos = vec![CreateInstanceRequest {
        id: "pos-reg-6".into(),
        type_key: "store-pos".into(),
        store_id: store_id.into(),
        name: "Register 6".into(),
        description: None,
        colour: None,
        purpose_key: None,
    }];
    let err = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Pro, &fourth_pos, &[], &[])
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("workspace instance quota exceeded: limit 5"),
        "expected POS quota limit 5 error, got: {err}"
    );
}

/// Archiving a KDS screen must FREE quota for a new KDS creation.
///
/// Pro tier has max_kds_screens = 2, starting with 1 active.
/// Archive the active KDS (decrement by 1), then create 2 new KDS screens.
/// Projected: (current 1 - archived 1 + created 2) = 2 ≤ limit 2 → succeeds.
#[test]
fn apply_workspace_crud_archive_frees_kds_quota() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    // Archive the seeded default-kds, then create 2 new KDS screens.
    // Archived reduces the count: projected = 1 - 1 + 2 = 2 ≤ 2 → ok.
    let two_new_kds = vec![
        CreateInstanceRequest {
            id: "kds-replacement-1".into(),
            type_key: KDS.to_string(),
            store_id: store_id.into(),
            name: "Fry Station".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "kds-replacement-2".into(),
            type_key: KDS.to_string(),
            store_id: store_id.into(),
            name: "Grill Station".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
    ];

    let result = apply_workspace_crud(
        &ctx,
        store_id,
        SubscriptionTier::Pro,
        &two_new_kds,
        &[],
        &["default-kds".to_string()],
    );
    assert!(
        result.is_ok(),
        "archiving 1 KDS + creating 2 must succeed (projected 2 ≤ limit 2): {result:?}"
    );
}

/// Archiving a POS register must FREE quota for a new POS creation.
///
/// Pro tier has max_pos_instances = 5, starting with 2 POS + 1 KDS.
/// Archive the restaurant-pos (1 freed), create 4 new store-pos.
/// Projected POS = 2 - 1 + 4 = 5 ≤ 5 → ok (without the archive, 2+4=6 > 5).
#[test]
fn apply_workspace_crud_archive_frees_pos_quota() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    let four_new_pos = vec![
        CreateInstanceRequest {
            id: "pos-new-1".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "POS 1".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "pos-new-2".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "POS 2".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "pos-new-3".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "POS 3".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "pos-new-4".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "POS 4".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
    ];

    let result = apply_workspace_crud(
        &ctx,
        store_id,
        SubscriptionTier::Pro,
        &four_new_pos,
        &[],
        // Archive the seeded restaurant-pos to free one slot.
        &["default-restaurant-pos".to_string()],
    );
    assert!(
        result.is_ok(),
        "archiving 1 POS + creating 4 must succeed (projected 5 ≤ limit 5): {result:?}"
    );
}

/// A `quota_suspended` KDS screen must NOT count as active, so creating
/// additional KDS screens past the normal limit succeeds when one is suspended.
#[test]
fn apply_workspace_crud_quota_suspended_kds_does_not_consume_quota() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    // Seed a second KDS screen with `quota_suspended` status.
    // The existing active KDS + this suspended one = 1 active. Pro limit is 2.
    seed_workspace(
        &ctx,
        "kds-suspended",
        "kds",
        store_id,
        "Suspended KDS",
        "quota_suspended",
    );

    // Creating 1 additional KDS brings active total to 2 → ok.
    let one_kds = vec![CreateInstanceRequest {
        id: "kds-after-suspend".into(),
        type_key: KDS.to_string(),
        store_id: store_id.into(),
        name: "KDS After Suspend".into(),
        description: None,
        colour: None,
        purpose_key: None,
    }];
    let result = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Pro, &one_kds, &[], &[]);
    assert!(
        result.is_ok(),
        "suspended KDS must not count toward quota: {result:?}"
    );

    // Now the active total is 2. Creating one more must be rejected (3 > 2).
    let overflow = vec![CreateInstanceRequest {
        id: "kds-overflow-suspend".into(),
        type_key: KDS.to_string(),
        store_id: store_id.into(),
        name: "Overflow".into(),
        description: None,
        colour: None,
        purpose_key: None,
    }];
    let err = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Pro, &overflow, &[], &[])
        .unwrap_err();
    assert!(
        err.to_string().contains("KDS screen quota exceeded"),
        "after reaching active limit, another KDS must be rejected: {err}"
    );
}

/// A `quota_suspended` POS register must not count as active for POS quota.
#[test]
fn apply_workspace_crud_quota_suspended_pos_does_not_consume_quota() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    // Baseline: 2 active POS. Seed one more as `quota_suspended`.
    seed_workspace(
        &ctx,
        "pos-suspended",
        "store-pos",
        store_id,
        "Suspended POS",
        "quota_suspended",
    );

    // Pro max_pos_instances = 5. 2 active + 3 more = 5 → ok.
    let three_new = vec![
        CreateInstanceRequest {
            id: "pos-post-suspend-1".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "POS A".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "pos-post-suspend-2".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "POS B".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
        CreateInstanceRequest {
            id: "pos-post-suspend-3".into(),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: "POS C".into(),
            description: None,
            colour: None,
            purpose_key: None,
        },
    ];
    let result = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Pro, &three_new, &[], &[]);
    assert!(
        result.is_ok(),
        "suspended POS must not count toward quota: {result:?}"
    );

    // 5 active now. One more overflows.
    let overflow = vec![CreateInstanceRequest {
        id: "pos-overflow-suspend".into(),
        type_key: "store-pos".into(),
        store_id: store_id.into(),
        name: "Overflow".into(),
        description: None,
        colour: None,
        purpose_key: None,
    }];
    let err = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Pro, &overflow, &[], &[])
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("workspace instance quota exceeded"),
        "after reaching active limit, another POS must be rejected: {err}"
    );
}

/// Topology edits with ZERO creates and ZERO archives must skip the
/// quota check entirely — the user is reorganising, not growing.
///
/// Even at the Pro tier with the KDS quota saturated at 2, a rename
/// update (no creates, no archives) must not be rejected.
#[test]
fn apply_workspace_crud_update_only_skips_quota_check() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    // Seed a second KDS so the Pro tier is already at its limit of 2.
    seed_workspace(&ctx, "kds-extra", "kds", store_id, "Extra KDS", "active");

    // Update only: no creates, no archives. Must pass even though quota is saturated.
    let updates = vec![UpdateInstanceRequest {
        id: "default-kds".into(),
        name: "Renamed KDS".into(),
        purpose_key: None,
    }];
    let result = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Pro, &[], &updates, &[]);
    assert!(
        result.is_ok(),
        "update-only topology edit must not be blocked by quota: {result:?}"
    );
}

/// Enterprise tier allows unlimited KDS screens (max_kds_screens = None).
/// Must succeed even with many simultaneous KDS creations.
#[test]
fn apply_workspace_crud_enterprise_allows_unlimited_kds() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    // Enterprise has no KDS limit. Even creating 10 KDS screens must succeed.
    let ten_kds: Vec<CreateInstanceRequest> = (1..=10)
        .map(|i| CreateInstanceRequest {
            id: format!("kds-ent-{i}"),
            type_key: KDS.to_string(),
            store_id: store_id.into(),
            name: format!("Enterprise KDS {i}"),
            description: None,
            colour: None,
            purpose_key: None,
        })
        .collect();

    let result = apply_workspace_crud(
        &ctx,
        store_id,
        SubscriptionTier::Enterprise,
        &ten_kds,
        &[],
        &[],
    );
    assert!(
        result.is_ok(),
        "Enterprise must allow unlimited KDS screens: {result:?}"
    );
}

/// Enterprise tier allows unlimited POS instances (max_pos_instances = None).
#[test]
fn apply_workspace_crud_enterprise_allows_unlimited_pos() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    let ten_pos: Vec<CreateInstanceRequest> = (1..=10)
        .map(|i| CreateInstanceRequest {
            id: format!("pos-ent-{i}"),
            type_key: "store-pos".into(),
            store_id: store_id.into(),
            name: format!("Enterprise POS {i}"),
            description: None,
            colour: None,
            purpose_key: None,
        })
        .collect();

    let result = apply_workspace_crud(
        &ctx,
        store_id,
        SubscriptionTier::Enterprise,
        &ten_pos,
        &[],
        &[],
    );
    assert!(
        result.is_ok(),
        "Enterprise must allow unlimited POS instances: {result:?}"
    );
}

/// Free tier has max_kds_screens = 0, so ANY KDS creation is rejected.
#[test]
fn apply_workspace_crud_free_tier_rejects_any_kds() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let store_id = "default";

    let one_kds = vec![CreateInstanceRequest {
        id: "kds-free".into(),
        type_key: KDS.to_string(),
        store_id: store_id.into(),
        name: "KDS on Free".into(),
        description: None,
        colour: None,
        purpose_key: None,
    }];
    let err = apply_workspace_crud(&ctx, store_id, SubscriptionTier::Free, &one_kds, &[], &[])
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("does not allow workspace type kds")
            || err.to_string().contains("KDS screen quota exceeded"),
        "Free tier must reject any KDS creation: {err}"
    );
}

// ── topo15: CRUD refusal paths and batch atomicity ──────────────────
//
// The quota cases above cover the counting; these cover the validation
// boundary in front of it. Every refusal must be the right variant AND
// leave the store DB byte-identical in the rows it would have touched —
// Apply is all-or-nothing, so a half-applied batch is the bug class.

fn topo15_creation(id: &str, type_key: &str, store_id: &str) -> CreateInstanceRequest {
    CreateInstanceRequest {
        id: id.into(),
        type_key: type_key.into(),
        store_id: store_id.into(),
        name: format!("Workspace {id}"),
        description: None,
        colour: None,
        purpose_key: None,
    }
}

fn topo15_row_field(ctx: &BridgeCtx<'_>, id: &str, column: &str) -> Option<String> {
    let conn = ctx.db_manager.open_store("default").unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        &format!("SELECT {column} FROM workspace_instances WHERE id = ?1"),
        rusqlite::params![id],
        |row| row.get::<_, Option<String>>(0),
    )
    .ok()
    .flatten()
}

fn topo15_seed_foreign_owned(ctx: &BridgeCtx<'_>, id: &str) {
    // A row physically in the default store DB but owned by another store:
    // the ownership check, not the file location, is the boundary.
    let conn = ctx.db_manager.open_store("default").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO locations (id, name) VALUES ('other-store', 'Other Store')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO workspace_instances \
         (id, type_key, location_id, name, status, last_accessed_at) \
         VALUES (?1, 'store-pos', 'other-store', 'Foreign', 'active', \
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        rusqlite::params![id],
    )
    .unwrap();
}

#[test]
fn topo15_crud_empty_creation_fields_refuse_without_write() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    for mut creation in [
        topo15_creation("", "store-pos", "default"),
        topo15_creation("ws-1", "  ", "default"),
        topo15_creation("ws-1", "store-pos", ""),
        topo15_creation("ws-1", "store-pos", "default"),
    ] {
        if creation.id == "ws-1"
            && creation.type_key == "store-pos"
            && !creation.store_id.is_empty()
        {
            creation.name = "   ".into();
        }
        let err = apply_workspace_crud(
            &ctx,
            "default",
            SubscriptionTier::Premium,
            &[creation],
            &[],
            &[],
        )
        .unwrap_err();
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "blank creation fields must refuse as Invalid, got {err:?}"
        );
    }
    assert_eq!(topo15_row_field(&ctx, "ws-1", "name"), None);
}

#[test]
fn topo15_crud_creation_for_other_store_is_permission_denied() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let creation = topo15_creation("ws-foreign", "store-pos", "other-store");
    let err = apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &[creation],
        &[],
        &[],
    )
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(message) if message.contains("other-store")),
        "cross-store creation must be denied naming the target store"
    );
    assert_eq!(topo15_row_field(&ctx, "ws-foreign", "name"), None);
}

#[test]
fn topo15_crud_tier_disallowed_type_is_permission_denied() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    // Warehouse is Premium+; Pro must refuse at the type gate, before quota.
    let creation = topo15_creation("ws-wh", "warehouse", "default");
    let err = apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Pro,
        &[creation],
        &[],
        &[],
    )
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(message) if message.contains("warehouse")),
        "tier-disallowed type must be denied naming the type"
    );
    assert_eq!(topo15_row_field(&ctx, "ws-wh", "name"), None);
    // The same creation is legitimate on Premium.
    let creation = topo15_creation("ws-wh", "warehouse", "default");
    apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &[creation],
        &[],
        &[],
    )
    .unwrap();
    assert_eq!(
        topo15_row_field(&ctx, "ws-wh", "status").as_deref(),
        Some("active")
    );
}

#[test]
fn topo15_crud_empty_creation_purpose_refuses_without_write() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let mut creation = topo15_creation("ws-purpose", "store-pos", "default");
    creation.purpose_key = Some("   ".into());
    let err = apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &[creation],
        &[],
        &[],
    )
    .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)));
    assert_eq!(topo15_row_field(&ctx, "ws-purpose", "name"), None);
}

#[test]
fn topo15_crud_update_unknown_or_foreign_workspace_denied() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_foreign_owned(&ctx, "ws-foreign");
    for id in ["no-such-workspace", "ws-foreign"] {
        let updates = vec![UpdateInstanceRequest {
            id: id.into(),
            name: "Renamed".into(),
            purpose_key: None,
        }];
        let err = apply_workspace_crud(
            &ctx,
            "default",
            SubscriptionTier::Premium,
            &[],
            &updates,
            &[],
        )
        .unwrap_err();
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "updating {id} from the wrong store must be denied, got {err:?}"
        );
    }
    assert_eq!(
        topo15_row_field(&ctx, "ws-foreign", "name").as_deref(),
        Some("Foreign"),
        "a denied update must not rename the foreign row"
    );
}

#[test]
fn topo15_crud_archive_unknown_or_foreign_workspace_denied() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    topo15_seed_foreign_owned(&ctx, "ws-foreign");
    for id in ["no-such-workspace", "ws-foreign"] {
        let err = apply_workspace_crud(
            &ctx,
            "default",
            SubscriptionTier::Premium,
            &[],
            &[],
            &[id.to_string()],
        )
        .unwrap_err();
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "archiving {id} from the wrong store must be denied, got {err:?}"
        );
    }
    assert_eq!(
        topo15_row_field(&ctx, "ws-foreign", "status").as_deref(),
        Some("active"),
        "a denied archive must not change the foreign row"
    );
}

#[test]
fn topo15_crud_duplicate_creation_id_rolls_back_whole_batch() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    // Second creation collides with the seeded register; the first
    // creation in the same batch must roll back with it.
    let batch = vec![
        topo15_creation("ws-first", "store-pos", "default"),
        topo15_creation("default-store-pos", "store-pos", "default"),
    ];
    let err = apply_workspace_crud(&ctx, "default", SubscriptionTier::Premium, &batch, &[], &[])
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Internal(ref message) if message.contains("already exists")),
        "duplicate id must refuse as Internal, got {err:?}"
    );
    assert_eq!(
        topo15_row_field(&ctx, "ws-first", "name"),
        None,
        "batch atomicity: the earlier creation must not survive"
    );

    // Duplicates within the batch itself refuse the same way.
    let batch = vec![
        topo15_creation("ws-twice", "store-pos", "default"),
        topo15_creation("ws-twice", "store-pos", "default"),
    ];
    assert!(
        apply_workspace_crud(&ctx, "default", SubscriptionTier::Premium, &batch, &[], &[],)
            .is_err()
    );
    assert_eq!(topo15_row_field(&ctx, "ws-twice", "name"), None);
}

#[test]
fn topo15_crud_create_persists_optional_fields_and_defaults() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let mut full = topo15_creation("ws-full", "admin", "default");
    full.description = Some("Back office".into());
    full.colour = Some("#ff8800".into());
    full.purpose_key = Some("ops".into());
    let bare = topo15_creation("ws-bare", "admin", "default");
    apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &[full, bare],
        &[],
        &[],
    )
    .unwrap();
    assert_eq!(
        topo15_row_field(&ctx, "ws-full", "description").as_deref(),
        Some("Back office")
    );
    assert_eq!(
        topo15_row_field(&ctx, "ws-full", "colour").as_deref(),
        Some("#ff8800")
    );
    assert_eq!(
        topo15_row_field(&ctx, "ws-full", "purpose_key").as_deref(),
        Some("ops")
    );
    assert_eq!(
        topo15_row_field(&ctx, "ws-bare", "description").as_deref(),
        Some("")
    );
    assert_eq!(topo15_row_field(&ctx, "ws-bare", "colour"), None);
    assert_eq!(
        topo15_row_field(&ctx, "ws-bare", "purpose_key").as_deref(),
        Some("general")
    );
}

#[test]
fn topo15_crud_update_rename_and_purpose_and_empty_purpose_rollback() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let updates = vec![UpdateInstanceRequest {
        id: "default-kds".into(),
        name: "Grill Display".into(),
        purpose_key: Some("kitchen".into()),
    }];
    apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &[],
        &updates,
        &[],
    )
    .unwrap();
    assert_eq!(
        topo15_row_field(&ctx, "default-kds", "name").as_deref(),
        Some("Grill Display")
    );
    assert_eq!(
        topo15_row_field(&ctx, "default-kds", "purpose_key").as_deref(),
        Some("kitchen")
    );

    // Empty purpose refuses AND rolls the rename in the same batch back.
    let updates = vec![UpdateInstanceRequest {
        id: "default-kds".into(),
        name: "Should Not Stick".into(),
        purpose_key: Some("  ".into()),
    }];
    let err = apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &[],
        &updates,
        &[],
    )
    .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)));
    assert_eq!(
        topo15_row_field(&ctx, "default-kds", "name").as_deref(),
        Some("Grill Display"),
        "a refused purpose must roll back the rename"
    );
}

#[test]
fn topo15_crud_mixed_batch_create_update_archive_commits_together() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let creations = vec![topo15_creation("ws-new", "store-pos", "default")];
    let updates = vec![UpdateInstanceRequest {
        id: "default-admin".into(),
        name: "Office".into(),
        purpose_key: None,
    }];
    apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &creations,
        &updates,
        &["default-warehouse".to_string()],
    )
    .unwrap();
    assert_eq!(
        topo15_row_field(&ctx, "ws-new", "status").as_deref(),
        Some("active")
    );
    assert_eq!(
        topo15_row_field(&ctx, "default-admin", "name").as_deref(),
        Some("Office")
    );
    assert_eq!(
        topo15_row_field(&ctx, "default-warehouse", "status").as_deref(),
        Some("archived")
    );
}

#[test]
fn topo15_crud_empty_batch_is_ok_and_duplicate_archive_is_idempotent() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    apply_workspace_crud(&ctx, "default", SubscriptionTier::Free, &[], &[], &[]).unwrap();
    // The same archive listed twice (canvas diff artefact) archives once
    // and does not error the batch.
    apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Premium,
        &[],
        &[],
        &["default-kds".to_string(), "default-kds".to_string()],
    )
    .unwrap();
    assert_eq!(
        topo15_row_field(&ctx, "default-kds", "status").as_deref(),
        Some("archived")
    );
}

#[test]
fn topo15_crud_archiving_suspended_pos_does_not_free_quota() {
    // Only an ACTIVE archived register frees a slot: a quota_suspended
    // register was not consuming one, so archiving it must not let the
    // batch project under the limit.
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    seed_workspace(
        &ctx,
        "pos-suspended",
        "store-pos",
        "default",
        "Suspended POS",
        "quota_suspended",
    );
    // Pro limit 5, active 2: creating 4 projects to 6 unless the suspended
    // archive wrongly frees one (then 5).
    let four_new: Vec<CreateInstanceRequest> = (1..=4)
        .map(|i| topo15_creation(&format!("pos-new-{i}"), "store-pos", "default"))
        .collect();
    let err = apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Pro,
        &four_new,
        &[],
        &["pos-suspended".to_string()],
    )
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(ref message) if message.contains("quota exceeded")),
        "archiving a suspended register must not free quota, got {err:?}"
    );
    assert_eq!(topo15_row_field(&ctx, "pos-new-1", "name"), None);
    assert_eq!(
        topo15_row_field(&ctx, "pos-suspended", "status").as_deref(),
        Some("quota_suspended"),
        "a quota-refused batch must not archive anything"
    );
}

#[test]
fn topo15_crud_archiving_suspended_kds_does_not_free_quota() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    seed_workspace(
        &ctx,
        "kds-suspended",
        "kds",
        "default",
        "Suspended KDS",
        "quota_suspended",
    );
    // Pro KDS limit 2, active 1: creating 2 projects to 3 unless the
    // suspended archive wrongly frees one (then 2).
    let two_new = vec![
        topo15_creation("kds-new-1", KDS, "default"),
        topo15_creation("kds-new-2", KDS, "default"),
    ];
    let err = apply_workspace_crud(
        &ctx,
        "default",
        SubscriptionTier::Pro,
        &two_new,
        &[],
        &["kds-suspended".to_string()],
    )
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(ref message) if message.contains("KDS screen quota exceeded")),
        "archiving a suspended KDS must not free quota, got {err:?}"
    );
    assert_eq!(topo15_row_field(&ctx, "kds-new-1", "name"), None);
}
