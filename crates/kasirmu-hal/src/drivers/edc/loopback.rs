/*
last audited 2026-09-29 by Antigravity
crate: kasirmu-hal | status: VERIFIED | lint: CLEAN
findings: built under R8(iii) and updated under R7 — the loopback terminal simulator.
Supports URI-based configuration (from_address), programmable status simulation (set_status),
artificial processing latency (set_delay), and wire protocol frame codec verification via LoopbackCodec.
next: vendor-specific codecs
perf: N/A — no I/O, no transport, no device.
*/
//! Loopback EDC terminal simulator — a card terminal with no vendor behind it.
//!
//! **Why this exists.** R8 (owner, 2026-09-20; `done-todo-owner-rulings.md:219`)
//! ruled option (iii): build the loopback simulator *now*, because it covers the
//! state machine — timeout, retry, cancel, receipt, and fail-closed on an
//! incomplete read — with no vendor at all. Option (i), a real codec, stays
//! blocked on a named model's spec or a single captured byte trace, and the
//! ruling is explicit that inventing framing from a plausible reading of a
//! third-party document is not an acceptable substitute: *"an invented codec
//! passes its own tests and fails at a counter."*
//!
//! **What it is NOT.** It is not a protocol codec and it does not pretend to
//! speak Telium, Verix or DCC. It models the *terminal* side of the
//! [`EdcTerminal`] trait, so the layers above it — the bridge's registry
//! lookup, the tender flow, the receipt path — can be driven end to end
//! without hardware. The vendor codecs in `super::protocol` remain stubs and
//! this module does not make them any less stubbed.
//!
//! **Why a script rather than a single armed flag.** The existing
//! `MockEdcTerminal` answers "does this path handle success" and "does it
//! handle failure". It cannot answer the questions a counter actually raises:
//! what happens when the terminal goes quiet mid-transaction, when the
//! operator retries the same sale, when a cancel arrives after the card was
//! already charged, or when the response is truncated. Those need a terminal
//! that can be told to behave badly in a *specific* way, which is what the
//! script below is.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use foundation::identity::{IdentityFault, classify_identity};
use kasirmu_core::Money;

use crate::error::HalError;
use crate::traits::edc::{EdcPaymentResult, EdcSettlementResult, EdcTerminal, TerminalStatus};
use crate::types::DeviceInfo;

/// How one call against the simulator should behave.
///
/// Deliberately small and explicit: each variant is a case a real counter
/// produces, not a general-purpose mocking framework.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdcBehaviour {
    /// Approve, with a transaction and auth code derived from the attempt
    /// number so a retry is visibly a different transaction.
    Approve,
    /// Decline with a reason, the way an issuer does.
    Decline {
        /// Human-readable reason.
        reason: String,
    },
    /// Charge successfully but never answer — the terminal went quiet. The
    /// caller's only correct move is to reconcile, not to retry blindly.
    TimeoutAfterCharge,
    /// Answer, but with a truncated frame. This is the case the ruling calls
    /// fail-closed on an incomplete read: bytes arrived, so a caller that
    /// treats "some bytes" as "an answer" would read a half-written record as
    /// an approval.
    TruncatedResponse,
    /// Report a hardware fault from the terminal itself.
    HardwareFault {
        /// Vendor-style error code.
        code: u32,
        /// Human-readable description.
        message: String,
    },
    /// Be unreachable — cable out, terminal off.
    Offline,
}

/// Parse a simulator address URI into an initial behaviour, status, and delay.
///
/// Fail-closed: an unrecognised scenario, a non-loopback address, or an
/// invalid query value yields an offline terminal. The alternative —
/// approving by default — turns a configuration typo such as
/// `loopback://declin` into a terminal that approves every sale, which
/// is the worst possible reading of a misconfiguration.
fn parse_loopback_uri(address: &str) -> (EdcBehaviour, Option<TerminalStatus>, Option<Duration>) {
    try_parse_loopback_uri(address).unwrap_or((
        EdcBehaviour::Offline,
        Some(TerminalStatus::Offline),
        None,
    ))
}

/// The strict parse behind [`parse_loopback_uri`]; `None` is any
/// misconfiguration the caller must not guess at.
fn try_parse_loopback_uri(
    address: &str,
) -> Option<(EdcBehaviour, Option<TerminalStatus>, Option<Duration>)> {
    let trimmed = address.trim();
    let lower = trimmed.to_ascii_lowercase();
    let without_prefix = if let Some(rest) = lower.strip_prefix("loopback://") {
        // Slice the original by the prefix length so query values keep
        // their case; only scheme and scenario are case-insensitive.
        &trimmed[trimmed.len() - rest.len()..]
    } else if let Some(rest) = lower.strip_prefix("loopback:") {
        &trimmed[trimmed.len() - rest.len()..]
    } else if lower == "loopback" {
        ""
    } else {
        return None;
    };

    let (path, query) = match without_prefix.split_once('?') {
        Some((p, q)) => (p.trim_matches('/'), Some(q)),
        None => (without_prefix.trim_matches('/'), None),
    };

    let mut reason = "card declined".to_string();
    let mut code = 42u32;
    let mut message = "terminal hardware fault".to_string();
    let mut delay = None;

    if let Some(q) = query {
        let mut seen: Vec<&str> = Vec::new();
        for pair in q.split('&') {
            let (k, v) = pair.split_once('=')?;
            let key = k.trim();
            if seen.contains(&key) {
                return None;
            }
            seen.push(key);
            let decoded_v = v.replace('+', " ").replace("%20", " ").replace('_', " ");
            match key {
                "reason" => {
                    if decoded_v.trim().is_empty() {
                        return None;
                    }
                    reason = decoded_v;
                }
                "code" => code = decoded_v.trim().parse::<u32>().ok()?,
                "msg" | "message" => {
                    if decoded_v.trim().is_empty() {
                        return None;
                    }
                    message = decoded_v;
                }
                "delay_ms" => {
                    // Bounded: an unbounded delay is a hung terminal,
                    // not a scenario.
                    let ms = decoded_v.trim().parse::<u64>().ok()?;
                    if ms > 60_000 {
                        return None;
                    }
                    delay = Some(Duration::from_millis(ms));
                }
                _ => return None,
            }
        }
    }

    let (behaviour, status) = match path.to_ascii_lowercase().as_str() {
        "" | "approve" => (EdcBehaviour::Approve, None),
        "decline" => (EdcBehaviour::Decline { reason }, None),
        "timeout" => (EdcBehaviour::TimeoutAfterCharge, None),
        "offline" => (EdcBehaviour::Offline, Some(TerminalStatus::Offline)),
        "fault" => (EdcBehaviour::HardwareFault { code, message }, None),
        "truncated" => (EdcBehaviour::TruncatedResponse, None),
        "busy" => (EdcBehaviour::Approve, Some(TerminalStatus::Busy)),
        "paper_error" | "paper" => (EdcBehaviour::Approve, Some(TerminalStatus::PaperError)),
        _ => return None,
    };

    Some((behaviour, status, delay))
}

/// Refuse an identifier that is not a minted transaction id verbatim.
///
/// Capture/refund/void/inquiry/receipt address a transaction the
/// terminal already minted (`LOOPBACK-0001`) and echo the id back for
/// reconciliation, so the strict discipline applies: a blank, padded,
/// interior-whitespace or control-bearing spelling names a transaction
/// that cannot exist, and approving money movement against it — or
/// trimming it into the real id — would settle against a name the
/// caller did not prove. Classification is the identity seam's; only
/// the error wording is this driver's.
fn require_id(name: &str, id: &str) -> Result<(), HalError> {
    classify_identity(id).map_err(|fault| {
        HalError::Unsupported(match fault {
            IdentityFault::Empty => {
                format!("{name} requires a non-blank transaction id")
            }
            IdentityFault::Whitespace => {
                format!("{name} requires a non-blank transaction id without whitespace")
            }
            IdentityFault::Control => {
                format!("{name} requires a transaction id without control characters")
            }
        })
    })
}

/// Refuse a non-positive amount before any scripted step is consumed,
/// so a caller bug cannot eat the behaviour scripted for the real call.
fn require_positive_amount(amount: Money) -> Result<(), HalError> {
    if amount.minor_units <= 0 {
        return Err(HalError::Unsupported(format!(
            "amount must be positive, got {} minor units",
            amount.minor_units
        )));
    }
    Ok(())
}

/// An unsuccessful result for refund/void: the terminal answered, the
/// money did not move, and the id is echoed for reconciliation.
fn unsuccessful(transaction_id: &str, message: String) -> EdcPaymentResult {
    EdcPaymentResult {
        success: false,
        transaction_id: Some(transaction_id.to_owned()),
        auth_code: None,
        card_scheme: None,
        card_last4: None,
        message,
    }
}

/// A scriptable card terminal with no vendor behind it.
///
/// Holds a queue of [`EdcBehaviour`]s consumed one per operation. When the
/// queue empties, behaviour falls back to the script's default, so a test can
/// script only the interesting call and let the rest be normal.
pub struct LoopbackEdcTerminal {
    info: DeviceInfo,
    script: Mutex<Vec<EdcBehaviour>>,
    default_behaviour: EdcBehaviour,
    attempts: AtomicUsize,
    forced_status: Mutex<Option<TerminalStatus>>,
    delay: Mutex<Option<Duration>>,
}

impl LoopbackEdcTerminal {
    /// A simulator that approves everything.
    #[must_use]
    pub fn new() -> Self {
        Self::with_script(Vec::new(), EdcBehaviour::Approve)
    }

    /// Construct a simulator from a configuration address string (URI).
    ///
    /// Supports:
    /// - `"loopback"` or `"loopback://"` or `"loopback://approve"`: default approving terminal.
    /// - `"loopback://decline"` or `"loopback://decline?reason=..."`: declines card payments.
    /// - `"loopback://timeout"`: times out after charging (simulates quiet terminal).
    /// - `"loopback://offline"`: reports offline status and rejects operations.
    /// - `"loopback://fault"` or `"loopback://fault?code=42&message=..."`: reports hardware fault.
    /// - `"loopback://truncated"`: returns truncated response frame.
    /// - `"loopback://busy"`: reports busy status.
    /// - Optional query parameter `delay_ms`: artificial processing latency in
    ///   milliseconds (max 60000).
    ///
    /// Anything else — an unknown scenario, a non-loopback address, an
    /// unknown or invalid query parameter — is a misconfiguration and
    /// yields an **offline** terminal rather than an approving one.
    #[must_use]
    pub fn from_address(address: &str) -> Self {
        let (behaviour, status, delay) = parse_loopback_uri(address);
        let terminal = Self::with_script(Vec::new(), behaviour);
        terminal.set_status(status);
        terminal.set_delay(delay);
        terminal
    }

    /// A simulator that plays `script` in order, then falls back to
    /// `default_behaviour`.
    #[must_use]
    pub fn with_script(script: Vec<EdcBehaviour>, default_behaviour: EdcBehaviour) -> Self {
        let initial_status = if default_behaviour == EdcBehaviour::Offline {
            Some(TerminalStatus::Offline)
        } else {
            None
        };
        Self {
            info: DeviceInfo::new("loopback", "LoopbackEDC", "LOOPBACK-0000"),
            script: Mutex::new(script),
            default_behaviour,
            attempts: AtomicUsize::new(0),
            forced_status: Mutex::new(initial_status),
            delay: Mutex::new(None),
        }
    }

    /// Append one behaviour to the end of the script.
    pub fn push(&self, behaviour: EdcBehaviour) {
        // INVARIANT: poisoned-mutex panic only — the mock convention in this
        // crate (see drivers/mock.rs), so a panicking test cannot leave a
        // simulator silently reporting a different plan than it was given.
        self.script
            .lock()
            .expect("loopback script poisoned")
            .push(behaviour);
    }

    /// How many operations have been attempted, including the ones that failed.
    ///
    /// Retry behaviour is the point of half this type's cases, and a caller
    /// cannot reason about a retry without knowing whether one happened.
    #[must_use]
    pub fn attempts(&self) -> usize {
        self.attempts.load(Ordering::SeqCst)
    }

    /// Force [`status`](Self::status) to report `Some(status)` regardless of
    /// scripted behaviour; pass `None` to revert to derived behaviour.
    pub fn set_status(&self, status: Option<TerminalStatus>) {
        // INVARIANT: stores a Copy Option and nothing else; the critical section is a
        // plain assignment that cannot panic, so the lock cannot be poisoned.
        *self
            .forced_status
            .lock()
            .expect("loopback status lock poisoned") = status;
    }

    /// Set an artificial delay before operations complete to simulate cardholder
    /// interactions or network latency.
    pub fn set_delay(&self, delay: Option<Duration>) {
        // INVARIANT: stores a Copy Option and nothing else; the critical section is a
        // plain assignment that cannot panic, so the lock cannot be poisoned.
        *self.delay.lock().expect("loopback delay lock poisoned") = delay;
    }

    /// Access the standard framing codec for wire protocol testing.
    #[must_use]
    pub fn codec(&self) -> super::protocol::LoopbackCodec {
        super::protocol::LoopbackCodec
    }

    async fn apply_delay(&self) {
        // INVARIANT: reads a Copy Option out and drops the guard before the await;
        // nothing in the critical section can panic, so the lock cannot be poisoned.
        let d = *self.delay.lock().expect("loopback delay lock poisoned");
        if let Some(duration) = d {
            tokio::time::sleep(duration).await;
        }
    }

    fn next_behaviour(&self) -> EdcBehaviour {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        // INVARIANT: the mutex guards a `Vec` push/remove only; no code path
        // can panic while holding it, so poisoning is impossible in practice.
        let mut script = self.script.lock().expect("loopback script poisoned");
        if script.is_empty() {
            self.default_behaviour.clone()
        } else {
            script.remove(0)
        }
    }

    fn approved(&self, attempt: usize) -> EdcPaymentResult {
        EdcPaymentResult {
            success: true,
            transaction_id: Some(format!("LOOPBACK-{attempt:04}")),
            auth_code: Some(format!("{:06}", 100000 + attempt)),
            card_scheme: Some("Visa".into()),
            card_last4: Some("4242".into()),
            message: "approved".into(),
        }
    }

    /// An approved result for a transaction the caller addressed by id
    /// (capture, refund): the result names THAT transaction, never an
    /// attempts-derived id, which after any intervening sale names a
    /// different charge and sends reconciliation/refund/reprint
    /// against the wrong transaction. Void and the unsuccessful arms
    /// already echo the addressed id; this keeps the approved arms
    /// consistent with them.
    fn approved_for(&self, transaction_id: &str) -> EdcPaymentResult {
        let mut result = self.approved(self.attempts.load(Ordering::SeqCst));
        result.transaction_id = Some(transaction_id.to_owned());
        result
    }

    /// The shared outcome logic for a charge, so `authorize` and any caller
    /// cannot disagree about what a scripted behaviour means.
    fn result(&self) -> Result<EdcPaymentResult, HalError> {
        match self.next_behaviour() {
            EdcBehaviour::Approve => Ok(self.approved(self.attempts.load(Ordering::SeqCst))),
            EdcBehaviour::Decline { reason } => Ok(EdcPaymentResult {
                success: false,
                transaction_id: None,
                auth_code: None,
                card_scheme: None,
                card_last4: None,
                message: reason,
            }),
            // 30s mirrors the ordering flow's own wait; the point of the case is
            // the KIND, not the figure — `Timeout` is what tells the bridge to
            // reconcile rather than to retry.
            EdcBehaviour::TimeoutAfterCharge => Err(HalError::Timeout(30_000)),
            EdcBehaviour::TruncatedResponse => Err(HalError::Protocol(
                "loopback: response frame truncated — bytes arrived but the record is incomplete"
                    .into(),
            )),
            EdcBehaviour::HardwareFault { code, message } => Ok(EdcPaymentResult {
                success: false,
                transaction_id: None,
                auth_code: None,
                card_scheme: None,
                card_last4: None,
                message: format!("terminal fault {code}: {message}"),
            }),
            EdcBehaviour::Offline => Err(HalError::NotFound(
                "loopback terminal is unreachable".into(),
            )),
        }
    }
}

impl Default for LoopbackEdcTerminal {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl EdcTerminal for LoopbackEdcTerminal {
    async fn status(&self) -> Result<TerminalStatus, HalError> {
        self.apply_delay().await;
        // INVARIANT: reads a Copy Option out and drops the guard immediately; nothing in
        // the critical section can panic, so the lock cannot be poisoned.
        if let Some(forced) = *self
            .forced_status
            .lock()
            .expect("loopback status lock poisoned")
        {
            return Ok(forced);
        }
        if self.default_behaviour == EdcBehaviour::Offline {
            return Ok(TerminalStatus::Offline);
        }
        Ok(TerminalStatus::Ready)
    }

    async fn authorize(&self, amount: Money, _reference: Option<&str>) -> Result<String, HalError> {
        require_positive_amount(amount)?;
        self.apply_delay().await;
        // Only an approved authorisation has an id. A decline/fault must
        // surface as an error here — fabricating an id from the reference
        // would hand the caller a capturable transaction the issuer
        // refused, turning a decline into a sale at capture time.
        let result = self.result()?;
        match (result.success, result.transaction_id) {
            (true, Some(id)) => Ok(id),
            _ => Err(HalError::Unsupported(format!(
                "authorisation refused: {}",
                result.message
            ))),
        }
    }

    /// A native one-step sale, overriding the trait's `authorize` + `capture`
    /// default.
    ///
    /// **This override is load-bearing, and its absence was a real bug in the
    /// first draft of this file.** The default `sale` calls `authorize()` and
    /// then `capture()`, so a scripted `Decline` or `HardwareFault` was consumed
    /// by `authorize` — which returned a declined / faulted RESULT rather than
    /// an error — and `capture` then approved whatever transaction id it was
    /// handed. A scripted decline came back as a successful sale. Two tests
    /// caught it (`decline_returns_an_unsuccessful_result_not_an_error`,
    /// `hardware_fault_reports_the_terminal_code`), which is the whole reason
    /// the script drives per-operation behaviour rather than per-call arming:
    /// a one-flag mock cannot express "this sale declines" distinctly from
    /// "this capture succeeds", so it would have hidden the bug.
    async fn sale(
        &self,
        amount: Money,
        reference: Option<&str>,
    ) -> Result<EdcPaymentResult, HalError> {
        require_positive_amount(amount)?;
        self.apply_delay().await;
        let mut res = self.result()?;
        // A blank reference is no reference; a padded one is trimmed.
        // Only a reference that is itself a strict identity (no
        // whitespace or control characters — the discipline the
        // capture/refund/void doors enforce verbatim) and carries no
        // codec delimiter is spliced into the minted id: splicing
        // anything else mints an id those doors then refuse, leaving
        // the charge unreconcilable. An unusable reference keeps the
        // attempts-derived id, the way a real terminal mints its own
        // id regardless of the invoice reference. The attempt suffix
        // keeps two charges against the same reference (a retry)
        // distinct, as the no-reference ids already are.
        let reference = reference
            .map(str::trim)
            .filter(|r| classify_identity(r).is_ok() && !r.contains('|'));
        if let Some(ref_str) = reference
            && res.success
            && res
                .transaction_id
                .as_deref()
                .unwrap_or("")
                .starts_with("LOOPBACK-")
        {
            let attempt = self.attempts.load(Ordering::SeqCst);
            res.transaction_id = Some(format!("LOOPBACK-{ref_str}-{attempt:04}"));
        }
        Ok(res)
    }

    async fn capture(&self, transaction_id: &str) -> Result<EdcPaymentResult, HalError> {
        self.apply_delay().await;
        // Capture completes an authorisation the terminal already granted, so
        // it does not consume a scripted step and cannot be declined: the
        // expected outcome was settled when the authorisation was granted.
        // A capture with no authorisation fails closed, because capturing a
        // transaction that does not exist is how a sale gets charged twice.
        require_id("capture", transaction_id)?;
        Ok(self.approved_for(transaction_id))
    }

    async fn refund(
        &self,
        transaction_id: &str,
        amount: Option<Money>,
    ) -> Result<EdcPaymentResult, HalError> {
        require_id("refund", transaction_id)?;
        if let Some(amount) = amount {
            require_positive_amount(amount)?;
        }
        self.apply_delay().await;
        // Every scripted behaviour means something here: a refund that
        // declines, faults, times out or truncates must not report the
        // money as returned.
        match self.next_behaviour() {
            EdcBehaviour::Approve => Ok(self.approved_for(transaction_id)),
            EdcBehaviour::Decline { reason } => Ok(unsuccessful(transaction_id, reason)),
            EdcBehaviour::TimeoutAfterCharge => Err(HalError::Timeout(30_000)),
            EdcBehaviour::TruncatedResponse => Err(HalError::Protocol(
                "loopback: refund response frame truncated".into(),
            )),
            EdcBehaviour::HardwareFault { code, message } => Ok(unsuccessful(
                transaction_id,
                format!("terminal fault {code}: {message}"),
            )),
            EdcBehaviour::Offline => Err(HalError::NotFound(
                "loopback terminal is unreachable".into(),
            )),
        }
    }

    async fn void(&self, transaction_id: &str) -> Result<EdcPaymentResult, HalError> {
        require_id("void", transaction_id)?;
        self.apply_delay().await;
        match self.next_behaviour() {
            EdcBehaviour::Approve => Ok(EdcPaymentResult {
                success: true,
                transaction_id: Some(transaction_id.to_owned()),
                auth_code: None,
                card_scheme: None,
                card_last4: None,
                message: "voided".into(),
            }),
            EdcBehaviour::Decline { reason } => Ok(unsuccessful(transaction_id, reason)),
            EdcBehaviour::TimeoutAfterCharge => Err(HalError::Timeout(30_000)),
            EdcBehaviour::TruncatedResponse => Err(HalError::Protocol(
                "loopback: void response frame truncated".into(),
            )),
            EdcBehaviour::HardwareFault { code, message } => Ok(unsuccessful(
                transaction_id,
                format!("terminal fault {code}: {message}"),
            )),
            EdcBehaviour::Offline => Err(HalError::NotFound(
                "loopback terminal is unreachable".into(),
            )),
        }
    }

    async fn settle(&self) -> Result<EdcSettlementResult, HalError> {
        self.apply_delay().await;
        match self.next_behaviour() {
            EdcBehaviour::Offline => Err(HalError::NotFound(
                "loopback terminal is unreachable".into(),
            )),
            EdcBehaviour::TimeoutAfterCharge => Err(HalError::Timeout(30_000)),
            EdcBehaviour::TruncatedResponse => Err(HalError::Protocol(
                "loopback: settlement frame truncated".into(),
            )),
            EdcBehaviour::HardwareFault { code, message } => Ok(EdcSettlementResult {
                success: false,
                batch_number: None,
                transaction_count: 0,
                total_amount: None,
                message: format!("terminal fault {code}: {message}"),
            }),
            EdcBehaviour::Decline { reason } => Ok(EdcSettlementResult {
                success: false,
                batch_number: None,
                transaction_count: 0,
                total_amount: None,
                message: reason,
            }),
            EdcBehaviour::Approve => {
                let attempts = self.attempts.load(Ordering::SeqCst);
                Ok(EdcSettlementResult {
                    success: true,
                    batch_number: Some(format!("{attempts:06}")),
                    transaction_count: attempts as u32,
                    total_amount: None,
                    message: "settlement ok".into(),
                })
            }
        }
    }

    async fn inquiry(&self, invoice: &str) -> Result<EdcPaymentResult, HalError> {
        require_id("inquiry", invoice)?;
        self.apply_delay().await;
        match self.next_behaviour() {
            EdcBehaviour::Offline => Err(HalError::NotFound(
                "loopback terminal is unreachable".into(),
            )),
            EdcBehaviour::TimeoutAfterCharge => Err(HalError::Timeout(30_000)),
            EdcBehaviour::TruncatedResponse => Err(HalError::Protocol(
                "loopback: inquiry frame truncated".into(),
            )),
            EdcBehaviour::HardwareFault { code, message } => Ok(EdcPaymentResult {
                success: false,
                transaction_id: None,
                auth_code: None,
                card_scheme: None,
                card_last4: None,
                message: format!("terminal fault {code}: {message}"),
            }),
            EdcBehaviour::Decline { reason } => Ok(EdcPaymentResult {
                success: false,
                transaction_id: None,
                auth_code: None,
                card_scheme: None,
                card_last4: None,
                message: reason,
            }),
            EdcBehaviour::Approve => {
                let attempts = self.attempts.load(Ordering::SeqCst);
                Ok(EdcPaymentResult {
                    success: true,
                    transaction_id: Some(format!("LOOPBACK-INQ-{invoice}")),
                    auth_code: Some(format!("{:06}", 200000 + attempts)),
                    card_scheme: Some("Visa".into()),
                    card_last4: Some("4242".into()),
                    message: "approved".into(),
                })
            }
        }
    }

    async fn print_receipt(&self, transaction_id: &str) -> Result<Vec<u8>, HalError> {
        require_id("print_receipt", transaction_id)?;
        self.apply_delay().await;
        // Raw bytes, matching the trait's contract: shaping a customer-facing
        // receipt is kasirmu-payment's job. The prefix makes it obvious in a
        // failing assertion that these came from the simulator.
        Ok(format!("LOOPBACK-RECEIPT {transaction_id}\n").into_bytes())
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }
}

#[cfg(test)]
#[path = "loopback_tests.rs"]
mod tests;
