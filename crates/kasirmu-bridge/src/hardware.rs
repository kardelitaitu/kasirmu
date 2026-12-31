//! HAL hardware-control command bodies (Wave D / D3a) — the tauri-free half
//! of `apps/desktop-tauri/src/commands/hardware.rs`.
//!
//! Key functions: the cash-drawer, receipt-printing, barcode-scanner and
//! pole-display operations, each consuming a [`BridgeCtx`](crate::ctx::BridgeCtx). Device access
//! goes through [`BridgeCtx::registry`](crate::ctx::BridgeCtx::registry) (`kasirmu_hal` mock drivers per the repo
//! rule) — this module never constructs a concrete driver, exactly like the
//! shell it was extracted from.
//!
//! Two shell behaviours are re-created without tauri types:
//!
//! * UI events (`receipt:printed`, `barcode:scanned`, `barcode:error`) go
//!   through the injected [`EventSink`](crate::ctx::EventSink). A `None` sink is a silent no-op,
//!   matching the shell's `if let Some(app) = state.app` pattern; a lost UI
//!   event is never a command failure.
//! * [`start_scanner_scoped`](crate::hardware::start_scanner_scoped) spawns its own poll task (the shell spawned one
//!   over `state.app`). The sink Arc is cloned OUT of the context before the
//!   spawn (it is `'static`), so the task holds no borrow of the per-call
//!   context; cancellation rides [`BridgeCtx::scanner_cancel`](crate::ctx::BridgeCtx::scanner_cancel), the same
//!   `oneshot` slot `state.scanner_cancel` exposes.
//!
//! Gate order, store construction, guard-drop placement (the
//! `MutexGuard dropped here before any .await` blocks) and error paths are
//! verbatim ports of the command bodies: a shim builds the context, calls one
//! function here, and maps [`BridgeError`](crate::error::BridgeError) back to `AppError` so the wire
//! shape never moves.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use kasirmu_core::Settings;
use kasirmu_core::permissions;
use kasirmu_hal::drivers::receipt;
use kasirmu_hal::transport::usb::{UsbDeviceInfo, probe_all};
use kasirmu_hal::{BarcodeScanner, DisplayContent, HalErrorKind};
use platform_core::terminal_profile::TerminalProfile;

use rusqlite::OptionalExtension;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── Cash drawer ─────────────────────────────────────────

#[derive(Debug, Deserialize, specta::Type)]
/// Opencashdrawerargs.
pub struct OpenCashDrawerArgs {
    /// Optional device id; defaults to "default" which is the mock drawer
    /// registered in every build.
    pub device_id: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
/// Opencashdrawerresult.
pub struct OpenCashDrawerResult {
    /// Opened.
    pub opened: bool,
}

/// Open cash drawer.
///
/// # Errors
///
/// [`BridgeError::Invalid`] when no drawer is registered under the resolved
/// id; HAL errors surface as the hardware mirror of the shell's mapping.
pub async fn open_cash_drawer(
    ctx: &BridgeCtx<'_>,
    args: OpenCashDrawerArgs,
) -> Result<OpenCashDrawerResult, BridgeError> {
    let id = args.device_id.as_deref().unwrap_or("default");
    let drawer = ctx
        .registry
        .cash_drawer(id)
        .await
        .ok_or_else(|| BridgeError::Invalid(format!("no cash drawer registered as '{id}'")))?;
    drawer.open().await?;
    Ok(OpenCashDrawerResult { opened: true })
}

// ── Raw text receipt (legacy) ───────────────────────────

#[derive(Debug, Deserialize, specta::Type)]
/// Printreceiptargs.
pub struct PrintReceiptArgs {
    /// Raw receipt text (lines separated by '\n'). ESC/POS commands are
    /// added by the printer driver; the command layer only knows about
    /// plain text.
    pub body: String,
}

#[derive(Debug, Serialize, specta::Type)]
/// Printreceiptresult.
pub struct PrintReceiptResult {
    /// Printed Lines.
    pub printed_lines: usize,
}

/// Print receipt.
///
/// # Errors
///
/// [`BridgeError::Invalid`] when no receipt printer is registered or the
/// printer reports a fault; HAL errors surface as the hardware mirror of the
/// shell's mapping.
pub async fn print_receipt(
    ctx: &BridgeCtx<'_>,
    args: PrintReceiptArgs,
) -> Result<PrintReceiptResult, BridgeError> {
    let printer = ctx
        .registry
        .printer("default")
        .await
        .ok_or_else(|| BridgeError::Invalid("no receipt printer registered".into()))?;

    // Check printer status before printing
    let status = printer.get_status().await?;
    if status.has_fault() {
        return Err(BridgeError::Invalid(
            "Printer is not ready: check paper supply and cover".into(),
        ));
    }
    if status.paper != kasirmu_hal::PaperStatus::Ok {
        // Low paper — warn but continue
        tracing::warn!(
            paper = ?status.paper,
            "printer paper is low, continuing"
        );
    }

    let lines: Vec<&str> = args.body.lines().collect();
    let n = lines.len();
    printer.print_receipt(&args.body).await?;
    // Emit a completion event so the front-end can show a toast.
    if let Some(sink) = &ctx.emitter {
        sink.emit("receipt:printed", serde_json::json!({ "lines": n }));
    }
    Ok(PrintReceiptResult { printed_lines: n })
}

// ── Structured sales receipt ────────────────────────────

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Printsalesreceiptargs.
pub struct PrintSalesReceiptArgs {
    /// Date.
    pub date: String,
    /// Receipt Number.
    pub receipt_number: String,
    /// Items.
    pub items: Vec<LineItemDto>,
    /// Subtotal.
    pub subtotal: MoneyDto,
    #[serde(default)]
    /// Discount granted on the sale, recovered by subtraction from the
    /// discounted subtotal (None => no DISCOUNT line on paper).
    pub discount: Option<MoneyDto>,
    #[serde(default)]
    /// Service charge added on top of the discounted, taxed amount.
    pub service_charge: Option<MoneyDto>,
    #[serde(default)]
    /// Tip added on top of the discounted, taxed amount.
    pub tip: Option<MoneyDto>,
    /// Tax.
    pub tax: Option<MoneyDto>,
    /// Total amount in minor currency units.
    pub total: MoneyDto,
    /// Payments.
    pub payments: Vec<PaymentDto>,
    #[serde(default)]
    /// Table Number.
    pub table_number: Option<String>,
    #[serde(default)]
    /// Optional 17-digit DJP Faktur Pajak string.
    pub faktur_pajak: Option<String>,
    #[serde(default)]
    /// Optional store name override.
    pub store_name: Option<String>,
    #[serde(default)]
    /// Optional tax registration number.
    pub tax_id: Option<String>,
    #[serde(default)]
    /// Optional tax registration label (e.g. NPWP, GST Reg No, Tax ID).
    pub tax_id_label: Option<String>,
    #[serde(default)]
    /// Optional tax regime (e.g. PB1, PPN, LOCAL/SG).
    pub tax_regime: Option<String>,
    // No `statutoryRounding` arg (Phase 0 7B): no receipt total is
    // rounded by a statutory mode, so print args must not assert one.
    // Legacy payloads carrying the key still deserialize (serde ignores
    // unknown fields) and print their total unchanged.
    #[serde(default)]
    /// Optional document kind (e.g. "receipt", "kitchen", "kot").
    pub document_kind: Option<String>,
    #[serde(default)]
    /// Optional printer target instance ID (e.g. "kitchen", "default").
    pub printer_target: Option<String>,
    #[serde(default)]
    /// Optional customer display name.
    pub customer_name: Option<String>,
    #[serde(default)]
    /// Optional customer phone number.
    pub customer_phone: Option<String>,
    #[serde(default)]
    /// Optional due date for credit/kasbon sale.
    pub due_date: Option<String>,
    #[serde(default)]
    /// Optional total outstanding debt balance after this sale.
    pub outstanding_balance: Option<MoneyDto>,
    #[serde(default)]
    /// Money still owed after the tendered total (under-total tender).
    ///
    /// Printed as a `BALANCE DUE:` line; without it an under-total receipt
    /// reads as settled (`RECEIPT-UNVERIFIED-PAYMENTS-01`).
    pub balance_due: Option<MoneyDto>,
    #[serde(default)]
    /// Localized reprint stamp (`REPRINT` / `CETAK ULANG`), ADR-74 D2.
    /// Absent on an original checkout receipt.
    pub reprint_stamp: Option<String>,
    #[serde(default)]
    /// Localized line printed instead of tender rows when a reprint cannot
    /// prove the recorded breakdown (ADR-74 D2); `payments` is empty then.
    pub tenders_unavailable_note: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Lineitemdto.
pub struct LineItemDto {
    /// Display name.
    pub name: String,
    /// Quantity.
    pub quantity: u32,
    /// Unit price in minor currency units.
    pub unit_price: MoneyDto,
    /// Total Price.
    pub total_price: MoneyDto,
    #[serde(default)]
    /// Tax Amount.
    pub tax_amount: Option<MoneyDto>,
    #[serde(default)]
    /// Optional menu order note (e.g. "pedas").
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Paymentdto.
pub struct PaymentDto {
    /// Method.
    pub method: String,
    /// Amount.
    pub amount: MoneyDto,
    /// Change.
    pub change: Option<MoneyDto>,
    #[serde(default)]
    /// Optional authorization / gateway reference (e.g. EDC RRN or approval code).
    pub reference: Option<String>,
    #[serde(default)]
    /// Optional masked card number or last 4 digits.
    pub card_last_four: Option<String>,
}

pub use crate::money::MoneyDto;

#[derive(Debug, Serialize, specta::Type)]
/// Printsalesreceiptresult.
pub struct PrintSalesReceiptResult {
    /// Printed.
    pub printed: bool,
}

/// Print sales receipt (global database).
///
/// # Errors
///
/// Settings read failures ([`BridgeError::Core`]), printer registration /
/// status / print failures, and DTO conversion errors
/// ([`BridgeError::Invalid`]).
pub async fn print_sales_receipt(
    ctx: &BridgeCtx<'_>,
    args: PrintSalesReceiptArgs,
) -> Result<PrintSalesReceiptResult, BridgeError> {
    let (config, store_info) = {
        let db = ctx.db.lock().await;
        read_receipt_config(&db)?
    }; // MutexGuard dropped here before any .await
    run_print_receipt_inner(ctx, args, config, store_info).await
}

/// Print sales receipt for the store resolved from a session token. ADR #7.
/// Settings (store name, address, receipt config) are loaded from the
/// store-scoped database, while the printer hardware itself is not
/// store-specific.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `sales:process`; settings
/// read failures ([`BridgeError::Core`]); printer registration /
/// status / print failures; DTO conversion errors ([`BridgeError::Invalid`]).
pub async fn print_sales_receipt_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: PrintSalesReceiptArgs,
) -> Result<PrintSalesReceiptResult, BridgeError> {
    // BRIDGE-7 slice A: printing hard-requires `sales:process` — the Staff
    // cashier grant that processed the sale. The cash-drawer pulse stays
    // advisory on top of that: `args.payments` is caller-supplied, so a
    // receipt that merely claims a cash tender must not open the drawer —
    // that is exactly the `payments:cash` gate `open_cash_drawer_scoped`
    // enforces, and routing around it through the printer would make the
    // gate decorative. Any failure to prove `payments:cash` (denied,
    // missing user, DB error) therefore fails closed for the drawer and
    // never blocks the print for a `sales:process` holder.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_PROCESS)
        .await?;
    // The terminal id is read OUTSIDE the db lock so the guard never crosses
    // an await point — it selects the terminal-scoped layout row that has the
    // highest precedence in `effective_receipt_format`.
    let terminal_id = ctx.terminal_id().await;
    let (session, conn) = ctx.resolve_scope(session_token)?;
    let may_pulse_drawer = ctx
        .require_session_permission(&session, permissions::PAYMENTS_CASH)
        .await
        .is_ok();
    let has_cash = args
        .payments
        .iter()
        .any(|p| p.method.eq_ignore_ascii_case("cash"));
    let (config, store_info) = {
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
        read_receipt_config_for_scope(&db, terminal_id.as_deref())?
    }; // MutexGuard dropped here before any .await
    let result = run_print_receipt_inner(ctx, args, config, store_info).await?;
    // Automatically pulse the cash drawer if the sale includes a CASH
    // payment AND the session holds `payments:cash` (checked above).
    // Best-effort, as before: a drawer fault never fails a printed sale.
    if may_pulse_drawer
        && has_cash
        && let Some(drawer) = ctx.registry.cash_drawer("default").await
        && let Err(e) = drawer.open().await
    {
        tracing::warn!(error = %e, "cash drawer pulse on cash sale failed");
    }
    Ok(result)
}

/// Read receipt configuration and store info from the DB (synchronous — no async).
///
/// The display options resolve through [`kasirmu_core::db::Store::effective_receipt_format`], the
/// single source of truth for receipt config: the scoped `receipt_formats`
/// rows (entity content + terminal/workspace layout) win, and the ten pinned
/// org-global legacy `receipt.*` settings keys fill whatever no scoped row
/// supplied. A store that has only ever written legacy keys therefore prints
/// exactly as it did before this resolution was introduced — the legacy values
/// come back through the same fallback path the resolver already used.
fn read_receipt_config(
    conn: &rusqlite::Connection,
) -> Result<(receipt::ReceiptConfig, receipt::StoreInfo), BridgeError> {
    read_receipt_config_for_scope(conn, None)
}

/// Resolve receipt configuration for a specific terminal (and the workspace it
/// resolves to) through [`kasirmu_core::db::Store::effective_receipt_format`].
///
/// `terminal_id` is the terminal whose scoped layout row has the highest
/// precedence; `None` skips the terminal layer and falls straight through to
/// the workspace/legacy layers (the unscoped print path).
fn read_receipt_config_for_scope(
    conn: &rusqlite::Connection,
    terminal_id: Option<&str>,
) -> Result<(receipt::ReceiptConfig, receipt::StoreInfo), BridgeError> {
    let store_name = Settings::get_store_name(conn)?.unwrap_or_else(|| "kasir.mu Store".into());
    let store_address = Settings::get_store_address(conn)?.unwrap_or_default();
    let store_tax_id = Settings::get_store_tax_id(conn)?;

    // Single source of truth: scoped rows first, legacy keys as the fallback.
    // A core error here is a real corruption/lookup failure, so it propagates
    // rather than silently downgrading an operator's configured paper width.
    let store = kasirmu_core::Store::new(conn);
    let effective = store.effective_receipt_format(terminal_id, None)?;

    let decimal_separator = match effective
        .content
        .as_ref()
        .map_or("dot", |c| c.decimal_separator.as_str())
    {
        "comma" => receipt::DecimalSeparator::Comma,
        "none" => receipt::DecimalSeparator::None,
        _ => receipt::DecimalSeparator::Dot,
    };
    let paper_width = match effective.layout.paper_width_mm {
        Some(58) => receipt::PaperWidth::Narrow,
        _ => receipt::PaperWidth::Standard,
    };
    // Content is the statutory layer (entity) when present; when it is absent
    // the resolver's legacy fallback may still have supplied it, so read the
    // legacy keys directly to preserve the pre-existing behaviour exactly.
    let (show_tax, show_currency) = match effective.content.as_ref() {
        Some(content) => (content.show_tax, content.show_currency),
        None => (
            Settings::get_receipt_show_tax(conn)?,
            Settings::get_receipt_show_currency(conn)?,
        ),
    };
    // Footer precedence: entity footer text, else the scoped layout note, else
    // the legacy footer — the same order the resolver documents.
    //
    // The legacy read propagates its error rather than swallowing it with
    // `.ok()`. It is the LAST resort: reaching it means the entity and layout
    // layers carried no footer, so the legacy key is the only thing standing
    // between the operator's configured footer and a blank one. A failed read
    // here (SQLITE_BUSY, a corrupt or locked settings table) used to become
    // `None`, which is indistinguishable from "no footer configured" — the
    // receipt printed without the footer the operator set, and nothing logged
    // it. This is the same reason every other settings read in this function
    // uses `?`: a core error is a real failure, not an absence.
    // Read BEFORE the chain so the error can be propagated with `?`; a
    // closure cannot carry `?` out to the function. Empty means "no footer"
    // and is mapped to `None` so the chain treats it as absent.
    let legacy_footer = {
        let raw = Settings::get_receipt_footer(conn)?;
        if raw.is_empty() { None } else { Some(raw) }
    };
    let footer = effective
        .content
        .as_ref()
        .map(|c| c.footer_text.clone())
        .filter(|f| !f.is_empty())
        .or_else(|| {
            effective
                .layout
                .footer_note
                .clone()
                .filter(|f| !f.is_empty())
        })
        .or_else(|| legacy_footer.clone());
    // D6: digit grouping.
    //
    // The renderer had NONE, so an Indonesian receipt printed `Rp15000` while the
    // on-screen preview - which groups through `Intl.NumberFormat('id-ID')` - showed
    // `Rp 15.000`. In the primary market that is the receipt handed to every customer,
    // and the grouping is the whole reason separators exist.
    //
    // `currency.thousands_separator` is the one value that EXISTS to express this and
    // until now was read by NOTHING - neither the preview nor the printer
    // (accessors have existed since the typed-settings layer:
    // `platform/core/src/settings/typed.rs:851`). Its vocabulary is
    // comma|dot|space|none.
    //
    // The stored value wins when the key is present. When it is ABSENT the setting's
    // own default (`"comma"`) is deliberately NOT used: that default is English, and
    // taking it would print `Rp15,000` beside a preview reading `Rp 15.000` - trading
    // one divergence for another. An unwritten key instead follows the store's
    // currency, so IDR groups with dots (the market convention the preview already
    // renders) and everything else stays UNGROUPED, which is the behaviour every
    // receipt had before this field existed.
    let grouping = {
        let explicit = Settings::get(
            conn,
            kasirmu_core::settings::keys::CURRENCY_THOUSANDS_SEPARATOR,
        )?
        .filter(|v| !v.is_empty());
        match explicit {
            Some(stored) => receipt::ThousandSeparator::from_setting(&stored),
            None => {
                let currency = Settings::get_default_currency(conn)?;
                if currency.is_some_and(|c| c.eq_ignore_ascii_case("IDR")) {
                    receipt::ThousandSeparator::Dot
                } else {
                    receipt::ThousandSeparator::None
                }
            }
        }
    };
    let config = receipt::ReceiptConfig {
        paper_width,
        show_currency,
        decimal_separator,
        show_tax,
        footer,
        show_table_number: effective.layout.show_table_number.unwrap_or(false),
        barcode_enabled: false,
        grouping,
        payment_link_template: None,
    };
    let tax_id_label = effective
        .content
        .as_ref()
        .and_then(|c| c.tax_id_label.clone());
    let store_info = receipt::StoreInfo {
        name: store_name,
        address: store_address,
        tax_id: store_tax_id,
        tax_id_label,
    };
    Ok((config, store_info))
}

/// Resolve the target printer and refuse a faulted one.
async fn resolve_ready_printer(
    ctx: &BridgeCtx<'_>,
    printer_target: Option<&str>,
    document_kind: Option<&str>,
) -> Result<std::sync::Arc<dyn kasirmu_hal::ReceiptPrinter>, BridgeError> {
    let target = printer_target.or_else(|| {
        if document_kind == Some("kitchen") || document_kind == Some("kot") {
            Some("kitchen")
        } else if document_kind == Some("bar") {
            Some("bar")
        } else {
            None
        }
    });

    let printer = if let Some(target_id) = target {
        match ctx.registry.printer(target_id).await {
            Some(p) => p,
            None => ctx.registry.printer("default").await.ok_or_else(|| {
                BridgeError::Invalid(format!(
                    "no printer registered for '{target_id}' or 'default'"
                ))
            })?,
        }
    } else {
        ctx.registry
            .printer("default")
            .await
            .ok_or_else(|| BridgeError::Invalid("no receipt printer registered".into()))?
    };

    // Check printer status before printing
    let status = printer.get_status().await?;
    if status.has_fault() {
        return Err(BridgeError::Invalid(
            "Printer is not ready: check paper supply and cover".into(),
        ));
    }
    if status.paper != kasirmu_hal::PaperStatus::Ok {
        tracing::warn!(
            paper = ?status.paper,
            "printer paper is low, continuing"
        );
    }

    Ok(printer)
}

/// Apply caller store-info overrides and derive credit terms.
fn receipt_store_and_credit(
    mut store_info: receipt::StoreInfo,
    args: &mut PrintSalesReceiptArgs,
) -> Result<(receipt::StoreInfo, Option<receipt::CreditTermsInfo>), BridgeError> {
    if let Some(ref name) = args.store_name
        && !name.is_empty()
    {
        store_info.name.clone_from(name);
    }
    if let Some(ref tax_id) = args.tax_id
        && !tax_id.is_empty()
    {
        store_info.tax_id = Some(tax_id.clone());
    }
    if let Some(ref label) = args.tax_id_label
        && !label.is_empty()
    {
        store_info.tax_id_label = Some(label.clone());
    }

    let credit_terms = if let Some(cust_name) = args.customer_name.clone() {
        let has_pay_later = args
            .payments
            .iter()
            .any(|p| p.method.eq_ignore_ascii_case("pay_later"));
        if has_pay_later || args.due_date.is_some() || args.outstanding_balance.is_some() {
            Some(receipt::CreditTermsInfo {
                customer_name: cust_name,
                customer_phone: args.customer_phone.take(),
                due_date: args.due_date.take(),
                outstanding_balance: args
                    .outstanding_balance
                    .take()
                    .map(|b| b.to_money())
                    .transpose()?,
            })
        } else {
            None
        }
    } else {
        None
    };

    Ok((store_info, credit_terms))
}

/// Build the sales receipt from print args.
fn build_sales_receipt(
    args: PrintSalesReceiptArgs,
    store_info: receipt::StoreInfo,
    credit_terms: Option<receipt::CreditTermsInfo>,
) -> Result<receipt::SalesReceipt, BridgeError> {
    let receipt = receipt::SalesReceipt {
        store: store_info,
        date: args.date,
        receipt_number: args.receipt_number,
        table_number: args.table_number,
        customer_name: args.customer_name,
        items: args
            .items
            .into_iter()
            .map(|i| {
                Ok::<_, BridgeError>(receipt::LineItem {
                    name: i.name,
                    quantity: i.quantity,
                    unit_price: i.unit_price.to_money()?,
                    total_price: i.total_price.to_money()?,
                    tax_amount: i.tax_amount.map(|t| t.to_money()).transpose()?,
                    note: i.note,
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
        subtotal: args.subtotal.to_money()?,
        discount: args.discount.map(|d| d.to_money()).transpose()?,
        service_charge: args.service_charge.map(|d| d.to_money()).transpose()?,
        tip: args.tip.map(|t| t.to_money()).transpose()?,
        tax: args.tax.map(|t| t.to_money()).transpose()?,
        total: args.total.to_money()?,
        payments: args
            .payments
            .into_iter()
            .map(|p| {
                Ok::<_, BridgeError>(receipt::PaymentInfo {
                    method: p.method,
                    amount: p.amount.to_money()?,
                    change: p.change.map(|c| c.to_money()).transpose()?,
                    reference: p.reference,
                    card_last_four: p.card_last_four,
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
        credit_terms,
        balance_due: args.balance_due.map(|b| b.to_money()).transpose()?,
        faktur_pajak: args.faktur_pajak,
        // KITCHEN-CHIT-PRINTS-ZERO-PRICES-01: the kind already chose the target above;
        // it also has to reach the formatter, which prints no money lines on a
        // kitchen/bar document.
        document_kind: args.document_kind,
        reprint_stamp: args.reprint_stamp,
        tenders_unavailable_note: args.tenders_unavailable_note,
    };

    Ok(receipt)
}

/// Async inner: format and print receipt (no DB reference — all config already loaded).
///
/// Deliberately does NOT pulse the cash drawer: this layer has no session
/// or permission context, and the payments it renders are caller-supplied.
/// The scoped caller pulses after printing only when the session holds
/// `payments:cash` (see `print_sales_receipt_scoped`); every other caller
/// gets a print with no drawer side effect.
pub async fn run_print_receipt_inner(
    ctx: &BridgeCtx<'_>,
    mut args: PrintSalesReceiptArgs,
    config: receipt::ReceiptConfig,
    store_info: receipt::StoreInfo,
) -> Result<PrintSalesReceiptResult, BridgeError> {
    let printer = resolve_ready_printer(
        ctx,
        args.printer_target.as_deref(),
        args.document_kind.as_deref(),
    )
    .await?;

    let (store_info, credit_terms) = receipt_store_and_credit(store_info, &mut args)?;

    let receipt = build_sales_receipt(args, store_info, credit_terms)?;

    let data = receipt::format_sales_receipt(&receipt, &config);
    let line_count = receipt.items.len() + 6;

    printer.print_raw(&data).await?;

    // No cash-drawer pulse here — see the doc comment above. The pulse is
    // a permission-gated side effect owned by the scoped caller, not a
    // consequence of the caller-supplied payments rendered on paper.

    if let Some(sink) = &ctx.emitter {
        sink.emit(
            "receipt:printed",
            serde_json::json!({ "lines": line_count }),
        );
    }

    Ok(PrintSalesReceiptResult { printed: true })
}

// ── Barcode scanner ──────────────────────────────────────

#[derive(Debug, Serialize, specta::Type)]
/// Scannerinfo.
pub struct ScannerInfo {
    /// Unique identifier.
    pub id: String,
}

// ── Customer Display ───────────────────────────────────

#[derive(Debug, Deserialize, specta::Type)]
/// Displayshowargs.
pub struct DisplayShowArgs {
    /// ID of the associated display.
    pub display_id: String,
    /// Line1.
    pub line1: String,
    /// Line2.
    pub line2: String,
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Open cash drawer (scoped — requires valid session).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `payments:cash`;
/// [`BridgeError::Invalid`] when no drawer is registered under the resolved
/// id; HAL errors surface as the hardware mirror of the shell's mapping.
pub async fn open_cash_drawer_scoped(
    ctx: &BridgeCtx<'_>,
    args: OpenCashDrawerArgs,
    session_token: &str,
) -> Result<OpenCashDrawerResult, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::PAYMENTS_CASH)
        .await?;
    ctx.resolve_scope(session_token)?;
    let id = args.device_id.as_deref().unwrap_or("default");
    let drawer = ctx
        .registry
        .cash_drawer(id)
        .await
        .ok_or_else(|| BridgeError::Invalid(format!("no cash drawer registered as '{id}'")))?;
    drawer.open().await?;
    Ok(OpenCashDrawerResult { opened: true })
}

/// Print receipt (scoped — requires valid session).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`]; [`BridgeError::PermissionDenied`]
/// without `sales:process` or `reports:view`; [`BridgeError::Invalid`] on
/// printer registration or fault, and HAL errors surfacing as the hardware
/// mirror of the shell's mapping.
pub async fn print_receipt_scoped(
    ctx: &BridgeCtx<'_>,
    args: PrintReceiptArgs,
    session_token: &str,
) -> Result<PrintReceiptResult, BridgeError> {
    // BRIDGE-7 slice A: arbitrary caller-supplied text reaches the
    // printer, so session-auth alone is not enough. The EOD caller holds
    // `reports:view`; a cashier holds `sales:process`. Either prints.
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::REPORTS_VIEW)
            .await?;
    }
    ctx.resolve_scope(session_token)?;
    let printer = resolve_ready_printer(ctx, None, None).await?;
    let lines: Vec<&str> = args.body.lines().collect();
    let n = lines.len();
    printer.print_receipt(&args.body).await?;
    if let Some(sink) = &ctx.emitter {
        sink.emit("receipt:printed", serde_json::json!({ "lines": n }));
    }
    Ok(PrintReceiptResult { printed_lines: n })
}

/// Print an EDC settlement slip on the default receipt printer.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PrintEdcSettlementArgs {
    /// Settlement summary data.
    pub settlement: crate::edc::EdcSettlementDto,
    /// Formatted date string for the settlement slip.
    pub date: String,
}

/// EDC-SETTLEMENT-CURRENCY-01: the slip formats its total with the currency's
/// minor-unit exponent, so the wrong code is a 100× error on a printed money
/// document (12345 prints `12345` as IDR and `123.45` as USD).
///
/// The slip took the CALLER's currency and fell back to a hardcoded `IDR` when it
/// was absent, so a USD store's settlement printed as rupiah. The store's own
/// default is the authority now, and an EXPLICIT malformed code is refused rather
/// than silently replaced. A corrupt stored default still falls back to IDR so a
/// shift can always be closed.
fn settlement_currency(
    provided: Option<&str>,
    store_default: &str,
) -> Result<kasirmu_core::Currency, BridgeError> {
    if let Some(code) = provided {
        return code.parse::<kasirmu_core::Currency>().map_err(|_| {
            BridgeError::Invalid(format!(
                "invalid EDC settlement currency {code:?}: expected a 3-letter ISO-4217 code"
            ))
        });
    }
    Ok(match store_default.parse::<kasirmu_core::Currency>() {
        Ok(currency) => currency,
        Err(_) => kasirmu_core::Currency(*b"IDR"),
    })
}

/// Print an EDC settlement slip (scoped — requires valid session).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `payments:settle`;
/// [`BridgeError::Invalid`] on printer registration or a malformed
/// settlement currency, and HAL errors surfacing as the hardware mirror
/// of the shell's mapping.
pub async fn print_edc_settlement_slip_scoped(
    ctx: &BridgeCtx<'_>,
    args: PrintEdcSettlementArgs,
    session_token: &str,
) -> Result<PrintSalesReceiptResult, BridgeError> {
    // BRIDGE-7 slice A: the slip is a payments-settlement document, so it
    // names the Staff settlement grant, `payments:settle` — neighbouring
    // cashier grants (`sales:process`, `payments:cash`) do not substitute.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::PAYMENTS_SETTLE)
        .await?;
    ctx.resolve_scope(session_token)?;
    let terminal_id = ctx.terminal_id().await;
    let (config, store_info, store_currency) = {
        let conn = ctx.resolve_store(session_token)?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("locking store db: {e}")))?;
        let (config, store_info) = read_receipt_config_for_scope(&db, terminal_id.as_deref())?;
        let store_currency =
            kasirmu_core::Settings::get_default_currency(&db)?.unwrap_or_else(|| "IDR".into());
        (config, store_info, store_currency)
    };
    let printer = ctx
        .registry
        .printer("default")
        .await
        .ok_or_else(|| BridgeError::Invalid("no receipt printer registered".into()))?;

    let total_amount = args
        .settlement
        .total_amount
        .map(|units| {
            Ok::<_, BridgeError>(kasirmu_core::Money {
                minor_units: units,
                currency: settlement_currency(
                    args.settlement.currency.as_deref(),
                    &store_currency,
                )?,
            })
        })
        .transpose()?;

    let settlement_result = kasirmu_hal::EdcSettlementResult {
        success: args.settlement.success,
        batch_number: args.settlement.batch_number,
        transaction_count: args.settlement.transaction_count,
        total_amount,
        message: args.settlement.message,
    };

    let tid = terminal_id.unwrap_or_else(|| "default".into());
    let data = kasirmu_hal::drivers::receipt::format_edc_settlement_slip(
        &settlement_result,
        &store_info,
        &tid,
        &args.date,
        &config,
    );
    printer.print_raw(&data).await?;
    Ok(PrintSalesReceiptResult { printed: true })
}

/// Arguments for printing a Kasbon / receivable settlement slip.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PrintKasbonSettlementArgs {
    /// Formatted date string for the settlement slip.
    pub date: String,
    /// Settlement transaction reference number (e.g. "PAY-REC-001").
    pub settlement_number: String,
    /// Customer name.
    pub customer_name: String,
    #[serde(default)]
    /// Optional customer phone number.
    pub customer_phone: Option<String>,
    #[serde(default)]
    /// Optional receivable or original invoice reference.
    pub receivable_reference: Option<String>,
    /// Payment method tender (e.g. "cash", "qris", "bank_transfer").
    pub payment_method: String,
    /// Total receivable debt before this payment.
    pub previous_balance: MoneyDto,
    /// Amount paid in this transaction.
    pub amount_paid: MoneyDto,
    /// Remaining balance after this payment.
    pub remaining_balance: MoneyDto,
    #[serde(default)]
    /// Optional cashier or operator name.
    pub cashier_name: Option<String>,
    #[serde(default)]
    /// Optional note or remark.
    pub note: Option<String>,
    #[serde(default)]
    /// Optional printer target instance ID.
    pub printer_target: Option<String>,
}

/// Print a Kasbon (receivable) settlement slip (scoped — requires valid session).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] when the session does not hold
/// `receivables:view` — this slip discloses `customer_name`, `customer_phone`,
/// and three money fields, so any authenticated operator should NOT be able to
/// reprint another customer's receivable balance (BRIDGE-7 ruling: Option B,
/// 2026-11-10). The remaining scoped hardware doors in this module name
/// their own permissions under BRIDGE-7 slice A.
pub async fn print_kasbon_settlement_slip_scoped(
    ctx: &BridgeCtx<'_>,
    args: PrintKasbonSettlementArgs,
    session_token: &str,
) -> Result<PrintSalesReceiptResult, BridgeError> {
    // BRIDGE-7 closed (Option B, 2026-11-10): gate this command on
    // `receivables:view` because the slip carries customer_name,
    // customer_phone, previous_balance, amount_paid, and remaining_balance —
    // fields that disclose another customer's financial position to any
    // authenticated operator who supplies the args.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::RECEIVABLES_VIEW)
        .await?;
    ctx.resolve_scope(session_token)?;
    let terminal_id = ctx.terminal_id().await;
    let (config, store_info) = {
        let conn = ctx.resolve_store(session_token)?;
        let db = conn
            .lock()
            .map_err(|e| BridgeError::Internal(format!("locking store db: {e}")))?;
        read_receipt_config_for_scope(&db, terminal_id.as_deref())?
    };

    let printer = if let Some(target_id) = args.printer_target.as_deref() {
        match ctx.registry.printer(target_id).await {
            Some(p) => p,
            None => ctx.registry.printer("default").await.ok_or_else(|| {
                BridgeError::Invalid(format!(
                    "no printer registered for '{target_id}' or 'default'"
                ))
            })?,
        }
    } else {
        ctx.registry
            .printer("default")
            .await
            .ok_or_else(|| BridgeError::Invalid("no receipt printer registered".into()))?
    };

    let slip = receipt::KasbonSettlementReceipt {
        store: store_info,
        date: args.date,
        settlement_number: args.settlement_number,
        customer_name: args.customer_name,
        customer_phone: args.customer_phone,
        receivable_reference: args.receivable_reference,
        payment_method: args.payment_method,
        previous_balance: args.previous_balance.to_money()?,
        amount_paid: args.amount_paid.to_money()?,
        remaining_balance: args.remaining_balance.to_money()?,
        cashier_name: args.cashier_name,
        note: args.note,
    };

    let data = receipt::format_kasbon_settlement_slip(&slip, &config);
    printer.print_raw(&data).await?;

    if let Some(sink) = &ctx.emitter {
        sink.emit("receipt:printed", serde_json::json!({ "lines": 14 }));
    }

    Ok(PrintSalesReceiptResult { printed: true })
}

/// Move the preferred scanner to the front, leaving the rest in order.
///
/// A no-op when `preferred` is empty or matches nothing. `preferred` comes
/// from the terminal profile the workspace settings card writes — see
/// [`scanner_prefs`], which is what makes this reachable at all.
pub fn prefer_first(mut scanners: Vec<ScannerInfo>, preferred: &str) -> Vec<ScannerInfo> {
    if preferred.is_empty() {
        return scanners;
    }
    if let Some(pos) = scanners.iter().position(|s| s.id == preferred) {
        let chosen = scanners.remove(pos);
        scanners.insert(0, chosen);
    }
    scanners
}

/// The scanner device id and input mode the operator saved.
///
/// `set_hardware_settings_scoped` persists the terminal profile to the
/// `hardware_profiles` table and never writes the `settings` keys this
/// module used to read, so reading the keys alone meant the Device ID in
/// the workspace settings card was saved and then never consulted again —
/// [`prefer_first`] could never move anything. The profile is canonical;
/// the legacy keys cover terminals whose profile was written before it.
async fn saved_scanner_prefs(ctx: &BridgeCtx<'_>) -> Result<(String, String), BridgeError> {
    let terminal_id = ctx
        .terminal_id
        .lock()
        .await
        .clone()
        .unwrap_or_else(|| "unknown".to_string());

    let conn = ctx.db.lock().await; // guard dropped: Connection is !Send
    scanner_prefs(&conn, &terminal_id)
}

/// The saved scanner device id and input mode for `terminal_id`.
///
/// `set_hardware_settings_scoped` persists the terminal profile to the
/// `hardware_profiles` table and never writes the `settings` keys this
/// module used to read, so reading the keys alone meant the Device ID in
/// the workspace settings card was saved and then never consulted again —
/// [`prefer_first`] could never move anything. The profile is canonical;
/// the legacy keys cover terminals whose profile predates it.
///
/// Exposed as a plain DB read so the shell that has not delegated
/// `list_scanners_scoped` yet can share it instead of growing a second
/// copy of the query.
///
/// # Errors
///
/// Every failure here PROPAGATES. This used to return a bare `(String, String)`
/// and fold each of its three reads into a default — a missing profile row fell
/// through via `.ok()`, and both legacy keys via `unwrap_or_default()`. An
/// unreadable `hardware_profiles` or `settings` table therefore produced
/// `("", "")`, which is byte-identical to the answer for a terminal that has
/// never been configured: the saved Device ID stopped being fronted, and an
/// empty mode falls to the `_ => ids` arm of [`ids_for_mode`], so a
/// `keyboard`-wedge terminal would silently open COM ports and a serial-only one
/// would be handed a HID device. `None` from the profile lookup is the ONE
/// legitimate absence (no row yet) and still falls through to the legacy keys.
pub fn scanner_prefs(
    conn: &rusqlite::Connection,
    terminal_id: &str,
) -> Result<(String, String), BridgeError> {
    let from_profile = conn
        .query_row(
            "SELECT profile_json FROM hardware_profiles WHERE terminal_id = ?1",
            rusqlite::params![&terminal_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(BridgeError::from)?;

    if let Some(json) = from_profile {
        // A stored profile that does not parse is corruption, not an absence:
        // falling through would silently ignore a configuration the operator
        // did save.
        let profile: TerminalProfile = serde_json::from_str(&json).map_err(|e| {
            BridgeError::Internal(format!(
                "terminal profile for '{terminal_id}' is not readable: {e}"
            ))
        })?;
        return Ok((profile.scanner_device_id, profile.scanner_input_mode));
    }

    Ok((
        Settings::get_scanner_device_id(conn)?,
        Settings::get_scanner_input_mode(conn)?,
    ))
}

/// Which registered scanners the saved input mode allows.
///
/// The workspace settings card offers `keyboard` (wedge), `serial` and
/// `auto`, and nothing read it, so a keyboard-wedge terminal opened COM
/// ports anyway. In `keyboard` mode the scanner types into the focused
/// field and sends Enter, so HAL must start nothing at all; a serial-only
/// terminal should not be handed a HID device either.
///
/// Takes and returns plain ids so a shell that declares its own
/// `ScannerInfo` — both shells do, and the tablet has not delegated this
/// command yet — can share the rule without a conversion.
pub fn ids_for_mode(ids: Vec<String>, mode: &str) -> Vec<String> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "keyboard" | "none" | "disabled" => Vec::new(),
        "serial" => ids
            .into_iter()
            .filter(|id| id.starts_with("scanner:serial:") || id.starts_with("scanner:bt:"))
            .collect(),
        _ => ids,
    }
}

/// List all registered barcode scanners (scoped), preference-ordered.
///
/// `useBarcodeScanner.ts` auto-detects by taking element 0 and never asks
/// the operator, so two things decide what the register actually uses: the
/// saved `scanner_device_id` is fronted, and the rest are ordered by
/// device family (`scanner_ids_ranked`) so a bare COM port cannot outrank a
/// real HID scanner. The saved input mode can veto the list entirely — see
/// [`ids_for_mode`].
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `sales:process` or
/// `inventory:view`; [`BridgeError::Core`] when the saved scanner setting
/// cannot be read.
pub async fn list_scanners_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<ScannerInfo>, BridgeError> {
    // BRIDGE-7 slice A: checkout scanning rides `sales:process`,
    // warehouse scanning rides `inventory:view`. Either lists.
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::INVENTORY_VIEW)
            .await?;
    }
    ctx.resolve_scope(session_token)?;
    let ids = ctx.registry.scanner_ids_ranked().await;
    let (preferred, mode) = saved_scanner_prefs(ctx).await?;
    Ok(prefer_first(
        ids_for_mode(ids, &mode)
            .into_iter()
            .map(|id| ScannerInfo { id })
            .collect(),
        &preferred,
    ))
}

/// Start a barcode scanner (scoped).
///
/// Takes over the shell's scanner lifecycle: any running scanner is cancelled
/// first, the driver is resolved from the registry, and a poll task is spawned
/// that broadcasts `barcode:scanned` / `barcode:error` through the injected
/// [`EventSink`](crate::ctx::EventSink). The cancel handle is stored in
/// [`BridgeCtx::scanner_cancel`](crate::ctx::BridgeCtx::scanner_cancel) for [`stop_scanner_scoped`].
///
/// A connect failure is retried with backoff rather than ending the task,
/// and a `NotFound` failure — no scanner reachable — is logged, not
/// emitted: the register works without a scanner and there is nothing the
/// operator can do about a port that refuses to open.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `sales:process` or
/// `inventory:view`; [`BridgeError::Invalid`] when no scanner is
/// registered under `scanner_id`;
/// [`BridgeError::Internal`]`("AppHandle unavailable")` when no event sink is
/// configured (the headless case — the shell could not emit scan events, so
/// starting a scanner would be silent).
pub async fn start_scanner_scoped(
    ctx: &BridgeCtx<'_>,
    scanner_id: &str,
    session_token: &str,
) -> Result<(), BridgeError> {
    // BRIDGE-7 slice A: same scanner gate as `list_scanners_scoped`
    // (`sales:process` or `inventory:view`), checked before the running
    // scanner is cancelled so a denied start disturbs nothing.
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::INVENTORY_VIEW)
            .await?;
    }
    ctx.resolve_scope(session_token)?;
    {
        let mut cancel = ctx.scanner_cancel.lock().await;
        if let Some(sender) = cancel.take() {
            let _ = sender.send(());
        }
    }
    let driver: Arc<dyn BarcodeScanner> =
        ctx.registry.scanner(scanner_id).await.ok_or_else(|| {
            BridgeError::Invalid(format!("no scanner registered as '{scanner_id}'"))
        })?;
    let sink = ctx
        .emitter
        .clone()
        .ok_or_else(|| BridgeError::Internal("AppHandle unavailable".into()))?;
    let scanner_id = scanner_id.to_string();
    let (tx, mut rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        // Connect with bounded retries. A scanner plugged in after this
        // screen mounted — or one whose Bluetooth link is not up yet — used
        // to fail once and stay dead until the operator navigated away and
        // back. Every wait is cancellable, so stopping the scanner does not
        // have to outlast the backoff.
        const FIRST_BACKOFF_MS: u64 = 1_000;
        const MAX_BACKOFF_MS: u64 = 30_000;
        let mut backoff_ms = FIRST_BACKOFF_MS;

        let mut scanner = loop {
            tokio::select! {
                _ = &mut rx => {
                    tracing::info!(scanner = %scanner_id, "barcode scanner stopped before connecting");
                    return;
                }
                result = driver.connect() => {
                    match result {
                        Ok(s) => break s,
                        Err(e) => {
                            // "No scanner reachable" is a state, not a
                            // fault: the register sells without one, and a
                            // cashier cannot act on a COM port that would
                            // not open. This is the same rule the weight
                            // scale already follows — an absent scale
                            // resolves to Ok(None) rather than an error.
                            // Anything else still reaches the UI.
                            if e.kind() == HalErrorKind::NotFound {
                                tracing::warn!(
                                    scanner = %scanner_id, error = %e,
                                    "scanner not reachable, retrying"
                                );
                            } else {
                                tracing::error!(scanner = %scanner_id, error = %e, "scanner connect failed");
                                sink.emit(
                                    "barcode:error",
                                    serde_json::json!({ "error": e.to_string() }),
                                );
                            }

                            tokio::select! {
                                _ = &mut rx => return,
                                _ = tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)) => {}
                            }
                            backoff_ms = (backoff_ms * 2).min(MAX_BACKOFF_MS);
                        }
                    }
                }
            }
        };
        tracing::info!(scanner = %scanner_id, "barcode scanner started");
        loop {
            tokio::select! {
                _ = &mut rx => {
                    tracing::info!(scanner = %scanner_id, "barcode scanner stopped");
                    break;
                }
                result = scanner.poll(300) => {
                    match result {
                        Ok(Some(barcode)) => {
                            let payload = serde_json::json!({
                                "code": barcode.code,
                                "symbology": format!("{:?}", barcode.symbology),
                            });
                            sink.emit("barcode:scanned", payload);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            tracing::warn!(scanner = %scanner_id, error = %e, "scanner poll error");
                            sink.emit("barcode:error", serde_json::json!({ "error": e.to_string() }));
                            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        }
                    }
                }
            }
        }
    });
    ctx.scanner_cancel.lock().await.replace(tx);
    Ok(())
}

/// Stop the active barcode scanner (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `sales:process` or
/// `inventory:view`.
pub async fn stop_scanner_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<(), BridgeError> {
    // BRIDGE-7 slice A: same scanner gate as `list_scanners_scoped`
    // (`sales:process` or `inventory:view`), checked before the cancel
    // slot is touched so a denied stop leaves the scanner running.
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::INVENTORY_VIEW)
            .await?;
    }
    ctx.resolve_scope(session_token)?;
    let mut cancel = ctx.scanner_cancel.lock().await;
    if let Some(sender) = cancel.take() {
        let _ = sender.send(());
    }
    Ok(())
}

/// List all registered customer displays (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for an unknown or expired token;
/// [`BridgeError::PermissionDenied`] without `sales:process`.
pub async fn list_displays_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<String>, BridgeError> {
    // BRIDGE-7 slice A: the pole display is part of the checkout
    // surface, so listing it rides `sales:process`.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_PROCESS)
        .await?;
    ctx.resolve_scope(session_token)?;
    Ok(ctx.registry.display_ids().await)
}

/// Show content on a customer-facing pole display (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`]; [`BridgeError::PermissionDenied`]
/// without `sales:process`; [`BridgeError::Invalid`] when no display is
/// registered under the id, and HAL errors surfacing as the hardware
/// mirror of the shell's mapping.
pub async fn display_show_scoped(
    ctx: &BridgeCtx<'_>,
    args: DisplayShowArgs,
    session_token: &str,
) -> Result<(), BridgeError> {
    // BRIDGE-7 slice A: caller-supplied lines on the customer display
    // ride the checkout grant, `sales:process`.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_PROCESS)
        .await?;
    ctx.resolve_scope(session_token)?;
    let display = ctx
        .registry
        .display(&args.display_id)
        .await
        .ok_or_else(|| {
            BridgeError::Invalid(format!("no display registered as '{}'", args.display_id))
        })?;
    let content = DisplayContent {
        line1: args.line1,
        line2: args.line2,
    };
    // `connect` returns the connected instance: show on THAT, not on the
    // registered original. A driver whose connected handle is a distinct
    // object (the trait contract, and how the scanner door already treats
    // its connect) would otherwise be shown content on an unconnected
    // handle while the live connection is dropped unused.
    let connected = display.connect().await?;
    connected.show(&content).await?;
    Ok(())
}

/// Discover all connected USB hardware devices (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`]; [`BridgeError::PermissionDenied`]
/// without `sales:process` or `settings:read`; [`BridgeError::Internal`]
/// when the USB probe itself fails (message text verbatim from the shell).
pub async fn discover_hardware_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<UsbDeviceInfo>, BridgeError> {
    // BRIDGE-7 slice A: discovery serves checkout device checks
    // (`sales:process`) and the settings hardware card
    // (`settings:read`). Either discovers.
    let session = ctx.resolve_session(session_token)?;
    if ctx
        .require_session_permission(&session, permissions::SALES_PROCESS)
        .await
        .is_err()
    {
        ctx.require_session_permission(&session, permissions::SETTINGS_READ)
            .await?;
    }
    ctx.resolve_scope(session_token)?;
    map_discovery(probe_all())
}

/// Map a USB probe outcome onto the discovery door's result.
///
/// Split out because `probe_all` folds enumeration failure into an empty
/// list today, so its `Err` arm is unreachable through the door; the
/// mapping itself (a probe failure is an `Internal` naming discovery,
/// never a silently empty device list) is still the contract a future
/// fallible probe must keep.
fn map_discovery(
    probed: Result<Vec<UsbDeviceInfo>, kasirmu_hal::HalError>,
) -> Result<Vec<UsbDeviceInfo>, BridgeError> {
    match probed {
        Ok(devices) => Ok(devices),
        Err(e) => Err(BridgeError::Internal(format!(
            "hardware discovery failed: {e}"
        ))),
    }
}

/// Clear a customer-facing pole display (scoped).
///
/// # Errors
///
/// [`BridgeError::InvalidSession`]; [`BridgeError::PermissionDenied`]
/// without `sales:process`; [`BridgeError::Invalid`] when no display is
/// registered under the id, and HAL errors surfacing as the hardware
/// mirror of the shell's mapping.
pub async fn display_clear_scoped(
    ctx: &BridgeCtx<'_>,
    display_id: &str,
    session_token: &str,
) -> Result<(), BridgeError> {
    // BRIDGE-7 slice A: clearing the customer display rides the
    // checkout grant, `sales:process`, like `display_show_scoped`.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_PROCESS)
        .await?;
    ctx.resolve_scope(session_token)?;
    let display =
        ctx.registry.display(display_id).await.ok_or_else(|| {
            BridgeError::Invalid(format!("no display registered as '{display_id}'"))
        })?;
    // Connect first, exactly as `display_show_scoped` does: a clear issued
    // before any show (fresh boot, display never connected) must open the
    // device rather than fail "not connected" on the registered original,
    // and the clear lands on the connected instance `connect` returns.
    let connected = display.connect().await?;
    connected.clear().await?;
    Ok(())
}

#[cfg(test)]
#[path = "hardware_tests.rs"]
mod hardware_tests;
