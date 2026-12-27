//! Device-link commands (ADR #54 §2.5): link this POS to an account with Google.
//!
//! The body lives in `kasirmu_bridge::desktop_link`; this shim supplies the two things the
//! bridge must not own — where the licence server is, and the OS opener — and maps the error
//! back to `AppError`.
//!
//! The device's own credentials are read here, from the encrypted Settings row
//! (`stored_credentials`), and NOT passed from the renderer. `activate_license` takes them
//! because the user types them; here the app already holds them, and a secret that never has to
//! cross IPC should not — the renderer sees only the account it was linked to.

use std::time::Duration;

use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

/// How long the wizard waits for the browser round trip.
///
/// The server's pending link lives for ten minutes; five is enough for a human to finish a
/// consent screen and short enough that a forgotten tab does not pin a spinner forever.
const LINK_WAIT: Duration = Duration::from_secs(300);

/// Link this device to the account that signs in with Google.
///
/// Opens the system browser at Google's consent screen and waits on a loopback port for the
/// licence server's one-time code, then exchanges it for the account. Returns the account the
/// identity was bound to.
#[tauri::command]
#[specta::specta]
pub async fn link_device_google(
    state: State<'_, AppState>,
) -> Result<kasirmu_core::desktop_link::LinkedAccount, AppError> {
    let (api_key, machine_id) = {
        let ctx = state.bridge_ctx();
        match kasirmu_bridge::license::stored_credentials(&ctx).await {
            Ok(creds) => creds,
            Err(_) => {
                let machine_id = kasirmu_bridge::license::get_machine_id(&ctx).await?;
                (String::default(), machine_id)
            }
        }
    };
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    // Raised in BOTH arms below: a refusal explains itself in the app window, so the merchant
    // has to be looking at it, not at the browser tab that just finished.
    let mut account = match kasirmu_bridge::desktop_link::link_device(
        &base_url,
        &api_key,
        &machine_id,
        LINK_WAIT,
        // The macOS bundle registers no URL scheme (no CFBundleURLTypes, no deep-link plugin),
        // so the tab must not navigate anywhere: aiming it at kasirmu://return is what made
        // Safari answer "the address is invalid" after a link that had actually succeeded.
        kasirmu_bridge::desktop_link::BrowserHandoff::CloseWindow,
        |url: String| async move {
            // The app's own opener: https-only and percent-encoded by ADR #38's rule, so the
            // consent URL — which carries our loopback redirect as a query value — is the only
            // thing this can be talked into opening.
            crate::commands::browser::open_in_browser(&url)
                .await
                .map_err(|e| kasirmu_bridge::error::BridgeError::Internal(e.to_string()))
        },
    )
    .await
    {
        Ok(account) => account,
        Err(error) => {
            if let Some(app) = state.app.as_ref() {
                crate::app_setup::bring_main_window_to_front(app);
            }
            return Err(error.into());
        }
    };
    if let Some(app) = state.app.as_ref() {
        crate::app_setup::bring_main_window_to_front(app);
    }
    // The link earned a sync credential whenever the server could issue one; store it now so
    // the device is ready to sync (ADR #54 §2.5 step 7).
    store_earned_credential(&state, Some(&account.tenant_id), account.terminal.as_ref()).await?;
    redact_terminal_secret(&mut account.terminal);
    Ok(account)
}

// ── Email account auth (the wizard's email login) ─────────────────────
//
// Deliberately credential-free and stateless: these establish a session, so
// there is no device key to read and nothing to store. They exist as commands
// rather than as `fetch` calls because `/web/*` enforces an Origin allowlist
// the Tauri origins are not on — see `kasirmu_core::desktop_link`.

/// Emails a 6-digit sign-in code to an address (register-or-login).
#[tauri::command]
#[specta::specta]
pub async fn request_email_login_code(email: String) -> Result<(), AppError> {
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    kasirmu_core::desktop_link::request_web_login_code(&base_url, &email)
        .await
        .map_err(Into::into)
}

/// Spends an emailed sign-in code, returning the session it proved.
#[tauri::command]
#[specta::specta]
pub async fn verify_email_login_code(
    email: String,
    code: String,
) -> Result<kasirmu_core::desktop_link::WebSession, AppError> {
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    kasirmu_core::desktop_link::verify_web_login_code(&base_url, &email, &code)
        .await
        .map_err(Into::into)
}

/// Signs in with an email address and the account's password.
#[tauri::command]
#[specta::specta]
pub async fn login_with_email_password(
    email: String,
    password: String,
) -> Result<kasirmu_core::desktop_link::WebSession, AppError> {
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    kasirmu_core::desktop_link::login_web_password(&base_url, &email, &password)
        .await
        .map_err(Into::into)
}
/// Email a link code to this device's account address (ADR #54 §2.6).
///
/// The no-browser route: the tablet cannot use Google's browser flows, and an account that is
/// not a Google one needs a way to prove itself. The address is confirmed against the tenant the
/// device already holds, so it can never aim a code at somebody else's mailbox.
#[tauri::command]
#[specta::specta]
pub async fn link_device_email_request(
    email: String,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let (api_key, machine_id) = {
        let ctx = state.bridge_ctx();
        kasirmu_bridge::license::stored_credentials(&ctx).await?
    };
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    kasirmu_core::desktop_link::request_desktop_link_code(&base_url, &api_key, &machine_id, &email)
        .await
        .map_err(Into::into)
}

/// Spend the emailed code and return the account it proved.
#[tauri::command]
#[specta::specta]
pub async fn link_device_email_consume(
    code: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::desktop_link::VerifiedAccount, AppError> {
    let (api_key, machine_id) = {
        let ctx = state.bridge_ctx();
        kasirmu_bridge::license::stored_credentials(&ctx).await?
    };
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    let mut account = kasirmu_core::desktop_link::consume_desktop_link_code(
        &base_url,
        &api_key,
        &machine_id,
        &code,
    )
    .await?;
    store_earned_credential(&state, Some(&account.tenant_id), account.terminal.as_ref()).await?;
    redact_terminal_secret(&mut account.terminal);
    Ok(account)
}

/// Whether a pre-session link reply may store its sync credential here.
///
/// The link doors run before any staff session exists, so the session
/// permission system cannot judge them; the install's recorded tenant
/// binding is the judge instead. A bound install accepts only its own
/// tenant's credential (same-tenant re-link after expiry stays possible);
/// a foreign or unnamed tenant is refused, because storing it would
/// silently reassign the terminal — and its sync stream — to another
/// merchant. An unbound install accepts its first link, including a
/// local-provisioned install that has users but no credential yet. Users
/// plus a stored credential with NO recorded binding cannot prove
/// sameness, so that overwrite is refused too: recovery from that state
/// is an owner action, not a pre-session door.
fn link_store_refused(
    bound_tenant: Option<&str>,
    populated: bool,
    has_credential: bool,
    incoming_tenant: Option<&str>,
) -> bool {
    let incoming = incoming_tenant.map(str::trim).filter(|t| !t.is_empty());
    match bound_tenant.map(str::trim).filter(|t| !t.is_empty()) {
        Some(bound) => incoming != Some(bound),
        None => populated && has_credential,
    }
}

/// Strip the device secret from a link reply before it crosses IPC.
///
/// The shell has already stored the credential; the renderer only ever
/// reads `issued`/`terminal_id` (the provisioning flow's
/// `device_credential_id`), so the secret itself has no renderer reader
/// and must not become one by riding the reply.
fn redact_terminal_secret(terminal: &mut Option<kasirmu_core::desktop_link::TerminalCredential>) {
    if let Some(terminal) = terminal {
        terminal.device_secret = None;
    }
}

/// Stores the sync credential a completed link earned, when one was issued.
///
/// A link that earned nothing is not an error: the account is linked either way, and the reply's
/// `issued` flag is what tells the two apart.
///
/// A storage failure is ALSO not a link failure. Propogating it made a successful sign-in report
/// "Could not sign in with Google" — the merchant's second complaint on 2026-12-14, after a link
/// whose credential had in fact been stored. The two facts are separate: the account is linked,
/// and sync needs the credential. So the error is logged and swallowed here, and the sync
/// settings surface (`has_api_key: false`, `enabled: false`) is where a missing credential is
/// visible and fixable, rather than being reported as a failed sign-in.
async fn store_earned_credential(
    state: &State<'_, AppState>,
    tenant_id: Option<&str>,
    terminal: Option<&kasirmu_core::desktop_link::TerminalCredential>,
) -> Result<(), AppError> {
    if terminal.is_some_and(|t| t.issued) {
        let db = state.db.lock().await;
        let (bound, populated, has_credential) = db
            .query_row(
                "SELECT COALESCE(NULLIF(TRIM(COALESCE((SELECT value FROM settings WHERE key = 'license.tenant_id'), ')), '), \
                        (SELECT tenant_id FROM provisioning WHERE TRIM(COALESCE(tenant_id, '')) <> '' LIMIT 1)), \
                        EXISTS(SELECT 1 FROM users), \
                        EXISTS(SELECT 1 FROM settings WHERE key = 'sync_terminal_id' \
                               AND TRIM(COALESCE(value, '')) <> '')",
                [],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, bool>(1)?,
                        r.get::<_, bool>(2)?,
                    ))
                },
            )
            .map_err(|e| AppError::Invalid(format!("reading the device link binding: {e}")))?;
        if link_store_refused(bound.as_deref(), populated, has_credential, tenant_id) {
            tracing::warn!(
                "refused a device-link credential for a tenant this install is not bound to"
            );
            return Err(AppError::PermissionDenied(
                "this device is already linked to a different account;                  unlinking or switching accounts requires the owner"
                    .into(),
            ));
        }
        // Record the binding this link just proved, so a later foreign
        // link is judged against it (and CRL identity reads the same row).
        if bound
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .is_none()
            && let Some(tenant) = tenant_id.map(str::trim).filter(|t| !t.is_empty())
        {
            let _ = kasirmu_core::Settings::set(
                &db,
                kasirmu_core::settings::keys::LICENSE_TENANT_ID,
                tenant,
            );
        }
        drop(db);
    }
    let ctx = state.bridge_ctx();
    if let Err(error) = kasirmu_bridge::sync::store_linked_terminal(&ctx, terminal).await {
        tracing::warn!(
            %error,
            "device link succeeded but the sync credential could not be stored; \
             the account is linked and sync can be re-enabled in Settings"
        );
    }
    Ok(())
}

/// Starts a device-code pairing session (ADR #56 §2.5 / §5 Q1).
#[tauri::command]
#[specta::specta]
pub async fn start_device_pairing(
    device_name: Option<String>,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::desktop_link::PairingSessionStart, AppError> {
    let ctx = state.bridge_ctx();
    let machine_id = kasirmu_bridge::license::get_machine_id(&ctx).await?;
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    let name = device_name.unwrap_or_else(|| "Desktop POS".to_string());
    kasirmu_core::desktop_link::start_device_pairing(&base_url, &machine_id, &name)
        .await
        .map_err(AppError::from)
}

/// Polls an active device-code pairing session (ADR #56 §2.5 / §5 Q1).
#[tauri::command]
#[specta::specta]
pub async fn poll_device_pairing(
    poll_token: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::desktop_link::PairingPollResponse, AppError> {
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    let mut resp = kasirmu_core::desktop_link::poll_device_pairing(&base_url, &poll_token)
        .await
        .map_err(AppError::from)?;
    if resp.status == "claimed" && resp.terminal.is_some() {
        let terminal = resp.terminal.clone();
        store_earned_credential(&state, resp.tenant_id.as_deref(), terminal.as_ref()).await?;
    }
    redact_terminal_secret(&mut resp.terminal);
    Ok(resp)
}

#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
