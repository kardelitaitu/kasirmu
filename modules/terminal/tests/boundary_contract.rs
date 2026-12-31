//! Cross-layer boundary contract for the terminal vertical.
//!
//! Mirrors `modules/inventory/tests/boundary_contract.rs`: the pieces
//! other layers bind to cannot drift apart silently.
//!
//! 1. **Module registration** — `manifest.json` id must match the
//!    `Module` trait id and declare the documented permissions.
//! 2. **Public surface** — the crate-root re-exports and the module
//!    paths are the same types, and the model re-exports are the
//!    `foundation` types themselves (compile-time proof). Unit tests
//!    inside the crate cannot see a dropped `pub` or re-export; this
//!    external target can, so a public-surface break fails here
//!    instead of at a downstream consumer.

use foundation::contracts::Module;
use modules_terminal::TerminalModule;

// ── 1. Module registration contract ─────────────────────────────────

#[test]
fn manifest_id_matches_module_trait_id() {
    let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("manifest.json");
    let manifest = platform_kernel::ModuleManifest::load_from_file(&manifest_path)
        .expect("modules/terminal/manifest.json must load and validate");

    assert_eq!(manifest.id, "terminal", "manifest id must be stable");
    assert_eq!(
        manifest.id,
        TerminalModule::new().id(),
        "manifest id must equal Module::id()"
    );
    assert_eq!(
        manifest.permissions,
        vec!["terminal:view".to_string(), "terminal:edit".to_string()],
        "manifest must declare exactly the terminal view/edit permissions"
    );
}

// ── 2. Public surface contract ──────────────────────────────────────

/// Identity function used only for compile-time type-equality proofs.
fn identity<T>(t: T) -> T {
    t
}

/// The repository root re-export is the module type, lifetime included:
/// returning the parameter under the other path only compiles if the
/// two paths name one type.
fn repository_identity<'a>(
    repo: modules_terminal::repository::TerminalRepository<'a>,
) -> modules_terminal::TerminalRepository<'a> {
    repo
}

#[test]
fn public_reexports_are_the_same_types_as_their_origins() {
    // Model types: crate root and models module both re-export the
    // foundation types, never lookalike copies.
    let _: fn(foundation::Terminal) -> modules_terminal::Terminal = identity;
    let _: fn(foundation::TerminalId) -> modules_terminal::TerminalId = identity;
    let _: fn(foundation::Terminal) -> modules_terminal::models::Terminal = identity;
    let _: fn(foundation::TerminalId) -> modules_terminal::models::TerminalId = identity;

    // Error, repository, and service: root re-export and module path
    // name one type each.
    let _: fn(modules_terminal::error::TerminalError) -> modules_terminal::TerminalError = identity;
    let _ = repository_identity;
    let _: fn(modules_terminal::service::TerminalService) -> modules_terminal::TerminalService =
        identity;

    // The error constructor is reachable from the crate root.
    let err = modules_terminal::TerminalError::validation("id", "must not be blank");
    assert!(matches!(
        err,
        modules_terminal::TerminalError::Validation { field, .. } if field == "id"
    ));
}
