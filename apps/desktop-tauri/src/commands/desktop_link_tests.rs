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
// ── the doors themselves (round 16) ─────────────────────────────────
//
// The six cases above pin two guards the doors lean on. The doors had never run:
// their bodies are the tablet's only route to the licence server's device-link and
// browser-free sign-in endpoints, and every one of them reads the attested origin.
// OZ_LICENSE_SERVER_URL is the documented seam for pointing a debug build at a
// local server (crates/kasirmu-license/src/server_origin.rs:43), so each case
// drives a loopback server through the real door and leaves the environment as it
// found it. The env-mutating cases take one process-wide lock: the resolver reads
// the process environment, so two of them running at once would each see the
// other's origin.
mod doors {
    use super::super::*;

    use crate::state::AppState;
    use kasirmu_core::migrations;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::OnceLock;
    use tauri::Manager as _;

    /// The licence-server override every pairing case below points at
    /// its mock server. Aliases the production definition: a
    /// misspelled literal at one set/remove pair would leak the
    /// override into the next case instead of failing here.
    const LICENSE_SERVER_URL_ENV: &str = kasirmu_core::server_origin::ORIGIN_ENV_OVERRIDE;

    /// Async because every caller holds the guard across the door
    /// calls' awaits: a std MutexGuard there is clippy's
    /// await_holding_lock, and acquiring it would block a runtime
    /// thread while another case runs. A tokio mutex guard is built
    /// to be held across awaits and its acquisition yields.
    async fn env_lock() -> tokio::sync::MutexGuard<'static, ()> {
        static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
            .lock()
            .await
    }

    /// Serve responses in order, one connection each, and hand back the origin
    /// plus every raw request so a case can assert what was POSTed.
    fn multi_shot_server(
        responses: Vec<(&'static str, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for (status_line, body) in responses {
                let (mut stream, _) = listener.accept().expect("accept");
                let mut buffer: Vec<u8> = Vec::new();
                let mut chunk = [0_u8; 4096];
                loop {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&buffer);
                    if let Some(headers_end) = text.find("\r\n\r\n") {
                        let declared = text[..headers_end]
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if buffer.len() >= headers_end + 4 + declared {
                            break;
                        }
                    }
                }
                seen.push(String::from_utf8_lossy(&buffer).to_string());
                let response = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
            seen
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    /// A believable pairing expiry: the server mints ten minutes
    /// out, and the door now judges the stamp against this clock,
    /// so a fixed calendar fixture rots into an expired session.
    fn pairing_expiry() -> String {
        (chrono::Utc::now() + chrono::Duration::minutes(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    fn pre_session_app() -> tauri::App<tauri::test::MockRuntime> {
        let conn = migrations::fresh_db();
        let state = AppState::for_test_with_conn(conn);
        tauri::test::mock_builder()
            .manage(state)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap()
    }
    #[tokio::test]
    async fn an_unconfigured_install_refuses_both_email_link_doors() {
        // Held even though this case mutates nothing: the doors read the
        // origin from the environment, so it must not run beside a case
        // that is setting or removing the variable (see env_lock above).
        let _guard = env_lock().await;
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let request = link_device_email_request("owner@kasir.mu".into(), state.clone()).await;
        assert!(
            request.is_err(),
            "no stored credentials means no link request"
        );
        let request_text = format!("{request:?}");
        assert!(!request_text.contains("owner@kasir.mu"), "{request_text}");

        let consume = link_device_email_consume("ABCD-1234".into(), state.clone()).await;
        assert!(
            consume.is_err(),
            "no stored credentials means no link consume"
        );
    }

    #[tokio::test]
    async fn the_browser_free_sign_in_doors_post_to_the_resolved_origin() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![
            ("HTTP/1.1 200 OK", r#"{"status":"sent"}"#.to_string()),
            ("HTTP/1.1 200 OK", r#"{"token":"tok-email"}"#.to_string()),
            ("HTTP/1.1 200 OK", r#"{"token":"tok-password"}"#.to_string()),
        ]);
        // SAFETY: the process-wide lock above is held for the whole case, and the
        // variable is removed before it is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };

        request_email_login_code("owner@kasir.mu".into())
            .await
            .expect("the request door answers when the server accepts the address");
        let session = verify_email_login_code("owner@kasir.mu".into(), "123456".into())
            .await
            .expect("the verify door answers with a session");
        assert_eq!(session.token, "tok-email");
        assert!(!format!("{session:?}").contains("tok-email"));
        let password = login_with_email_password("owner@kasir.mu".into(), "s3cret-pw".into())
            .await
            .expect("the password door answers with a session");
        assert_eq!(password.token, "tok-password");

        let seen = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };
        assert_eq!(seen.len(), 3);
        assert!(seen[0].contains("owner@kasir.mu"), "{}", seen[0]);
        assert!(
            seen[2].contains("s3cret-pw"),
            "the password is POSTed, not logged"
        );
        assert!(!seen[1].contains("s3cret-pw"));
    }
    #[tokio::test]
    async fn a_pairing_session_starts_and_a_pending_poll_carries_no_terminal() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![
            (
                "HTTP/1.1 200 OK",
                format!(
                    r#"{{"code":"ABCD-1234","poll_token":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","expires_at":"{}","qr_url":"https://kasir.mu/pair?code=ABCD-1234"}}"#,
                    pairing_expiry()
                ),
            ),
            ("HTTP/1.1 200 OK", r#"{"status":"pending"}"#.to_string()),
        ]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let session = start_device_pairing(Some("Counter tablet".into()), state.clone())
            .await
            .expect("a pairing session starts against the resolved origin");
        assert_eq!(session.code, "ABCD-1234");
        assert_eq!(session.qr_url, "https://kasir.mu/pair?code=ABCD-1234");
        assert!(
            !format!("{session:?}")
                .contains("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );

        let pending = poll_device_pairing(session.poll_token.clone(), state.clone())
            .await
            .expect("a pending poll answers");
        assert_eq!(pending.status, "pending");
        assert!(pending.terminal.is_none());

        let seen = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };
        assert!(seen[0].contains("Counter tablet"), "{}", seen[0]);
        assert!(
            seen[1].contains("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            "{}",
            seen[1]
        );
    }

    #[tokio::test]
    async fn a_claimed_poll_strips_the_device_secret_before_the_reply() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![(
            "HTTP/1.1 200 OK",
            r#"{"status":"claimed","tenant_id":"tenant-99","email":"owner@kasir.mu","terminal":{"issued":true,"terminalId":"mach-tablet-1","deviceSecret":"sec-123"}}"#.to_string(),
        )]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let claimed = poll_device_pairing("token-xyz".into(), state.clone())
            .await
            .expect("a claimed poll answers");
        let _ = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        assert_eq!(claimed.status, "claimed");
        assert_eq!(claimed.tenant_id.as_deref(), Some("tenant-99"));
        let terminal = claimed.terminal.expect("the terminal payload survives");
        assert!(terminal.issued);
        assert_eq!(terminal.terminal_id.as_deref(), Some("mach-tablet-1"));
        assert!(
            terminal.device_secret.is_none(),
            "device secret must be stripped: {terminal:?}"
        );
        let printed = format!("{terminal:?}");
        assert!(!printed.contains("sec-123"), "{printed}");
    }

    #[tokio::test]
    async fn a_claimed_poll_answers_the_tenant_trimmed_as_recorded() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![(
            "HTTP/1.1 200 OK",
            r#"{"status":"claimed","tenant_id":" tenant-99 ","email":"owner@kasir.mu","terminal":{"issued":true,"terminalId":"mach-desktop-1","deviceSecret":"sec-123"}}"#.to_string(),
        )]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let claimed = poll_device_pairing("token-xyz".into(), state.clone())
            .await
            .expect("a claimed poll answers");
        let _ = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        // The store leg records the binding trimmed (foundation's
        // tolerant tenant discipline), so the reply the wizard acts
        // on -- and hands to provisioning as tenant_id -- must spell
        // the same tenant, not the padded wire spelling.
        assert_eq!(claimed.tenant_id.as_deref(), Some("tenant-99"));
    }

    #[tokio::test]
    async fn a_claimed_poll_answers_the_email_trimmed_or_absent() {
        // The claimed email is the only account identity the wizard
        // shows before provisioning ("Linked to {email}"), and it
        // falls back to a generic label only when the field is
        // absent -- a blank-after-trim string is not absent, so it
        // would defeat that fallback and leave the operator
        // provisioning under a tenant whose account was never shown.
        // Unlike the email-consume door, no core guard judges this
        // field: the shell judges tenant and credential only. Answer
        // the email as the tenant is answered, trimmed, with blank
        // read as absent; the claim itself still stands on its
        // tenant and credential.
        let _guard = env_lock().await;
        let claimed_body = |email: &str| {
            format!(
                r#"{{"status":"claimed","tenant_id":"tenant-99","email":"{email}","terminal":{{"issued":true,"terminalId":"mach-desktop-1","deviceSecret":"sec-123"}}}}"#
            )
        };
        let (origin, server) = multi_shot_server(vec![
            ("HTTP/1.1 200 OK", claimed_body("   ")),
            ("HTTP/1.1 200 OK", claimed_body(" owner@kasir.mu ")),
        ]);
        // SAFETY: env_lock held for the whole case; removed before release.
        unsafe { std::env::set_var("OZ_LICENSE_SERVER_URL", &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let blank = poll_device_pairing("token-xyz".into(), state.clone())
            .await
            .expect("a blank email does not undo a proven claim");
        let padded = poll_device_pairing("token-xyz".into(), state.clone())
            .await
            .expect("a padded email still claims");
        let _ = server.join().expect("server thread");
        unsafe { std::env::remove_var("OZ_LICENSE_SERVER_URL") };

        assert_eq!(
            blank.email, None,
            "blank reads as absent, not as an account"
        );
        assert_eq!(padded.email.as_deref(), Some("owner@kasir.mu"));
    }

    fn seeded_app() -> tauri::App<tauri::test::MockRuntime> {
        let conn = migrations::fresh_db();
        // A pre-M3c plaintext row is still accepted by sealed_api_key (see
        // crates/kasirmu-bridge/src/license_tests.rs:807), which is the cheapest
        // way to reach the doors'
        // post-credential half without standing up an activation.
        kasirmu_core::settings::Settings::set(&conn, "license.api_key", "oz-legacy-key")
            .expect("seed the api key");
        let state = AppState::for_test_with_conn(conn);
        tauri::test::mock_builder()
            .manage(state)
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap()
    }

    #[tokio::test]
    async fn a_seeded_credential_lets_the_email_link_doors_reach_the_server() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![
            ("HTTP/1.1 200 OK", r#"{"status":"sent"}"#.to_string()),
            (
                "HTTP/1.1 200 OK",
                r#"{"tenantId":"t-1","email":"owner@example.com","verified":true,"terminal":{"issued":true,"terminalId":"term-1","deviceSecret":"sec-abc"}}"#.to_string(),
            ),
        ]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = seeded_app();
        let state = app.state::<AppState>();

        link_device_email_request("owner@example.com".into(), state.clone())
            .await
            .expect("a seeded device may ask for a link code");
        let account = link_device_email_consume("code-1".into(), state.clone())
            .await
            .expect("a valid code returns the account");
        assert_eq!(account.tenant_id, "t-1");
        assert_eq!(account.email, "owner@example.com");
        assert!(account.verified);
        let terminal = account.terminal.expect("the earned credential survives");
        assert!(terminal.issued);
        assert_eq!(terminal.terminal_id.as_deref(), Some("term-1"));
        assert!(
            terminal.device_secret.is_none(),
            "the device secret must not cross IPC: {terminal:?}"
        );

        let seen = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };
        assert_eq!(seen.len(), 2);
        for request in &seen {
            assert!(
                request
                    .to_ascii_lowercase()
                    .contains("authorization: bearer oz-legacy-key"),
                "the stored credential authenticates both doors: {request}"
            );
        }
        assert!(seen[1].contains(r#""code":"code-1""#), "{}", seen[1]);
    }

    #[tokio::test]
    async fn a_refused_link_code_is_the_error_the_wizard_shows() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![(
            "HTTP/1.1 400 Bad Request",
            r#"{"error":"invalid or expired link code"}"#.to_string(),
        )]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = seeded_app();
        let state = app.state::<AppState>();

        let consume = link_device_email_consume("expired-code".into(), state.clone()).await;
        let _ = server.join().expect("server thread");
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        let text = format!("{consume:?}");
        assert!(consume.is_err(), "an expired code must refuse");
        assert!(
            text.to_ascii_lowercase().contains("expired"),
            "the server's reason reaches the wizard: {text}"
        );
    }
    #[tokio::test]
    async fn a_consume_that_earns_nothing_still_returns_the_account() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![(
            "HTTP/1.1 200 OK",
            r#"{"tenantId":"t-2","email":"owner@example.com","verified":true}"#.to_string(),
        )]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = seeded_app();
        let state = app.state::<AppState>();

        let account = link_device_email_consume("code-2".into(), state.clone())
            .await
            .expect("a link without a credential still proves the account");
        let _ = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        assert_eq!(account.tenant_id, "t-2");
        assert!(
            account.terminal.is_none(),
            "nothing was issued, nothing is stored"
        );
    }

    #[tokio::test]
    async fn an_email_consume_answers_the_tenant_trimmed_as_recorded() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![(
            "HTTP/1.1 200 OK",
            r#"{"tenantId":" t-1 ","email":"owner@example.com","verified":true,"terminal":{"issued":true,"terminalId":"term-1","deviceSecret":"sec-abc"}}"#.to_string(),
        )]);
        // SAFETY: env_lock held for the whole case; removed before release.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = seeded_app();
        let state = app.state::<AppState>();
        let account = link_device_email_consume("code-1".into(), state.clone())
            .await
            .expect("a valid code returns the account");
        let _ = server.join().expect("server thread");
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };
        // The store leg records the binding trimmed, so the reply the
        // wizard hands to provisioning must spell the same tenant.
        assert_eq!(account.tenant_id, "t-1");
    }

    #[tokio::test]
    async fn google_link_on_an_unconfigured_install_refuses_before_a_browser_opens() {
        let _guard = env_lock().await;
        // A 200 with no consent URL: the bridge refuses right after the
        // start exchange, BEFORE the opener is handed anything. That is the
        // only reachable failure arm from a headless test (a real success
        // would open the developer's browser and wait five minutes for a
        // loopback round trip), and it is the arm a pre-activation install
        // actually hits.
        let (origin, server) = multi_shot_server(vec![(
            "HTTP/1.1 200 OK",
            r#"{"authorizeUrl":""}"#.to_string(),
        )]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let refused = link_device_google(state.clone()).await;
        let seen = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        let text = format!("{refused:?}");
        assert!(refused.is_err(), "{text}");
        assert!(
            text.contains("consent URL"),
            "the server's missing URL is the reason: {text}"
        );
        assert_eq!(seen.len(), 1, "exactly one start request was made");
        assert!(
            seen[0].contains("pre_activation"),
            "an unconfigured install declares itself pre-activation: {}",
            seen[0]
        );
    }

    #[tokio::test]
    async fn google_link_on_a_seeded_install_reports_the_server_refusal() {
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![(
            "HTTP/1.1 503 Service Unavailable",
            r#"{"error":"link start unavailable"}"#.to_string(),
        )]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = seeded_app();
        let state = app.state::<AppState>();

        let refused = link_device_google(state.clone()).await;
        let seen = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        let text = format!("{refused:?}");
        assert!(refused.is_err(), "{text}");
        assert_eq!(seen.len(), 1);
        assert!(
            !seen[0].contains("pre_activation"),
            "a seeded key is not declared pre-activation: {}",
            seen[0]
        );
    }

    #[tokio::test]
    async fn an_unrecognised_poll_status_is_refused_and_stores_nothing() {
        // The wire vocabulary is exactly "pending" | "claimed": the
        // server maps its internal "claiming" to "pending" and answers
        // an expired session with 404, never a third status. The wizard
        // acts only on exact "claimed" and keeps polling otherwise, so
        // passing an unknown, padded, or case-variant status through
        // would strand pairing until local expiry -- and a padded
        // "claimed " would have its terminal secret redacted without
        // ever being stored. Refuse, without echoing the refused
        // status (it is server-supplied junk), and store nothing.
        let _guard = env_lock().await;
        let claimed_body = |status: &str| {
            format!(
                r#"{{"status":"{status}","tenant_id":"tenant-99","email":"owner@kasir.mu","terminal":{{"issued":true,"terminalId":"mach-desktop-1","deviceSecret":"sec-123"}}}}"#
            )
        };
        let (origin, server) = multi_shot_server(vec![
            ("HTTP/1.1 200 OK", claimed_body("expired")),
            ("HTTP/1.1 200 OK", claimed_body("claimed ")),
            ("HTTP/1.1 200 OK", claimed_body("Claimed")),
        ]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let mut replies = Vec::new();
        for _ in 0..3 {
            replies.push(poll_device_pairing("token-xyz".into(), state.clone()).await);
        }
        let _ = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        for (label, reply) in [
            ("unknown", &replies[0]),
            ("padded", &replies[1]),
            ("case-variant", &replies[2]),
        ] {
            let err = reply.as_ref().expect_err(label);
            assert!(
                matches!(err, AppError::Internal(msg)
                    if !msg.contains("expired") && !msg.contains("laimed")),
                "{label}: refused status must not be echoed: {err:?}"
            );
        }
        let stored: i64 = state
            .db
            .lock()
            .await
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key = 'sync_terminal_id'",
                [],
                |r| r.get(0),
            )
            .expect("count stored credential");
        assert_eq!(stored, 0, "an unrecognised status stores no credential");
    }

    #[tokio::test]
    async fn a_claimed_poll_without_tenant_or_terminal_is_not_a_pairing() {
        // The server publishes "claimed" only with the tenant and the
        // terminal payload attached ("claiming" polls as pending), so a
        // claimed reply missing either half is malformed. Returning it
        // as Ok would let the wizard toast success and activate with
        // tenant "" and no stored credential -- a pairing that never
        // happened. Every missing half is refused, nothing is stored.
        let _guard = env_lock().await;
        let (origin, server) = multi_shot_server(vec![
            (
                "HTTP/1.1 200 OK",
                r#"{"status":"claimed","email":"owner@kasir.mu","terminal":{"issued":true,"terminalId":"mach-desktop-1","deviceSecret":"sec-123"}}"#.to_string(),
            ),
            (
                "HTTP/1.1 200 OK",
                r#"{"status":"claimed","tenant_id":"  ","email":"owner@kasir.mu","terminal":{"issued":true,"terminalId":"mach-desktop-1","deviceSecret":"sec-123"}}"#.to_string(),
            ),
            (
                "HTTP/1.1 200 OK",
                r#"{"status":"claimed","tenant_id":"tenant-99","email":"owner@kasir.mu"}"#.to_string(),
            ),
            // Attached is not issued: finishClaim attaches
            // {issued:false, reason} when terminal registration failed
            // server-side, and an issued payload missing a half stores
            // nothing either. The wizard acts on exact "claimed" alone,
            // so both must refuse here rather than toast a pairing
            // whose credential was never stored (the tablet twin
            // already refuses both).
            (
                "HTTP/1.1 200 OK",
                r#"{"status":"claimed","tenant_id":"tenant-99","email":"owner@kasir.mu","terminal":{"issued":false,"reason":"register exploded"}}"#.to_string(),
            ),
            (
                "HTTP/1.1 200 OK",
                r#"{"status":"claimed","tenant_id":"tenant-99","email":"owner@kasir.mu","terminal":{"issued":true,"terminalId":"mach-desktop-1"}}"#.to_string(),
            ),
        ]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let mut replies = Vec::new();
        for _ in 0..5 {
            replies.push(poll_device_pairing("token-xyz".into(), state.clone()).await);
        }
        let _ = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        for (label, reply) in [
            ("tenantless", &replies[0]),
            ("blank-tenant", &replies[1]),
            ("terminalless", &replies[2]),
            ("unissued-terminal", &replies[3]),
            ("half-terminal", &replies[4]),
        ] {
            let err = reply.as_ref().expect_err(label);
            assert!(
                matches!(err, AppError::Internal(msg) if msg.contains("claimed")),
                "{label}: {err:?}"
            );
        }
        let stored: i64 = state
            .db
            .lock()
            .await
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key = 'sync_terminal_id'",
                [],
                |r| r.get(0),
            )
            .expect("count stored credential");
        assert_eq!(stored, 0, "a malformed claim stores no credential");
    }

    #[tokio::test]
    async fn a_malformed_pairing_start_is_refused_not_rendered() {
        // The server mints exactly: an 8-char Crockford code rendered
        // XXXX-XXXX, a 64-hex poll token, an RFC 3339 expiry, and an
        // https QR URL on a kasir.mu/ozpos.my.id host carrying that
        // same code. Anything else strands the wizard: a blank or
        // truncated token polls 404 until expiry, a garbage expiry
        // parses to NaN in the UI so the session never refreshes, and
        // a mismatched or downgraded QR sends the operator's phone to
        // claim a different (or no) session. Refuse every malformed
        // field without echoing the server-supplied token.
        let _guard = env_lock().await;
        let body = |code: &str, token: &str, expires: &str, qr: &str| {
            format!(
                r#"{{"code":"{code}","poll_token":"{token}","expires_at":"{expires}","qr_url":"{qr}"}}"#
            )
        };
        let token = "b".repeat(64);
        let expiry_owned = pairing_expiry();
        let expiry = expiry_owned.as_str();
        let qr = "https://kasir.mu/pair?code=ABCD-1234";
        let cases = [
            (
                "blank code",
                body("", &token, expiry, "https://kasir.mu/pair?code="),
            ),
            (
                "excluded letter",
                body(
                    "ABCI-1234",
                    &token,
                    expiry,
                    "https://kasir.mu/pair?code=ABCI-1234",
                ),
            ),
            ("short token", body("ABCD-1234", "token-xyz", expiry, qr)),
            (
                "padded token",
                body("ABCD-1234", &format!("{token} "), expiry, qr),
            ),
            (
                "garbage expiry",
                body("ABCD-1234", &token, "not-a-date", qr),
            ),
            // A parseable expiry is not a believable one: the server
            // mints ten minutes out, so an already-expired stamp
            // renders a dead code the wizard immediately replaces
            // (minting again every poll tick if the server keeps
            // answering so), and a far-future stamp never expires
            // locally -- the wizard polls a token the server buried
            // after ten minutes, forever, with no refresh.
            (
                "expired expiry",
                body("ABCD-1234", &token, "2000-01-01T00:00:00Z", qr),
            ),
            (
                "far-future expiry",
                body("ABCD-1234", &token, "2999-01-01T00:00:00Z", qr),
            ),
            (
                "qr code mismatch",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    "https://kasir.mu/pair?code=WXYZ-9876",
                ),
            ),
            (
                "qr foreign host",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    "https://evil.example/pair?code=ABCD-1234",
                ),
            ),
            (
                "qr downgrade",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    "http://kasir.mu/pair?code=ABCD-1234",
                ),
            ),
            (
                "qr loopback",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    "http://127.0.0.1:5173/pair?code=ABCD-1234",
                ),
            ),
            // The host check must judge the host a browser would dial,
            // not the text between the first two slashes: a fragment,
            // query or backslash ends the authority in every URL
            // parser, so each of these dials evil.example while the
            // allowlisted name sits in a part no browser treats as
            // the host. The QR is rendered for the operator's phone,
            // so passing one through sends the phone to claim the
            // session on a foreign origin.
            (
                "qr fragment-smuggled host",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    "https://evil.example#.kasir.mu/pair?code=ABCD-1234",
                ),
            ),
            (
                "qr query-smuggled host",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    "https://evil.example?.kasir.mu/pair?code=ABCD-1234",
                ),
            ),
            (
                "qr backslash-smuggled host",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    r"https://evil.example\\.kasir.mu/pair?code=ABCD-1234",
                ),
            ),
            (
                "qr credentialed host",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    "https://operator@kasir.mu/pair?code=ABCD-1234",
                ),
            ),
            (
                "qr padded url",
                body(
                    "ABCD-1234",
                    &token,
                    expiry,
                    " https://kasir.mu/pair?code=ABCD-1234",
                ),
            ),
        ];
        let responses = cases
            .iter()
            .map(|(_, b)| ("HTTP/1.1 200 OK", b.clone()))
            .collect::<Vec<_>>();
        let (origin, server) = multi_shot_server(responses);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        let mut replies = Vec::new();
        for _ in 0..cases.len() {
            replies.push(start_device_pairing(None, state.clone()).await);
        }
        let _ = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        for ((label, _), reply) in cases.iter().zip(replies.iter()) {
            let err = reply.as_ref().expect_err(label);
            assert!(
                matches!(err, AppError::Internal(msg)
                    if msg.contains("malformed") && !msg.contains(&token)),
                "{label}: {err:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_pairing_start_never_sends_a_blank_or_garbled_device_name() {
        let _guard = env_lock().await;
        let body = format!(
            r#"{{"code":"ABCD-1234","poll_token":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","expires_at":"{}","qr_url":"https://kasir.mu/pair?code=ABCD-1234"}}"#,
            pairing_expiry()
        );
        let (origin, server) = multi_shot_server(vec![
            ("HTTP/1.1 200 OK", body.clone()),
            ("HTTP/1.1 200 OK", body.clone()),
            ("HTTP/1.1 200 OK", body.clone()),
            ("HTTP/1.1 200 OK", body),
        ]);
        // SAFETY: the process-wide env_lock guard above is held for the
        // whole case, and every case in this module that reads or mutates
        // OZ_LICENSE_SERVER_URL takes that lock, so no other case accesses
        // the variable while it is set; it is removed before the guard
        // is released.
        unsafe { std::env::set_var(LICENSE_SERVER_URL_ENV, &origin) };
        let app = pre_session_app();
        let state = app.state::<AppState>();

        // The name is what the account owner reads on the claim page
        // before approving this device. The wizard always sends a real
        // one; a blank, control-carrying or oversized renderer-supplied
        // name must not reach the server as-is (the server only trims),
        // and a padded real name is sent trimmed.
        for name in [
            Some("   ".to_string()),
            Some("Counter\u{0007}bell".to_string()),
            Some("x".repeat(65)),
            Some("  Counter POS  ".to_string()),
        ] {
            start_device_pairing(name, state.clone())
                .await
                .expect("a pairing session starts");
        }
        let seen = server.join().expect("server thread");
        // SAFETY: the env_lock guard is still held here (it is released
        // only when the case returns), so removing the variable cannot
        // race another case in this module reading or mutating it.
        unsafe { std::env::remove_var(LICENSE_SERVER_URL_ENV) };

        assert_eq!(seen.len(), 4);
        for request in &seen[..3] {
            assert!(
                request.contains(r#""device_name":"Desktop POS""#),
                "blank/garbled/oversized names fall back to the default: {request}"
            );
        }
        assert!(
            seen[3].contains(r#""device_name":"Counter POS""#),
            "a padded real name is sent trimmed: {}",
            seen[3]
        );
    }
}
