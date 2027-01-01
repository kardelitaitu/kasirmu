use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use foundation::Money;
use kasirmu_hal::types::DeviceInfo;

use super::*;
use crate::error::PaymentError;
use crate::processor::PaymentProcessor;

use crate::types::{PaymentPhase, PaymentReceipt, PaymentRequest, PaymentResult};

type RefundCall = (String, Option<i64>, Option<String>);

struct FlakyMockProcessor {
    call_count: AtomicU32,
    /// Counts for the keyless-parameter methods, which have no key to key on.
    capture_count: AtomicU32,
    void_count: AtomicU32,
    refund_count: AtomicU32,
    receipt_count: AtomicU32,
    /// (transaction_id, amount minor units, key) of every refund attempt.
    refund_calls: std::sync::Mutex<Vec<RefundCall>>,
    /// Receipts refuse Unsupported unless a test opts into a working read.
    receipt_succeeds: bool,
    fail_until_attempt: u32,
    fail_with: PaymentError,
    /// The gateway key each `authorize` call was handed, in order.
    ///
    /// Recorded because §2's rule is about what the DRIVER receives, not about
    /// the decorator's eventual return: two attempts carrying different keys are
    /// two charges that happen to be reported as one operation.
    keys_seen: std::sync::Mutex<Vec<Option<String>>>,
    /// What `sale_is_keyed()` reports — false unless a test asks for a keyed sale.
    sale_is_keyed: bool,
}

impl FlakyMockProcessor {
    fn new(fail_until_attempt: u32, fail_with: PaymentError) -> Self {
        Self {
            call_count: AtomicU32::new(0),
            capture_count: AtomicU32::new(0),
            void_count: AtomicU32::new(0),
            refund_count: AtomicU32::new(0),
            receipt_count: AtomicU32::new(0),
            refund_calls: std::sync::Mutex::new(Vec::new()),
            receipt_succeeds: false,
            fail_until_attempt,
            fail_with,
            keys_seen: std::sync::Mutex::new(Vec::new()),
            sale_is_keyed: false,
        }
    }

    /// Make this driver claim its whole `sale` travels under one gateway key.
    fn with_keyed_sale(mut self) -> Self {
        self.sale_is_keyed = true;
        self
    }

    fn with_receipt_success(mut self) -> Self {
        self.receipt_succeeds = true;
        self
    }

    fn refunds(&self) -> u32 {
        self.refund_count.load(Ordering::SeqCst)
    }

    fn receipts(&self) -> u32 {
        self.receipt_count.load(Ordering::SeqCst)
    }

    fn refund_calls(&self) -> Vec<(String, Option<i64>, Option<String>)> {
        self.refund_calls.lock().expect("mock poisoned").clone()
    }

    fn calls(&self) -> u32 {
        self.call_count.load(Ordering::SeqCst)
    }

    /// How many times `capture` reached the driver.
    fn captures(&self) -> u32 {
        self.capture_count.load(Ordering::SeqCst)
    }

    /// How many times `void` reached the driver.
    fn voids(&self) -> u32 {
        self.void_count.load(Ordering::SeqCst)
    }

    /// The shared failure decision for a method with no key parameter.
    ///
    /// Reuses the same attempt budget as `authorize` so a decorator that retried
    /// `capture` would be visible as extra driver calls rather than as a different
    /// error.
    fn maybe_fail(&self) -> Result<(), PaymentError> {
        let count = self.call_count.fetch_add(1, Ordering::SeqCst) + 1;
        if count > self.fail_until_attempt {
            return Ok(());
        }
        // `PaymentError` is not `Clone`, so the variant is rebuilt exactly as
        // `authorize` above does it — the same conversion, not a second one.
        match &self.fail_with {
            PaymentError::Network(msg) => Err(PaymentError::Network(msg.clone())),
            PaymentError::Timeout(ms) => Err(PaymentError::Timeout(*ms)),
            PaymentError::Declined(msg) => Err(PaymentError::Declined(msg.clone())),
            PaymentError::Expired(msg) => Err(PaymentError::Expired(msg.clone())),
            PaymentError::InvalidAmount(msg) => Err(PaymentError::InvalidAmount(msg.clone())),
            other => Err(PaymentError::Unsupported(other.to_string())),
        }
    }

    /// The gateway key of every `authorize` attempt, in call order.
    fn keys_seen(&self) -> Vec<Option<String>> {
        self.keys_seen.lock().expect("mock poisoned").clone()
    }
    fn usd() -> foundation::Currency {
        "USD".parse().unwrap()
    }
}

#[async_trait]
impl PaymentProcessor for FlakyMockProcessor {
    fn sale_is_keyed(&self) -> bool {
        self.sale_is_keyed
    }

    async fn authorize(&self, request: &PaymentRequest) -> Result<PaymentResult, PaymentError> {
        self.keys_seen
            .lock()
            .expect("mock poisoned")
            .push(request.idempotency_key.clone());
        let count = self.call_count.fetch_add(1, Ordering::SeqCst) + 1;
        if count <= self.fail_until_attempt {
            match &self.fail_with {
                PaymentError::Network(msg) => Err(PaymentError::Network(msg.clone())),
                PaymentError::Timeout(ms) => Err(PaymentError::Timeout(*ms)),
                PaymentError::Declined(msg) => Err(PaymentError::Declined(msg.clone())),
                PaymentError::Expired(msg) => Err(PaymentError::Expired(msg.clone())),
                PaymentError::InvalidAmount(msg) => Err(PaymentError::InvalidAmount(msg.clone())),
                other => Err(PaymentError::Unsupported(other.to_string())),
            }
        } else {
            Ok(PaymentResult {
                success: true,
                phase: PaymentPhase::Confirmed,
                transaction_id: Some("tx_123".into()),
                auth_code: Some("auth_ok".into()),
                amount_charged: Money::from_major(10, Self::usd()).unwrap(),
                message: Some("approved".into()),
            })
        }
    }

    async fn capture(&self, _transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        self.capture_count.fetch_add(1, Ordering::SeqCst);
        self.maybe_fail()?;
        Ok(PaymentResult {
            success: true,
            phase: PaymentPhase::Confirmed,
            transaction_id: Some("tx_123".into()),
            auth_code: None,
            amount_charged: Money::from_major(10, Self::usd()).unwrap(),
            message: Some("captured".into()),
        })
    }

    async fn refund(
        &self,
        transaction_id: &str,
        amount: Option<Money>,
        idempotency_key: Option<&str>,
    ) -> Result<PaymentResult, PaymentError> {
        self.refund_count.fetch_add(1, Ordering::SeqCst);
        self.refund_calls.lock().expect("mock poisoned").push((
            transaction_id.to_string(),
            amount.map(|m| m.minor_units),
            idempotency_key.map(str::to_string),
        ));
        self.maybe_fail()?;
        Ok(PaymentResult {
            success: true,
            phase: PaymentPhase::Confirmed,
            transaction_id: Some("tx_ref".into()),
            auth_code: None,
            amount_charged: Money::from_major(10, Self::usd()).unwrap(),
            message: Some("refunded".into()),
        })
    }

    async fn void(&self, _transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        self.void_count.fetch_add(1, Ordering::SeqCst);
        self.maybe_fail()?;
        Ok(PaymentResult {
            success: true,
            phase: PaymentPhase::Confirmed,
            transaction_id: None,
            auth_code: None,
            amount_charged: Money::zero(Self::usd()),
            message: Some("voided".into()),
        })
    }

    async fn receipt(&self, transaction_id: &str) -> Result<PaymentReceipt, PaymentError> {
        self.receipt_count.fetch_add(1, Ordering::SeqCst);
        if !self.receipt_succeeds {
            return Err(PaymentError::Unsupported("receipt not implemented".into()));
        }
        self.maybe_fail()?;
        Ok(PaymentReceipt {
            transaction_id: transaction_id.to_string(),
            method: crate::types::PaymentMethod::Card,
            amount: Money::from_major(10, Self::usd()).unwrap(),
            timestamp: "2026-12-30T00:00:00Z".into(),
            raw_data: None,
        })
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("Mock", "Flaky", "0000")
    }
}

/// **Amended 2026-09-25 under §2** (`docs/plans/_done/done-plan-payment-resilience-design.md:99`): this test
/// used `idempotency_key: None` and asserted that a transient failure was retried
/// until it succeeded. Under §2 that is not a retry but a **second charge** — the
/// driver mints a fresh gateway key per attempt — so the case it described is now
/// covered by `keyless_money_moving_call_is_not_retried`, which asserts the
/// OPPOSITE outcome. This test keeps its subject (the retry-with-backoff
/// mechanism) by supplying the key that makes a retry legitimate; the keyless half
/// lives in the pair below rather than being deleted, because both halves are the
/// rule.
#[tokio::test]
async fn resilient_processor_retries_transient_error_and_succeeds() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        2, // fails first 2 calls, succeeds on 3rd
        PaymentError::Network("temporary connection drop".into()),
    ));

    let config = ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 1,
        max_backoff_ms: 5,
        failure_threshold: 5,
        cooldown_duration: Duration::from_secs(10),
    };

    let resilient = ResilientProcessor::with_config(flaky.clone(), config);
    let req = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        // §2: a key is what MAKES the retry below legitimate. Without it this
        // same call is single-shot, which `keyless_money_moving_call_is_not_retried`
        // asserts.
        idempotency_key: Some("retry-test-key".into()),
    };

    let res = resilient
        .authorize(&req)
        .await
        .expect("should succeed on retry");
    assert!(res.success);
    assert_eq!(flaky.calls(), 3); // attempt 0 (fail), retry 1 (fail), retry 2 (success)
}

#[tokio::test]
async fn resilient_processor_does_not_retry_terminal_error() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        5,
        PaymentError::Declined("card stolen".into()),
    ));

    let config = ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 1,
        max_backoff_ms: 5,
        failure_threshold: 5,
        cooldown_duration: Duration::from_secs(10),
    };

    let resilient = ResilientProcessor::with_config(flaky.clone(), config);
    let req = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };

    let res = resilient.authorize(&req).await;
    assert!(matches!(res, Err(PaymentError::Declined(_))));
    assert_eq!(flaky.calls(), 1); // no retries for terminal errors
}

#[tokio::test(start_paused = true)]
async fn circuit_breaker_trips_and_fails_fast() {
    let flaky = Arc::new(FlakyMockProcessor::new(100, PaymentError::Timeout(1000)));

    let config = ResilientProcessorConfig {
        max_retries: 1,
        initial_backoff_ms: 1,
        max_backoff_ms: 2,
        // Two failed OPERATIONS trip the breaker. With §2 in force each keyless
        // operation is one call, so this is also a call count of two.
        failure_threshold: 2,
        cooldown_duration: Duration::from_millis(50),
    };

    let resilient = ResilientProcessor::with_config(flaky.clone(), config);
    let req = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };

    // Op 1: ONE call, because §2 makes a keyless money-mover single-shot — the
    // `max_retries: 1` above is deliberately unreachable on this request. That
    // retry/attempt distinction used to be invisible here (the comments claimed
    // "1 try + 1 retry = 2 calls"), which is worth pinning rather than describing:
    // a test whose comments disagree with its arithmetic is the same defect the
    // design doc names at `:177`, a green test that does not test what it says.
    let _ = resilient.authorize(&req).await;
    assert_eq!(
        flaky.calls(),
        1,
        "a keyless charge is forwarded once even with retries configured"
    );
    assert_eq!(resilient.breaker().state().await, CircuitState::Closed);

    // Op 2: one more call -> failure count 2 >= threshold -> trips Open.
    let _ = resilient.authorize(&req).await;
    assert_eq!(resilient.breaker().state().await, CircuitState::Open);
    assert_eq!(flaky.calls(), 2, "one call per operation, two operations");

    let calls_before_open = flaky.calls();

    // Op 3: fails fast without touching inner processor
    let res = resilient.authorize(&req).await;
    assert!(matches!(res, Err(PaymentError::Network(_))));
    assert_eq!(flaky.calls(), calls_before_open);

    // The cooldown elapses on the paused clock, boundary included.
    elapse_cooldown(resilient.breaker(), Duration::from_millis(50)).await;
}

/// Admit one call and settle it as a failure: the shortest honest way
/// to drive the breaker, now that settling presents the admission the
/// call was admitted under. Only for a breaker that will admit (a
/// `HalfOpen` probe settle presents the probe admission itself).
async fn settle_failure(breaker: &CircuitBreaker, is_transient: bool) {
    let admission = breaker
        .allow_request()
        .await
        .expect("the call being settled must first be admitted");
    breaker.record_failure(admission, is_transient).await;
}

/// Admit one call and settle it as a success. See [`settle_failure`].
async fn settle_success(breaker: &CircuitBreaker) {
    let admission = breaker
        .allow_request()
        .await
        .expect("the call being settled must first be admitted");
    breaker.record_success(admission).await;
}

/// Walk a `start_paused` clock across the cooldown boundary exactly:
/// 1 ms short the breaker must still be `Open` and fail fast, at the
/// cooldown it must be `HalfOpen`. The real-time sleeps this replaced
/// (30 ms for a 20 ms cooldown) could not see a halved cooldown or a
/// `>`-for-`>=` boundary slip, and flaked whenever the scheduler
/// stole the 10 ms margin.
async fn elapse_cooldown(breaker: &CircuitBreaker, cooldown: Duration) {
    tokio::time::advance(cooldown - Duration::from_millis(1)).await;
    assert_eq!(
        breaker.state().await,
        CircuitState::Open,
        "1 ms before the cooldown elapses the breaker must still be Open"
    );
    assert!(
        breaker.allow_request().await.is_err(),
        "1 ms before the cooldown elapses callers must still fail fast"
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(
        breaker.state().await,
        CircuitState::HalfOpen,
        "at exactly the cooldown the breaker must be HalfOpen"
    );
}

// ── §5: half-open must admit exactly ONE probe ────────────────────────

/// During `HalfOpen`, exactly one caller is admitted; the rest fail fast.
///
/// **Red-first, per the design doc's §8 row *"concurrent callers during
/// `HalfOpen`: exactly one probe"*** (`docs/plans/_done/done-plan-payment-resilience-design.md:220`),
/// which the doc marks as **failing today**.
///
/// **The defect this pins.** `CircuitBreaker::allow_request` returns `Ok(())` for
/// BOTH `Closed` and `HalfOpen`, and the `Open` -> `HalfOpen` transition happens
/// inside `state()` on a time check. So the moment `cooldown_duration` elapses,
/// EVERY concurrent caller is admitted as a trial. On a POS during a lunch rush
/// that is a thundering herd against a gateway that has just come back — the
/// classic way a half-open breaker turns one outage into two.
///
/// **Why the existing test cannot see it.** `circuit_breaker_trips_and_fails_fast`
/// drives the breaker strictly sequentially, and a sequential driver cannot
/// observe a concurrency defect. It is green today and would stay green with the
/// fix reverted — the same green-but-blind shape R20 found in the Tools parity
/// test, which the design doc calls out at `:177`.
///
/// Asserted on `allow_request` rather than through a processor, because the probe
/// RULE lives in the breaker: routing this through a decorator would also need a
/// gate to hold the probe open, and a test that fails for a helper's reason is
/// not a test of the rule.
#[tokio::test(start_paused = true)]
async fn half_open_admits_exactly_one_probe() {
    let breaker = CircuitBreaker::new(1, Duration::from_millis(20));

    // Trip it: one transient failure at threshold 1 opens the breaker.
    settle_failure(&breaker, true).await;
    assert_eq!(breaker.state().await, CircuitState::Open);
    assert!(
        breaker.allow_request().await.is_err(),
        "an OPEN breaker must fail fast"
    );

    // Cooldown elapses -> HalfOpen.
    elapse_cooldown(&breaker, Duration::from_millis(20)).await;

    // The first caller takes the probe and HOLDS its admission: dropping
    // it would release the slot for a replacement probe.
    let _probe = breaker
        .allow_request()
        .await
        .expect("the probe caller must be admitted");

    // Every subsequent caller, while that probe is unresolved, must fail fast.
    let mut admitted = 0;
    for _ in 0..19 {
        if breaker.allow_request().await.is_ok() {
            admitted += 1;
        }
    }
    assert_eq!(
        admitted, 0,
        "{admitted} extra callers were admitted during HalfOpen: a half-open breaker that admits every concurrent caller is the thundering herd §5 exists to prevent"
    );
}

/// A NON-transient probe outcome must not wedge the breaker (CB-01).
///
/// A non-transient settle returns early on purpose — a declined card is not
/// gateway ill-health and must not move the breaker — but the early return also
/// skipped settling the `HalfOpen` probe. So the probe stayed in flight with
/// `probe_in_flight = true` and the state stayed `HalfOpen` forever: every later
/// caller took the "a probe is already in flight, fail fast" arm, and nothing
/// could ever clear it because only `record_success` did, and no request could
/// run to produce one. One declined trial payment after an outage therefore
/// killed the payment path until the process restarted.
///
/// The assertion walks two cooldowns, because "it recovers on the next cycle"
/// is exactly the difference between a wedged breaker and a slow one.
#[tokio::test(start_paused = true)]
async fn a_non_transient_probe_outcome_does_not_wedge_the_breaker() {
    let breaker = CircuitBreaker::new(1, Duration::from_millis(20));

    // Trip it, then let the cooldown elapse so the breaker is HalfOpen.
    settle_failure(&breaker, true).await;
    elapse_cooldown(&breaker, Duration::from_millis(20)).await;

    // The probe is admitted and then comes back as a card decline.
    let probe = breaker
        .allow_request()
        .await
        .expect("the probe caller must be admitted");
    breaker.record_failure(probe, false).await;

    // The decline must not move the breaker — it stays HalfOpen, not Closed —
    // but the probe it settled must be released so the next caller can take it.
    assert_eq!(
        breaker.state().await,
        CircuitState::HalfOpen,
        "a card decline is not gateway ill-health, so it must not close the breaker"
    );
    let second_probe = breaker.allow_request().await.expect(
        "the probe was settled by the decline, so the next caller must be admitted rather than told a probe is still in flight",
    );

    // And it keeps working: a second decline settles a second probe.
    breaker.record_failure(second_probe, false).await;
    let _third_probe = breaker
        .allow_request()
        .await
        .expect("the breaker must not accumulate wedged probes across cycles");
}

/// CB-01 end to end: a declined trial payment must not stop the next sale.
///
/// The breaker-level test above pins the rule; this one pins that the rule
/// reaches the path a cashier actually takes. The sequence is the one that
/// wedged a real terminal: the gateway blips (the breaker opens), the cooldown
/// elapses, the next card is DECLINED, and then the customer after that pays.
/// Before the fix the second `authorize` never reached the driver at all — it
/// failed fast with "circuit breaker is half-open with a probe in flight", so
/// the gateway was unusable until the process restarted.
#[tokio::test(start_paused = true)]
async fn a_declined_trial_payment_does_not_stop_the_next_sale() {
    let breaker = Arc::new(CircuitBreaker::new(1, Duration::from_millis(20)));
    let inner = Arc::new(FlakyMockProcessor::new(
        1,
        PaymentError::Declined("card declined".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: 0,
        initial_backoff_ms: 1,
        max_backoff_ms: 1,
        failure_threshold: 1,
        cooldown_duration: Duration::from_millis(20),
    };
    let processor =
        ResilientProcessor::with_shared_breaker(inner.clone(), config, Arc::clone(&breaker));

    // The gateway blips: one transient failure at threshold 1 opens the breaker.
    settle_failure(&breaker, true).await;
    elapse_cooldown(&breaker, Duration::from_millis(20)).await;

    // The trial payment is a decline. It must reach the driver exactly once,
    // and the decline must surface unchanged rather than as a breaker error.
    let declined = processor.authorize(&keyed_request()).await;
    assert!(
        matches!(declined, Err(PaymentError::Declined(_))),
        "the decline must surface unchanged"
    );
    assert_eq!(inner.calls(), 1, "the trial reached the driver once");

    // ...and the sale after it must still be able to pay.
    let paid = processor.authorize(&keyed_request()).await;
    assert!(
        paid.is_ok(),
        "the next sale must reach the gateway, not fail fast on a probe that already settled"
    );
    assert_eq!(inner.calls(), 2, "the second sale reached the driver");
}

/// A probe whose future is CANCELLED must not wedge the breaker half-open.
///
/// Twin of the HAL EDC breaker fix: admission claims the single HalfOpen
/// probe slot, and only `record_success` / `record_failure` released it.
/// If the probe caller is cancelled mid-operation (task abort, an outer
/// timeout, a UI cancel) neither record runs, so `probe_in_flight` stayed
/// set and every later payment failed fast for the life of the process,
/// even though the cancelled probe produced no evidence about the gateway.
/// The next caller must become the replacement probe instead.
struct HangingProbeProcessor {
    calls: AtomicU32,
    entered: tokio::sync::Notify,
}

#[async_trait]
impl PaymentProcessor for HangingProbeProcessor {
    async fn authorize(&self, _request: &PaymentRequest) -> Result<PaymentResult, PaymentError> {
        let count = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if count == 1 {
            // The probe hangs inside the gateway call until cancelled.
            self.entered.notify_one();
            std::future::pending::<()>().await;
        }
        Ok(PaymentResult {
            success: true,
            phase: PaymentPhase::Confirmed,
            transaction_id: Some("tx_after_cancel".into()),
            auth_code: Some("auth_ok".into()),
            amount_charged: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
            message: Some("approved".into()),
        })
    }

    async fn capture(&self, _transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        Err(PaymentError::Unsupported("capture not implemented".into()))
    }

    async fn refund(
        &self,
        _transaction_id: &str,
        _amount: Option<Money>,
        _idempotency_key: Option<&str>,
    ) -> Result<PaymentResult, PaymentError> {
        Err(PaymentError::Unsupported("refund not implemented".into()))
    }

    async fn void(&self, _transaction_id: &str) -> Result<PaymentResult, PaymentError> {
        Err(PaymentError::Unsupported("void not implemented".into()))
    }

    async fn receipt(&self, _transaction_id: &str) -> Result<PaymentReceipt, PaymentError> {
        Err(PaymentError::Unsupported("receipt not implemented".into()))
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("Mock", "HangingProbe", "0000")
    }
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_probe_does_not_wedge_the_breaker_half_open() {
    let breaker = Arc::new(CircuitBreaker::new(1, Duration::from_millis(20)));
    let inner = Arc::new(HangingProbeProcessor {
        calls: AtomicU32::new(0),
        entered: tokio::sync::Notify::new(),
    });
    let config = ResilientProcessorConfig {
        max_retries: 0,
        initial_backoff_ms: 1,
        max_backoff_ms: 1,
        failure_threshold: 1,
        cooldown_duration: Duration::from_millis(20),
    };
    let processor = Arc::new(ResilientProcessor::with_shared_breaker(
        inner.clone(),
        config,
        Arc::clone(&breaker),
    ));

    // Trip the breaker, let the cooldown elapse: HalfOpen, probe unclaimed.
    settle_failure(&breaker, true).await;
    elapse_cooldown(&breaker, Duration::from_millis(20)).await;

    // The probe is admitted and hangs inside the gateway call.
    let probe_processor = Arc::clone(&processor);
    let probe = tokio::spawn(async move { probe_processor.authorize(&keyed_request()).await });
    inner.entered.notified().await;

    // While it hangs, exactly-one-probe still holds: the next caller fails
    // fast and never reaches the driver.
    let refused = processor.authorize(&keyed_request()).await;
    assert!(
        matches!(refused, Err(PaymentError::Network(_))),
        "a second caller must fail fast while the probe is in flight: {refused:?}"
    );
    assert_eq!(inner.calls.load(Ordering::SeqCst), 1);

    // Cancel the probe mid-flight: no outcome is ever recorded for it.
    probe.abort();
    let cancelled = probe
        .await
        .expect_err("the aborted probe must not complete");
    assert!(cancelled.is_cancelled());

    // The cancelled probe recorded no evidence, so the next caller becomes
    // the replacement probe, reaches the gateway, and closes the breaker.
    let paid = processor.authorize(&keyed_request()).await;
    assert!(
        paid.is_ok(),
        "the next sale must become the replacement probe, not fail fast on a cancelled one: {paid:?}"
    );
    assert_eq!(inner.calls.load(Ordering::SeqCst), 2);
    assert_eq!(breaker.state().await, CircuitState::Closed);
}

/// A settled probe must not release its replacement.
///
/// Companion to the cancelled-probe test: settling consumes the
/// admission, so a probe settled by a decline keeps no power over the
/// slot once a replacement has claimed it — and the epoch check covers
/// the settled admission's own drop racing the replacement's claim.
/// Without either, that late drop would clear `probe_in_flight` under
/// the live replacement and admit a second concurrent probe.
#[tokio::test(start_paused = true)]
async fn a_settled_probe_does_not_release_the_replacement_probe() {
    let breaker = CircuitBreaker::new(1, Duration::from_millis(20));
    settle_failure(&breaker, true).await;
    elapse_cooldown(&breaker, Duration::from_millis(20)).await;

    // First probe settles as a decline, releasing the slot for a replacement.
    let first = breaker
        .allow_request()
        .await
        .expect("the first probe is admitted");
    breaker.record_failure(first, false).await;
    let replacement = breaker
        .allow_request()
        .await
        .expect("the replacement probe is admitted");

    // The replacement holds the slot alone.
    assert!(
        breaker.allow_request().await.is_err(),
        "a settled probe must not admit a second concurrent probe"
    );

    // Dropping the live replacement (its caller cancelled) releases it.
    drop(replacement);
    let _next = breaker
        .allow_request()
        .await
        .expect("a cancelled replacement probe releases the slot");
}

/// The probe's OUTCOME settles the breaker, and it settles it once.
///
/// Companion to the test above: admitting exactly one probe is only half the rule.
/// A success must close the breaker (traffic resumes) and a failure must re-open it
/// (traffic keeps failing fast), and after either the next cooldown admits a fresh
/// probe. Without this, a fix could satisfy "one probe" by never letting traffic
/// through again — which is an outage that reports itself as protection.
#[tokio::test(start_paused = true)]
async fn probe_success_closes_and_probe_failure_reopens() {
    // Success path.
    let success = CircuitBreaker::new(1, Duration::from_millis(20));
    settle_failure(&success, true).await;
    elapse_cooldown(&success, Duration::from_millis(20)).await;
    let probe = success
        .allow_request()
        .await
        .expect("the probe is admitted");
    success.record_success(probe).await;
    assert_eq!(success.state().await, CircuitState::Closed);
    assert!(
        success.allow_request().await.is_ok(),
        "a closed breaker admits traffic normally"
    );

    // Failure path: the probe fails, so the breaker re-opens and does NOT
    // immediately hand out another probe.
    let failed = CircuitBreaker::new(1, Duration::from_millis(20));
    settle_failure(&failed, true).await;
    elapse_cooldown(&failed, Duration::from_millis(20)).await;
    let probe = failed.allow_request().await.expect("the probe is admitted");
    failed.record_failure(probe, true).await;
    assert_eq!(failed.state().await, CircuitState::Open);
    assert!(
        failed.allow_request().await.is_err(),
        "a failed probe must re-open the breaker rather than admit more callers"
    );
}
/// A STALE completion must not settle the breaker under a live probe.
///
/// Residual from the cancelled-probe fix: admission was epoch-identified
/// for the DROP path, but `record_success` / `record_failure` carried no
/// admission identity at all. A slow call admitted while `Closed` can
/// finish after other failures opened the breaker, the cooldown elapsed,
/// and a `HalfOpen` probe was admitted — and its anonymous settle then
/// closed the breaker (herd admitted behind the still-running probe),
/// released the probe slot on a decline (a second concurrent probe), or
/// re-opened the breaker under the probe on a transient failure. The
/// HAL EDC twin already generation-guards completions; the payment
/// breaker must too: only the probe's own outcome settles `HalfOpen`,
/// and a completion from before the breaker opened is stale evidence
/// about a previous era.
///
/// Zero cooldown makes `Open` -> `HalfOpen` immediate on the next
/// admission, so the sequence is deterministic with no sleeps.
#[tokio::test]
async fn a_stale_success_does_not_close_the_breaker_under_a_live_probe() {
    let breaker = CircuitBreaker::new(1, Duration::ZERO);

    // Admitted while Closed; this call is slow and finishes last.
    let stale = breaker
        .allow_request()
        .await
        .expect("closed breaker admits the slow call");
    // Another call fails transiently and opens the breaker; the zero
    // cooldown elapses at once and the next caller takes the probe.
    settle_failure(&breaker, true).await;
    let probe = breaker
        .allow_request()
        .await
        .expect("the probe is admitted after the cooldown");
    assert_eq!(breaker.state().await, CircuitState::HalfOpen);

    // The stale Closed-era call finally succeeds. That success predates
    // the outage: it must neither close the breaker nor release the
    // probe slot while the probe is still running.
    breaker.record_success(stale).await;
    assert_eq!(
        breaker.state().await,
        CircuitState::HalfOpen,
        "a stale success must not close the breaker under its live probe"
    );
    assert!(
        breaker.allow_request().await.is_err(),
        "the probe still owns the slot: no herd behind a stale success"
    );

    // The probe's own success is the one that closes the breaker.
    breaker.record_success(probe).await;
    assert_eq!(breaker.state().await, CircuitState::Closed);
}

#[tokio::test]
async fn a_stale_decline_does_not_release_the_live_probe() {
    let breaker = CircuitBreaker::new(1, Duration::ZERO);

    let stale = breaker
        .allow_request()
        .await
        .expect("closed breaker admits the slow call");
    settle_failure(&breaker, true).await;
    let probe = breaker
        .allow_request()
        .await
        .expect("the probe is admitted after the cooldown");

    // The stale call comes back declined. A decline settles only the
    // probe it was the outcome of; this one was not the probe, so the
    // live probe must keep its slot.
    breaker.record_failure(stale, false).await;
    assert_eq!(breaker.state().await, CircuitState::HalfOpen);
    assert!(
        breaker.allow_request().await.is_err(),
        "a stale decline must not admit a second concurrent probe"
    );

    // The probe's own decline is the one that releases the slot.
    breaker.record_failure(probe, false).await;
    let _next_probe = breaker
        .allow_request()
        .await
        .expect("the probe decline releases the slot for the next caller");
}

#[tokio::test]
async fn a_stale_transient_failure_does_not_reopen_the_breaker_under_a_live_probe() {
    let breaker = CircuitBreaker::new(1, Duration::ZERO);

    let stale = breaker
        .allow_request()
        .await
        .expect("closed breaker admits the slow call");
    settle_failure(&breaker, true).await;
    let probe = breaker
        .allow_request()
        .await
        .expect("the probe is admitted after the cooldown");

    // The stale call fails transiently. It belongs to the era before
    // the breaker opened, so it must not re-open the breaker under
    // the probe that is testing recovery right now.
    breaker.record_failure(stale, true).await;
    assert_eq!(
        breaker.state().await,
        CircuitState::HalfOpen,
        "a stale transient failure must not re-open the breaker under its live probe"
    );
    assert!(
        breaker.allow_request().await.is_err(),
        "the probe still owns the slot after a stale failure"
    );

    // The probe's own outcome still settles the breaker.
    breaker.record_success(probe).await;
    assert_eq!(breaker.state().await, CircuitState::Closed);
}

#[tokio::test(start_paused = true)]
async fn a_stale_success_does_not_close_an_open_breaker_early() {
    // The breaker must stay Open until its cooldown elapses, no matter
    // what a call admitted before the outage reports — and the stale
    // settle must not clear `opened_at` either, or the cooldown could
    // never elapse and Open would wedge instead.
    let breaker = CircuitBreaker::new(1, Duration::from_millis(50));

    let stale = breaker
        .allow_request()
        .await
        .expect("closed breaker admits the slow call");
    settle_failure(&breaker, true).await;
    assert_eq!(breaker.state().await, CircuitState::Open);

    breaker.record_success(stale).await;
    assert_eq!(
        breaker.state().await,
        CircuitState::Open,
        "a stale success must not cancel the cooldown"
    );
    assert!(
        breaker.allow_request().await.is_err(),
        "an open breaker keeps failing fast until its cooldown elapses"
    );

    // The cooldown still elapses on schedule and admits the probe.
    elapse_cooldown(&breaker, Duration::from_millis(50)).await;
    let _probe = breaker
        .allow_request()
        .await
        .expect("the probe is admitted once the cooldown elapses");
}

// ── §2: retry is only safe behind a gateway key ────────────────────────

/// A KEYLESS money-moving call is forwarded ONCE and the error surfaced.
///
/// **Red-first, per the design doc's §8 row **"a keyless money-moving call is
/// not retried"** (`docs/plans/_done/done-plan-payment-resilience-design.md:262`), which
/// the doc marks **failing today**. The rule the doc states at `:99`:
///
/// > `ResilientProcessor` may retry a money-moving operation **only when that
/// > operation carries a caller-supplied gateway key**. With no key it forwards
/// > the call **once** and surfaces the error unchanged.
///
/// **Why the current behaviour is not a retry.** A `Transient` error is by
/// definition the class where the request *may have reached the gateway* — a
/// timeout, a dropped connection, a 502 after the gateway committed. With no key
/// the driver mints a fresh one per call (`drivers/qris.rs:336-343`,
/// `drivers/square.rs:437-445`), so the second attempt is a **second charge**, not a
/// repeat of the first. `processor.rs:78-80` names this in its own words.
///
/// The count is the assertion, not just the failure: a test that only checked the
/// eventual `Err` would pass on a decorator that charged twice and then reported
/// the second failure.
#[tokio::test]
async fn keyless_money_moving_call_is_not_retried() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        5,
        PaymentError::Network("connection dropped mid-charge".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 1,
        max_backoff_ms: 5,
        failure_threshold: 5,
        cooldown_duration: Duration::from_secs(10),
    };
    let resilient = ResilientProcessor::with_config(flaky.clone(), config);
    let req = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };

    let res = resilient.authorize(&req).await;
    assert!(matches!(res, Err(PaymentError::Network(_))));
    assert_eq!(
        flaky.calls(),
        1,
        "a keyless charge must be forwarded exactly once: retrying it mints a second gateway key and therefore a second charge"
    );
}

/// The SAME call WITH a key IS retried, and the driver sees one key both times.
///
/// The pair to the test above: the rule is conditional, not "never retry". Pinned
/// on the KEY the driver received rather than on the outcome, which is the
/// convention the doc asks for at `:226` — *"the retry test must assert that the
/// driver received the same key twice, not merely that the call eventually
/// succeeded. A test that only checks the outcome passes on a double charge that
/// happens to return `Ok`."*
#[tokio::test]
async fn keyed_call_is_retried_and_the_driver_sees_one_key() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        1,
        PaymentError::Network("transient".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 1,
        max_backoff_ms: 5,
        failure_threshold: 5,
        cooldown_duration: Duration::from_secs(10),
    };
    let resilient = ResilientProcessor::with_config(flaky.clone(), config);
    let req = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: Some("charge-key-1".into()),
    };

    let res = resilient
        .authorize(&req)
        .await
        .expect("a keyed transient failure is safe to retry");
    assert!(res.success);
    assert_eq!(flaky.calls(), 2, "one failure, one successful retry");
    assert_eq!(
        flaky.keys_seen(),
        vec![Some("charge-key-1".to_string()); 2],
        "both attempts must carry the SAME gateway key, or the retry is a second charge"
    );
}

// ── §8 row 3: capture and void are single-shot ────────────────────────

/// `capture` reaches the driver exactly ONCE even on a transient failure.
///
/// **Red-first, per the design doc's §8 row *"`capture`/`void` are single-shot"***
/// (`docs/plans/_done/done-plan-payment-resilience-design.md:265`), marked **failing
/// today**.
///
/// `capture` takes a bare `transaction_id` and has **no key parameter**, so a
/// retry after a timeout has nothing the gateway could dedupe on — it would
/// capture the same authorisation twice. The doc names this consequence at `:117`
/// and calls the resulting behaviour change a REDUCTION rather than an
/// improvement, which is why it is worth an assertion instead of a comment.
///
/// The count is the evidence: a test asserting only `is_err()` would pass on a
/// decorator that captured twice and reported the second failure.
#[tokio::test]
async fn capture_is_single_shot_even_on_a_transient_failure() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        5,
        PaymentError::Network("connection dropped mid-capture".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 1,
        max_backoff_ms: 5,
        failure_threshold: 5,
        cooldown_duration: Duration::from_secs(10),
    };
    let resilient = ResilientProcessor::with_config(flaky.clone(), config);

    let res = resilient.capture("tx_123").await;
    assert!(matches!(res, Err(PaymentError::Network(_))));
    assert_eq!(
        flaky.captures(),
        1,
        "a keyless capture must not be retried: a second attempt can double-capture"
    );
}

/// `void` likewise reaches the driver exactly once.
///
/// The companion to the capture case, and separate because they are separate
/// methods with separate call sites: a fix applied to one is not evidence about
/// the other, and this is the pair that would catch a future edit routing one of
/// them back through the retry budget.
#[tokio::test]
async fn void_is_single_shot_even_on_a_transient_failure() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        5,
        PaymentError::Network("connection dropped mid-void".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 1,
        max_backoff_ms: 5,
        failure_threshold: 5,
        cooldown_duration: Duration::from_secs(10),
    };
    let resilient = ResilientProcessor::with_config(flaky.clone(), config);

    let res = resilient.void("tx_123").await;
    assert!(matches!(res, Err(PaymentError::Network(_))));
    assert_eq!(
        flaky.voids(),
        1,
        "a keyless void must not be retried: a second attempt can re-void a settled sale"
    );
}

// ── §8 row 5: two decorators over one gateway share one breaker ────────

/// Two decorators built with one breaker TRIP TOGETHER.
///
/// **Red-first, per the design doc's §8 row *"two decorators over one gateway
/// share one breaker"*** (`docs/plans/_done/done-plan-payment-resilience-design.md:266`),
/// marked **failing today** — `with_config` built its own, so the doc's §4 says the
/// API "actively prevents the right design" (`:161`). `with_shared_breaker` is that
/// seam.
///
/// **Why the sharing is the requirement and not a convenience.** A breaker is a
/// statement about ONE gateway's health. If two decorators fronting the same
/// gateway keep private counters, each needs `failure_threshold` failures before
/// either fails fast — so a gateway that is genuinely down takes twice as long to
/// stop being hammered, and the second decorator keeps sending traffic into a
/// known-bad endpoint. The threshold stops meaning what §4 says it means.
///
/// Asserted from the OUTSIDE, through the public `breaker()` handle: a test that
/// reached into private state would still pass if the two decorators shared a
/// counter but not the state machine the callers consult.
#[tokio::test]
async fn two_decorators_over_one_gateway_share_one_breaker() {
    let config = ResilientProcessorConfig {
        max_retries: 0,
        initial_backoff_ms: 1,
        max_backoff_ms: 2,
        failure_threshold: 2,
        cooldown_duration: Duration::from_secs(10),
    };
    let shared = Arc::new(CircuitBreaker::new(
        config.failure_threshold,
        config.cooldown_duration,
    ));

    let a = ResilientProcessor::with_shared_breaker(
        Arc::new(FlakyMockProcessor::new(100, PaymentError::Timeout(1))),
        config.clone(),
        shared.clone(),
    );
    let b = ResilientProcessor::with_shared_breaker(
        Arc::new(FlakyMockProcessor::new(100, PaymentError::Timeout(1))),
        config,
        shared.clone(),
    );

    let req = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: Some("shared-key".into()),
    };

    // One failure each — two in total, which is the SHARED threshold.
    let _ = a.authorize(&req).await;
    assert_eq!(
        a.breaker().state().await,
        CircuitState::Closed,
        "one failure is below the shared threshold"
    );
    let _ = b.authorize(&req).await;

    // Both now see Open: B's failure carried A over the line, which can only
    // happen if the counter is shared.
    assert_eq!(
        a.breaker().state().await,
        CircuitState::Open,
        "A must observe the failure B contributed — a private breaker would still read Closed"
    );
    assert_eq!(b.breaker().state().await, CircuitState::Open);
}

/// The counter-evidence: decorators built the ordinary way do NOT share.
///
/// Without this, the test above could pass on an implementation that made every
/// breaker global — which would be worse than the defect, because then ONE
/// tenant's revoked credential would fail fast for every tenant on the platform
/// (the exact scenario §4 is written to prevent). Pinning the isolation half keeps
/// the sharing a deliberate opt-in.
#[tokio::test]
async fn separately_built_decorators_do_not_share_a_breaker() {
    let config = ResilientProcessorConfig {
        max_retries: 0,
        initial_backoff_ms: 1,
        max_backoff_ms: 2,
        failure_threshold: 2,
        cooldown_duration: Duration::from_secs(10),
    };
    let a = ResilientProcessor::with_config(
        Arc::new(FlakyMockProcessor::new(100, PaymentError::Timeout(1))),
        config.clone(),
    );
    let b = ResilientProcessor::with_config(
        Arc::new(FlakyMockProcessor::new(100, PaymentError::Timeout(1))),
        config,
    );

    let req = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: Some("isolated-key".into()),
    };

    let _ = a.authorize(&req).await;
    let _ = b.authorize(&req).await;
    assert_eq!(
        a.breaker().state().await,
        CircuitState::Closed,
        "each decorator counts its own failures: one each is below a threshold of two"
    );
    assert_eq!(b.breaker().state().await, CircuitState::Closed);
}

// ── The two §2 rules must agree end to end ─────────────────────────────

/// A DERIVED key is retryable, and a blank one is not — the composition.
///
/// **Why this test exists.** §2's rule is enforced in two places that were written
/// at different times: `policy_for_key` here decides retryability from the key the
/// request carries, and `payment_api.rs` decides what key a charge carries at all
/// (deriving `qris-{tenant}-{sale_id}` when the caller sends none OR a blank).
/// Each is tested alone. Nothing tested them **together**, and the failure mode if
/// they disagree is silent: a key the API derives but this file classifies as
/// blank would be single-shot (losing a safe retry), and a blank the API forwards
/// while this file classified it as keyed would be retried (a second charge).
///
/// The derived shape is reproduced literally from `payment_api.rs` rather than
/// imported, because the two crates are separate and the point is the SHAPE the
/// derivation produces. If the format changes there without changing here, this
/// test is what says so.
#[test]
fn a_derived_gateway_key_is_retryable_and_a_blank_one_is_not() {
    // The shape `payment_api.rs` builds: `qris-{tenant}-{sale_id}`.
    let derived = format!("qris-{}-{}", "tenant-A", "sale-1");
    assert_eq!(
        policy_for_key(Some(&derived)),
        RetryPolicy::Keyed,
        "a key the charge endpoint DERIVES must be retryable, or the derivation buys nothing"
    );
    // And the caller's own key, which the endpoint prefers when non-blank.
    assert_eq!(policy_for_key(Some("caller-key")), RetryPolicy::Keyed);
    // The three ways a key can be absent, all single-shot.
    assert_eq!(policy_for_key(None), RetryPolicy::SingleShot);
    assert_eq!(policy_for_key(Some("")), RetryPolicy::SingleShot);
    assert_eq!(
        policy_for_key(Some("   ")),
        RetryPolicy::SingleShot,
        "whitespace is absent: the driver sanitises it to an empty order_id"
    );
    // The derived shape is never blank, which is the property the pair relies on.
    assert_ne!(derived.trim(), "");
}

// ── O-M45: full jitter + a clamped retry budget ───────────────────────

/// Build a keyed `authorize` request, stored in one place so the O-M45 tests
/// differ only in what they are pinning.
fn keyed_request() -> PaymentRequest {
    PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: Some("jitter-test-key".into()),
    }
}

/// The jitter sequence a test installs: records each bound it is handed into
/// `bounds`, and answers from `draws` in order.
///
/// A closure with shared `Arc` state rather than a fixed table so the test can
/// ALSO assert the window the production loop computed for each attempt — the
/// exponential schedule — not just the sleep it ended up with. Without that, a
/// broken window (say, no doubling) would still pass a test that only fed back
/// a canned draw.
fn scripted_jitter(draws: Vec<u64>, bounds: Arc<std::sync::Mutex<Vec<u64>>>) -> JitterFn {
    // `JitterFn` is a `Fn` (the retry loop may call it from any attempt), so the
    // script queue needs interior mutability to hand out draws one by one.
    let queue: std::sync::Mutex<std::collections::VecDeque<u64>> =
        std::sync::Mutex::new(draws.into());
    Box::new(move |bound| {
        bounds.lock().expect("bounds poisoned").push(bound);
        let draw = queue
            .lock()
            .expect("queue poisoned")
            .pop_front()
            .expect("jitter asked for more draws than the test scripted");
        // The contract `with_jitter` documents: a draw is a point inside
        // `[0, bound]`. Asserted here, in the seam, so every test below inherits
        // it rather than restating it.
        assert!(
            draw <= bound,
            "scripted draw {draw} exceeds the window {bound} the loop derived"
        );
        draw
    })
}

/// The jitter WINDOW keeps growing past the cap while the SLEEP is capped.
///
/// **This is the assertion that distinguishes the correct implementation from
/// the broken one.** An earlier draft capped the window before drawing
/// (`min(max_backoff, initial * 2^(n-1))` passed to the source) and asserted
/// `bounds == vec![100, 200, 300]`. That passed under BOTH theories: 300 is
/// exactly what `min(400, 300)` predicts AND what a frozen window predicts, so
/// it pinned nothing.
///
/// The source here returns its bound unchanged, so the two theories diverge in
/// the OUTCOMES as well as the bounds. With `initial = 100`, `max = 300` and
/// `max_retries = 3` (so three retries, exponential exponents 0, 1, 2):
///
/// * **cap the window (broken):** the source sees 100, 200, 300 — the third
///   attempt's 400 has already been cut to 300, so the doubling is invisible —
///   and the sleeps are 100, 200, 300.
/// * **cap the result (correct):** the source sees the UNCAPPED exponential
///   100, 200, 400, and the sleeps are 100, 200, 300.
///
/// The BOUNDS are asserted against the uncapped vector, which is the assertion
/// the broken version cannot satisfy; the SLEEP SUM is asserted separately so a
/// regression that forgot to cap at all (total 700 ms) fails on the ceiling.
///
/// The attempt count is unchanged by any of it: 4 calls for `max_retries: 3`,
/// the same arithmetic the existing retry test asserts. Time is `start_paused`,
/// so the exact sleeps are observable through the tokio clock and the test
/// finishes in microseconds.
#[tokio::test(start_paused = true)]
async fn jitter_window_grows_past_the_cap_while_the_sleep_is_capped() {
    let bounds = Arc::new(std::sync::Mutex::new(Vec::new()));
    // Echo the bound back: the draw IS the window, so any capping of the window
    // becomes visible in the bounds vector the loop handed over.
    let seen = Arc::clone(&bounds);
    let jitter: JitterFn = Box::new(move |bound| {
        seen.lock().expect("bounds poisoned").push(bound);
        bound
    });

    let flaky = Arc::new(FlakyMockProcessor::new(
        100,
        PaymentError::Network("gateway hiccup".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 100,
        max_backoff_ms: 300,
        failure_threshold: 100,
        cooldown_duration: Duration::from_secs(10),
    };
    let resilient = ResilientProcessor::with_config(flaky.clone(), config).with_jitter(jitter);

    let started = tokio::time::Instant::now();
    let res = resilient.authorize(&keyed_request()).await;
    let slept = started.elapsed();

    assert!(matches!(res, Err(PaymentError::Network(_))));
    assert_eq!(
        flaky.calls(),
        4,
        "one attempt plus three retries: jitter must not change the attempt count"
    );
    assert_eq!(
        *bounds.lock().unwrap(),
        vec![100, 200, 400],
        "the source must receive the UNCAPPED exponential window, so the doubling stays visible past \
         max_backoff_ms. A capped window would read 100, 200, 300 here: a fixed-width window with \
         jitter, not exponential backoff"
    );
    assert_eq!(
        slept,
        Duration::from_millis(100 + 200 + 300),
        "the sleeps ARE capped at the ceiling (100 + 200 + 300 = 600 ms); without the cap the sum \
         would be 700 ms"
    );
}

/// Jitter can never push a sleep past `max_backoff_ms`, even when the jitter
/// source returns an out-of-range draw.
///
/// The source is caller-supplied (`with_jitter` is public), so the loop clamps
/// whatever comes back rather than trusting it. The source here ignores its
/// bound and returns `u64::MAX`. Because the cap is applied to the RESULT, both
/// sleeps land exactly on the ceiling of 120 ms, for a total of 240 ms — the
/// sharpest form of the property: a source with no bound of its own still cannot
/// make a retry wait longer than `max_backoff_ms`.
#[tokio::test(start_paused = true)]
async fn jitter_cannot_exceed_the_configured_ceiling() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        100,
        PaymentError::Network("gateway hiccup".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: 2,
        initial_backoff_ms: 50,
        max_backoff_ms: 120,
        failure_threshold: 100,
        cooldown_duration: Duration::from_secs(10),
    };
    // A deliberately misbehaving source: it ignores its bound entirely.
    let resilient =
        ResilientProcessor::with_config(flaky.clone(), config).with_jitter(Box::new(|_| u64::MAX));

    let started = tokio::time::Instant::now();
    let res = resilient.authorize(&keyed_request()).await;
    let slept = started.elapsed();

    assert!(matches!(res, Err(PaymentError::Network(_))));
    assert_eq!(flaky.calls(), 3, "two retries on top of the first attempt");
    // Every draw is u64::MAX, and the cap is applied to the result, so both
    // sleeps land on the ceiling: 120 + 120 = 240 ms.
    assert_eq!(
        slept,
        Duration::from_millis(120 + 120),
        "an unbounded draw is clamped to max_backoff_ms, so two retries cost 2 * 120 ms no matter \
         what the source returns"
    );
}

/// The production jitter source stays inside its window across many draws.
///
/// Not a `>= 0` test: `u64` cannot go negative, so that would prove nothing.
/// What this pins is the property the production path actually needs — every
/// real draw lands in `[0, bound]`, including the endpoints — and it also
/// exercises the degenerate `bound == 0` path that `rand::rng` skips. It is
/// deliberately paired with the seeded tests above rather than replacing them:
/// this one cannot assert a duration, only that the source respects its bound.
#[test]
fn production_jitter_source_stays_inside_its_window() {
    for bound in [0u64, 1, 100, 2000] {
        let mut seen_any = false;
        for _ in 0..2_000 {
            let draw = os_jitter(bound);
            assert!(
                draw <= bound,
                "os_jitter({bound}) returned {draw}, outside its window"
            );
            seen_any |= draw > 0;
        }
        if bound > 0 {
            assert!(
                seen_any,
                "os_jitter({bound}) returned 0 for all 2000 draws: jitter is not wired to an RNG"
            );
        } else {
            assert_eq!(os_jitter(0), 0, "a zero window can only draw zero");
        }
    }
}

/// `max_retries = u32::MAX` retries instead of panicking (O-M45 half one).
///
/// **The defect, reproduced.** `1 << (attempt - 1)` with an unclamped budget
/// shifts past the width of the integer and traps — an "attempt to shift left
/// with overflow" panic inside the retry path, i.e. the recovery path is the
/// thing that crashes. This test drives the loop with a budget far above every
/// plausible ceiling and asserts it RETRIES: exactly [`MAX_RETRIES`] retries, then
/// surfaces the error.
///
/// The loop's own arithmetic is also saturating, so this would survive even a
/// config that bypassed the clamp — which is why the assertion is on the count
/// and on the surviving `Err`, not merely on "did not panic".
#[tokio::test(start_paused = true)]
async fn an_unbounded_max_retries_retries_instead_of_panicking() {
    let bounds = Arc::new(std::sync::Mutex::new(Vec::new()));
    // Answer 0 for every draw: this test is about the arithmetic, not the
    // distribution, and 0 sleep keeps it instant even without the paused clock.
    let jitter = scripted_jitter(vec![0; MAX_RETRIES as usize], Arc::clone(&bounds));

    let flaky = Arc::new(FlakyMockProcessor::new(
        u32::MAX,
        PaymentError::Network("gateway hiccup".into()),
    ));
    let config = ResilientProcessorConfig {
        // A struct literal, deliberately: this is the path that BYPASSES
        // `ResilientProcessorConfig::new`, so it proves the point-of-use clamp
        // and not just the constructor's.
        max_retries: u32::MAX,
        initial_backoff_ms: 100,
        max_backoff_ms: 2000,
        failure_threshold: u32::MAX,
        cooldown_duration: Duration::from_secs(10),
    };
    assert_eq!(
        config.retry_budget(),
        MAX_RETRIES,
        "the budget is clamped on read even from a struct literal"
    );
    let resilient = ResilientProcessor::with_config(flaky.clone(), config).with_jitter(jitter);

    let res = resilient.authorize(&keyed_request()).await;

    assert!(
        matches!(res, Err(PaymentError::Network(_))),
        "the transient error must surface after the budget is spent"
    );
    assert_eq!(
        flaky.calls(),
        MAX_RETRIES + 1,
        "one attempt plus exactly MAX_RETRIES retries: the budget is clamped, not the attempt count silently truncated"
    );
    assert_eq!(
        bounds.lock().unwrap().len(),
        MAX_RETRIES as usize,
        "the jitter source is consulted once per retry and no more"
    );
}

/// The constructor clamps too, and leaves an in-range budget alone.
///
/// Both halves matter: a clamp that also rewrote legitimate values (say, forcing
/// every call up to the ceiling, or down to 0) would change retry semantics for
/// callers who never typed an out-of-range number.
#[test]
fn config_constructor_clamps_max_retries_to_the_ceiling() {
    assert_eq!(
        ResilientProcessorConfig::new(u32::MAX).max_retries,
        MAX_RETRIES
    );
    assert_eq!(ResilientProcessorConfig::new(1000).max_retries, MAX_RETRIES);
    assert_eq!(MAX_RETRIES + 1, 9, "the ceiling is 8, asserted explicitly");

    // In-range values, including the boundary and zero, are untouched.
    for requested in [0, 1, 2, MAX_RETRIES - 1, MAX_RETRIES] {
        let cfg = ResilientProcessorConfig::new(requested);
        assert_eq!(
            cfg.max_retries, requested,
            "a budget at or below the ceiling must not be rewritten"
        );
        assert_eq!(cfg.retry_budget(), requested);
    }

    // The default is untouched by the clamp, so `new()` does not change the
    // shipped configuration: 2 retries, 300 ms total at 100 ms base.
    let default = ResilientProcessorConfig::default();
    assert_eq!(default.max_retries, 2);
    assert_eq!(default.retry_budget(), 2);
    let built = ResilientProcessorConfig::new(2);
    assert_eq!(built.max_retries, default.max_retries);
    assert_eq!(built.initial_backoff_ms, default.initial_backoff_ms);
    assert_eq!(built.max_backoff_ms, default.max_backoff_ms);
    assert_eq!(built.failure_threshold, default.failure_threshold);
    assert_eq!(built.cooldown_duration, default.cooldown_duration);
}

/// `SingleShot` still bypasses the budget entirely, with a huge value configured.
///
/// The retry SEMANTICS half of O-M45: the clamp must not accidentally give a
/// keyless money-mover a budget. A `SingleShot` operation consults no budget at
/// all, so even `max_retries = u32::MAX` is forwarded exactly once — the same
/// guarantee `keyless_money_moving_call_is_not_retried` pins for the ordinary
/// case, re-pinned here at the clamp's boundary where a careless implementation
/// (clamping the POLICY rather than the budget) would regress it.
#[tokio::test]
async fn single_shot_still_bypasses_a_maximal_retry_budget() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        100,
        PaymentError::Network("connection dropped mid-charge".into()),
    ));
    let config = ResilientProcessorConfig {
        max_retries: u32::MAX,
        initial_backoff_ms: 1,
        max_backoff_ms: 2,
        failure_threshold: 100,
        cooldown_duration: Duration::from_secs(10),
    };
    let resilient = ResilientProcessor::with_config(flaky.clone(), config)
        // If the policy leak existed, this source would be asked for a draw.
        .with_jitter(Box::new(|_| {
            panic!("a single-shot call must never consult jitter")
        }));

    let request = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };
    let res = resilient.authorize(&request).await;

    assert!(matches!(res, Err(PaymentError::Network(_))));
    assert_eq!(
        flaky.calls(),
        1,
        "a keyless charge is forwarded once no matter how the budget is clamped"
    );
}

/// PAY-SALE-RETRY-UNKEYED-CAPTURE-01: `sale` used to take the keyed retry policy
/// whenever the request carried a key, without asking whether the driver's sale
/// could honour it. For a driver on the default composition (`authorize` then
/// `capture`) the retry re-issued an unkeyed capture — the exact second charge
/// `capture` is single-shot for. The capability is now explicit.
#[tokio::test]
async fn a_keyed_sale_is_single_shot_for_a_driver_that_cannot_key_it() {
    let inner = Arc::new(FlakyMockProcessor::new(
        u32::MAX, // always transient: every attempt fails
        PaymentError::Network("timeout".into()),
    ));
    let resilient =
        ResilientProcessor::with_config(inner.clone(), ResilientProcessorConfig::new(3));
    let request = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: Some("sale-key-1".into()),
    };

    let err = resilient.sale(&request).await.unwrap_err();
    assert!(
        matches!(err, PaymentError::Network(_)),
        "the transient error must surface: {err:?}"
    );
    assert_eq!(
        inner.calls(),
        1,
        "an unkeyed capture path must not be retried — a second attempt captures twice"
    );
    assert_eq!(
        inner.captures(),
        0,
        "the failed authorize never reached capture"
    );
}

/// The other half: when the driver declares its sale is one keyed request, the
/// retry budget is spent again.
#[tokio::test]
async fn a_keyed_sale_retries_when_the_driver_declares_the_sale_is_keyed() {
    let inner = Arc::new(
        FlakyMockProcessor::new(1, PaymentError::Network("timeout".into())).with_keyed_sale(),
    );
    let resilient =
        ResilientProcessor::with_config(inner.clone(), ResilientProcessorConfig::new(3));
    let request = PaymentRequest {
        amount: Money::from_major(10, FlakyMockProcessor::usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: Some("sale-key-2".into()),
    };

    let result = resilient
        .sale(&request)
        .await
        .expect("the retry must recover");
    assert!(result.success);
    // Two authorize attempts (the failing one and the retry) plus the capture the
    // default composition issues after the successful authorize.
    assert_eq!(
        inner.calls(),
        3,
        "one failed attempt, one retry, one capture"
    );
    assert_eq!(inner.captures(), 1);
    assert_eq!(
        inner.keys_seen(),
        vec![
            Some("sale-key-2".to_string()),
            Some("sale-key-2".to_string())
        ],
        "both attempts must carry the caller's key"
    );
}

#[tokio::test]
async fn decorator_forwards_refund_void_receipt_and_identity() {
    // The decorator must be transparent for the doors the retry tests do
    // not exercise: refund (keyed), void (single-shot), receipt (read),
    // device identity, and the inner/breaker accessors.
    let inner = Arc::new(FlakyMockProcessor::new(
        0,
        PaymentError::Network("unused".into()),
    ));
    let inner_dyn: Arc<dyn PaymentProcessor> = inner.clone();
    let proc = ResilientProcessor::new(inner_dyn.clone());
    assert!(Arc::ptr_eq(proc.inner(), &inner_dyn));
    assert_eq!(
        proc.breaker().state().await,
        crate::resilience::CircuitState::Closed
    );

    let refund = proc
        .refund(
            "tx_123",
            Some(Money::from_major(10, FlakyMockProcessor::usd()).unwrap()),
            Some("refund-key-1"),
        )
        .await
        .expect("refund forwards");
    assert!(refund.success);
    assert_eq!(refund.transaction_id.as_deref(), Some("tx_ref"));

    let void = proc.void("tx_123").await.expect("void forwards");
    assert!(void.success);
    assert_eq!(inner.voids(), 1);

    // Receipt is a read: the inner refusal surfaces unchanged, not retried
    // into a fabricated receipt.
    assert!(matches!(
        proc.receipt("tx_123").await,
        Err(PaymentError::Unsupported(_))
    ));
    assert_eq!(proc.device_info().vendor, "Mock");
    assert!(!proc.sale_is_keyed());
}

// ── Success resets the consecutive-failure count ──────────────
// The threshold is on CONSECUTIVE failures: without the reset in
// record_success, failures separated by successes accumulate and
// the breaker opens on a gateway that is mostly healthy.
// Mutation-found: deleting the reset survived the whole lib suite.

#[tokio::test]
async fn a_success_resets_the_consecutive_failure_count() {
    let breaker = CircuitBreaker::new(3, Duration::from_secs(30));
    settle_failure(&breaker, true).await;
    settle_failure(&breaker, true).await;
    settle_success(&breaker).await;
    // Two failures after the success are below the threshold of
    // three consecutive failures; cumulatively they would be four.
    settle_failure(&breaker, true).await;
    settle_failure(&breaker, true).await;
    assert_eq!(breaker.state().await, CircuitState::Closed);
    assert!(breaker.allow_request().await.is_ok());
    // The third consecutive failure still opens it.
    settle_failure(&breaker, true).await;
    assert_eq!(breaker.state().await, CircuitState::Open);
    assert!(breaker.allow_request().await.is_err());
}

// ── Refund/receipt door wiring (mutation survivors) ─────────────
// Manual mutation 2026-12-30: refund -> SingleShot, refund -> always
// Keyed, and receipt -> SingleShot each survived all 30 resilience
// tests, because the mock refund always succeeded uncounted and the
// mock receipt only ever refused Unsupported (non-transient). The
// policy function was pinned; which policy each DOOR selects was not.
// A keyless refund retry is a second refund; a keyed refund that is
// never retried strands money the gateway may already have returned.

fn retry_config() -> ResilientProcessorConfig {
    ResilientProcessorConfig {
        max_retries: 3,
        initial_backoff_ms: 1,
        max_backoff_ms: 5,
        failure_threshold: 100,
        cooldown_duration: Duration::from_secs(10),
    }
}

#[tokio::test]
async fn keyed_refund_is_retried_with_the_same_key_amount_and_transaction() {
    let flaky = Arc::new(FlakyMockProcessor::new(
        2,
        PaymentError::Network("connection dropped mid-refund".into()),
    ));
    let resilient = ResilientProcessor::with_config(flaky.clone(), retry_config());
    let amount = Money::from_major(10, FlakyMockProcessor::usd()).unwrap();
    let res = resilient
        .refund("tx_123", Some(amount), Some("refund-key-1"))
        .await
        .expect("a keyed transient refund failure is safe to retry");
    assert!(res.success);
    assert_eq!(
        flaky.refunds(),
        3,
        "two transient failures, one retry success"
    );
    assert_eq!(
        flaky.refund_calls(),
        vec![
            (
                "tx_123".to_string(),
                Some(1000),
                Some("refund-key-1".to_string())
            );
            3
        ],
        "every attempt must carry the same transaction, amount and gateway key"
    );
}

#[tokio::test]
async fn keyless_or_blank_refund_is_forwarded_exactly_once() {
    for key in [None, Some(""), Some("   ")] {
        let flaky = Arc::new(FlakyMockProcessor::new(
            5,
            PaymentError::Network("connection dropped mid-refund".into()),
        ));
        let resilient = ResilientProcessor::with_config(flaky.clone(), retry_config());
        let res = resilient.refund("tx_123", None, key).await;
        assert!(matches!(res, Err(PaymentError::Network(_))), "key={key:?}");
        assert_eq!(
            flaky.refunds(),
            1,
            "key={key:?}: a refund with no usable key must not be retried into a second refund"
        );
    }
}

#[tokio::test]
async fn receipt_read_is_retried_on_transient_failure() {
    let flaky = Arc::new(
        FlakyMockProcessor::new(2, PaymentError::Network("gateway blip".into()))
            .with_receipt_success(),
    );
    let resilient = ResilientProcessor::with_config(flaky.clone(), retry_config());
    let receipt = resilient
        .receipt("tx_123")
        .await
        .expect("a receipt is a read: retrying it cannot move money");
    assert_eq!(receipt.transaction_id, "tx_123");
    assert_eq!(
        flaky.receipts(),
        3,
        "two transient failures, one retry success"
    );
}

/// Only `Transient` failures spend the retry budget — even when the
/// operation carries a key that would make a retry safe to repeat.
///
/// The pre-existing terminal test
/// (`resilient_processor_does_not_retry_terminal_error`) sends a
/// KEYLESS request, so its single driver call is already forced by
/// the single-shot rule and it cannot see the class check at all:
/// deleting `is_transient &&` from the retry condition left the
/// whole suite green (mutation hunt 2027-01-01). With a key present
/// the budget is real, and a decline, an expired QR, or an invalid
/// amount re-presented to the gateway is at best futile and at
/// worst a second live intent — so each must reach the driver
/// exactly once.
#[tokio::test]
async fn keyed_terminal_and_deferred_errors_are_not_retried() {
    for (label, error) in [
        ("declined", PaymentError::Declined("card stolen".into())),
        ("expired", PaymentError::Expired("qr expired".into())),
        (
            "invalid amount",
            PaymentError::InvalidAmount("amount too large".into()),
        ),
    ] {
        let flaky = Arc::new(FlakyMockProcessor::new(5, error));
        let resilient = ResilientProcessor::with_config(flaky.clone(), retry_config());
        let res = resilient.authorize(&keyed_request()).await;
        let err = res.expect_err("the scripted failure must surface");
        assert_ne!(
            err.classify(),
            ErrorClass::Transient,
            "{label}: the scripted error must be a non-transient class"
        );
        assert_eq!(
            flaky.calls(),
            1,
            "{label}: a keyed non-transient failure must reach the driver exactly once"
        );
    }
}

/// `allow_request` itself admits the probe at exactly the cooldown.
///
/// `elapse_cooldown` asserts the boundary through `state()` first,
/// and `state()` performs the same `Open` -> `HalfOpen` transition,
/// so a `>`-for-`>=` slip inside `allow_request` was invisible: by
/// the time admission was asked, the state had already moved
/// (mutation hunt 2027-01-01). This test never calls `state()`
/// before the boundary admission, so the admission path's own
/// comparison is the one under test.
#[tokio::test(start_paused = true)]
async fn allow_request_admits_the_probe_at_exactly_the_cooldown() {
    let breaker = CircuitBreaker::new(1, Duration::from_millis(20));
    settle_failure(&breaker, true).await;
    tokio::time::advance(Duration::from_millis(19)).await;
    assert!(
        breaker.allow_request().await.is_err(),
        "1 ms before the cooldown elapses callers must still fail fast"
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    let probe = breaker
        .allow_request()
        .await
        .expect("at exactly the cooldown the probe must be admitted");
    assert!(
        breaker.allow_request().await.is_err(),
        "the admitted probe holds the only HalfOpen slot"
    );
    drop(probe);
}
