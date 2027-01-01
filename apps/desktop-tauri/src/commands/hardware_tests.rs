//! Desktop hardware shim tests — the thirteen doors in `hardware.rs`.
//!
//! The module doc says every body "now lives in the headless
//! `kasirmu_bridge::hardware` module" and claims a sibling `hardware_tests.rs`
//! that would resolve the DTOs through `use super::*`. No such file existed, and
//! no test in the tree had ever entered a shell door: the whole surface measured
//! 0/155 lines. The bridge suite covers the bodies; what these cases prove is the
//! shim itself — session resolution, the per-door grant, `BridgeCtx` construction
//! and the `BridgeError -> AppError` mapping.
//!
//! Drivers come from the HAL mocks (the repo rule for every driver), registered
//! into `state.registry` before the app is built.

use super::test_seams::{prefer_first, run_print_receipt_inner};
use super::*;
use kasirmu_core::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_hal::HalError;
use kasirmu_hal::drivers::mock::{
    MockBarcodeScanner, MockCashDrawer, MockCustomerDisplay, MockReceiptPrinter,
};
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use std::sync::Arc;
use tauri::Manager as _;

const OWNER_TOKEN: &str = "tok-hardware-owner";
/// `settings:read` alone: every hardware door refuses it except discovery, which
/// is the settings hardware card.
const VIEWER_TOKEN: &str = "tok-hardware-viewer";
const STORE: &str = "store-a";

struct Mocks {
    drawer: MockCashDrawer,
    printer: MockReceiptPrinter,
    scanner: MockBarcodeScanner,
    display: MockCustomerDisplay,
}

async fn hardware_state() -> (AppState, Mocks, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-hardware-viewer', 'Hardware viewer', 'Reads settings', '["settings:read"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-owner', 'owner', 'hash-not-a-real-pin', 'Owner', 'role-owner', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-hardware-viewer', 'hardware-viewer', 'hash-not-a-real-pin', 'Hardware Viewer',
                   'role-hardware-viewer', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    let mocks = Mocks {
        drawer: MockCashDrawer::new(),
        printer: MockReceiptPrinter::new(),
        scanner: MockBarcodeScanner::new(),
        display: MockCustomerDisplay::new(),
    };
    state
        .registry
        .register_cash_drawer("default", Arc::new(mocks.drawer.clone()))
        .await;
    state
        .registry
        .register_printer("default", Arc::new(mocks.printer.clone()))
        .await;
    state
        .registry
        .register_scanner("scanner:usb:aa", Arc::new(mocks.scanner.clone()))
        .await;
    state
        .registry
        .register_display("display-1", Arc::new(mocks.display.clone()))
        .await;
    {
        let mut sessions = state.session_store.write().unwrap();
        sessions.insert(
            OWNER_TOKEN.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                STORE.into(),
                "ws-a-1".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
        sessions.insert(
            VIEWER_TOKEN.into(),
            SessionContext::new(
                "user-hardware-viewer".into(),
                "role-hardware-viewer".into(),
                "terminal-2".into(),
                STORE.into(),
                "ws-a-1".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
    }
    (state, mocks, temp_dir)
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app")
}

#[tokio::test]
async fn the_drawer_and_the_text_receipt_reach_their_drivers() {
    let (state, mocks, _temp_dir) = hardware_state().await;
    let app = mock_app(state);
    let t = OWNER_TOKEN.to_string();

    let opened = open_cash_drawer_scoped(
        OpenCashDrawerArgs { device_id: None },
        t.clone(),
        app.state(),
    )
    .await
    .expect("open drawer");
    assert!(opened.opened);
    assert_eq!(
        mocks
            .drawer
            .open_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );

    let ghost = open_cash_drawer_scoped(
        OpenCashDrawerArgs {
            device_id: Some("ghost-drawer".into()),
        },
        t.clone(),
        app.state(),
    )
    .await;
    match ghost {
        Err(AppError::Invalid(message)) => {
            assert!(
                message.contains("no cash drawer registered as 'ghost-drawer'"),
                "{message}"
            )
        }
        other => panic!("expected an Invalid refusal, got {other:?}"),
    }

    let printed = print_receipt_scoped(
        PrintReceiptArgs {
            body: "Total\nRp 5.000".into(),
        },
        t.clone(),
        app.state(),
    )
    .await
    .expect("print receipt");
    assert_eq!(printed.printed_lines, 2);
    assert_eq!(
        mocks.printer.printed.lock().unwrap().as_slice(),
        ["Total\nRp 5.000".to_string()]
    );

    // An empty body prints nothing and must still answer 0, not 1.
    let empty = print_receipt_scoped(
        PrintReceiptArgs {
            body: String::default(),
        },
        t.clone(),
        app.state(),
    )
    .await
    .expect("empty receipt");
    assert_eq!(empty.printed_lines, 0);

    // A printer fault surfaces as an error rather than a silent success.
    mocks.printer.set_next_error(HalError::Disconnected);
    let failed = print_receipt_scoped(
        PrintReceiptArgs {
            body: "again".into(),
        },
        t,
        app.state(),
    )
    .await;
    assert!(
        failed.is_err(),
        "a disconnected printer must not report printed"
    );
}

#[tokio::test]
async fn the_scanner_lifecycle_lists_starts_and_stops() {
    let (state, _mocks, _temp_dir) = hardware_state().await;
    let app = mock_app(state);
    let t = OWNER_TOKEN.to_string();

    let listed = list_scanners_scoped(t.clone(), app.state())
        .await
        .expect("list scanners");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "scanner:usb:aa");

    // The retained adapter is the same preference rule the door applies; it has
    // no other caller in the shell, so it is pinned directly.
    let ordered = prefer_first(
        vec![
            ScannerInfo {
                id: "scanner:b".into(),
            },
            ScannerInfo {
                id: "scanner:a".into(),
            },
        ],
        "scanner:b",
    );
    assert_eq!(ordered[0].id, "scanner:b");

    // The poll task needs a real `AppHandle` to emit scans into; a mock app has
    // none, so the door must refuse with the sink error rather than spawn a
    // task nobody can cancel.
    match start_scanner_scoped("scanner:usb:aa".into(), t.clone(), app.state()).await {
        Err(AppError::Internal(message)) => {
            assert!(message.contains("AppHandle unavailable"), "{message}")
        }
        other => panic!("expected the sink refusal, got {other:?}"),
    }
    stop_scanner_scoped(t.clone(), app.state())
        .await
        .expect("stop scanner");

    // An unregistered id is refused by the registry lookup the door performs
    // before it asks for the sink.
    assert!(matches!(
        start_scanner_scoped("scanner:ghost".into(), t, app.state()).await,
        Err(AppError::Invalid(_)) | Err(AppError::Internal(_))
    ));
}

#[tokio::test]
async fn the_pole_display_shows_and_clears() {
    let (state, mocks, _temp_dir) = hardware_state().await;
    let app = mock_app(state);
    let t = OWNER_TOKEN.to_string();

    assert_eq!(
        list_displays_scoped(t.clone(), app.state())
            .await
            .expect("list displays"),
        vec!["display-1".to_string()]
    );

    display_show_scoped(
        DisplayShowArgs {
            display_id: "display-1".into(),
            line1: "Total".into(),
            line2: "Rp 5.000".into(),
        },
        t.clone(),
        app.state(),
    )
    .await
    .expect("show on display");
    let shown = mocks.display.last_content().expect("content pushed");
    assert_eq!(shown.line1, "Total");
    assert_eq!(shown.line2, "Rp 5.000");

    display_clear_scoped("display-1".into(), t.clone(), app.state())
        .await
        .expect("clear display");
    assert!(
        mocks.display.last_content().is_none(),
        "clear must push nothing"
    );

    let ghost = display_show_scoped(
        DisplayShowArgs {
            display_id: "display-ghost".into(),
            line1: "x".into(),
            line2: "y".into(),
        },
        t.clone(),
        app.state(),
    )
    .await;
    assert!(matches!(ghost, Err(AppError::Invalid(_))));
    assert!(
        display_clear_scoped("display-ghost".into(), t, app.state())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn every_door_refuses_without_its_grant_and_discovery_answers() {
    let (state, _mocks, _temp_dir) = hardware_state().await;
    let app = mock_app(state);
    let v = VIEWER_TOKEN.to_string();

    assert!(matches!(
        open_cash_drawer_scoped(
            OpenCashDrawerArgs { device_id: None },
            v.clone(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        print_receipt_scoped(
            PrintReceiptArgs { body: "x".into() },
            v.clone(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_scanners_scoped(v.clone(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        stop_scanner_scoped(v.clone(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_displays_scoped(v.clone(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        display_clear_scoped("display-1".into(), v.clone(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));

    // Discovery is the settings hardware card: `settings:read` is enough.
    let found = discover_hardware_scoped(v.clone(), app.state())
        .await
        .expect("discovery answers for a settings reader");
    let _ = found.len();

    // A token that resolves to no session is refused before any grant check.
    assert!(matches!(
        list_displays_scoped("tok-not-a-session".into(), app.state()).await,
        Err(AppError::InvalidSession)
    ));
}

fn sale_args() -> PrintSalesReceiptArgs {
    PrintSalesReceiptArgs {
        date: "01 Jan 2026".into(),
        receipt_number: "REC-1".into(),
        items: vec![LineItemDto {
            name: "Coffee".into(),
            quantity: 1,
            unit_price: MoneyDto {
                minor_units: 1_500,
                currency: "IDR".into(),
            },
            total_price: MoneyDto {
                minor_units: 1_500,
                currency: "IDR".into(),
            },
            tax_amount: None,
            note: None,
        }],
        subtotal: MoneyDto {
            minor_units: 1_500,
            currency: "IDR".into(),
        },
        discount: None,
        service_charge: None,
        tip: None,
        tax: None,
        total: MoneyDto {
            minor_units: 1_500,
            currency: "IDR".into(),
        },
        payments: vec![PaymentDto {
            method: "cash".into(),
            amount: MoneyDto {
                minor_units: 2_000,
                currency: "IDR".into(),
            },
            change: Some(MoneyDto {
                minor_units: 500,
                currency: "IDR".into(),
            }),
            reference: None,
            card_last_four: None,
        }],
        table_number: None,
        faktur_pajak: None,
        store_name: None,
        tax_id: None,
        tax_id_label: None,
        tax_regime: None,
        document_kind: None,
        printer_target: None,
        customer_name: None,
        customer_phone: None,
        due_date: None,
        outstanding_balance: None,
        balance_due: None,
        reprint_stamp: None,
        tenders_unavailable_note: None,
    }
}

fn edc_args() -> PrintEdcSettlementArgs {
    PrintEdcSettlementArgs {
        settlement: kasirmu_bridge::edc::EdcSettlementDto {
            success: true,
            batch_number: Some("000001".into()),
            transaction_count: 3,
            total_amount: Some(45_000),
            currency: Some("IDR".into()),
            message: "approved".into(),
        },
        date: "01 Jan 2026".into(),
    }
}

fn kasbon_args() -> PrintKasbonSettlementArgs {
    PrintKasbonSettlementArgs {
        date: "01 Jan 2026".into(),
        settlement_number: "PAY-REC-001".into(),
        customer_name: "Budi".into(),
        customer_phone: None,
        receivable_reference: None,
        payment_method: "cash".into(),
        previous_balance: MoneyDto {
            minor_units: 50_000,
            currency: "IDR".into(),
        },
        amount_paid: MoneyDto {
            minor_units: 20_000,
            currency: "IDR".into(),
        },
        remaining_balance: MoneyDto {
            minor_units: 30_000,
            currency: "IDR".into(),
        },
        cashier_name: Some("Owner".into()),
        note: None,
        printer_target: None,
    }
}

#[tokio::test]
async fn the_three_document_doors_print_their_slips() {
    let (state, mocks, _temp_dir) = hardware_state().await;
    let app = mock_app(state);
    let t = OWNER_TOKEN.to_string();

    let sales_result = print_sales_receipt_scoped(t.clone(), sale_args(), app.state())
        .await
        .expect("print sales receipt");
    assert!(sales_result.printed);

    // The retained `run_*` adapter formats the same receipt without touching the
    // store database: it takes the config and store info by value.
    let inner = run_print_receipt_inner(
        sale_args(),
        kasirmu_hal::drivers::receipt::ReceiptConfig::default(),
        kasirmu_hal::drivers::receipt::StoreInfo {
            name: "Shim Store".into(),
            address: "Jl. Test 1".into(),
            tax_id: None,
            tax_id_label: None,
        },
        app.state(),
    )
    .await
    .expect("format and print the inner receipt");
    assert!(inner.printed);

    let edc = print_edc_settlement_slip_scoped(t.clone(), edc_args(), app.state())
        .await
        .expect("print the EDC settlement slip");
    assert!(edc.printed);

    let kasbon = print_kasbon_settlement_slip_scoped(t, kasbon_args(), app.state())
        .await
        .expect("print the kasbon settlement slip");
    assert!(kasbon.printed);

    // Structured receipts travel as raw bytes, so they land in `printed_raw`:
    // three printing doors plus the retained adapter each reached the mock printer.
    assert_eq!(mocks.printer.printed_raw.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn the_document_doors_refuse_a_settings_reader() {
    let (state, _mocks, _temp_dir) = hardware_state().await;
    let app = mock_app(state);
    let v = VIEWER_TOKEN.to_string();

    assert!(matches!(
        print_sales_receipt_scoped(v.clone(), sale_args(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        print_edc_settlement_slip_scoped(v.clone(), edc_args(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        print_kasbon_settlement_slip_scoped(v, kasbon_args(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}
