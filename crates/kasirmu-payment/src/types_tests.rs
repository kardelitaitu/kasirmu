use super::*;
use foundation::Currency;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

#[test]
fn payment_method_label_cash() {
    assert_eq!(PaymentMethod::Cash.label(), "Cash");
}

#[test]
fn payment_method_label_card() {
    assert_eq!(PaymentMethod::Card.label(), "Card");
}

#[test]
fn payment_method_label_qr() {
    assert_eq!(PaymentMethod::Qr.label(), "QR");
}

#[test]
fn payment_method_label_other() {
    assert_eq!(
        PaymentMethod::Other("Gift Card".into()).label(),
        "Gift Card"
    );
}

#[test]
fn payment_request_has_required_fields() {
    let req = PaymentRequest {
        amount: Money::from_major(10, usd()).unwrap(),
        reference: None,
        description: None,
        idempotency_key: None,
    };
    assert_eq!(req.amount.minor_units, 1000);
}

#[test]
fn payment_result_success_vs_failure() {
    let ok = PaymentResult {
        success: true,
        phase: PaymentPhase::Confirmed,
        transaction_id: Some("txn_123".into()),
        auth_code: Some("AUTH01".into()),
        amount_charged: Money::from_major(10, usd()).unwrap(),
        message: Some("approved".into()),
    };
    assert!(ok.success);
    assert_eq!(ok.phase, PaymentPhase::Confirmed);

    let fail = PaymentResult {
        success: false,
        phase: PaymentPhase::Confirmed,
        transaction_id: None,
        auth_code: None,
        amount_charged: Money::from_major(10, usd()).unwrap(),
        message: Some("declined: insufficient funds".into()),
    };
    assert!(!fail.success);
}

#[test]
fn payment_receipt_holds_processor_data() {
    let receipt = PaymentReceipt {
        transaction_id: "txn_456".into(),
        method: PaymentMethod::Card,
        amount: Money::from_major(25, usd()).unwrap(),
        timestamp: "2026-06-30T12:00:00Z".into(),
        raw_data: Some("9F26...".into()),
    };
    assert_eq!(receipt.transaction_id, "txn_456");
    assert_eq!(receipt.method, PaymentMethod::Card);
}

#[test]
fn payment_method_serde_roundtrip() {
    let methods = [
        PaymentMethod::Cash,
        PaymentMethod::Card,
        PaymentMethod::Qr,
        PaymentMethod::Other("Voucher".into()),
    ];
    for m in &methods {
        let json = serde_json::to_string(m).unwrap();
        let back: PaymentMethod = serde_json::from_str(&json).unwrap();
        assert_eq!(*m, back, "roundtrip failed for {m:?}");
    }
}

#[test]
fn payment_result_debug() {
    let r = PaymentResult {
        success: true,
        phase: PaymentPhase::Confirmed,
        transaction_id: None,
        auth_code: None,
        amount_charged: Money::zero(usd()),
        message: None,
    };
    assert!(!format!("{r:?}").is_empty());
}

#[test]
fn payment_phase_and_tender_state_serde_roundtrip() {
    let phases = [PaymentPhase::Issued, PaymentPhase::Confirmed];
    for p in &phases {
        let json = serde_json::to_string(p).unwrap();
        let back: PaymentPhase = serde_json::from_str(&json).unwrap();
        assert_eq!(*p, back);
    }

    let states = [
        TenderState::Pending,
        TenderState::Authorized,
        TenderState::Confirmed,
        TenderState::Settled,
        TenderState::Failed,
        TenderState::Voided,
        TenderState::Refunded,
        TenderState::Disputed,
        TenderState::Unconfirmed,
    ];
    for s in &states {
        let json = serde_json::to_string(s).unwrap();
        let back: TenderState = serde_json::from_str(&json).unwrap();
        assert_eq!(*s, back);
    }
}

#[test]
fn payment_result_constructors() {
    let issued = PaymentResult::issued(
        Some("qr_order_123".into()),
        Money::from_major(50, usd()).unwrap(),
        Some("SCAN_QR|123".into()),
    );
    assert!(issued.success);
    assert_eq!(issued.phase, PaymentPhase::Issued);
    assert_eq!(issued.transaction_id.as_deref(), Some("qr_order_123"));

    let confirmed = PaymentResult::confirmed(
        true,
        Some("tx_999".into()),
        Some("AUTH_OK".into()),
        Money::from_major(50, usd()).unwrap(),
        Some("settled".into()),
    );
    assert!(confirmed.success);
    assert_eq!(confirmed.phase, PaymentPhase::Confirmed);
}

#[test]
fn tender_state_lifecycle_transitions() {
    // String parsing & formatting
    let s = TenderState::Unconfirmed;
    assert_eq!(s.as_str(), "unconfirmed");
    assert_eq!(format!("{s}"), "unconfirmed");
    assert_eq!(
        TenderState::parse_str("unconfirmed"),
        Some(TenderState::Unconfirmed)
    );
    assert_eq!(
        TenderState::parse_str("settled"),
        Some(TenderState::Settled)
    );
    assert_eq!(TenderState::parse_str("unknown_state"), None);

    // Initial state determination (ADR-64 D4 Rules 1, 2, 3)
    assert_eq!(
        TenderState::initial_state_for_method("cash", false),
        TenderState::Settled
    );
    assert_eq!(
        TenderState::initial_state_for_method("CASH", true),
        TenderState::Settled
    );
    assert_eq!(
        TenderState::initial_state_for_method("card", false),
        TenderState::Unconfirmed
    );
    assert_eq!(
        TenderState::initial_state_for_method("card", true),
        TenderState::Confirmed
    );
    assert_eq!(
        TenderState::initial_state_for_method("qris_manual", false),
        TenderState::Unconfirmed
    );
    assert_eq!(
        TenderState::initial_state_for_method("open_bill", false),
        TenderState::Pending
    );

    // Terminal rule (Rule 4)
    assert!(TenderState::Failed.is_terminal());
    assert!(TenderState::Voided.is_terminal());
    assert!(TenderState::Disputed.is_terminal());
    assert!(!TenderState::Settled.is_terminal());
    assert!(!TenderState::Unconfirmed.is_terminal());

    // Transition checks
    assert!(!TenderState::Failed.can_transition_to(TenderState::Settled));
    assert!(!TenderState::Voided.can_transition_to(TenderState::Confirmed));
    assert!(!TenderState::Disputed.can_transition_to(TenderState::Settled));

    // Valid forward transitions
    assert!(TenderState::Unconfirmed.can_transition_to(TenderState::Confirmed));
    assert!(TenderState::Unconfirmed.can_transition_to(TenderState::Settled));
    assert!(TenderState::Unconfirmed.can_transition_to(TenderState::Failed));
    assert!(TenderState::Confirmed.can_transition_to(TenderState::Settled));
    assert!(TenderState::Settled.can_transition_to(TenderState::Refunded));
}

#[test]
fn tender_state_full_string_and_transition_matrix() {
    // Every variant round-trips through its canonical DB string; a typo in
    // either direction would write a row the CHECK constraint refuses (or
    // read a stored row back as unknown).
    let all = [
        (TenderState::Pending, "pending"),
        (TenderState::Authorized, "authorized"),
        (TenderState::Confirmed, "confirmed"),
        (TenderState::Settled, "settled"),
        (TenderState::Failed, "failed"),
        (TenderState::Voided, "voided"),
        (TenderState::Refunded, "refunded"),
        (TenderState::Disputed, "disputed"),
        (TenderState::Unconfirmed, "unconfirmed"),
    ];
    for (state, text) in all {
        assert_eq!(state.as_str(), text);
        assert_eq!(format!("{state}"), text);
        assert_eq!(TenderState::parse_str(text), Some(state));
    }
    // Case and padding are not canonical spellings.
    assert_eq!(TenderState::parse_str("Settled"), None);
    assert_eq!(TenderState::parse_str(" settled"), None);
    assert_eq!(TenderState::parse_str(""), None);

    // The full allowed-transition table (ADR-64 D4): each row lists exactly
    // the targets that must be accepted; every other target must refuse.
    let allowed: [(TenderState, &[TenderState]); 9] = [
        (
            TenderState::Pending,
            &[
                TenderState::Pending,
                TenderState::Authorized,
                TenderState::Confirmed,
                TenderState::Settled,
                TenderState::Failed,
                TenderState::Voided,
                TenderState::Unconfirmed,
            ],
        ),
        (
            TenderState::Authorized,
            &[
                TenderState::Authorized,
                TenderState::Confirmed,
                TenderState::Settled,
                TenderState::Failed,
                TenderState::Voided,
            ],
        ),
        (
            TenderState::Confirmed,
            &[
                TenderState::Confirmed,
                TenderState::Settled,
                TenderState::Refunded,
                TenderState::Voided,
                TenderState::Disputed,
            ],
        ),
        (
            TenderState::Settled,
            &[
                TenderState::Settled,
                TenderState::Refunded,
                TenderState::Disputed,
            ],
        ),
        (TenderState::Failed, &[]),
        (TenderState::Voided, &[]),
        (
            TenderState::Refunded,
            &[TenderState::Refunded, TenderState::Disputed],
        ),
        (TenderState::Disputed, &[]),
        (
            TenderState::Unconfirmed,
            &[
                TenderState::Unconfirmed,
                TenderState::Confirmed,
                TenderState::Settled,
                TenderState::Failed,
                TenderState::Voided,
                TenderState::Disputed,
            ],
        ),
    ];
    for (from, targets) in allowed {
        for (to, _) in all {
            assert_eq!(
                from.can_transition_to(to),
                targets.contains(&to),
                "{from} -> {to}"
            );
        }
    }

    // Deferred methods start pending regardless of corroboration; unknown
    // electronic methods follow corroboration.
    for method in ["open_bill", "pay_later", "credit", "CREDIT"] {
        assert_eq!(
            TenderState::initial_state_for_method(method, true),
            TenderState::Pending,
            "{method}"
        );
    }
    assert_eq!(
        TenderState::initial_state_for_method("ewallet", true),
        TenderState::Confirmed
    );
    assert_eq!(
        TenderState::initial_state_for_method("ewallet", false),
        TenderState::Unconfirmed
    );
}
