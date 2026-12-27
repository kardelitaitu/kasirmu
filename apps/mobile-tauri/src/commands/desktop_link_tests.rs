//! Gate-debt batch 1: the pre-session device-link doors must not let a
//! foreign tenant's credential overwrite a bound install's sync credential,
//! and the device secret must never cross IPC back to the renderer.

use kasirmu_bridge::desktop_link_guard::{link_store_refused, redact_terminal_secret};
use kasirmu_core::desktop_link::TerminalCredential;

#[test]
fn foreign_tenant_credential_is_refused_on_a_bound_install() {
    assert!(link_store_refused(
        Some("tenant-a"),
        true,
        true,
        Some("tenant-b")
    ));
}

#[test]
fn unknown_incoming_tenant_is_refused_on_a_bound_install() {
    assert!(link_store_refused(Some("tenant-a"), true, true, None));
    assert!(link_store_refused(Some("tenant-a"), true, true, Some("  ")));
}

#[test]
fn same_tenant_relink_is_allowed() {
    assert!(!link_store_refused(
        Some("tenant-a"),
        true,
        true,
        Some("tenant-a")
    ));
}

#[test]
fn first_link_on_an_unbound_install_is_allowed() {
    // Provisioning wizard: no users, no credential, no binding yet.
    assert!(!link_store_refused(None, false, false, Some("tenant-a")));
    // Local-provisioned install linking for the first time: users exist
    // but no sync credential has ever been stored.
    assert!(!link_store_refused(None, true, false, Some("tenant-a")));
}

#[test]
fn unrecorded_binding_with_a_stored_credential_is_refused() {
    // Users + a stored sync credential but no recorded tenant binding:
    // sameness cannot be proved, so the overwrite is refused rather than
    // guessed (recovery is an owner/settings action, not a pre-session door).
    assert!(link_store_refused(None, true, true, Some("tenant-a")));
}

#[test]
fn device_secret_is_stripped_before_the_reply_crosses_ipc() {
    let mut terminal = Some(TerminalCredential {
        issued: true,
        terminal_id: Some("term-1".into()),
        device_secret: Some("secret-value".into()),
        reason: None,
    });
    redact_terminal_secret(&mut terminal);
    let terminal = terminal.expect("terminal stays present");
    assert!(terminal.issued);
    assert_eq!(terminal.terminal_id.as_deref(), Some("term-1"));
    assert_eq!(terminal.device_secret, None);
}
