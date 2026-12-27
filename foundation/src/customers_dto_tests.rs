//! Tests for the customer wire DTOs — sibling test file per AGENTS.md,
//! wired from `customers_dto.rs`.
//!
//! The contract under test is the `Customer -> CustomerDto` projection:
//! the front-end DTO is a deliberately narrower view than the domain type,
//! so the conversion must carry identity/contact fields verbatim, keep
//! absent contact channels absent (never invent an empty string the UI
//! would render as a real address), and never widen the wire shape with
//! the domain's loyalty/spend aggregates.

use super::*;
use crate::contact::{Email, Phone};

fn customer() -> Customer {
    Customer {
        id: "cust-1".into(),
        name: "Sari".into(),
        email: None,
        phone: None,
        loyalty_points: 420,
        total_spent_minor: 9_876_500,
        currency: "IDR".into(),
        notes: "prefers morning pickup".into(),
        created_at: "2026-01-02T03:04:05Z".into(),
        updated_at: "2026-02-03T04:05:06Z".into(),
    }
}

#[test]
fn dto_carries_identity_and_contact_fields_verbatim() {
    let dto = CustomerDto::from(
        customer()
            .with_email(Email::new("sari@example.com").unwrap())
            .with_phone(Phone::new("+6281234567890").unwrap()),
    );
    assert_eq!(dto.id, "cust-1");
    assert_eq!(dto.name, "Sari");
    assert_eq!(dto.email.as_deref(), Some("sari@example.com"));
    assert_eq!(dto.phone.as_deref(), Some("+6281234567890"));
    assert_eq!(dto.notes, "prefers morning pickup");
    assert_eq!(dto.created_at, "2026-01-02T03:04:05Z");
    assert_eq!(dto.updated_at, "2026-02-03T04:05:06Z");
}

#[test]
fn dto_keeps_absent_contact_channels_absent() {
    let dto = CustomerDto::from(customer());
    assert_eq!(dto.email, None);
    assert_eq!(dto.phone, None);
    let json = serde_json::to_value(&dto).unwrap();
    assert!(json["email"].is_null(), "{json}");
    assert!(json["phone"].is_null(), "{json}");
}

#[test]
fn dto_wire_shape_excludes_loyalty_and_spend_aggregates() {
    // Loyalty/spend live on the domain type and have their own summary
    // DTO; leaking them into every customer payload would widen the IPC
    // surface (and the search page) with financial aggregates.
    let json = serde_json::to_value(CustomerDto::from(customer())).unwrap();
    let keys: Vec<&str> = json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for forbidden in ["loyalty_points", "total_spent_minor", "currency"] {
        assert!(
            !keys.contains(&forbidden),
            "{forbidden} must not ride the customer DTO: {keys:?}"
        );
    }
}
