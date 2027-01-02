//! Desktop device-link client (ADR #54 §2.5).
//!
//! The two calls a POS makes to link itself to an account: ask the licence server for
//! a consent URL, then exchange the loopback code for the linked account. The browser
//! launch, the loopback listener and the wizard UI live in the Tauri shell; everything
//! that can be tested without a window lives here.
//!
//! Key items: [`generate_pkce`](crate::desktop_link::generate_pkce),
//! [`generate_link_state`](crate::desktop_link::generate_link_state),
//! [`pkce_challenge`](crate::desktop_link::pkce_challenge),
//! [`start_desktop_link`](crate::desktop_link::start_desktop_link),
//! [`consume_desktop_link`](crate::desktop_link::consume_desktop_link) and
//! [`LinkedAccount`](crate::desktop_link::LinkedAccount).
//!
//! Invariants: the verifier leaves this process only in the `/start` request (the
//! challenge is what travels to Google), and the server refuses a code presented by a
//! machine other than the one that began the flow.

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::LicenseError;

/// Path a device link is started on.
pub const LINK_START_PATH: &str = "/api/v1/desktop/link/google/start";
/// Path the loopback code is exchanged on.
pub const LINK_CONSUME_PATH: &str = "/api/v1/desktop/link/consume";
/// Path an emailed link code is requested on (ADR #54 §2.6): no browser involved.
pub const LINK_EMAIL_REQUEST_PATH: &str = "/api/v1/desktop/link/email/request";
/// Path an emailed link code is spent on.
pub const LINK_EMAIL_CONSUME_PATH: &str = "/api/v1/desktop/link/email/consume";
/// Path a tablet device-code pairing session is started on (ADR #56 §2.5 / §5 Q1).
pub const PAIRING_START_PATH: &str = "/api/v1/pairing/start";
/// Path a tablet device-code pairing session is polled on.
pub const PAIRING_POLL_PATH: &str = "/api/v1/pairing/poll";
/// How long either link request may take.
const LINK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Response from starting a device-code pairing session (ADR #56 §2.5).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PairingSessionStart {
    /// 8-character Crockford Base32 human-friendly code (e.g. ABCD-1234).
    pub code: String,
    /// Secure random token the terminal presents when polling.
    pub poll_token: String,
    /// When this pairing session expires (RFC 3339).
    pub expires_at: String,
    /// Direct QR URL that operators can scan on their phone.
    pub qr_url: String,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for PairingSessionStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingSessionStart")
            .field("code", &self.code)
            .field("poll_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("qr_url", &self.qr_url)
            .finish()
    }
}

/// Response from polling an active device-code pairing session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct PairingPollResponse {
    /// Pairing status: "pending" | "claimed".
    pub status: String,
    /// Tenant ID assigned to this device upon claim.
    #[serde(default)]
    pub tenant_id: Option<String>,
    /// Account email that claimed this device.
    #[serde(default)]
    pub email: Option<String>,
    /// Sync terminal credentials issued upon claim.
    #[serde(default)]
    pub terminal: Option<TerminalCredential>,
}

/// A PKCE pair for one link attempt.
#[derive(Clone, PartialEq, Eq)]
pub struct Pkce {
    /// The secret half; sent only to the licence server at `/start`.
    pub verifier: String,
    /// The S256 of the verifier; travels to Google in the consent URL.
    pub challenge: String,
}

/// Redacted: the verifier is the secret half and never prints
/// (check-secret-debug gate); the challenge is public and stays.
impl std::fmt::Debug for Pkce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pkce")
            .field("verifier", &"<redacted>")
            .field("challenge", &self.challenge)
            .finish()
    }
}

/// Derives the S256 challenge for a verifier (RFC 7636 §4.2).
///
/// Pinned against the RFC's own worked example in the tests, because a challenge that
/// is merely self-consistent with our own verifier would pass every round-trip test and
/// still fail against Google.
pub fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

/// Generates a fresh PKCE pair.
///
/// The verifier is two UUIDv4s rendered as hex — 64 characters, 244 bits, drawn from the
/// same CSPRNG the crate already trusts. It is deliberately NOT the existing nonce helper:
/// that returns 32 hex characters, and RFC 7636 requires at least 43, so Google rejects
/// the shorter value outright. The test below is what caught that, not inspection.
pub fn generate_pkce() -> Pkce {
    let verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    Pkce {
        challenge: pkce_challenge(&verifier),
        verifier,
    }
}

/// Generates the state value for one link attempt.
///
/// Two UUIDv4s rendered as hex — 64 characters, 244 bits, the longest the
/// server's opaque-token rule accepts. The state does double duty: Google
/// echoes it to the licence server (binding the callback to the pending
/// flow), and the server echoes it again on the loopback redirect, where
/// the listener accepts only a callback carrying it. That second echo is
/// what stops any local process that finds the ephemeral port from
/// injecting a foreign code or error into the wait, so the value must be
/// unguessable, not merely unique.
pub fn generate_link_state() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// The sync credential a completed link earned (ADR #54 §2.5 step 6).
///
/// `issued` is always present, so a caller can tell a device that was linked but holds no
/// credential — the sync service was unconfigured, unreachable, or refused the key — from one
/// that got everything. A missing field parses as `None`, so an older server is still readable.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCredential {
    /// Whether the sync service issued a credential.
    pub issued: bool,
    /// The registered terminal id, when one was issued.
    pub terminal_id: Option<String>,
    /// The device secret, shown once, when one was issued.
    pub device_secret: Option<String>,
    /// Why nothing was issued, when `issued` is false.
    pub reason: Option<String>,
}
impl std::fmt::Debug for TerminalCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalCredential")
            .field("issued", &self.issued)
            .field("terminal_id", &self.terminal_id)
            .field("device_secret", &"<redacted>")
            .field("reason", &self.reason)
            .finish()
    }
}

/// The account a device was linked to, as the licence server reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LinkedAccount {
    /// Tenant record id the identity was bound to.
    pub tenant_id: String,
    /// Provider key, e.g. `google`.
    pub provider: String,
    /// The address the provider verified.
    pub email: String,
    /// The sync credential this link earned, when the server issued one.
    pub terminal: Option<TerminalCredential>,
}

/// The account an emailed code proved, as the licence server reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedAccount {
    /// Tenant record id the account belongs to.
    pub tenant_id: String,
    /// The address that received the code.
    pub email: String,
    /// Whether the account now counts as verified (true on success).
    pub verified: bool,
    /// The sync credential this link earned, when the server issued one.
    pub terminal: Option<TerminalCredential>,
}

#[derive(Deserialize)]
struct StartResponse {
    #[serde(rename = "authorizeUrl")]
    authorize_url: String,
}

/// Asks the licence server to begin a link and returns the URL to open in a browser.
///
/// The tenant is implied by `api_key`; the server also requires `machine_id` to be
/// registered to it, which is why an un-activated device cannot link.
#[cfg(feature = "sync-http")]
pub async fn start_desktop_link(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    state: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<String, LicenseError> {
    let mut payload = serde_json::json!({
        "machine_id": machine_id,
        "code_verifier": verifier,
        "state": state,
        "redirect_uri": redirect_uri,
    });
    if api_key.is_empty() {
        payload["pre_activation"] = serde_json::Value::Bool(true);
    }
    let response = post_json(
        base_url,
        LINK_START_PATH,
        api_key,
        &payload,
        "link start",
        "account",
    )
    .await?;
    let body: StartResponse = response
        .json()
        .await
        .map_err(|e| LicenseError::Internal(format!("link start response: {e}")))?;
    if !consent_url_binds_attempt(&body.authorize_url, state, verifier) {
        return Err(LicenseError::Internal(
            "link start answered with a consent URL that is not Google's for this link attempt"
                .to_string(),
        ));
    }
    Ok(body.authorize_url)
}

/// Whether a link-start success names Google's consent endpoint
/// FOR THIS ATTEMPT, the only shape the producer mints
/// (`oauthAuthorizeURL` in apps/license-server/web_oauth_google.go,
/// called from desktop_link_google.go with this attempt's state
/// and the S256 of its verifier). The desktop opener accepts any
/// public https host, so without this gate a compromised or
/// misconfigured server could aim the browser the app itself
/// opened at a credential-harvesting lookalike -- plain,
/// userinfo-confused (`accounts.google.com@evil.example`), a
/// lookalike subdomain, or fragment-smuggled -- and the merchant
/// would type their Google password into it mid-link. Host alone
/// is not enough either: a genuine Google URL carrying another
/// flow's state and challenge binds the merchant's consent to
/// that flow's pending record (another tenant/machine), and a
/// widened scope, `access_type=offline`, or a missing
/// `prompt=select_account` asks Google for more -- or for
/// whoever a shared browser is already signed in as -- than the
/// identity-only, explicit-choice consent the producer mints.
/// So the parameter set is the producer's exactly, each name
/// once: state and challenge bound to this attempt, S256, code,
/// identity scope, explicit account choice, a named client, and
/// a redirect back to the licence callback path. Judged with a
/// real parser, not by splitting on '/': whitespace, control
/// characters and backslashes are refused outright rather than
/// left for the parser to strip or fold into a different URL
/// than the string carries, and credentials, a non-default port
/// and a fragment are shapes the producer never emits. The
/// refused URL is never echoed: it may carry credentials.
#[cfg(feature = "sync-http")]
fn consent_url_binds_attempt(url: &str, state: &str, verifier: &str) -> bool {
    if url.is_empty()
        || url
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return false;
    }
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    if u.scheme() != "https"
        || u.host_str() != Some("accounts.google.com")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || u.fragment().is_some()
        || u.path() != "/o/oauth2/v2/auth"
    {
        return false;
    }
    let params: Vec<(String, String)> = u
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    // Exactly one value for `name`, or the shape is not the
    // producer's: a duplicated name is how a second state rides
    // behind the checked one.
    let get = |name: &str| {
        let mut found = params.iter().filter(|(k, _)| k == name);
        match (found.next(), found.next()) {
            (Some((_, v)), None) => Some(v.as_str()),
            _ => None,
        }
    };
    let challenge = pkce_challenge(verifier);
    // Eight names, each judged below: with the count pinned, no
    // ninth parameter (access_type, login_hint, ...) can ride
    // along unjudged.
    params.len() == 8
        && get("state") == Some(state)
        && get("code_challenge") == Some(challenge.as_str())
        && get("code_challenge_method") == Some("S256")
        && get("response_type") == Some("code")
        && get("scope") == Some("openid email profile")
        && get("prompt") == Some("select_account")
        && get("client_id").is_some_and(|v| !v.trim().is_empty())
        && get("redirect_uri").is_some_and(|v| {
            reqwest::Url::parse(v).is_ok_and(|r| {
                r.scheme() == "https"
                    && r.host_str().is_some_and(|h| !h.is_empty())
                    && r.username().is_empty()
                    && r.password().is_none()
                    && r.query().is_none()
                    && r.fragment().is_none()
                    && r.path() == "/api/v1/desktop/link/google/callback"
            })
        })
}

/// Exchanges the loopback code for the linked account.
///
/// A code that is unknown, expired, already spent, or bound to another machine answers
/// `400`, which maps to [`LicenseError::Validation`] on `link_code` so the wizard can say
/// "that link expired, try again" instead of showing a transport error.
#[cfg(feature = "sync-http")]
pub async fn consume_desktop_link(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    link_code: &str,
) -> Result<LinkedAccount, LicenseError> {
    let mut payload = serde_json::json!({ "link_code": link_code, "machine_id": machine_id });
    if api_key.is_empty() {
        payload["pre_activation"] = serde_json::Value::Bool(true);
    }
    let response = post_json(
        base_url,
        LINK_CONSUME_PATH,
        api_key,
        &payload,
        "link consume",
        "link_code",
    )
    .await?;
    let account: LinkedAccount = response
        .json()
        .await
        .map_err(|e| LicenseError::Internal(format!("link consume response: {e}")))?;
    refuse_unnamed_account(&account.tenant_id, &account.email, "link consume")?;
    Ok(account)
}

/// Asks the licence server to email a link code to this device's account address.
///
/// The server accepts only the tenant's OWN address (it is proven by the device's key), so a
/// mismatch answers `403` and maps to a validation on `email` — a field the user typed and can
/// correct, rather than an outage.
#[cfg(feature = "sync-http")]
pub async fn request_desktop_link_code(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    email: &str,
) -> Result<(), LicenseError> {
    post_json(
        base_url,
        LINK_EMAIL_REQUEST_PATH,
        api_key,
        &serde_json::json!({ "machine_id": machine_id, "email": email }),
        "link email request",
        "email",
    )
    .await?;
    Ok(())
}

/// Spends an emailed link code and returns the account it proved.
#[cfg(feature = "sync-http")]
pub async fn consume_desktop_link_code(
    base_url: &str,
    api_key: &str,
    machine_id: &str,
    code: &str,
) -> Result<VerifiedAccount, LicenseError> {
    let response = post_json(
        base_url,
        LINK_EMAIL_CONSUME_PATH,
        api_key,
        &serde_json::json!({ "machine_id": machine_id, "code": code }),
        "link email consume",
        "code",
    )
    .await?;
    let account: VerifiedAccount = response
        .json()
        .await
        .map_err(|e| LicenseError::Internal(format!("link email consume response: {e}")))?;
    // Success means verified: the producer answers a spent code with
    // `verified: true` and refuses a bad/expired/spent code with a
    // non-2xx, so a success status carrying `verified: false` is a
    // contradictory body, not a linked account. Refuse it here,
    // before the caller stores the terminal credential it may carry
    // or reports the link complete. Internal, not a field
    // validation: the code may already be spent server-side.
    if !account.verified {
        return Err(LicenseError::Internal(
            "link email consume answered without verifying the account".to_string(),
        ));
    }
    refuse_unnamed_account(&account.tenant_id, &account.email, "link email consume")?;
    Ok(account)
}

/// Refuses a consume success that names no account. Both producers
/// answer success only with the tenant and address they proved, so a
/// blank tenant or email is a contradictory body, not a link. It
/// must refuse here, before the caller stores the terminal
/// credential the body may carry: the shells judge that store by
/// `tenant_id`, and a blank tenant on an unbound install is not
/// refused there and records no binding, so the credential would be
/// stored for an account nothing proved. `Internal`, not a field
/// validation: the code may already be spent server-side.
#[cfg(feature = "sync-http")]
fn refuse_unnamed_account(tenant_id: &str, email: &str, what: &str) -> Result<(), LicenseError> {
    if foundation::identity::trimmed_identity_ref(Some(tenant_id)).is_none()
        || foundation::identity::trimmed_identity_ref(Some(email)).is_none()
    {
        return Err(LicenseError::Internal(format!(
            "{what} answered without naming the linked account"
        )));
    }
    Ok(())
}

/// Starts a tablet device-code pairing session (ADR #56 §2.5 / §5 Q1).
#[cfg(feature = "sync-http")]
pub async fn start_device_pairing(
    base_url: &str,
    machine_id: &str,
    device_name: &str,
) -> Result<PairingSessionStart, LicenseError> {
    let url = format!("{}{PAIRING_START_PATH}", base_url.trim_end_matches('/'));
    let client = crate::hardened_http_client_builder()
        .timeout(LINK_TIMEOUT)
        .build()
        .map_err(|e| LicenseError::Internal(format!("pairing start client: {e}")))?;
    let response = client
        .post(&url)
        .json(&serde_json::json!({
            "machine_id": machine_id,
            "device_name": device_name,
        }))
        .send()
        .await
        .map_err(|e| {
            LicenseError::Internal(format!("pairing start request to {base_url} failed: {e}"))
        })?;
    if !response.status().is_success() {
        let status = response.status();
        let detail = response.text().await.unwrap_or_default();
        return Err(LicenseError::Validation {
            field: "pairing",
            message: format!("pairing start failed ({status}): {detail}"),
        });
    }
    response
        .json()
        .await
        .map_err(|e| LicenseError::Internal(format!("pairing start response: {e}")))
}

/// Polls an active tablet device-code pairing session (ADR #56 §2.5 / §5 Q1).
#[cfg(feature = "sync-http")]
pub async fn poll_device_pairing(
    base_url: &str,
    poll_token: &str,
) -> Result<PairingPollResponse, LicenseError> {
    let url = format!("{}{PAIRING_POLL_PATH}", base_url.trim_end_matches('/'));
    let client = crate::hardened_http_client_builder()
        .timeout(LINK_TIMEOUT)
        .build()
        .map_err(|e| LicenseError::Internal(format!("pairing poll client: {e}")))?;
    let response = client
        .post(&url)
        .json(&serde_json::json!({
            "poll_token": poll_token,
        }))
        .send()
        .await
        .map_err(|e| {
            LicenseError::Internal(format!("pairing poll request to {base_url} failed: {e}"))
        })?;
    if !response.status().is_success() {
        let status = response.status();
        let detail = response.text().await.unwrap_or_default();
        return Err(LicenseError::Validation {
            field: "pairing",
            message: format!("pairing poll failed ({status}): {detail}"),
        });
    }
    response
        .json()
        .await
        .map_err(|e| LicenseError::Internal(format!("pairing poll response: {e}")))
}

/// POSTs a JSON body with the device's bearer key, mapping failures to typed errors.
#[cfg(feature = "sync-http")]
async fn post_json(
    base_url: &str,
    path: &str,
    api_key: &str,
    body: &serde_json::Value,
    what: &str,
    field: &'static str,
) -> Result<reqwest::Response, LicenseError> {
    let url = format!("{}{path}", base_url.trim_end_matches('/'));
    let client = crate::hardened_http_client_builder()
        .timeout(LINK_TIMEOUT)
        .build()
        .map_err(|e| LicenseError::Internal(format!("{what} client: {e}")))?;

    let mut req = client.post(&url);
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }
    let response = req.json(body).send().await.map_err(|e| {
        let mut chain = format!("{e}");
        let mut curr: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(&e);
        while let Some(src) = curr {
            chain.push_str(&format!(" -> {src}"));
            curr = src.source();
        }
        LicenseError::Internal(format!("{what} request to {base_url} failed: {chain}"))
    })?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    // The user-actionable refusals, not outages: 400 (a bad or spent code), 403 (an address
    // that is not this store's, or an inactive account) and 429 (too many attempts) all become
    // field validations, so the wizard can point at the field instead of saying "try again".
    if matches!(
        status,
        reqwest::StatusCode::BAD_REQUEST
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::TOO_MANY_REQUESTS
    ) {
        let detail = response.text().await.unwrap_or_default();
        return Err(LicenseError::Validation {
            field,
            message: format!("the licence server refused {what}: {detail}"),
        });
    }
    Err(LicenseError::Internal(format!(
        "{what} at {base_url} answered {status}"
    )))
}
// ── Email account auth (website-plan.md §5/§11) ───────────────────────
//
// The email half of the wizard's account step: prove an address by a 6-digit
// code, or by a password the account already set. Both end in the same place —
// a session — and both live on the licence server, so in the crate they sit
// beside the device-link calls rather than in the shell.
//
// **Why Rust and not `fetch` from the WebView.** `/web/*` enforces an Origin
// allowlist (`webOriginAllowed`, apps/license-server/web_otp.go:634). A Tauri
// WebView sends `Origin: tauri://localhost` (desktop) or
// `https://tauri.localhost` (Android), and neither is on it, so a browser call
// would be refused with 403 — the same status a CORS failure wears. From here
// there is no Origin header at all, which the server reads as a non-browser
// caller and allows. This is the seam every other licence call already uses.

/// Path an emailed sign-in code is requested on.
pub const WEB_OTP_REQUEST_PATH: &str = "/api/v1/web/request-otp";
/// Path an emailed sign-in code is spent on.
pub const WEB_OTP_VERIFY_PATH: &str = "/api/v1/web/verify-otp";
/// Path an email + password sign-in is made on.
pub const WEB_LOGIN_PASSWORD_PATH: &str = "/api/v1/web/login";

/// The session a completed email sign-in earned.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct WebSession {
    /// Bearer token for the `/web/*` surface.
    pub token: String,
}
impl std::fmt::Debug for WebSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebSession")
            .field("token", &"<redacted>")
            .finish()
    }
}

/// Asks the licence server to email a 6-digit sign-in code.
///
/// Register-or-login: an address with no account yet signs one up, and the
/// reply is identical either way so the call never reveals whether the account
/// existed. A refusal is a field validation — 429 (too many attempts), 503
/// (no SMTP configured) — so the wizard can explain it rather than say "retry".
#[cfg(feature = "sync-http")]
pub async fn request_web_login_code(base_url: &str, email: &str) -> Result<(), LicenseError> {
    let body = serde_json::json!({ "email": email });
    post_web_json(
        base_url,
        WEB_OTP_REQUEST_PATH,
        &body,
        "sign-in code request",
        "email",
    )
    .await?;
    Ok(())
}

/// Spends an emailed sign-in code and returns the session it proved.
#[cfg(feature = "sync-http")]
pub async fn verify_web_login_code(
    base_url: &str,
    email: &str,
    code: &str,
) -> Result<WebSession, LicenseError> {
    let body = serde_json::json!({ "email": email, "code": code });
    let response = post_web_json(
        base_url,
        WEB_OTP_VERIFY_PATH,
        &body,
        "sign-in code check",
        "code",
    )
    .await?;
    parse_web_session(response, "sign-in code").await
}

/// Signs in with an email address and the account's password.
///
/// An account that never set a password gets the same generic 401 as a wrong
/// one, by design (`web_password.go:17`) — so the caller must offer the code
/// route as the way forward rather than reading a 401 as "wrong password".
#[cfg(feature = "sync-http")]
pub async fn login_web_password(
    base_url: &str,
    email: &str,
    password: &str,
) -> Result<WebSession, LicenseError> {
    let body = serde_json::json!({ "email": email, "password": password });
    let response = post_web_json(
        base_url,
        WEB_LOGIN_PASSWORD_PATH,
        &body,
        "password sign-in",
        "password",
    )
    .await?;
    parse_web_session(response, "password sign-in").await
}

/// Parses a sign-in success, refusing one that carries no session.
/// The wizard completes the account step on any `Ok` and never reads
/// the token, so an empty or blank token would report sign-in
/// complete with no session behind it. `Internal`, not a field
/// validation: the code or password may already have been accepted
/// server-side, so blaming the field would invite a retype of a
/// credential that was not wrong.
#[cfg(feature = "sync-http")]
async fn parse_web_session(
    response: reqwest::Response,
    what: &str,
) -> Result<WebSession, LicenseError> {
    let session: WebSession = response
        .json()
        .await
        .map_err(|e| LicenseError::Internal(format!("{what} response: {e}")))?;
    if session.token.trim().is_empty() {
        return Err(LicenseError::Internal(format!(
            "{what} answered without a session token"
        )));
    }
    Ok(session)
}

/// POSTs a JSON body to a `/web/*` endpoint, mapping refusals to typed errors.
///
/// Deliberately unauthenticated and Origin-free: these are the endpoints that
/// *establish* a session, so there is no bearer key to send, and their origin
/// allowlist admits a request that carries no `Origin` at all.
#[cfg(feature = "sync-http")]
async fn post_web_json(
    base_url: &str,
    path: &str,
    body: &serde_json::Value,
    what: &str,
    field: &'static str,
) -> Result<reqwest::Response, LicenseError> {
    let url = format!("{}{path}", base_url.trim_end_matches('/'));
    let client = crate::hardened_http_client_builder()
        .timeout(LINK_TIMEOUT)
        .build()
        .map_err(|e| LicenseError::Internal(format!("{what} client: {e}")))?;
    let response =
        client.post(&url).json(body).send().await.map_err(|e| {
            LicenseError::Internal(format!("{what} request to {base_url} failed: {e}"))
        })?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    // The refusals a merchant can act on: a bad or spent code, a wrong
    // password, an attempt budget spent (429), or SMTP unconfigured (503).
    // 403 is included because the allowlist answers with it — if it ever
    // fires here, the message says so rather than reading as a network fault.
    if matches!(
        status,
        reqwest::StatusCode::BAD_REQUEST
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::UNAUTHORIZED
            | reqwest::StatusCode::TOO_MANY_REQUESTS
            | reqwest::StatusCode::SERVICE_UNAVAILABLE
    ) {
        let detail = response.text().await.unwrap_or_default();
        return Err(LicenseError::Validation {
            field,
            message: format!("the licence server refused {what}: {detail}"),
        });
    }
    Err(LicenseError::Internal(format!(
        "{what} at {base_url} answered {status}"
    )))
}

#[cfg(test)]
#[path = "desktop_link_tests.rs"]
mod tests;
