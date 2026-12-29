//! Shared guard for the pre-session device-link doors.
//!
//! `link_device_google`, `link_device_email_consume` and
//! `poll_device_pairing` run before any staff session exists in BOTH
//! shells, so the session permission system cannot judge the sync
//! credential a link reply earns them; the install's recorded tenant
//! binding judges instead. This module is the one copy of that judgement
//! (and of the device-secret strip before the reply crosses IPC), so the
//! two shells cannot drift on which tenant may reassign a terminal.
//!
//! Extracted from the shells' `desktop_link` commands, behaviour and
//! refusal messages unchanged; the shells keep the browser handoff, the
//! licence-server calls and the door wiring. The tenant judgement itself
//! is pure policy and lives in `foundation::desktop_link`, re-exported
//! here; this module keeps the recorded-binding read over the bridge
//! ctx, the device-secret strip, and the exact `BridgeError` mapping.

use foundation::desktop_link::{LINK_STORE_REFUSED_MESSAGE, tenant_binding_to_record};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Whether a pre-session link reply may store its sync credential
/// here. The judgement is pure tenant policy in
/// `foundation::desktop_link`; re-exported so shell and test call
/// sites naming `kasirmu_bridge::desktop_link_guard::...` are
/// unchanged.
pub use foundation::desktop_link::link_store_refused;

/// Strip the device secret from a link reply before it crosses IPC.
///
/// The shell has already stored the credential; the renderer only ever
/// reads `issued`/`terminal_id` (the provisioning flow's
/// `device_credential_id`), so the secret itself has no renderer reader
/// and must not become one by riding the reply.
pub fn redact_terminal_secret(
    terminal: &mut Option<kasirmu_core::desktop_link::TerminalCredential>,
) {
    if let Some(terminal) = terminal {
        terminal.device_secret = None;
    }
}

/// Stores the sync credential a completed link earned, when one was issued.
///
/// A link that earned nothing is not an error: the account is linked either way, and the reply's
/// `issued` flag is what tells the two apart.
///
/// A storage failure is ALSO not a link failure. Propagating it made a successful sign-in report
/// "Could not sign in with Google" — the merchant's second complaint on 2026-12-14, after a link
/// whose credential had in fact been stored. The two facts are separate: the account is linked,
/// and sync needs the credential. So the error is logged and swallowed here, and the sync
/// settings surface (`has_api_key: false`) is where the missing credential is visible and fixable,
/// rather than being reported as a failed sign-in.
///
/// The one refusal that DOES propagate is [`link_store_refused`]: a
/// foreign tenant's credential is never stored on a bound install.
pub async fn store_earned_credential(
    ctx: &BridgeCtx<'_>,
    tenant_id: Option<&str>,
    terminal: Option<&kasirmu_core::desktop_link::TerminalCredential>,
) -> Result<(), BridgeError> {
    if terminal.is_some_and(|t| t.issued) {
        let db = ctx.lock_global().await;
        let (bound, populated, has_credential) = db
            .query_row(
                "SELECT COALESCE(NULLIF(TRIM(COALESCE((SELECT value FROM settings WHERE key = 'license.tenant_id'), '')), ''), \
                        (SELECT tenant_id FROM provisioning WHERE TRIM(COALESCE(tenant_id, '')) <> '' LIMIT 1)), \
                        EXISTS(SELECT 1 FROM users), \
                        EXISTS(SELECT 1 FROM settings WHERE key = 'sync_terminal_id' \
                               AND TRIM(COALESCE(value, '')) <> '')",
                [],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        crate::ctx::exact_bool_row("populated", r, 1)?,
                        crate::ctx::exact_bool_row("has_credential", r, 2)?,
                    ))
                },
            )
            .map_err(|e| BridgeError::Invalid(format!("reading the device link binding: {e}")))?;
        if link_store_refused(bound.as_deref(), populated, has_credential, tenant_id) {
            tracing::warn!(
                "refused a device-link credential for a tenant this install is not bound to"
            );
            return Err(BridgeError::PermissionDenied(
                LINK_STORE_REFUSED_MESSAGE.into(),
            ));
        }
        // Record the binding this link just proved, so a later foreign
        // link is judged against it (and CRL identity reads the same row).
        if let Some(tenant) = tenant_binding_to_record(bound.as_deref(), tenant_id) {
            let _ = kasirmu_core::Settings::set(
                &db,
                kasirmu_core::settings::keys::LICENSE_TENANT_ID,
                tenant,
            );
        }
        drop(db);
    }
    if let Err(error) = crate::sync::store_linked_terminal(ctx, terminal).await {
        tracing::warn!(
            %error,
            "device link succeeded but the sync credential could not be stored; \
             the account is linked and sync can be re-enabled in Settings"
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "desktop_link_guard_tests.rs"]
mod tests;
