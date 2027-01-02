//! Cross-layer boundary contract for the CRM vertical.
//!
//! Mirrors `modules/tax/tests/boundary_contract.rs` and
//! `modules/inventory/tests/boundary_contract.rs`: CRM was the module
//! without one, so its three copies of the module identity
//! (`manifest.json`, `Module::id()`, and the repository's namespace
//! owner) and its two customer doors (this crate's mirror repository
//! and `kasirmu_core`'s live `Store`) could drift apart with every
//! unit suite still green. These tests pin that boundary:
//!
//! 1. **Module registration** — `manifest.json` id must match the
//!    `Module` trait id and declare the documented permissions and
//!    capabilities. The repository derives its namespace grants from
//!    this same manifest, so an id drift there fails closed silently
//!    (no grants) rather than loudly.
//! 2. **Type identity** — the `kasirmu_core` and `foundation`
//!    re-exports are *the same type* as the `modules_crm` one
//!    (compile-time proof), so a forked `Customer` cannot compile.
//! 3. **DB behaviour parity** — a customer planted through either
//!    door reads back through the other with the same identity,
//!    contact, balance, and currency fields. The deliberate
//!    divergences (erased tombstone, stored-garbage refusal) live in
//!    the repository unit tests; this contract covers the live row
//!    both doors must agree on.
//! 4. **Serde wire shape** — `Customer` serializes the exact field
//!    names the kasirpkg import/export arms and the UI DTO declare,
//!    with email/phone as bare strings or null.

use foundation::contracts::Module;
use kasirmu_core::Customer as CoreCustomer;
use kasirmu_core::db::Store;
use kasirmu_core::migrations::fresh_db;
use modules_crm::{CrmModule, CrmService, Customer as ModuleCustomer};

// ── 1. Module registration contract ─────────────────────────────────

#[test]
fn manifest_id_matches_module_trait_id() {
    let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("manifest.json");
    let manifest = platform_kernel::ModuleManifest::load_from_file(&manifest_path)
        .expect("modules/crm/manifest.json must load and validate");

    assert_eq!(manifest.id, "crm", "manifest id must be stable");
    assert_eq!(
        manifest.id,
        CrmModule::new().id(),
        "manifest id must equal Module::id()"
    );
    // Exact sets, not presence (the terminal boundary twin pins the
    // same way): the repository derives its namespace grants from
    // this manifest, and every foreign `read:<module>` capability
    // becomes a real foreign-table read grant
    // (`Grants::from_capabilities`), so an added capability would
    // silently widen the customer repository past its own namespace
    // while a presence-only check stayed green. An added permission
    // likewise widens the declared RBAC surface unnoticed. CRM owns
    // `customers` and declares no foreign read, so the grant set
    // this manifest yields must stay empty.
    assert_eq!(
        manifest.permissions,
        vec!["crm:view".to_string(), "crm:edit".to_string()],
        "manifest must declare exactly the crm view/edit permissions"
    );
    assert_eq!(
        manifest.capabilities,
        vec!["read:crm".to_string(), "write:crm".to_string()],
        "manifest must declare exactly its own read/write capabilities, \
         no foreign read grant"
    );
    assert!(
        manifest.dependencies.is_empty(),
        "crm declares no module dependencies"
    );
}

// ── 2. Type identity contract ───────────────────────────────────────

/// Identity function used only for compile-time type-equality proofs.
fn identity<T>(t: T) -> T {
    t
}

#[test]
fn core_and_foundation_reexport_exact_module_type() {
    // These function-pointer assignments compile ONLY if the
    // kasirmu-core and foundation re-exports are literally the same
    // type as the modules_crm one. If someone forks `Customer` in any
    // of the three crates, this fails to build.
    let _core: fn(CoreCustomer) -> CoreCustomer = identity::<ModuleCustomer>;
    let _foundation: fn(foundation::Customer) -> foundation::Customer = identity::<ModuleCustomer>;
}

// ── 3. DB behaviour parity contract ─────────────────────────────────

#[test]
fn module_and_store_doors_agree_on_live_customer() {
    let mut conn = fresh_db();

    // Plant through the module door; read through the live core door.
    let planted = ModuleCustomer {
        id: "cust-boundary".into(),
        name: "Sari Dewi".into(),
        email: Some(foundation::Email::new("sari@example.com").unwrap()),
        phone: Some(foundation::Phone::new("+62-812-3456").unwrap()),
        loyalty_points: 40,
        total_spent_minor: 123_450,
        currency: "IDR".into(),
        notes: "prefers morning pickup".into(),
        created_at: "2025-01-02T03:04:05.000Z".into(),
        updated_at: "2025-06-07T08:09:10.000Z".into(),
    };
    CrmService::create_customer(&mut conn, &planted).unwrap();

    let store = Store::new(&conn);
    let via_core = store
        .get_customer("cust-boundary")
        .unwrap()
        .expect("core door must see the module-planted customer");
    assert_eq!(via_core.id, planted.id);
    assert_eq!(via_core.name, planted.name);
    assert_eq!(
        via_core.email.as_ref().map(|e| e.as_str()),
        Some("sari@example.com")
    );
    assert_eq!(
        via_core.phone.as_ref().map(|p| p.as_str()),
        Some("+62-812-3456")
    );
    assert_eq!(via_core.loyalty_points, 40);
    assert_eq!(via_core.total_spent_minor, 123_450);
    assert_eq!(via_core.currency, "IDR");
    assert_eq!(via_core.notes, "prefers morning pickup");
    assert_eq!(via_core.created_at, planted.created_at);
    assert_eq!(via_core.updated_at, planted.updated_at);

    // Plant through the live core door; read through the module door.
    let created = store
        .create_customer(
            "Budi",
            Some("budi@example.com"),
            Some("+62-813-7890"),
            Some("core-planted"),
        )
        .unwrap();
    let via_module = CrmService::get_customer(&conn, &created.id)
        .unwrap()
        .expect("module door must see the core-planted customer");
    assert_eq!(via_module.id, created.id);
    assert_eq!(via_module.name, "Budi");
    assert_eq!(
        via_module.email.as_ref().map(|e| e.as_str()),
        Some("budi@example.com")
    );
    assert_eq!(
        via_module.phone.as_ref().map(|p| p.as_str()),
        Some("+62-813-7890")
    );
    assert_eq!(via_module.loyalty_points, 0);
    assert_eq!(via_module.total_spent_minor, 0);
    assert_eq!(via_module.currency, created.currency);
    assert_eq!(via_module.notes, "core-planted");
    assert_eq!(via_module.created_at, created.created_at);
    assert_eq!(via_module.updated_at, created.updated_at);
}

// ── 4. Serde wire shape contract ────────────────────────────────────

#[test]
fn customer_serializes_exact_wire_field_names() {
    let customer = ModuleCustomer {
        id: "cust-wire".into(),
        name: "Wire".into(),
        email: Some(foundation::Email::new("wire@example.com").unwrap()),
        phone: None,
        loyalty_points: 7,
        total_spent_minor: 8900,
        currency: "IDR".into(),
        notes: String::default(),
        created_at: "2025-01-02T03:04:05.000Z".into(),
        updated_at: "2025-01-02T03:04:05.000Z".into(),
    };
    let value = serde_json::to_value(&customer).unwrap();
    let object = value.as_object().expect("Customer serializes as an object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "created_at",
            "currency",
            "email",
            "id",
            "loyalty_points",
            "name",
            "notes",
            "phone",
            "total_spent_minor",
            "updated_at",
        ],
        "Customer wire field names must not drift"
    );
    assert_eq!(object["email"], "wire@example.com");
    assert!(object["phone"].is_null(), "absent phone serializes as null");
    assert_eq!(object["loyalty_points"], 7);
    assert_eq!(object["total_spent_minor"], 8900);

    // The wire shape round-trips through the same type the import
    // arms decode, with no field silently dropped or defaulted.
    let decoded: ModuleCustomer = serde_json::from_value(value).unwrap();
    assert_eq!(decoded, customer);
}
