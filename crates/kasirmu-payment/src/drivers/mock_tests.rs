use super::*;
use foundation::Currency;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn make_req() -> PaymentRequest {
    PaymentRequest {
        amount: Money::from_major(10, usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    }
}

#[tokio::test]
async fn mock_approves_by_default() {
    let p = MockPaymentProcessor::new();
    let result = p.authorize(&make_req()).await.unwrap();
    assert!(result.success);
    assert_eq!(p.authorize_calls(), 1);
}

#[tokio::test]
async fn mock_decline() {
    let p = MockPaymentProcessor::builder().decline_next(true).build();
    let result = p.authorize(&make_req()).await;
    assert!(matches!(result, Err(PaymentError::Declined(_))));
}

#[tokio::test]
async fn mock_decline_is_one_shot() {
    let p = MockPaymentProcessor::builder().decline_next(true).build();
    // First call is declined.
    assert!(p.authorize(&make_req()).await.is_err());
    // Second call is approved.
    let result = p.authorize(&make_req()).await.unwrap();
    assert!(result.success);
}

#[tokio::test]
async fn mock_timeout() {
    let p = MockPaymentProcessor::builder()
        .simulate_timeout(true)
        .build();
    let result = p.authorize(&make_req()).await;
    assert!(matches!(result, Err(PaymentError::Timeout(5000))));
}

#[tokio::test]
async fn mock_sale_approves() {
    let p = MockPaymentProcessor::new();
    let result = p.sale(&make_req()).await.unwrap();
    assert!(result.success);
}

#[tokio::test]
async fn mock_sale_declines() {
    let p = MockPaymentProcessor::builder().decline_next(true).build();
    let result = p.sale(&make_req()).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn mock_refund() {
    let p = MockPaymentProcessor::new();
    let result = p.refund("txn_001", None, None).await.unwrap();
    assert!(result.success);
    assert_eq!(p.refund_calls(), 1);
}

#[tokio::test]
async fn mock_void() {
    let p = MockPaymentProcessor::new();
    let result = p.void("txn_001").await.unwrap();
    assert!(result.success);
    assert_eq!(p.void_calls(), 1);
}

#[tokio::test]
async fn mock_receipt() {
    let p = MockPaymentProcessor::new();
    let receipt = p.receipt("txn_001").await.unwrap();
    assert_eq!(receipt.transaction_id, "txn_001");
}

#[tokio::test]
async fn mock_device_info() {
    let p = MockPaymentProcessor::new();
    let info = p.device_info();
    assert_eq!(info.vendor, "kasir.mu");
}

#[tokio::test]
async fn mock_tracks_calls() {
    let p = MockPaymentProcessor::new();
    p.authorize(&make_req()).await.unwrap();
    p.authorize(&make_req()).await.unwrap();
    p.authorize(&make_req()).await.unwrap();
    assert_eq!(p.authorize_calls(), 3);
}

/// The panic-inventory gate (scripts/dev/scan-unwrap-panic.py, ADR #33) treats a
/// `// INVARIANT:` comment as documentation for a mocked lock unwrap. An earlier
/// reword dropped that marker word and silently reddened the gate; this pin keeps
/// the accepted marker on every CODE lock unwrap in this mock.
#[test]
fn mock_lock_unwraps_carry_the_panic_inventory_marker() {
    let src = include_str!("mock.rs");
    // Only CODE lines matter: the module header prose mentions both tokens.
    let lines: Vec<&str> = src.lines().collect();
    let marker = "// INVARIANT: lock poison is the intended failure signal in a test double.";
    let mut checked = 0usize;
    for (i, line) in lines.iter().enumerate() {
        let code = line.trim_start();
        if code.starts_with("//") || !line.contains(".lock().unwrap()") {
            continue;
        }
        checked += 1;
        let same = line.contains(marker);
        let above = i > 0 && lines[i - 1].trim() == marker;
        assert!(
            same || above,
            "lock unwrap at mock.rs:{} lacks the accepted // INVARIANT: marker (ADR #33)",
            i + 1
        );
    }
    assert!(
        checked > 0,
        "the mock should still contain lock unwraps to document"
    );
}

// ── Amount preflight: the mock must not mask what real drivers refuse ──

#[tokio::test]
async fn mock_refuses_zero_and_negative_amounts_like_a_real_driver() {
    let p = MockPaymentProcessor::new();
    for minor in [0, -100] {
        let mut req = make_req();
        req.amount = Money {
            minor_units: minor,
            currency: usd(),
        };
        let err = p.authorize(&req).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "authorize minor={minor}: got {err:?}"
        );
        let err = p.sale(&req).await.unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "sale minor={minor}: got {err:?}"
        );
        let err = p
            .refund("txn_001", Some(req.amount), None)
            .await
            .unwrap_err();
        assert!(
            matches!(err, PaymentError::InvalidAmount(_)),
            "refund minor={minor}: got {err:?}"
        );
    }
}

#[tokio::test]
async fn mock_refund_reports_the_refunded_amount() {
    let p = MockPaymentProcessor::new();
    let amount = Money::from_major(4, usd()).unwrap();
    let result = p.refund("txn_001", Some(amount), None).await.unwrap();
    assert!(result.success);
    assert_eq!(result.amount_charged, amount);
}

#[tokio::test]
async fn mock_unsupported_refuses_every_method() {
    // The builder documents Unsupported as persistent for EVERY
    // method (an unimplemented driver); only authorize honoured it,
    // so capture/sale/refund/void/receipt fabricated success from a
    // driver that does not exist.
    let p = MockPaymentProcessor::builder().unsupported(true).build();
    assert!(matches!(
        p.authorize(&make_req()).await,
        Err(PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        p.capture("txn_001").await,
        Err(PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        p.sale(&make_req()).await,
        Err(PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        p.refund("txn_001", None, None).await,
        Err(PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        p.void("txn_001").await,
        Err(PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        p.receipt("txn_001").await,
        Err(PaymentError::Unsupported(_))
    ));
}

/// The simulated timeout is one-shot on every method that checks it,
/// mirroring `mock_decline_is_one_shot`: a retry after the timeout
/// must be able to succeed, or tests built on this mock would mask
/// exactly the recovery path they exist to exercise. The capture
/// arm matters separately — capture checking the timeout at all
/// was unpinned (mutation hunt 2027-01-01).
#[tokio::test]
async fn mock_timeout_is_one_shot() {
    let p = MockPaymentProcessor::builder()
        .simulate_timeout(true)
        .build();
    assert!(matches!(
        p.authorize(&make_req()).await,
        Err(PaymentError::Timeout(5000))
    ));
    assert!(p.authorize(&make_req()).await.unwrap().success);

    let p = MockPaymentProcessor::builder()
        .simulate_timeout(true)
        .build();
    assert!(matches!(
        p.capture("txn_001").await,
        Err(PaymentError::Timeout(5000))
    ));
    assert!(p.capture("txn_001").await.unwrap().success);

    let p = MockPaymentProcessor::builder()
        .simulate_timeout(true)
        .build();
    assert!(matches!(
        p.sale(&make_req()).await,
        Err(PaymentError::Timeout(5000))
    ));
    assert!(p.sale(&make_req()).await.unwrap().success);
}
