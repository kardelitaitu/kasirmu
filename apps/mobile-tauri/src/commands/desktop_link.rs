//! Device-link commands (ADR #54 §2.5) — the tablet shell's copy of the desktop command.
//!
//! The setup wizard lives in the shared `ui/`, so this step renders in BOTH shells; a command
//! only one shell registered would be an IPC parity gap the tablet discovers at runtime.
//!
//! The body is the same bridge call; the device's own credentials are read from the encrypted
//! Settings row, so no licence secret crosses IPC.

use std::time::Duration;

use tauri::State;

use crate::error::AppError;
use crate::state::AppState;

/// How long the wizard waits for the browser round trip (the server's pending link lives ten
/// minutes; five is enough for a consent screen and short enough not to pin a spinner).
const LINK_WAIT: Duration = Duration::from_secs(300);

/// The licence server origin every command in this module dials.
fn origin() -> String {
    kasirmu_core::attestation::resolved_origin().url
}

/// Spell an email address as the account records it (trimmed,
/// foundation tolerant discipline): a padded spelling typed in the
/// wizard or answered by the server would never match the recorded
/// address, so the link/sign-in doors send and answer only the
/// trimmed form. A blank address stays blank and the server refuses
/// it, exactly as before.
fn trimmed_email(email: &str) -> &str {
    foundation::identity::trimmed_identity_ref(Some(email)).unwrap_or_default()
}

/// Link this device to the account that signs in with Google.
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
    tracing::info!(
        "link_device_google: starting Google link flow for machine_id={}",
        machine_id
    );
    let app_handle = state.app.clone();
    let mut account = match kasirmu_bridge::desktop_link::link_device(
        &origin(),
        &api_key,
        &machine_id,
        LINK_WAIT,
        // Android registers the scheme in the manifest (intent-filter VIEW + BROWSABLE, data
        // scheme "kasirmu"), so the tab can offer a button straight back into the app.
        kasirmu_bridge::desktop_link::BrowserHandoff::DeepLink("kasirmu://return"),
        move |url: String| {
            let app_handle = app_handle.clone();
            async move {
                crate::commands::browser::open_in_browser(app_handle.as_ref(), &url)
                    .await
                    .map_err(|e| kasirmu_bridge::error::BridgeError::Internal(e.to_string()))
            }
        },
    )
    .await
    {
        Ok(acc) => {
            tracing::info!(
                "link_device_google: successfully linked account email={}",
                acc.email
            );
            acc
        }
        Err(e) => {
            tracing::error!("link_device_google: linking failed: {:?}", e);
            return Err(e.into());
        }
    };
    // The link earned a sync credential whenever the server could issue one; store it now so
    // the device is ready to sync (ADR #54 §2.5 step 7). Spell the tenant as the store leg
    // records it (trimmed), so the wizard never provisions under a padded spelling.
    // Tablet twin of the desktop shell door.
    account.tenant_id = foundation::identity::trimmed_identity_ref(Some(&account.tenant_id))
        .unwrap_or_default()
        .to_string();
    account.email = trimmed_email(&account.email).to_string();
    kasirmu_bridge::desktop_link_guard::store_earned_credential(
        &state.bridge_ctx(),
        Some(&account.tenant_id),
        account.terminal.as_ref(),
    )
    .await?;
    kasirmu_bridge::desktop_link_guard::redact_terminal_secret(&mut account.terminal);
    Ok(account)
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
    kasirmu_core::desktop_link::request_desktop_link_code(
        &origin(),
        &api_key,
        &machine_id,
        trimmed_email(&email),
    )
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
    let mut account = kasirmu_core::desktop_link::consume_desktop_link_code(
        &origin(),
        &api_key,
        &machine_id,
        &code,
    )
    .await?;
    // As link_device_google: answer the tenant and email trimmed, as recorded.
    account.tenant_id = foundation::identity::trimmed_identity_ref(Some(&account.tenant_id))
        .unwrap_or_default()
        .to_string();
    account.email = trimmed_email(&account.email).to_string();
    kasirmu_bridge::desktop_link_guard::store_earned_credential(
        &state.bridge_ctx(),
        Some(&account.tenant_id),
        account.terminal.as_ref(),
    )
    .await?;
    kasirmu_bridge::desktop_link_guard::redact_terminal_secret(&mut account.terminal);
    Ok(account)
}

/// Emails a 6-digit sign-in code to an address (register-or-login).
///
/// Goes through Rust rather than the WebView: `/web/*` enforces an Origin
/// allowlist the Tauri origins are not on (see `kasirmu_core::desktop_link`).
#[tauri::command]
#[specta::specta]
pub async fn request_email_login_code(email: String) -> Result<(), AppError> {
    kasirmu_core::desktop_link::request_web_login_code(&origin(), trimmed_email(&email))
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
    kasirmu_core::desktop_link::verify_web_login_code(&origin(), trimmed_email(&email), &code)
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
    kasirmu_core::desktop_link::login_web_password(&origin(), trimmed_email(&email), &password)
        .await
        .map_err(Into::into)
}
/// Starts a tablet device-code pairing session (ADR #56 §2.5 / §5 Q1).
#[tauri::command]
#[specta::specta]
pub async fn start_device_pairing(
    device_name: Option<String>,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::desktop_link::PairingSessionStart, AppError> {
    let ctx = state.bridge_ctx();
    let machine_id = kasirmu_bridge::license::get_machine_id(&ctx).await?;
    // The name is what the account owner reads on the claim page before
    // approving this device, and the server only trims it: a blank,
    // control-carrying or oversized renderer-supplied name would be
    // stored and shown as-is. The wizard always sends a real name, so
    // anything that is not a short printable one falls back to the
    // same default an absent name gets; a padded real name is trimmed.
    // Tablet twin of the desktop shell door.
    let name = device_name
        .map(|name| name.trim().to_string())
        .filter(|name| {
            !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
        })
        .unwrap_or_else(|| "Tablet POS".to_string());
    let session = kasirmu_core::desktop_link::start_device_pairing(&origin(), &machine_id, &name)
        .await
        .map_err(AppError::from)?;
    // The server mints exactly one shape (apps/license-server/pairing.go):
    // an 8-char Crockford code as XXXX-XXXX, a 64-hex poll token, an
    // RFC 3339 expiry ten minutes out, and an https QR URL on a
    // kasir.mu/ozpos.my.id host carrying that same code. Passing a
    // malformed reply through strands the wizard -- a blank/truncated
    // token polls 404 until expiry, a garbage expiry is NaN in the UI
    // so the session never refreshes, and a mismatched/downgraded QR
    // sends the operator's phone to claim a different session. Refuse
    // without echoing the server-supplied fields.
    let code_ok = session.code.len() == 9
        && session.code.as_bytes()[4] == b'-'
        && session
            .code
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 4 || b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b));
    let token_ok =
        session.poll_token.len() == 64 && session.poll_token.bytes().all(|b| b.is_ascii_hexdigit());
    // Parseable is not believable: the minted expiry is ten minutes
    // out (pairingSessionTTL), so judge it against this clock with
    // the five-minute skew tolerance the LAN stamp gates use. An
    // already-expired stamp renders a dead code the wizard replaces
    // at once -- minting again every poll tick if the server keeps
    // answering so -- and a far-future stamp never expires locally,
    // so the wizard polls a token the server buried after ten
    // minutes forever with no refresh. A tablet clock skewed past
    // the tolerance refuses here instead of stranding either way.
    let expiry_ok = chrono::DateTime::parse_from_rfc3339(&session.expires_at).is_ok_and(|expiry| {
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
    // The QR gate is the bridge's single implementation, shared
    // with the desktop shell; see kasirmu_bridge::browser.
    let qr_ok = kasirmu_bridge::browser::pairing_qr_url_ok(&session.qr_url, &session.code);
    if !(code_ok && token_ok && expiry_ok && qr_ok) {
        return Err(AppError::Internal(
            "pairing start returned a malformed session".into(),
        ));
    }
    Ok(session)
}

/// Polls an active tablet device-code pairing session (ADR #56 §2.5 / §5 Q1).
#[tauri::command]
#[specta::specta]
pub async fn poll_device_pairing(
    poll_token: String,
    state: State<'_, AppState>,
) -> Result<kasirmu_core::desktop_link::PairingPollResponse, AppError> {
    let mut resp = kasirmu_core::desktop_link::poll_device_pairing(&origin(), &poll_token)
        .await
        .map_err(AppError::from)?;
    // The wire vocabulary is exactly "pending" | "claimed" (the
    // server maps its internal "claiming" to "pending" and answers
    // expiry with 404). Anything else -- unknown, padded, or a case
    // variant -- is malformed: passing it through would strand the
    // wizard polling (it acts only on exact "claimed") and redact a
    // terminal secret that was never stored. Refuse without echoing
    // the server-supplied status.
    if !matches!(resp.status.as_str(), "pending" | "claimed") {
        return Err(AppError::Internal(
            "pairing poll returned an unrecognised status".into(),
        ));
    }
    // The server publishes "claimed" only once the tenant and the
    // terminal payload are attached (a claim still registering its
    // terminal polls as "pending"), so a claimed reply missing either
    // half is malformed. Answering Ok would let the wizard toast
    // success and activate against tenant "" with no credential
    // stored -- a pairing that never happened. Attached is not yet
    // issued, either: the payload finishClaim attaches is
    // {issued:false, reason} when terminal registration failed
    // server-side, and the wizard acts on exact "claimed" alone
    // without reading `issued`, while the store leg no-ops on
    // unissued and swallows a missing-halves fault. Judge the
    // terminal by the same foundation rule the store leg uses, so
    // only an issued credential with both halves can answer
    // claimed; the server-supplied reason is never echoed.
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
    if resp.status == "claimed"
        && (resp
            .tenant_id
            .as_deref()
            .is_none_or(|tenant| tenant.trim().is_empty())
            || !credential_issued)
    {
        return Err(AppError::Internal(
            "pairing claimed without a tenant or terminal credential".into(),
        ));
    }
    if resp.status == "claimed" && resp.terminal.is_some() {
        // Spell the tenant as the store leg records it: the tenant
        // judgement is foundation's tolerant discipline (padding is
        // trimmed), so a padded wire spelling must not reach the
        // wizard verbatim -- it hands tenant_id to provisioning,
        // where the padded spelling would never match the trimmed
        // recorded binding. The email is judged the same way: it is
        // the only account identity the wizard shows before
        // provisioning, and its generic fallback fires only on an
        // absent field, so a blank-after-trim spelling must read as
        // absent rather than as an account, and a padded one as the
        // address itself. Tablet twin of the desktop shell door.
        resp.tenant_id = foundation::identity::trimmed_identity(resp.tenant_id.take());
        resp.email = foundation::identity::trimmed_identity(resp.email.take());
        let terminal = resp.terminal.clone();
        kasirmu_bridge::desktop_link_guard::store_earned_credential(
            &state.bridge_ctx(),
            resp.tenant_id.as_deref(),
            terminal.as_ref(),
        )
        .await?;
    }
    kasirmu_bridge::desktop_link_guard::redact_terminal_secret(&mut resp.terminal);
    Ok(resp)
}

#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
