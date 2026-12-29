//! Resilient circuit breaker and timeout decorator for [`EdcTerminal`].
//!
//! Wraps any [`EdcTerminal`] driver to provide fail-fast protection against
//! repeated hardware timeouts, communication errors, and slow network gateways.
//!
//! # States
//! - [`CircuitState::Closed`]: Normal operation; calls pass through to the inner terminal.
//! - [`CircuitState::Open`]: Consecutive timeouts reached threshold; calls fail fast immediately.
//! - [`CircuitState::HalfOpen`]: Cooldown elapsed; exactly one probe is admitted to test recovery.
//!
//! Completions are generation-guarded: a call admitted before the
//! breaker tripped that finishes afterwards is stale evidence about a
//! previous era, so it can neither close an Open breaker early nor
//! re-open one under its HalfOpen probe.
//!
//! The probe slot is RAII: if the probe caller's future is cancelled
//! (task abort, an outer timeout, a UI cancel) before any outcome is
//! recorded, dropping the admission releases the slot so the next
//! caller becomes the probe instead of every later call failing fast
//! for the life of the process.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use kasirmu_core::Money;
use tokio::time::Instant;

use crate::error::HalError;
use crate::traits::edc::{EdcPaymentResult, EdcSettlementResult, EdcTerminal, TerminalStatus};
use crate::types::DeviceInfo;

/// State of the EDC circuit breaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitState {
    /// Normal operation: calls pass through to the terminal.
    Closed,
    /// Terminal is down / failing: calls fail fast immediately.
    Open,
    /// Testing if terminal has recovered: single trial admitted.
    HalfOpen,
}

/// Configuration options for [`ResilientEdcTerminal`].
#[derive(Debug, Clone)]
pub struct ResilientEdcConfig {
    /// Number of consecutive transient timeouts/failures to trip breaker (default: 3).
    /// Zero means "unset" and falls back to the default.
    pub failure_threshold: u32,
    /// Cooldown window before testing recovery in HalfOpen (default: 15s).
    /// Zero means "unset" and falls back to the default: a zero cooldown
    /// would half-open the breaker in the instant it trips, defeating
    /// the fail-fast window entirely.
    pub cooldown_duration: Duration,
    /// Timeout ceiling on each terminal operation (default: 30s).
    /// Zero means "unset" and falls back to the default: a zero timeout
    /// is an instant deadline that fails every operation.
    pub timeout_duration: Duration,
}

impl ResilientEdcConfig {
    /// Replace zero ("unset") fields with their defaults. A config
    /// derived from settings that were never filled in must degrade to
    /// the documented behaviour, not to a breaker that trips on the
    /// first failure, probes immediately, or times out every call.
    fn sanitized(self) -> Self {
        let default = Self::default();
        Self {
            failure_threshold: if self.failure_threshold == 0 {
                default.failure_threshold
            } else {
                self.failure_threshold
            },
            cooldown_duration: if self.cooldown_duration.is_zero() {
                default.cooldown_duration
            } else {
                self.cooldown_duration
            },
            timeout_duration: if self.timeout_duration.is_zero() {
                default.timeout_duration
            } else {
                self.timeout_duration
            },
        }
    }
}

impl Default for ResilientEdcConfig {
    fn default() -> Self {
        Self {
            failure_threshold: 3,
            cooldown_duration: Duration::from_secs(15),
            timeout_duration: Duration::from_secs(30),
        }
    }
}

#[derive(Debug)]
struct BreakerState {
    state: CircuitState,
    consecutive_failures: u32,
    /// On the tokio clock, not `std::time::Instant`: every breaker
    /// entry point is async and each operation already runs under a
    /// tokio timeout, so a runtime is always present, and tests can
    /// pause/advance the clock to pin the cooldown boundary exactly
    /// instead of sleeping past it in real time.
    opened_at: Option<Instant>,
    probe_in_flight: bool,
    /// Era counter, bumped every time the breaker opens and every time
    /// a probe closes it. A completion carrying an older generation
    /// was admitted in a previous era and must not move the breaker.
    generation: u64,
}

/// Token proving when a call was admitted, handed back on completion
/// so stale concurrent completions can be recognised and ignored.
///
/// Dropping an unsettled probe admission releases the probe slot: a
/// cancelled probe recorded no outcome, so the breaker must admit a
/// replacement probe rather than wedge HalfOpen forever. The
/// generation check keeps a settled-then-dropped token (whose era
/// already ended in an open/close generation bump) from clearing a
/// later probe's slot.
struct Admission {
    generation: u64,
    probe: bool,
    settled: bool,
    breaker: Arc<Mutex<BreakerState>>,
}

impl Drop for Admission {
    fn drop(&mut self) {
        if !self.probe || self.settled {
            return;
        }
        let mut guard = self
            .breaker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.generation == self.generation && guard.state == CircuitState::HalfOpen {
            guard.probe_in_flight = false;
        }
    }
}

/// Decorator providing circuit-breaking and timeout protection for an [`EdcTerminal`].
pub struct ResilientEdcTerminal {
    inner: Arc<dyn EdcTerminal>,
    config: ResilientEdcConfig,
    breaker: Arc<Mutex<BreakerState>>,
}

impl ResilientEdcTerminal {
    /// Wrap `inner` with default resilience settings.
    pub fn new(inner: Arc<dyn EdcTerminal>) -> Self {
        Self::with_config(inner, ResilientEdcConfig::default())
    }

    /// Wrap `inner` with custom configuration.
    pub fn with_config(inner: Arc<dyn EdcTerminal>, config: ResilientEdcConfig) -> Self {
        Self {
            inner,
            config: config.sanitized(),
            breaker: Arc::new(Mutex::new(BreakerState {
                state: CircuitState::Closed,
                consecutive_failures: 0,
                opened_at: None,
                probe_in_flight: false,
                generation: 0,
            })),
        }
    }

    /// Lock the breaker state. The lock is only ever held for short
    /// synchronous state transitions, never across an await, so a
    /// poisoned lock still holds a coherent state and is recovered
    /// rather than panicking the register.
    fn lock_breaker(&self) -> MutexGuard<'_, BreakerState> {
        self.breaker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Current circuit state.
    pub async fn state(&self) -> CircuitState {
        let mut guard = self.lock_breaker();
        if guard.state == CircuitState::Open
            && guard
                .opened_at
                .is_some_and(|opened| opened.elapsed() >= self.config.cooldown_duration)
        {
            guard.state = CircuitState::HalfOpen;
            guard.probe_in_flight = false;
        }
        guard.state
    }

    /// Check if request is allowed through the breaker, returning the
    /// admission token its completion must present.
    fn allow_request(&self) -> Result<Admission, HalError> {
        let mut guard = self.lock_breaker();
        if guard.state == CircuitState::Open
            && guard
                .opened_at
                .is_some_and(|opened| opened.elapsed() >= self.config.cooldown_duration)
        {
            guard.state = CircuitState::HalfOpen;
            guard.probe_in_flight = false;
        }
        match guard.state {
            CircuitState::Closed => Ok(Admission {
                generation: guard.generation,
                probe: false,
                settled: false,
                breaker: Arc::clone(&self.breaker),
            }),
            CircuitState::HalfOpen => {
                if guard.probe_in_flight {
                    return Err(HalError::Timeout(0));
                }
                guard.probe_in_flight = true;
                Ok(Admission {
                    generation: guard.generation,
                    probe: true,
                    settled: false,
                    breaker: Arc::clone(&self.breaker),
                })
            }
            CircuitState::Open => Err(HalError::Timeout(0)),
        }
    }

    fn record_success(&self, mut admission: Admission) {
        admission.settled = true;
        let mut guard = self.lock_breaker();
        if admission.generation != guard.generation {
            // Admitted before the breaker last changed era: this
            // completion says nothing about the terminal now, and must
            // not cancel a cooldown or clear a probe's in-flight flag.
            return;
        }
        guard.consecutive_failures = 0;
        guard.opened_at = None;
        guard.probe_in_flight = false;
        if admission.probe {
            guard.state = CircuitState::Closed;
            guard.generation = guard.generation.wrapping_add(1);
        }
    }

    /// Record an operation that failed.
    ///
    /// Only a *transient* error (timeout, disconnect, i/o, not-found,
    /// usb, bluetooth) is a communication failure and drives the
    /// breaker towards [`CircuitState::Open`]: in each of those the
    /// terminal never answered. Anything else — protocol, busy,
    /// unsupported, permission — is the
    /// terminal's own answer, which proves the device is reachable, so it
    /// clears the breaker exactly like a business decline does: the caller
    /// sees the device's real error instead of a synthetic timeout, and a
    /// probe that got an answer has done its job.
    fn record_failure(&self, mut admission: Admission, is_transient: bool) {
        admission.settled = true;
        if !is_transient {
            // NOT a no-op: a HalfOpen probe answered with the terminal's
            // own error must close the breaker AND clear the in-flight flag.
            // Returning early here without doing so left `probe_in_flight`
            // stuck true, so every later call failed fast for the life of
            // the process — the register locked out of a terminal that had
            // just proved it was alive (HAL-PROBEWEDGE-01).
            self.record_success(admission);
            return;
        }
        let mut guard = self.lock_breaker();
        if admission.generation != guard.generation {
            // Stale failure from a previous era: counting it could
            // re-open the breaker under its probe or towards a fresh
            // threshold it never belonged to.
            return;
        }
        guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
        if admission.probe || guard.consecutive_failures >= self.config.failure_threshold {
            guard.state = CircuitState::Open;
            guard.opened_at = Some(Instant::now());
            guard.probe_in_flight = false;
            guard.generation = guard.generation.wrapping_add(1);
        }
    }

    fn is_transient(err: &HalError) -> bool {
        // Communication failures, where the terminal never answered.
        // NotFound/Usb/Bluetooth belong here: a terminal that cannot
        // be found or whose transport keeps failing has not proved
        // itself alive, and classifying it as an answer both prevented
        // the breaker ever tripping and reset the failure count.
        matches!(
            err,
            HalError::Timeout(_)
                | HalError::Disconnected
                | HalError::Io(_)
                | HalError::NotFound(_)
                | HalError::Usb(_)
                | HalError::Bluetooth(_)
        )
    }

    /// Reference to the wrapped inner terminal.
    pub fn inner(&self) -> &Arc<dyn EdcTerminal> {
        &self.inner
    }
}

#[async_trait]
impl EdcTerminal for ResilientEdcTerminal {
    async fn status(&self) -> Result<TerminalStatus, HalError> {
        let admission = self.allow_request()?;
        let res =
            match tokio::time::timeout(self.config.timeout_duration, self.inner.status()).await {
                Ok(inner_res) => inner_res,
                Err(_) => Err(HalError::Timeout(
                    self.config.timeout_duration.as_millis() as u32
                )),
            };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn authorize(&self, amount: Money, reference: Option<&str>) -> Result<String, HalError> {
        let admission = self.allow_request()?;
        let res = match tokio::time::timeout(
            self.config.timeout_duration,
            self.inner.authorize(amount, reference),
        )
        .await
        {
            Ok(inner_res) => inner_res,
            Err(_) => Err(HalError::Timeout(
                self.config.timeout_duration.as_millis() as u32
            )),
        };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn capture(&self, transaction_id: &str) -> Result<EdcPaymentResult, HalError> {
        let admission = self.allow_request()?;
        let res = match tokio::time::timeout(
            self.config.timeout_duration,
            self.inner.capture(transaction_id),
        )
        .await
        {
            Ok(inner_res) => inner_res,
            Err(_) => Err(HalError::Timeout(
                self.config.timeout_duration.as_millis() as u32
            )),
        };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn sale(
        &self,
        amount: Money,
        reference: Option<&str>,
    ) -> Result<EdcPaymentResult, HalError> {
        let admission = self.allow_request()?;
        let res = match tokio::time::timeout(
            self.config.timeout_duration,
            self.inner.sale(amount, reference),
        )
        .await
        {
            Ok(inner_res) => inner_res,
            Err(_) => Err(HalError::Timeout(
                self.config.timeout_duration.as_millis() as u32
            )),
        };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn refund(
        &self,
        transaction_id: &str,
        amount: Option<Money>,
    ) -> Result<EdcPaymentResult, HalError> {
        let admission = self.allow_request()?;
        let res = match tokio::time::timeout(
            self.config.timeout_duration,
            self.inner.refund(transaction_id, amount),
        )
        .await
        {
            Ok(inner_res) => inner_res,
            Err(_) => Err(HalError::Timeout(
                self.config.timeout_duration.as_millis() as u32
            )),
        };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn void(&self, transaction_id: &str) -> Result<EdcPaymentResult, HalError> {
        let admission = self.allow_request()?;
        let res = match tokio::time::timeout(
            self.config.timeout_duration,
            self.inner.void(transaction_id),
        )
        .await
        {
            Ok(inner_res) => inner_res,
            Err(_) => Err(HalError::Timeout(
                self.config.timeout_duration.as_millis() as u32
            )),
        };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn settle(&self) -> Result<EdcSettlementResult, HalError> {
        let admission = self.allow_request()?;
        let res =
            match tokio::time::timeout(self.config.timeout_duration, self.inner.settle()).await {
                Ok(inner_res) => inner_res,
                Err(_) => Err(HalError::Timeout(
                    self.config.timeout_duration.as_millis() as u32
                )),
            };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn inquiry(&self, invoice: &str) -> Result<EdcPaymentResult, HalError> {
        let admission = self.allow_request()?;
        let res =
            match tokio::time::timeout(self.config.timeout_duration, self.inner.inquiry(invoice))
                .await
            {
                Ok(inner_res) => inner_res,
                Err(_) => Err(HalError::Timeout(
                    self.config.timeout_duration.as_millis() as u32
                )),
            };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    async fn print_receipt(&self, transaction_id: &str) -> Result<Vec<u8>, HalError> {
        let admission = self.allow_request()?;
        let res = match tokio::time::timeout(
            self.config.timeout_duration,
            self.inner.print_receipt(transaction_id),
        )
        .await
        {
            Ok(inner_res) => inner_res,
            Err(_) => Err(HalError::Timeout(
                self.config.timeout_duration.as_millis() as u32
            )),
        };
        match &res {
            Ok(_) => self.record_success(admission),
            Err(e) => self.record_failure(admission, Self::is_transient(e)),
        }
        res
    }

    fn device_info(&self) -> DeviceInfo {
        self.inner.device_info()
    }
}

#[cfg(test)]
#[path = "resilient_tests.rs"]
mod tests;
