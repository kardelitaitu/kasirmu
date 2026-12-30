use super::*;
use crate::drivers::mock::MockPaymentProcessor;
use foundation::{Currency, Money};

fn usd() -> Currency {
    "USD".parse().unwrap()
}

#[tokio::test]
async fn default_sale_calls_authorize_then_capture() {
    let proc = MockPaymentProcessor::new();
    let req = PaymentRequest {
        amount: Money::from_major(10, usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };

    let result = proc.sale(&req).await.unwrap();
    assert!(result.success);
    assert_eq!(proc.authorize_calls(), 1);
    assert_eq!(proc.capture_calls(), 1);
}

#[tokio::test]
async fn default_sale_returns_auth_failure() {
    let proc = MockPaymentProcessor::builder().decline_next(true).build();
    let req = PaymentRequest {
        amount: Money::from_major(10, usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };

    let result = proc.sale(&req).await;
    assert!(
        result.is_err(),
        "sale should return Err when authorize declines"
    );
    // capture should not have been called because authorize failed.
    assert_eq!(proc.authorize_calls(), 1);
    assert_eq!(proc.capture_calls(), 0);
}

#[tokio::test]
async fn authorize_happy_path() {
    let proc = MockPaymentProcessor::new();
    let req = PaymentRequest {
        amount: Money::from_major(25, usd()).unwrap(),
        reference: Some("inv-001".into()),
        description: None,
        idempotency_key: None,
    };

    let result = proc.authorize(&req).await.unwrap();
    assert!(result.success);
    assert!(result.transaction_id.is_some());
    assert_eq!(result.amount_charged.minor_units, 2500);
}

#[tokio::test]
async fn capture_happy_path() {
    let proc = MockPaymentProcessor::new();
    let result = proc.capture("txn_test_001").await.unwrap();
    assert!(result.success);
}

#[tokio::test]
async fn refund_happy_path() {
    let proc = MockPaymentProcessor::new();
    let result = proc.refund("txn_test_001", None, None).await.unwrap();
    assert!(result.success);
}

#[tokio::test]
async fn void_happy_path() {
    let proc = MockPaymentProcessor::new();
    let result = proc.void("txn_test_001").await.unwrap();
    assert!(result.success);
}

#[tokio::test]
async fn receipt_returns_data() {
    let proc = MockPaymentProcessor::new();
    let receipt = proc.receipt("txn_test_001").await.unwrap();
    assert_eq!(receipt.transaction_id, "txn_test_001");
}

#[tokio::test]
async fn device_info_returns_mock_identity() {
    let proc = MockPaymentProcessor::new();
    let info = proc.device_info();
    assert_eq!(info.vendor, "kasir.mu");
    assert_eq!(info.model, "Mock Payment Processor");
}

// ── Default sale with no transaction id ───────────────────────
// authorize() reporting success without a transaction id left the
// default sale() nothing to capture, and it returned that authorize
// result as a completed sale — money booked as captured on a hold
// that may not exist.

struct IdlessAuthorize;

#[async_trait::async_trait]
impl PaymentProcessor for IdlessAuthorize {
    async fn authorize(
        &self,
        request: &PaymentRequest,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        Ok(crate::types::PaymentResult::confirmed(
            true,
            None,
            None,
            request.amount,
            Some("approved".into()),
        ))
    }
    async fn capture(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        unreachable!("capture must not run without a transaction id")
    }
    async fn refund(
        &self,
        _transaction_id: &str,
        _amount: Option<Money>,
        _idempotency_key: Option<&str>,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        unreachable!()
    }
    async fn void(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        unreachable!()
    }
    async fn receipt(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::types::PaymentReceipt, crate::error::PaymentError> {
        unreachable!()
    }
    fn device_info(&self) -> kasirmu_hal::types::DeviceInfo {
        kasirmu_hal::types::DeviceInfo::new("test", "idless", "0")
    }
}

#[tokio::test]
async fn default_sale_without_a_transaction_id_is_not_a_completed_sale() {
    let req = PaymentRequest {
        amount: Money::from_major(10, usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };
    let err = IdlessAuthorize.sale(&req).await.unwrap_err();
    assert!(
        matches!(err, crate::error::PaymentError::InvalidResponse(_)),
        "got {err:?}"
    );
}

#[test]
fn env_key_must_be_present_and_nonblank() {
    // A blank-but-set key used to construct a live driver that sent
    // `Bearer ` / `Basic Og==` and failed at the gateway as an auth error
    // far from the misconfiguration. Refuse at construction instead.
    assert!(matches!(
        super::require_env_key("STRIPE_SECRET_KEY", None),
        Err(PaymentError::Network(_))
    ));
    for blank in ["", "   ", "\t\n"] {
        assert!(
            matches!(
                super::require_env_key("STRIPE_SECRET_KEY", Some(blank.to_string())),
                Err(PaymentError::Network(_))
            ),
            "blank key {blank:?} must refuse"
        );
    }
    assert_eq!(
        super::require_env_key("STRIPE_SECRET_KEY", Some("sk_live_x".to_string())).unwrap(),
        "sk_live_x"
    );
}

// ── Default sale with a declined authorize RESULT ─────────────
// The mock's decline is an Err, so the `!auth.success` arm of the
// default sale was never exercised: a driver reporting the decline
// as Ok(success=false) WITH a transaction id would have that
// declined hold captured if the arm were dropped. Mutation-found:
// replacing the arm with `if false` survived the whole lib suite.

struct DeclinedAuthorize;

#[async_trait::async_trait]
impl PaymentProcessor for DeclinedAuthorize {
    async fn authorize(
        &self,
        request: &PaymentRequest,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        Ok(crate::types::PaymentResult::confirmed(
            false,
            Some("txn_declined".into()),
            None,
            request.amount,
            Some("declined".into()),
        ))
    }
    async fn capture(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        unreachable!("a declined authorize result must never be captured")
    }
    async fn refund(
        &self,
        _transaction_id: &str,
        _amount: Option<Money>,
        _idempotency_key: Option<&str>,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        unreachable!()
    }
    async fn void(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::types::PaymentResult, crate::error::PaymentError> {
        unreachable!()
    }
    async fn receipt(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::types::PaymentReceipt, crate::error::PaymentError> {
        unreachable!()
    }
    fn device_info(&self) -> kasirmu_hal::types::DeviceInfo {
        kasirmu_hal::types::DeviceInfo::new("test", "declined", "0")
    }
}

#[tokio::test]
async fn default_sale_does_not_capture_a_declined_authorize_result() {
    let req = PaymentRequest {
        amount: Money::from_major(10, usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };
    let result = DeclinedAuthorize.sale(&req).await.unwrap();
    assert!(
        !result.success,
        "the decline must surface as the sale result"
    );
    assert_eq!(result.transaction_id.as_deref(), Some("txn_declined"));
}

#[test]
fn bounded_amount_accepts_the_exact_ceiling() {
    // Mutation survivor (Agent #3, 2026-12-30): `> MAX` -> `>= MAX`
    // survived — over-ceiling refusals were pinned, the exact ceiling
    // being a legitimate amount was not.
    for minor in [1, foundation::money::MAX_MINOR_UNITS] {
        let amount = Money {
            minor_units: minor,
            currency: usd(),
        };
        assert!(
            super::require_bounded_amount(&amount, "sale").is_ok(),
            "{minor}"
        );
    }
    for minor in [0, foundation::money::MAX_MINOR_UNITS + 1] {
        let amount = Money {
            minor_units: minor,
            currency: usd(),
        };
        assert!(
            matches!(
                super::require_bounded_amount(&amount, "sale"),
                Err(PaymentError::InvalidAmount(_))
            ),
            "{minor}"
        );
    }
}
