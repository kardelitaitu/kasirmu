//! ARCH-01 slice 0 fixture pins + slice 1 re-derive tests + D-A
//! producer-enrichment tests.
//!
//! Fixtures are byte-shaped like the settlement-outbox producer
//! (`Sale::complete_sale_sync_payload` in foundation, enqueued by
//! `crates/kasirmu-core/src/db/offline/enqueue.rs`) — same keys, same
//! nullability. The key-set assertions are the contract: if a producer
//! adds/removes a key, these fail and the change gets made deliberately
//! on both sides. The legacy thin shape is the same fixture with the
//! enriched keys stripped ([`legacy_fixture`]).

use super::*;
use serde_json::{Value, json};

/// Enriched keys (ARCH-01 D-A): optional-on-wire, absent on legacy
/// thin payloads. The money block is all-or-none.
const ENRICHED_KEYS: [&str; 7] = [
    "subtotal_minor",
    "tax_total_minor",
    "discount_minor",
    "tip_minor",
    "service_minor",
    "payment_method",
    "created_at",
];

fn complete_sale_fixture() -> Value {
    // Enriched: 110_000 + 11_000 - 0 + 0 + 0 = 121_000 exactly.
    json!({
        "sale_id": "sale-1",
        "total_minor": 121_000,
        "currency": "IDR",
        "customer_id": null,
        "subtotal_minor": 110_000,
        "tax_total_minor": 11_000,
        "discount_minor": 0,
        "tip_minor": 0,
        "service_minor": 0,
        "payment_method": "qris",
        "created_at": "2026-12-25T04:00:00.000Z",
        "line_items": [
            {"sku": "KOPI-01", "qty": 2, "unit_price_minor": 50_000,
             "tax_minor": 11_000, "tax_rate_id": "pb1-11"},
            {"sku": "ROTI-02", "qty": 1, "unit_price_minor": 10_000,
             "tax_minor": 0, "tax_rate_id": null}
        ],
        "market_profile": {
            "location_id": "loc-1",
            "legal_entity_id": "ent-1",
            "country_code": "ID",
            "currency": "IDR",
            "default_locale": "id-ID",
            "timezone": "Asia/Jakarta",
            "tax_regime": "PB1",
            "enabled_payment_rails": ["cash", "qris"]
        }
    })
}

/// The legacy thin shape: the enriched fixture minus every enriched
/// key, as `SaleSyncEnqueuer` and already-queued rows emit it.
fn legacy_fixture() -> Value {
    let mut fixture = complete_sale_fixture();
    for key in ENRICHED_KEYS {
        fixture.as_object_mut().unwrap().remove(key);
    }
    fixture
}

fn key_set(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .expect("fixture is an object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

#[test]
fn complete_sale_fixture_pins_producer_key_sets() {
    let fixture = complete_sale_fixture();
    assert_eq!(
        key_set(&fixture),
        [
            "created_at",
            "currency",
            "customer_id",
            "discount_minor",
            "line_items",
            "market_profile",
            "payment_method",
            "sale_id",
            "service_minor",
            "subtotal_minor",
            "tax_total_minor",
            "tip_minor",
            "total_minor"
        ]
    );
    assert_eq!(
        key_set(&fixture["line_items"][0]),
        ["qty", "sku", "tax_minor", "tax_rate_id", "unit_price_minor"]
    );
    assert_eq!(
        key_set(&fixture["market_profile"]),
        [
            "country_code",
            "currency",
            "default_locale",
            "enabled_payment_rails",
            "legal_entity_id",
            "location_id",
            "tax_regime",
            "timezone"
        ]
    );

    let payload: CompleteSalePayload =
        serde_json::from_value(fixture).expect("producer fixture parses");
    assert_eq!(payload.sale_id, "sale-1");
    assert_eq!(payload.customer_id, None);
    assert_eq!(payload.subtotal_minor, Some(110_000));
    assert_eq!(payload.tax_total_minor, Some(11_000));
    assert_eq!(payload.discount_minor, Some(0));
    assert_eq!(payload.tip_minor, Some(0));
    assert_eq!(payload.service_minor, Some(0));
    assert_eq!(payload.payment_method.as_deref(), Some("qris"));
    assert_eq!(
        payload.created_at.as_deref(),
        Some("2026-12-25T04:00:00.000Z")
    );
    assert_eq!(payload.line_items.len(), 2);
    assert_eq!(payload.line_items[1].tax_rate_id, None);
    let profile = payload.market_profile.expect("profile present");
    assert_eq!(profile.timezone, "Asia/Jakarta");
}

#[test]
fn complete_sale_without_market_profile_or_with_null_profile_parses() {
    // Producer omits the key when no profile resolves, and emits null if
    // serializing it fails — both must parse to None.
    let mut omitted = complete_sale_fixture();
    omitted.as_object_mut().unwrap().remove("market_profile");
    let payload: CompleteSalePayload = serde_json::from_value(omitted).unwrap();
    assert_eq!(payload.market_profile, None);

    let mut null_profile = complete_sale_fixture();
    null_profile["market_profile"] = Value::Null;
    let payload: CompleteSalePayload = serde_json::from_value(null_profile).unwrap();
    assert_eq!(payload.market_profile, None);
}

#[test]
fn complete_sale_missing_always_sent_keys_fail_deserialization() {
    for key in [
        "sale_id",
        "total_minor",
        "currency",
        "customer_id",
        "line_items",
    ] {
        let mut broken = complete_sale_fixture();
        broken.as_object_mut().unwrap().remove(key);
        assert!(
            serde_json::from_value::<CompleteSalePayload>(broken).is_err(),
            "missing {key} must fail, not default"
        );
    }
    for key in ["sku", "qty", "unit_price_minor", "tax_minor", "tax_rate_id"] {
        let mut broken = complete_sale_fixture();
        broken["line_items"][0].as_object_mut().unwrap().remove(key);
        assert!(
            serde_json::from_value::<CompleteSalePayload>(broken).is_err(),
            "missing line {key} must fail, not default"
        );
    }
}

#[test]
fn legacy_market_profile_with_statutory_rounding_still_parses() {
    // Phase 0 7B removed the declaration; queued legacy payloads carry it.
    let mut legacy = complete_sale_fixture();
    legacy["market_profile"]["statutory_rounding"] = json!("half_up");
    let payload: CompleteSalePayload = serde_json::from_value(legacy).unwrap();
    assert!(payload.market_profile.is_some());
}

#[test]
fn refund_sale_fixture_pins_producer_key_sets() {
    let fixture = json!({
        "id": "refund-1",
        "sale_id": "sale-1",
        "total_minor": 50_000,
        "currency": "IDR",
        "reason": "wrong item",
        "note": "",
        "processed_by": "user-1",
        "created_at": "2026-12-25T04:00:00.000Z",
        "lines": [{
            "id": "rline-1",
            "sale_line_id": "sline-1",
            "sku": "KOPI-01",
            "qty": 1,
            "unit_minor": 50_000,
            "line_minor": 50_000,
            "currency": "IDR",
            "created_at": "2026-12-25T04:00:00.000Z"
        }]
    });
    assert_eq!(
        key_set(&fixture),
        [
            "created_at",
            "currency",
            "id",
            "lines",
            "note",
            "processed_by",
            "reason",
            "sale_id",
            "total_minor"
        ]
    );
    assert_eq!(
        key_set(&fixture["lines"][0]),
        [
            "created_at",
            "currency",
            "id",
            "line_minor",
            "qty",
            "sale_line_id",
            "sku",
            "unit_minor"
        ]
    );
    let payload: RefundSalePayload = serde_json::from_value(fixture).unwrap();
    assert_eq!(payload.id, "refund-1");
    assert_eq!(payload.lines[0].line_minor, 50_000);

    let mut broken = json!({"id": "refund-1", "sale_id": "sale-1"});
    broken["total_minor"] = json!(1);
    assert!(serde_json::from_value::<RefundSalePayload>(broken).is_err());
}

#[test]
fn void_sale_fixture_is_sale_id_only() {
    let fixture = json!({"sale_id": "sale-1"});
    assert_eq!(key_set(&fixture), ["sale_id"]);
    let payload: VoidSalePayload = serde_json::from_value(fixture).unwrap();
    assert_eq!(payload.sale_id, "sale-1");
    assert!(serde_json::from_value::<VoidSalePayload>(json!({})).is_err());
}

fn payload_from(fixture: Value) -> CompleteSalePayload {
    serde_json::from_value(fixture).expect("fixture parses")
}

#[test]
fn rederive_exact_sale() {
    let derived = rederive_sale_totals(&payload_from(complete_sale_fixture())).unwrap();
    assert_eq!(derived.currency.to_string(), "IDR");
    assert_eq!(derived.subtotal_minor, 110_000);
    assert_eq!(derived.tax_total_minor, 11_000);
    assert_eq!(derived.gross_minor, 121_000);
    assert_eq!(derived.line_totals_minor, [100_000, 10_000]);
}

#[test]
fn rederive_accepts_discounted_total_below_gross() {
    // Legacy range rule: discount is unobservable in a thin payload, so a
    // total below gross is legitimate and must not dead-letter.
    let mut fixture = legacy_fixture();
    fixture["total_minor"] = json!(100_000);
    assert!(rederive_sale_totals(&payload_from(fixture)).is_ok());
}

#[test]
fn rederive_refuses_total_above_gross() {
    let mut fixture = legacy_fixture();
    fixture["total_minor"] = json!(121_001);
    assert_eq!(
        rederive_sale_totals(&payload_from(fixture)),
        Err(RederiveError::TotalExceedsGross {
            total_minor: 121_001,
            gross_minor: 121_000,
        })
    );
}

#[test]
fn rederive_refuses_malformed_money_and_qty() {
    let cases: Vec<(Value, RederiveError)> = vec![
        (
            {
                let mut f = complete_sale_fixture();
                f["line_items"][0]["qty"] = json!(0);
                f
            },
            RederiveError::NonPositiveQty { line: 0, qty: 0 },
        ),
        (
            {
                let mut f = complete_sale_fixture();
                f["line_items"][1]["qty"] = json!(-2);
                f
            },
            RederiveError::NonPositiveQty { line: 1, qty: -2 },
        ),
        (
            {
                let mut f = complete_sale_fixture();
                f["line_items"][0]["unit_price_minor"] = json!(-1);
                f
            },
            RederiveError::NegativeAmount {
                field: "unit_price_minor",
                line: Some(0),
                value: -1,
            },
        ),
        (
            {
                let mut f = complete_sale_fixture();
                f["line_items"][0]["tax_minor"] = json!(-5);
                f
            },
            RederiveError::NegativeAmount {
                field: "tax_minor",
                line: Some(0),
                value: -5,
            },
        ),
        (
            {
                let mut f = complete_sale_fixture();
                f["total_minor"] = json!(-1);
                f
            },
            RederiveError::NegativeAmount {
                field: "total_minor",
                line: None,
                value: -1,
            },
        ),
        (
            {
                let mut f = complete_sale_fixture();
                f["sale_id"] = json!("  ");
                f
            },
            RederiveError::BlankSaleId,
        ),
        (
            {
                let mut f = complete_sale_fixture();
                f["currency"] = json!("RUPIAH");
                f
            },
            RederiveError::InvalidCurrency("RUPIAH".to_string()),
        ),
    ];
    for (fixture, expected) in cases {
        assert_eq!(rederive_sale_totals(&payload_from(fixture)), Err(expected));
    }
}

/// A whitespace- or control-bearing sale_id names no terminal sale: it is the
/// materializer idempotency key verbatim, so `" sale-1 "` would
/// materialize a SECOND sale beside `sale-1` (double-counted revenue),
/// a padded refund would net against a phantom sale, and a padded
/// void would miss the real row. Refuse, never trim into a sale the
/// payload did not name (same rule as QRIS and location identities).
#[test]
fn sale_payloads_refuse_whitespace_or_control_bearing_sale_id() {
    for sale_id in [
        " sale-1",
        "sale-1 ",
        "sale 1",
        "sale\t1",
        "sale\u{1}1",
        "sale\u{7f}1",
        "",
    ] {
        let mut fixture = complete_sale_fixture();
        fixture["sale_id"] = json!(sale_id);
        assert_eq!(
            rederive_sale_totals(&payload_from(fixture)),
            Err(RederiveError::BlankSaleId),
            "complete_sale sale_id {sale_id:?} must be refused"
        );
        let refund = RefundSalePayload {
            id: "refund-1".to_string(),
            sale_id: sale_id.to_string(),
            total_minor: 50_000,
            currency: "IDR".to_string(),
            reason: "wrong item".to_string(),
            note: String::default(),
            processed_by: "user-1".to_string(),
            created_at: "2026-12-25T04:00:00.000Z".to_string(),
            lines: Vec::new(),
        };
        assert_eq!(
            validate_refund_sale_payload(&refund),
            Err(RederiveError::BlankSaleId),
            "refund_sale sale_id {sale_id:?} must be refused"
        );
        let void = VoidSalePayload {
            sale_id: sale_id.to_string(),
        };
        assert_eq!(
            validate_void_sale_payload(&void),
            Err(RederiveError::BlankSaleId),
            "void_sale sale_id {sale_id:?} must be refused"
        );
    }
    // The unpadded identity every producer emits still validates.
    let refund = RefundSalePayload {
        id: "refund-1".to_string(),
        sale_id: "sale-1".to_string(),
        total_minor: 50_000,
        currency: "IDR".to_string(),
        reason: "wrong item".to_string(),
        note: String::default(),
        processed_by: "user-1".to_string(),
        created_at: "2026-12-25T04:00:00.000Z".to_string(),
        lines: Vec::new(),
    };
    assert!(validate_refund_sale_payload(&refund).is_ok());
    assert!(
        validate_void_sale_payload(&VoidSalePayload {
            sale_id: "sale-1".to_string()
        })
        .is_ok()
    );
}

/// The refund's own id is its idempotency key and each line id /
/// sale_line_id names a row verbatim: a padded refund id would
/// materialize a second refund beside the real one (double-counted
/// money back), a padded line id a phantom line, and a padded
/// sale_line_id would miss the sale line it claims to refund.
/// Refuse, never trim into an identity the payload did not name
/// (same rule as the sale_id check above).
#[test]
fn refund_payload_refuses_whitespace_bearing_refund_and_line_ids() {
    fn line(id: &str, sale_line_id: &str) -> RefundSaleLine {
        RefundSaleLine {
            id: id.to_string(),
            sale_line_id: sale_line_id.to_string(),
            sku: "KOPI-01".to_string(),
            qty: 1,
            unit_minor: 50_000,
            line_minor: 50_000,
            currency: "IDR".to_string(),
            created_at: "2026-12-25T04:00:00.000Z".to_string(),
        }
    }
    fn refund() -> RefundSalePayload {
        RefundSalePayload {
            id: "refund-1".to_string(),
            sale_id: "sale-1".to_string(),
            total_minor: 50_000,
            currency: "IDR".to_string(),
            reason: "wrong item".to_string(),
            note: String::default(),
            processed_by: "user-1".to_string(),
            created_at: "2026-12-25T04:00:00.000Z".to_string(),
            lines: vec![line("rline-1", "sline-1")],
        }
    }
    assert!(validate_refund_sale_payload(&refund()).is_ok());
    for bad in [
        " refund-1",
        "refund-1 ",
        "refund 1",
        "refund\t1",
        "refund\u{7}1",
        "",
    ] {
        let mut payload = refund();
        payload.id = bad.to_string();
        assert_eq!(
            validate_refund_sale_payload(&payload),
            Err(RederiveError::InvalidIdentity {
                field: "id",
                line: None
            }),
            "refund id {bad:?} must be refused"
        );
        let mut payload = refund();
        payload.lines[0].id = bad.to_string();
        assert_eq!(
            validate_refund_sale_payload(&payload),
            Err(RederiveError::InvalidIdentity {
                field: "lines.id",
                line: Some(0)
            }),
            "refund line id {bad:?} must be refused"
        );
        let mut payload = refund();
        payload.lines[0].sale_line_id = bad.to_string();
        assert_eq!(
            validate_refund_sale_payload(&payload),
            Err(RederiveError::InvalidIdentity {
                field: "lines.sale_line_id",
                line: Some(0)
            }),
            "refund sale_line_id {bad:?} must be refused"
        );
    }
    // A bad identity on a later line is refused too, not just line 0.
    let mut payload = refund();
    payload.lines.push(line(" rline-2", "sline-2"));
    assert_eq!(
        validate_refund_sale_payload(&payload),
        Err(RederiveError::InvalidIdentity {
            field: "lines.id",
            line: Some(1)
        })
    );
}

/// `processed_by` is the staff identity refund attribution matches
/// verbatim (`refunds.processed_by = ?` in shift totals): a
/// padded/blank/control-bearing value attributes the refund to a
/// user who can never match, silently dropping it from that user's
/// totals. It is a required user id on the producer, never an
/// optional — refuse the garbled spelling, never trim.
#[test]
fn refund_payload_refuses_garbled_processed_by() {
    fn refund() -> RefundSalePayload {
        RefundSalePayload {
            id: "refund-1".to_string(),
            sale_id: "sale-1".to_string(),
            total_minor: 50_000,
            currency: "IDR".to_string(),
            reason: "wrong item".to_string(),
            note: String::default(),
            processed_by: "user-1".to_string(),
            created_at: "2026-12-25T04:00:00.000Z".to_string(),
            lines: Vec::new(),
        }
    }
    assert!(validate_refund_sale_payload(&refund()).is_ok());
    for bad in [
        " user-1",
        "user-1 ",
        "user 1",
        "user\t1",
        "user\u{7}1",
        "",
        "   ",
    ] {
        let mut payload = refund();
        payload.processed_by = bad.to_string();
        assert_eq!(
            validate_refund_sale_payload(&payload),
            Err(RederiveError::InvalidIdentity {
                field: "processed_by",
                line: None
            }),
            "processed_by {bad:?} must be refused"
        );
    }
}

/// `customer_id` and `market_profile.location_id` are identities the
/// materializer stores verbatim: a padded/blank/control-bearing
/// customer id would link the sale to a customer row that can never
/// match, and a garbled profile location id would bucket the sale
/// under a location that does not exist (the location payload arm
/// already refuses the same spelling for the location itself).
/// Refuse, never trim. The documented absences stay legitimate:
/// `customer_id: null` (walk-in sale) and an absent/null
/// `market_profile` (no profile resolved).
#[test]
fn rederive_refuses_garbled_customer_and_profile_location_ids() {
    // Producer shapes still validate.
    let mut fixture = complete_sale_fixture();
    fixture["customer_id"] = json!("cust-1");
    assert!(rederive_sale_totals(&payload_from(fixture)).is_ok());
    assert!(rederive_sale_totals(&payload_from(complete_sale_fixture())).is_ok());
    let mut no_profile = complete_sale_fixture();
    no_profile.as_object_mut().unwrap().remove("market_profile");
    assert!(rederive_sale_totals(&payload_from(no_profile)).is_ok());

    for bad in [
        " cust-1",
        "cust-1 ",
        "cust 1",
        "cust\t1",
        "cust\u{7}1",
        "",
        "   ",
    ] {
        let mut fixture = complete_sale_fixture();
        fixture["customer_id"] = json!(bad);
        assert_eq!(
            rederive_sale_totals(&payload_from(fixture)),
            Err(RederiveError::InvalidIdentity {
                field: "customer_id",
                line: None
            }),
            "customer_id {bad:?} must be refused"
        );
    }
    for bad in [
        " loc-1",
        "loc-1 ",
        "loc 1",
        "loc\t1",
        "loc\u{7}1",
        "",
        "   ",
    ] {
        let mut fixture = complete_sale_fixture();
        fixture["market_profile"]["location_id"] = json!(bad);
        assert_eq!(
            rederive_sale_totals(&payload_from(fixture)),
            Err(RederiveError::InvalidIdentity {
                field: "market_profile.location_id",
                line: None
            }),
            "market_profile.location_id {bad:?} must be refused"
        );
    }
}

#[test]
fn rederive_canonicalizes_currency_and_handles_zero_line_sale() {
    let fixture = json!({
        "sale_id": "sale-empty",
        "total_minor": 0,
        "currency": "idr",
        "customer_id": "cust-1",
        "line_items": []
    });
    let derived = rederive_sale_totals(&payload_from(fixture)).unwrap();
    assert_eq!(derived.currency.to_string(), "IDR");
    assert_eq!(derived.gross_minor, 0);
    assert_eq!(derived.line_totals_minor, [] as [i64; 0]);
}

#[test]
fn rederive_overflow_is_refused_not_wrapped() {
    let fixture = json!({
        "sale_id": "sale-huge",
        "total_minor": 0,
        "currency": "IDR",
        "customer_id": null,
        "line_items": [
            {"sku": "X", "qty": i64::MAX, "unit_price_minor": 2,
             "tax_minor": 0, "tax_rate_id": null}
        ]
    });
    assert_eq!(
        rederive_sale_totals(&payload_from(fixture)),
        Err(RederiveError::Overflow)
    );
}

// ── ARCH-01 D-A enrichment ─────────────────────────────────────

#[test]
fn legacy_thin_payload_still_parses_with_enriched_fields_absent() {
    let payload = payload_from(legacy_fixture());
    assert_eq!(payload.subtotal_minor, None);
    assert_eq!(payload.tax_total_minor, None);
    assert_eq!(payload.discount_minor, None);
    assert_eq!(payload.tip_minor, None);
    assert_eq!(payload.service_minor, None);
    assert_eq!(payload.payment_method, None);
    assert_eq!(payload.created_at, None);
    assert!(rederive_sale_totals(&payload).is_ok());

    // Each enriched key is optional-on-wire: removing any one still
    // parses (a partial money block is refused at re-derive, below).
    for key in ENRICHED_KEYS {
        let mut broken = complete_sale_fixture();
        broken.as_object_mut().unwrap().remove(key);
        assert!(
            serde_json::from_value::<CompleteSalePayload>(broken).is_ok(),
            "missing enriched {key} must still parse"
        );
    }
    // payment_method null (unstamped sale) parses to None.
    let mut null_method = complete_sale_fixture();
    null_method["payment_method"] = Value::Null;
    assert_eq!(payload_from(null_method).payment_method, None);
}

#[test]
fn enriched_exact_sale_with_discount_tip_and_service_accepts() {
    // 110_000 + 11_000 - 10_000 + 5_000 + 2_500 = 118_500.
    let mut fixture = complete_sale_fixture();
    fixture["discount_minor"] = json!(10_000);
    fixture["tip_minor"] = json!(5_000);
    fixture["service_minor"] = json!(2_500);
    fixture["total_minor"] = json!(118_500);
    assert!(rederive_sale_totals(&payload_from(fixture)).is_ok());

    // Tip/service carry the total ABOVE gross — the sale the legacy
    // range rule had to refuse. Enriched exactness accepts it:
    // 110_000 + 11_000 - 0 + 5_000 + 0 = 126_000 > 121_000 gross.
    let mut fixture = complete_sale_fixture();
    fixture["tip_minor"] = json!(5_000);
    fixture["total_minor"] = json!(126_000);
    assert!(rederive_sale_totals(&payload_from(fixture)).is_ok());
}

#[test]
fn enriched_total_mismatch_refuses_even_inside_legacy_range() {
    // Below gross, so the legacy range rule would accept; the enriched
    // block proves the total should be 121_000, so exactness refuses.
    let mut fixture = complete_sale_fixture();
    fixture["total_minor"] = json!(120_000);
    assert_eq!(
        rederive_sale_totals(&payload_from(fixture)),
        Err(RederiveError::TotalMismatch {
            total_minor: 120_000,
            expected_minor: 121_000,
        })
    );
}

#[test]
fn enriched_partial_block_negative_and_tax_mismatch_refuse() {
    // Partial money block: refused, never downgraded to the range rule
    // (this total is inside the legacy range).
    let mut fixture = complete_sale_fixture();
    fixture.as_object_mut().unwrap().remove("discount_minor");
    fixture["total_minor"] = json!(100_000);
    assert_eq!(
        rederive_sale_totals(&payload_from(fixture)),
        Err(RederiveError::PartialEnrichment)
    );

    // Negative enriched component.
    let mut fixture = complete_sale_fixture();
    fixture["tip_minor"] = json!(-1);
    assert_eq!(
        rederive_sale_totals(&payload_from(fixture)),
        Err(RederiveError::NegativeAmount {
            field: "tip_minor",
            line: None,
            value: -1,
        })
    );

    // tax_total_minor contradicting the lines, identity otherwise exact:
    // 110_000 + 10_000 - 0 + 0 + 0 = 120_000.
    let mut fixture = complete_sale_fixture();
    fixture["tax_total_minor"] = json!(10_000);
    fixture["total_minor"] = json!(120_000);
    assert_eq!(
        rederive_sale_totals(&payload_from(fixture)),
        Err(RederiveError::TaxTotalMismatch {
            tax_total_minor: 10_000,
            lines_tax_minor: 11_000,
        })
    );

    // Blank enriched strings are malformed, not values.
    for (key, field) in [
        ("created_at", "created_at"),
        ("payment_method", "payment_method"),
    ] {
        let mut fixture = complete_sale_fixture();
        fixture[key] = json!("  ");
        assert_eq!(
            rederive_sale_totals(&payload_from(fixture)),
            Err(RederiveError::BlankEnrichedField(field))
        );
    }
}

// ── Location payload contract (quota materialize) ────────────────────────

#[test]
fn location_payload_parses_profile_shape_and_ignores_spoofed_tenant() {
    let payload = json!({
        "id": "default",
        "name": "Main",
        "address": "Jl. Merdeka 1",
        "tax_id": "",
        "currency": "IDR",
        "timezone": "Asia/Jakarta",
        "is_primary": true,
        "created_at": "2026-01-01T00:00:00.000Z",
        "updated_at": "2026-01-02T07:00:00+07:00",
        // Unknown fields are tolerated and ignored — above all a
        // spoofed tenant_id, which must never be trusted.
        "tenant_id": "someone-else",
        "legal_entity_id": "ent-1",
        "index_id": 7,
        "ticket_prefix": "MAIN",
        "future_field": {"nested": true}
    })
    .to_string();
    let parsed = parse_location_item("location.created", &payload)
        .expect("location action")
        .expect("valid payload");
    assert_eq!(parsed.location_id(), "default");
    assert_eq!(parsed.cloud_id("tenant-a"), "tenant-a:default");
    match parsed {
        LocationMaterialize::Upsert(p) => {
            assert_eq!(p.name, "Main");
            assert_eq!(p.is_primary, Some(true));
            // Stamps normalize to UTC millis so the SQL text guard is a
            // time comparison.
            assert_eq!(p.updated_at, "2026-01-02T00:00:00.000Z");
        }
        other => panic!("expected upsert, got {other:?}"),
    }
}

#[test]
fn location_payload_accepts_location_id_alias_and_int_primary() {
    let payload = json!({
        "location_id": "branch-1",
        "name": "Branch",
        "is_primary": 0,
        "updated_at": "2026-01-02T00:00:00Z"
    })
    .to_string();
    let parsed = parse_location_item("location.updated", &payload)
        .expect("location action")
        .expect("valid payload");
    assert_eq!(parsed.location_id(), "branch-1");
}

#[test]
fn location_payload_refuses_non_boolean_int_primary_by_name() {
    // Boolean B sync-ingest door: a peer sending is_primary 2/-1 must
    // be refused by name, never coerced to true.
    for bad in [2, -1] {
        let payload = json!({
            "id": "branch-1",
            "name": "Branch",
            "is_primary": bad,
            "updated_at": "2026-01-02T00:00:00Z"
        })
        .to_string();
        let err = parse_location_item("location.updated", &payload)
            .expect("location action")
            .expect_err("non-boolean is_primary must refuse");
        let msg = format!("{err}");
        assert!(
            msg.contains("is_primary") && msg.contains("0 or 1"),
            "refusal must name is_primary and the exact domain, got: {msg}"
        );
    }
}

#[test]
fn location_payload_refuses_missing_or_blank_required_fields() {
    for (payload, why) in [
        (
            json!({"name": "Main", "updated_at": "2026-01-02T00:00:00Z"}),
            "no id",
        ),
        (
            json!({"id": "default", "updated_at": "2026-01-02T00:00:00Z"}),
            "no name",
        ),
        (json!({"id": "default", "name": "Main"}), "no updated_at"),
        (
            json!({"id": "  ", "name": "Main", "updated_at": "2026-01-02T00:00:00Z"}),
            "blank id",
        ),
        (
            json!({"id": "default", "name": "", "updated_at": "2026-01-02T00:00:00Z"}),
            "blank name",
        ),
        (
            json!({"id": "default", "name": "Main", "updated_at": "not-a-stamp"}),
            "bad updated_at",
        ),
        (
            json!({"id": "default", "name": "Main", "currency": "XX",
                   "updated_at": "2026-01-02T00:00:00Z"}),
            "bad currency",
        ),
    ] {
        let parsed = parse_location_item("location.created", &payload.to_string());
        assert!(
            matches!(parsed, Some(Err(_))),
            "{why} must be refused, got {parsed:?}"
        );
    }
}

/// A whitespace- or control-bearing location id names no terminal location: the
/// cloud row id is `{tenant}:{id}` verbatim, so `" branch-1 "` would
/// materialize a SECOND row beside `branch-1` — double-counting the
/// location against quota — and a padded delete would miss the real
/// row and leave the quota inflated. Refuse, never trim into an
/// identity the payload did not name (same rule as QRIS sale ids).
#[test]
fn location_payload_refuses_whitespace_or_control_bearing_location_id() {
    for id in [
        " branch-1",
        "branch-1 ",
        "branch 1",
        "branch\t1",
        "branch\u{1}1",
        "branch\u{7f}1",
    ] {
        for action in ["location.created", "location.updated"] {
            let payload = json!({
                "id": id,
                "name": "Branch",
                "updated_at": "2026-01-02T00:00:00Z"
            })
            .to_string();
            let parsed = parse_location_item(action, &payload);
            assert!(
                matches!(parsed, Some(Err(_))),
                "{action} with id {id:?} must be refused, got {parsed:?}"
            );
        }
        let parsed = parse_location_item("location.deleted", &json!({"id": id}).to_string());
        assert!(
            matches!(parsed, Some(Err(_))),
            "location.deleted with id {id:?} must be refused, got {parsed:?}"
        );
    }
}

#[test]
fn location_deleted_payload_and_non_location_actions() {
    let parsed = parse_location_item(
        "location.deleted",
        &json!({"id": "default", "updated_at": "2026-01-04T00:00:00Z"}).to_string(),
    )
    .expect("location action")
    .expect("valid delete");
    assert!(matches!(parsed, LocationMaterialize::Delete(_)));

    // Unstamped delete is valid (unconditional); blank id is not.
    assert!(
        parse_location_item("location.deleted", &json!({"id": "default"}).to_string())
            .expect("location action")
            .is_ok()
    );
    assert!(matches!(
        parse_location_item("location.deleted", &json!({"id": ""}).to_string()),
        Some(Err(_))
    ));

    // Other actions are not this contract's business.
    assert!(parse_location_item("complete_sale", "{}").is_none());
    assert!(parse_location_item("product.created", "{}").is_none());
}

#[test]
fn location_payload_refuses_out_of_bounds_stamps() {
    for (payload, why) in [
        (
            json!({"id": "default", "name": "Main", "updated_at": "9999-01-01T00:00:00Z"}),
            "far-future updated_at would win the monotonic guard forever",
        ),
        (
            json!({"id": "default", "name": "Main",
                   "created_at": "2026-01-03T00:00:00Z",
                   "updated_at": "2026-01-02T00:00:00Z"}),
            "created_at after updated_at",
        ),
        (
            json!({"id": "default", "name": "Main", "updated_at": "1999-12-31T23:59:59Z"}),
            "pre-2000 updated_at",
        ),
    ] {
        let parsed = parse_location_item("location.updated", &payload.to_string());
        assert!(
            matches!(parsed, Some(Err(_))),
            "{why} must be refused, got {parsed:?}"
        );
    }
    let parsed = parse_location_item(
        "location.deleted",
        &json!({"id": "default", "updated_at": "9999-01-01T00:00:00Z"}).to_string(),
    );
    assert!(
        matches!(parsed, Some(Err(_))),
        "far-future delete stamp must be refused, got {parsed:?}"
    );
}

#[test]
fn ledger_journal_contract_rejects_invalid_and_accepts_balanced_payload() {
    let valid = LedgerJournalPayload {
        id: "j-1".into(),
        source_type: "sale".into(),
        source_id: "s-1".into(),
        description: "Sale".into(),
        currency: "idr".into(),
        lines: vec![
            LedgerJournalLinePayload {
                id: "l-1".into(),
                account_id: "cash".into(),
                direction: "debit".into(),
                amount_minor: 100,
                currency: "IDR".into(),
            },
            LedgerJournalLinePayload {
                id: "l-2".into(),
                account_id: "revenue".into(),
                direction: "credit".into(),
                amount_minor: 100,
                currency: "IDR".into(),
            },
        ],
    };
    assert_eq!(validate_ledger_journal(&valid).unwrap(), "IDR");
    let mut bad = valid.clone();
    bad.lines[1].amount_minor = 99;
    assert!(validate_ledger_journal(&bad).is_err());
    bad.lines[1].amount_minor = 100;
    bad.lines[0].amount_minor = 0;
    assert!(validate_ledger_journal(&bad).is_err());
    let mut duplicate = valid.clone();
    duplicate.lines[1].id = duplicate.lines[0].id.clone();
    assert!(validate_ledger_journal(&duplicate).is_err());
}

#[test]
fn ledger_sqlite_materializer_is_idempotent_and_rejects_conflicting_replay() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!(
        "../../../../crates/kasirmu-core/migrations/20261230_general_ledger.sql"
    ))
    .unwrap();
    conn.execute("INSERT INTO ledger_accounts (id,tenant_id,code,name,account_type,currency) VALUES ('cash','tenant-a','1000','Cash','asset','IDR'),('revenue','tenant-a','4000','Revenue','revenue','IDR')", []).unwrap();
    let journal = LedgerJournalPayload {
        id: "j-1".into(),
        source_type: "sale".into(),
        source_id: "s-1".into(),
        description: "Sale".into(),
        currency: "IDR".into(),
        lines: vec![
            LedgerJournalLinePayload {
                id: "l-1".into(),
                account_id: "cash".into(),
                direction: "debit".into(),
                amount_minor: 100,
                currency: "IDR".into(),
            },
            LedgerJournalLinePayload {
                id: "l-2".into(),
                account_id: "revenue".into(),
                direction: "credit".into(),
                amount_minor: 100,
                currency: "IDR".into(),
            },
        ],
    };
    let mut mixed_case = journal.clone();
    mixed_case.currency = "idr".into();
    mixed_case
        .lines
        .iter_mut()
        .for_each(|line| line.currency = "idr".into());
    materialize_ledger_journal_sqlite(&conn, "tenant-a", &mixed_case).unwrap();
    materialize_ledger_journal_sqlite(&conn, "tenant-a", &mixed_case).unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let mut conflict = journal.clone();
    conflict.description = "Changed".into();
    assert!(materialize_ledger_journal_sqlite(&conn, "tenant-a", &conflict).is_err());
    let mut line_conflict = journal.clone();
    line_conflict.lines[0].amount_minor = 99;
    line_conflict.lines[1].amount_minor = 99;
    assert!(materialize_ledger_journal_sqlite(&conn, "tenant-a", &line_conflict).is_err());
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_lines", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    let mut other_tenant = journal.clone();
    other_tenant.source_id = "s-tenant-b".into();
    assert!(materialize_ledger_journal_sqlite(&conn, "tenant-b", &other_tenant).is_err());
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let mut source_collision = journal.clone();
    source_collision.id = "j-source-conflict".into();
    assert!(materialize_ledger_journal_sqlite(&conn, "tenant-a", &source_collision).is_err());
    let mut line_collision = journal.clone();
    line_collision.id = "j-tenant-b".into();
    line_collision.source_id = "s-line-tenant-b".into();
    assert!(materialize_ledger_journal_sqlite(&conn, "tenant-b", &line_collision).is_err());
}

#[test]
fn ledger_account_mapping_and_period_actions_parse_strictly() {
    let account = parse_ledger_account_item("ledger.account.upsert", &serde_json::json!({"id":"a","code":"1000","name":"Cash","account_type":"asset","currency":"IDR","parent_id":null,"active":true}).to_string()).unwrap().unwrap();
    assert_eq!(account.code, "1000");
    let mapping = parse_ledger_mapping_item("ledger.mapping.upsert", &serde_json::json!({"id":"m","currency":"IDR","purpose":"tender","method":"cash","account_id":"a","active":true}).to_string()).unwrap().unwrap();
    assert_eq!(mapping.method, "cash");
    let mixed_method = LedgerMappingPayload {
        id: "m2".into(),
        currency: "IDR".into(),
        purpose: "tender".into(),
        method: " CASH ".into(),
        account_id: "a".into(),
        active: true,
    };
    assert_eq!(mixed_method.method.trim().to_ascii_lowercase(), "cash");
    let non_tender_method = LedgerMappingPayload {
        method: "cash".into(),
        purpose: "revenue".into(),
        ..mixed_method.clone()
    };
    assert!(validate_ledger_mapping(&non_tender_method).is_err());
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!(
        "../../../../crates/kasirmu-core/migrations/20261230_general_ledger.sql"
    ))
    .unwrap();
    conn.execute("INSERT INTO ledger_accounts (id,tenant_id,code,name,account_type,currency) VALUES ('a','tenant-a','1000','Cash','asset','IDR')", []).unwrap();
    conn.execute_batch(include_str!(
        "../../../../crates/kasirmu-core/migrations/20261230_ledger_account_mappings.sql"
    ))
    .unwrap();
    materialize_ledger_mapping_sqlite(&conn, "tenant-a", &mixed_method).unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT method FROM ledger_account_mappings WHERE id = 'm2'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "cash"
    );
    conn.execute("INSERT INTO ledger_accounts (id,tenant_id,code,name,account_type,currency) VALUES ('b','tenant-b','1000','Cash','asset','IDR')", []).unwrap();
    let mut mapping_collision = mixed_method.clone();
    mapping_collision.account_id = "b".into();
    assert!(materialize_ledger_mapping_sqlite(&conn, "tenant-b", &mapping_collision).is_err());
    let invalid_mapping = LedgerMappingPayload {
        id: "m".into(),
        currency: "IDR".into(),
        purpose: "bogus".into(),
        method: "".into(),
        account_id: "a".into(),
        active: true,
    };
    assert!(validate_ledger_mapping(&invalid_mapping).is_err());
    let missing_method = LedgerMappingPayload {
        purpose: "tender".into(),
        ..invalid_mapping
    };
    assert!(validate_ledger_mapping(&missing_method).is_err());
    let period = parse_ledger_period_item("ledger.period.upsert", &serde_json::json!({"id":"p","currency":"IDR","starts_on":"2027-01-01","ends_on":"2027-01-31","closed_at":null,"closed_by":null}).to_string()).unwrap().unwrap();
    assert_eq!(period.ends_on, "2027-01-31");
    let anonymous_close = LedgerPeriodPayload {
        id: "p".into(),
        currency: "IDR".into(),
        starts_on: "2027-01-01".into(),
        ends_on: "2027-01-31".into(),
        closed_at: Some("2027-01-31T23:00:00Z".into()),
        closed_by: None,
    };
    assert!(validate_ledger_period(&anonymous_close).is_ok());
    let open_with_closer = LedgerPeriodPayload {
        closed_at: None,
        closed_by: Some("operator".into()),
        ..anonymous_close.clone()
    };
    assert!(validate_ledger_period(&open_with_closer).is_err());
    let malformed_period = LedgerPeriodPayload {
        id: "p".into(),
        currency: "IDR".into(),
        starts_on: "2027-02-30".into(),
        ends_on: "2027-03-01".into(),
        closed_at: Some("now".into()),
        closed_by: None,
    };
    assert!(validate_ledger_period(&malformed_period).is_err());
    let mut bad_timestamp = anonymous_close.clone();
    bad_timestamp.closed_at = Some("not-a-timestamp".into());
    assert!(validate_ledger_period(&bad_timestamp).is_err());
    assert!(
        parse_ledger_account_item("ledger.account.upsert", "{}")
            .unwrap()
            .is_err()
    );
    conn.execute_batch(include_str!(
        "../../../../crates/kasirmu-core/migrations/20261233_ledger_periods.sql"
    ))
    .unwrap();
    materialize_ledger_period_sqlite(&conn, "tenant-a", &anonymous_close).unwrap();
    let mut period_collision = anonymous_close.clone();
    period_collision.ends_on = "2027-02-28".into();
    assert!(materialize_ledger_period_sqlite(&conn, "tenant-b", &period_collision).is_err());
}

#[test]
fn ledger_account_materializer_rejects_invalid_type_and_missing_parent() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!(
        "../../../../crates/kasirmu-core/migrations/20261230_general_ledger.sql"
    ))
    .unwrap();
    let invalid = LedgerAccountPayload {
        id: "a".into(),
        code: "1000".into(),
        name: "Cash".into(),
        account_type: "bogus".into(),
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    assert!(materialize_ledger_account_sqlite(&conn, "tenant-a", &invalid).is_err());
    let child = LedgerAccountPayload {
        account_type: "asset".into(),
        parent_id: Some("missing".into()),
        ..invalid.clone()
    };
    assert!(materialize_ledger_account_sqlite(&conn, "tenant-a", &child).is_err());
    let valid = LedgerAccountPayload {
        account_type: "asset".into(),
        ..invalid.clone()
    };
    materialize_ledger_account_sqlite(&conn, "tenant-a", &valid).unwrap();
    let mut code_collision = valid.clone();
    code_collision.id = "different-id".into();
    assert!(materialize_ledger_account_sqlite(&conn, "tenant-a", &code_collision).is_err());
    let mut other_tenant = valid.clone();
    other_tenant.code = "2000".into();
    assert!(materialize_ledger_account_sqlite(&conn, "tenant-b", &other_tenant).is_err());
    let self_parent = LedgerAccountPayload {
        parent_id: Some("a".into()),
        ..invalid
    };
    assert!(materialize_ledger_account_sqlite(&conn, "tenant-a", &self_parent).is_err());
}

#[test]
fn ledger_mapping_rejects_missing_or_cross_tenant_account() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!(
        "../../../../crates/kasirmu-core/migrations/20261230_general_ledger.sql"
    ))
    .unwrap();
    conn.execute("INSERT INTO ledger_accounts (id,tenant_id,code,name,account_type,currency) VALUES ('cash','tenant-a','1000','Cash','asset','IDR')", []).unwrap();
    let payload = LedgerMappingPayload {
        id: "map-1".into(),
        currency: "IDR".into(),
        purpose: "tender".into(),
        method: "cash".into(),
        account_id: "missing".into(),
        active: true,
    };
    assert!(materialize_ledger_mapping_sqlite(&conn, "tenant-a", &payload).is_err());
    let mut cross_tenant = payload.clone();
    cross_tenant.account_id = "cash".into();
    assert!(materialize_ledger_mapping_sqlite(&conn, "tenant-b", &cross_tenant).is_err());
}

#[test]
fn materializer_ignores_unrelated_actions() {
    assert!(parse_ledger_journal_item("product.created", "{}").is_none());
    assert!(parse_ledger_account_item("product.created", "{}").is_none());
    assert!(parse_ledger_mapping_item("product.created", "{}").is_none());
    assert!(parse_ledger_period_item("product.created", "{}").is_none());
}

#[test]
fn materialize_refuses_out_of_bounds_sale_and_refund_stamps() {
    let mut sale: CompleteSalePayload = serde_json::from_value(json!({
        "sale_id": "sale-1", "total_minor": 100, "currency": "IDR",
        "customer_id": null, "line_items": [],
        "created_at": "9999-01-01T00:00:00Z"
    }))
    .unwrap();
    assert!(
        rederive_sale_totals(&sale).is_err(),
        "far-future sale created_at"
    );
    sale.created_at = Some("not-a-stamp".into());
    assert!(
        rederive_sale_totals(&sale).is_err(),
        "garbage sale created_at"
    );

    let refund: RefundSalePayload = serde_json::from_value(json!({
        "id": "ref-1", "sale_id": "sale-1", "total_minor": 100, "currency": "IDR",
        "reason": "x", "note": "", "processed_by": "u1",
        "created_at": "9999-01-01T00:00:00Z", "lines": []
    }))
    .unwrap();
    assert!(
        validate_refund_sale_payload(&refund).is_err(),
        "far-future refund created_at"
    );
}

// ── Ledger mirror receiver ──────────────────────────────────────────────
//
// No terminal producer enqueues ledger actions yet; the cloud receiver
// is what exists, so these pin its contract directly: parse verdicts,
// tenant-guarded upserts, balanced-journal materialization with an
// idempotent replay, and every refusal that keeps a malformed or
// mismatched journal out of the mirror.

fn ledger_conn() -> rusqlite::Connection {
    kasirmu_core::migrations::fresh_db()
}

fn ledger_count(conn: &rusqlite::Connection, table: &str) -> i64 {
    assert!(
        matches!(
            table,
            "ledger_accounts"
                | "ledger_account_mappings"
                | "ledger_periods"
                | "ledger_journals"
                | "ledger_lines"
        ),
        "ledger_count only counts ledger tables, got {table}"
    );
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .expect("count ledger rows")
}

fn ledger_account(id: &str, code: &str, account_type: &str) -> LedgerAccountPayload {
    LedgerAccountPayload {
        id: id.into(),
        code: code.into(),
        name: format!("Account {code}"),
        account_type: account_type.into(),
        // Lowercase on purpose: the SQLite arm stores the canonical
        // uppercase code, and the journal account check compares
        // against the journal's canonicalized currency.
        currency: "idr".into(),
        parent_id: None,
        active: true,
    }
}

fn ledger_journal() -> LedgerJournalPayload {
    LedgerJournalPayload {
        id: "journal-1".into(),
        source_type: "sale".into(),
        source_id: "sale-1".into(),
        description: "Sale sale-1".into(),
        currency: "idr".into(),
        lines: vec![
            LedgerJournalLinePayload {
                id: "line-1".into(),
                account_id: "acct-cash".into(),
                direction: "debit".into(),
                amount_minor: 121_000,
                currency: "idr".into(),
            },
            LedgerJournalLinePayload {
                id: "line-2".into(),
                account_id: "acct-revenue".into(),
                direction: "credit".into(),
                amount_minor: 121_000,
                currency: "IDR".into(),
            },
        ],
    }
}

fn seed_ledger_accounts(conn: &rusqlite::Connection) {
    materialize_ledger_account_sqlite(
        conn,
        "tenant-1",
        &ledger_account("acct-cash", "1010", "asset"),
    )
    .expect("seed cash account");
    materialize_ledger_account_sqlite(
        conn,
        "tenant-1",
        &ledger_account("acct-revenue", "4010", "revenue"),
    )
    .expect("seed revenue account");
}

#[test]
fn ledger_parse_items_dispatch_by_action_and_refuse_malformed_payloads() {
    let account = parse_ledger_account_item(
        "ledger.account.upsert",
        &json!({
            "id": "acct-cash", "code": "1010", "name": "Cash",
            "account_type": "asset", "currency": "IDR",
            "parent_id": null, "active": true
        })
        .to_string(),
    )
    .expect("account action")
    .expect("valid account payload");
    assert_eq!(account.id, "acct-cash");
    assert_eq!(account.parent_id, None);
    assert!(account.active);

    let mapping = parse_ledger_mapping_item(
        "ledger.mapping.upsert",
        &json!({
            "id": "map-1", "currency": "IDR", "purpose": "tender",
            "method": "qris", "account_id": "acct-cash", "active": true
        })
        .to_string(),
    )
    .expect("mapping action")
    .expect("valid mapping payload");
    assert_eq!(mapping.purpose, "tender");
    assert_eq!(mapping.account_id, "acct-cash");

    let period = parse_ledger_period_item(
        "ledger.period.upsert",
        &json!({
            "id": "period-1", "currency": "IDR",
            "starts_on": "2026-12-01", "ends_on": "2026-12-31",
            "closed_at": null, "closed_by": null
        })
        .to_string(),
    )
    .expect("period action")
    .expect("valid period payload");
    assert_eq!(period.starts_on, "2026-12-01");
    assert_eq!(period.closed_at, None);

    let journal = parse_ledger_journal_item(
        "ledger.journal.upsert",
        &serde_json::to_string(&ledger_journal()).expect("serialize journal fixture"),
    )
    .expect("journal action")
    .expect("valid journal payload");
    assert_eq!(journal, ledger_journal());

    // Other actions are not this contract's business.
    assert!(parse_ledger_account_item("complete_sale", "{}").is_none());
    assert!(parse_ledger_mapping_item("complete_sale", "{}").is_none());
    assert!(parse_ledger_period_item("complete_sale", "{}").is_none());
    assert!(parse_ledger_journal_item("complete_sale", "{}").is_none());

    // A malformed ledger payload is a per-item verdict naming the
    // contract, never a defaulted row: missing keys and non-JSON alike.
    for (parsed, contract) in [
        (
            parse_ledger_account_item("ledger.account.upsert", "{}").map(|r| r.map(|_| ())),
            "ledger account payload rejected",
        ),
        (
            parse_ledger_mapping_item("ledger.mapping.upsert", "{}").map(|r| r.map(|_| ())),
            "ledger mapping payload rejected",
        ),
        (
            parse_ledger_period_item("ledger.period.upsert", "{}").map(|r| r.map(|_| ())),
            "ledger period payload rejected",
        ),
        (
            parse_ledger_journal_item("ledger.journal.upsert", "not json").map(|r| r.map(|_| ())),
            "ledger journal payload rejected",
        ),
    ] {
        let err = parsed
            .expect("ledger action")
            .expect_err("malformed payload must be refused");
        assert!(err.contains(contract), "refusal names {contract}: {err}");
    }
}

#[test]
fn ledger_account_mapping_period_sqlite_upserts_are_tenant_guarded() {
    let conn = ledger_conn();
    seed_ledger_accounts(&conn);

    // Account: canonical currency stored, same-tenant upsert updates.
    let mut cash = ledger_account("acct-cash", "1010", "asset");
    cash.name = "Cash drawer".into();
    cash.active = false;
    materialize_ledger_account_sqlite(&conn, "tenant-1", &cash).expect("account upsert");
    let (tenant, name, currency, active): (String, String, String, i64) = conn
        .query_row(
            "SELECT tenant_id, name, currency, active FROM ledger_accounts WHERE id = ?1",
            rusqlite::params!["acct-cash"],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("cash account row");
    assert_eq!(
        (tenant.as_str(), name.as_str(), currency.as_str(), active),
        ("tenant-1", "Cash drawer", "IDR", 0)
    );

    // The same account id under another tenant must not steal the
    // row: it is refused outright (reject cross-tenant ledger config
    // IDs), never a silent no-op the sender reads as accepted.
    let mut stolen = ledger_account("acct-cash", "9999", "asset");
    stolen.name = "Stolen".into();
    let err = materialize_ledger_account_sqlite(&conn, "tenant-2", &stolen)
        .expect_err("cross-tenant account upsert must be refused");
    assert!(
        err.to_string()
            .contains("ledger account ID belongs to another tenant"),
        "{err}"
    );
    let (tenant, name): (String, String) = conn
        .query_row(
            "SELECT tenant_id, name FROM ledger_accounts WHERE id = ?1",
            rusqlite::params!["acct-cash"],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("cash account row after steal attempt");
    assert_eq!(
        (tenant.as_str(), name.as_str()),
        ("tenant-1", "Cash drawer")
    );

    for blank in ["id", "code", "name", "currency"] {
        let mut bad = ledger_account("acct-bad", "1999", "asset");
        match blank {
            "id" => bad.id = "  ".into(),
            "code" => bad.code = "  ".into(),
            "name" => bad.name = "  ".into(),
            _ => bad.currency = "  ".into(),
        }
        let err = materialize_ledger_account_sqlite(&conn, "tenant-1", &bad)
            .expect_err("blank account field must be refused");
        assert!(err.to_string().contains("invalid ledger account"), "{err}");
    }
    assert_eq!(ledger_count(&conn, "ledger_accounts"), 2);

    // Mapping writes require an ACTIVE account; reactivate cash
    // (deactivated above to pin the account upsert) before mapping to it.
    let mut cash_active = cash.clone();
    cash_active.active = true;
    materialize_ledger_account_sqlite(&conn, "tenant-1", &cash_active)
        .expect("reactivate cash account");

    // Mapping: keyed by (tenant, currency, purpose, method); a re-upsert
    // under the SAME id repoints the same slot instead of duplicating
    // it, while a different id claiming the slot is refused (preserve
    // ledger mapping identity).
    let mapping = LedgerMappingPayload {
        id: "map-1".into(),
        currency: "idr".into(),
        purpose: "tender".into(),
        method: "qris".into(),
        account_id: "acct-cash".into(),
        active: true,
    };
    materialize_ledger_mapping_sqlite(&conn, "tenant-1", &mapping).expect("mapping insert");
    let mut rival = mapping.clone();
    rival.id = "map-2".into();
    rival.account_id = "acct-revenue".into();
    let err = materialize_ledger_mapping_sqlite(&conn, "tenant-1", &rival)
        .expect_err("a different mapping id must not claim the slot");
    assert!(
        err.to_string()
            .contains("ledger mapping key already belongs to another ID"),
        "{err}"
    );
    let mut repointed = mapping.clone();
    repointed.account_id = "acct-revenue".into();
    repointed.active = false;
    materialize_ledger_mapping_sqlite(&conn, "tenant-1", &repointed).expect("mapping upsert");
    assert_eq!(ledger_count(&conn, "ledger_account_mappings"), 1);
    let (id, currency, account_id, active): (String, String, String, i64) = conn
        .query_row(
            "SELECT id, currency, account_id, active FROM ledger_account_mappings",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("mapping row");
    assert_eq!(
        (id.as_str(), currency.as_str(), account_id.as_str(), active),
        ("map-1", "IDR", "acct-revenue", 0)
    );

    for blank in ["id", "currency", "purpose", "account_id"] {
        let mut bad = mapping.clone();
        match blank {
            "id" => bad.id = "  ".into(),
            "currency" => bad.currency = "  ".into(),
            "purpose" => bad.purpose = "  ".into(),
            _ => bad.account_id = "  ".into(),
        }
        let err = materialize_ledger_mapping_sqlite(&conn, "tenant-1", &bad)
            .expect_err("blank mapping field must be refused");
        assert!(err.to_string().contains("invalid ledger mapping"), "{err}");
    }
    assert_eq!(ledger_count(&conn, "ledger_account_mappings"), 1);

    // Period: a re-upsert moves only ends_on/closed_at/closed_by; the
    // window start and currency of the stored row stand.
    let period = LedgerPeriodPayload {
        id: "period-1".into(),
        currency: "idr".into(),
        starts_on: "2026-12-01".into(),
        ends_on: "2026-12-31".into(),
        closed_at: None,
        closed_by: None,
    };
    materialize_ledger_period_sqlite(&conn, "tenant-1", &period).expect("period insert");
    let mut closed = period.clone();
    closed.currency = "USD".into();
    closed.starts_on = "2026-11-01".into();
    closed.ends_on = "2026-12-30".into();
    closed.closed_at = Some("2027-01-05T00:00:00.000Z".into());
    closed.closed_by = Some("user-1".into());
    materialize_ledger_period_sqlite(&conn, "tenant-1", &closed).expect("period close upsert");
    let (currency, starts_on, ends_on, closed_by): (String, String, String, Option<String>) = conn
        .query_row(
            "SELECT currency, starts_on, ends_on, closed_by FROM ledger_periods WHERE id = ?1",
            rusqlite::params!["period-1"],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("period row");
    assert_eq!(currency, "IDR");
    assert_eq!(starts_on, "2026-12-01");
    assert_eq!(ends_on, "2026-12-30");
    assert_eq!(closed_by.as_deref(), Some("user-1"));

    // Another tenant cannot close (or reopen) this tenant's period:
    // refused outright, like the account arm above.
    let mut foreign = closed.clone();
    foreign.closed_by = Some("intruder".into());
    let err = materialize_ledger_period_sqlite(&conn, "tenant-2", &foreign)
        .expect_err("cross-tenant period upsert must be refused");
    assert!(
        err.to_string()
            .contains("ledger period ID belongs to another tenant"),
        "{err}"
    );
    let closed_by: Option<String> = conn
        .query_row(
            "SELECT closed_by FROM ledger_periods WHERE id = ?1",
            rusqlite::params!["period-1"],
            |r| r.get(0),
        )
        .expect("period row after foreign upsert");
    assert_eq!(closed_by.as_deref(), Some("user-1"));

    for (mut bad, why) in [
        (period.clone(), "blank id"),
        (period.clone(), "blank currency"),
        (period.clone(), "inverted window"),
    ] {
        match why {
            "blank id" => bad.id = "  ".into(),
            "blank currency" => bad.currency = "  ".into(),
            _ => {
                bad.starts_on = "2027-01-01".into();
                bad.ends_on = "2026-12-31".into();
            }
        }
        let err = materialize_ledger_period_sqlite(&conn, "tenant-1", &bad)
            .expect_err("invalid period must be refused");
        assert!(
            err.to_string().contains("invalid ledger period"),
            "{why}: {err}"
        );
    }
    assert_eq!(ledger_count(&conn, "ledger_periods"), 1);
}

#[test]
fn ledger_journal_sqlite_materializes_balanced_and_replay_is_a_noop() {
    let conn = ledger_conn();
    seed_ledger_accounts(&conn);
    materialize_ledger_account_sqlite(
        &conn,
        "tenant-1",
        &ledger_account("acct-receivable", "1210", "asset"),
    )
    .expect("seed receivable account");

    let journal = ledger_journal();
    materialize_ledger_journal_sqlite(&conn, "tenant-1", &journal).expect("journal insert");
    let (tenant, currency): (String, String) = conn
        .query_row(
            "SELECT tenant_id, currency FROM ledger_journals WHERE id = ?1",
            rusqlite::params!["journal-1"],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("journal row");
    assert_eq!((tenant.as_str(), currency.as_str()), ("tenant-1", "IDR"));
    assert_eq!(ledger_count(&conn, "ledger_lines"), 2);
    for direction in ["debit", "credit"] {
        let total: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(amount_minor), 0) FROM ledger_lines \
                 WHERE journal_id = ?1 AND direction = ?2 AND currency = 'IDR'",
                rusqlite::params!["journal-1", direction],
                |r| r.get(0),
            )
            .expect("line total");
        assert_eq!(total, 121_000, "{direction} total");
    }

    // Identical replay: silent no-op, lines are not duplicated.
    materialize_ledger_journal_sqlite(&conn, "tenant-1", &journal).expect("journal replay");
    assert_eq!(ledger_count(&conn, "ledger_journals"), 1);
    assert_eq!(ledger_count(&conn, "ledger_lines"), 2);

    // Identical replay with the lines in the opposite order: still a
    // no-op. Lines are a set keyed by id, not a sequence.
    let mut reversed = journal.clone();
    reversed.lines.reverse();
    materialize_ledger_journal_sqlite(&conn, "tenant-1", &reversed)
        .expect("replay with reversed lines");
    assert_eq!(ledger_count(&conn, "ledger_lines"), 2);

    // Same header, different line ids: refused. The lines ARE part
    // of the replay identity (reject altered ledger replay lines);
    // accepting fresh ids would let a retry rewrite the journal.
    let mut relined = journal.clone();
    relined.lines[0].id = "line-1-retry".into();
    relined.lines[1].id = "line-2-retry".into();
    let err = materialize_ledger_journal_sqlite(&conn, "tenant-1", &relined)
        .expect_err("replay with fresh line ids must be refused");
    assert!(
        err.to_string().contains("ledger journal payload mismatch"),
        "{err}"
    );
    assert_eq!(ledger_count(&conn, "ledger_lines"), 2);

    // Same id, differing header: refused, stored journal untouched.
    for (mutate, why) in [
        (
            (|j: &mut LedgerJournalPayload| j.description = "Edited".into())
                as fn(&mut LedgerJournalPayload),
            "description",
        ),
        (
            |j: &mut LedgerJournalPayload| j.source_id = "sale-2".into(),
            "source_id",
        ),
        (
            |j: &mut LedgerJournalPayload| {
                j.currency = "USD".into();
                for line in &mut j.lines {
                    line.currency = "USD".into();
                }
            },
            "currency",
        ),
    ] {
        let mut mismatched = journal.clone();
        mutate(&mut mismatched);
        let err = materialize_ledger_journal_sqlite(&conn, "tenant-1", &mismatched)
            .expect_err("differing header under a known id must be refused");
        assert!(
            err.to_string().contains("ledger journal payload mismatch"),
            "{why}: {err}"
        );
    }
    let description: String = conn
        .query_row(
            "SELECT description FROM ledger_journals WHERE id = ?1",
            rusqlite::params!["journal-1"],
            |r| r.get(0),
        )
        .expect("journal row after mismatch refusals");
    assert_eq!(description, "Sale sale-1");

    // A multi-line journal balances across more than one debit.
    let mut split = ledger_journal();
    split.id = "journal-2".into();
    split.source_id = "sale-2".into();
    split.lines = vec![
        LedgerJournalLinePayload {
            id: "line-3".into(),
            account_id: "acct-cash".into(),
            direction: "debit".into(),
            amount_minor: 100_000,
            currency: "IDR".into(),
        },
        LedgerJournalLinePayload {
            id: "line-4".into(),
            account_id: "acct-receivable".into(),
            direction: "debit".into(),
            amount_minor: 21_000,
            currency: "IDR".into(),
        },
        LedgerJournalLinePayload {
            id: "line-5".into(),
            account_id: "acct-revenue".into(),
            direction: "credit".into(),
            amount_minor: 121_000,
            currency: "IDR".into(),
        },
    ];
    materialize_ledger_journal_sqlite(&conn, "tenant-1", &split).expect("split journal insert");
    assert_eq!(ledger_count(&conn, "ledger_journals"), 2);
    assert_eq!(ledger_count(&conn, "ledger_lines"), 5);
}

type JournalMutationCase = (fn(&mut LedgerJournalPayload), &'static str, &'static str);

#[test]
fn ledger_journal_sqlite_refuses_invalid_journals_without_writing() {
    let conn = ledger_conn();
    seed_ledger_accounts(&conn);

    let cases: Vec<JournalMutationCase> = vec![
        (
            |j| j.id = "  ".into(),
            "blank id",
            "invalid ledger journal identity",
        ),
        (
            |j| j.source_type = "  ".into(),
            "blank source_type",
            "invalid ledger journal identity",
        ),
        (
            |j| j.source_id = "  ".into(),
            "blank source_id",
            "invalid ledger journal identity",
        ),
        (
            |j| j.lines.truncate(1),
            "single line",
            "invalid ledger journal identity",
        ),
        (
            |j| j.currency = "  ".into(),
            "blank currency",
            "ledger journal currency is required",
        ),
        (
            |j| j.lines[0].id = "  ".into(),
            "blank line id",
            "invalid ledger line",
        ),
        (
            |j| j.lines[0].account_id = "  ".into(),
            "blank line account",
            "invalid ledger line",
        ),
        (
            |j| j.lines[0].amount_minor = 0,
            "zero amount",
            "invalid ledger line",
        ),
        (
            |j| j.lines[0].amount_minor = -121_000,
            "negative amount",
            "invalid ledger line",
        ),
        (
            |j| j.lines[0].direction = "Debit".into(),
            "capitalized direction",
            "invalid ledger line",
        ),
        (
            |j| j.lines[0].currency = "USD".into(),
            "line currency differs from header",
            "invalid ledger line",
        ),
        (
            |j| j.lines[1].amount_minor = 120_999,
            "unbalanced",
            "unbalanced ledger journal: 121000 != 120999",
        ),
        (
            |j| {
                j.lines[0].amount_minor = i64::MAX;
                j.lines[1].amount_minor = i64::MAX;
                j.lines.push(LedgerJournalLinePayload {
                    id: "line-3".into(),
                    account_id: "acct-cash".into(),
                    direction: "debit".into(),
                    amount_minor: 1,
                    currency: "IDR".into(),
                });
            },
            "debit total overflow",
            "ledger total overflow",
        ),
    ];
    for (mutate, why, expected) in cases {
        let mut journal = ledger_journal();
        mutate(&mut journal);
        let err = materialize_ledger_journal_sqlite(&conn, "tenant-1", &journal)
            .expect_err("invalid journal must be refused");
        assert!(
            err.to_string().contains(expected),
            "{why}: expected {expected:?} in {err}"
        );
    }
    assert_eq!(ledger_count(&conn, "ledger_journals"), 0);
    assert_eq!(ledger_count(&conn, "ledger_lines"), 0);
}

#[test]
fn ledger_journal_sqlite_refuses_unusable_line_accounts_without_writing() {
    let conn = ledger_conn();
    seed_ledger_accounts(&conn);

    // Inactive, other-tenant, and other-currency accounts all exist —
    // none of them may receive this tenant's IDR journal lines.
    let mut inactive = ledger_account("acct-inactive", "4020", "revenue");
    inactive.active = false;
    materialize_ledger_account_sqlite(&conn, "tenant-1", &inactive).expect("inactive account");
    materialize_ledger_account_sqlite(
        &conn,
        "tenant-2",
        &ledger_account("acct-foreign", "4030", "revenue"),
    )
    .expect("other-tenant account");
    let mut usd = ledger_account("acct-usd", "4040", "revenue");
    usd.currency = "usd".into();
    materialize_ledger_account_sqlite(&conn, "tenant-1", &usd).expect("USD account");

    for (index, account_id) in ["acct-ghost", "acct-inactive", "acct-foreign", "acct-usd"]
        .into_iter()
        .enumerate()
    {
        let mut journal = ledger_journal();
        journal.id = format!("journal-refused-{index}");
        journal.source_id = format!("sale-refused-{index}");
        journal.lines[1].account_id = account_id.into();
        let err = materialize_ledger_journal_sqlite(&conn, "tenant-1", &journal)
            .expect_err("unusable line account must be refused");
        assert!(
            err.to_string()
                .contains("ledger account missing or mismatched"),
            "{account_id}: {err}"
        );
    }
    assert_eq!(ledger_count(&conn, "ledger_journals"), 0);
    assert_eq!(ledger_count(&conn, "ledger_lines"), 0);
}
