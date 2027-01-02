<!-- Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (2 findings) · Re-audit of the modules index against the 14 module crates on disk. FIXED 1: the §Stubs and the promotion path section named FOUR stubs (`purchasing`, `promotions`, `giftcards`, `kitchen`). There are FIVE: `reporting` is pinned `pub const HAS_DOMAIN_SURFACE: bool = false` at `modules/reporting/src/lib.rs:60`, after its read-only domain surface was retired under Phase 3 P3.1. A reader counting stubs by this page would have concluded reporting still owned domain logic. FIXED 2: the directory sketch described `manifest.json` as carrying id, version, dependencies and permissions. It carries NINE fields, and the two the sketch omitted are the ones with runtime consequences: `capabilities` (the kernel fails boot with `KernelError::MissingCapability` when a declared capability is not granted) and `database_namespace`. The line now names `capabilities`, and `docs/specs/module-manifest-format.md` remains the field-by-field authority. VERIFIED AND LEFT ALONE: the `modules/<id>/` layout the page draws matches every crate on disk (Cargo.toml with package `modules-<id>`, manifest.json, README.md, src/); the four classic stubs each still carry a `## Stub status` section in their own module docs, so the `HAS_DOMAIN_SURFACE` flag and the prose marker are two different mechanisms for the same fact and this page names both honestly. · Footer re-dated. -->

# kasir.mu Modules

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Re-audit of the module contract page; the 2026-08-31 stamp is merged at the bottom as plain text (delimiters stripped so it cannot nest). · MINOR: the description of what manifest.json carries listed id / version / dependencies / permissions and omitted `capabilities` — a field the schema defines, all fourteen real manifests populate, and the kernel actually enforces at boot (Kernel::verify_capabilities, KernelError::MissingCapability). A page that teaches the manifest format without naming an enforced field is the omission a reader cannot detect. Added, with a pointer to docs/specs/module-manifest-format.md, which was itself repaired to name all nine fields this campaign. · VERIFIED AND LEFT ALONE, re-derived at HEAD rather than inherited: the anatomy tree matches the four stub crates and the active ones; the two-source-of-truth explanation is correct — each module carries a per-crate manifest_json_matches_module_declaration test (modules/{giftcards,kitchen,promotions,purchasing}/src/lib_tests.rs), and platform/startup/src/startup_tests.rs really does hold every_module_manifest_is_registered and every_declared_dependency_is_registered (the third name in the example block is the per-module test, which lives in the module, not in startup); the current-modules table is exact — 14 directories, 14 k.register lines in init_module_system, and every dependency edge matches the manifest; the loyalty anecdote is still true (the LoyaltyEarnHandler is wired from platform/startup/src/lib.rs:245, and the comment at :134 records the same history); the generator scripts scripts/new-module.{ps1,sh} exist and both carry a -DryRun/--dry-run path. · NOT re-measured: whether the generator still produces a crate that compiles and passes its own tests on first run, which is a claim about runtime behaviour. · Superseded 2026-08-31 body follows as plain text: <!-- dead-ref: ok: historical audit stamp; generator now lives at scripts/dev/new-module.{ps1,sh}, live commands updated at :75,:81 -->

Superseded audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: all 4 stubs confirmed lifecycle-only (the PROMO-3 engine lives in kasirmu-core, not modules/promotions); loyalty Active; dependency table matches manifest.json; referenced files exist. -->

<!-- Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: all 4 stubs (purchasing/promotions/giftcards/kitchen) confirmed lifecycle-only (the PROMO-3 engine lives in kasirmu-core, not modules/promotions); loyalty Active (models/repository/service); dependency table matches manifest.json (sales->inventory, reporting->inventory+sales, loyalty->crm, kitchen->sales+terminal); referenced files exist (scripts/new-module.{ps1,sh}, docs/specs/module-manifest.schema.json, platform/startup/src/startup_tests.rs) --> <!-- dead-ref: ok: historical audit stamp; generator now lives at scripts/dev/new-module.{ps1,sh}, live commands updated at :75,:81 -->

Each directory here is one **business vertical**: a Cargo crate that owns a
slice of the domain and plugs into the kernel through a single trait. This file
is the contract for adding one.

## Anatomy of a module

```
modules/<id>/
  Cargo.toml        # package `modules-<id>`, [lints] workspace = true
  manifest.json     # id, version, dependencies, permissions, capabilities
  README.md         # what it owns; promotion checklist if it is a stub
  src/
    lib.rs          # `<Pascal>Module` implementing foundation::contracts::Module
    error.rs        # `<Pascal>Error` (thiserror: Db / NotFound / Validation)
    models.rs       # domain types            (owning modules)
    repository.rs   # SQL, one namespace      (owning modules)
    service.rs      # orchestration, in a transaction (owning modules)
    lib_tests.rs    # sibling test file, imported via #[path]
```

`manifest.json` is validated against `docs/specs/module-manifest.schema.json`:
kebab-case `id`, semver `version`, a `dependencies` array of other module ids,
a `permissions` array, and a `capabilities` array (the `namespace:action`
vocabulary the kernel checks at boot — see `docs/specs/module-manifest-format.md`).

## The two sources of truth, and why they cannot drift

A module declares its dependencies **twice** — in `manifest.json` and in
`Module::dependencies()` — because they serve different consumers. The manifest
is data (tooling, docs, future dynamic loading); the trait method is what the
kernel actually reads when it topologically sorts modules before calling
`on_load` and `on_start`.

Every module has a test asserting the two are equal:

```rust
#[test]
fn manifest_json_matches_module_declaration() {
    let parsed: serde_json::Value =
        serde_json::from_str(include_str!("../manifest.json")).unwrap();
    let declared: Vec<&str> = parsed["dependencies"].as_array().unwrap()
        .iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(declared, MyModule::new().dependencies().to_vec());
}
```

Two further guards live in `platform/startup/src/startup_tests.rs`:

- **`every_module_manifest_is_registered`** — the set of `modules/*/manifest.json`
  ids must equal the set `init_module_system` registers. A module directory that
  nothing registers is dead code: its `on_load` never runs, so any event handler
  it was supposed to register silently does not exist. `modules/loyalty` shipped
  in exactly that state for several releases while a `LoyaltyEarnHandler` was
  wired on `sale.completed` from the startup crate instead.
- **`every_declared_dependency_is_registered`** — a dependency on an unregistered
  id would fail `load_all` at runtime, inside the client's Tauri setup closure,
  on a real machine. It fails here instead.

## Adding a module

Use the generator; it writes a crate that compiles and passes its own tests on
the first run.

```powershell
pwsh -File scripts/dev/new-module.ps1 -Id purchasing -Name "Purchasing" `
     -Description "Supplier records and purchase orders." `
     -Dependencies inventory
```

```bash
scripts/dev/new-module.sh --id purchasing --name "Purchasing" \
    --description "Supplier records and purchase orders." \
    --dependencies inventory
```

Pass `-DryRun` / `--dry-run` to see the file list without writing anything.

The root `Cargo.toml` globs `modules/*`, so the new directory becomes a
workspace member with no edit there. Two wiring edits remain, and the generator
prints both:

1. `Cargo.toml` → `[workspace.dependencies]`:
   `modules-<id> = { path = "modules/<id>" }`
2. `platform/startup/Cargo.toml` → `[dependencies]`:
   `modules-<id> = { workspace = true }`, and in
   `platform/startup/src/lib.rs::init_module_system`:
   `k.register(Box::new(modules_<id>::<Pascal>Module::new()))?;`

Then:

```bash
cargo test -p modules-<id> --lib
cargo test -p platform-startup --lib every_module_manifest_is_registered
```

## Stubs and the promotion path

Two modules — `promotions`, `reporting` — are
**stubs**: they own their id, manifest, dependency edges, and error type, but no
domain logic. Their hooks only log. (`kitchen` left this list on 2026-12-30 when the
KDS service layer moved there from `kasirmu-bridge`; its hooks still only log — no
event subscription or SLA timer yet — but the crate now owns domain logic below the
bridge's session/permission doors. `purchasing` and `giftcards` left on
2026-12-31 the same way, when their command DTOs and pure `&Connection` bodies
moved there from `kasirmu-bridge`; their hooks still only log and their tables
stay in `kasirmu-core`, but the crates now own the command surface below the
bridge doors.) (`reporting` joined them on 2026-10-03 under
Phase 3 P3.1, when its read-only domain surface was retired with zero non-test
callers and `HAS_DOMAIN_SURFACE` was pinned to `false` —
`modules/reporting/src/lib.rs`.)

This is deliberate. A stub costs one `register` line and buys the dependency
graph, load order, and shutdown order being exercised from the first commit.
Filling one in later is an additive change inside one crate, not a
cross-cutting one that touches the workspace manifest, the startup crate, and
the kernel at the same time as the business logic.

Promoting a stub, in order:

1. **Models first.** Move or write the domain types in `models.rs`. If the types
   already exist in the wrong crate (as the `GiftCard*` types do in
   `modules/loyalty`), move them and re-export from the old location for one
   release so downstream `use` paths keep compiling.
2. **Repository.** Own the tables. Use the module's `database_namespace` prefix
   so ownership is legible in the schema. All writes go through a `rusqlite`
   transaction — never write outside one.
3. **Service.** Orchestration goes here, and any operation that touches two
   tables commits once. This is the layer where money bugs are prevented: a
   gift-card redeem that debits the card without recording the tender line is a
   bug no test at the repository layer will catch.
4. **Events, not reaching across.** If another vertical's state must change,
   emit an event in `on_load`'s subscriptions rather than writing that
   vertical's tables. `purchasing` receiving a PO should emit
   `stock.adjusted`, not write `inventory_*` rows.
5. **Timers are lifecycle-bound.** Spawn in `on_start`, cancel in `on_stop`. A
   stopped module must leave nothing running.
6. **Commands and UI last.** Tauri commands live in the owning app's
   `commands/` directory and are registered in its `lib.rs`; front-end calls go
   through `ui/src/api/`. Gate the UI on the module's feature flag.

## Conventions that apply to every module

- **Money is `i64` minor units** via the `Money` struct. Never `f32`/`f64` for
  currency, at any layer, including intermediate calculations.
- **Errors** use `thiserror` with `Db` / `NotFound` / `Validation` variants and a
  `validation(field, message)` constructor. `kitchen` additionally surfaces typed
  `Core`, `Internal` and `OrderNotFound` arms since its 2026-12-30 promotion, and
  `purchasing` surfaces typed `Core` and `Invalid` arms since its 2026-12-31
  promotion (the bridge rebuilds its error from the preserved discriminator);
  `giftcards` keeps the plain `Db` / `NotFound` / `Validation` shape. Application-level propagation uses
  `anyhow`.
- **Docs** — every public item gets a `///`; every production file opens with a
  5–15 line `//!` module doc. `missing_docs = "warn"` is inherited from
  `[workspace.lints]` via `[lints] workspace = true`.
- **Tests** live in a sibling `*_tests.rs`, imported with
  `#[cfg(test)] #[path = "x_tests.rs"] mod tests;`. Never inline tests in a
  production file.
- **File size** — keep production files under 1,000 lines, preferably under 600.

## Current modules

| Module | Status | Dependencies |
|--------|--------|--------------|
| `inventory` | Active | — |
| `crm` | Active | — |
| `tax` | Active | — |
| `settings` | Active | — |
| `staff` | Active | — |
| `terminal` | Active | — |
| `currency` | Active | — |
| `sales` | Active | `inventory` |
| `reporting` | Stub | `inventory`, `sales` |
| `loyalty` | Active | `crm` |
| `purchasing` | Active (command bodies; hooks log-only) | `inventory` |
| `promotions` | Stub | `sales` |
| `giftcards` | Active (command bodies; hooks log-only; SQL in core/loyalty) | `sales` |
| `kitchen` | Active (KDS service layer; hooks log-only) | `sales`, `terminal` |
| `topology` | Active | `settings` |

> last audited 19-10-26 by docs-auditor
