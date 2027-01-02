/*
last audited 25-07-26 by RSA-Agent; PAY-2 refund key + COR-31 bounded 09-09-26 (agent-2-cargo)
crate: kasirmu-payment | status: SAFE | lint: CLEAN | stamp corrected 2026-09-25 by DSH (next: field)
findings: PAY-1..PAY-8 ALL CLOSED — see the three "fixed" blocks below for the per-item evidence (PAY-1 parse_amount, PAY-2 order_id/idempotency, PAY-3 partial refund, PAY-6 two-phase contract documented, PAY-7 Default removed, PAY-8 Expired). The header previously led with the pre-fix severity list, which read as though the defects were still open; PAY-C. COR-31 HELD DELIBERATELY: no HTTP timeout until PAY-2 was closed for real — now closed, so the client is bounded (see below).
next: NOTHING OUTSTANDING on PAY-1..PAY-8 or COR-31 — see the closing note below. The previous text here still instructed a reader to "fix amount parsing (PAY-1), honor idempotency (PAY-2), partial refund (PAY-3)" and argued COR-31 was deliberately unbounded. Both were true when written and false by 2026-09-25: all three are closed above, and the client is bounded at `:241-242` (10s connect / 30s total). This is the SAME defect PAY-C records for the `findings:` field — a stamp that reads as though fixed work is open — found one field further down. A reader who skims only `next:` was being sent to redo three closed items. | perf: poll loop sleeps between attempts, early-exits on settled status
fixed 2026-07-25 (glm-5.3 review P1 pass): PAY-1 parse_amount now returns Result — decimal "14500.00" forms parse 1:1 into exp-0 IDR minor units (inverse of to_amount_string), non-zero fractions and malformed input are InvalidResponse instead of silent zeros (refund refund_amount included); PAY-2 order_id_for() reuses PaymentRequest.idempotency_key (charset-filtered, Midtrans 50-char cap) with fresh fallback when absent
fixed 2026-07-25 (glm-5.3 review P2 pass): PAY-3 refund now honors Some(amount) — partial refunds submit the amount in whole IDR minor units, non-IDR rejected pre-flight, None keeps full-refund null; PAY-6 sale/capture docs now state the honest two-phase contract (success = QR issued; capture polls ~60s per call vs 300s QR validity, re-enter on Timeout); PAY-7 Default (empty-key processor) removed — construct via new/from_env/sandbox_from_env; PAY-8 expire maps to the new PaymentError::Expired instead of InvalidCard
fixed 2026-09-09 (agent-2-cargo): PAY-2 refund now accepts a caller-supplied idempotency_key (honoured when present; transaction-prefixed fresh key fallback when absent); COR-31 HTTP client bounded (10s connect / 30s total) — safe because charges honour the caller key and refunds accept a caller-supplied key; the poll loop's own 60s budget sits above the per-request cap, so a stalled status call now fails fast.
fixed 2026-09-14: QRIS acquirer hardcode removed from charge_qris() — the driver no longer sends the legacy "airpay shopee" (ShopeePay-only) alias for every merchant. `qris.acquirer` is now omitted entirely by default (generic QRIS, any wallet), and is sent verbatim only when a processor is built with with_acquirer(); per-merchant/per-terminal default + cashier override remain the cloud-server's job (todo-payment.md Phase 3).
*/
//! QRIS payment processor — implements [`PaymentProcessor`] using the
//! Midtrans REST API for Indonesian QRIS (Quick Response Code Indonesian
//! Standard) payments.
//!
//! QRIS is the standardized QR code payment system mandated by Bank
//! Indonesia. Customers scan the displayed QR code with any compatible
//! e-wallet (GoPay, OVO, DANA, LinkAja, etc.) and confirm the payment
//! on their phone.
//!
//! # Flow
//!
//! 1. **`authorize`** — Calls the Midtrans Charge API with
//!    `payment_type: "qris"` and returns a `transaction_id`.
//! 2. **`capture`** — Polls the transaction status until `settlement`
//!    or `expire`.
//! 3. **`sale`** — Charges the QR and returns it immediately
//!    (`SCAN_QR|<order_id>|<qr_url>` in `message` on a fresh charge;
//!    a duplicate-resolved retry may omit the payload the first
//!    attempt already showed); `success: true`
//!    means the QR was **issued**, not settled. The UI displays the QR
//!    and calls `capture` to poll for settlement.
//! 4. **`refund`** — Submits a refund via the Midtrans Refund API.
//! 5. **`void`** — Cancels a pending transaction via the Cancel API.
//!
//! # Configuration
//!
//! The processor reads `MIDTRANS_SERVER_KEY` from the environment at
//! construction. The server key is found in the Midtrans dashboard
//! under Settings → Access Keys.
//!
//! The QRIS acquirer is **not** configured here and is **not** sent at all by
//! default: a charge omits `qris.acquirer`, so Midtrans issues a generic QRIS
//! code any wallet can scan. Call [`QrisPaymentProcessor::with_acquirer`] to
//! pin a charge to one acquirer for a merchant holding that co-branded
//! activation.
//!
//! # Testing
//!
//! Use `new_with_endpoint` to direct requests
//! to a local mock server (e.g. `wiremock`) during integration tests.

use async_trait::async_trait;
use std::fmt;
use std::sync::Arc;

use foundation::{Currency, Money};
use kasirmu_hal::types::DeviceInfo;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};

use crate::PaymentProcessor;
use crate::error::PaymentError;
use crate::processor::require_bounded_amount;
use crate::types::{PaymentMethod, PaymentPhase, PaymentReceipt, PaymentRequest, PaymentResult};

use super::gateway_id_segment;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const MIDTRANS_SERVER_KEY_ENV: &str = "MIDTRANS_SERVER_KEY";

/// Base URL for the Midtrans API (production).
const MIDTRANS_API_BASE: &str = "https://api.midtrans.com/v2";

/// Base URL for the Midtrans sandbox API.
const MIDTRANS_SANDBOX_BASE: &str = "https://api.sandbox.midtrans.com/v2";

/// Number of milliseconds to wait between status polls.
const POLL_INTERVAL_MS: u64 = 2000;

/// Maximum number of polling attempts before giving up.
const MAX_POLL_ATTEMPTS: u32 = 30;

/// How long a QRIS transaction is valid (in seconds).
const QRIS_EXPIRY_SECS: u64 = 300; // 5 minutes

/// A [`PaymentProcessor`] implementation backed by the Midtrans QRIS API.
///
/// # Example
///
/// ```no_run
/// # use kasirmu_payment::drivers::qris::QrisPaymentProcessor;
/// # use kasirmu_payment::PaymentProcessor;
/// # async fn example() -> Result<(), Box<dyn std::error::Error>> {
/// # let request = unimplemented!();
/// let proc = QrisPaymentProcessor::from_env()?;
/// proc.sale(&request).await?;
/// # Ok(())
/// # }
/// ```
pub struct QrisPaymentProcessor {
    /// Hardened gateway client; `None` when it could not be built, in
    /// which case calls refuse instead of falling back to a plain
    /// proxy-honouring, redirect-following client.
    client: Option<Arc<reqwest::Client>>,
    /// Whether to use the sandbox endpoint.
    sandbox: bool,
    /// Base URL for the Midtrans API (configurable for testing).
    api_base: String,
    /// Optional QRIS acquirer override sent as `qris.acquirer` on charge.
    ///
    /// `None` — the default — omits the field entirely so Midtrans issues a
    /// **generic** QRIS code any QRIS-compliant wallet can scan. Set it via
    /// [`QrisPaymentProcessor::with_acquirer`] only for a merchant that holds
    /// that acquirer's co-branded activation.
    acquirer: Option<String>,
}

impl fmt::Debug for QrisPaymentProcessor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QrisPaymentProcessor")
            .field("client", &self.client)
            .field("server_key", &"***")
            .field("sandbox", &self.sandbox)
            .field("api_base", &self.api_base)
            .field("acquirer", &self.acquirer)
            .finish()
    }
}

impl Clone for QrisPaymentProcessor {
    fn clone(&self) -> Self {
        Self {
            client: self.client.clone(),
            sandbox: self.sandbox,
            api_base: self.api_base.clone(),
            acquirer: self.acquirer.clone(),
        }
    }
}

/// QRIS charge response from Midtrans.
#[derive(serde::Deserialize, Clone)]
#[allow(dead_code)]
struct QrisChargeResponse {
    #[serde(default)]
    transaction_id: String,
    #[serde(default)]
    order_id: String,
    #[serde(default)]
    gross_amount: String,
    #[serde(default)]
    transaction_status: String,
    #[serde(default)]
    status_code: String,
    #[serde(default)]
    status_message: String,
    #[serde(default)]
    payment_type: String,
    /// The QR code content (URL or raw string to render). The live Midtrans
    /// QRIS `/v2/charge` response carries it as **`qr_string`** — without the
    /// alias below the field silently deserialized to `None` against the real
    /// gateway (only the fixture-driven tests, which used this field's own
    /// name, passed). Found while wiring the cloud charge endpoint
    /// (`todo-payment-agents-1.md`, 09-13).
    #[serde(default, alias = "qr_string")]
    qr_code_url: Option<String>,
    /// Actions the POS can take (e.g., "deeplink_redirect").
    #[serde(default)]
    actions: Option<Vec<QrisAction>>,
}

/// Manual: `qr_code_url` holds the QR payload itself (the payable
/// instrument content) -- presence only, never the payload, in Debug.
/// Nested actions redact their own URLs.
impl std::fmt::Debug for QrisChargeResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrisChargeResponse")
            .field("transaction_id", &self.transaction_id)
            .field("order_id", &self.order_id)
            .field("gross_amount", &self.gross_amount)
            .field("transaction_status", &self.transaction_status)
            .field("status_code", &self.status_code)
            .field("status_message", &self.status_message)
            .field("payment_type", &self.payment_type)
            .field(
                "qr_code_url",
                &self.qr_code_url.as_ref().map(|_| "<redacted>"),
            )
            .field("actions", &self.actions)
            .finish()
    }
}

#[derive(serde::Deserialize, Clone)]
#[allow(dead_code)]
struct QrisAction {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
}

/// Manual: a gateway action URL (deeplink redirect) may carry a
/// tokenised query -- it must not reach a log line through a stray
/// `{:?}`. The action name stays for diagnostics.
impl std::fmt::Debug for QrisAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QrisAction")
            .field("name", &self.name)
            .field("url", &"<redacted>")
            .finish()
    }
}

/// Transaction status response from Midtrans.
#[derive(serde::Deserialize, Debug, Clone)]
#[allow(dead_code)]
struct TransactionStatusResponse {
    #[serde(default)]
    transaction_id: String,
    #[serde(default)]
    order_id: String,
    #[serde(default)]
    gross_amount: String,
    #[serde(default)]
    transaction_status: String,
    #[serde(default)]
    status_code: String,
    #[serde(default)]
    status_message: String,
    #[serde(default)]
    currency: String,
    #[serde(default)]
    payment_type: String,
}

/// Midtrans API error response.
#[derive(serde::Deserialize, Debug)]
struct MidtransErrorResponse {
    #[serde(default)]
    status_code: String,
    #[serde(default)]
    status_message: String,
}

impl QrisPaymentProcessor {
    /// Create a new QRIS payment processor with the given server key.
    ///
    /// When `sandbox` is true, requests go to the Midtrans sandbox
    /// environment (`api.sandbox.midtrans.com`).
    pub fn new(server_key: &str, sandbox: bool) -> Self {
        let api_base = if sandbox {
            MIDTRANS_SANDBOX_BASE
        } else {
            MIDTRANS_API_BASE
        };
        Self::new_with_endpoint(server_key, api_base, sandbox)
    }

    /// Create a new QRIS payment processor with a custom API endpoint.
    ///
    /// This constructor is useful for integration tests where requests
    /// should be directed to a mock server (e.g. `wiremock`).
    pub fn new_with_endpoint(server_key: &str, api_base: &str, sandbox: bool) -> Self {
        let mut headers = HeaderMap::new();
        let encoded = base64_standard(&format!("{server_key}:"));
        let mut auth_value =
            HeaderValue::from_str(&format!("Basic {encoded}")).unwrap_or_else(|e| {
                tracing::error!(
                    error = %e,
                    "invalid Midtrans auth header — using placeholder"
                );
                HeaderValue::from_static("Basic placeholder")
            });
        auth_value.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth_value);
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        // COR-31 bounded (10s connect / 30s total; the poll loop's
        // own 60s budget sits above this per-request cap, so a stalled
        // single status call fails fast instead of hanging, and
        // timeout is safe now that charges honor the caller key,
        // PAY-2, and refunds accept a caller-supplied key), no proxy,
        // no redirects, fail-closed — see
        // `super::hardened_payment_client`.
        let client = super::hardened_payment_client(headers, "Midtrans").map(Arc::new);

        Self {
            client,
            sandbox,
            api_base: api_base.to_owned(),
            // No acquirer by default: the charge omits `qris.acquirer` so the
            // QR Midtrans returns is generic (see `with_acquirer`).
            acquirer: None,
        }
    }

    /// Pin the charge to a specific QRIS acquirer (e.g. `"gopay"`,
    /// `"shopeepay"`, `"dana"`, `"linkaja"`).
    ///
    /// Builder-style; the value is forwarded to Midtrans verbatim as
    /// `qris.acquirer` in the `POST /charge` body — the driver does not
    /// validate or rewrite it, because which acquirer a merchant may name is
    /// governed by that merchant's Midtrans activation, not by this client.
    /// A blank value is treated as unset, restoring the generic default.
    ///
    /// Leaving this unset (the default for every constructor) omits the
    /// `qris` object entirely, which is what makes the issued QR scanable by
    /// any QRIS-compliant wallet instead of one branded e-wallet.
    #[must_use]
    pub fn with_acquirer(mut self, acquirer: impl Into<String>) -> Self {
        let value = acquirer.into();
        self.acquirer = if value.trim().is_empty() {
            None
        } else {
            Some(value)
        };
        self
    }

    /// The configured QRIS acquirer, or `None` when the driver sends a
    /// generic (no-acquirer) charge.
    #[must_use]
    pub fn acquirer(&self) -> Option<&str> {
        self.acquirer.as_deref()
    }

    /// Create a new QRIS processor from the `MIDTRANS_SERVER_KEY`
    /// environment variable.
    pub fn from_env() -> Result<Self, PaymentError> {
        Ok(Self::new(&Self::server_key_from_env()?, false))
    }

    /// Create a new QRIS processor in sandbox mode from the
    /// `MIDTRANS_SERVER_KEY` environment variable.
    pub fn from_env_sandbox() -> Result<Self, PaymentError> {
        Ok(Self::new(&Self::server_key_from_env()?, true))
    }

    /// Read `MIDTRANS_SERVER_KEY` from the environment.
    fn server_key_from_env() -> Result<String, PaymentError> {
        crate::processor::require_env_key(
            MIDTRANS_SERVER_KEY_ENV,
            std::env::var(MIDTRANS_SERVER_KEY_ENV).ok(),
        )
    }

    /// The base URL for API calls.
    fn base_url(&self) -> &str {
        &self.api_base
    }

    /// Generate a unique order ID for a QRIS transaction.
    ///
    /// The suffix is drawn from the random tail of a UUIDv7 (not its
    /// timestamp head) so two keyless charges in the same millisecond can
    /// never mint the same order_id and silently attach to one QR code.
    fn generate_order_id() -> String {
        let uuid_hex = uuid::Uuid::now_v7().simple().to_string();
        format!(
            "QRIS-{}-{}",
            chrono::Utc::now().timestamp(),
            uuid_hex
                .get(uuid_hex.len() - 12..)
                .unwrap_or("000000000000")
        )
    }

    /// Derive the Midtrans `order_id` for a charge request.
    ///
    /// PAY-2: reuse [`PaymentRequest::idempotency_key`] when the caller
    /// supplies one, so a retried charge resolves to the same Midtrans
    /// transaction instead of minting a duplicate QR code. Falls back to a
    /// freshly generated order ID (the documented [`PaymentRequest`]
    /// contract) when no usable key is present.
    fn order_id_for(request: &PaymentRequest) -> String {
        let raw = request.idempotency_key.as_deref().unwrap_or_default();
        let sanitised: String = raw
            .matches(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            .collect();
        // Only an absent/blank key mints fresh. A non-blank key that
        // sanitises to nothing ("!!!") is still a caller dedup promise
        // -- the resilience layer retries it as Keyed -- so it falls
        // through to the hashed derivation below instead of minting a
        // second charge on every retry.
        if raw.trim().is_empty() {
            return Self::generate_order_id();
        }
        // "QRIS-" + 44 = 49 <= Midtrans's 50-char cap. A clean key that
        // fits keeps the historical verbatim form, so fixtures and
        // in-flight retries keep deriving the same order_id.
        let clean = sanitised == raw && raw.len() <= 44;
        if clean && !Self::is_hashed_order_id_body(raw) {
            return format!("QRIS-{raw}");
        }
        // Sanitisation/truncation is lossy: distinct keys differing only
        // in stripped characters (bridge split keys carry ':') or past
        // char 44 would collide onto one Midtrans transaction. Append a
        // deterministic hash of the FULL raw key so distinct keys derive
        // distinct ids while the same key always derives the same id
        // (retry + duplicate resolution). The hashed form
        // `<prefix<=27>-<16 hex>` is a reserved namespace: clean keys
        // spelling that shape are routed here too, so a verbatim key can
        // never collide with a hashed one.
        // An empty sanitised prefix (junk-only key) still needs a
        // non-empty body prefix so the result spells the reserved
        // hashed shape a clean literal key is routed out of.
        let prefix: String = match sanitised.chars().take(27).collect::<String>() {
            empty if empty.is_empty() => "key".to_string(),
            prefix => prefix,
        };
        let digest = Self::sha256_hex(format!("kasirmu-qris-order-id:v1:{raw}").as_bytes());
        format!("QRIS-{prefix}-{}", &digest[..16])
    }

    /// Whether a key body spells the reserved hashed form
    /// `<1..=27 chars>-<16 lowercase hex>`.
    fn is_hashed_order_id_body(body: &str) -> bool {
        let Some((prefix, suffix)) = body.rsplit_once('-') else {
            return false;
        };
        !prefix.is_empty()
            && prefix.len() <= 27
            && suffix.len() == 16
            && suffix
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    }

    /// SHA-256 hex digest. Implemented locally: the crate has no hash
    /// dependency and adding one would churn the shared Cargo.lock;
    /// only the first 16 hex chars (64 bits) are used, as a
    /// disambiguator for lossy order-id derivation, not as a MAC.
    fn sha256_hex(data: &[u8]) -> String {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let bit_len = (data.len() as u64).wrapping_mul(8);
        let mut msg = data.to_vec();
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.as_chunks::<64>().0 {
            let mut w = [0u32; 64];
            for i in 0..16 {
                w[i] = u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
                (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ (!e & g);
                let t1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            for (slot, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
                *slot = slot.wrapping_add(v);
            }
        }
        h.iter().map(|v| format!("{v:08x}")).collect()
    }

    /// Convert a `Money` value to Midtrans' amount format (IDR, no decimals).
    fn to_amount_string(amount: &Money) -> String {
        amount.minor_units.to_string()
    }

    /// Parse a Midtrans `gross_amount` string into minor units.
    ///
    /// Midtrans sends amounts as decimal strings padded to two fractional
    /// digits (e.g. `"14500.00"`). IDR has a 0 ISO-4217 exponent (the minor
    /// unit IS the Rupiah — see `foundation::money`), and
    /// [`Self::to_amount_string`] sends minor units raw, so the major part
    /// maps 1:1 to minor units. PAY-1: the previous
    /// `s.parse().unwrap_or(0)` silently zeroed every decimal-form amount,
    /// corrupting authorize/capture/refund/receipt accounting — malformed
    /// input and non-zero fractions (not representable in IDR) are now hard
    /// [`PaymentError::InvalidResponse`]s instead of silent zeros.
    fn parse_amount(s: &str) -> Result<i64, PaymentError> {
        let bad = || PaymentError::InvalidResponse(format!("unparseable gross_amount: {s:?}"));
        let (major_str, frac_str) = match s.trim().split_once('.') {
            Some((m, f)) => (m, f),
            None => (s.trim(), ""),
        };
        // A non-zero fraction is sub-Rupiah and unrepresentable in an
        // exp-0 currency — dropping it would understate the amount.
        let frac_ok = match frac_str.parse::<i64>() {
            Ok(f) => f == 0,
            Err(_) => frac_str.is_empty(),
        };
        if frac_str.len() > 2 || !frac_ok {
            return Err(PaymentError::InvalidResponse(format!(
                "sub-minor gross_amount not representable in IDR: {s:?}"
            )));
        }
        major_str.parse::<i64>().map_err(|_| bad())
    }

    /// Refuse a gateway amount outside `1..=MAX_MINOR_UNITS` at a
    /// booking site with no expected amount to cross-check (capture,
    /// receipt, full refund): the echoed figure is the booked one,
    /// so a settlement body echoing an over-ceiling or negative
    /// `gross_amount` must not book as Confirmed money.
    fn require_gateway_amount(minor_units: i64, what: &str) -> Result<i64, PaymentError> {
        if minor_units <= 0 || minor_units > foundation::money::MAX_MINOR_UNITS {
            return Err(PaymentError::InvalidResponse(format!(
                "{what} amount {minor_units} is outside 1..={} minor units",
                foundation::money::MAX_MINOR_UNITS
            )));
        }
        Ok(minor_units)
    }

    /// The hardened client, or a refusal when it could not be built.
    fn http(&self) -> Result<&reqwest::Client, PaymentError> {
        self.client
            .as_deref()
            .ok_or_else(|| PaymentError::Network("Midtrans HTTP client unavailable".into()))
    }

    /// Perform a JSON POST to the Midtrans API and return (status, body).
    async fn post_json(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<(u16, String), PaymentError> {
        let url = format!("{}{}", self.base_url(), path);
        let resp = self
            .http()?
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let body_text = resp
            .text()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;
        Ok((status, body_text))
    }

    /// Perform a JSON GET to the Midtrans API and return (status, body).
    async fn get_json(&self, path: &str) -> Result<(u16, String), PaymentError> {
        let url = format!("{}{}", self.base_url(), path);
        let resp = self
            .http()?
            .get(&url)
            .send()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let body_text = resp
            .text()
            .await
            .map_err(|e| PaymentError::Network(e.to_string()))?;
        Ok((status, body_text))
    }

    /// Classify a Midtrans status code into a specific PaymentError variant.
    fn classify_midtrans_status(status_code: &str, status_message: &str) -> PaymentError {
        match status_code {
            "402" => PaymentError::InvalidCard(format!(
                "midtrans card error: {status_message} (code: {status_code})"
            )),
            "406" => PaymentError::Duplicate(format!(
                "midtrans duplicate: {status_message} (code: {status_code})"
            )),
            _ => {
                let msg = if status_message.is_empty() {
                    format!("midtrans_error: HTTP {status_code}")
                } else {
                    format!("midtrans_error: {status_message} (code: {status_code})")
                };
                PaymentError::Network(msg)
            }
        }
    }

    /// The body's own verdict, when it says the status query failed.
    ///
    /// `status_code` is authoritative inside the body (`"200"`/`"201"` are the
    /// success codes); anything else is passed through the same classifier the HTTP
    /// error path uses, so one place decides what a Midtrans code means.
    fn body_status_error(tx: &TransactionStatusResponse) -> Option<PaymentError> {
        let code = tx.status_code.trim();
        if code.is_empty() || code == "200" || code == "201" {
            None
        } else {
            Some(Self::classify_midtrans_status(code, &tx.status_message))
        }
    }

    /// Refuse a body that names a tender other than QRIS.
    ///
    /// `payment_type` was parsed on the status body but never checked,
    /// so a settled `credit_card` transaction on the same merchant
    /// account -- order-id reuse across channels, or a card
    /// transaction id handed to this driver -- booked as a Confirmed
    /// QRIS capture/receipt/refund, with the card's fees and
    /// chargeback exposure recorded as QRIS. An absent payment_type
    /// stays acceptable (older bodies omit it, as with currency); a
    /// stated non-QRIS one is not this charge. Every door that books
    /// money from a gateway body runs this: charge verify, the
    /// status fetch behind receipt/refund/duplicate-resolve, and the
    /// capture poll.
    fn require_qris_payment_type(payment_type: &str, order_id: &str) -> Result<(), PaymentError> {
        if payment_type.is_empty() || payment_type == "qris" {
            Ok(())
        } else {
            Err(PaymentError::InvalidResponse(format!(
                "payment_type {payment_type:?} is not qris for {order_id}"
            )))
        }
    }

    /// Parse a Midtrans API error from the response body.
    fn parse_error(status: u16, body: &str) -> PaymentError {
        if let Ok(err) = serde_json::from_str::<MidtransErrorResponse>(body) {
            Self::classify_midtrans_status(&err.status_code, &err.status_message)
        } else {
            PaymentError::Network(format!("HTTP {status}: {body}"))
        }
    }

    /// Charge a QRIS payment and return the charge response.
    async fn charge_qris(
        &self,
        request: &PaymentRequest,
        order_id: &str,
    ) -> Result<QrisChargeResponse, PaymentError> {
        // PAY-CUR: the charge body carries bare minor units and the response is
        // relabelled IDR, so a non-IDR `Money` would be charged at its minor-unit
        // value in rupiah (USD 50.00 -> a 5,000-rupiah QR, ~160x undercharge) and
        // reported back as IDR. `refund` already refuses this; the charge path did
        // not (asymmetric guard). Refuse before any request is built.
        require_bounded_amount(&request.amount, "charge")?;
        if request.amount.currency != Currency(*b"IDR") {
            return Err(PaymentError::Unsupported(format!(
                "QRIS charges support IDR only, got {}",
                request.amount.currency
            )));
        }

        let amount_str = Self::to_amount_string(&request.amount);
        let mut body = serde_json::json!({
            "payment_type": "qris",
            "transaction_details": {
                "order_id": order_id,
                "gross_amount": amount_str
            },
            "custom_expiry": {
                "expiry_duration": QRIS_EXPIRY_SECS,
                "unit": "second"
            }
        });

        // `qris.acquirer` is a wire field that locks the issued QR to one
        // branded e-wallet, and a merchant may only name an acquirer Midtrans
        // has activated for that account. This driver used to hardcode the
        // legacy `"airpay shopee"` alias here, which pinned EVERY merchant's
        // QRIS code to ShopeePay. The field is now sent only when explicitly
        // configured via [`Self::with_acquirer`]; otherwise the whole `qris`
        // object is omitted and Midtrans returns a generic QRIS code that any
        // QRIS-compliant wallet can scan.
        if let Some(acquirer) = self.acquirer.as_deref() {
            body["qris"] = serde_json::json!({ "acquirer": acquirer });
        }

        let (status, text) = self.post_json("/charge", body).await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &text));
        }

        let charge: QrisChargeResponse = serde_json::from_str(&text).map_err(|e| {
            PaymentError::InvalidResponse(format!(
                "failed to parse QRIS charge response: {e} — body: {text}"
            ))
        })?;
        Self::verify_charge_response(request, order_id, &charge)?;
        Ok(charge)
    }

    /// Cross-check a fresh charge response against the request that
    /// produced it before any QR is issued as success.
    ///
    /// The response used to be trusted on `status_code` alone: a body
    /// naming a different order or amount, or a denied transaction,
    /// still issued a QR the caller booked against this sale. Midtrans
    /// echoes the order id and gross amount it created, and a fresh
    /// QRIS charge is `pending` until scanned — anything else is not
    /// this sale's live QR. A duplicate (406) never reaches here: it
    /// arrives as an HTTP error and resolves via the status query.
    fn verify_charge_response(
        request: &PaymentRequest,
        order_id: &str,
        charge: &QrisChargeResponse,
    ) -> Result<(), PaymentError> {
        let code = charge.status_code.trim();
        if code != "200" && code != "201" {
            return Err(Self::classify_midtrans_status(code, &charge.status_message));
        }
        if charge.order_id != order_id {
            return Err(PaymentError::InvalidResponse(format!(
                "charge response is for order {:?}, not {order_id}",
                charge.order_id
            )));
        }
        Self::require_qris_payment_type(&charge.payment_type, order_id)?;
        let amount_minor = Self::parse_amount(&charge.gross_amount)?;
        if amount_minor != request.amount.minor_units {
            return Err(PaymentError::InvalidResponse(format!(
                "charge amount {amount_minor} differs from requested {} for {order_id}",
                request.amount.minor_units
            )));
        }
        match charge.transaction_status.as_str() {
            // `Issued` promises a scannable QR: the payload rides in
            // the result message and no later door can fetch it (the
            // status body carries no QR field), so a fresh pending
            // charge without one -- absent, blank, or only a deeplink
            // action the caller never receives -- is not this sale's
            // payable QR. Refusing is terminal (InvalidResponse), so
            // no automatic retry/fallback mints a second live charge
            // against it. The duplicate-resolve arm stays the
            // deliberate exception: the first attempt showed the QR.
            "pending"
                if charge
                    .qr_code_url
                    .as_deref()
                    .is_some_and(|qr| !qr.trim().is_empty()) =>
            {
                Ok(())
            }
            "pending" => Err(PaymentError::InvalidResponse(format!(
                "charge for {order_id} is pending but carries no QR payload to scan"
            ))),
            "deny" | "cancel" | "failure" => Err(PaymentError::Declined(
                if charge.status_message.is_empty() {
                    format!("QRIS payment {}", charge.transaction_status)
                } else {
                    charge.status_message.clone()
                },
            )),
            "expire" => Err(PaymentError::Expired(format!(
                "QRIS transaction {order_id} expired"
            ))),
            other => Err(PaymentError::InvalidResponse(format!(
                "charge for {order_id} is in unexpected state {other:?}, not pending"
            ))),
        }
    }

    /// One status query, with the body's own verdict honoured.
    async fn fetch_status(
        &self,
        order_id: &str,
    ) -> Result<TransactionStatusResponse, PaymentError> {
        let (status, text) = self
            .get_json(&format!("/{}/status", gateway_id_segment(order_id)?))
            .await?;
        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &text));
        }
        let tx: TransactionStatusResponse = serde_json::from_str(&text).map_err(|e| {
            PaymentError::InvalidResponse(format!(
                "failed to parse transaction status: {e} — body: {text}"
            ))
        })?;
        if let Some(err) = Self::body_status_error(&tx) {
            return Err(err);
        }
        Self::require_qris_payment_type(&tx.payment_type, order_id)?;
        Ok(tx)
    }

    /// Resolve a charge Midtrans refused as a duplicate order id.
    ///
    /// `sale_is_keyed` invites `ResilientProcessor` to retry a sale, and
    /// a keyed `authorize` retry is likewise safe to repeat; either
    /// retry of a charge that landed (reply lost) is exactly this 406
    /// duplicate. Reporting it as a terminal failure records nothing
    /// while a live — possibly already paid — QR exists at the gateway
    /// and its settlement webhook would arrive unattributable.
    ///
    /// One status query (not `capture`'s 60 s poll: both contracts
    /// return as soon as the QR exists, and `pending` — the customer
    /// has not scanned yet — is the normal landed state, not a reason
    /// to poll until the duplicate stands). Pending resolves `Issued`
    /// in the caller's own message shape (`sale_shape`: the sale arm's
    /// `SCAN_QR|<order_id>`, otherwise authorize's bare status), minus
    /// the QR string the duplicate response does not carry; settled
    /// resolves `Confirmed` under the handle each arm already returns
    /// (order id for sale, transaction id for authorize — a settled
    /// authorize body naming no transaction id keeps the duplicate,
    /// as capture refuses that shape). A landed terminal state reports
    /// its own Declined/Expired. Anything that does not prove this
    /// landed transaction IS this charge — different order id, amount
    /// or currency, an unrecognised status, a failed status query —
    /// keeps the original duplicate as the honest answer.
    async fn resolve_duplicate_charge(
        &self,
        request: &PaymentRequest,
        order_id: &str,
        duplicate: PaymentError,
        sale_shape: bool,
    ) -> Result<PaymentResult, PaymentError> {
        let tx = match self.fetch_status(order_id).await {
            Ok(tx) => tx,
            Err(_) => return Err(duplicate),
        };
        // Linkage must be proven by an echoed id, as in capture: an
        // empty order_id used to bypass this check, so a settled body
        // naming neither the requested order nor its transaction id
        // resolved Confirmed on amount alone.
        if (tx.order_id != order_id && tx.transaction_id != order_id)
            || (!tx.currency.is_empty() && tx.currency != "IDR")
        {
            return Err(duplicate);
        }
        let amount_minor = match Self::parse_amount(&tx.gross_amount) {
            Ok(a) if a == request.amount.minor_units => a,
            _ => return Err(duplicate),
        };
        let amount = Money {
            minor_units: amount_minor,
            currency: Currency(*b"IDR"),
        };
        match tx.transaction_status.as_str() {
            "pending" => Ok(PaymentResult {
                success: true,
                phase: PaymentPhase::Issued,
                transaction_id: Some(order_id.to_string()),
                auth_code: None,
                amount_charged: amount,
                message: Some(if sale_shape {
                    format!("SCAN_QR|{order_id}")
                } else {
                    tx.transaction_status.clone()
                }),
            }),
            "settlement" | "capture" => {
                if !sale_shape && tx.transaction_id.trim().is_empty() {
                    return Err(duplicate);
                }
                Ok(PaymentResult {
                    success: true,
                    phase: PaymentPhase::Confirmed,
                    transaction_id: Some(if sale_shape {
                        order_id.to_string()
                    } else {
                        tx.transaction_id.clone()
                    }),
                    auth_code: None,
                    amount_charged: amount,
                    message: Some(tx.transaction_status.clone()),
                })
            }
            "deny" | "cancel" | "failure" => {
                Err(PaymentError::Declined(if tx.status_message.is_empty() {
                    format!("QRIS payment {}", tx.transaction_status)
                } else {
                    tx.status_message.clone()
                }))
            }
            "expire" => Err(PaymentError::Expired(if tx.status_message.is_empty() {
                format!("QRIS transaction {order_id} expired")
            } else {
                tx.status_message.clone()
            })),
            _ => Err(duplicate),
        }
    }

    /// Poll the transaction status until settlement or failure.
    async fn poll_status(&self, order_id: &str) -> Result<TransactionStatusResponse, PaymentError> {
        for attempt in 1..=MAX_POLL_ATTEMPTS {
            let (status, text) = self
                .get_json(&format!("/{}/status", gateway_id_segment(order_id)?))
                .await?;

            if !(200..300).contains(&status) {
                return Err(Self::parse_error(status, &text));
            }

            if let Ok(tx) = serde_json::from_str::<TransactionStatusResponse>(&text) {
                // PAY-QRIS-BODYCODE: Midtrans answers a status query with HTTP 200
                // and carries its own verdict in the body's `status_code`. Every
                // field is `#[serde(default)]`, so any JSON object parsed, and an
                // error body (`status_code: "404"`, empty `transaction_status`)
                // landed in the "still pending" arm — polled 30 times, then
                // `Timeout`, with no reconciliation handle.
                if let Some(err) = Self::body_status_error(&tx) {
                    return Err(err);
                }
                // A non-QRIS body will never become this QR's
                // settlement by polling longer; refuse now instead
                // of booking its settlement as QRIS capture.
                Self::require_qris_payment_type(&tx.payment_type, order_id)?;
                match tx.transaction_status.as_str() {
                    "settlement" | "capture" => return Ok(tx),
                    // `failure` is terminal too (every twin surface --
                    // charge verify, duplicate resolve, refund, receipt --
                    // already treats it as Declined): without it here a
                    // failed transaction polled the full budget and
                    // surfaced as Transient Timeout, inviting a keyed
                    // fallback/retry against a second gateway for a
                    // payment that definitively did not move.
                    "deny" | "cancel" | "failure" => {
                        let msg = tx.status_message.clone();
                        return Err(PaymentError::Declined(if msg.is_empty() {
                            format!("QRIS payment {}", tx.transaction_status)
                        } else {
                            msg
                        }));
                    }
                    // A refunded / partially refunded transaction will
                    // never settle by polling longer: the money already
                    // went back, in full or in part, so capture can
                    // neither confirm the gross (booking it overstates
                    // what the merchant kept) nor wait it out. Treating
                    // both as still-pending burned the full poll budget
                    // and surfaced a Transient Timeout, inviting a keyed
                    // retry/fallback to issue a second charge for a
                    // payment the gateway already reversed. Terminal
                    // InvalidResponse on the first poll: no booking, no
                    // retry, reconciliation owns the reversal. (The
                    // refund door is the twin that still accepts
                    // `partial_refund` -- a further partial refund
                    // against the remainder is legitimate there.)
                    "refund" | "partial_refund" => {
                        return Err(PaymentError::InvalidResponse(format!(
                            "QRIS transaction {order_id} is {}; capture refused",
                            tx.transaction_status
                        )));
                    }
                    "expire" => {
                        // PAY-8: expiry is not a card problem — the customer
                        // never completed payment before the QR validity
                        // window closed. Surface it as `Expired` so the UI
                        // can offer "regenerate QR" instead of "check card".
                        return Err(PaymentError::Expired(if tx.status_message.is_empty() {
                            format!("QRIS transaction {} expired", tx.order_id)
                        } else {
                            tx.status_message.clone()
                        }));
                    }
                    _ => {
                        // Still pending — keep polling.
                        if attempt >= MAX_POLL_ATTEMPTS {
                            return Err(PaymentError::Timeout(attempt * POLL_INTERVAL_MS as u32));
                        }
                    }
                }
            }

            // Check first, sleep between polls: an already-settled
            // transaction returns on the first attempt instead of
            // waiting a full POLL_INTERVAL_MS (2 s) for nothing.
            tokio::time::sleep(std::time::Duration::from_millis(POLL_INTERVAL_MS)).await;
        }

        Err(PaymentError::Timeout(
            MAX_POLL_ATTEMPTS * POLL_INTERVAL_MS as u32,
        ))
    }
}

#[async_trait]
impl PaymentProcessor for QrisPaymentProcessor {
    /// Generate a QRIS charge and return the transaction details.
    ///
    /// The returned [`PaymentResult`] contains the `transaction_id` and
    /// a message with the QR code URL/content that the POS should display.
    async fn authorize(&self, request: &PaymentRequest) -> Result<PaymentResult, PaymentError> {
        let order_id = Self::order_id_for(request);
        let charge = match self.charge_qris(request, &order_id).await {
            Ok(charge) => charge,
            Err(duplicate @ PaymentError::Duplicate(_)) => {
                // The same order id already landed at the gateway — a
                // retried charge after a timeout. Resolve the landed
                // transaction in one status query, as the sale arm
                // does: resolving through capture()'s settlement poll
                // made the normal landed state (`pending`, customer
                // not yet scanned) poll the full budget and then
                // surface as a terminal Duplicate while a live QR
                // existed, and masked a landed deny/expire the same
                // way. Amount/currency/linkage are cross-checked in
                // the resolver; unproven, the duplicate stands.
                return self
                    .resolve_duplicate_charge(request, &order_id, duplicate, false)
                    .await;
            }
            Err(other) => return Err(other),
        };

        let amount = Money {
            minor_units: Self::parse_amount(&charge.gross_amount)?,
            currency: Currency(*b"IDR"),
        };

        let msg = if let Some(ref qr_url) = charge.qr_code_url {
            format!("{}|{}", charge.transaction_status, qr_url)
        } else {
            charge.transaction_status.clone()
        };

        Ok(PaymentResult {
            success: charge.status_code == "201" || charge.status_code == "200",
            phase: PaymentPhase::Issued,
            transaction_id: Some(charge.order_id),
            auth_code: None,
            amount_charged: amount,
            message: Some(msg),
        })
    }

    /// Poll for settlement of a QRIS transaction.
    ///
    /// Polls at most [`MAX_POLL_ATTEMPTS`] × [`POLL_INTERVAL_MS`] (≈60 s)
    /// per call — a per-call budget, deliberately shorter than the QR's
    /// full [`QRIS_EXPIRY_SECS`] (300 s) validity so one IPC call never
    /// blocks for the whole window. On [`PaymentError::Timeout`] the QR
    /// is still alive: callers should re-enter `capture` with the same
    /// order id until it settles or [`PaymentError::Expired`] arrives.
    async fn capture(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        let tx = self.poll_status(transaction_id).await?;
        // A settled body naming no transaction cannot be refunded,
        // voided, or reconciled — the refund cross-check already
        // refuses this shape; capture reported it as Confirmed
        // success carrying transaction_id Some(""). Linkage is
        // proven when either echoed id is the requested one.
        if tx.transaction_id.trim().is_empty() {
            return Err(PaymentError::InvalidResponse(
                "status response carries no transaction id".into(),
            ));
        }
        if tx.order_id != transaction_id && tx.transaction_id != transaction_id {
            return Err(PaymentError::InvalidResponse(format!(
                "status response is for order {:?}, not {transaction_id}",
                tx.order_id
            )));
        }
        // Currency twin of refund/receipt/duplicate-sale: capture
        // hardcoded IDR onto the settled gross_amount, so a body
        // settling in another currency booked its bare minor units
        // as rupiah. An absent currency stays acceptable (older
        // bodies omit it); a stated non-IDR one is not this charge.
        if !tx.currency.is_empty() && tx.currency != "IDR" {
            return Err(PaymentError::InvalidResponse(format!(
                "capture currency {} is not IDR for {transaction_id}",
                tx.currency
            )));
        }

        let amount = Money {
            minor_units: Self::require_gateway_amount(
                Self::parse_amount(&tx.gross_amount)?,
                "gateway",
            )?,
            currency: Currency(*b"IDR"),
        };

        Ok(PaymentResult {
            success: tx.transaction_status == "settlement" || tx.transaction_status == "capture",
            phase: PaymentPhase::Confirmed,
            transaction_id: Some(tx.transaction_id),
            auth_code: None,
            amount_charged: amount,
            message: Some(tx.transaction_status),
        })
    }

    /// Execute a complete QRIS sale: charge + poll for settlement.
    ///
    /// # Two-phase contract (PAY-6)
    ///
    /// `sale` only **issues** the QR — `success: true` means Midtrans
    /// accepted the charge and a QR exists, NOT that money moved. The
    /// QR string is returned in `message` as
    /// `SCAN_QR|<order_id>[|<qr_url>]` for the UI to render; the UI then
    /// calls [`PaymentProcessor::capture`] with the returned
    /// `transaction_id` to poll for settlement (see `capture` for the
    /// per-call poll budget vs. the 300 s QR validity window).
    /// The whole sale is one `charge` call under the order id (`order_id_for`),
    /// so the gateway dedupes a retry instead of issuing a second charge.
    fn sale_is_keyed(&self) -> bool {
        true
    }

    async fn sale(&self, request: &PaymentRequest) -> Result<PaymentResult, PaymentError> {
        let order_id = Self::order_id_for(request);
        let charge = match self.charge_qris(request, &order_id).await {
            Ok(charge) => charge,
            Err(duplicate @ PaymentError::Duplicate(_)) => {
                return self
                    .resolve_duplicate_charge(request, &order_id, duplicate, true)
                    .await;
            }
            Err(other) => return Err(other),
        };

        // `charge_qris` already cross-checked the response (body verdict,
        // order id, amount, pending state) against this request.
        // Return the QR info immediately so the UI can display it.
        // The UI should then call capture() with the order_id to poll.
        let amount = Money {
            minor_units: Self::parse_amount(&charge.gross_amount)?,
            currency: Currency(*b"IDR"),
        };

        let msg = if let Some(ref qr_url) = charge.qr_code_url {
            format!("SCAN_QR|{}|{}", charge.order_id, qr_url)
        } else {
            format!("SCAN_QR|{}", charge.order_id)
        };

        Ok(PaymentResult {
            success: true,
            phase: PaymentPhase::Issued,
            transaction_id: Some(charge.order_id),
            auth_code: None,
            amount_charged: amount,
            message: Some(msg),
        })
    }

    /// Refund a settled QRIS transaction.
    ///
    /// With `amount: None` this is a full refund (Midtrans `amount: null`).
    /// With `Some(amount)` a partial refund is submitted — the amount is
    /// sent as whole IDR minor units (for IDR the minor unit IS the
    /// Rupiah, mirroring `to_amount_string`'s inverse). Non-IDR amounts
    /// are rejected before any network call (PAY-3: the amount parameter
    /// used to be ignored entirely, turning every partial refund into a
    /// full refund). The original transaction is fetched first: a
    /// stated refund above the original gross amount, in another
    /// currency than the original, or against a transaction that
    /// never settled is refused locally instead of submitted for
    /// Midtrans to reject — mirroring the Stripe/Square ceilings.
    /// The ceiling is the original gross amount; cumulative partial
    /// refunds already taken are not visible in the status body, so
    /// the gateway remains the guard for the remaining balance.
    async fn refund(
        &self,
        transaction_id: &str,
        amount: Option<Money>,
        idempotency_key: Option<&str>,
    ) -> Result<PaymentResult, PaymentError> {
        let expected_amount = amount.as_ref().map(|m| m.minor_units);
        let refund_amount = match amount {
            None => serde_json::json!(null),
            Some(m) => {
                require_bounded_amount(&m, "refund")?;
                if m.currency != Currency(*b"IDR") {
                    return Err(PaymentError::Unsupported(format!(
                        "QRIS refunds support IDR only, got {}",
                        m.currency
                    )));
                }
                serde_json::json!(m.minor_units)
            }
        };
        // Fetch the original before submitting: QRIS was the only
        // driver whose refund ceiling was purely gateway-guarded.
        let original = self.fetch_status(transaction_id).await?;
        // Linkage by an echoed id, as in capture: an empty order_id
        // must not let the ceiling/state guard run against a lookup
        // body naming neither requested id.
        if original.order_id != transaction_id && original.transaction_id != transaction_id {
            return Err(PaymentError::InvalidResponse(format!(
                "refund lookup returned order {:?} for {transaction_id}",
                original.order_id
            )));
        }
        if !original.currency.is_empty() && original.currency != "IDR" {
            return Err(PaymentError::InvalidAmount(format!(
                "refund currency IDR differs from the original charge currency {}",
                original.currency
            )));
        }
        match original.transaction_status.as_str() {
            // `partial_refund`: a further partial refund against the
            // remaining balance is legitimate.
            "settlement" | "capture" | "partial_refund" => {}
            "pending" => {
                return Err(PaymentError::InvalidResponse(format!(
                    "QRIS transaction {transaction_id} is not yet settled; refund refused"
                )));
            }
            "expire" => {
                return Err(PaymentError::Expired(format!(
                    "QRIS transaction {transaction_id} expired"
                )));
            }
            "deny" | "cancel" | "failure" | "refund" => {
                return Err(PaymentError::Declined(format!(
                    "QRIS transaction {transaction_id} is {}; refund refused",
                    original.transaction_status
                )));
            }
            other => {
                return Err(PaymentError::InvalidResponse(format!(
                    "QRIS transaction {transaction_id} is in unexpected state {other:?}; refund refused"
                )));
            }
        }
        // The original gross amount bounds every refund shape: a
        // stated amount above it is refused before submitting, and
        // a full refund (no stated amount) is checked against it
        // when the gateway echoes what it returned, below.
        let original_minor =
            Self::require_gateway_amount(Self::parse_amount(&original.gross_amount)?, "original")?;
        if let Some(expected) = expected_amount
            && expected > original_minor
        {
            return Err(PaymentError::InvalidAmount(format!(
                "refund amount {expected} exceeds the original charge amount {original_minor}"
            )));
        }
        // PAY-2: honor the caller-supplied idempotency key so a retried
        // refund resolves to the same Midtrans refund instead of refunding
        // twice. When absent, fall back to a transaction-prefixed fresh key
        // (legacy behavior — no dedup, but the order id stays greppable in
        // Midtrans' dashboard).
        let key = match idempotency_key {
            Some(k) if !k.trim().is_empty() => k.to_owned(),
            _ => format!("refund-{}-{}", transaction_id, uuid::Uuid::now_v7()),
        };
        let refund_body = serde_json::json!({
            "refund_key": key,
            "amount": refund_amount,
            "reason": "requested_by_merchant"
        });

        let (status, text) = self
            .post_json(
                &format!("/{}/refund", gateway_id_segment(transaction_id)?),
                refund_body,
            )
            .await?;

        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &text));
        }

        #[derive(serde::Deserialize)]
        struct RefundResponse {
            #[serde(default)]
            transaction_id: String,
            #[serde(default)]
            order_id: String,
            #[serde(default)]
            refund_amount: String,
            #[serde(default)]
            currency: String,
            #[serde(default)]
            status_code: String,
            #[serde(default)]
            status_message: String,
        }

        let refund: RefundResponse = serde_json::from_str(&text).map_err(|e| {
            PaymentError::InvalidResponse(format!("failed to parse refund: {e} — body: {text}"))
        })?;

        // Cross-check the response against the refund requested: it
        // used to be trusted on `status_code == "200"` alone, so a
        // body refunding a different amount, naming another order,
        // or in another currency still reported success and booked
        // the echoed amount — and a non-200 body verdict (the
        // gateway refusing) surfaced as a silent Ok(success: false).
        let code = refund.status_code.trim();
        if code != "200" {
            return Err(Self::classify_midtrans_status(code, &refund.status_message));
        }
        if refund.transaction_id.trim().is_empty() {
            return Err(PaymentError::InvalidResponse(
                "refund response carries no transaction id".into(),
            ));
        }
        // The caller may name the transaction by order id or by
        // Midtrans transaction id; linkage is proven when either
        // echoed id matches. An empty order_id naming neither is
        // not linkage: it used to bypass this check and book a
        // foreign transaction id as a Confirmed refund.
        if refund.order_id != transaction_id && refund.transaction_id != transaction_id {
            return Err(PaymentError::InvalidResponse(format!(
                "refund response is for order {:?}, not {transaction_id}",
                refund.order_id
            )));
        }
        if !refund.currency.is_empty() && refund.currency != "IDR" {
            return Err(PaymentError::InvalidResponse(format!(
                "refund currency {} is not IDR for {transaction_id}",
                refund.currency
            )));
        }
        let refunded_minor =
            Self::require_gateway_amount(Self::parse_amount(&refund.refund_amount)?, "refund")?;
        if let Some(expected) = expected_amount
            && refunded_minor != expected
        {
            return Err(PaymentError::InvalidResponse(format!(
                "refund amount {refunded_minor} differs from requested {expected} for {transaction_id}"
            )));
        }
        // A full refund states no amount, so the echo is the booked
        // figure: above the original gross amount it records money
        // returned that was never taken.
        if refunded_minor > original_minor {
            return Err(PaymentError::InvalidResponse(format!(
                "refund amount {refunded_minor} exceeds the original charge amount {original_minor} for {transaction_id}"
            )));
        }

        Ok(PaymentResult {
            success: true,
            phase: PaymentPhase::Confirmed,
            transaction_id: Some(refund.transaction_id),
            auth_code: None,
            amount_charged: Money {
                minor_units: refunded_minor,
                currency: Currency(*b"IDR"),
            },
            message: Some(refund.status_message),
        })
    }

    /// Cancel/void a pending QRIS transaction.
    async fn void(&self, transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        let (status, text) = self
            .post_json(
                &format!("/{}/cancel", gateway_id_segment(transaction_id)?),
                serde_json::json!({}),
            )
            .await?;

        if !(200..300).contains(&status) {
            return Err(Self::parse_error(status, &text));
        }

        #[derive(serde::Deserialize)]
        struct CancelResponse {
            #[serde(default)]
            transaction_id: String,
            #[serde(default)]
            order_id: String,
            #[serde(default)]
            status_code: String,
            #[serde(default)]
            status_message: String,
        }

        let cancel: CancelResponse = serde_json::from_str(&text).map_err(|e| {
            PaymentError::InvalidResponse(format!("failed to parse cancel: {e} — body: {text}"))
        })?;

        // Mirror the refund cross-check: the body's own verdict is
        // authoritative (a non-200 verdict used to surface as a
        // silent Ok(success: false, Confirmed)), and a cancel naming
        // no transaction proves nothing was cancelled.
        let code = cancel.status_code.trim();
        if code != "200" {
            return Err(Self::classify_midtrans_status(code, &cancel.status_message));
        }
        if cancel.transaction_id.trim().is_empty() {
            return Err(PaymentError::InvalidResponse(
                "cancel response carries no transaction id".into(),
            ));
        }
        // Midtrans cancel bodies echo order_id; without parsing it,
        // any non-blank transaction id booked a Confirmed void,
        // including another order's cancellation while this QR
        // stayed live. Linkage by either echoed id, as in capture.
        if cancel.order_id != transaction_id && cancel.transaction_id != transaction_id {
            return Err(PaymentError::InvalidResponse(format!(
                "cancel response is for order {:?}, not {transaction_id}",
                cancel.order_id
            )));
        }

        Ok(PaymentResult {
            success: true,
            phase: PaymentPhase::Confirmed,
            transaction_id: Some(cancel.transaction_id),
            auth_code: None,
            amount_charged: Money::zero(Currency(*b"IDR")),
            message: Some(cancel.status_message),
        })
    }

    /// Return a receipt for a completed QRIS transaction.
    ///
    /// Only a settled/captured transaction has a receipt: this used to
    /// return the amount for a transaction in any state, so a pending
    /// (unpaid) QR produced a receipt indistinguishable from a paid one.
    async fn receipt(&self, transaction_id: &str) -> Result<PaymentReceipt, PaymentError> {
        let tx = self.fetch_status(transaction_id).await?;
        // Linkage by either echoed id, as in capture/refund/void:
        // capture hands the caller the Midtrans transaction_id, so
        // demanding order_id here made that id unreceiptable.
        if tx.order_id != transaction_id && tx.transaction_id != transaction_id {
            return Err(PaymentError::InvalidResponse(format!(
                "status response is for order {:?}, not {transaction_id}",
                tx.order_id
            )));
        }
        if tx.transaction_id.trim().is_empty() {
            return Err(PaymentError::InvalidResponse(
                "status response carries no transaction id".into(),
            ));
        }
        if !tx.currency.is_empty() && tx.currency != "IDR" {
            return Err(PaymentError::InvalidResponse(format!(
                "receipt currency {} is not IDR for {transaction_id}",
                tx.currency
            )));
        }
        match tx.transaction_status.as_str() {
            "settlement" | "capture" => {}
            "expire" => {
                return Err(PaymentError::Expired(format!(
                    "QRIS transaction {transaction_id} expired"
                )));
            }
            "deny" | "cancel" | "failure" => {
                return Err(PaymentError::Declined(if tx.status_message.is_empty() {
                    format!("QRIS payment {}", tx.transaction_status)
                } else {
                    tx.status_message.clone()
                }));
            }
            other => {
                return Err(PaymentError::InvalidResponse(format!(
                    "no receipt for {transaction_id}: transaction is {other:?}, not settled"
                )));
            }
        }

        let amount = Money {
            minor_units: Self::require_gateway_amount(
                Self::parse_amount(&tx.gross_amount)?,
                "gateway",
            )?,
            currency: Currency(*b"IDR"),
        };

        Ok(PaymentReceipt {
            transaction_id: tx.transaction_id,
            method: PaymentMethod::Qr,
            amount,
            timestamp: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            raw_data: None,
        })
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("Midtrans", "QRIS", "cloud")
    }
}

/// Standard Base64 encoding (no padding, no line breaks).
fn base64_standard(input: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(input.as_bytes())
}

#[cfg(test)]
#[path = "qris_tests.rs"]
mod tests;
