use std::sync::Arc;
use std::time::Duration;

use kasirmu_core::Money;

use super::*;
use crate::drivers::edc::loopback::{EdcBehaviour, LoopbackEdcTerminal};

fn idr(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: kasirmu_core::Currency(*b"IDR"),
    }
}

fn fast_config(threshold: u32, cooldown_ms: u64, timeout_ms: u64) -> ResilientEdcConfig {
    ResilientEdcConfig {
        failure_threshold: threshold,
        cooldown_duration: Duration::from_millis(cooldown_ms),
        timeout_duration: Duration::from_millis(timeout_ms),
    }
}

/// Walk a `start_paused` clock across the cooldown boundary exactly:
/// 1 ms short the breaker must still be `Open` and refuse admission,
/// at the cooldown it must be `HalfOpen`. The real-time sleeps this
/// replaced (80 ms for a 60 ms cooldown) could not see a halved
/// cooldown or a `>`-for-`>=` boundary slip, and flaked whenever the
/// scheduler stole the 20 ms margin.
async fn elapse_cooldown(resilient: &ResilientEdcTerminal, cooldown: Duration) {
    tokio::time::advance(cooldown - Duration::from_millis(1)).await;
    assert_eq!(
        resilient.state().await,
        CircuitState::Open,
        "1 ms before the cooldown elapses the breaker must still be Open"
    );
    assert!(
        matches!(resilient.allow_request(), Err(HalError::Timeout(0))),
        "1 ms before the cooldown elapses callers must still fail fast"
    );
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(
        resilient.state().await,
        CircuitState::HalfOpen,
        "at exactly the cooldown the breaker must be HalfOpen"
    );
}

#[tokio::test]
async fn normal_sale_approval_passes_through() {
    let sim = Arc::new(LoopbackEdcTerminal::new());
    let resilient = ResilientEdcTerminal::new(sim);

    let res = resilient.sale(idr(50000), Some("INV-001")).await;
    assert!(res.is_ok(), "normal sale should succeed");
    let result = res.unwrap();
    assert!(result.success);
    assert_eq!(result.transaction_id, Some("LOOPBACK-INV-001-0001".into()));
    assert_eq!(resilient.state().await, CircuitState::Closed);
}

#[tokio::test]
async fn business_decline_does_not_trip_breaker() {
    let sim = Arc::new(LoopbackEdcTerminal::with_script(
        vec![],
        EdcBehaviour::Decline {
            reason: "insufficient funds".into(),
        },
    ));
    let resilient = ResilientEdcTerminal::with_config(sim, fast_config(3, 100, 100));

    // Execute 5 declined sales
    for _ in 0..5 {
        let res = resilient.sale(idr(50000), None).await;
        assert!(res.is_ok(), "business decline returns Ok(EdcPaymentResult)");
        let result = res.unwrap();
        assert!(!result.success);
        assert_eq!(result.message, "insufficient funds");
    }

    // Circuit breaker remains Closed because declines are valid business outcomes, not communication errors
    assert_eq!(resilient.state().await, CircuitState::Closed);
}

#[tokio::test]
async fn consecutive_timeouts_trip_circuit_breaker_to_open_and_fail_fast() {
    let sim = Arc::new(LoopbackEdcTerminal::with_script(
        vec![],
        EdcBehaviour::TimeoutAfterCharge,
    ));
    let resilient = ResilientEdcTerminal::with_config(sim, fast_config(3, 150, 100));

    // First failure
    let err1 = resilient.sale(idr(10000), None).await.unwrap_err();
    assert!(matches!(err1, HalError::Timeout(_)));
    assert_eq!(resilient.state().await, CircuitState::Closed);

    // Second failure
    let err2 = resilient.sale(idr(10000), None).await.unwrap_err();
    assert!(matches!(err2, HalError::Timeout(_)));
    assert_eq!(resilient.state().await, CircuitState::Closed);

    // Third failure -> trips breaker
    let err3 = resilient.sale(idr(10000), None).await.unwrap_err();
    assert!(matches!(err3, HalError::Timeout(_)));
    assert_eq!(resilient.state().await, CircuitState::Open);

    // Fourth call fails fast immediately
    let start = std::time::Instant::now();
    let err4 = resilient.sale(idr(10000), None).await.unwrap_err();
    let elapsed = start.elapsed();

    assert!(matches!(err4, HalError::Timeout(0)));
    assert!(
        elapsed < Duration::from_millis(20),
        "Open breaker must fail fast without waiting for timeout window"
    );
}

#[tokio::test(start_paused = true)]
async fn cooldown_transitions_to_half_open_and_single_probe_recovers() {
    let sim = Arc::new(LoopbackEdcTerminal::with_script(
        vec![
            EdcBehaviour::TimeoutAfterCharge,
            EdcBehaviour::TimeoutAfterCharge,
        ],
        EdcBehaviour::Approve,
    ));
    let resilient = ResilientEdcTerminal::with_config(sim.clone(), fast_config(2, 60, 50));

    // Trip breaker to Open
    let _ = resilient.sale(idr(10000), None).await;
    let _ = resilient.sale(idr(10000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Open);

    // The cooldown elapses on the paused clock, boundary included.
    elapse_cooldown(&resilient, Duration::from_millis(60)).await;

    // Probe call succeeds -> closes breaker
    let res = resilient.sale(idr(10000), None).await;
    assert!(res.is_ok());
    assert_eq!(resilient.state().await, CircuitState::Closed);
}

#[tokio::test(start_paused = true)]
async fn failed_probe_immediately_reopens_breaker() {
    let sim = Arc::new(LoopbackEdcTerminal::with_script(
        vec![],
        EdcBehaviour::TimeoutAfterCharge,
    ));
    let resilient = ResilientEdcTerminal::with_config(sim, fast_config(2, 60, 50));

    // Trip breaker
    let _ = resilient.sale(idr(10000), None).await;
    let _ = resilient.sale(idr(10000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Open);

    elapse_cooldown(&resilient, Duration::from_millis(60)).await;

    // Probe call fails -> immediately re-opens breaker
    let res = resilient.sale(idr(10000), None).await;
    assert!(res.is_err());
    assert_eq!(resilient.state().await, CircuitState::Open);
}

#[tokio::test(start_paused = true)]
async fn a_probe_answered_with_the_terminals_own_error_does_not_wedge_the_breaker_half_open() {
    // Script: two timeouts (trip the breaker), then the probe's answer -- a
    // truncated frame, i.e. the terminal replied with its OWN error -- then
    // normal approvals once the device is back.
    let sim = Arc::new(LoopbackEdcTerminal::with_script(
        vec![
            EdcBehaviour::TimeoutAfterCharge,
            EdcBehaviour::TimeoutAfterCharge,
            EdcBehaviour::TruncatedResponse,
        ],
        EdcBehaviour::Approve,
    ));
    let resilient = ResilientEdcTerminal::with_config(sim, fast_config(2, 60, 50));

    // Trip the breaker to Open on two consecutive timeouts.
    let _ = resilient.sale(idr(10000), None).await;
    let _ = resilient.sale(idr(10000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Open);

    // Wait out the cooldown, then let the single HalfOpen probe reach the
    // device. The device answers it with a protocol error.
    elapse_cooldown(&resilient, Duration::from_millis(60)).await;
    let probe = resilient.sale(idr(10000), None).await;
    assert!(
        matches!(probe, Err(HalError::Protocol(_))),
        "the probe must surface the device's own error, not a synthetic one"
    );

    // A device that answered is a device that is alive: the breaker must
    // close, and the NEXT call must reach the terminal instead of failing
    // fast forever.
    assert_eq!(
        resilient.state().await,
        CircuitState::Closed,
        "a probe answered with the terminal's own error proves it is reachable, so the breaker must not sit HalfOpen"
    );
    let after = resilient.sale(idr(10000), None).await;
    assert!(
        after.is_ok(),
        "a probe that was answered with the terminal's own error must not leave the register locked out of a terminal that just proved it is alive"
    );
    assert_eq!(after.unwrap().transaction_id, Some("LOOPBACK-0004".into()));
}

#[tokio::test]
async fn timeout_wrapping_slow_terminal_operation() {
    let sim = Arc::new(LoopbackEdcTerminal::new());
    // Artificial latency of 200ms
    sim.set_delay(Some(Duration::from_millis(200)));

    // Timeout ceiling of 50ms
    let resilient = ResilientEdcTerminal::with_config(sim, fast_config(3, 100, 50));

    let err = resilient.sale(idr(10000), None).await.unwrap_err();
    assert!(matches!(err, HalError::Timeout(50)));
}

// ── Fake terminal: scripted outcomes for every operation ─────────────
// The loopback simulator only produces a few error shapes; the breaker
// classification table and the concurrent-completion races need a fake
// that can return any HalError from any of the nine operations, and
// hold a call open on a gate while other calls complete around it.

use std::collections::VecDeque;
use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use tokio::sync::Notify;

use crate::traits::edc::{EdcPaymentResult, EdcSettlementResult, TerminalStatus};
use crate::types::DeviceInfo;

enum FakeOutcome {
    Ok,
    Err(HalError),
    /// Block until the gate is notified, then succeed.
    GatedOk(Arc<Notify>),
    /// Block until the gate is notified, then fail.
    GatedErr(Arc<Notify>, HalError),
    SlowOk(Duration),
}

struct FakeTerminal {
    outcomes: StdMutex<VecDeque<FakeOutcome>>,
    calls: AtomicUsize,
}

impl FakeTerminal {
    fn new(outcomes: Vec<FakeOutcome>) -> Arc<Self> {
        Arc::new(Self {
            outcomes: StdMutex::new(outcomes.into()),
            calls: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    async fn next(&self) -> Result<(), HalError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let outcome = self
            .outcomes
            .lock()
            .expect("fake outcomes")
            .pop_front()
            .unwrap_or(FakeOutcome::Ok);
        match outcome {
            FakeOutcome::Ok => Ok(()),
            FakeOutcome::Err(e) => Err(e),
            FakeOutcome::GatedOk(gate) => {
                gate.notified().await;
                Ok(())
            }
            FakeOutcome::GatedErr(gate, e) => {
                gate.notified().await;
                Err(e)
            }
            FakeOutcome::SlowOk(delay) => {
                tokio::time::sleep(delay).await;
                Ok(())
            }
        }
    }
}

fn fake_payment() -> EdcPaymentResult {
    EdcPaymentResult {
        success: true,
        transaction_id: Some("FAKE-1".into()),
        auth_code: Some("AUTH".into()),
        card_scheme: None,
        card_last4: None,
        message: "approved".into(),
    }
}

#[async_trait]
impl EdcTerminal for FakeTerminal {
    async fn status(&self) -> Result<TerminalStatus, HalError> {
        self.next().await?;
        Ok(TerminalStatus::Ready)
    }
    async fn authorize(
        &self,
        _amount: Money,
        _reference: Option<&str>,
    ) -> Result<String, HalError> {
        self.next().await?;
        Ok("FAKE-1".into())
    }
    async fn capture(&self, _transaction_id: &str) -> Result<EdcPaymentResult, HalError> {
        self.next().await?;
        Ok(fake_payment())
    }
    async fn sale(
        &self,
        _amount: Money,
        _reference: Option<&str>,
    ) -> Result<EdcPaymentResult, HalError> {
        self.next().await?;
        Ok(fake_payment())
    }
    async fn refund(
        &self,
        _transaction_id: &str,
        _amount: Option<Money>,
    ) -> Result<EdcPaymentResult, HalError> {
        self.next().await?;
        Ok(fake_payment())
    }
    async fn void(&self, _transaction_id: &str) -> Result<EdcPaymentResult, HalError> {
        self.next().await?;
        Ok(fake_payment())
    }
    async fn settle(&self) -> Result<EdcSettlementResult, HalError> {
        self.next().await?;
        Ok(EdcSettlementResult {
            success: true,
            batch_number: Some("B1".into()),
            transaction_count: 1,
            total_amount: None,
            message: "settled".into(),
        })
    }
    async fn inquiry(&self, _invoice: &str) -> Result<EdcPaymentResult, HalError> {
        self.next().await?;
        Ok(fake_payment())
    }
    async fn print_receipt(&self, _transaction_id: &str) -> Result<Vec<u8>, HalError> {
        self.next().await?;
        Ok(b"receipt".to_vec())
    }
    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("Fake", "EDC", "SN-FAKE")
    }
}

const OP_NAMES: [&str; 9] = [
    "status",
    "authorize",
    "capture",
    "sale",
    "refund",
    "void",
    "settle",
    "inquiry",
    "print_receipt",
];

async fn run_op(resilient: &ResilientEdcTerminal, op: usize) -> Result<(), HalError> {
    match op {
        0 => resilient.status().await.map(|_| ()),
        1 => resilient.authorize(idr(1000), None).await.map(|_| ()),
        2 => resilient.capture("FAKE-1").await.map(|_| ()),
        3 => resilient.sale(idr(1000), None).await.map(|_| ()),
        4 => resilient.refund("FAKE-1", None).await.map(|_| ()),
        5 => resilient.void("FAKE-1").await.map(|_| ()),
        6 => resilient.settle().await.map(|_| ()),
        7 => resilient.inquiry("INV-1").await.map(|_| ()),
        _ => resilient.print_receipt("FAKE-1").await.map(|_| ()),
    }
}

/// Wait until the spawned gated call has reached the terminal.
/// Yields instead of sleep-polling: on a paused clock a 1 ms sleep
/// poll auto-advances time on every iteration, quietly eating the
/// cooldown margin the gated tests below pin exactly, while a yield
/// hands the current-thread runtime to the spawned call without
/// moving the clock at all.
async fn wait_for_calls(fake: &FakeTerminal, expected: usize) {
    for _ in 0..1000 {
        if fake.calls() >= expected {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("fake terminal never reached {expected} calls");
}

#[tokio::test]
async fn resilient_all_nine_ops_pass_through_on_success() {
    let fake = FakeTerminal::new(vec![]);
    let resilient = ResilientEdcTerminal::with_config(fake.clone(), fast_config(3, 1000, 5000));
    for (op, &name) in OP_NAMES.iter().enumerate() {
        run_op(&resilient, op)
            .await
            .unwrap_or_else(|e| panic!("{} must pass through, got {e:?}", name));
    }
    assert_eq!(fake.calls(), 9);
    assert_eq!(resilient.state().await, CircuitState::Closed);
    assert_eq!(resilient.device_info().serial, "SN-FAKE");
    assert!(Arc::ptr_eq(
        resilient.inner(),
        &(fake as Arc<dyn EdcTerminal>)
    ));
}

#[tokio::test]
async fn resilient_error_classification_table_for_all_nine_ops() {
    // Communication failures: the terminal did not answer, so repeated
    // ones must trip the breaker. NotFound/Usb/Bluetooth belong here —
    // a terminal that cannot be found or whose transport keeps failing
    // has not "answered", and treating it as alive both never trips
    // the breaker and resets the failure count.
    let transient = [
        HalError::Timeout(5),
        HalError::Disconnected,
        HalError::Io(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
        HalError::NotFound("terminal".into()),
        HalError::Usb("transfer failed".into()),
        HalError::Bluetooth("link lost".into()),
    ];
    // The terminal/host answered: surface the real error every time and
    // never mask it behind a synthetic fail-fast timeout.
    let answered = [
        HalError::Protocol("bad frame".into()),
        HalError::Busy,
        HalError::Unsupported("no settle".into()),
        HalError::PermissionDenied("bluetooth".into()),
    ];

    for (op, &name) in OP_NAMES.iter().enumerate() {
        for err in &transient {
            let fake = FakeTerminal::new(vec![FakeOutcome::Err(err.clone())]);
            let resilient =
                ResilientEdcTerminal::with_config(fake.clone(), fast_config(1, 60_000, 5000));
            let got = run_op(&resilient, op).await.expect_err("scripted error");
            assert_eq!(got.kind(), err.kind(), "{} transient {err:?}", name);
            assert_eq!(
                resilient.state().await,
                CircuitState::Open,
                "{} with {err:?} must trip a threshold-1 breaker",
                name
            );
            let fast = run_op(&resilient, op).await.expect_err("fail fast");
            assert!(
                matches!(fast, HalError::Timeout(0)),
                "{} must fail fast while Open, got {fast:?}",
                name
            );
            assert_eq!(fake.calls(), 1, "fail-fast must not reach the terminal");
        }
        for err in &answered {
            let fake = FakeTerminal::new(vec![FakeOutcome::Err(err.clone())]);
            let resilient =
                ResilientEdcTerminal::with_config(fake.clone(), fast_config(1, 60_000, 5000));
            let got = run_op(&resilient, op).await.expect_err("scripted error");
            assert_eq!(got.kind(), err.kind(), "{} answered {err:?}", name);
            assert_eq!(
                resilient.state().await,
                CircuitState::Closed,
                "{} with {err:?} is an answer, not a communication failure",
                name
            );
            run_op(&resilient, op)
                .await
                .unwrap_or_else(|e| panic!("{} must reach the terminal again: {e:?}", name));
            assert_eq!(fake.calls(), 2);
        }
    }
}

/// The admission path itself, not just `state()`, must respect the
/// boundary: `allow_request` carries its own elapsed check, so a
/// `>`-for-`>=` slip there would refuse the probe at exactly the
/// cooldown even while `state()` reported HalfOpen. Here the sale is
/// the first observer after each advance -- no `state()` call in
/// between to perform the transition on its behalf.
#[tokio::test(start_paused = true)]
async fn resilient_cooldown_boundary_admits_the_probe_at_exactly_the_cooldown() {
    let fake = FakeTerminal::new(vec![
        FakeOutcome::Err(HalError::Disconnected),
        FakeOutcome::Err(HalError::Disconnected),
    ]);
    let resilient = ResilientEdcTerminal::with_config(fake.clone(), fast_config(2, 60, 5000));

    let _ = resilient.sale(idr(1000), None).await;
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Open);

    tokio::time::advance(Duration::from_millis(59)).await;
    let fast = resilient
        .sale(idr(1000), None)
        .await
        .expect_err("1 ms before the cooldown the sale must fail fast");
    assert!(matches!(fast, HalError::Timeout(0)));
    assert_eq!(
        fake.calls(),
        2,
        "the refused sale must not reach the terminal"
    );

    tokio::time::advance(Duration::from_millis(1)).await;
    resilient
        .sale(idr(1000), None)
        .await
        .expect("at exactly the cooldown the probe must be admitted");
    assert_eq!(fake.calls(), 3);
    assert_eq!(resilient.state().await, CircuitState::Closed);
}

#[tokio::test]
async fn resilient_zero_timeout_falls_back_to_the_default_instead_of_failing_every_op() {
    let fake = FakeTerminal::new(vec![FakeOutcome::SlowOk(Duration::from_millis(30))]);
    let resilient = ResilientEdcTerminal::with_config(
        fake,
        ResilientEdcConfig {
            failure_threshold: 3,
            cooldown_duration: Duration::from_secs(15),
            timeout_duration: Duration::ZERO,
        },
    );
    resilient
        .sale(idr(1000), None)
        .await
        .expect("a zero timeout is an unset config, not an instant deadline");
    assert_eq!(resilient.state().await, CircuitState::Closed);
}

#[tokio::test(start_paused = true)]
async fn resilient_zero_cooldown_falls_back_to_the_default_instead_of_probing_immediately() {
    let fake = FakeTerminal::new(vec![FakeOutcome::Err(HalError::Disconnected)]);
    let resilient = ResilientEdcTerminal::with_config(
        fake.clone(),
        ResilientEdcConfig {
            failure_threshold: 1,
            cooldown_duration: Duration::ZERO,
            timeout_duration: Duration::from_secs(5),
        },
    );
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(
        resilient.state().await,
        CircuitState::Open,
        "zero cooldown must not half-open the breaker in the same instant it trips"
    );
    let fast = resilient
        .sale(idr(1000), None)
        .await
        .expect_err("fail fast");
    assert!(matches!(fast, HalError::Timeout(0)));
    assert_eq!(fake.calls(), 1);

    // The fallback is the documented 15 s default, boundary included:
    // a shorter silent fallback would half-open inside this window.
    elapse_cooldown(&resilient, Duration::from_secs(15)).await;
}

#[tokio::test]
async fn resilient_zero_threshold_falls_back_to_the_default_instead_of_tripping_on_one_failure() {
    let fake = FakeTerminal::new(vec![
        FakeOutcome::Err(HalError::Disconnected),
        FakeOutcome::Err(HalError::Disconnected),
        FakeOutcome::Err(HalError::Disconnected),
    ]);
    let resilient = ResilientEdcTerminal::with_config(
        fake,
        ResilientEdcConfig {
            failure_threshold: 0,
            cooldown_duration: Duration::from_secs(15),
            timeout_duration: Duration::from_secs(5),
        },
    );
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Closed);
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Closed);
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(
        resilient.state().await,
        CircuitState::Open,
        "the default threshold of 3 still trips"
    );
}

#[tokio::test(start_paused = true)]
async fn resilient_a_stale_success_does_not_close_a_breaker_that_opened_after_it_started() {
    // Call A is admitted while Closed and hangs. Two later calls fail
    // and trip the breaker. When A finally succeeds it is evidence
    // about the era before the trip, not about now: it must not close
    // the breaker and cancel the cooldown.
    let gate = Arc::new(Notify::new());
    let fake = FakeTerminal::new(vec![
        FakeOutcome::GatedOk(gate.clone()),
        FakeOutcome::Err(HalError::Timeout(5)),
        FakeOutcome::Err(HalError::Timeout(5)),
    ]);
    let resilient = Arc::new(ResilientEdcTerminal::with_config(
        fake.clone(),
        fast_config(2, 80, 5000),
    ));
    let stale = {
        let resilient = resilient.clone();
        tokio::spawn(async move { resilient.sale(idr(1000), None).await })
    };
    wait_for_calls(&fake, 1).await;
    let _ = resilient.sale(idr(1000), None).await;
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Open);

    gate.notify_one();
    stale
        .await
        .expect("stale task")
        .expect("the stale call itself succeeded");
    assert_eq!(
        resilient.state().await,
        CircuitState::Open,
        "a completion from before the trip must not cancel the cooldown"
    );
    let fast = resilient
        .sale(idr(1000), None)
        .await
        .expect_err("fail fast");
    assert!(matches!(fast, HalError::Timeout(0)));
    assert_eq!(fake.calls(), 3);

    // Nor may it clear or move the trip instant: the cooldown still
    // ends exactly 80 ms after the trip, boundary included, and the
    // breaker must then half-open and admit its probe. The 110 ms
    // real-time sleep this replaced could not see a halved cooldown.
    elapse_cooldown(&resilient, Duration::from_millis(80)).await;
    resilient
        .sale(idr(1000), None)
        .await
        .expect("probe after cooldown");
    assert_eq!(resilient.state().await, CircuitState::Closed);
}

#[tokio::test(start_paused = true)]
async fn resilient_a_stale_failure_does_not_reopen_or_unwedge_a_half_open_probe() {
    // Call A hangs from the Closed era. The breaker trips, cools down,
    // and admits exactly one probe. A then fails: that stale failure
    // must neither re-open the breaker nor clear the probe-in-flight
    // flag (which would admit a second concurrent probe).
    let gate_a = Arc::new(Notify::new());
    let gate_probe = Arc::new(Notify::new());
    let fake = FakeTerminal::new(vec![
        FakeOutcome::GatedErr(gate_a.clone(), HalError::Timeout(5)),
        FakeOutcome::Err(HalError::Timeout(5)),
        FakeOutcome::Err(HalError::Timeout(5)),
        FakeOutcome::GatedOk(gate_probe.clone()),
    ]);
    let resilient = Arc::new(ResilientEdcTerminal::with_config(
        fake.clone(),
        fast_config(2, 60, 5000),
    ));
    let stale = {
        let resilient = resilient.clone();
        tokio::spawn(async move { resilient.sale(idr(1000), None).await })
    };
    wait_for_calls(&fake, 1).await;
    let _ = resilient.sale(idr(1000), None).await;
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Open);

    // Exactly the 60 ms cooldown, boundary included: the 90 ms
    // real-time sleep this replaced could not see a halved cooldown.
    elapse_cooldown(&resilient, Duration::from_millis(60)).await;
    let probe = {
        let resilient = resilient.clone();
        tokio::spawn(async move { resilient.sale(idr(1000), None).await })
    };
    wait_for_calls(&fake, 4).await;
    assert_eq!(resilient.state().await, CircuitState::HalfOpen);

    // Exactly one probe: a concurrent call fails fast.
    let fast = resilient
        .sale(idr(1000), None)
        .await
        .expect_err("one probe only");
    assert!(matches!(fast, HalError::Timeout(0)));
    assert_eq!(fake.calls(), 4);

    gate_a.notify_one();
    let stale_err = stale.await.expect("stale task").expect_err("stale failure");
    assert!(matches!(stale_err, HalError::Timeout(5)));
    assert_eq!(
        resilient.state().await,
        CircuitState::HalfOpen,
        "a stale failure must not re-open the breaker under its probe"
    );
    let fast = resilient
        .sale(idr(1000), None)
        .await
        .expect_err("probe still in flight");
    assert!(matches!(fast, HalError::Timeout(0)));
    assert_eq!(fake.calls(), 4, "no second probe may be admitted");

    gate_probe.notify_one();
    probe.await.expect("probe task").expect("probe succeeds");
    assert_eq!(resilient.state().await, CircuitState::Closed);
    resilient
        .sale(idr(1000), None)
        .await
        .expect("recovered terminal serves again");
}

#[tokio::test(start_paused = true)]
async fn resilient_a_cancelled_probe_does_not_wedge_the_breaker_half_open() {
    // The single HalfOpen probe is admitted, reaches the terminal, and
    // then its caller goes away (task abort / outer timeout / UI cancel)
    // before any outcome is recorded. Cancellation must release the
    // probe slot: otherwise probe_in_flight stays true for the life of
    // the process and every later card sale fails fast with Timeout(0)
    // even though the terminal has recovered.
    let gate_probe = Arc::new(Notify::new());
    let fake = FakeTerminal::new(vec![
        FakeOutcome::Err(HalError::Timeout(5)),
        FakeOutcome::Err(HalError::Timeout(5)),
        FakeOutcome::GatedOk(gate_probe.clone()),
    ]);
    let resilient = Arc::new(ResilientEdcTerminal::with_config(
        fake.clone(),
        fast_config(2, 60, 5000),
    ));
    let _ = resilient.sale(idr(1000), None).await;
    let _ = resilient.sale(idr(1000), None).await;
    assert_eq!(resilient.state().await, CircuitState::Open);

    // Exactly the 60 ms cooldown, boundary included: the 90 ms
    // real-time sleep this replaced could not see a halved cooldown.
    elapse_cooldown(&resilient, Duration::from_millis(60)).await;
    let probe = {
        let resilient = resilient.clone();
        tokio::spawn(async move { resilient.sale(idr(1000), None).await })
    };
    wait_for_calls(&fake, 3).await;
    assert_eq!(resilient.state().await, CircuitState::HalfOpen);

    probe.abort();
    let cancelled = probe.await.expect_err("aborted probe task");
    assert!(cancelled.is_cancelled(), "probe task must be cancelled");

    // The next caller becomes the new probe and reaches the terminal.
    resilient
        .sale(idr(1000), None)
        .await
        .expect("a cancelled probe must not lock out the recovered terminal");
    assert_eq!(fake.calls(), 4, "the replacement probe must be admitted");
    assert_eq!(resilient.state().await, CircuitState::Closed);
}
