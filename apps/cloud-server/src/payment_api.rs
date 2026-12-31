/*
last audited 13-09-26 by DSH (agents-1: fresh module, written audited)
crate: cloud-server | status: SAFE | lint: CLEAN
findings: clean — all SQL bound-params via midtrans_ledger; tenant_id only ever from JWT claims (never body, fail-closed 401); server key flows through the processor's Debug-masked field and is never logged; charge-response parsing has no unwrap
next: none | perf: N/A
*/
//! Midtrans QRIS charge endpoint (todo-payment-agents-1, Phase 1.1).
//!
//! `POST /api/payment/midtrans/qris` — JWT-authenticated (same
//! `auth_middleware` + per-tenant rate-limit stack as `sync_api`), raises a
//! QR through the EXISTING `kasirmu-payment` Midtrans driver (do not fork it: the
//! repair stamp records why), and records the issuance in
//! [`crate::midtrans_ledger`] so the settlement webhook can resolve the sale
//! even before the device syncs.
//!
//! # Acquirer
//!
//! `MIDTRANS_QRIS_ACQUIRER` (read into `CloudServerConfig`) can pin the charge
//! to one acquirer via [`QrisPaymentProcessor::with_acquirer`]. Unset — the
//! default, and the state every deployment is in today — the `qris` object is
//! omitted from the charge body entirely, so Midtrans issues a generic QRIS
//! code.
//!
//! That env var is a **process-wide deployment knob read at startup**, not the
//! per-terminal override `todo-payment.md` rules for merchants with a
//! co-branded activation: nothing reads it per tenant, per terminal or per
//! cashier, and there is no settings/UI path to it. Until that per-tenant
//! plumbing exists it should be left unset on shared deployments, because
//! setting it would pin every tenant's QR to one wallet.
//!
//! Two-phase contract kept honest end to end (PAY-6): a `200` here means the
//! QR was ISSUED, not paid. `status: "qr_issued"` says so in the body; the
//! QR validity window is Midtrans-side (300 s), settlement arrives via
//! `POST /api/webhooks/midtrans`.

use std::sync::Arc;

use axum::{
    Router,
    extract::{Extension, Path, State},
    http::StatusCode,
    middleware,
    routing::{get, post},
};
use foundation::{Currency, Money};
use kasirmu_api::auth::{ApiTokenClaims, auth_middleware, require_tenant_claim_middleware};
use kasirmu_payment::drivers::qris::QrisPaymentProcessor;
use kasirmu_payment::types::PaymentRequest;
use kasirmu_payment::{PaymentError, PaymentProcessor, PaymentProcessorRegistry};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use crate::CloudServerState;
use crate::midtrans_ledger::LedgerDb;
use crate::rate_limit::{RateLimiterState, rate_limit_middleware};

/// The only currency the Midtrans QRIS driver produces (PAY-3 pre-flight
/// in the driver rejects others; the endpoint rejects before any HTTP call).
const QRIS_CURRENCY: &[u8; 3] = b"IDR";

/// QR validity window served to the UI so the countdown has ONE source of
/// truth: the driver hardcodes the same 300 s (`QRIS_EXPIRY_SECS` in
/// `crates/kasirmu-payment/src/drivers/qris.rs` — Midtrans-side expiry we do not
/// control; agents-3 repair notes the roadmap's "15 minutes" was wrong).
const QRIS_EXPIRY_SECS: u32 = 300;

/// State for the payment API router.
#[derive(Clone)]
pub struct PaymentState {
    /// SQLite connection (single-store / dev deployments).
    pub db: Arc<Mutex<rusqlite::Connection>>,
    /// PostgreSQL pool when on Postgres.
    pub pg: Option<deadpool_postgres::Pool>,
    /// Per-tenant limiter, shared shape with `SyncState`.
    pub rate_limiter: RateLimiterState,
    /// Registry managing shared circuit breakers keyed by `(tenant_id, gateway)` (§4).
    pub registry: Arc<PaymentProcessorRegistry>,
    /// Built once at startup from the server key + sandbox flag; `None` when
    /// `MIDTRANS_SERVER_KEY` is unset — the handler then fails closed with
    /// 503. Tests inject a wiremock-backed processor here directly.
    pub processor: Option<Arc<dyn PaymentProcessor>>,
}

impl From<CloudServerState> for PaymentState {
    fn from(state: CloudServerState) -> Self {
        Self::from_state_with_rate_limiter(state, RateLimiterState::new())
    }
}

impl PaymentState {
    /// Build with an explicit limiter (mirrors the sync API's
    /// `from_with_rate_limiter` so tests can pin limiter state).
    pub fn from_state_with_rate_limiter(
        state: CloudServerState,
        rate_limiter: RateLimiterState,
    ) -> Self {
        let registry = Arc::new(PaymentProcessorRegistry::new());
        let processor = state.midtrans_server_key.as_deref().map(|key| {
            let qris = build_qris_processor(
                key,
                state.midtrans_sandbox,
                state.midtrans_qris_acquirer.as_deref(),
                None,
            );
            Arc::new(qris) as Arc<dyn PaymentProcessor>
        });
        Self {
            db: state.db.clone(),
            pg: state.pg.clone(),
            rate_limiter,
            processor,
            registry,
        }
    }
}

/// Build the QRIS charge processor from the server's Midtrans settings.
///
/// `acquirer` is the configured `MIDTRANS_QRIS_ACQUIRER` value. It is chained
/// with [`QrisPaymentProcessor::with_acquirer`] **only when `Some`**, so the
/// unset case keeps the driver's ruled generic default: no `qris` object in
/// the `POST /charge` body and a QR any QRIS-compliant wallet can scan. A
/// configured value reaches the wire verbatim — the driver does not validate
/// or rewrite it, because which acquirer a merchant may name is governed by
/// that merchant's Midtrans activation.
///
/// `api_base` selects the gateway endpoint. Production passes `None` and lets
/// the driver's `sandbox` switch decide (the real sandbox/prod hosts); tests
/// pass a wiremock URI so the actual charge body can be asserted. Mirrors
/// `QrisPaymentProcessor::new_with_endpoint`, which exists for the same
/// reason.
pub(crate) fn build_qris_processor(
    server_key: &str,
    sandbox: bool,
    acquirer: Option<&str>,
    api_base: Option<&str>,
) -> QrisPaymentProcessor {
    let processor = match api_base {
        Some(base) => QrisPaymentProcessor::new_with_endpoint(server_key, base, sandbox),
        None => QrisPaymentProcessor::new(server_key, sandbox),
    };
    match acquirer {
        Some(acquirer) => processor.with_acquirer(acquirer),
        None => processor,
    }
}

/// Build the payment router. Middleware order mirrors `sync_router` minus
/// the plan gate (payments are not a plan-gated surface in agents-1):
/// auth_middleware → require_tenant_claim_middleware → rate_limit_middleware →
/// handler. The tenant guard is shared with the sync and API surfaces so a
/// tenantless token is refused once, with the same 403/`tenant_claim_required`
/// contract, before any handler-specific 401 can answer.
pub fn payment_router(state: PaymentState) -> Router {
    let rate_limiter = state.rate_limiter.clone();
    Router::new()
        .route("/api/payment/midtrans/qris", post(qris_charge_handler))
        .route(
            "/api/payment/midtrans/{order_id}/status",
            get(qris_status_handler),
        )
        .with_state(state)
        .layer(middleware::from_fn(rate_limit_middleware))
        .layer(middleware::from_fn(require_tenant_claim_middleware))
        .layer(middleware::from_fn(auth_middleware))
        .layer(axum::Extension(rate_limiter))
}

/// Request body for `POST /api/payment/midtrans/qris`.
#[derive(Debug, Deserialize)]
pub struct ChargeRequest {
    /// Device-side sale this QR will settle. Sent as text; deliberately not
    /// validated against a cloud `sales` row — the row usually has not
    /// synced yet (that race is why the ledger exists).
    pub sale_id: String,
    /// Amount in IDR minor units. For IDR the minor unit IS the Rupiah
    /// (exp-0, the same convention the driver fixed in PAY-1).
    pub amount_minor: i64,
    /// ISO code; must be `IDR` (case-insensitive) or absent.
    #[serde(default)]
    pub currency: Option<String>,
    /// Optional caller idempotency key. The driver derives `order_id` from
    /// it, so a retry with the same key re-uses the SAME live QR instead of
    /// minting a second one (PAY-2).
    #[serde(default)]
    pub idempotency_key: Option<String>,
    /// Optional description forwarded to the driver.
    #[serde(default)]
    pub description: Option<String>,
}

/// Response body on success — note the status name: ISSUED, not paid.
#[derive(Debug, serde::Serialize)]
pub struct ChargeResponse {
    /// Midtrans order id this QR carries (also the ledger primary key).
    pub order_id: String,
    /// The QR payload string for rendering, when the gateway returned one.
    pub qr_string: Option<String>,
    /// Always `qr_issued`: settlement is asynchronous and webhook-driven.
    pub status: &'static str,
    /// Echo of the requested amount (minor units) for UI-side assertion.
    pub amount_minor: i64,
    /// Echo of the currency (`IDR`).
    pub currency: &'static str,
    /// Echo of the sale this issuance is bound to.
    pub sale_id: String,
    /// Seconds the QR stays valid gateway-side (countdown source; the driver
    /// enforces the same window with its `QRIS_EXPIRY_SECS` constant).
    pub expires_in_secs: u32,
}

async fn qris_charge_handler(
    State(state): State<PaymentState>,
    Extension(claims): Extension<ApiTokenClaims>,
    axum::Json(body): axum::Json<ChargeRequest>,
) -> Result<axum::Json<ChargeResponse>, (StatusCode, String)> {
    // Tenant strictly from the JWT — the body is never trusted for it
    // (sync_api's spoofing rule, applied to the payment surface).
    let tenant_id = claims.tenant_id.clone().ok_or((
        StatusCode::UNAUTHORIZED,
        "token is not tenant-scoped; QRIS charges require a tenant".into(),
    ))?;

    let amount_minor = body.amount_minor;
    if amount_minor <= 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            "amount_minor must be a positive integer (IDR minor units)".into(),
        ));
    }
    // A whitespace-bearing sale_id names no synced sale: the ledger
    // stores it verbatim, so settlement would resolve to the padded
    // string and never match the device sale, and a retry under the
    // correct id derives a different gateway key and mints a second
    // live QR. Refuse loudly instead of trimming into a sale the
    // caller did not name (same rule as outbound webhook tenants).
    if body.sale_id.is_empty() || body.sale_id.chars().any(char::is_whitespace) {
        return Err((
            StatusCode::BAD_REQUEST,
            "sale_id must be a non-blank identity without whitespace".into(),
        ));
    }
    if let Some(cur) = &body.currency
        && !cur.eq_ignore_ascii_case("IDR")
    {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("QRIS supports only IDR, got '{cur}'"),
        ));
    }

    let raw_processor = state.processor.as_ref().ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        "MIDTRANS_SERVER_KEY not configured; QRIS charges are disabled".into(),
    ))?;

    // §4 tenant-isolated circuit breaker: wrap with (tenant_id, "midtrans_qris") breaker
    let processor = state
        .registry
        .wrap_resilient(&tenant_id, "midtrans_qris", Arc::clone(raw_processor), None)
        .await;

    // R9(a) (owner, 2026-09-20): the GATEWAY idempotency key is never `None` here.
    //
    // `sale_id` is required and already sent as `reference`, so a retry has a stable
    // input to key on. Leaving this `None` is what made an existing retry unsafe: the
    // driver mints a fresh `order_id` per call
    // (`crates/kasirmu-payment/src/processor.rs:78-80`), so a timeout-plus-retry against
    // the same sale produced a SECOND live QR and could double-charge it. Deriving the
    // key from `sale_id` makes the retry re-use the same QR (PAY-2) with no schema, type
    // or client change, which is why the ruling lets this half proceed on its own.
    //
    // The caller's key still WINS when supplied, so this is additive for the contract
    // this endpoint already documents (`ChargeRequest::idempotency_key`, above) rather
    // than a redefinition of it.
    //
    // NOT the `payments` row's `idempotency_key`: that one is deliberately optional and
    // stays so (contract at `20261001_sale_idempotency.sql:18`). The ruling says
    // *gateway key* explicitly for exactly this reason — the two share a field name.
    //
    // The separator is `-` and NOT `:`, deliberately: the driver SANITISES the key
    // before use (`drivers/qris.rs:338-352` keeps only `[A-Za-z0-9_-]` and truncates to
    // 44 chars), so a colon or a space would be DELETED rather than preserved —
    // collapsing `tenant-A/sale-1` and `tenant-AB/sale1` onto one key. Tenant is
    // prefixed because `sale_id` is device-generated and only unique per tenant.
    // **Blank counts as ABSENT, and this is load-bearing** (design doc §8 row 4,
    // `docs/plans/_done/done-plan-payment-resilience-design.md:265`). `Some("")` is `Some`, so a plain
    // `unwrap_or_else` on the `Option` would let a blank body field through — and
    // the driver then sanitises it to an empty `order_id` and mints a FRESH one
    // (`drivers/qris.rs:347-351`), restoring exactly the double-charge hole this
    // derivation exists to close. A client that posts `"idempotency_key": ""` is
    // common enough (a form field left empty serialises to a blank string, not to
    // an absent key) that treating it as a supplied key would be a silent hole.
    let supplied_key = body
        .idempotency_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_owned);
    // BOTH arms are tenant-scoped with a length-prefixed tenant segment.
    // A supplied key used to pass through verbatim, so two tenants
    // supplying the same device-local key string derived ONE gateway
    // order_id: the second charge reused the first tenant transaction
    // and then failed the ledger replay check as a collision (live QR,
    // caller told 500, settlement attributed to the first tenant). The
    // derived arm hyphen-joined tenant and sale, so tenant "a-b" + sale
    // "c" collided with tenant "a" + sale "b-c". The length prefix makes
    // the tenant boundary unambiguous, and the distinct key/sale
    // namespaces keep a supplied key from spelling a derived one. The
    // driver hashes any key that sanitisation or its 44-char cap would
    // make lossy, so distinct raw keys stay distinct on the wire.
    let gateway_idempotency_key = match supplied_key {
        Some(key) => format!("qris-key-{}-{}-{}", tenant_id.len(), tenant_id, key),
        None => format!(
            "qris-sale-{}-{}-{}",
            tenant_id.len(),
            tenant_id,
            body.sale_id
        ),
    };

    // Same-tenant key misuse refuses BEFORE the gateway: if this key
    // already issued a charge, the ledger row under the predicted
    // `order_id` names the sale/amount it is bound to. Reusing the key
    // for a different sale or amount used to reach the gateway, reuse
    // the first charge's transaction, and then fail the ledger replay
    // check as a 500 collision — a live QR settling against the first
    // sale while the caller is told the charge failed (or, on a
    // duplicate-resolution path, the first sale's QR handed back for
    // the second sale). An exact replay (same sale and amount) falls
    // through to the gateway, which resolves the duplicate to the
    // original QR. A ledger read failure also refuses here, before any
    // charge exists that settlement could not attribute.
    let ledger = LedgerDb {
        db: state.db.clone(),
        pg: state.pg.clone(),
    };
    let predicted_order_id = predicted_order_id(&gateway_idempotency_key);
    match ledger.lookup(&predicted_order_id).await {
        Ok(Some(existing))
            if existing.tenant_id != tenant_id
                || existing.sale_id != body.sale_id
                || existing.amount_minor != amount_minor =>
        {
            return Err((
                StatusCode::CONFLICT,
                "idempotency_key is already bound to a different charge; \
                 use a fresh key for a different sale or amount"
                    .into(),
            ));
        }
        Ok(_) => {}
        Err(e) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("charge not attempted: ledger lookup failed: {e}"),
            ));
        }
    }

    let request = PaymentRequest {
        amount: Money {
            minor_units: amount_minor,
            currency: Currency(*QRIS_CURRENCY),
        },
        reference: Some(body.sale_id.clone()),
        description: body.description.clone(),
        idempotency_key: Some(gateway_idempotency_key),
    };

    // `sale` is the honest two-phase entry point: it charges and returns as
    // soon as the QR exists; it does NOT poll for settlement (PAY-6).
    let result = processor.sale(&request).await.map_err(|e| {
        // `InvalidAmount` is refused locally before any gateway call
        // (e.g. an amount over the `MAX_MINOR_UNITS` ceiling): the
        // caller's error, permanent on retry, so it answers 400 like
        // the sibling body validations above — not 502, which would
        // misclassify it as a transient upstream outage. Every other
        // processor error really is the gateway's side of the wire.
        let status = match e {
            PaymentError::InvalidAmount(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::BAD_GATEWAY,
        };
        (status, format!("midtrans charge failed: {e}"))
    })?;

    if !result.success {
        return Err((
            StatusCode::BAD_GATEWAY,
            format!(
                "midtrans refused the charge: {}",
                result.message.unwrap_or_else(|| "no message".into())
            ),
        ));
    }

    let order_id = result
        .transaction_id
        .clone()
        .ok_or((StatusCode::BAD_GATEWAY, "no order_id in charge".into()))?;
    // The driver's documented message format is `SCAN_QR|<order_id>[|<qr>]`.
    let qr_string = result
        .message
        .as_deref()
        .and_then(|m| m.split('|').nth(2))
        .map(str::to_owned);

    // Record BEFORE responding: a settlement webhook may already be in
    // flight (fast scanners pay in seconds). If this write fails the QR is
    // live but unattributable — log at ERROR with everything needed for
    // manual reconciliation, and fail the request loudly.
    if let Err(e) = ledger
        .record_issue(&order_id, &tenant_id, &body.sale_id, amount_minor, "IDR")
        .await
    {
        tracing::error!(
            order_id = %order_id,
            tenant_id = %tenant_id,
            sale_id = %body.sale_id,
            amount_minor,
            error = %e,
            "MIDTRANS LEDGER WRITE FAILED AFTER CHARGE — QR is live but settlement cannot be attributed; reconcile manually"
        );
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("charge issued but not journaled (reconcile order {order_id}): {e}"),
        ));
    }

    Ok(axum::Json(ChargeResponse {
        order_id,
        qr_string,
        status: "qr_issued",
        amount_minor,
        currency: "IDR",
        sale_id: body.sale_id,
        expires_in_secs: QRIS_EXPIRY_SECS,
    }))
}

/// Predict the Midtrans `order_id` the QRIS driver will derive from
/// `gateway_key`, so the ledger can be checked before the gateway is
/// called. This mirrors `QrisPaymentProcessor::order_id_for`
/// (`crates/kasirmu-payment/src/drivers/qris.rs`), which is private to
/// the driver: a clean key (`[A-Za-z0-9_-]`, at most 44 chars, not
/// spelling the reserved hashed form) is used verbatim after the
/// `QRIS-` prefix; anything lossy under sanitisation or the length cap
/// derives `<sanitised prefix, 27 chars>-<16 hex of SHA-256>`. The
/// shapes are pinned end to end by
/// `idempotency_key_reuse_with_different_charge_is_refused_before_gateway`,
/// so a driver derivation change that breaks this prediction fails
/// that test instead of silently reopening the misuse path. The key
/// here is never blank (both derivation arms above are non-empty), so
/// the driver's fresh-order fallback cannot trigger.
fn predicted_order_id(gateway_key: &str) -> String {
    let sanitised: String = gateway_key
        .matches(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        .collect();
    let clean = sanitised == gateway_key && gateway_key.len() <= 44;
    let spells_hashed_form = gateway_key
        .rsplit_once('-')
        .is_some_and(|(prefix, suffix)| {
            !prefix.is_empty()
                && prefix.len() <= 27
                && suffix.len() == 16
                && suffix
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        });
    if clean && !spells_hashed_form {
        return format!("QRIS-{gateway_key}");
    }
    let prefix: String = sanitised.chars().take(27).collect();
    let digest = Sha256::digest(format!("kasirmu-qris-order-id:v1:{gateway_key}").as_bytes());
    let suffix: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("QRIS-{prefix}-{suffix}")
}

/// Response body for the status poll.
#[derive(Debug, serde::Serialize)]
pub struct StatusResponse {
    /// Echo of the queried order id.
    pub order_id: String,
    /// Verbatim ledger status: `issued`, `pending`, `settlement`, `capture`,
    /// `expire`, `cancel`, `amount_mismatch`, ...
    pub status: String,
    /// True iff the ledger records `settlement`/`capture` — the poll-loop
    /// exit condition for the UI.
    pub settled: bool,
}

/// `GET /api/payment/midtrans/{order_id}/status` — the settlement poll the
/// UI runs while the webhook is racing the device's sync push (agents-3
/// 3.1a). Read-only over the ledger.
///
/// A query for another tenant's order answers the SAME 404 as an unknown
/// order: the endpoint must not leak the existence of other tenants'
/// transactions. (The ledger read is the unscoped resolver-style lookup, so
/// this comparison is deliberately on the RESULT, not in the WHERE clause —
/// one uniform miss shape is the point.)
async fn qris_status_handler(
    State(state): State<PaymentState>,
    Extension(claims): Extension<ApiTokenClaims>,
    Path(order_id): Path<String>,
) -> Result<axum::Json<StatusResponse>, (StatusCode, String)> {
    let tenant_id = claims.tenant_id.ok_or((
        StatusCode::UNAUTHORIZED,
        "token is not tenant-scoped".into(),
    ))?;
    let ledger = LedgerDb {
        db: state.db.clone(),
        pg: state.pg.clone(),
    };
    let entry = ledger
        .lookup(&order_id)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .filter(|e| e.tenant_id == tenant_id);
    let entry = entry.ok_or((StatusCode::NOT_FOUND, "no such order".into()))?;
    let settled = entry.status == "settlement" || entry.status == "capture";
    Ok(axum::Json(StatusResponse {
        order_id: entry.order_id,
        status: entry.status,
        settled,
    }))
}

#[cfg(test)]
#[path = "payment_api_tests.rs"]
mod tests;
