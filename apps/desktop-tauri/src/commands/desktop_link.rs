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
    let linked = kasirmu_bridge::desktop_link::link_device(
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
    .await;
    // Raised on success and refusal alike: a refusal explains itself in the app window, so
    // the merchant has to be looking at it, not at the browser tab that just finished.
    if let Some(app) = state.app.as_ref() {
        crate::app_setup::bring_main_window_to_front(app);
    }
    let mut account = linked?;
    // The link earned a sync credential whenever the server could issue one; store it now so
    // the device is ready to sync (ADR #54 §2.5 step 7). Spell the tenant as the store leg
    // records it (trimmed), so the wizard never provisions under a padded spelling.
    account.tenant_id = foundation::identity::trimmed_identity_ref(Some(&account.tenant_id))
        .unwrap_or_default()
        .to_string();
    kasirmu_bridge::desktop_link_guard::store_earned_credential(
        &state.bridge_ctx(),
        Some(&account.tenant_id),
        account.terminal.as_ref(),
    )
    .await?;
    kasirmu_bridge::desktop_link_guard::redact_terminal_secret(&mut account.terminal);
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
    let (api_key, machine_id) =
        kasirmu_bridge::license::stored_credentials(&state.bridge_ctx()).await?;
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
    let (api_key, machine_id) =
        kasirmu_bridge::license::stored_credentials(&state.bridge_ctx()).await?;
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    let mut account = kasirmu_core::desktop_link::consume_desktop_link_code(
        &base_url,
        &api_key,
        &machine_id,
        &code,
    )
    .await?;
    // As link_device_google: answer the tenant trimmed, as recorded.
    account.tenant_id = foundation::identity::trimmed_identity_ref(Some(&account.tenant_id))
        .unwrap_or_default()
        .to_string();
    kasirmu_bridge::desktop_link_guard::store_earned_credential(
        &state.bridge_ctx(),
        Some(&account.tenant_id),
        account.terminal.as_ref(),
    )
    .await?;
    kasirmu_bridge::desktop_link_guard::redact_terminal_secret(&mut account.terminal);
    Ok(account)
}

/// Starts a device-code pairing session (ADR #56 §2.5 / §5 Q1).
#[tauri::command]
#[specta::specta]
pub async fn start_device_pairing(
    device_name: Option<String>,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::desktop_link::PairingSessionStart, AppError> {
    let machine_id = kasirmu_bridge::license::get_machine_id(&state.bridge_ctx()).await?;
    let base_url = kasirmu_core::attestation::resolved_origin().url;
    // The name is what the account owner reads on the claim page before
    // approving this device, and the server only trims it: a blank,
    // control-carrying or oversized renderer-supplied name would be
    // stored and shown as-is. The wizard always sends a real name, so
    // anything that is not a short printable one falls back to the
    // same default an absent name gets; a padded real name is trimmed.
    let name = device_name
        .map(|name| name.trim().to_string())
        .filter(|name| {
            !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
        })
        .unwrap_or_else(|| "Desktop POS".to_string());
    let s = kasirmu_core::desktop_link::start_device_pairing(&base_url, &machine_id, &name)
        .await
        .map_err(AppError::from)?;
    // The server mints exactly one shape (apps/license-server/pairing.go):
    // an 8-char Crockford code as XXXX-XXXX, a 64-hex poll token, an
    // RFC 3339 expiry, and an https QR URL on a kasir.mu/ozpos.my.id
    // host carrying that same code. Passing a malformed reply through
    // strands the wizard -- a blank/truncated token polls 404 until
    // expiry, a garbage expiry is NaN in the UI so the session never
    // refreshes, and a mismatched/downgraded QR sends the operator's
    // phone to claim a different session. Refuse without echoing the
    // server-supplied fields.
    let c = s.code.as_bytes();
    let code_ok = c.len() == 9
        && c[4] == b'-'
        && c.iter()
            .enumerate()
            .all(|(i, b)| i == 4 || b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(b));
    let qr_ok = crate::browser_url::pairing_qr_url_ok(&s.qr_url, &s.code);
    // Parseable is not believable: the minted expiry is ten minutes
    // out (pairingSessionTTL), so judge it against this clock with
    // the five-minute skew tolerance the LAN stamp gates use. An
    // already-expired stamp renders a dead code the wizard replaces
    // at once -- minting again every poll tick if the server keeps
    // answering so -- and a far-future stamp never expires locally,
    // so the wizard polls a token the server buried after ten
    // minutes forever with no refresh. A desktop clock skewed past
    // the tolerance refuses here instead of stranding either way.
    let expiry_ok = chrono::DateTime::parse_from_rfc3339(&s.expires_at).is_ok_and(|expiry| {
        let now = chrono::Utc::now();
        let expiry = expiry.with_timezone(&chrono::Utc);
        // Live strictly before the expiry instant (the UI's own
        // `Date.now() >= expires` reading), and no further out than
        // the minted TTL plus the skew tolerance, inclusive.
        foundation::time_verdict::deadline_verdict(
            now,
            expiry,
            foundation::time_verdict::Boundary::Exclusive,
        )
        .is_live()
            && foundation::time_verdict::deadline_verdict(
                expiry,
                now + chrono::Duration::minutes(15),
                foundation::time_verdict::Boundary::Inclusive,
            )
            .is_live()
    });
    let ok = code_ok
        && qr_ok
        && expiry_ok
        && s.poll_token.len() == 64
        && s.poll_token.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then_some(s)
        .ok_or_else(|| AppError::Internal("pairing start returned a malformed session".into()))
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
    // The wire vocabulary is exactly "pending" | "claimed" (the
    // server maps its internal "claiming" to "pending" and answers
    // expiry with 404), and "claimed" is published only once the
    // tenant and terminal payload are attached. Anything else is
    // malformed: passing it through would strand the wizard polling
    // (it acts only on exact "claimed"), redact a terminal secret
    // that was never stored, or toast success for a pairing that
    // never happened. Attached is not yet issued, either: the
    // payload finishClaim attaches is {issued:false, reason} when
    // terminal registration failed server-side, and the wizard acts
    // on exact "claimed" alone without reading `issued`, while the
    // store leg no-ops on unissued and swallows a missing-halves
    // fault. Judge the terminal by the same foundation rule the
    // store leg uses (as the tablet twin does), so only an issued
    // credential with both halves can answer claimed; the
    // server-supplied reason is never echoed. Refuse without
    // echoing the supplied status.
    let credential_issued = resp.terminal.as_ref().is_some_and(|terminal| {
        matches!(
            foundation::sync_dto::judge_linked_terminal(
                terminal.issued,
                terminal.terminal_id.as_deref(),
                terminal.device_secret.as_deref(),
            ),
            foundation::sync_dto::LinkedTerminalCredential::Present { .. }
        )
    });
    let refusal = match (resp.status.as_str(), &resp.tenant_id) {
        ("pending", _) => None,
        ("claimed", Some(tenant)) if !tenant.trim().is_empty() && credential_issued => None,
        ("claimed", _) => Some("pairing claimed without a tenant or terminal credential"),
        _ => Some("pairing poll returned an unrecognised status"),
    };
    if let Some(message) = refusal {
        return Err(AppError::Internal(message.into()));
    }
    if resp.status == "claimed" {
        // Spell the tenant as the store leg records it: the tenant
        // judgement is foundation's tolerant discipline (padding is
        // trimmed, tenant_binding_to_record), so a padded wire
        // spelling must not reach the wizard verbatim -- it hands
        // tenant_id to provisioning, where the padded spelling
        // would never match the trimmed recorded binding.
        resp.tenant_id = foundation::identity::trimmed_identity(resp.tenant_id.take());
        // The email is judged the same way: it is the only account
        // identity the wizard shows before provisioning, and its
        // generic fallback fires only on an absent field, so a
        // blank-after-trim spelling must read as absent rather than
        // as an account, and a padded one as the address itself.
        resp.email = foundation::identity::trimmed_identity(resp.email.take());
        kasirmu_bridge::desktop_link_guard::store_earned_credential(
            &state.bridge_ctx(),
            resp.tenant_id.as_deref(),
            resp.terminal.as_ref(),
        )
        .await?;
    }
    kasirmu_bridge::desktop_link_guard::redact_terminal_secret(&mut resp.terminal);
    Ok(resp)
}

#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
