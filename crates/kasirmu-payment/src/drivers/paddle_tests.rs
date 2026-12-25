//! Paddle payment processor — STUB test placeholder.
//!
//! Tests will be added when the driver is implemented.
//! See `paddle.rs` for the planned API surface.

use foundation::{Currency, Money};

use crate::PaymentProcessor;
use crate::drivers::paddle::PaddlePaymentProcessor;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

/// Verify the driver can be constructed and returns the expected
/// "not implemented" error for every operation.
#[tokio::test]
async fn stub_returns_unsupported() {
    let proc = PaddlePaymentProcessor::new("test-key");
    let req = crate::types::PaymentRequest {
        amount: Money::from_major(10, usd()).unwrap(),
        reference: Some("test-ref".into()),
        description: None,
        idempotency_key: None,
    };

    let result = proc.authorize(&req).await;
    assert!(
        matches!(result, Err(crate::PaymentError::Unsupported(_))),
        "expected Unsupported error, got {result:?}"
    );
}

#[tokio::test]
async fn stub_refuses_every_operation_and_identifies_itself() {
    // The stub must fail closed on EVERY door, not just authorize: a caller
    // wired to capture/refund/void/receipt must never see a fabricated
    // success from an unimplemented driver.
    let proc = PaddlePaymentProcessor::new_with_endpoint("test-key", "http://localhost.invalid");
    assert!(matches!(
        proc.capture("txn_1").await,
        Err(crate::PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        proc.refund(
            "txn_1",
            Some(Money::from_major(5, usd()).unwrap()),
            Some("key-1")
        )
        .await,
        Err(crate::PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        proc.refund("txn_1", None, None).await,
        Err(crate::PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        proc.void("txn_1").await,
        Err(crate::PaymentError::Unsupported(_))
    ));
    assert!(matches!(
        proc.receipt("txn_1").await,
        Err(crate::PaymentError::Unsupported(_))
    ));
    assert!(!proc.sale_is_keyed());
    let info = proc.device_info();
    assert_eq!(info.vendor, "Paddle");
}
