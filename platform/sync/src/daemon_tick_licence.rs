//! Licence ride-along for the sync daemon tick: verdict + CRL polling
//! against the licence server, applied locally (ADR #58 option C).
//!
//! Split out of `daemon_tick.rs` to keep files under the per-file size
//! budget; `daemon_tick` re-exports the surface its callers and tests use.

use super::super::*;

/// The licence ride-along tick: ask the licence server for this tenant's
/// verdict and apply it locally (ADR #58 option C).
///
/// **Why "ride any authenticated call" is implemented here and not on the
/// sync snapshot.** The obvious carrier looks like the snapshot envelope, but
/// that response is built and cached by the CLOUD server
/// (`apps/cloud-server/src/sync_api.rs`), which serialises the bytes once and
/// serves them from a Redis-backed cache keyed by an ETag version. A licence
/// verdict placed there would be served stale for the cache's whole lifetime,
/// or would have to bust the ETag on every heartbeat and turn a bulk data
/// cache into a per-request recompute. The cloud server also holds no licence
/// knowledge at all — its only subscription references are Stripe *plan*
/// updates in `webhooks.rs` — so it cannot author the verdict regardless.
///
/// The licence server already answers exactly this question, and
/// `LicenseStatusResponse` already carries `status`, `device_revoked` and
/// `expires_at`. Nothing is added to the wire: this phase simply makes the
/// call the Settings screen was the only thing making.
///
/// **Fail-open, and silent on failure.** An unreachable licence server, a
/// missing api key, or an undecryptable one all return without touching any
/// local state — the cached verdict stands and the till keeps working (§2.4).
/// Failures are logged at debug/warn, never surfaced as sync errors, so an
/// outage on this endpoint cannot back off data replication.
///
/// **Sessions are swept when the tenant verdict is `revoked`.** The bridge
/// owns the session store, so this cannot call
/// `invalidate_all_sessions` directly; it records the verdict and lets the
/// session gate enforce it on the next `create_session` (§2.7's "enforcement
/// never depends on the local DB refusing to open"). §2.5's at-once sweep for
/// the already-open session happens on the paths that have the bridge in
/// scope — which is why the cache write is the load-bearing half here.
/// Default interval between Certificate Revocation List (CRL) network polls (O-M37).
/// Prevents downloading, verifying RSA signatures, and rewriting DB on every sync tick.
pub const DEFAULT_CRL_POLL_INTERVAL_SECS: i64 = 900; // 15 minutes

/// Determine if CRL should be polled based on last checked timestamp and TTL window (O-M37).
pub fn should_poll_crl(
    crl_checked_at: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
    ttl_secs: i64,
) -> bool {
    match crl_checked_at {
        Some(ts) => match chrono::DateTime::parse_from_rfc3339(ts) {
            Ok(dt) => {
                let age = now.signed_duration_since(dt.with_timezone(&chrono::Utc));
                // Due when older than the TTL — and when further in
                // the FUTURE than the TTL. A small negative age is
                // clock skew on a just-written stamp; a large one
                // means the stamp was written by a clock set ahead
                // (since corrected, or a future-dated backup), and
                // waiting for wall-clock to catch up would freeze
                // revocation checks for the whole skew. Polling
                // restamps with the corrected clock.
                age.num_seconds() >= ttl_secs || age.num_seconds() < -ttl_secs
            }
            Err(_) => true,
        },
        None => true,
    }
}

/// Where the licence ride-along gets its verdicts.
///
/// Injection, not environment: the real source resolves its origin
/// through `OZ_LICENSE_SERVER_URL` in the process environment, so a
/// test that pointed the ride-along at a mock by mutating env would
/// race every parallel test in the process. Production passes
/// [`RealLicenceSource`] (the same core HTTP calls as before, build
/// fingerprint `None` — see the ride-along body); tests pass a
/// script. The credential read, decrypt fallback, verdict cache
/// write, and CRL TTL gate run for real either way.
type LicenceStatusFuture<'a> = std::pin::Pin<
    Box<
        dyn std::future::Future<
                Output = Result<
                    kasirmu_core::license_verification::LicenseStatusResponse,
                    kasirmu_core::CoreError,
                >,
            > + Send
            + 'a,
    >,
>;

type LicenceCrlFuture<'a> = std::pin::Pin<
    Box<
        dyn std::future::Future<
                Output = Result<
                    kasirmu_core::license_verification::CrlResponse,
                    kasirmu_core::CoreError,
                >,
            > + Send
            + 'a,
    >,
>;

pub(crate) trait LicenceSource: Send + Sync {
    fn status<'a>(
        &'a self,
        api_key: &'a str,
        machine_id: &'a str,
        hardware_fingerprint: Option<&'a str>,
        hardware_token: Option<&'a str>,
    ) -> LicenceStatusFuture<'a>;

    fn crl<'a>(&'a self) -> LicenceCrlFuture<'a>;

    /// Public key a changed CRL payload must verify against. The
    /// production source returns the embedded licence key, exactly
    /// as `verify_crl_signature` did; a scripted source may carry a
    /// test-only key so a fixture-signed CRL can pin the
    /// changed-payload path without real keys.
    fn crl_public_key_pem(&self) -> &str;
}

/// The production licence source: the core HTTP calls, unchanged.
struct RealLicenceSource;

impl LicenceSource for RealLicenceSource {
    fn status<'a>(
        &'a self,
        api_key: &'a str,
        machine_id: &'a str,
        hardware_fingerprint: Option<&'a str>,
        hardware_token: Option<&'a str>,
    ) -> LicenceStatusFuture<'a> {
        Box::pin(kasirmu_core::license_verification::check_license_status(
            api_key,
            machine_id,
            None,
            hardware_fingerprint,
            hardware_token,
        ))
    }

    fn crl<'a>(&'a self) -> LicenceCrlFuture<'a> {
        Box::pin(kasirmu_core::license_verification::fetch_license_crl(None))
    }

    fn crl_public_key_pem(&self) -> &str {
        kasirmu_core::license_verification::LICENSE_PUBLIC_KEY_PEM
    }
}

/// Scripted licence answers for the daemon harness (tests only).
/// Status and CRL answers are FIFO queues of results, so a revoked
/// verdict, an unreachable server, and a CRL poll are all scripted
/// entries; call counts are recorded for assertion. An unscripted
/// call refuses loudly rather than inventing a verdict.
#[cfg(test)]
pub(crate) struct ScriptedLicenceSource {
    status_answers: std::sync::Mutex<
        std::collections::VecDeque<
            Result<
                kasirmu_core::license_verification::LicenseStatusResponse,
                kasirmu_core::CoreError,
            >,
        >,
    >,
    crl_answers: std::sync::Mutex<
        std::collections::VecDeque<
            Result<kasirmu_core::license_verification::CrlResponse, kasirmu_core::CoreError>,
        >,
    >,
    status_calls: std::sync::atomic::AtomicUsize,
    crl_calls: std::sync::atomic::AtomicUsize,
    /// `(api_key, machine_id)` each status call presented, so tests
    /// can pin WHICH credential the ride-along sent (decrypted vs
    /// legacy-plaintext fallback), not just that it called.
    status_credentials: std::sync::Mutex<Vec<(String, String)>>,
    crl_public_key_pem: String,
}

#[cfg(test)]
impl ScriptedLicenceSource {
    pub(super) fn new(
        status_answers: Vec<
            Result<
                kasirmu_core::license_verification::LicenseStatusResponse,
                kasirmu_core::CoreError,
            >,
        >,
        crl_answers: Vec<
            Result<kasirmu_core::license_verification::CrlResponse, kasirmu_core::CoreError>,
        >,
    ) -> Self {
        Self {
            status_answers: std::sync::Mutex::new(status_answers.into()),
            crl_answers: std::sync::Mutex::new(crl_answers.into()),
            status_calls: std::sync::atomic::AtomicUsize::new(0),
            crl_calls: std::sync::atomic::AtomicUsize::new(0),
            status_credentials: std::sync::Mutex::new(Vec::new()),
            crl_public_key_pem: kasirmu_core::license_verification::LICENSE_PUBLIC_KEY_PEM
                .to_owned(),
        }
    }

    /// Verify scripted CRL payloads against a test-only public key
    /// instead of the embedded licence key (fixture-signed CRLs).
    pub(super) fn with_crl_public_key_pem(mut self, pem: &str) -> Self {
        self.crl_public_key_pem = pem.to_owned();
        self
    }

    pub(super) fn status_calls(&self) -> usize {
        self.status_calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn status_credentials(&self) -> Vec<(String, String)> {
        self.status_credentials.lock().unwrap().clone()
    }

    pub(super) fn crl_calls(&self) -> usize {
        self.crl_calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
impl LicenceSource for ScriptedLicenceSource {
    fn status<'a>(
        &'a self,
        api_key: &'a str,
        machine_id: &'a str,
        _hardware_fingerprint: Option<&'a str>,
        _hardware_token: Option<&'a str>,
    ) -> LicenceStatusFuture<'a> {
        self.status_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.status_credentials
            .lock()
            .unwrap()
            .push((api_key.to_owned(), machine_id.to_owned()));
        let answer = self.status_answers.lock().unwrap().pop_front();
        Box::pin(async move {
            answer.unwrap_or_else(|| {
                Err(kasirmu_core::CoreError::Internal(
                    "scripted licence source: no status answer scripted".into(),
                ))
            })
        })
    }

    fn crl<'a>(&'a self) -> LicenceCrlFuture<'a> {
        self.crl_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let answer = self.crl_answers.lock().unwrap().pop_front();
        Box::pin(async move {
            answer.unwrap_or_else(|| {
                Err(kasirmu_core::CoreError::Internal(
                    "scripted licence source: no CRL answer scripted".into(),
                ))
            })
        })
    }

    fn crl_public_key_pem(&self) -> &str {
        &self.crl_public_key_pem
    }
}

pub(crate) async fn run_license_ride_along(db: &DbConnection) {
    run_license_ride_along_with(db, &RealLicenceSource).await
}

pub(crate) async fn run_license_ride_along_with(db: &DbConnection, source: &dyn LicenceSource) {
    // Read the credentials this needs. The api key is stored encrypted
    // (machine-bound); a decrypt failure falls back to the legacy plaintext
    // form exactly as the bridge lane does, so a pre-encryption install is
    // not silently denied its revocation notice.
    let creds = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let api_key_enc = kasirmu_core::settings::Settings::get(&conn, "license.api_key")
                .ok()
                .flatten()
                .filter(|s| !s.is_empty())?;
            let machine_id = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::MACHINE_ID,
            )
            .ok()
            .flatten()
            .unwrap_or_default();
            let hardware_fingerprint = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::HARDWARE_FINGERPRINT,
            )
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
            let hardware_token = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::HARDWARE_TOKEN,
            )
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
            let crl_checked_at = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::CRL_CHECKED_AT,
            )
            .ok()
            .flatten();
            let cached_crl_json = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::CRL_CACHE_JSON,
            )
            .ok()
            .flatten();
            Some((
                api_key_enc,
                machine_id,
                hardware_fingerprint,
                hardware_token,
                crl_checked_at,
                cached_crl_json,
            ))
        })
        .await
        .unwrap_or(None)
    };

    let Some((
        api_key_enc,
        machine_id,
        hardware_fingerprint,
        hardware_token,
        crl_checked_at,
        cached_crl_json,
    )) = creds
    else {
        // No licence activated on this terminal — nothing to ask about.
        // This is the common path for a free/local install, so it is debug.
        tracing::debug!("licence ride-along skipped: no stored api key");
        return;
    };

    let api_key = match kasirmu_core::crypto::decrypt_api_key(&api_key_enc, &machine_id) {
        Ok(k) => k,
        Err(e) => {
            tracing::debug!(
                "licence ride-along: api key decryption failed, treating as legacy plaintext: {e}"
            );
            api_key_enc
        }
    };

    // No build fingerprint is sent from here, deliberately: `platform-sync` is shared
    // with the desktop shell (which has no APK to fingerprint) and does not
    // depend on `kasirmu-hal`, where the Android reader lives. Passing `None`
    // omits the field, which the server classifies as `unknown` — never
    // `mismatch` (§2.2), so this path cannot refuse a renewal. The Android tablet
    // reports its build fingerprint through the bridge's licence-status lane
    // (`kasirmu_bridge::license::check_license_status`), which can reach it.
    let resp = match source
        .status(
            &api_key,
            &machine_id,
            hardware_fingerprint.as_deref(),
            hardware_token.as_deref(),
        )
        .await
    {
        Ok(r) => r,
        Err(e) => {
            // Fail open: keep the cached verdict and keep selling. Logged at
            // warn (not error) because an unreachable licence server is an
            // expected condition on an offline-first till, not a fault.
            tracing::warn!("licence ride-along: status check failed, keeping cached verdict: {e}");
            return;
        }
    };

    // Read the device verdict and tenant_id before the response is moved into
    // the blocking closure below — it is needed for the log line and CRL check.
    let device_revoked = resp.device_revoked || resp.hardware_verified == Some(false);
    let tenant_id = resp.tenant_id.clone();

    let tenant_revoked = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            kasirmu_core::license_verification::apply_license_verdict_to_cache(&conn, &resp)
        })
        .await
        .unwrap_or(false)
    };

    if tenant_revoked || device_revoked {
        tracing::warn!(
            tenant_revoked,
            device_revoked,
            "licence ride-along recorded a revocation verdict (ADR #58 §2.4a.2/§2.5)"
        );
    }

    // Poll the signed CRL to enforce instantaneous revocation (ADR #58 §2.1/§2.2, O-M37).
    // Gated by TTL cache so full CRL download, RSA signature verification,
    // and database writes do not fire on every short sync tick.
    if should_poll_crl(
        crl_checked_at.as_deref(),
        chrono::Utc::now(),
        DEFAULT_CRL_POLL_INTERVAL_SECS,
    ) {
        if let Ok(crl_resp) = source.crl().await {
            let is_unchanged = cached_crl_json
                .as_deref()
                .map(|cached| cached.trim() == crl_resp.payload.trim())
                .unwrap_or(false);

            if is_unchanged {
                let db_clone = db.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let conn = db_clone.blocking_lock();
                    let _ = kasirmu_core::settings::Settings::set(
                        &conn,
                        kasirmu_core::settings::keys::CRL_CHECKED_AT,
                        &chrono::Utc::now().to_rfc3339(),
                    );
                })
                .await;
            } else if let Ok(crl_payload) =
                kasirmu_core::license_verification::verify_crl_signature_with_pem(
                    &crl_resp.payload,
                    &crl_resp.signature,
                    source.crl_public_key_pem(),
                )
            {
                let db_clone = db.clone();
                let mid = machine_id.clone();
                let tid = tenant_id.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let conn = db_clone.blocking_lock();
                    kasirmu_core::license_verification::apply_crl_to_cache(
                        &conn,
                        &crl_payload,
                        Some(&tid),
                        None,
                        Some(&mid),
                    )
                })
                .await;
            }
        }
    } else {
        tracing::debug!("licence ride-along: skipping CRL poll, cache within TTL window");
    }
}
