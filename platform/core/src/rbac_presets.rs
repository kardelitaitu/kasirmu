/*
last audited 31-08-26 by RSA-Agent (user-role campaign, FINAL verification pass)
crate: platform-core | status: SAFE | lint: CLEAN
findings: static data tables only (no unsafe/unwrap/expect) — B-1 CLOSED: Manager and Admin presets now grant terminals:read explicitly (view follows manage, never a family wildcard), pinned by the terminal_read_follows_terminal_manage_b1 test alongside the six ADR #35 presets (Owner=*; Manager broad; Staff checkout-only; Admin explicit, never wildcard, no staff:delete; Auditor read-only; Custom empty); ALL_ENFORCED (83 keys at audit; 84 since the 2026-09-07 memo:stop ruling) still bidirectionally anchored to the registry by the inventory suite; evidence: 317 + 4 platform-core tests green
next: none — campaign closed for this file | perf: n/a — compile-time constants
*/
//! Built-in role presets and the enforced-permission inventory for
//! `platform_core::rbac` — the static authorization data tables,
//! extracted from `rbac.rs` to keep files small (F-018).
//!
//! Key items:
//! - [`ROLE_PRESETS`] — the bundled role presets for bulk seeding
//! - [`ALL_ENFORCED`] — every enforced permission key (spec 0046)
//!
//! Invariants: the permission_registry inventory test fails if these
//! tables and the registry drift apart.

use super::RolePreset;
use super::builtin_roles;
use super::permissions;
/// Whether `id` names a preset role rather than an authored one.
///
/// The preset table is the authority, so this cannot disagree with what
/// seeding writes: the [`RolePreset`] ids are exactly the rows
/// `Store::seed_default_roles` upserts, re-syncing name, description and
/// permissions from the preset on every run. A hand-edited grant list on
/// one of those ids is therefore destroyed the next time seeding runs —
/// which is reachable from the UI (`seed_default_roles_scoped`), not only
/// from first-run bootstrap. Custom-role authoring refuses these ids so
/// that no user-authored state can sit under a row the seeder owns.
///
/// Note `role-custom` is itself a preset (the empty-grant placeholder the
/// role picker offers), so "custom" in a role's *name* does not make the
/// row authored. Only ids outside this table are.
#[must_use]
pub fn is_builtin_role_id(id: &str) -> bool {
    ROLE_PRESETS.iter().any(|preset| preset.id == id)
}

/// Whether `role_id` is a role that sees EVERY workspace in its store, rather
/// than only the ones explicitly assigned to it.
///
/// MSL-21: this set was written out by hand in three places —
/// `db::workspaces_instances::list_workspaces_inner`, its sibling
/// `can_access_instance`, and `db::workspaces::list_workspaces_legacy` — each as
/// a chain of string literals, and each carrying three ids that are NOT role ids
/// (`admin`, `manager`, `auditor`; every preset id is `role-`-prefixed, and
/// `users.role_id` is `REFERENCES roles(id)`). Those arms were dead in all three
/// copies. One definition means the set cannot fork, and a taxonomy change lands
/// in one place.
///
/// **`role-staff` is deliberately NOT in this set.** A staff user must resolve
/// access through an explicit `user_workspace_instances` assignment or the
/// `role_workspace_types` fallback, so they can only open workspaces someone
/// assigned to them — never the full store listing. `role-custom` is likewise
/// absent: an authored role's reach is whatever its grants say, not a blanket
/// bypass.
#[must_use]
pub fn role_bypasses_workspace_assignment(role_id: &str) -> bool {
    matches!(
        role_id,
        builtin_roles::OWNER
            | builtin_roles::ADMIN
            | builtin_roles::MANAGER
            | builtin_roles::AUDITOR
    )
}

/// All built-in role presets bundled together for bulk seeding.
pub const ROLE_PRESETS: &[RolePreset] = &[
    RolePreset {
        id: builtin_roles::OWNER,
        name: "Owner",
        description: "Full access to all features and settings.",
        permissions: &["*"],
    },
    RolePreset {
        id: builtin_roles::MANAGER,
        name: "Manager",
        description: "Can manage products, inventory, sales, staff, and settings.",
        permissions: &[
            permissions::SALES_PROCESS,
            permissions::SALES_VOID,
            permissions::SALES_REFUND,
            permissions::SALES_VIEW,
            permissions::SALES_DISCOUNT,
            permissions::SALES_SPLIT,
            permissions::SALES_OVERRIDE_PRICE,
            permissions::PRODUCTS_CREATE,
            permissions::PRODUCTS_READ,
            permissions::PRODUCTS_UPDATE,
            permissions::PRODUCTS_DELETE,
            permissions::PRODUCTS_IMPORT,
            permissions::PRODUCTS_EXPORT,
            permissions::PRODUCTS_CRUD,
            permissions::PRODUCTS_EDIT_COST,
            permissions::INVENTORY_VIEW,
            permissions::INVENTORY_ADJUST,
            permissions::INVENTORY_TRANSFER,
            permissions::INVENTORY_COUNT,
            permissions::INVENTORY_LOCATIONS_MANAGE,
            permissions::STAFF_READ,
            permissions::STAFF_CREATE,
            permissions::STAFF_UPDATE,
            permissions::STAFF_READ_IDENTITY,
            permissions::STAFF_READ_PAYROLL,
            permissions::STAFF_EDIT_NOTES,
            permissions::SETTINGS_READ,
            permissions::SETTINGS_EDIT,
            permissions::REPORTS_VIEW,
            permissions::REPORTS_EXPORT,
            permissions::REPORTS_SCHEDULE,
            permissions::ANALYTICS_VIEW,
            permissions::SHIFTS_OPEN,
            permissions::SHIFTS_CLOSE,
            permissions::SHIFTS_VIEW_ANY,
            permissions::AUDIT_VIEW,
            permissions::AUDIT_EXPORT,
            permissions::PAYMENTS_CASH,
            permissions::PAYMENTS_CARD,
            permissions::PAYMENTS_REFUND,
            permissions::PAYMENTS_SETTLE,
            permissions::CUSTOMERS_CREATE,
            permissions::CUSTOMERS_VIEW,
            permissions::CUSTOMERS_EDIT,
            permissions::CUSTOMERS_DELETE,
            permissions::LOYALTY_VIEW,
            permissions::LOYALTY_EARN,
            permissions::LOYALTY_REDEEM,
            permissions::LOYALTY_MANAGE,
            permissions::GIFTCARDS_REDEEM,
            permissions::TABLES_ASSIGN,
            permissions::TABLES_MERGE,
            permissions::TABLES_SPLIT,
            permissions::TABLES_CLOSE,
            permissions::TABLES_CREATE,
            permissions::TABLES_EDIT,
            permissions::TABLES_DELETE,
            permissions::DISCOUNTS_APPLY,
            permissions::DISCOUNTS_CREATE,
            permissions::DISCOUNTS_MANAGE,
            permissions::WORKSPACES_SWITCH,
            permissions::PROMOTIONS_CREATE,
            permissions::PROMOTIONS_EDIT,
            permissions::PROMOTIONS_DELETE,
            permissions::PROMOTIONS_APPLY,
            permissions::TERMINALS_REGISTER,
            permissions::TERMINALS_EDIT,
            permissions::TERMINALS_DELETE,
            // B-1: these roles register/edit/delete terminals, so they must
            // also pass the 7 read gates (list/get/ping/overrides/
            // profiles/device-binding) — view follows manage.
            permissions::TERMINALS_READ,
            permissions::KDS_VIEW,
            permissions::KDS_UPDATE,
            // Phase 2 Memo lifecycle: Location Memo is manager+ within the
            // assignment scope (Organization Memo stays owner/admin, gated
            // by the memo surface on top of this key).
            permissions::MEMO_WRITE,
            // Gate-debt slice B (2026-12-28): the topology read doors
            // gate on topology:read|topology:write. Manager opens the
            // Topology screen view-only (requiredRole manager, Apply
            // stays topology:write), so the preset grants the read
            // half explicitly. Existing installs receive it from
            // migration 20261228_topology_read_grant.sql.
            permissions::TOPOLOGY_READ,
            // AR (Phase 3 of payment-methods-plan.md §2c): Manager can view,
            // create, collect, and write off customer receivables.
            permissions::RECEIVABLES_VIEW,
            permissions::RECEIVABLES_CREATE,
            permissions::RECEIVABLES_COLLECT,
            permissions::RECEIVABLES_WRITEOFF,
        ],
    },
    RolePreset {
        id: builtin_roles::STAFF,
        name: "Staff",
        description: "Checkout-operations role — processes sales, payments, discounts, customers and loyalty at the register, looks up products by barcode or SKU, opens and closes shifts, and operates assigned workspaces (including KDS). No management access.",
        permissions: &[
            permissions::SALES_PROCESS,
            permissions::SALES_VIEW,
            permissions::SALES_DISCOUNT,
            permissions::SALES_SPLIT,
            // G1#9C-A (Phase 0 ruling, 2026-12-25) — TEMPORARY grant.
            // Bundle expansion prices each component below its catalog
            // price, and the add-line guard (0630cd906) demands
            // SALES_OVERRIDE_PRICE for any off-catalog price, so without
            // this grant an ordinary cashier cannot sell a bundle at all.
            // REVOKE when the dedicated bundle command (9C-B, post-freeze)
            // lands and prices bundles server-side: remove this line and
            // flip the Staff pins in rbac_preset_tests.rs /
            // pos_tests.rs back to denials in the same change. Until
            // then Staff can also override a line price by hand — that
            // wider surface is the accepted cost of 9C-A, not a reason
            // to keep the grant past 9C-B.
            permissions::SALES_OVERRIDE_PRICE,
            // Owner ruling (2026-12-28): Staff holds PRODUCTS_READ so a
            // cashier can resolve barcode/SKU lookups at the register
            // (the lookup doors gate on it since 653342de4). The lookup
            // DTO carries cost, supplier and notes; that visibility is
            // the accepted cost of the grant, chosen over a cost-free
            // POS lookup DTO. Product writes and cost editing
            // (PRODUCTS_CREATE/UPDATE/DELETE/EDIT_COST) stay manager+.
            // Existing installs receive the grant from migration
            // 20261228_staff_products_read_grant.sql, because nothing
            // reseeds roles on startup.
            permissions::PRODUCTS_READ,
            permissions::PAYMENTS_CASH,
            permissions::PAYMENTS_CARD,
            permissions::PAYMENTS_SETTLE,
            permissions::DISCOUNTS_APPLY,
            permissions::CUSTOMERS_CREATE,
            permissions::CUSTOMERS_VIEW,
            permissions::LOYALTY_VIEW,
            permissions::LOYALTY_EARN,
            permissions::LOYALTY_REDEEM,
            permissions::GIFTCARDS_REDEEM,
            permissions::SHIFTS_OPEN,
            permissions::SHIFTS_CLOSE,
            permissions::TABLES_ASSIGN,
            permissions::TABLES_MERGE,
            permissions::TABLES_SPLIT,
            permissions::TABLES_CLOSE,
            permissions::WORKSPACES_SWITCH,
            permissions::KDS_VIEW,
            permissions::KDS_UPDATE,
            // AR (Phase 3 of payment-methods-plan.md §2c): Staff collects
            // customer debt repayments and views balances, but cannot create
            // or write off debts.
            permissions::RECEIVABLES_VIEW,
            permissions::RECEIVABLES_COLLECT,
        ],
    },
    RolePreset {
        id: builtin_roles::ADMIN,
        name: "Admin",
        description: "Global scope — everything except ownership transfer, billing, and irreversible org actions (staff deletion).",
        permissions: &[
            permissions::SALES_PROCESS,
            permissions::SALES_VOID,
            permissions::SALES_REFUND,
            permissions::SALES_VIEW,
            permissions::SALES_DISCOUNT,
            permissions::SALES_SPLIT,
            permissions::SALES_OVERRIDE_PRICE,
            permissions::PRODUCTS_CREATE,
            permissions::PRODUCTS_READ,
            permissions::PRODUCTS_UPDATE,
            permissions::PRODUCTS_DELETE,
            permissions::PRODUCTS_IMPORT,
            permissions::PRODUCTS_EXPORT,
            permissions::PRODUCTS_CRUD,
            permissions::PRODUCTS_EDIT_COST,
            permissions::INVENTORY_VIEW,
            permissions::INVENTORY_ADJUST,
            permissions::INVENTORY_TRANSFER,
            permissions::INVENTORY_COUNT,
            permissions::INVENTORY_LOCATIONS_MANAGE,
            permissions::STAFF_READ,
            permissions::STAFF_CREATE,
            permissions::STAFF_UPDATE,
            permissions::STAFF_MANAGE_ROLES,
            permissions::STAFF_READ_IDENTITY,
            permissions::STAFF_READ_PAYROLL,
            permissions::STAFF_EDIT_NOTES,
            permissions::SETTINGS_READ,
            permissions::SETTINGS_EDIT,
            permissions::REPORTS_VIEW,
            permissions::REPORTS_EXPORT,
            permissions::REPORTS_SCHEDULE,
            permissions::ANALYTICS_VIEW,
            permissions::SHIFTS_OPEN,
            permissions::SHIFTS_CLOSE,
            permissions::SHIFTS_VIEW_ANY,
            permissions::AUDIT_VIEW,
            permissions::AUDIT_EXPORT,
            permissions::PAYMENTS_CASH,
            permissions::PAYMENTS_CARD,
            permissions::PAYMENTS_REFUND,
            permissions::PAYMENTS_SETTLE,
            permissions::CUSTOMERS_CREATE,
            permissions::CUSTOMERS_VIEW,
            permissions::CUSTOMERS_EDIT,
            permissions::CUSTOMERS_DELETE,
            permissions::LOYALTY_VIEW,
            permissions::LOYALTY_EARN,
            permissions::LOYALTY_REDEEM,
            permissions::LOYALTY_MANAGE,
            permissions::GIFTCARDS_REDEEM,
            permissions::TABLES_ASSIGN,
            permissions::TABLES_MERGE,
            permissions::TABLES_SPLIT,
            permissions::TABLES_CLOSE,
            permissions::TABLES_CREATE,
            permissions::TABLES_EDIT,
            permissions::TABLES_DELETE,
            permissions::DISCOUNTS_APPLY,
            permissions::DISCOUNTS_CREATE,
            permissions::DISCOUNTS_MANAGE,
            permissions::WORKSPACES_SWITCH,
            permissions::PROMOTIONS_CREATE,
            permissions::PROMOTIONS_EDIT,
            permissions::PROMOTIONS_DELETE,
            permissions::PROMOTIONS_APPLY,
            permissions::TERMINALS_REGISTER,
            permissions::TERMINALS_EDIT,
            permissions::TERMINALS_DELETE,
            // B-1: these roles register/edit/delete terminals, so they must
            // also pass the 7 read gates (list/get/ping/overrides/
            // profiles/device-binding) — view follows manage.
            permissions::TERMINALS_READ,
            permissions::CATEGORIES_MANAGE,
            permissions::PLUGINS_MANAGE,
            permissions::KDS_VIEW,
            permissions::KDS_UPDATE,
            // Phase 1 §F/§I keys: Admin authors both Memo types and mutates
            // topology (Owner holds these via the global wildcard). The
            // topology commands' gate switch from staff:update to this key
            // is the §I enforcement slice; the grant lands first so the
            // switch cannot lock Admin out.
            permissions::MEMO_WRITE,
            // Memo early-stop ruling (2026-09-07, option A2): stopping
            // another author's Memo is Owner/Admin — Manager authors can
            // stop their own via the command's author short-circuit.
            permissions::MEMO_STOP,
            permissions::OPERATOR_IMPERSONATE,
            // Gate-debt slice B (2026-12-28): explicit read grant beside
            // the write grant, so the preset table names both halves
            // even though the read doors accept write alone.
            permissions::TOPOLOGY_READ,
            permissions::TOPOLOGY_WRITE,
            // AR (Phase 3 of payment-methods-plan.md §2c): Admin has the full
            // receivables family.
            permissions::RECEIVABLES_VIEW,
            permissions::RECEIVABLES_CREATE,
            permissions::RECEIVABLES_COLLECT,
            permissions::RECEIVABLES_WRITEOFF,
        ],
    },
    RolePreset {
        id: builtin_roles::AUDITOR,
        name: "Auditor",
        description: "Global, read-only — views operational data and the audit log; never manages and never sees sensitive profile fields.",
        permissions: &[
            permissions::SALES_VIEW,
            permissions::PRODUCTS_READ,
            permissions::INVENTORY_VIEW,
            permissions::STAFF_READ,
            permissions::SETTINGS_READ,
            permissions::REPORTS_VIEW,
            permissions::AUDIT_VIEW,
            permissions::SHIFTS_VIEW_ANY,
            permissions::CUSTOMERS_VIEW,
            permissions::LOYALTY_VIEW,
            permissions::KDS_VIEW,
            // AP read-only visibility for audit (payment-methods-plan §2c:
            // payables is Owner-only except view, which the Auditor holds).
            permissions::PAYABLES_VIEW,
            // AR read-only visibility for audit.
            permissions::RECEIVABLES_VIEW,
            // Gate-debt slice B (2026-12-28): read-only topology
            // visibility, matching the revision-history audience
            // (audit:view) this preset already serves. Never
            // topology:write.
            permissions::TOPOLOGY_READ,
        ],
    },
    RolePreset {
        id: builtin_roles::CUSTOM,
        name: "Custom",
        description: "Fully flexible role — no preset permissions. Admin selects every permission manually.",
        permissions: &[],
    },
];

/// The complete inventory of enforced permission constants, in one place.
///
/// This is the anchor for the registry's bidirectional inventory test
/// (spec 0046): every key here must be registered, and every registered key
/// must appear here. Growing the system means adding a constant in
/// [`permissions`] and an entry in `permission_registry::REGISTRY` — the
/// inventory test fails if any of the three drift apart.
pub const ALL_ENFORCED: &[&str] = &[
    permissions::SALES_PROCESS,
    permissions::SALES_VOID,
    permissions::SALES_REFUND,
    permissions::SALES_VIEW,
    permissions::SALES_DISCOUNT,
    permissions::SALES_SPLIT,
    permissions::SALES_OVERRIDE_PRICE,
    permissions::SALES_STATUS_UPDATE,
    permissions::PRODUCTS_CREATE,
    permissions::PRODUCTS_READ,
    permissions::PRODUCTS_UPDATE,
    permissions::PRODUCTS_DELETE,
    permissions::PRODUCTS_IMPORT,
    permissions::PRODUCTS_EXPORT,
    permissions::PRODUCTS_CRUD,
    permissions::PRODUCTS_EDIT_COST,
    permissions::PRODUCTS_UPLOAD_IMAGES,
    permissions::INVENTORY_VIEW,
    permissions::INVENTORY_ADJUST,
    permissions::INVENTORY_TRANSFER,
    permissions::INVENTORY_COUNT,
    permissions::INVENTORY_LOCATIONS_MANAGE,
    permissions::STAFF_CREATE,
    permissions::STAFF_READ,
    permissions::STAFF_UPDATE,
    permissions::STAFF_DELETE,
    permissions::STAFF_MANAGE_ROLES,
    permissions::STAFF_READ_IDENTITY,
    permissions::STAFF_READ_PAYROLL,
    permissions::STAFF_EDIT_NOTES,
    permissions::SETTINGS_READ,
    permissions::SETTINGS_EDIT,
    permissions::REPORTS_VIEW,
    permissions::REPORTS_EXPORT,
    permissions::REPORTS_SCHEDULE,
    permissions::ANALYTICS_VIEW,
    permissions::SHIFTS_OPEN,
    permissions::SHIFTS_CLOSE,
    permissions::SHIFTS_VIEW_ANY,
    permissions::AUDIT_VIEW,
    permissions::AUDIT_EXPORT,
    permissions::PAYMENTS_CASH,
    permissions::PAYMENTS_CARD,
    permissions::PAYMENTS_REFUND,
    permissions::PAYMENTS_SETTLE,
    permissions::CUSTOMERS_CREATE,
    permissions::CUSTOMERS_VIEW,
    permissions::CUSTOMERS_EDIT,
    permissions::CUSTOMERS_DELETE,
    permissions::LOYALTY_VIEW,
    permissions::LOYALTY_EARN,
    permissions::LOYALTY_REDEEM,
    permissions::LOYALTY_MANAGE,
    permissions::TABLES_ASSIGN,
    permissions::TABLES_MERGE,
    permissions::TABLES_SPLIT,
    permissions::TABLES_CLOSE,
    permissions::DISCOUNTS_APPLY,
    permissions::DISCOUNTS_CREATE,
    permissions::DISCOUNTS_MANAGE,
    permissions::WORKSPACES_SWITCH,
    permissions::KDS_VIEW,
    permissions::KDS_UPDATE,
    permissions::PROMOTIONS_CREATE,
    permissions::PROMOTIONS_EDIT,
    permissions::PROMOTIONS_DELETE,
    permissions::PROMOTIONS_APPLY,
    permissions::TABLES_CREATE,
    permissions::TABLES_EDIT,
    permissions::TABLES_DELETE,
    permissions::TERMINALS_REGISTER,
    permissions::TERMINALS_EDIT,
    permissions::TERMINALS_DELETE,
    permissions::CATEGORIES_MANAGE,
    permissions::CATEGORIES_READ,
    permissions::PLUGINS_MANAGE,
    permissions::TERMINALS_READ,
    permissions::PURCHASING_VIEW,
    permissions::PURCHASING_MANAGE,
    permissions::GIFTCARDS_ISSUE,
    permissions::GIFTCARDS_REDEEM,
    permissions::GIFTCARDS_MANAGE,
    permissions::SYNC_MANAGE,
    permissions::SECURITY_MANAGE,
    permissions::REFERENCE_READ,
    permissions::REFERENCE_WRITE,
    permissions::PLAN_READ,
    permissions::DATA_EXPORT,
    permissions::MEMO_WRITE,
    permissions::MEMO_STOP,
    permissions::TOPOLOGY_READ,
    permissions::TOPOLOGY_WRITE,
    permissions::PAYABLES_VIEW,
    permissions::PAYABLES_CREATE,
    permissions::PAYABLES_SETTLE,
    permissions::PAYABLES_WRITEOFF,
    permissions::RECEIVABLES_VIEW,
    permissions::RECEIVABLES_CREATE,
    permissions::RECEIVABLES_COLLECT,
    permissions::RECEIVABLES_WRITEOFF,
    permissions::OPERATOR_IMPERSONATE,
];
