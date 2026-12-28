//! Licence cache/store lane — the SQLite half of licence verification.
//!
//! Pure + HTTP licence code lives in `kasirmu-license` (core-ceiling
//! policy E extraction, 2026-12-25); the functions that write the local
//! `tenant_subscription` row and settings cache stay in core this slice.
//! Re-exported through `crate::license_verification` so call sites are
//! unchanged.

use std::sync::Arc;

use kasirmu_license::{
    CrlPayload, LicenseStatusResponse, ParsedCrlSets, SignedSubscriptionPayload,
};

use crate::error::CoreError;

/// Apply a server licence verdict to the local cache, and report whether the
/// tenant is now revoked.
///
/// This is the shared body of ADR #58 option C ("ride any authenticated
/// call"): the same three local effects must happen wherever a server verdict
/// arrives, and duplicating them per call site is how a revocation path
/// silently drifts from its sibling.
///
/// The effects, in this order and deliberately:
///
/// 1. Refresh the local `tenant_subscription` row's server-authoritative
///    `status` (`refresh_subscription_status_from_server`); the signed
///    `expires_at` is re-written only when the payload already binds it.
/// 2. Cache the per-device verdict in `keys::DEVICE_REVOKED`, so the session
///    gate can enforce it without a network call (ADR #58 §2.4a.2, §2.7).
/// 3. Return whether the **tenant** verdict is `revoked`, so the caller can
///    drop live sessions.
///
/// **Why the cache write precedes the return.** The caller sweeps live
/// sessions on a `revoked` answer. If the sweep ran before the write, a
/// session created in that window would read the stale `active` row and slip
/// through; writing first means such a session fails closed on the cached
/// verdict instead. §2.5 names this ordering explicitly.
///
/// **Fail-open on any write failure.** Both writes are logged and swallowed:
/// the verdict is a *restriction*, and losing it must leave the device
/// working rather than lock a till (§2.4). A `None` `tenant_id` row is a
/// no-op, not an error — the caller has already handled the
/// no-license-activated path before any network call.
///
/// # Arguments
/// * `conn` — global identity database connection.
/// * `resp` — a signature-unverified status response; this only caches
///   server-authored *lifecycle* fields, never quota, so no signature is
///   trusted here (quota still comes from the signed payload).
///
/// # Returns
/// `true` when the tenant-level status is `revoked` — the caller must then
/// drop every live session. `false` for every other status, including the
/// device-level verdict, which the caller reads from the cache instead.
pub fn apply_license_verdict_to_cache(
    conn: &rusqlite::Connection,
    resp: &LicenseStatusResponse,
) -> bool {
    if let Err(e) = refresh_subscription_status_from_server(
        conn,
        "default",
        &resp.status,
        resp.expires_at.as_deref(),
    ) {
        tracing::warn!("failed to refresh subscription status cache: {e}");
    }

    // Server-authored only — never written from user input. A failed write
    // fails open (the device keeps working), which is the direction §2.4
    // requires for anything that could otherwise lock a till.
    let device_revoked = resp.device_revoked || resp.hardware_verified == Some(false);
    if let Err(e) = crate::settings::Settings::set(
        conn,
        crate::settings::keys::DEVICE_REVOKED,
        if device_revoked { "true" } else { "false" },
    ) {
        tracing::warn!("failed to persist device_revoked cache: {e}");
    }

    if resp.hardware_verified == Some(true)
        && let Err(e) = crate::settings::Settings::set(
            conn,
            crate::settings::keys::MACHINE_VERIFIED_AT,
            &chrono::Utc::now().to_rfc3339(),
        )
    {
        tracing::warn!("failed to persist machine_verified_at cache: {e}");
    }

    if let Some(ref tok) = resp.hardware_token
        && let Err(e) =
            crate::settings::Settings::set(conn, crate::settings::keys::HARDWARE_TOKEN, tok)
    {
        tracing::warn!("failed to persist hardware_token cache: {e}");
    }

    resp.status.eq_ignore_ascii_case("revoked")
}

/// Store a signed subscription payload in the local `tenant_subscription`
/// table after an activation or a renewal.
///
/// It deliberately does NOT take, or write, the API key. The live key is
/// sealed once into the machine-bound `license.api_key` settings row by the
/// bridge lane, which is the only reader of it; a second, unencrypted copy in
/// this table duplicated the secret for no consumer. The
/// `tenant_subscription.api_key` column is left out of the INSERT below, so
/// a row written here gets the column's empty default — but "the column
/// keeps its empty default" is true only of a FRESH install, and only of a
/// row this function has just written. Read the writers together:
///
/// - the `INSERT OR REPLACE` below DOES clear a legacy value, on activate
///   and on renew, because the omitted column falls back to its default;
/// - the only production `UPDATE` of this table,
///   `refresh_subscription_status_from_server` below, is partial and leaves
///   the column exactly as it found it;
/// - pause and resume never touch this table at all —
///   `crates/kasirmu-bridge/src/license.rs` (`pause_subscription` and
///   `resume_subscription`) read the sealed settings key and write nothing
///   locally.
///
/// So the window is real: an install that activated BEFORE `5e054714e` and
/// has not re-activated or renewed since still carries a cleartext API key
/// in this column, and nothing scrubs it — no code path and no migration.
/// Closing it is a data mutation, not a doc fix, and is parked together with
/// dropping the column (dropping would mutate hosted merchant databases, and
/// `TenantSubscription::load` still selects it, so the field stays on the
/// struct either way).
pub fn store_subscription(
    conn: &rusqlite::Connection,
    tenant_id: &str,
    signed_payload: &str,
    signature: &str,
) -> Result<(), CoreError> {
    // Parse the payload to extract tier info. The 1g primary wire name
    // is `max_locations`, with the legacy `max_stores` still accepted
    // from pre-rename servers; either lands in the local
    // `max_locations` column.
    let payload: SignedSubscriptionPayload = serde_json::from_str(signed_payload)
        .map_err(|e| CoreError::Internal(format!("failed to parse signed payload: {e}")))?;

    let allowed_types_json =
        serde_json::to_string(&payload.allowed_types).unwrap_or_else(|_| "[]".into());

    conn.execute(
        "INSERT OR REPLACE INTO tenant_subscription
         (tenant_id, tier_key, status, expires_at, max_locations,
          max_pos_instances, allowed_types_json, signature, signed_payload,
          updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        rusqlite::params![
            tenant_id,
            payload.tier_key,
            payload.status,
            payload.expires_at,
            payload.effective_max_locations(),
            payload.max_pos_instances,
            allowed_types_json,
            signature,
            signed_payload,
        ],
    )?;

    Ok(())
}

/// Refresh the local cache from a successful `/api/v1/license/status` response.
///
/// ADR-81 D4: `status` is the server's lifecycle verdict and may be written
/// without a signature; `expires_at` is a SIGNATURE-COVERED claim and may not.
/// The status endpoint does not re-issue a payload, so the expiry is written
/// only when the row's verified payload already names exactly that expiry (a
/// no-op then); a different one is IGNORED - never written - because a real
/// extension arrives as a freshly signed payload through
/// [`store_subscription`] - the re-sign path - and reaches the row that way.
///
/// The two writes are deliberately DECOUPLED: an unbound expiry must not
/// take the status down with it. This call used to refuse totally, and the
/// status response always carries an expiry, so any verdict whose expiry
/// the stored payload did not bind - a renewal not yet re-signed locally,
/// an unverifiable legacy row - was discarded whole: a `revoked` tenant
/// verdict never reached the cached row and the till kept selling on the
/// stale `active`. D4 permits the status write precisely so the lifecycle
/// verdict lands; only the expiry claim needs the signature.
///
/// An `expires_at` of `None` leaves the column untouched. It used to CLEAR
/// it, which turned any status response that omitted an expiry into a
/// perpetual licence - an unsigned grant, and precisely the defect ADR-81
/// closes.
///
/// Runs inside a transaction per the DB-write policy. A missing row is a
/// no-op (the caller already handled the no-license-activated path before
/// the network call).
///
/// # Arguments
/// * `conn` — global identity database connection.
/// * `tenant_id` — the tenant key in the row (always `"default"` for now).
/// * `status` — the raw status string from the server (e.g. `"active"`, `"canceled"`).
/// * `expires_at` — RFC 3339 expiry timestamp from the server, if present.
pub fn refresh_subscription_status_from_server(
    conn: &rusqlite::Connection,
    tenant_id: &str,
    status: &str,
    expires_at: Option<&str>,
) -> Result<(), CoreError> {
    // ADR-81 D4: write an expiry only when the verified payload binds it.
    // A row carrying no signed claim - or one whose payload does not verify,
    // which is the same thing for this purpose: nothing signed to bind to -
    // binds nothing, so the offered expiry is dropped and the stored one
    // stands. The status write below is NOT conditional on any of this.
    let expiry_to_write = match expires_at {
        None => None,
        Some(requested) => {
            let signed_expiry = match crate::subscription::TenantSubscription::load(
                conn, tenant_id,
            )? {
                Some(row) => match row.verified_claims() {
                    Ok(Some(claims)) => Some(claims.expires_at),
                    Ok(None) => None,
                    Err(e) => {
                        tracing::warn!(
                            tenant_id,
                            "stored licence payload does not verify; no signed expiry binds the response: {e}"
                        );
                        None
                    }
                },
                None => None,
            };
            if signed_expiry.as_deref() == Some(requested) {
                Some(requested)
            } else {
                tracing::warn!(
                    tenant_id,
                    "ignoring unsigned licence-expiry write (ADR-81 D4); status verdict still lands"
                );
                None
            }
        }
    };

    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE tenant_subscription
         SET status = ?1,
             expires_at = COALESCE(?2, expires_at),
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE tenant_id = ?3",
        rusqlite::params![status, expiry_to_write, tenant_id],
    )?;
    tx.commit()?;
    Ok(())
}

/// Store a verified CRL payload into the local database settings, check if the
/// current tenant or device is revoked, and apply the revocation locally if so.
///
/// `current_tenant_id` is the SERVER tenant, used only for CRL
/// matching — never as a `tenant_subscription` row key. Activation
/// stores that row under `"default"` whatever tenant the server
/// assigned, so the `revoked` status write below targets `"default"`
/// (plus, for a provisioned linked terminal whose row was written
/// under the server tenant instead, that row too). Writing only to
/// the server-keyed row was the reverse of the slice24d conflation:
/// the match fired and live sessions were swept, but the cached row
/// stayed `active`.
///
/// Returns `true` if the local tenant or device is revoked.
pub fn apply_crl_to_cache(
    conn: &rusqlite::Connection,
    crl: &CrlPayload,
    current_tenant_id: Option<&str>,
    current_license_key: Option<&str>,
    current_machine_id: Option<&str>,
) -> Result<bool, CoreError> {
    // Freshness monotonicity: a signed CRL stays signature-valid
    // forever, so an older CRL replayed after a newer one (stale CDN,
    // rolled-back server, captured response re-served) must not
    // overwrite the cache and un-revoke whoever the newer list named.
    // Compare `issued_at` as instants, never strings: offsets make
    // lexical order differ from chronological order. Equal instants
    // still replace (the server mints at second precision and may
    // re-issue within the same second). An incoming CRL whose
    // `issued_at` does not parse cannot prove it is newer than a
    // parseable cached one, so it is refused the same way; a cached
    // value that does not parse establishes no floor and is replaced,
    // as before. A refused replay restamps nothing — in particular not
    // `CRL_CHECKED_AT`, or each replay would push the next genuine
    // poll a TTL further out — and the verdict/enforcement below run
    // against the CACHED list, so callers still sweep live sessions.
    let cached_newer = crate::settings::Settings::get(conn, crate::settings::keys::CRL_CACHE_JSON)?
        .and_then(|cached_json| {
            let cached: CrlPayload = serde_json::from_str(&cached_json).ok()?;
            let cached_issued = chrono::DateTime::parse_from_rfc3339(&cached.issued_at).ok()?;
            let incoming_issued = chrono::DateTime::parse_from_rfc3339(&crl.issued_at).ok();
            incoming_issued
                .is_none_or(|incoming| incoming < cached_issued)
                .then_some((cached_json, cached))
        });

    let sets = if let Some((cached_json, cached)) = cached_newer {
        tracing::warn!(
            cached_issued_at = %cached.issued_at,
            incoming_issued_at = %crl.issued_at,
            "refusing CRL older than the cached one; keeping the cached revocation list"
        );
        let sets = Arc::new(ParsedCrlSets::from(&cached));
        kasirmu_license::store_parsed_crl_cache(cached_json, Arc::clone(&sets));
        sets
    } else {
        let json_str = serde_json::to_string(crl)
            .map_err(|e| CoreError::Internal(format!("failed to serialize CRL: {e}")))?;

        crate::settings::Settings::set(conn, crate::settings::keys::CRL_CACHE_JSON, &json_str)?;
        crate::settings::Settings::set(
            conn,
            crate::settings::keys::CRL_CHECKED_AT,
            &chrono::Utc::now().to_rfc3339(),
        )?;

        let sets = Arc::new(ParsedCrlSets::from(crl));
        kasirmu_license::store_parsed_crl_cache(json_str, Arc::clone(&sets));
        sets
    };

    let is_revoked = sets.is_revoked(current_license_key, current_tenant_id, current_machine_id);
    if is_revoked {
        // Row keys, not the server tenant: see the doc comment above.
        let mut row_keys = vec!["default"];
        if let Some(tid) = current_tenant_id.filter(|tid| !tid.is_empty() && *tid != "default") {
            row_keys.push(tid);
        }
        for row_key in row_keys {
            if let Err(e) = refresh_subscription_status_from_server(conn, row_key, "revoked", None)
            {
                tracing::warn!("failed to set subscription status to revoked from CRL: {e}");
            }
        }
        if let Some(mid) = current_machine_id
            && sets.revoked_devices.contains(mid)
            && let Err(e) =
                crate::settings::Settings::set(conn, crate::settings::keys::DEVICE_REVOKED, "true")
        {
            tracing::warn!("failed to set device.revoked to true from CRL: {e}");
        }
    }

    Ok(is_revoked)
}

/// Check whether a given license key, tenant, or machine is revoked according to the local cached CRL.
pub fn is_revoked_in_cached_crl(
    conn: &rusqlite::Connection,
    license_key: Option<&str>,
    tenant_id: Option<&str>,
    machine_id: Option<&str>,
) -> Result<bool, CoreError> {
    let cached_crl_opt =
        crate::settings::Settings::get(conn, crate::settings::keys::CRL_CACHE_JSON)?;
    let Some(crl_json) = cached_crl_opt else {
        return Ok(false);
    };

    let parsed = kasirmu_license::parsed_crl_cache_for(&crl_json);

    let sets = if let Some(p) = parsed {
        p
    } else {
        let crl: CrlPayload = match serde_json::from_str(&crl_json) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("failed to deserialize cached CRL, ignoring: {e}");
                return Ok(false);
            }
        };
        let sets = Arc::new(ParsedCrlSets::from(&crl));
        kasirmu_license::store_parsed_crl_cache(crl_json, Arc::clone(&sets));
        sets
    };

    Ok(sets.is_revoked(license_key, tenant_id, machine_id))
}

#[cfg(test)]
#[path = "license_cache_tests.rs"]
mod tests;
