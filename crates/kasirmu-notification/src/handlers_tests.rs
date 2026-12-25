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

#[tokio::test]
async fn order_confirmation_sends_message() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = OrderConfirmationHandler::new(mock.clone(), Some("+6281234567890"));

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
    let mock = Arc::new(MockNotificationClient::new());
    let handler = OrderConfirmationHandler::new(mock.clone(), None::<String>);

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

    // No messages should have been sent.
    wait_for_messages(&mock, 0).await;
    assert_eq!(mock.sent_count(), 0);
}

#[tokio::test]
async fn stock_low_alert_sends_when_below_threshold() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = StockLowAlertHandler::new(mock.clone(), 5, "+6289876543210");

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
    assert!(msgs[0].parameters_json.contains("3"));
}

#[tokio::test]
async fn stock_low_alert_skips_when_above_threshold() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = StockLowAlertHandler::new(mock.clone(), 5, "+6281234567890");

    let event = StockAdjusted {
        sku: "TEA".into(),
        delta: -2,
        new_qty: 98,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 0).await;

    // No alert — stock is still plenty.
    assert_eq!(mock.sent_count(), 0);
}

#[tokio::test]
async fn stock_low_alert_at_exact_threshold() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = StockLowAlertHandler::new(mock.clone(), 5, "+6281234567890");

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
    let handler = StockLowAlertHandler::new(mock.clone(), 3, "+6281234567890");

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
    let handler = PaymentReceiptHandler::new(mock.clone(), "+628111222333");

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
    let order_handler = OrderConfirmationHandler::new(mock.clone(), Some("+628111111111"));
    let receipt_handler = PaymentReceiptHandler::new(mock.clone(), "+628222222222");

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
    let mock = Arc::new(MockNotificationClient::new());
    mock.set_should_fail(true);
    mock.set_fail_message("network timeout");

    let handler = OrderConfirmationHandler::new(mock.clone(), Some("+6281234567890"));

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

    // The spawned task will have logged the error — message not recorded.
    wait_for_messages(&mock, 0).await;
    assert_eq!(mock.sent_count(), 0);
}

#[derive(Debug)]
struct FlakyRateLimitClient {
    attempts: std::sync::atomic::AtomicUsize,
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
        attempts: std::sync::atomic::AtomicUsize::new(0),
        succeed_on_attempt: 3,
        retry_after_seconds: 0,
    });

    let res = send_template_with_retry(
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
        attempts: std::sync::atomic::AtomicUsize::new(0),
        succeed_on_attempt: 10,
        retry_after_seconds: 0,
    });

    let res = send_template_with_retry(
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

#[tokio::test]
async fn blank_phones_skip_instead_of_sending() {
    // Some("  ") is the env-var-set-but-blank shape; it used to attempt
    // a send to a blank recipient on every sale/stock event.
    let mock = Arc::new(MockNotificationClient::new());
    let order = OrderConfirmationHandler::new(mock.clone(), Some("  "));
    let receipt = PaymentReceiptHandler::new(mock.clone(), "");
    let stock = StockLowAlertHandler::new(mock.clone(), 5, " ");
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
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(mock.sent_count(), 0);
}

#[tokio::test]
async fn negative_stock_is_out_of_stock_and_reason_is_sanitized() {
    let mock = Arc::new(MockNotificationClient::new());
    let handler = StockLowAlertHandler::new(mock.clone(), 5, "+6289876543210");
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

#[test]
fn handler_outside_tokio_runtime_does_not_panic() {
    // The event bus is synchronous; if a publisher fires from a thread
    // with no Tokio runtime, tokio::spawn panics into the publisher.
    // Fire-and-forget must degrade to a logged drop, never a crash.
    let mock = Arc::new(MockNotificationClient::new());
    let handler = PaymentReceiptHandler::new(mock, "+6281234567890");
    let sale = SaleCompleted {
        sale_id: "sale-no-runtime".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 100,
        currency: "IDR".into(),
        customer_id: None,
    };
    handler.handle(&sale).unwrap();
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
    let handler = OrderConfirmationHandler::new(mock.clone(), Some("+6281234567890"));
    let event = sale_event("sale-dup-1", 700);
    handler.handle(&event).unwrap();
    handler.handle(&event).unwrap();
    handler.handle(&sale_event("sale-dup-2", 700)).unwrap();
    wait_for_messages(&mock, 2).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(mock.sent_count(), 2);
}

#[tokio::test]
async fn duplicate_receipt_and_stock_events_send_once() {
    let mock = Arc::new(MockNotificationClient::new());
    let receipt = PaymentReceiptHandler::new(mock.clone(), "+628111222333");
    let event = sale_event("sale-dup-receipt", 700);
    receipt.handle(&event).unwrap();
    receipt.handle(&event).unwrap();

    let stock = StockLowAlertHandler::new(mock.clone(), 5, "+6289876543210");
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

    wait_for_messages(&mock, 3).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(mock.sent_count(), 3);
}

#[tokio::test]
async fn failed_send_releases_dedupe_claim_for_redelivery() {
    // Claiming before the send must not turn a failed send into a
    // permanently suppressed notification.
    let mock = Arc::new(MockNotificationClient::new());
    mock.set_should_fail(true);
    let handler = PaymentReceiptHandler::new(mock.clone(), "+628111222333");
    let event = sale_event("sale-dup-retry", 700);
    handler.handle(&event).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(mock.sent_count(), 0);
    mock.set_should_fail(false);
    handler.handle(&event).unwrap();
    wait_for_messages(&mock, 1).await;
    assert_eq!(mock.sent_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn rate_limit_backoff_has_a_floor_when_retry_after_is_zero() {
    // Retry-After: 0 used to retry immediately, hammering a provider
    // that just said it is rate-limiting us.
    let client = Arc::new(FlakyRateLimitClient {
        attempts: std::sync::atomic::AtomicUsize::new(0),
        succeed_on_attempt: 2,
        retry_after_seconds: 0,
    });
    let started = tokio::time::Instant::now();
    let res = send_template_with_retry(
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
    // fresh send must still go out instead of queueing behind sleeps.
    for _ in 0..MAX_CONCURRENT_NOTIFICATIONS {
        let client = Arc::new(FlakyRateLimitClient {
            attempts: std::sync::atomic::AtomicUsize::new(0),
            succeed_on_attempt: 2,
            retry_after_seconds: 3,
        }) as Arc<dyn NotificationClient>;
        spawn_notification(async move {
            let _ = send_template_with_retry(
                &client,
                "+62812345",
                "order_confirmed",
                &[],
                None,
                "test_permit",
            )
            .await;
        });
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mock = Arc::new(MockNotificationClient::new());
    let client = mock.clone() as Arc<dyn NotificationClient>;
    spawn_notification(async move {
        let _ = send_template_with_retry(
            &client,
            "+6281234567890",
            "order_confirmed",
            &[],
            None,
            "test_permit_fresh",
        )
        .await;
    });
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
    let executed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (gate_tx, gate_rx) = tokio::sync::watch::channel(false);
    for _ in 0..74 {
        let executed = Arc::clone(&executed);
        let mut gate_rx = gate_rx.clone();
        spawn_notification(async move {
            let _ = gate_rx.wait_for(|open| *open).await;
            executed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    gate_tx.send(true).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ran = executed.load(std::sync::atomic::Ordering::SeqCst);
    assert!(ran <= 64, "queue admitted {ran} tasks, cap is 64");
    assert!(ran >= 60, "queue admitted only {ran} tasks");
}
