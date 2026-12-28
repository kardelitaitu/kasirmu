//! Specta IPC pilot (2026-12-25, docs/plans/_active/plan-specta-ipc-pilot.md).
//!
//! Owns dispatch + generated bindings for the pilot commands
//! (currency / exchange-rates / categories / audit / customers / products / analytics / inventory / reports /
//! edc / qris / local-payment / topology / settings / pos / receivables / shifts /
//! legal-entities / loyalty / fiscal / promotions / locations /
//! stock-transfers / purchasing / auth / staff / void / browser / scale /
//! avatars / regional / bundles / features /
//! products-images / receipt-format / kds-routing / subscription / setup /
//! product-variants / gift-cards / tax / history / branding / refunds /
//! tables / inventory-counts / kds / offline / desktop-link /
//! health / data / memo / kds-device / local-api / payables / email / security /
//! terminals / license / workspaces / hardware / sync).
//! Every other command keeps
//! dispatching through `generate_handler!` in `app_builder`.
//! The builder registry (`collect_commands!`) lives in the
//! `ipc_specta_builder.rs` sibling and `PILOT_COMMANDS` in the
//! `ipc_specta_pilot.rs` sibling, so no file crosses the
//! 1000-line budget; both are re-exported here.
//!
//! Foundation slice (2026-12-25): also collects the KDS domain events
//! (`kds:orders-changed`, `kds:course-fired`) via `collect_events!`;
//! payload shapes live in `kasirmu_bridge::kds`, shells own event names.
//! `app_builder` mounts the events in setup so typed emit works.
//!
//! Make-or-break invariant: generated TS calls `loggedInvoke`
//! (timing + ERR-06 + IPC timeout), never raw Tauri invoke. The exporter
//! rewrites the generated import and refuses to write a file that still
//! references `@tauri-apps/api/core`.

use serde::{Deserialize, Serialize};

#[path = "ipc_specta_export.rs"]
mod export;
pub use export::export_bindings;

#[path = "ipc_specta_builder.rs"]
mod registry;
pub(crate) use registry::builder;

#[path = "ipc_specta_pilot.rs"]
mod pilot;
pub(crate) use pilot::PILOT_COMMANDS;

/// `kds:orders-changed` — bare KDS refetch signal (payload JSON `null`).
/// Transparent wrapper over the bridge payload: the bridge is tauri-free
/// and cannot derive `tauri_specta::Event`, so the shell owns the event
/// name while the payload shape stays shared. Foundation slice
/// 2026-12-25; UI call sites still listen by string name this slice.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(transparent)]
#[tauri_specta(event_name = "kds:orders-changed")]
pub struct KdsOrdersChangedEvent(pub kasirmu_bridge::kds::KdsOrdersChanged);

/// `kds:course-fired` — a course was fired for an order (see bridge
/// payload for the raw-LAN-frame caveat).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(transparent)]
#[tauri_specta(event_name = "kds:course-fired")]
pub struct KdsCourseFiredEvent(pub kasirmu_bridge::kds::KdsCourseFired);

/// Emit `kds:orders-changed` through the typed event. Wire-identical to
/// the legacy `emit("kds:orders-changed", Value::Null)`: the payload
/// serializes as JSON `null`. Requires `builder().mount_events(app)` in
/// setup (app_builder does this before `app_setup::configure`).
pub fn emit_kds_orders_changed(handle: &tauri::AppHandle) {
    use tauri_specta::Event as _;
    let event = KdsOrdersChangedEvent(kasirmu_bridge::kds::KdsOrdersChanged(()));
    let _ = event.emit(handle);
}

#[cfg(test)]
mod tests {
    /// Regenerates this shell's committed bindings (or `$IPC_BINDINGS_OUT`).
    /// Ignored in normal runs; scripts/dev/gen-ipc-bindings.sh drives it.
    #[test]
    #[ignore = "binding generator; run via scripts/dev/gen-ipc-bindings.sh"]
    fn export_ipc_bindings() {
        const IPC_BINDINGS_OUT_ENV: &str = "IPC_BINDINGS_OUT";
        let out = std::env::var(IPC_BINDINGS_OUT_ENV).unwrap_or_else(|_| {
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../ui/src/api/generated/desktop.ts"
            )
            .to_string()
        });
        super::export_bindings(std::path::Path::new(&out)).expect("export bindings");
    }

    #[test]
    fn kds_event_names_and_null_payload_are_wire_stable() {
        use tauri_specta::Event as _;
        assert_eq!(super::KdsOrdersChangedEvent::NAME, "kds:orders-changed");
        assert_eq!(super::KdsCourseFiredEvent::NAME, "kds:course-fired");
        let event = super::KdsOrdersChangedEvent(kasirmu_bridge::kds::KdsOrdersChanged(()));
        assert_eq!(
            serde_json::to_value(&event).expect("serialize event"),
            serde_json::Value::Null
        );
    }

    #[test]
    fn pilot_commands_are_unique() {
        let mut names = super::PILOT_COMMANDS.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), super::PILOT_COMMANDS.len());
    }
}
