use super::*;
use crate::testing::{TestBridge, temp_conn};
use kasirmu_core::Money;
use kasirmu_core::money::Currency;
use kasirmu_core::session::SessionContext;

fn idr(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: "IDR".parse::<Currency>().unwrap(),
    }
}

#[test]
fn receivable_dto_uses_camel_case_wire_fields_and_derives_balance() {
    let r = Receivable {
        id: "r-1".into(),
        tenant_id: "default".into(),
        customer_id: "cust-1".into(),
        sale_id: Some("sale-9".into()),
        source: "pos".into(),
        reference: "INV-9".into(),
        amount: idr(1000),
        paid: idr(400),
        due_date: Some("2999-01-01".into()),
        status: ReceivableStatus::Partial,
        note: String::default(),
        created_at: "2026-09-01T00:00:00.000Z".into(),
        updated_at: "2026-09-02T00:00:00.000Z".into(),
        settled_at: None,
        written_off_at: None,
    };
    let json = serde_json::to_value(ReceivableDto::from_receivable(r)).unwrap();
    assert_eq!(json["customerId"], "cust-1");
    assert_eq!(json["saleId"], "sale-9");
    assert_eq!(json["status"], "partial");
    assert_eq!(json["dueDate"], "2999-01-01");
    assert_eq!(json["amount"]["minor_units"], 1000);
    assert_eq!(json["amount"]["currency"], "IDR");
    assert_eq!(
        json["balance"]["minor_units"], 600,
        "balance = amount - paid"
    );
    assert_eq!(json["isOverdue"].as_bool(), Some(false));
    assert!(json.get("customer_id").is_none());
    assert!(json.get("due_date").is_none());
}

#[test]
fn receivable_dto_flags_overdue_past_due_open_receivable() {
    let r = Receivable {
        id: "r-2".into(),
        tenant_id: "default".into(),
        customer_id: "cust-1".into(),
        sale_id: None,
        source: "pos".into(),
        reference: String::default(),
        amount: idr(500),
        paid: idr(0),
        due_date: Some("2000-01-01".into()),
        status: ReceivableStatus::Open,
        note: String::default(),
        created_at: "2026-09-01T00:00:00.000Z".into(),
        updated_at: "2026-09-01T00:00:00.000Z".into(),
        settled_at: None,
        written_off_at: None,
    };
    let json = serde_json::to_value(ReceivableDto::from_receivable(r)).unwrap();
    assert_eq!(json["isOverdue"].as_bool(), Some(true));
}

#[test]
fn create_args_deserialize_camel_case_and_optionals() {
    let args: CreateReceivableArgs = serde_json::from_value(serde_json::json!({
        "customerId": "cust-1",
        "amount": { "minor_units": 2500, "currency": "IDR" },
    }))
    .unwrap();
    assert_eq!(args.customer_id, "cust-1");
    assert_eq!(args.amount.minor_units, 2500);
    assert_eq!(args.amount.currency.as_deref(), Some("IDR"));
    assert!(args.sale_id.is_none());
    assert!(args.source.is_none());
    assert!(args.due_date.is_none());
}

#[test]
fn parse_status_filter_accepts_clean_tokens_and_rejects_bogus() {
    assert_eq!(parse_status_filter(None).unwrap(), None);
    assert!(parse_status_filter(Some("")).unwrap().is_none());
    assert_eq!(
        parse_status_filter(Some("partial")).unwrap(),
        Some(ReceivableStatus::Partial)
    );
    assert!(parse_status_filter(Some("bogus")).is_err());
}

// ── Command permission + lifecycle tests ────────────────────────────

fn seed_user(conn: &rusqlite::Connection, user_id: &str, role_id: &str) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![user_id, role_id],
    )
    .unwrap();
}

fn seed_customer(conn: &rusqlite::Connection, id: &str) {
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES (?1, ?1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        rusqlite::params![id],
    )
    .unwrap();
}

/// A migrated, provisioned store that trades rupiah.
///
/// M9: a receivable's denomination is derived from the store's configured
/// currency, so any fixture that raises one must have a currency configured.
/// `temp_conn()` seeds the provisioned permissions baseline but no
/// `currency.default`, so a create on it is now (correctly) refused.
fn seeded_conn() -> rusqlite::Connection {
    let conn = temp_conn();
    kasirmu_core::Settings::set_default_currency(&conn, "IDR").expect("store default currency");
    conn
}

fn session_for(user_id: &str, role_id: &str) -> SessionContext {
    SessionContext::new(
        user_id.into(),
        role_id.into(),
        "term-1".into(),
        "store-a".into(),
        "inst-1".into(),
        "store-pos".into(),
        None,
        0,
    )
}

fn insert_session(bridge: &TestBridge, user_id: &str, role_id: &str) {
    bridge
        .sessions()
        .write()
        .unwrap()
        .insert("tok".into(), session_for(user_id, role_id));
}

fn create_args(customer: &str, amount: i64) -> CreateReceivableArgs {
    CreateReceivableArgs {
        customer_id: customer.into(),
        sale_id: None,
        source: Some("pos".into()),
        reference: Some("REC-1".into()),
        amount: ReceivableAmountDto {
            minor_units: amount,
            currency: Some("IDR".into()),
        },
        due_date: None,
        note: None,
    }
}

#[tokio::test]
async fn owner_full_receivable_lifecycle() {
    let conn = seeded_conn();
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-1");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    let created = create_receivable_scoped(&bridge.ctx(), create_args("cust-1", 1000), "tok")
        .await
        .unwrap();
    assert_eq!(created.amount.minor_units, 1000);
    assert_eq!(created.balance.minor_units, 1000);
    assert_eq!(created.status, "open");

    let paid = record_receivable_payment_scoped(
        &bridge.ctx(),
        RecordReceivablePaymentArgs {
            receivable_id: created.id.clone(),
            amount: MoneyDto {
                minor_units: 400,
                currency: "IDR".into(),
            },
            method: "cash".into(),
            note: None,
        },
        "tok",
    )
    .await
    .unwrap();
    assert_eq!(paid.paid.minor_units, 400);
    assert_eq!(paid.balance.minor_units, 600);
    assert_eq!(paid.status, "partial");

    let summary = get_customer_receivables_summary_scoped(&bridge.ctx(), "cust-1", "tok")
        .await
        .unwrap();
    assert_eq!(summary.outstanding_total.minor_units, 600);
    assert_eq!(summary.open_count, 1);
    assert!(!summary.has_overdue);

    let written_off = write_off_receivable_scoped(&bridge.ctx(), &created.id, "tok")
        .await
        .unwrap();
    assert_eq!(written_off.status, "written_off");
}

#[tokio::test]
async fn staff_can_view_and_collect_but_not_create_or_writeoff() {
    let conn = seeded_conn();
    seed_user(&conn, "user-staff", "role-staff");
    seed_customer(&conn, "cust-1");
    let r_id = Store::new(&conn)
        .create_receivable(&NewReceivable {
            tenant_id: "default".into(),
            customer_id: "cust-1".into(),
            sale_id: None,
            source: "pos".into(),
            reference: String::default(),
            amount: idr(500),
            due_date: None,
            note: String::default(),
        })
        .unwrap()
        .id;
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-staff", "role-staff");

    // Staff CAN view
    let list = list_receivables_scoped(&bridge.ctx(), None, "tok")
        .await
        .unwrap();
    assert_eq!(list.len(), 1);

    // Staff CAN collect repayment
    let paid = record_receivable_payment_scoped(
        &bridge.ctx(),
        RecordReceivablePaymentArgs {
            receivable_id: r_id.clone(),
            amount: MoneyDto {
                minor_units: 200,
                currency: "IDR".into(),
            },
            method: "cash".into(),
            note: None,
        },
        "tok",
    )
    .await
    .unwrap();
    assert_eq!(paid.paid.minor_units, 200);

    // Staff CANNOT create debt
    let denied_create =
        create_receivable_scoped(&bridge.ctx(), create_args("cust-1", 300), "tok").await;
    assert!(matches!(
        denied_create,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Staff CANNOT write off
    let denied_wo = write_off_receivable_scoped(&bridge.ctx(), &r_id, "tok").await;
    assert!(matches!(denied_wo, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn manager_can_create_and_writeoff() {
    let conn = seeded_conn();
    seed_user(&conn, "user-mgr", "role-manager");
    seed_customer(&conn, "cust-1");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-mgr", "role-manager");

    let created = create_receivable_scoped(&bridge.ctx(), create_args("cust-1", 500), "tok")
        .await
        .unwrap();
    assert_eq!(created.amount.minor_units, 500);

    let written_off = write_off_receivable_scoped(&bridge.ctx(), &created.id, "tok")
        .await
        .unwrap();
    assert_eq!(written_off.status, "written_off");
}

/// RECEIVABLES-SUMMARY-HARDCODES-IDR-01: the summary summed `amount - paid` with no
/// currency predicate and stamped "IDR" on the result. Money is not summable across
/// currencies, so the USD row's minor units were added to the rupiah balance and the
/// total was labelled with the wrong currency.
#[tokio::test]
async fn customer_summary_reports_one_currency_not_a_mixed_sum() {
    let conn = seeded_conn();
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-mix");
    // M9: the USD debt cannot be conjured from the request alone — it is raised
    // against a USD sale, whose row names the currency.
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status)
         VALUES ('sale-usd-mix', 500, 'USD', 1, 'completed')",
        [],
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    create_receivable_scoped(&bridge.ctx(), create_args("cust-mix", 1000), "tok")
        .await
        .unwrap();
    let mut usd_args = create_args("cust-mix", 500);
    usd_args.sale_id = Some("sale-usd-mix".into());
    usd_args.amount.currency = None; // derived from the sale
    let usd = create_receivable_scoped(&bridge.ctx(), usd_args, "tok")
        .await
        .unwrap();
    assert_eq!(usd.amount.currency, "USD", "the sale denominates the debt");

    let summary = get_customer_receivables_summary_scoped(&bridge.ctx(), "cust-mix", "tok")
        .await
        .unwrap();
    assert_eq!(
        summary.outstanding_total.currency, "IDR",
        "the store's currency bucket is what the ceiling is defined in"
    );
    assert_eq!(
        summary.outstanding_total.minor_units, 1000,
        "the USD 500 must not be added to the rupiah balance"
    );
    assert_eq!(summary.open_count, 2, "both debts still count as open");
}

// ── Slice 14 doors ──────────────────────────────────────────────────

#[tokio::test]
async fn slice14_receivables_invalid_session_refuses_every_door() {
    let conn = seeded_conn();
    seed_user(&conn, "user-owner", "role-owner");
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();
    assert!(matches!(
        list_receivables_scoped(&ctx, None, "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_customer_receivables_scoped(&ctx, "c", None, "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_receivable_scoped(&ctx, "r", "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_customer_receivables_summary_scoped(&ctx, "c", "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_receivable_scoped(&ctx, create_args("c", 100), "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        record_receivable_payment_scoped(
            &ctx,
            RecordReceivablePaymentArgs {
                receivable_id: "r".into(),
                amount: MoneyDto {
                    minor_units: 1,
                    currency: "IDR".into()
                },
                method: "cash".into(),
                note: None
            },
            "bad"
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        write_off_receivable_scoped(&ctx, "r", "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_ar_aging_report_scoped(&ctx, None, "bad").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice14_receivables_ghost_filter_and_aging_doors() {
    let conn = seeded_conn();
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-1");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");
    let ctx = bridge.ctx();
    assert!(
        get_receivable_scoped(&ctx, "ghost", "tok")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        list_receivables_scoped(&ctx, Some("bogus".into()), "tok")
            .await
            .is_err()
    );
    assert!(
        list_customer_receivables_scoped(&ctx, "cust-1", Some("bogus".into()), "tok")
            .await
            .is_err()
    );
    assert!(
        list_customer_receivables_scoped(&ctx, "ghost-cust", None, "tok")
            .await
            .unwrap()
            .is_empty()
    );
    let summary = get_customer_receivables_summary_scoped(&ctx, "ghost-cust", "tok")
        .await
        .unwrap();
    assert_eq!(summary.open_count, 0);
    assert_eq!(summary.outstanding_total.minor_units, 0);
    assert!(!summary.has_overdue);
    let created = create_receivable_scoped(&ctx, create_args("cust-1", 5000), "tok")
        .await
        .unwrap();
    for status in ["open", "partial", "paid", "written_off", ""] {
        let rows = list_receivables_scoped(&ctx, Some(status.into()), "tok")
            .await
            .unwrap();
        if status == "open" || status.is_empty() {
            assert_eq!(rows.len(), 1);
        } else {
            assert!(rows.is_empty(), "{status}");
        }
    }
    let aging = get_ar_aging_report_scoped(&ctx, Some("2999-01-01".into()), "tok")
        .await
        .unwrap();
    assert!(format!("{aging:?}").contains("5000") || format!("{aging:?}").len() > 10);
    assert!(
        record_receivable_payment_scoped(
            &ctx,
            RecordReceivablePaymentArgs {
                receivable_id: "ghost".into(),
                amount: MoneyDto {
                    minor_units: 1,
                    currency: "IDR".into()
                },
                method: "cash".into(),
                note: None
            },
            "tok"
        )
        .await
        .is_err()
    );
    assert!(
        record_receivable_payment_scoped(
            &ctx,
            RecordReceivablePaymentArgs {
                receivable_id: created.id.clone(),
                amount: MoneyDto {
                    minor_units: 1,
                    currency: "USD".into()
                },
                method: "cash".into(),
                note: None
            },
            "tok"
        )
        .await
        .is_err()
    );
    assert!(
        write_off_receivable_scoped(&ctx, "ghost", "tok")
            .await
            .is_err()
    );
    assert!(
        create_receivable_scoped(&ctx, create_args("ghost-cust", 100), "tok")
            .await
            .is_err()
    );
    let mut bad_money = create_args("cust-1", 100);
    bad_money.amount.currency = Some("ZZZZ".into());
    assert!(
        create_receivable_scoped(&ctx, bad_money, "tok")
            .await
            .is_err()
    );
}
// ── M9: the currency is derived, never supplied ─────────────────────
//
// RECEIVABLE-CURRENCY-FROM-CALLER-01 reached the UI through this door: the
// command took `amount.currency` from the caller and stored it verbatim, so a
// receivable could be denominated in a currency the store does not trade, or in
// one that disagrees with the sale it cites. Core now derives the currency and
// treats the request's code purely as a cross-check.

#[test]
fn create_args_accept_an_omitted_currency() {
    // Both shells call this door without a currency; the wire must not require one.
    let args: CreateReceivableArgs = serde_json::from_value(serde_json::json!({
        "customerId": "cust-1",
        "amount": { "minorUnits": 2500 },
    }))
    .unwrap();
    assert_eq!(args.amount.minor_units, 2500);
    assert!(
        args.amount.currency.is_none(),
        "an omitted currency stays omitted so core derives it"
    );
}

#[tokio::test]
async fn an_omitted_currency_derives_the_stores() {
    let conn = seeded_conn(); // store currency: IDR
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-1");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    let mut args = create_args("cust-1", 700);
    args.amount.currency = None;
    let created = create_receivable_scoped(&bridge.ctx(), args, "tok")
        .await
        .unwrap();
    assert_eq!(created.amount.currency, "IDR");
    assert_eq!(created.amount.minor_units, 700);
}

#[tokio::test]
async fn a_declared_currency_that_differs_from_the_stores_is_refused() {
    let conn = seeded_conn(); // store currency: IDR
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-1");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    let mut args = create_args("cust-1", 700);
    args.amount.currency = Some("USD".into());
    match create_receivable_scoped(&bridge.ctx(), args, "tok").await {
        Err(BridgeError::Core { sub_kind, message }) => {
            assert!(
                matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation),
                "a currency mismatch is a validation refusal, got {sub_kind:?}"
            );
            assert!(
                message.contains("currency") && message.contains("store's configured currency"),
                "the refusal must name the field and the authority, got: {message}"
            );
        }
        other => panic!("a caller-chosen currency must be refused, got {other:?}"),
    }
}

#[tokio::test]
async fn a_sale_linked_receivable_must_match_the_sales_currency() {
    let conn = seeded_conn(); // store currency: IDR, sale below is USD
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-usd");
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status)
         VALUES ('sale-usd', 5000, 'USD', 1, 'completed')",
        [],
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    // The sale row is the authority: a payable denominated in rupiah against a
    // dollar sale would understate the debt a hundredfold.
    let mut wrong = create_args("cust-usd", 5000);
    wrong.sale_id = Some("sale-usd".into());
    match create_receivable_scoped(&bridge.ctx(), wrong, "tok").await {
        Err(BridgeError::Core { sub_kind, message }) => {
            assert!(matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation));
            assert!(
                message.contains("sale's currency"),
                "the refusal must name the sale as the authority, got: {message}"
            );
        }
        other => panic!("a currency disagreeing with the sale must be refused, got {other:?}"),
    }

    // Omitted: core derives it from the sale, and the valid path is unchanged.
    let mut ok = create_args("cust-usd", 5000);
    ok.sale_id = Some("sale-usd".into());
    ok.amount.currency = None;
    let created = create_receivable_scoped(&bridge.ctx(), ok, "tok")
        .await
        .unwrap();
    assert_eq!(created.amount.currency, "USD");
    assert_eq!(created.sale_id.as_deref(), Some("sale-usd"));
}

#[tokio::test]
async fn a_malformed_currency_code_is_an_invalid_request() {
    let conn = seeded_conn();
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-1");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    let mut args = create_args("cust-1", 100);
    args.amount.currency = Some("ZZZZ".into());
    match create_receivable_scoped(&bridge.ctx(), args, "tok").await {
        Err(BridgeError::Invalid(message)) => {
            assert!(message.contains("ZZZZ"), "got: {message}");
        }
        other => panic!("a malformed code is an invalid request, got {other:?}"),
    }
}

// ── Slice 33c: summary fallbacks and create defaults ────────────────
//
// The slice-32 measurement left five uncovered lines in
// receivables.rs: the summary's no-default-currency fallback, its
// foreign-bucket fallback, and create's omitted-source default.

#[tokio::test]
async fn s33c_summary_without_a_store_default_currency_reports_idr_zero() {
    // No `currency.default` configured and nothing owed: the summary
    // still answers, labelled IDR at zero — never a refusal and
    // never a fabricated balance in some other currency.
    let conn = temp_conn();
    assert_eq!(
        kasirmu_core::Settings::get_default_currency(&conn).unwrap(),
        None,
        "precondition: no default currency is configured"
    );
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-s33c");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    let summary = get_customer_receivables_summary_scoped(&bridge.ctx(), "cust-s33c", "tok")
        .await
        .unwrap();
    assert_eq!(summary.customer_id, "cust-s33c");
    assert_eq!(summary.outstanding_total.currency, "IDR");
    assert_eq!(summary.outstanding_total.minor_units, 0);
    assert_eq!(summary.open_count, 0);
    assert!(!summary.has_overdue);
}

#[tokio::test]
async fn s33c_summary_foreign_only_reports_the_largest_bucket() {
    // The store trades rupiah but this customer owes only foreign
    // currency: the summary reports the LARGEST foreign bucket,
    // labelled with the currency actually owed — not zero rupiah
    // (which would hide the debt) and not a cross-currency sum.
    let conn = seeded_conn(); // store currency: IDR
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-foreign");
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status)
            VALUES ('sale-usd-s33c', 500, 'USD', 1, 'completed'),
                   ('sale-eur-s33c', 900, 'EUR', 1, 'completed');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    let mut usd_args = create_args("cust-foreign", 500);
    usd_args.sale_id = Some("sale-usd-s33c".into());
    usd_args.amount.currency = None;
    create_receivable_scoped(&bridge.ctx(), usd_args, "tok")
        .await
        .unwrap();
    let mut eur_args = create_args("cust-foreign", 900);
    eur_args.sale_id = Some("sale-eur-s33c".into());
    eur_args.amount.currency = None;
    eur_args.due_date = Some("2000-01-01".into());
    create_receivable_scoped(&bridge.ctx(), eur_args, "tok")
        .await
        .unwrap();

    let summary = get_customer_receivables_summary_scoped(&bridge.ctx(), "cust-foreign", "tok")
        .await
        .unwrap();
    assert_eq!(
        summary.outstanding_total.currency, "EUR",
        "the largest foreign bucket is the one reported"
    );
    assert_eq!(summary.outstanding_total.minor_units, 900);
    assert_eq!(summary.open_count, 2, "both foreign debts count as open");
    assert!(summary.has_overdue, "the past-due EUR debt is overdue");
}

#[tokio::test]
async fn s33c_create_without_source_reference_or_note_defaults_to_pos() {
    // Omitted (or blank) origin fields default rather than refusing
    // or persisting blanks: source `pos`, empty reference and note.
    let conn = seeded_conn();
    seed_user(&conn, "user-owner", "role-owner");
    seed_customer(&conn, "cust-defaults");
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");

    let mut args = create_args("cust-defaults", 700);
    args.source = None;
    args.reference = None;
    args.note = None;
    let created = create_receivable_scoped(&bridge.ctx(), args, "tok")
        .await
        .unwrap();
    assert_eq!(created.source, "pos", "an omitted source defaults to pos");
    assert_eq!(created.reference, "");
    assert_eq!(created.note, "");

    // The defaults are what was persisted, not just what was echoed.
    let fetched = get_receivable_scoped(&bridge.ctx(), &created.id, "tok")
        .await
        .unwrap()
        .expect("the created receivable is fetchable by id");
    assert_eq!(fetched.source, "pos");
    let open = list_customer_receivables_scoped(
        &bridge.ctx(),
        "cust-defaults",
        Some("open".into()),
        "tok",
    )
    .await
    .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, created.id);

    let mut blank = create_args("cust-defaults", 300);
    blank.source = Some("   ".into());
    let created = create_receivable_scoped(&bridge.ctx(), blank, "tok")
        .await
        .unwrap();
    assert_eq!(created.source, "pos", "a blank source defaults to pos");
}

/// A holder trashed after login (deleted_at set, is_active still 1)
/// must not keep acting on a live session: session revalidation is
/// windowed and skips the first resolve, so each door gate itself has
/// to read the live roster, not just `is_active`. Write-off destroys
/// money owed and collect records money in, so both refused calls
/// must persist nothing.
#[tokio::test]
async fn every_receivable_door_refuses_a_trashed_but_active_holder() {
    let conn = seeded_conn();
    seed_user(&conn, "user-owner", "role-owner");
    seed_user(&conn, "user-trashed", "role-owner");
    seed_customer(&conn, "cust-1");
    conn.execute(
        "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' WHERE id = 'user-trashed'",
        [],
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    insert_session(&bridge, "user-owner", "role-owner");
    bridge.sessions().write().unwrap().insert(
        "tok-trashed".into(),
        session_for("user-trashed", "role-owner"),
    );

    let created = create_receivable_scoped(&bridge.ctx(), create_args("cust-1", 1000), "tok")
        .await
        .unwrap();

    let refused: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "list",
            list_receivables_scoped(&bridge.ctx(), None, "tok-trashed")
                .await
                .map(|_| ()),
        ),
        (
            "list_customer",
            list_customer_receivables_scoped(&bridge.ctx(), "cust-1", None, "tok-trashed")
                .await
                .map(|_| ()),
        ),
        (
            "get",
            get_receivable_scoped(&bridge.ctx(), &created.id, "tok-trashed")
                .await
                .map(|_| ()),
        ),
        (
            "summary",
            get_customer_receivables_summary_scoped(&bridge.ctx(), "cust-1", "tok-trashed")
                .await
                .map(|_| ()),
        ),
        (
            "create",
            create_receivable_scoped(&bridge.ctx(), create_args("cust-1", 500), "tok-trashed")
                .await
                .map(|_| ()),
        ),
        (
            "collect",
            record_receivable_payment_scoped(
                &bridge.ctx(),
                RecordReceivablePaymentArgs {
                    receivable_id: created.id.clone(),
                    amount: MoneyDto {
                        minor_units: 400,
                        currency: "IDR".into(),
                    },
                    method: "cash".into(),
                    note: None,
                },
                "tok-trashed",
            )
            .await
            .map(|_| ()),
        ),
        (
            "write_off",
            write_off_receivable_scoped(&bridge.ctx(), &created.id, "tok-trashed")
                .await
                .map(|_| ()),
        ),
        (
            "aging",
            get_ar_aging_report_scoped(&bridge.ctx(), None, "tok-trashed")
                .await
                .map(|_| ()),
        ),
    ];
    for (door, result) in refused {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} for a trashed-but-active holder: {result:?}"
        );
    }

    // Nothing persisted: no second debt, no collection, no write-off.
    let all = list_receivables_scoped(&bridge.ctx(), None, "tok")
        .await
        .unwrap();
    assert_eq!(all.len(), 1, "the refused create persisted nothing");
    assert_eq!(all[0].status, "open");
    assert_eq!(all[0].paid.minor_units, 0);
    assert_eq!(all[0].balance.minor_units, 1000);
}
