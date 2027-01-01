use super::*;
use crate::mock::MockNotificationClient;
use kasirmu_core::events::SaleCompletedLine;
use tokio::time::Duration;

/// Poll the mock until it has sent at least `expected` messages, sleeping
/// 1 ms between checks, with a 2 s deadline. This is faster than a fixed
/// sleep (the spawned task often completes in <1 ms) and more robust on
/// loaded CI (a deadline instead of a blind wait).
async fn wait_for_messages(mock: &MockNotificationClient, expected: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if mock.sent_count() >= expected {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// A fresh limiter per handler: production handlers share the global
/// limiter, but tests must not — under plain `cargo test` the
/// queue-filling / permit-holding tests otherwise drop or starve
/// unrelated sends in the same process.
fn fresh_limiter() -> Arc<NotificationLimiter> {
    NotificationLimiter::new(MAX_CONCURRENT_NOTIFICATIONS, MAX_QUEUED_NOTIFICATIONS)
}

fn order_handler(
    mock: Arc<MockNotificationClient>,
    phone: Option<&str>,
) -> OrderConfirmationHandler {
    OrderConfirmationHandler::with_limiter(mock, phone.map(str::to_string), fresh_limiter())
}

fn stock_handler(
    mock: Arc<MockNotificationClient>,
    threshold: i64,
    phone: &str,
) -> StockLowAlertHandler {
    StockLowAlertHandler::with_limiter(mock, threshold, phone, fresh_limiter())
}

fn receipt_handler(mock: Arc<MockNotificationClient>, phone: &str) -> PaymentReceiptHandler {
    PaymentReceiptHandler::with_limiter(mock, phone, fresh_limiter())
}

async fn wait_for_attempts(attempts: &std::sync::atomic::AtomicUsize, expected: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while attempts.load(std::sync::atomic::Ordering::SeqCst) < expected
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(
        attempts.load(std::sync::atomic::Ordering::SeqCst) >= expected,
        "attempts {} < {expected}",
        attempts.load(std::sync::atomic::Ordering::SeqCst)
    );
}

async fn wait_queued(limiter: &Arc<NotificationLimiter>, expected: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while limiter.queued_count() != expected && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert_eq!(limiter.queued_count(), expected);
}

#[tokio::test]
async fn order_confirmation_sends_message() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = order_handler(mock.clone(), Some("+6281234567890"));

    let event = SaleCompleted {
        sale_id: "sale-1".into(),
        store_id: None,
        line_items: vec![SaleCompletedLine {
            sku: "COFFEE".into(),
            qty: 2,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 700,
        currency: "IDR".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "+6281234567890");
    assert_eq!(msgs[0].template_name, "order_confirmed");
    assert!(msgs[0].parameters_json.contains("sale-1"));
    assert!(msgs[0].parameters_json.contains("IDR"));
}

#[tokio::test]
async fn order_confirmation_skips_when_no_phone() {
    // Count attempts, not mock successes: the mock mirrors production
    // phone validation, so a handler that wrongly attempted a send to
    // an empty recipient recorded zero messages and this test passed
    // anyway (mutation-proven: replacing the no-phone return with an
    // empty-recipient send survived). FlakyRateLimitClient counts
    // every send_template call with no validation to mask an attempt.
    // The queue drain is the deterministic close-out: spawn reserves
    // its slot synchronously inside handle(), so queued==0 after
    // handle() proves no spawned send is still in flight -- no fixed
    // sleep a loaded machine could outrun.
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 1,
        retry_after_seconds: 0,
    });
    let handler = OrderConfirmationHandler::with_limiter(
        client.clone() as Arc<dyn NotificationClient>,
        None::<String>,
        fresh_limiter(),
    );

    let event = SaleCompleted {
        sale_id: "sale-no-phone".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 100,
        currency: "IDR".into(),
        customer_id: None,
    };

    // Should return Ok without sending anything.
    handler.handle(&event).unwrap();

    wait_queued(&handler.limiter, 0).await;
    assert_eq!(
        client.attempts.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "no phone must not attempt any send"
    );
}

#[tokio::test]
async fn stock_low_alert_sends_when_below_threshold() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = stock_handler(mock.clone(), 5, "+6289876543210");

    let event = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -1,
        new_qty: 3,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "+6289876543210");
    assert_eq!(msgs[0].template_name, "low_stock_alert");
    assert!(msgs[0].parameters_json.contains("COFFEE"));
    assert!(msgs[0].parameters_json.contains('3'));
}

#[tokio::test]
async fn stock_low_alert_skips_when_above_threshold() {
    // Attempt-counting client + queue drain, as in
    // order_confirmation_skips_when_no_phone: the old sleep-then-
    // assert only killed a threshold-inversion mutant if the spawned
    // send happened to be scheduled inside the 50 ms window.
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 1,
        retry_after_seconds: 0,
    });
    let handler = StockLowAlertHandler::with_limiter(
        client.clone() as Arc<dyn NotificationClient>,
        5,
        "+6281234567890",
        fresh_limiter(),
    );

    let event = StockAdjusted {
        sku: "TEA".into(),
        delta: -2,
        new_qty: 98,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;

    // No alert — stock is still plenty.
    assert_eq!(
        client.attempts.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "above-threshold stock must not attempt any send"
    );
}

#[tokio::test]
async fn stock_low_alert_at_exact_threshold() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = stock_handler(mock.clone(), 5, "+6281234567890");

    let event = StockAdjusted {
        sku: "MILK".into(),
        delta: -95,
        new_qty: 5,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;

    // At threshold (≤ 5), alert should fire.
    assert_eq!(mock.sent_count(), 1);
}

#[tokio::test]
async fn stock_low_alert_zero_stock_fires() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = stock_handler(mock.clone(), 3, "+6281234567890");

    let event = StockAdjusted {
        sku: "SUGAR".into(),
        delta: -10,
        new_qty: 0,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert!(msgs[0].parameters_json.contains("OUT OF STOCK"));
}

#[tokio::test]
async fn payment_receipt_sends_message() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = receipt_handler(mock.clone(), "+628111222333");

    let event = SaleCompleted {
        sale_id: "sale-receipt-1".into(),
        store_id: None,
        line_items: vec![SaleCompletedLine {
            sku: "LATTE".into(),
            qty: 1,
            unit_price_minor: 45000,
            tax_minor: 4500,
            tax_rate_id: Some("tax-ppn".into()),
        }],
        total_minor: 49500,
        currency: "IDR".into(),
        customer_id: Some("cust-1".into()),
    };

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "+628111222333");
    assert_eq!(msgs[0].template_name, "payment_receipt");
    assert!(msgs[0].parameters_json.contains("sale-receipt-1"));
    assert!(msgs[0].parameters_json.contains("IDR"));
}

#[tokio::test]
async fn multiple_handlers_on_same_event() {
    let mock = Arc::new(MockNotificationClient::new());
    let limiter = fresh_limiter();
    let order_handler = OrderConfirmationHandler::with_limiter(
        mock.clone(),
        Some("+628111111111"),
        Arc::clone(&limiter),
    );
    let receipt_handler =
        PaymentReceiptHandler::with_limiter(mock.clone(), "+628222222222", limiter);

    let event = SaleCompleted {
        sale_id: "sale-multi".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 999,
        currency: "IDR".into(),
        customer_id: None,
    };

    order_handler.handle(&event).unwrap();
    receipt_handler.handle(&event).unwrap();
    wait_for_messages(&mock, 2).await;

    let msgs = mock.sent_messages();
    // Both handlers use the same mock, so 2 messages.
    assert_eq!(msgs.len(), 2);
    assert!(msgs.iter().any(|m| m.template_name == "order_confirmed"));
    assert!(msgs.iter().any(|m| m.template_name == "payment_receipt"));
}

#[tokio::test]
async fn handler_logs_error_when_client_fails() {
    // Attempt-counting client + queue drain instead of sleep-then-
    // assert-zero: sent_count==0 after a sleep also held when the
    // first attempt had not run yet, and the redelivery below then
    // passed by being suppressed while the delayed first send
    // succeeded -- the dedupe-release path never exercised. Drain
    // proves attempt 1 finished (and released its claim) before the
    // toggle flips.
    let client = ToggleAcceptedClient::new();
    client
        .failing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let handler = OrderConfirmationHandler::with_limiter(
        client.clone(),
        Some("+6281234567890"),
        fresh_limiter(),
    );

    let event = SaleCompleted {
        sale_id: "sale-fail".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 100,
        currency: "IDR".into(),
        customer_id: None,
    };

    // Handler itself returns Ok (fire-and-forget).
    handler.handle(&event).unwrap();

    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 1, "first send must be attempted");
    // The failed send released its dedupe claim: redelivery sends.
    client
        .failing
        .store(false, std::sync::atomic::Ordering::SeqCst);
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2, "redelivery must re-attempt");
}

#[derive(Debug)]
struct FlakyRateLimitClient {
    attempts: Arc<std::sync::atomic::AtomicUsize>,
    succeed_on_attempt: usize,
    retry_after_seconds: u64,
}

#[async_trait::async_trait]
impl NotificationClient for FlakyRateLimitClient {
    async fn send_template(
        &self,
        _to: &str,
        _template_name: &str,
        _parameters: &[TemplateParameter],
        _language: Option<&str>,
    ) -> crate::NotificationResult<NotificationStatus> {
        let attempt = self
            .attempts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        if attempt >= self.succeed_on_attempt {
            Ok(NotificationStatus {
                message_id: Some("success".into()),
                accepted: true,
                status: "sent".into(),
            })
        } else {
            Err(NotificationError::RateLimited {
                retry_after_seconds: self.retry_after_seconds,
                message: "too many requests".into(),
            })
        }
    }

    async fn send_text(
        &self,
        _to: &str,
        _body: &str,
    ) -> crate::NotificationResult<NotificationStatus> {
        unimplemented!()
    }

    fn verify_webhook_signature(
        &self,
        _payload: &[u8],
        _sig: &str,
    ) -> crate::NotificationResult<bool> {
        Ok(true)
    }
}

#[tokio::test(start_paused = true)]
async fn send_template_retries_on_rate_limit_and_succeeds() {
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 3,
        retry_after_seconds: 0,
    });

    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client.clone() as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_retry",
    )
    .await;

    assert!(res.is_ok());
    assert_eq!(client.attempts.load(std::sync::atomic::Ordering::SeqCst), 3);
}

#[tokio::test(start_paused = true)]
async fn send_template_gives_up_after_max_retries() {
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 10,
        retry_after_seconds: 0,
    });

    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client.clone() as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_retry_failure",
    )
    .await;

    assert!(matches!(res, Err(NotificationError::RateLimited { .. })));
    // 1 initial + 3 retries = 4 attempts total
    assert_eq!(client.attempts.load(std::sync::atomic::Ordering::SeqCst), 4);
}

#[tokio::test(flavor = "current_thread")]
async fn blank_phones_skip_instead_of_sending() {
    // Some("  ") is the env-var-set-but-blank shape; it used to attempt
    // a send to a blank recipient on every sale/stock event.
    //
    // The client must COUNT attempts, not record successes: the mock
    // mirrors production phone validation, so a handler that wrongly
    // attempted a blank send recorded zero messages and this test
    // passed anyway (mutation-proven: removing all three blank checks
    // survived). FlakyRateLimitClient with succeed_on_attempt=1 counts
    // every send_template call with no validation to mask an attempt.
    // Current-thread runtime + yields make the negative deterministic:
    // any spawned send runs to completion before the assertion, with
    // no fixed sleep that a loaded machine could outrun.
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 1,
        retry_after_seconds: 0,
    });
    let dyn_client = client.clone() as Arc<dyn NotificationClient>;
    let order =
        OrderConfirmationHandler::with_limiter(dyn_client.clone(), Some("  "), fresh_limiter());
    let receipt = PaymentReceiptHandler::with_limiter(dyn_client.clone(), "", fresh_limiter());
    let stock = StockLowAlertHandler::with_limiter(dyn_client, 5, " ", fresh_limiter());
    let sale = SaleCompleted {
        sale_id: "sale-blank".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 100,
        currency: "IDR".into(),
        customer_id: None,
    };
    order.handle(&sale).unwrap();
    receipt.handle(&sale).unwrap();
    stock
        .handle(&StockAdjusted {
            sku: "COFFEE".into(),
            delta: -1,
            new_qty: 0,
            reason: "sale".into(),
        })
        .unwrap();
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        client.attempts.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "blank phones must not attempt any send"
    );
}

#[tokio::test]
async fn negative_stock_is_out_of_stock_and_reason_is_sanitized() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = stock_handler(mock.clone(), 5, "+6289876543210");
    handler
        .handle(&StockAdjusted {
            sku: "COFFEE".into(),
            delta: -10,
            new_qty: -3,
            reason: "sale\nadjustment\tmanual".into(),
        })
        .unwrap();
    wait_for_messages(&mock, 1).await;
    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert!(
        msgs[0].parameters_json.contains("OUT OF STOCK"),
        "{}",
        msgs[0].parameters_json
    );
    // Template text params cannot carry newlines/tabs; the client now
    // refuses them, so handlers collapse whitespace instead of losing
    // the alert.
    assert!(
        msgs[0].parameters_json.contains("sale adjustment manual"),
        "{}",
        msgs[0].parameters_json
    );
}

#[tokio::test]
async fn handler_outside_tokio_runtime_does_not_panic() {
    // The event bus is synchronous; if a publisher fires from a thread
    // with no Tokio runtime, tokio::spawn panics into the publisher.
    // Fire-and-forget must degrade to a logged drop, never a crash —
    // and the dropped send must release its dedupe claim so a
    // redelivery on a runtime thread still sends.
    let mock = Arc::new(MockNotificationClient::new());
    let handler = Arc::new(receipt_handler(mock.clone(), "+6281234567890"));
    let event = sale_event("sale-no-runtime", 100);
    let thread_handler = Arc::clone(&handler);
    let thread_event = event.clone();
    std::thread::spawn(move || thread_handler.handle(&thread_event).unwrap())
        .join()
        .unwrap();
    assert_eq!(mock.sent_count(), 0);

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;
    assert_eq!(mock.sent_count(), 1);
}

#[test]
fn spawn_outside_tokio_runtime_is_not_accepted() {
    let limiter = fresh_limiter();
    assert!(!spawn_notification(&limiter, async {}));
    assert_eq!(limiter.queued_count(), 0);
}

fn sale_event(sale_id: &str, total_minor: i64) -> SaleCompleted {
    SaleCompleted {
        sale_id: sale_id.into(),
        store_id: None,
        line_items: vec![],
        total_minor,
        currency: "IDR".into(),
        customer_id: None,
    }
}

#[tokio::test]
async fn duplicate_sale_event_sends_once_per_handler() {
    // At-least-once bus delivery must not WhatsApp the store twice for
    // one sale; a distinct sale still sends.
    let mock = Arc::new(MockNotificationClient::new());
    let handler = order_handler(mock.clone(), Some("+6281234567890"));
    let event = sale_event("sale-dup-1", 700);
    handler.handle(&event).unwrap();
    handler.handle(&event).unwrap();
    handler.handle(&sale_event("sale-dup-2", 700)).unwrap();
    // Drain, not sleep: a wrongly-spawned duplicate reserves its
    // queue slot synchronously in handle(), so queued==0 proves it
    // finished (and would be counted) however loaded the machine is.
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(mock.sent_count(), 2);
}

#[tokio::test]
async fn duplicate_receipt_and_stock_events_send_once() {
    let mock = Arc::new(MockNotificationClient::new());
    let receipt = receipt_handler(mock.clone(), "+628111222333");
    let event = sale_event("sale-dup-receipt", 700);
    receipt.handle(&event).unwrap();
    receipt.handle(&event).unwrap();

    let stock = stock_handler(mock.clone(), 5, "+6289876543210");
    let adjusted = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -1,
        new_qty: 3,
        reason: "sale".into(),
    };
    stock.handle(&adjusted).unwrap();
    stock.handle(&adjusted).unwrap();
    // Distinct content (different resulting quantity) is a new alert.
    stock
        .handle(&StockAdjusted {
            new_qty: 2,
            ..adjusted.clone()
        })
        .unwrap();

    wait_queued(&receipt.limiter, 0).await;
    wait_queued(&stock.limiter, 0).await;
    assert_eq!(mock.sent_count(), 3);
}

#[tokio::test]
async fn failed_send_releases_dedupe_claim_for_redelivery() {
    // Claiming before the send must not turn a failed send into a
    // permanently suppressed notification.
    let client = ToggleAcceptedClient::new();
    client
        .failing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let handler =
        PaymentReceiptHandler::with_limiter(client.clone(), "+628111222333", fresh_limiter());
    let event = sale_event("sale-dup-retry", 700);
    handler.handle(&event).unwrap();
    // Drain proves the failed attempt finished and released its
    // claim before redelivery; a sleep could expire first and let
    // the delayed attempt fake the close-out (see
    // handler_logs_error_when_client_fails).
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 1);
    client
        .failing
        .store(false, std::sync::atomic::Ordering::SeqCst);
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
}

#[tokio::test(start_paused = true)]
async fn rate_limit_backoff_has_a_floor_when_retry_after_is_zero() {
    // Retry-After: 0 used to retry immediately, hammering a provider
    // that just said it is rate-limiting us.
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 2,
        retry_after_seconds: 0,
    });
    let started = tokio::time::Instant::now();
    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_floor",
    )
    .await;
    assert!(res.is_ok());
    assert!(
        started.elapsed() >= Duration::from_secs(1),
        "elapsed {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn backoff_does_not_hold_a_concurrency_permit() {
    // Fill every permit with sends that rate-limit and back off; a
    // fresh send on the same limiter must still go out instead of
    // queueing behind sleeps.
    let limiter = fresh_limiter();
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for _ in 0..MAX_CONCURRENT_NOTIFICATIONS {
        let client = Arc::new(FlakyRateLimitClient {
            attempts: Arc::clone(&attempts),
            succeed_on_attempt: 2,
            retry_after_seconds: 3,
        }) as Arc<dyn NotificationClient>;
        let task_limiter = Arc::clone(&limiter);
        assert!(spawn_notification(&limiter, async move {
            let _ = send_template_with_retry(
                &task_limiter,
                &client,
                "+62812345",
                "order_confirmed",
                &[],
                None,
                "test_permit",
            )
            .await;
        }));
    }
    // Every permit-holder has attempted once and is now backing off.
    wait_for_attempts(&attempts, MAX_CONCURRENT_NOTIFICATIONS).await;
    let mock = Arc::new(MockNotificationClient::new());
    let client = mock.clone() as Arc<dyn NotificationClient>;
    let task_limiter = Arc::clone(&limiter);
    assert!(spawn_notification(&limiter, async move {
        let _ = send_template_with_retry(
            &task_limiter,
            &client,
            "+6281234567890",
            "order_confirmed",
            &[],
            None,
            "test_permit_fresh",
        )
        .await;
    }));
    // wait_for_messages gives up after 2 s, before the 3 s backoffs
    // end: arriving at all proves the fresh send did not queue
    // behind the sleeps.
    wait_for_messages(&mock, 1).await;
    assert_eq!(
        mock.sent_count(),
        1,
        "fresh send queued behind backoff sleeps"
    );
}

#[tokio::test]
async fn spawn_queue_is_bounded_and_drops_overflow() {
    // An event burst must not spawn unbounded tasks waiting on the
    // semaphore; overflow is dropped (and logged), never queued.
    // Acceptance is reported synchronously, so the admitted count is
    // exact rather than sampled after a sleep.
    let limiter = fresh_limiter();
    let executed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (gate_tx, gate_rx) = tokio::sync::watch::channel(false);
    let mut accepted = 0;
    for _ in 0..74 {
        let executed = Arc::clone(&executed);
        let mut gate_rx = gate_rx.clone();
        if spawn_notification(&limiter, async move {
            let _ = gate_rx.wait_for(|open| *open).await;
            executed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }) {
            accepted += 1;
        }
    }
    assert_eq!(accepted, MAX_QUEUED_NOTIFICATIONS);
    gate_tx.send(true).unwrap();
    wait_for_attempts(&executed, MAX_QUEUED_NOTIFICATIONS).await;
    wait_queued(&limiter, 0).await;
    assert_eq!(
        executed.load(std::sync::atomic::Ordering::SeqCst),
        MAX_QUEUED_NOTIFICATIONS
    );
}

/// Occupy the only queue slot of a cap-1 limiter with a gated task;
/// opening the returned gate lets it finish and frees the slot.
fn fill_single_queue_slot(limiter: &Arc<NotificationLimiter>) -> tokio::sync::watch::Sender<bool> {
    let (gate_tx, gate_rx) = tokio::sync::watch::channel(false);
    let mut gate_rx = gate_rx;
    assert!(spawn_notification(limiter, async move {
        let _ = gate_rx.wait_for(|open| *open).await;
    }));
    gate_tx
}

#[tokio::test]
async fn queue_full_drop_releases_dedupe_claim_for_redelivery() {
    // A send dropped because the spawn queue is full never ran, so
    // its dedupe claim must be released: redelivery after the queue
    // drains sends instead of being suppressed for the whole dedupe
    // window. All three handlers share the spawn path; pin each.
    let mock = Arc::new(MockNotificationClient::new());
    let limiter = NotificationLimiter::new(MAX_CONCURRENT_NOTIFICATIONS, 1);
    let gate = fill_single_queue_slot(&limiter);
    let receipt =
        PaymentReceiptHandler::with_limiter(mock.clone(), "+628111222333", Arc::clone(&limiter));
    let event = sale_event("sale-queue-full", 700);
    receipt.handle(&event).unwrap();
    assert_eq!(mock.sent_count(), 0);
    gate.send(true).unwrap();
    wait_queued(&limiter, 0).await;
    receipt.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;
    assert_eq!(mock.sent_count(), 1);

    let mock = Arc::new(MockNotificationClient::new());
    let limiter = NotificationLimiter::new(MAX_CONCURRENT_NOTIFICATIONS, 1);
    let gate = fill_single_queue_slot(&limiter);
    let order = OrderConfirmationHandler::with_limiter(
        mock.clone(),
        Some("+6281234567890"),
        Arc::clone(&limiter),
    );
    let event = sale_event("sale-queue-full-order", 700);
    order.handle(&event).unwrap();
    assert_eq!(mock.sent_count(), 0);
    gate.send(true).unwrap();
    wait_queued(&limiter, 0).await;
    order.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;
    assert_eq!(mock.sent_count(), 1);

    let mock = Arc::new(MockNotificationClient::new());
    let limiter = NotificationLimiter::new(MAX_CONCURRENT_NOTIFICATIONS, 1);
    let gate = fill_single_queue_slot(&limiter);
    let stock =
        StockLowAlertHandler::with_limiter(mock.clone(), 5, "+6289876543210", Arc::clone(&limiter));
    let adjusted = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -1,
        new_qty: 3,
        reason: "sale".into(),
    };
    stock.handle(&adjusted).unwrap();
    assert_eq!(mock.sent_count(), 0);
    gate.send(true).unwrap();
    wait_queued(&limiter, 0).await;
    stock.handle(&adjusted).unwrap();
    wait_for_messages(&mock, 1).await;
    assert_eq!(mock.sent_count(), 1);
}

#[derive(Debug)]
struct ToggleAcceptedClient {
    accepted: std::sync::atomic::AtomicBool,
    failing: std::sync::atomic::AtomicBool,
    attempts: Arc<std::sync::atomic::AtomicUsize>,
}

impl ToggleAcceptedClient {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            accepted: std::sync::atomic::AtomicBool::new(false),
            failing: std::sync::atomic::AtomicBool::new(false),
            attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        })
    }

    fn attempt_count(&self) -> usize {
        self.attempts.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl NotificationClient for ToggleAcceptedClient {
    async fn send_template(
        &self,
        _to: &str,
        _template_name: &str,
        _parameters: &[TemplateParameter],
        _language: Option<&str>,
    ) -> crate::NotificationResult<NotificationStatus> {
        self.attempts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(NotificationError::Api("toggle failure".into()));
        }
        Ok(NotificationStatus {
            message_id: None,
            accepted: self.accepted.load(std::sync::atomic::Ordering::SeqCst),
            status: "pacing_hold".into(),
        })
    }

    async fn send_text(
        &self,
        _to: &str,
        _body: &str,
    ) -> crate::NotificationResult<NotificationStatus> {
        unimplemented!()
    }

    fn verify_webhook_signature(
        &self,
        _payload: &[u8],
        _sig: &str,
    ) -> crate::NotificationResult<bool> {
        Ok(true)
    }
}

#[tokio::test]
async fn not_accepted_send_releases_dedupe_claim_for_all_handlers() {
    // An Ok status with accepted == false (template pacing hold) is
    // not a sent message: the claim must be released so redelivery
    // retries, for every handler. Once accepted, duplicates are
    // suppressed again.
    let client = ToggleAcceptedClient::new();
    let receipt =
        PaymentReceiptHandler::with_limiter(client.clone(), "+628111222333", fresh_limiter());
    let event = sale_event("sale-not-accepted", 700);
    receipt.handle(&event).unwrap();
    wait_queued(&receipt.limiter, 0).await;
    assert_eq!(client.attempt_count(), 1);
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    receipt.handle(&event).unwrap();
    wait_queued(&receipt.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
    receipt.handle(&event).unwrap();
    wait_queued(&receipt.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);

    let client = ToggleAcceptedClient::new();
    let order = OrderConfirmationHandler::with_limiter(
        client.clone(),
        Some("+6281234567890"),
        fresh_limiter(),
    );
    let event = sale_event("sale-not-accepted-order", 700);
    order.handle(&event).unwrap();
    wait_queued(&order.limiter, 0).await;
    assert_eq!(client.attempt_count(), 1);
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    order.handle(&event).unwrap();
    wait_queued(&order.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
    order.handle(&event).unwrap();
    wait_queued(&order.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);

    let client = ToggleAcceptedClient::new();
    let stock =
        StockLowAlertHandler::with_limiter(client.clone(), 5, "+6289876543210", fresh_limiter());
    let adjusted = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -1,
        new_qty: 3,
        reason: "sale".into(),
    };
    stock.handle(&adjusted).unwrap();
    wait_queued(&stock.limiter, 0).await;
    assert_eq!(client.attempt_count(), 1);
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    stock.handle(&adjusted).unwrap();
    wait_queued(&stock.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
    stock.handle(&adjusted).unwrap();
    wait_queued(&stock.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
}

/// Client whose first send panics (a provider-client bug, a poisoned
/// lock inside the client, ...) and whose later sends are accepted.
#[derive(Debug)]
struct PanicOnceClient {
    attempts: Arc<std::sync::atomic::AtomicUsize>,
}

#[async_trait::async_trait]
impl NotificationClient for PanicOnceClient {
    async fn send_template(
        &self,
        _to: &str,
        _template_name: &str,
        _parameters: &[TemplateParameter],
        _language: Option<&str>,
    ) -> crate::NotificationResult<NotificationStatus> {
        let attempt = self
            .attempts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        assert!(attempt > 1, "injected send panic");
        Ok(NotificationStatus {
            message_id: Some("wamid.panic-once".into()),
            accepted: true,
            status: "accepted".into(),
        })
    }

    async fn send_text(
        &self,
        _to: &str,
        _body: &str,
    ) -> crate::NotificationResult<NotificationStatus> {
        unimplemented!()
    }

    fn verify_webhook_signature(
        &self,
        _payload: &[u8],
        _sig: &str,
    ) -> crate::NotificationResult<bool> {
        Ok(true)
    }
}

#[tokio::test]
async fn panicked_send_releases_dedupe_claim_for_redelivery() {
    // Failure injection: the spawned send task panics before any
    // Ok/Err outcome exists, so the match arms that release the
    // dedupe claim on failure never run. The claim must still be
    // released (the queue slot already is, via Drop): nothing was
    // sent, so a redelivery inside the window must retry instead
    // of being suppressed as a duplicate of a message that never
    // went out. Once the retry is accepted, duplicates suppress.
    let client = Arc::new(PanicOnceClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
    });
    let handler =
        PaymentReceiptHandler::with_limiter(client.clone(), "+628111222333", fresh_limiter());
    let event = sale_event("sale-panic-retry", 700);
    handler.handle(&event).unwrap();
    // Drain proves the panicked task finished (its queue slot was
    // released on unwind) before redelivery.
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempts.load(std::sync::atomic::Ordering::SeqCst), 1);
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(
        client.attempts.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "redelivery after a panicked send must retry"
    );
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[test]
fn dedupe_claim_expires_at_window_boundary() {
    let dedupe = EventDedupe::default();
    let t0 = Instant::now();
    assert!(dedupe.claim_at("key", t0).is_some());
    assert!(
        dedupe
            .claim_at("key", t0 + DEDUPE_WINDOW - Duration::from_secs(1))
            .is_none()
    );
    // At the boundary the fingerprint has expired: a genuinely
    // repeated identical event alerts again.
    let claim = dedupe
        .claim_at("key", t0 + DEDUPE_WINDOW)
        .expect("expired claim re-claims");
    assert!(
        dedupe
            .claim_at("key", t0 + DEDUPE_WINDOW + Duration::from_secs(1))
            .is_none()
    );
    dedupe.release("key", claim);
    assert!(
        dedupe
            .claim_at("key", t0 + DEDUPE_WINDOW + Duration::from_secs(1))
            .is_some()
    );
}

#[test]
fn dedupe_capacity_evicts_oldest_claim_first() {
    let dedupe = EventDedupe::default();
    let t0 = Instant::now();
    for i in 0..DEDUPE_CAPACITY {
        assert!(dedupe.claim_at(&format!("key-{i}"), t0).is_some());
    }
    assert!(dedupe.claim_at("key-0", t0).is_none());
    // One past capacity evicts the oldest claim, not a recent one.
    assert!(dedupe.claim_at("key-overflow", t0).is_some());
    assert!(dedupe.claim_at("key-0", t0).is_some());
    assert!(dedupe.claim_at("key-2", t0).is_none());
    assert!(dedupe.claim_at("key-overflow", t0).is_none());
}

#[tokio::test]
async fn dedupe_key_distinguishes_event_content() {
    // Same identity, different content is a different notification:
    // suppressing it would lose a real alert.
    let mock = Arc::new(MockNotificationClient::new());
    let order = order_handler(mock.clone(), Some("+6281234567890"));
    order.handle(&sale_event("sale-key", 700)).unwrap();
    order.handle(&sale_event("sale-key", 800)).unwrap();
    let mut with_line = sale_event("sale-key", 700);
    with_line.line_items.push(SaleCompletedLine {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 700,
        tax_minor: 0,
        tax_rate_id: None,
    });
    order.handle(&with_line).unwrap();
    wait_for_messages(&mock, 3).await;
    assert_eq!(mock.sent_count(), 3);

    let mock = Arc::new(MockNotificationClient::new());
    let receipt = receipt_handler(mock.clone(), "+628111222333");
    receipt.handle(&sale_event("sale-key", 700)).unwrap();
    let mut other_currency = sale_event("sale-key", 700);
    other_currency.currency = "USD".into();
    receipt.handle(&other_currency).unwrap();
    wait_for_messages(&mock, 2).await;
    assert_eq!(mock.sent_count(), 2);

    let mock = Arc::new(MockNotificationClient::new());
    let stock = stock_handler(mock.clone(), 5, "+6289876543210");
    let adjusted = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -1,
        new_qty: 3,
        reason: "sale".into(),
    };
    stock.handle(&adjusted).unwrap();
    stock
        .handle(&StockAdjusted {
            reason: "damage".into(),
            ..adjusted.clone()
        })
        .unwrap();
    stock
        .handle(&StockAdjusted {
            delta: -2,
            ..adjusted.clone()
        })
        .unwrap();
    wait_for_messages(&mock, 3).await;
    assert_eq!(mock.sent_count(), 3);
}

#[tokio::test(start_paused = true)]
async fn rate_limit_backoff_is_capped_at_max_delay() {
    // A provider asking for an hour must not park the retry for an
    // hour; the backoff caps at MAX_RETRY_DELAY_SECS.
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 2,
        retry_after_seconds: 3600,
    });
    let started = tokio::time::Instant::now();
    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_cap",
    )
    .await;
    assert!(res.is_ok());
    assert_eq!(started.elapsed(), Duration::from_secs(MAX_RETRY_DELAY_SECS));
}

#[tokio::test]
async fn closed_semaphore_surfaces_as_api_error() {
    let limiter = fresh_limiter();
    limiter.semaphore.close();
    let mock = Arc::new(MockNotificationClient::new());
    let client = mock.clone() as Arc<dyn NotificationClient>;
    let res = send_template_with_retry(
        &limiter,
        &client,
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_closed",
    )
    .await;
    assert!(
        matches!(&res, Err(NotificationError::Api(message)) if message.contains("semaphore closed")),
        "{res:?}"
    );
    assert_eq!(mock.sent_count(), 0);
}

#[test]
fn production_handlers_share_one_global_limiter() {
    // The concurrency/queue caps only bound the whole process if
    // every production handler shares the one global limiter; tests
    // opt out explicitly via with_limiter.
    let mock = Arc::new(MockNotificationClient::new());
    let order = OrderConfirmationHandler::new(mock.clone(), Some("+6281234567890"));
    let receipt = PaymentReceiptHandler::new(mock.clone(), "+628111222333");
    let stock = StockLowAlertHandler::new(mock, 5, "+6289876543210");
    assert!(Arc::ptr_eq(&order.limiter, &receipt.limiter));
    assert!(Arc::ptr_eq(&receipt.limiter, &stock.limiter));
    assert!(Arc::ptr_eq(&order.limiter, &NotificationLimiter::global()));
}

#[tokio::test]
async fn failed_stock_alert_releases_dedupe_claim_for_redelivery() {
    // The receipt handler's failed-send release is pinned above; the
    // stock handler has its own Err arm. If it kept the claim, a
    // transient provider failure would suppress the low-stock alert
    // for the whole dedupe window even though nothing was sent.
    let client = ToggleAcceptedClient::new();
    client
        .failing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let handler =
        StockLowAlertHandler::with_limiter(client.clone(), 5, "+6289876543210", fresh_limiter());
    let event = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -1,
        new_qty: 3,
        reason: "sale".into(),
    };
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 1);
    client
        .failing
        .store(false, std::sync::atomic::Ordering::SeqCst);
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
    // Once accepted, the same event is a duplicate again.
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
}

#[test]
fn notification_handlers_carry_registry_classification() {
    // scripts/handler-classification.json is the census contract
    // (ADR-62 D4): all three WhatsApp handlers are registered as
    // command_contributor. handler_type() must agree with the
    // registry, or a future mechanical gate reads a different seam
    // classification than the census declares.
    let mock = Arc::new(MockNotificationClient::new());
    let order = order_handler(mock.clone(), Some("+6281234567890"));
    let receipt = receipt_handler(mock.clone(), "+6281234567890");
    let stock = stock_handler(mock, 5, "+6289876543210");
    assert_eq!(
        EventHandler::<SaleCompleted>::handler_type(&order),
        HandlerType::CommandContributor
    );
    assert_eq!(
        EventHandler::<SaleCompleted>::handler_type(&receipt),
        HandlerType::CommandContributor
    );
    assert_eq!(
        EventHandler::<StockAdjusted>::handler_type(&stock),
        HandlerType::CommandContributor
    );
}

#[tokio::test]
async fn stock_low_alert_blank_sku_and_reason_become_dash_parameters() {
    // Meta template text parameters must be non-empty without
    // newlines/tabs, and the client validation refuses anything
    // else before the network. A whitespace-only SKU or an empty
    // adjustment reason must therefore collapse to the "-"
    // placeholder instead of losing the whole low-stock alert to
    // that refusal.
    let mock = Arc::new(MockNotificationClient::new());
    let handler = stock_handler(mock.clone(), 5, "+6289876543210");

    let event = StockAdjusted {
        sku: " \n\t ".into(),
        delta: -1,
        new_qty: 3,
        reason: String::default(),
    };

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1, "blank fields must not lose the alert");
    assert_eq!(
        msgs[0].parameters_json.matches("\"-\"").count(),
        2,
        "both blank parameters render as the dash placeholder: {}",
        msgs[0].parameters_json
    );
}

#[tokio::test]
async fn dedupe_key_distinguishes_remaining_event_content() {
    // Mutation survivors: the order key's currency, the receipt
    // key's sale_id and total, and the stock key's sku could each be
    // dropped from the fingerprint without any test noticing, which
    // would suppress a genuinely different notification as a
    // duplicate. The order key's field separator matters too:
    // sale "sale-1" totalling 23 and sale "sale-" totalling 123
    // concatenate to the same string without it.
    let mock = Arc::new(MockNotificationClient::new());
    let order = order_handler(mock.clone(), Some("+6281234567890"));
    order.handle(&sale_event("sale-key", 700)).unwrap();
    let mut other_currency = sale_event("sale-key", 700);
    other_currency.currency = "USD".into();
    order.handle(&other_currency).unwrap();
    order.handle(&sale_event("sale-1", 23)).unwrap();
    order.handle(&sale_event("sale-", 123)).unwrap();
    wait_queued(&order.limiter, 0).await;
    assert_eq!(mock.sent_count(), 4);

    let mock = Arc::new(MockNotificationClient::new());
    let receipt = receipt_handler(mock.clone(), "+628111222333");
    receipt.handle(&sale_event("sale-a", 700)).unwrap();
    receipt.handle(&sale_event("sale-b", 700)).unwrap();
    receipt.handle(&sale_event("sale-a", 800)).unwrap();
    wait_queued(&receipt.limiter, 0).await;
    assert_eq!(mock.sent_count(), 3);

    let mock = Arc::new(MockNotificationClient::new());
    let stock = stock_handler(mock.clone(), 5, "+6289876543210");
    let adjusted = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -1,
        new_qty: 3,
        reason: "sale".into(),
    };
    stock.handle(&adjusted).unwrap();
    stock
        .handle(&StockAdjusted {
            sku: "TEA".into(),
            ..adjusted.clone()
        })
        .unwrap();
    wait_queued(&stock.limiter, 0).await;
    assert_eq!(mock.sent_count(), 2);
}

#[tokio::test]
async fn failed_order_confirmation_releases_dedupe_claim_for_redelivery() {
    // The receipt and stock handlers' failed-send release is pinned
    // above; the order handler has its own Err arm. If it kept the
    // claim, a transient provider failure would suppress the order
    // confirmation for the whole dedupe window even though nothing
    // was sent (mutation survivor).
    let client = ToggleAcceptedClient::new();
    client
        .failing
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let handler = OrderConfirmationHandler::with_limiter(
        client.clone(),
        Some("+6281234567890"),
        fresh_limiter(),
    );
    let event = sale_event("sale-order-retry", 700);
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 1);
    client
        .failing
        .store(false, std::sync::atomic::Ordering::SeqCst);
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
    // Once accepted, the same event is a duplicate again.
    handler.handle(&event).unwrap();
    wait_queued(&handler.limiter, 0).await;
    assert_eq!(client.attempt_count(), 2);
}

#[tokio::test]
async fn duplicate_is_suppressed_while_first_send_is_in_flight() {
    // The claim is taken synchronously in handle(), before the send
    // runs: a redelivery arriving while the first send is still
    // queued behind the concurrency semaphore must not spawn a
    // second send. A zero-permit limiter holds the first send
    // in flight deterministically; releasing one permit lets
    // exactly one attempt through.
    let client = ToggleAcceptedClient::new();
    client
        .accepted
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let limiter = NotificationLimiter::new(0, MAX_QUEUED_NOTIFICATIONS);
    let handler =
        PaymentReceiptHandler::with_limiter(client.clone(), "+628111222333", Arc::clone(&limiter));
    let event = sale_event("sale-in-flight", 700);
    handler.handle(&event).unwrap();
    handler.handle(&event).unwrap();
    assert_eq!(client.attempt_count(), 0);
    limiter.semaphore.add_permits(1);
    wait_queued(&limiter, 0).await;
    assert_eq!(client.attempt_count(), 1);
}

#[test]
fn stale_release_must_not_clobber_a_newer_claim() {
    // A send can outlive its dedupe claim: the window expires (or
    // capacity evicts the fingerprint), a redelivery claims the key
    // again and sends, and only then does the first send fail and
    // release. Releasing by key alone would delete the newer claim
    // and let a third delivery duplicate the message.
    let dedupe = EventDedupe::default();
    let t0 = Instant::now();
    let stale = dedupe.claim_at("key", t0).expect("first claim");
    let newer = dedupe
        .claim_at("key", t0 + DEDUPE_WINDOW)
        .expect("re-claim after expiry");
    assert_ne!(stale, newer);
    dedupe.release("key", stale);
    assert!(
        dedupe.claim_at("key", t0 + DEDUPE_WINDOW).is_none(),
        "stale release deleted the newer claim"
    );
    // The newer claim's own release still frees the key.
    dedupe.release("key", newer);
    assert!(dedupe.claim_at("key", t0 + DEDUPE_WINDOW).is_some());
}

/// Mutation pins (2026-12-29 slice): the order-confirmation send used
/// to be asserted only by template name and recipient, so swapping
/// the language to "en" or rendering the sale total as the item
/// count both survived the suite. A padded configured phone must
/// also reach the client trimmed, or strict E.164 validation in
/// the real client refuses every confirmation.
#[tokio::test]
async fn order_confirmation_params_language_and_padded_phone_are_exact() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = order_handler(mock.clone(), Some("  +6281234567890  "));
    let mut event = sale_event("sale-exact-1", 12_345);
    event.line_items = vec![
        SaleCompletedLine {
            sku: "COFFEE".into(),
            qty: 1,
            unit_price_minor: 6_000,
            tax_minor: 0,
            tax_rate_id: None,
        },
        SaleCompletedLine {
            sku: "TEA".into(),
            qty: 1,
            unit_price_minor: 6_345,
            tax_minor: 0,
            tax_rate_id: None,
        },
    ];

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "+6281234567890", "configured phone is trimmed");
    assert_eq!(msgs[0].language.as_deref(), Some("id"));
    let params: serde_json::Value = serde_json::from_str(&msgs[0].parameters_json).unwrap();
    assert_eq!(params[0]["text"], "#sale-exact-1");
    assert_eq!(params[1]["text"], "2 item(s)", "item count, not the total");
    assert_eq!(params[2]["type"], "currency");
    assert_eq!(params[2]["currency_code"], "IDR");
    assert_eq!(params[2]["amount_1000"], 12_345_000);
}

/// Mutation pins: swapping qty/threshold in the rendered alert text
/// and sending to the untrimmed manager phone both survived; the
/// language was likewise unasserted for this handler.
#[tokio::test]
async fn stock_low_alert_params_language_and_padded_phone_are_exact() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = stock_handler(mock.clone(), 5, "  +6289876543210  ");
    let event = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -2,
        new_qty: 3,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "+6289876543210", "manager phone is trimmed");
    assert_eq!(msgs[0].language.as_deref(), Some("id"));
    let params: serde_json::Value = serde_json::from_str(&msgs[0].parameters_json).unwrap();
    assert_eq!(params[0]["text"], "COFFEE");
    assert_eq!(params[1]["text"], "3 remaining (threshold: 5)");
    assert_eq!(params[2]["text"], "sale");
    assert_eq!(params[3]["text"], "Low Stock");
}

/// Mutation pins: sending the receipt to the untrimmed configured
/// phone survived (a padded config value would then be refused by
/// strict E.164 validation in the real client and no receipt would
/// ever arrive); language and currency amount were unasserted.
#[tokio::test]
async fn payment_receipt_params_language_and_padded_phone_are_exact() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = receipt_handler(mock.clone(), "  +6281234567890  ");

    handler
        .handle(&sale_event("sale-receipt-1", 50_000))
        .unwrap();
    wait_for_messages(&mock, 1).await;

    let msgs = mock.sent_messages();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].to, "+6281234567890", "recipient phone is trimmed");
    assert_eq!(msgs[0].template_name, "payment_receipt");
    assert_eq!(msgs[0].language.as_deref(), Some("id"));
    let params: serde_json::Value = serde_json::from_str(&msgs[0].parameters_json).unwrap();
    assert_eq!(params[0]["text"], "#sale-receipt-1");
    assert_eq!(params[1]["type"], "currency");
    assert_eq!(params[1]["currency_code"], "IDR");
    assert_eq!(params[1]["amount_1000"], 50_000_000);
}

/// Mutation pins (2026-12-30 slice): every bound below was asserted
/// only through the constant itself (queue/capacity/window/backoff
/// tests all read the constant they grade), so an off-by-one drift
/// in any of them survived the whole suite. These are the
/// operator-facing caps: concurrency, queue depth, retry count and
/// delay bounds, and the dedupe memory/window. Pin the exact values
/// so changing one is a deliberate, reviewed act.
#[test]
fn notification_bounds_are_exact() {
    assert_eq!(MAX_CONCURRENT_NOTIFICATIONS, 16);
    assert_eq!(MAX_QUEUED_NOTIFICATIONS, 64);
    assert_eq!(MAX_RATE_LIMIT_RETRIES, 3);
    assert_eq!(MIN_RETRY_DELAY_SECS, 1);
    assert_eq!(MAX_RETRY_DELAY_SECS, 60);
    assert_eq!(DEDUPE_CAPACITY, 256);
    assert_eq!(DEDUPE_WINDOW.as_secs(), 600);
}

/// Mutation pin: the floor (Retry-After: 0) and cap (3600) backoff
/// tests both pass if the delay is clamped to always-max, which
/// would park every rate-limited retry for a full minute. A
/// mid-range Retry-After must be honoured exactly.
#[tokio::test(start_paused = true)]
async fn rate_limit_backoff_uses_retry_after_inside_bounds() {
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 2,
        retry_after_seconds: 5,
    });
    let started = tokio::time::Instant::now();
    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_mid_backoff",
    )
    .await;
    assert!(res.is_ok());
    assert_eq!(started.elapsed(), Duration::from_secs(5));
}

/// Mutation pin: exhausting the retries returned the provider's
/// RateLimited error, but only the variant was asserted — zeroing
/// `retry_after_seconds` on the way out survived, which would tell
/// any caller that honours it to retry immediately.
#[tokio::test(start_paused = true)]
async fn retry_exhaustion_preserves_rate_limit_details() {
    let client = Arc::new(FlakyRateLimitClient {
        attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        succeed_on_attempt: 10,
        retry_after_seconds: 7,
    });
    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client.clone() as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_exhaustion_details",
    )
    .await;
    assert!(
        matches!(
            &res,
            Err(NotificationError::RateLimited {
                retry_after_seconds: 7,
                message,
            }) if message == "too many requests"
        ),
        "{res:?}"
    );
    assert_eq!(client.attempts.load(std::sync::atomic::Ordering::SeqCst), 4);
}

/// A client that blocks inside `send_template` until the gate opens,
/// counting how many sends have entered it.
#[derive(Debug)]
struct GatedClient {
    entered: Arc<std::sync::atomic::AtomicUsize>,
    gate: std::sync::Mutex<tokio::sync::watch::Receiver<bool>>,
}

#[async_trait::async_trait]
impl NotificationClient for GatedClient {
    async fn send_template(
        &self,
        _to: &str,
        _template_name: &str,
        _parameters: &[TemplateParameter],
        _language: Option<&str>,
    ) -> crate::NotificationResult<NotificationStatus> {
        self.entered
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut gate = self.gate.lock().unwrap().clone();
        let _ = gate.wait_for(|open| *open).await;
        Ok(NotificationStatus {
            message_id: Some("gated".into()),
            accepted: true,
            status: "sent".into(),
        })
    }

    async fn send_text(
        &self,
        _to: &str,
        _body: &str,
    ) -> crate::NotificationResult<NotificationStatus> {
        unimplemented!()
    }

    fn verify_webhook_signature(
        &self,
        _payload: &[u8],
        _sig: &str,
    ) -> crate::NotificationResult<bool> {
        Ok(true)
    }
}

/// Mutation pin: dropping the concurrency permit before the send
/// (instead of holding it for the attempt, releasing only for the
/// backoff sleep) survived — the cap then bounds nothing. With one
/// permit and the first send blocked inside the client, a second
/// send must not enter the client until the first finishes.
/// Current-thread runtime + yields make the negative deterministic.
#[tokio::test(flavor = "current_thread")]
async fn concurrency_permit_is_held_for_the_whole_send() {
    let limiter = NotificationLimiter::new(1, MAX_QUEUED_NOTIFICATIONS);
    let (gate_tx, gate_rx) = tokio::sync::watch::channel(false);
    let client = Arc::new(GatedClient {
        entered: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        gate: std::sync::Mutex::new(gate_rx),
    });
    let spawn_send = |limiter: Arc<NotificationLimiter>, client: Arc<GatedClient>| {
        tokio::spawn(async move {
            send_template_with_retry(
                &limiter,
                &(client as Arc<dyn NotificationClient>),
                "+62812345",
                "order_confirmed",
                &[],
                None,
                "test_permit_held",
            )
            .await
        })
    };
    let first = spawn_send(Arc::clone(&limiter), Arc::clone(&client));
    let second = spawn_send(Arc::clone(&limiter), Arc::clone(&client));

    for _ in 0..1_000 {
        if client.entered.load(std::sync::atomic::Ordering::SeqCst) >= 1 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        client.entered.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "first send must enter the client"
    );
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        client.entered.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "second send entered the client while the first held the only permit"
    );

    gate_tx.send(true).unwrap();
    assert!(first.await.unwrap().is_ok());
    assert!(second.await.unwrap().is_ok());
    assert_eq!(client.entered.load(std::sync::atomic::Ordering::SeqCst), 2);
}

/// One scripted send outcome, consumed in attempt order.
#[derive(Debug, Clone)]
enum ScriptedOutcome {
    RateLimited(u64, &'static str),
    Api(&'static str),
}

/// A client whose per-attempt outcomes differ, unlike
/// `FlakyRateLimitClient` (same Retry-After and message every
/// attempt): identical outcomes cannot distinguish "honour each
/// attempt's Retry-After / surface the last error" from "reuse the
/// first attempt's values throughout".
#[derive(Debug)]
struct ScriptedClient {
    attempts: Arc<std::sync::atomic::AtomicUsize>,
    outcomes: std::sync::Mutex<std::collections::VecDeque<ScriptedOutcome>>,
}

impl ScriptedClient {
    fn new(outcomes: Vec<ScriptedOutcome>) -> Arc<Self> {
        Arc::new(Self {
            attempts: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            outcomes: std::sync::Mutex::new(outcomes.into()),
        })
    }
}

#[async_trait::async_trait]
impl NotificationClient for ScriptedClient {
    async fn send_template(
        &self,
        _to: &str,
        _template_name: &str,
        _parameters: &[TemplateParameter],
        _language: Option<&str>,
    ) -> crate::NotificationResult<NotificationStatus> {
        self.attempts
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match self.outcomes.lock().unwrap().pop_front() {
            Some(ScriptedOutcome::RateLimited(retry_after_seconds, message)) => {
                Err(NotificationError::RateLimited {
                    retry_after_seconds,
                    message: message.into(),
                })
            }
            Some(ScriptedOutcome::Api(message)) => Err(NotificationError::Api(message.into())),
            None => Ok(NotificationStatus {
                message_id: Some("scripted".into()),
                accepted: true,
                status: "sent".into(),
            }),
        }
    }

    async fn send_text(
        &self,
        _to: &str,
        _body: &str,
    ) -> crate::NotificationResult<NotificationStatus> {
        unimplemented!()
    }

    fn verify_webhook_signature(
        &self,
        _payload: &[u8],
        _sig: &str,
    ) -> crate::NotificationResult<bool> {
        Ok(true)
    }
}

/// Mutation pin: with a different Retry-After per attempt, each
/// backoff must use that attempt's value (2 + 3 + 5 = 10s, not the
/// first value repeated), and exhaustion must surface the LAST
/// attempt's error (7s / "last"), not the first rate-limit seen.
#[tokio::test(start_paused = true)]
async fn retry_backoff_and_exhaustion_use_each_attempts_own_values() {
    let client = ScriptedClient::new(vec![
        ScriptedOutcome::RateLimited(2, "first"),
        ScriptedOutcome::RateLimited(3, "second"),
        ScriptedOutcome::RateLimited(5, "third"),
        ScriptedOutcome::RateLimited(7, "last"),
    ]);
    let started = tokio::time::Instant::now();
    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client.clone() as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_scripted_exhaustion",
    )
    .await;
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(10),
        "backoffs must honour each attempt's own Retry-After"
    );
    assert!(
        matches!(
            &res,
            Err(NotificationError::RateLimited {
                retry_after_seconds: 7,
                message,
            }) if message == "last"
        ),
        "exhaustion must surface the last attempt's error: {res:?}"
    );
    assert_eq!(client.attempts.load(std::sync::atomic::Ordering::SeqCst), 4);
}

/// Failure injection: a rate-limit followed by a non-rate-limit
/// error stops retrying at once and surfaces that error — the
/// retry loop must not keep backing off (or re-label the failure
/// as rate limiting) once the provider answers differently.
#[tokio::test(start_paused = true)]
async fn rate_limit_then_api_error_stops_retrying_and_surfaces_api_error() {
    let client = ScriptedClient::new(vec![
        ScriptedOutcome::RateLimited(2, "slow down"),
        ScriptedOutcome::Api("template rejected"),
    ]);
    let started = tokio::time::Instant::now();
    let res = send_template_with_retry(
        &fresh_limiter(),
        &(client.clone() as Arc<dyn NotificationClient>),
        "+62812345",
        "order_confirmed",
        &[],
        None,
        "test_scripted_api_after_rate_limit",
    )
    .await;
    assert_eq!(started.elapsed(), Duration::from_secs(2));
    assert!(
        matches!(&res, Err(NotificationError::Api(message)) if message == "template rejected"),
        "{res:?}"
    );
    assert_eq!(client.attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[test]
fn accepted_send_refreshes_dedupe_window_from_acceptance() {
    // The dedupe timestamp is taken at claim time, before the send
    // queues behind the semaphore and backs off on rate limits. A
    // send accepted after the window has elapsed since the claim
    // must still suppress redelivery for a window from acceptance:
    // otherwise the first redelivery after a slow-but-accepted send
    // duplicates a message the provider already took. The stale
    // release path is already token-scoped for sends that outlive
    // their claim; acceptance is its twin.
    let dedupe = Arc::new(EventDedupe::default());
    let t0 = Instant::now();
    let claim = dedupe.claim_at("key", t0).expect("first claim");
    let mut guard = ClaimGuard::new(Arc::clone(&dedupe), "key".to_string(), claim);
    let accepted_at = t0 + DEDUPE_WINDOW + Duration::from_secs(60);
    guard.disarm_at(accepted_at);
    assert!(
        dedupe.claim_at("key", accepted_at).is_none(),
        "redelivery right after a slow accepted send must stay suppressed"
    );
    assert!(
        dedupe
            .claim_at("key", accepted_at + DEDUPE_WINDOW - Duration::from_secs(1))
            .is_none(),
        "suppression runs a full window from acceptance, not from claim"
    );
    assert!(
        dedupe
            .claim_at("key", accepted_at + DEDUPE_WINDOW + Duration::from_secs(1))
            .is_some(),
        "the refreshed claim still expires a window after acceptance"
    );
}

#[test]
fn stale_acceptance_must_not_refresh_or_resurrect_a_claim() {
    // Token-scoped like release: a send that outlived its claim
    // (window expiry, then a redelivery re-claimed the key) must
    // not extend the newer claim when it is finally accepted, and
    // acceptance must never resurrect a claim that is already gone
    // (released or evicted) back into the bounded set.
    let dedupe = Arc::new(EventDedupe::default());
    let t0 = Instant::now();
    let stale = dedupe.claim_at("key", t0).expect("first claim");
    let newer_at = t0 + DEDUPE_WINDOW;
    let newer = dedupe
        .claim_at("key", newer_at)
        .expect("re-claim after expiry");
    assert_ne!(stale, newer);
    let mut stale_guard = ClaimGuard::new(Arc::clone(&dedupe), "key".to_string(), stale);
    stale_guard.disarm_at(newer_at + Duration::from_secs(60));
    assert!(
        dedupe
            .claim_at("key", newer_at + DEDUPE_WINDOW + Duration::from_secs(1))
            .is_some(),
        "stale acceptance extended the newer claim past its own window"
    );

    let dedupe = Arc::new(EventDedupe::default());
    let claim = dedupe.claim("gone").expect("claim");
    dedupe.release("gone", claim);
    let mut guard = ClaimGuard::new(Arc::clone(&dedupe), "gone".to_string(), claim);
    guard.disarm_at(Instant::now());
    assert!(
        dedupe.claim("gone").is_some(),
        "acceptance resurrected a released claim"
    );
}

#[test]
fn dedupe_claim_after_acceptance_refresh_does_not_panic_on_earlier_now() {
    // Failure injection: claim() captures Instant::now() before taking
    // the dedupe lock. A publisher thread descheduled between that
    // capture and the lock can enter claim_at with a `now` EARLIER than
    // the acceptance timestamp a concurrent send just refreshed into
    // the set. Instant::duration_since panics in that ordering, on the
    // publisher thread; the future-dated entry must simply read as
    // age zero (still inside its window).
    let dedupe = Arc::new(EventDedupe::default());
    let t0 = Instant::now();
    let claim = dedupe.claim_at("key", t0).expect("first claim");
    let mut guard = ClaimGuard::new(Arc::clone(&dedupe), "key".to_string(), claim);
    guard.disarm_at(t0 + Duration::from_secs(60));
    assert!(
        dedupe
            .claim_at("key", t0 + Duration::from_secs(30))
            .is_none(),
        "refreshed claim still suppresses a claim stamped before acceptance"
    );
    assert!(
        dedupe
            .claim_at("other", t0 + Duration::from_secs(30))
            .is_some(),
        "an unrelated key still claims"
    );
}

#[test]
fn accepted_refresh_makes_claim_most_recent_for_capacity_eviction() {
    // Acceptance refresh restarts the suppression window, so the
    // refreshed claim is the most recently active one: capacity
    // eviction must drop the oldest *other* claim, not the claim
    // whose send was just accepted. Evicting the refreshed claim
    // would let the next redelivery duplicate a message the
    // provider already took, defeating the refresh.
    let dedupe = Arc::new(EventDedupe::default());
    let t0 = Instant::now();
    let claim = dedupe.claim_at("accepted", t0).expect("first claim");
    let mut guard = ClaimGuard::new(Arc::clone(&dedupe), "accepted".to_string(), claim);
    for i in 0..DEDUPE_CAPACITY - 1 {
        dedupe
            .claim_at(&format!("filler-{i}"), t0)
            .expect("filler claim");
    }
    guard.disarm_at(t0 + Duration::from_secs(60));
    dedupe
        .claim_at("newcomer", t0 + Duration::from_secs(61))
        .expect("newcomer claim evicts one entry");
    assert!(
        dedupe
            .claim_at("accepted", t0 + Duration::from_secs(62))
            .is_none(),
        "just-accepted claim was evicted ahead of older filler claims"
    );
    assert!(
        dedupe
            .claim_at("filler-0", t0 + Duration::from_secs(62))
            .is_some(),
        "oldest filler claim should have been the eviction victim"
    );
}

#[tokio::test]
async fn respelled_currency_redelivery_dedupes_for_order_and_receipt() {
    // TemplateParameter::currency canonicalises spelling ("idr" IS
    // IDR, a5f4611ff), so a redelivery whose currency was respelled
    // in transit is the same sale sending the same message. The
    // dedupe keys embedded event.currency verbatim, so IDR then idr
    // claimed two keys and WhatsApped the customer twice.
    let mock = Arc::new(MockNotificationClient::new());
    let order = order_handler(mock.clone(), Some("+6281234567890"));
    let mut first = sale_event("sale-respell", 700);
    first.currency = "idr".into();
    order.handle(&first).unwrap();
    wait_for_messages(&mock, 1).await;
    order.handle(&sale_event("sale-respell", 700)).unwrap();
    let mut mixed = sale_event("sale-respell", 700);
    mixed.currency = "Idr".into();
    order.handle(&mixed).unwrap();
    // A genuinely different currency is different content and sends.
    let mut usd = sale_event("sale-respell", 700);
    usd.currency = "usd".into();
    order.handle(&usd).unwrap();
    wait_for_messages(&mock, 2).await;
    assert_eq!(mock.sent_count(), 2, "order: respelled IDR duplicated");

    let mock = Arc::new(MockNotificationClient::new());
    let receipt = receipt_handler(mock.clone(), "+628111222333");
    receipt.handle(&sale_event("sale-respell", 700)).unwrap();
    wait_for_messages(&mock, 1).await;
    let mut respelled = sale_event("sale-respell", 700);
    respelled.currency = "idr".into();
    receipt.handle(&respelled).unwrap();
    let mut usd = sale_event("sale-respell", 700);
    usd.currency = "USD".into();
    receipt.handle(&usd).unwrap();
    wait_for_messages(&mock, 2).await;
    assert_eq!(mock.sent_count(), 2, "receipt: respelled IDR duplicated");
}

#[test]
fn dedupe_currency_canonicalises_only_parseable_spellings() {
    assert_eq!(dedupe_currency("IDR"), "IDR");
    assert_eq!(dedupe_currency("idr"), "IDR");
    assert_eq!(dedupe_currency("Idr"), "IDR");
    // Padded/unparseable codes stay verbatim: trimming them into
    // the canonical key would silently accept a spelling the send
    // path refuses, and collapsing garbage onto a real code would
    // suppress a distinct (refused) event as a duplicate.
    assert_eq!(dedupe_currency(" IDR"), " IDR");
    assert_eq!(dedupe_currency("IDR "), "IDR ");
    assert_eq!(dedupe_currency("USDD"), "USDD");
    assert_eq!(dedupe_currency(""), "");
}
