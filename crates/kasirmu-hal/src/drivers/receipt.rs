/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice B: receipt deep read)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: HAL-1 FIXED 31-08-26 — layout padding/centering counted UTF-8 bytes (str::len()) where the column formatter counts characters, so multi-byte text stole padding from its own column. The original INFO severity understated this: currency_symbol returns € £ ¥ ₱ ฿ ₩ (2-3 bytes each), so EVERY price column shifted on EUR/GBP/JPY/PHP/THB/KRW receipts — not just Unicode store/product names as first recorded. All 8 sites now route through escpos::cell_width, and truncate() takes max-1 chars (inherently boundary-safe, replacing the old char_indices byte-slicing). East-Asian double-width remains unmodelled — needs a unicode-width dep, out of scope for Latin-script receipts. Otherwise exemplary: Money/format_minor delegation, documented PaperWidth/DecimalSeparator, per-store ReceiptConfig from settings, Indonesian NPWP/tax-id footer support, payment-link QR config hook
next: none | perf: N/A
*/
//! Receipt data types and ESC/POS formatting.
//!
//! Defines structured receipt models (`SalesReceipt`) and the
//! `format_sales_receipt` function that produces a ready-to-print
//! byte buffer. Display options are controlled through `ReceiptConfig`.
//!
//! # Layout (80 mm / 48 characters)
//!
//! ```text
//! ┌───────────────────────────────────────────────┐
//! │               STORE NAME                │
//! │             123 Main Street              │
//! ├───────────────────────────────────────────────┤
//! │ 01 Jan 2026           #REC-001         │
//! ├───────────────────────────────────────────────┤
//! │ Item                   Qty  Price  Total│
//! │ Milk 2%                  1  $3.50   $3.50│
//! │ Bread White              2  $2.00   $4.00│
//! ├───────────────────────────────────────────────┤
//! │ SUBTOTAL:                      $12.00│
//! │ TAX:                            $1.20│
//! ├───────────────────────────────────────────────┤
//! │ TOTAL:                        $13.20│
//! │                                       │
//! │ CASH:                          $20.00│
//! │ CHANGE:                         $6.80│
//! ├───────────────────────────────────────────────┤
//! │        Thanks for shopping!             │
//! └───────────────────────────────────────────────┘
//! ```

use kasirmu_core::{Money, format_minor};

use super::escpos::{self, cell_width};

// ── Input bounds (RECEIPT-BOUNDS) ────────────────────────
//
// Receipt fields cross trust boundaries: product names and notes arrive
// via sync/import, store text via settings, and the whole document via
// IPC. Nothing bounded them before the builder ran, so a crafted receipt
// (100k items, a megabyte note) allocated and printed ~10 MB before the
// printer layer's `MAX_PRINT_PAYLOAD_BYTES` refusal ever saw it — and a
// long unbroken word in the wrapped note recursed `wrap_text` into a
// stack-overflow abort. The caps below are checked at every formatter
// entry, before any building. They are deliberately far above any real
// sale (2_000 items is already metres of paper) so a legitimate receipt
// prints byte-identically; only crafted input meets them.
//
// Oversize input is refused whole with a short refusal slip rather than
// truncated: a truncated item list would print a TOTAL the visible
// lines do not reach, and these formatters return `Vec<u8>` — there is
// no error channel to refuse through, and an empty buffer would let the
// caller report a print that never happened. The slip is the honest
// paper record, the same reasoning that refuses an over-long barcode
// whole in `escpos::barcode` instead of printing a wrong code.

/// Most line items one receipt may carry.
pub const MAX_RECEIPT_ITEMS: usize = 2_000;
/// Most payment rows one receipt may carry.
pub const MAX_RECEIPT_PAYMENTS: usize = 256;
/// Most bytes in any single text field (name, note, footer, template…).
pub const MAX_RECEIPT_FIELD_BYTES: usize = 4_096;
/// Most bytes across all text fields of one document combined. This is
/// the cap that binds many individually-legal fields (e.g. hundreds of
/// 4 KiB notes) whose printed output would still be unbounded.
pub const MAX_RECEIPT_INPUT_BYTES: usize = 256 * 1024;
/// Most printed lines one document may estimate to before building.
pub const MAX_RECEIPT_OUTPUT_LINES: usize = 10_000;
/// Most output bytes one document may estimate to before building —
/// well under the printer layer's 4 MiB `MAX_PRINT_PAYLOAD_BYTES`, which
/// remains the backstop for raw payloads this module never built.
pub const MAX_RECEIPT_OUTPUT_BYTES: usize = 1024 * 1024;

/// Largest QR payload `escpos::qr_code` can store (its u16 store length
/// caps data at 65_532 bytes). Substitution is estimated against this
/// before the substituted string is built.
const MAX_QR_PAYLOAD_BYTES: usize = 65_532;

// ── Paper width ──────────────────────────────────────────

/// Thermal paper width presets.
#[derive(Debug, Clone, Copy)]
pub enum PaperWidth {
    /// ~58 mm paper (~32 monospace characters).
    Narrow,
    /// ~80 mm paper (~48 monospace characters).
    Standard,
}

impl PaperWidth {
    /// Maximum number of ASCII characters per line.
    #[must_use]
    pub fn chars(self) -> usize {
        match self {
            Self::Narrow => 32,
            Self::Standard => 48,
        }
    }
}

// ── Decimal separator ────────────────────────────────────

/// How fractional amounts are displayed on receipts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecimalSeparator {
    /// Period separator: `12.50`
    Dot,
    /// Comma separator: `12,50`
    Comma,
    /// No fractional digits: `12`
    None,
}

/// Digit-grouping style for the integer part of an amount.
///
/// D6: the renderer had **no grouping at all**, so an Indonesian receipt printed
/// `Rp15000` while the on-screen preview — which groups through
/// `Intl.NumberFormat('id-ID')` — showed `Rp 15.000`. In the primary market that
/// is the receipt handed to every customer, and the grouping is the whole reason
/// separators exist: `Rp15000` is hard to read at a glance.
///
/// `None` is the DEFAULT so that introducing this cannot silently restyle the
/// receipts of every store that never asked for grouping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThousandSeparator {
    /// No grouping: `1500000` — the pre-existing behaviour.
    None,
    /// Period between groups: `1.500.000` (Indonesian).
    Dot,
    /// Comma between groups: `1,500,000` (English).
    Comma,
    /// Space between groups: `1 500 000` (SI / French).
    Space,
}

impl ThousandSeparator {
    /// Parse the stored `currency.thousands_separator` vocabulary.
    ///
    /// The setting's own values are `"comma"` | `"dot"` | `"space"` | `"none"`
    /// (`platform/core/src/settings/typed.rs:786`). Anything unrecognised is
    /// treated as `None` rather than guessed at, so a hand-edited value can only
    /// ever lose grouping — never invent it.
    #[must_use]
    pub fn from_setting(value: &str) -> Self {
        match value {
            "dot" => Self::Dot,
            "comma" => Self::Comma,
            "space" => Self::Space,
            _ => Self::None,
        }
    }

    /// The character inserted between groups, or `None` for no grouping.
    fn separator(self) -> Option<char> {
        match self {
            Self::None => None,
            Self::Dot => Some('.'),
            Self::Comma => Some(','),
            Self::Space => Some(' '),
        }
    }
}

/// Group the integer part of `digits` in threes from the right.
///
/// `digits` is the MAJOR part only — the caller splits at the decimal point
/// first, so the fraction is never touched. A part of three digits or fewer comes
/// back unchanged, which is what keeps `800` printing as `800` and not `0.800`.
fn group_thousands(digits: &str, separator: char) -> String {
    let len = digits.len();
    if len <= 3 {
        return digits.to_owned();
    }
    // Reserve for the separators so the final allocation happens once.
    let groups = len.div_ceil(3);
    let mut out = String::with_capacity(len + groups.saturating_sub(1));
    let first = len % 3;
    // A length that is an exact multiple of three has no short leading group:
    // 123456 -> "123,456", not ",123456".
    let head = if first == 0 { 3 } else { first };
    out.push_str(&digits[..head]);
    let mut i = head;
    while i < len {
        out.push(separator);
        out.push_str(&digits[i..i + 3]);
        i += 3;
    }
    out
}

impl DecimalSeparator {
    /// Which exponent to use when formatting. `None` means truncate
    /// fractional digits entirely.
    ///
    /// Note: the ESC/POS formatter now delegates exponent handling to
    /// `foundation::format_minor`; this method remains as the
    /// config-level API for the truncate-vs-keep decision.
    #[must_use]
    pub fn effective_exponent(self, raw: u32) -> Option<usize> {
        match self {
            Self::Dot | Self::Comma => Some(raw as usize),
            Self::None => None,
        }
    }
}

// ── Receipt display configuration ───────────────────────

/// Per-store display options for receipts. Stored in the
/// `settings` table and loaded before each print.
#[derive(Debug, Clone)]
pub struct ReceiptConfig {
    /// Paper width — controls line length.
    pub paper_width: PaperWidth,
    /// Whether to prefix amounts with the currency symbol (e.g. `"$"`).
    pub show_currency: bool,
    /// Decimal separator style.
    pub decimal_separator: DecimalSeparator,
    /// Whether to print a tax line.
    pub show_tax: bool,
    /// Optional footer text (centered at the bottom).
    pub footer: Option<String>,
    /// Whether to print the table number line.
    pub show_table_number: bool,
    /// Whether to print a barcode (receipt number) at the bottom.
    pub barcode_enabled: bool,
    /// Digit grouping for the integer part of every amount. Defaults to
    /// `ThousandSeparator::None` — the ungrouped behaviour every receipt had
    /// before D6 was closed, so no store is restyled by this field's arrival.
    pub grouping: ThousandSeparator,
    /// Optional payment link template. If set, a QR code is printed
    /// below the barcode. Use `{receipt}` and `{amount}` as placeholders.
    /// Example: `"https://pay.example.com/{receipt}"`
    pub payment_link_template: Option<String>,
}

impl Default for ReceiptConfig {
    fn default() -> Self {
        Self {
            paper_width: PaperWidth::Standard,
            show_currency: false,
            decimal_separator: DecimalSeparator::Dot,
            show_tax: true,
            footer: None,
            show_table_number: false,
            barcode_enabled: false,
            grouping: ThousandSeparator::None,
            payment_link_template: None,
        }
    }
}

// ── Store info ───────────────────────────────────────────

/// Store information printed at the top of every receipt.
#[derive(Debug, Clone)]
pub struct StoreInfo {
    /// Store display name.
    pub name: String,
    /// Street address line(s), joined with ` / `.
    pub address: String,
    /// Optional tax registration number.
    pub tax_id: Option<String>,
    /// Optional tax registration label (e.g. "NPWP", "GST Reg No", "Tax ID").
    pub tax_id_label: Option<String>,
}

// ── Line item ────────────────────────────────────────────

/// A single product line on a receipt.
#[derive(Debug, Clone)]
pub struct LineItem {
    /// Product display name.
    pub name: String,
    /// Quantity purchased.
    pub quantity: u32,
    /// Price per unit.
    pub unit_price: Money,
    /// Quantity × unit price.
    pub total_price: Money,
    /// Tax amount for this line (None if tax is not itemised).
    pub tax_amount: Option<Money>,
    /// Optional menu order note (e.g. "pedas", "less ice").
    pub note: Option<String>,
}

// ── Payment info ─────────────────────────────────────────

/// A payment applied to the receipt.
#[derive(Debug, Clone)]
pub struct PaymentInfo {
    /// Payment method label (e.g. `"CASH"`, `"CARD"`, `"QRIS"`).
    pub method: String,
    /// Amount tendered.
    pub amount: Money,
    /// Change returned, if applicable.
    pub change: Option<Money>,
    /// Optional authorization or gateway reference (e.g. approval code, RRN).
    pub reference: Option<String>,
    /// Optional masked card number or card last four digits (e.g. `"1234"`).
    pub card_last_four: Option<String>,
}

impl PaymentInfo {
    /// Create a standard cash or simple payment info without card reference.
    #[must_use]
    pub fn new(method: impl Into<String>, amount: Money, change: Option<Money>) -> Self {
        Self {
            method: method.into(),
            amount,
            change,
            reference: None,
            card_last_four: None,
        }
    }

    /// Add card authorization and last four digits details.
    #[must_use]
    pub fn with_card_details(
        mut self,
        reference: Option<String>,
        card_last_four: Option<String>,
    ) -> Self {
        self.reference = reference;
        self.card_last_four = card_last_four;
        self
    }
}

// ── Sales receipt ────────────────────────────────────────

/// Credit terms and customer debt info printed on trade credit / pay_later receipts.
#[derive(Debug, Clone)]
pub struct CreditTermsInfo {
    /// Customer display name.
    pub customer_name: String,
    /// Customer phone or contact if available.
    pub customer_phone: Option<String>,
    /// Due date string (e.g. "2026-11-20" or localised).
    pub due_date: Option<String>,
    /// Previous outstanding debt or new total balance after this sale.
    pub outstanding_balance: Option<Money>,
}

/// A complete sales receipt ready to format and print.
///
/// Display formatting (currency prefix, decimal separator, etc.)
/// is handled by [`ReceiptConfig`] passed to [`format_sales_receipt`].
#[derive(Debug, Clone)]
pub struct SalesReceipt {
    /// Store identity printed at the top.
    pub store: StoreInfo,
    /// Transaction date string (already localised).
    pub date: String,
    /// Sequential receipt / invoice number.
    pub receipt_number: String,
    /// Optional table number (printed after date line).
    pub table_number: Option<String>,
    /// Optional customer display name.
    pub customer_name: Option<String>,
    /// Purchased line items.
    pub items: Vec<LineItem>,
    /// Subtotal before tax.
    pub subtotal: Money,
    /// Discount granted on the sale (None => no discount line).
    ///
    /// `RECEIPT-PAPER-DISCOUNT-FIELD-ABSENT-01`: the on-screen receipt and the
    /// bill carried this row from round 66, the paper did not — so a discounted
    /// sale handed the customer a slip whose SUBTOTAL was larger than its TOTAL
    /// with the difference unprinted. Recovered by subtraction on the caller's
    /// side, never by re-rounding the percentage.
    pub discount: Option<Money>,
    /// Service charge added on top of the discounted, taxed amount.
    pub service_charge: Option<Money>,
    /// Tip added on top of the discounted, taxed amount.
    pub tip: Option<Money>,
    /// Tax amount (None => no tax line).
    pub tax: Option<Money>,
    /// Grand total (subtotal + tax).
    pub total: Money,
    /// Payments tendered.
    pub payments: Vec<PaymentInfo>,
    /// Amount still owed after the tendered total (an under-total tender).
    ///
    /// `RECEIPT-UNVERIFIED-PAYMENTS-01`: without this, a 47 000 bill tendered
    /// with 40 000 printed a paid-looking receipt (`TOTAL 47 000` / `CASH
    /// 40 000`) with no marker distinguishing it from a settled sale. Printed
    /// as an explicit `BALANCE DUE:` line right after the payment lines.
    pub balance_due: Option<Money>,
    /// Optional credit terms / customer debt info (for pay_later credit sales).
    pub credit_terms: Option<CreditTermsInfo>,
    /// Optional 17-digit DJP Faktur Pajak string (e-Faktur Coretax PER-11/PJ/2025).
    pub faktur_pajak: Option<String>,
    /// What kind of document this is: "receipt", "invoice", "kitchen", "kot", "bar".
    ///
    /// KITCHEN-CHIT-PRINTS-ZERO-PRICES-01 (round 98): the shells already read this
    /// to choose the kitchen/bar printer, but it never reached the formatter, so a
    /// chit - which the UI deliberately prices at zero because a kitchen ticket is
    /// not a bill - printed `2x @ Rp 0` under every line and closed with
    /// `SUBTOTAL: Rp 0` / `TOTAL: Rp 0`. A kitchen/bar document now prints
    /// quantities and notes only, with no money column and no totals.
    pub document_kind: Option<String>,
    /// Localized stamp printed on a reprint copy (`REPRINT` / `CETAK ULANG`),
    /// resolved by the caller — the formatter has no locale.
    ///
    /// REPRINT-FABRICATES-TENDER-01 / ADR-74 D2: every reprint carries the
    /// stamp so a copy can never pass for the original. `None` on an
    /// original checkout receipt.
    pub reprint_stamp: Option<String>,
    /// Localized line printed instead of tender rows when a reprint cannot
    /// prove the recorded breakdown (split / pay_later / legacy null
    /// method): `payments` is empty and this says why, rather than one
    /// fabricated full-total tender. Word-wrapped to the paper width.
    pub tenders_unavailable_note: Option<String>,
}

// ── Helpers ──────────────────────────────────────────────

/// The trimmed value of an optional display field, or `None` when it is
/// absent OR blank.
///
/// HAL-2: a settings row saved blank arrives as `Some("")` / `Some("   ")`,
/// not `None`, and every `if let Some(..)` below used to print it — a
/// `NPWP: ` header line, a right-aligned `Table: `, `Customer: `, a footer
/// separator over an empty line, a QR code encoding spaces. Blank and
/// absent are the same fact about a store, so they print the same receipt;
/// a padded real value prints trimmed.
fn present(value: Option<&String>) -> Option<&str> {
    value.map(|v| v.trim()).filter(|v| !v.is_empty())
}

/// Whether this document is a production ticket (kitchen / bar / KOT) rather than a
/// customer-facing bill.
///
/// KITCHEN-CHIT-PRINTS-ZERO-PRICES-01: the UI builds these with every price at zero
/// on purpose, so printing the money columns states a falsehood rather than an
/// omission. Matched case-insensitively because the kind crosses an IPC boundary as
/// free text.
fn is_production_ticket(kind: Option<&str>) -> bool {
    matches!(
        kind.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("kitchen" | "kot" | "bar")
    )
}

/// Format a `Money` value according to display config.
///
/// The decimal math — exponent lookup, major/fraction split, sign and
/// zero-padding — is delegated to `foundation::format_minor`, which
/// renders the signed decimal with a `.` separator and the currency's
/// canonical exponent (e.g. `"15.50"`, `"-0.012"`, or `"4450000"` for
/// Round a major-unit digit string up by one, carrying through nines.
///
/// Used when a receipt prints without a decimal separator and the hidden fraction
/// is at least half a unit: the digit string is incremented rather than truncating
/// the amount downward.
fn increment_decimal_string(major: &str) -> String {
    let mut digits: Vec<u8> = major.bytes().collect();
    let mut index = digits.len();
    while index > 0 {
        index -= 1;
        if digits[index] == b'9' {
            digits[index] = b'0';
        } else {
            digits[index] += 1;
            return String::from_utf8(digits).unwrap_or_default();
        }
    }
    let mut out = String::with_capacity(digits.len() + 1);
    out.push('1');
    out.push_str(&String::from_utf8(digits).unwrap_or_default());
    out
}

/// exp-0 IDR). This wrapper only applies the receipt-specific display
/// config: the currency prefix and the decimal separator style.
fn format_money(m: &Money, config: &ReceiptConfig) -> String {
    let raw = format_minor(m.minor_units, m.currency);
    let (sign, digits) = match raw.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", raw.as_str()),
    };
    // exp-0 currencies (IDR/JPY/KRW/…) have no fractional minor unit, so
    // `digits` may be a bare major part with nothing after the dot.
    let (major, frac) = digits
        .split_once('.')
        .map_or((digits, None), |(maj, fr)| (maj, Some(fr)));

    let prefix = if config.show_currency {
        currency_symbol(&m.currency)
    } else {
        ""
    };

    // D6: group the MAJOR part before the decimal is attached, so the fraction can
    // never be split by a separator. Ungrouped (`None`) is the default and
    // returns `major` untouched, which is why this cannot restyle an existing
    // store's receipts.
    //
    // HAL-2: this grouped copy is only for the decimal arms below. The
    // no-separator arm must round the UNGROUPED digits and group afterwards:
    // incrementing the grouped string carried through the separator itself
    // (USD 1999.50, comma grouping, printed "1-,000" — the comma incremented
    // to '-'), and the round-down arm re-grouped an already grouped string
    // into "1,,999".
    let grouped_major = match config.grouping.separator() {
        Some(sep) => group_thousands(major, sep),
        None => major.to_owned(),
    };

    // No separator: the fraction is hidden, so print the NEAREST whole amount.
    //
    // Truncating it (`"12"` for USD 12.99) made every printed line read low while the
    // printed total was truncated by the same rule, so the lines stopped summing to
    // the total — a receipt whose arithmetic does not check out
    // (`RECEIPT-NO-SEPARATOR-TRUNCATES-EACH-FIELD-01`).
    if config.decimal_separator == DecimalSeparator::None
        && let Some(fr) = frac
    {
        // Truncating the fraction printed USD 12.99 as "12" on every line and the
        // total by the same rule, so the visible lines stopped summing to the
        // visible total (`RECEIPT-NO-SEPARATOR-TRUNCATES-EACH-FIELD-01`). Round
        // half-up instead: the nearest whole amount is the honest one.
        let round_up = fr.as_bytes().first().is_some_and(|d| *d >= b'5');
        let rounded = if round_up {
            increment_decimal_string(major)
        } else {
            major.to_owned()
        };
        let digits = match config.grouping.separator() {
            Some(sep) => group_thousands(&rounded, sep),
            None => rounded,
        };
        return format!("{sign}{prefix}{digits}");
    }

    match (config.decimal_separator, frac) {
        (DecimalSeparator::Comma, Some(fr)) => format!("{sign}{prefix}{grouped_major},{fr}"),
        (DecimalSeparator::Dot, Some(fr)) => format!("{sign}{prefix}{grouped_major}.{fr}"),
        // An exp-0 currency with nothing after the dot.
        (_, _) => format!("{sign}{prefix}{grouped_major}"),
    }
}

/// Best-effort currency symbol for the given ISO-4217 code.
///
/// Falls back to the code itself if no common symbol is known — which is why
/// the return borrows from `currency` instead of being `&'static str`.
///
/// RCP-01: the fallback arm used to return `"$"` while this very doc comment
/// promised the code, so a store selling in CHF, INR, CNY, SAR, SEK or any
/// other code outside the table below printed a dollar sign in front of its
/// amounts. The receipt is the document the customer keeps, and it named the
/// wrong currency on every line. Only the arm disagreed with the promise; the
/// table itself was right.
fn currency_symbol(currency: &kasirmu_core::Currency) -> &str {
    // Invalid UTF-8 cannot happen for a `Currency` built through `FromStr`,
    // which admits only ASCII letters; the empty fallback keeps this total
    // without inventing a symbol.
    let code = std::str::from_utf8(&currency.0).unwrap_or("");
    match code {
        "USD" | "SGD" | "HKD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "¥",
        "IDR" => "Rp",
        "MYR" => "RM",
        "PHP" => "₱",
        "THB" => "฿",
        "KRW" => "₩",
        "BRL" => "R$",
        _ => code,
    }
}

/// Truncate a string to at most `max` character cells, appending `…` if cut.
///
/// Taking `max - 1` *characters* rather than slicing bytes is inherently
/// UTF-8 boundary-safe, so a multi-byte name like "café" can never be split
/// mid-codepoint.
fn truncate(s: &str, max: usize) -> String {
    if cell_width(s) <= max {
        s.to_owned()
    } else if max > 1 {
        let kept: String = s.chars().take(max - 1).collect();
        format!("{kept}…")
    } else if max == 1 {
        "…".to_owned()
    } else {
        // Zero cells of budget (wide money columns can squeeze the name
        // column to nothing) means no text, not a one-cell ellipsis.
        String::default()
    }
}

/// Word-wrap a statement line to at most `width` cells per line.
///
/// The tenders-unavailable note is a sentence, not a label: on 32-cell
/// narrow paper both shipped locales exceed one line, and truncating it
/// would cut the very words that make the copy honest. A single word
/// longer than the page is hard-split by characters (UTF-8 safe, like
/// [`truncate`]).
fn wrap_text(s: &str, width: usize) -> Vec<String> {
    // Iterative, and linear: the previous version recursed once per
    // hard-split chunk and copied the whole remainder into a fresh
    // `String` at every level, so a long unbroken word (a crafted note
    // arriving via sync/import) was a stack-overflow abort plus
    // quadratic copying (RECEIPT-BOUNDS). Here the remainder stays a
    // borrowed slice and its cell count is tracked, never rescanned.
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::default();
    let mut current_width = 0usize;
    for word in s.split_whitespace() {
        let word_width = cell_width(word);
        if !current.is_empty() && current_width + 1 + word_width > width {
            lines.push(std::mem::take(&mut current));
            current_width = 0;
        }
        if word_width <= width {
            if !current.is_empty() {
                current.push(' ');
                current_width += 1;
            }
            current.push_str(word);
            current_width += word_width;
            continue;
        }
        // One word wider than the page (current is empty here: a word
        // this wide never fits beside anything). Emit full-width chunks
        // until the remainder fits; the remainder stands on its own
        // line, exactly as the recursive version left it.
        let mut rest = word;
        let mut rest_width = word_width;
        while rest_width > width {
            // Byte index just past the `width`-th character: scanning
            // `width` chars per chunk keeps the whole split linear and
            // UTF-8 boundary-safe.
            let split = rest
                .char_indices()
                .nth(width)
                .map_or(rest.len(), |(index, _)| index);
            lines.push(rest[..split].to_owned());
            rest = &rest[split..];
            rest_width -= width;
        }
        if !rest.is_empty() {
            lines.push(rest.to_owned());
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

// ── Builder ──────────────────────────────────────────────

/// Internal builder that accumulates ESC/POS bytes.
struct ReceiptBuilder {
    buf: Vec<u8>,
    width: usize,
}

/// Write user-supplied text, dropping control characters.
///
/// Every ESC/POS command this module emits starts with `0x1B` or `0x1D`, and those
/// bytes are legal inside a UTF-8 string a caller hands in — a product named
/// `Tea\x1d\x56\x00` used to be copied verbatim (`RECEIPT-USER-TEXT-INJECTS-
/// ESC/POS-01`), i.e. a name in the catalogue could cut the paper, open the
/// cash drawer or switch the alignment mid-receipt. Commands reach the buffer
/// through their own `extend_from_slice` calls, never through here, so filtering
/// control characters cannot break formatting.
fn write_text(buf: &mut Vec<u8>, s: &str) {
    for c in s.chars() {
        if !c.is_control() {
            let mut tmp = [0u8; 4];
            buf.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
        }
    }
}

impl ReceiptBuilder {
    fn new(width: usize) -> Self {
        Self {
            buf: Vec::with_capacity(2048),
            width,
        }
    }

    fn init(&mut self) {
        self.buf.extend_from_slice(escpos::ESC_INIT);
        self.buf.extend_from_slice(escpos::LINE_SPACING_DEFAULT);
        self.buf.extend_from_slice(escpos::FONT_A);
    }

    fn left(&mut self) {
        self.buf.extend_from_slice(escpos::ALIGN_LEFT);
    }

    fn text(&mut self, s: &str) {
        write_text(&mut self.buf, s);
        self.buf.extend_from_slice(escpos::LF);
    }

    fn center(&mut self, s: &str) {
        self.buf.extend_from_slice(escpos::ALIGN_CENTER);
        write_text(&mut self.buf, s);
        self.buf.extend_from_slice(escpos::LF);
        self.left();
    }

    fn bold_center(&mut self, s: &str) {
        self.buf.extend_from_slice(escpos::BOLD_ON);
        self.center(s);
        self.buf.extend_from_slice(escpos::BOLD_OFF);
    }

    fn bold(&mut self, s: &str) {
        self.buf.extend_from_slice(escpos::BOLD_ON);
        self.text(s);
        self.buf.extend_from_slice(escpos::BOLD_OFF);
    }

    fn separator(&mut self) {
        self.text(&"─".repeat(self.width));
    }

    fn blank(&mut self) {
        self.text("");
    }

    fn feed(&mut self, n: u8) {
        self.buf.extend_from_slice(&escpos::feed(n));
    }

    fn cut(&mut self) {
        self.buf.extend_from_slice(escpos::CUT_FULL);
    }

    fn barcode(&mut self, barcode_type: escpos::BarcodeType, data: &[u8]) {
        self.left();
        self.blank();
        self.buf
            .extend_from_slice(&escpos::barcode(barcode_type, data));
        self.buf.extend_from_slice(escpos::LF);
    }

    fn qr_code(&mut self, data: &[u8], module_size: u8) {
        self.blank();
        self.buf
            .extend_from_slice(&escpos::qr_code(data, module_size));
        self.buf.extend_from_slice(escpos::LF);
    }

    fn build(self) -> Vec<u8> {
        self.buf
    }
}

// ── Column layout helpers ────────────────────────────────

/// Column widths for the item table, keyed by paper width.
struct TableCols {
    name: usize,
    qty: usize,
    price: usize,
    total: usize,
    sep: &'static str,
}

impl TableCols {
    fn for_width(w: usize) -> Self {
        match w {
            32 => Self {
                name: 16,
                qty: 3,
                price: 5,
                total: 5,
                sep: " ",
            },
            _ => Self {
                name: 21,
                qty: 3,
                price: 10,
                total: 11,
                sep: " ",
            },
        }
    }
}

// ── Pre-builder bounds check ─────────────────────────────

/// Accumulates text-field sizes against the per-field and total caps.
struct InputBounds {
    total_bytes: usize,
    within: bool,
}

impl InputBounds {
    fn new() -> Self {
        Self {
            total_bytes: 0,
            within: true,
        }
    }

    fn add(&mut self, field: &str) {
        if field.len() > MAX_RECEIPT_FIELD_BYTES {
            self.within = false;
        }
        self.total_bytes = self.total_bytes.saturating_add(field.len());
    }

    fn add_opt(&mut self, field: Option<&String>) {
        if let Some(field) = field {
            self.add(field);
        }
    }

    fn add_store(&mut self, store: &StoreInfo) {
        self.add(&store.name);
        self.add(&store.address);
        self.add_opt(store.tax_id.as_ref());
        self.add_opt(store.tax_id_label.as_ref());
    }

    /// Total input bytes, or `None` when any cap was exceeded.
    fn finish(self) -> Option<usize> {
        (self.within && self.total_bytes <= MAX_RECEIPT_INPUT_BYTES).then_some(self.total_bytes)
    }
}

/// Whether a sales receipt is within every pre-builder cap: item and
/// payment counts, per-field and total input bytes, and conservative
/// estimates of printed lines and output bytes. The estimates charge
/// every input byte twice (a few fields print twice — customer name on
/// the credit block, receipt number in the date line and barcode), a
/// fixed allowance per item/payment row for labels, money columns and
/// ESC/POS commands, and the largest QR command the builder can emit.
fn sales_receipt_within_bounds(r: &SalesReceipt, config: &ReceiptConfig) -> bool {
    if r.items.len() > MAX_RECEIPT_ITEMS || r.payments.len() > MAX_RECEIPT_PAYMENTS {
        return false;
    }
    let mut bounds = InputBounds::new();
    bounds.add_store(&r.store);
    bounds.add(&r.date);
    bounds.add(&r.receipt_number);
    bounds.add_opt(r.table_number.as_ref());
    bounds.add_opt(r.customer_name.as_ref());
    bounds.add_opt(r.faktur_pajak.as_ref());
    bounds.add_opt(r.document_kind.as_ref());
    bounds.add_opt(r.reprint_stamp.as_ref());
    bounds.add_opt(r.tenders_unavailable_note.as_ref());
    if let Some(terms) = &r.credit_terms {
        bounds.add(&terms.customer_name);
        bounds.add_opt(terms.customer_phone.as_ref());
        bounds.add_opt(terms.due_date.as_ref());
    }
    bounds.add_opt(config.footer.as_ref());
    bounds.add_opt(config.payment_link_template.as_ref());
    for item in &r.items {
        bounds.add(&item.name);
        bounds.add_opt(item.note.as_ref());
    }
    for payment in &r.payments {
        bounds.add(&payment.method);
        bounds.add_opt(payment.reference.as_ref());
        bounds.add_opt(payment.card_last_four.as_ref());
    }
    let Some(total_input) = bounds.finish() else {
        return false;
    };

    let address_lines = r.store.address.matches('/').count() + 1;
    // Wrapped at >= 32 cells; charging a line per 8 input bytes is a
    // generous over-estimate for any word shape.
    let note_lines = r
        .tenders_unavailable_note
        .as_ref()
        .map_or(0, |note| note.len() / 8 + 1);
    let estimated_lines = 64usize
        .saturating_add(address_lines)
        .saturating_add(r.items.len().saturating_mul(4))
        .saturating_add(r.payments.len().saturating_mul(4))
        .saturating_add(note_lines);
    if estimated_lines > MAX_RECEIPT_OUTPUT_LINES {
        return false;
    }

    let estimated_bytes = 8_192usize
        .saturating_add(total_input.saturating_mul(2))
        .saturating_add(r.items.len().saturating_mul(160))
        .saturating_add(r.payments.len().saturating_mul(160))
        .saturating_add(address_lines.saturating_mul(16))
        .saturating_add(note_lines.saturating_mul(16))
        .saturating_add(MAX_QR_PAYLOAD_BYTES + 16);
    estimated_bytes <= MAX_RECEIPT_OUTPUT_BYTES
}

/// The bounded slip printed instead of an oversize document. It names
/// no totals and no items: the operator gets paper that says the print
/// was refused, never a partial receipt that looks complete.
fn refusal_slip(width: usize) -> Vec<u8> {
    let mut b = ReceiptBuilder::new(width);
    b.init();
    b.blank();
    b.bold_center("DOCUMENT TOO LARGE TO PRINT");
    b.center("Print refused: input exceeds");
    b.center("safe size limits.");
    b.feed(3);
    b.cut();
    b.build()
}

// ── Public formatter ─────────────────────────────────────

/// Build an ESC/POS byte buffer for a sales receipt.
///
/// `config` controls display options (currency prefix, decimal
/// separator, paper width, tax visibility, footer text).
///
/// The returned buffer can be sent directly to any printer via
/// `ReceiptPrinter::print_raw` — it includes the initialisation
/// sequence, all text and formatting commands, a 3-line paper feed,
/// and a full paper cut.
///
/// Input beyond the `MAX_RECEIPT_*` caps is refused before building:
/// the buffer is then a short refusal slip naming no items or totals,
/// never a truncated receipt (RECEIPT-BOUNDS).
pub fn format_sales_receipt(r: &SalesReceipt, config: &ReceiptConfig) -> Vec<u8> {
    let w = config.paper_width.chars();
    if !sales_receipt_within_bounds(r, config) {
        return refusal_slip(w);
    }
    let mut b = ReceiptBuilder::new(w);
    // KITCHEN-CHIT-PRINTS-ZERO-PRICES-01: a production ticket is a work order for a
    // station, not a bill, so it takes the quantity/name path below and stops before
    // the money blocks.
    let ticket = is_production_ticket(r.document_kind.as_deref());

    b.init();
    b.blank();

    // ── Header (centered + bold) ──────────────────────
    b.bold_center(&r.store.name);
    for line in r.store.address.split('/') {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            b.center(trimmed);
        }
    }
    if let Some(tax_id) = present(r.store.tax_id.as_ref()) {
        let label = present(r.store.tax_id_label.as_ref()).unwrap_or("Tax ID");
        b.center(&format!("{label}: {tax_id}"));
    }
    if let Some(fp) = present(r.faktur_pajak.as_ref()) {
        b.center(&format!("Faktur Pajak: {fp}"));
    }
    b.blank();
    b.separator();

    // ── Reprint stamp (ADR-74 D2) ─────────────────────
    // Directly under the header separator, before the date line: a copy
    // must identify itself before any figure on it is read as evidence.
    if !ticket
        && let Some(ref stamp) = r.reprint_stamp
        && !stamp.trim().is_empty()
    {
        b.bold_center(&truncate(stamp.trim(), w));
        b.separator();
    }

    // ── Date / receipt number ─────────────────────────
    let right_text = format!("#{}", r.receipt_number);
    let left_text = &r.date;
    let gap = " ".repeat(w.saturating_sub(cell_width(left_text) + cell_width(&right_text)));
    b.text(&format!("{left_text}{gap}{right_text}"));

    // ── Table number ───────────────────────────────────
    //
    // KITCHEN-CHIT-TABLE-SETTING-01 (round 99): a production ticket prints its table
    // UNCONDITIONALLY. `show_table_number` is a receipt layout option ("Show table
    // number", shared-ui/locales/settings.ftl:1108) that DEFAULTS TO FALSE, so on
    // shipped defaults every kitchen and bar ticket named its items and no table and
    // the pass had nothing to route by. The flag keeps its meaning on customer paper,
    // where the table number is a privacy choice; a station ticket has no customer to
    // protect and only one reason to exist.
    if (ticket || config.show_table_number)
        && let Some(tn) = present(r.table_number.as_ref())
    {
        let table_line = format!("Table: {tn}");
        let table_gap = " ".repeat(w.saturating_sub(cell_width(&table_line)));
        b.text(&format!("{table_gap}{table_line}"));
    }

    // ── Customer name (optional) ──────────────────────
    if let Some(cust) = present(r.customer_name.as_ref()) {
        let cust_line = format!("Customer: {cust}");
        b.text(&truncate(&cust_line, w));
    }

    b.separator();

    // ── Column headers ────────────────────────────────
    //
    // A production ticket has no price column, so the "Item / Total" header would
    // introduce a column that is not there.
    let cols = TableCols::for_width(w);
    if ticket {
        b.bold("QTY   ITEM");
    } else if w <= 32 {
        let header = right_line("Item", "Total", w);
        b.bold(&header);
    } else {
        let name_w = cols.name.saturating_sub(4);
        let qty_h = right_pad("Qty", cols.qty);
        let price_h = right_pad("Price", cols.price);
        let total_h = right_pad("Total", cols.total);
        let header = format!(
            "Item{:<name_w$}{s}{qty_h}{s}{price_h}{s}{total_h}",
            "",
            s = cols.sep,
        );
        b.bold(&header);
    }

    // ── Line items ────────────────────────────────────
    for item in &r.items {
        if ticket {
            // Quantity and name only: the ticket's job is to tell a station what to
            // make. Notes still print, because "pedas" is an instruction, not money.
            b.text(&truncate(&format!("{}x  {}", item.quantity, item.name), w));
            if let Some(ref note) = item.note {
                let trimmed = note.trim();
                if !trimmed.is_empty() {
                    b.text(&format!("  {trimmed}"));
                }
            }
            continue;
        }
        let qty_s = format!("{}", item.quantity);
        let price_s = format_money(&item.unit_price, config);
        let total_s = format_money(&item.total_price, config);

        if w <= 32 {
            // Narrow 58mm layout (32 cols): 2-line format prevents overflow
            // Line 1: Item name (full width up to 32 chars)
            let name = truncate(&item.name, w);
            b.text(&name);
            // Line 2: Qty @ Unit Price left, Line Total right-aligned to margin
            let qty_detail = format!("  {qty_s}x @ {price_s}");
            b.text(&right_line(&qty_detail, &total_s, w));
        } else {
            let total_extra = cell_width(&total_s).saturating_sub(cols.total);
            let price_extra = cell_width(&price_s).saturating_sub(cols.price);
            let effective_name_w = cols.name.saturating_sub(total_extra + price_extra);
            let name = truncate(&item.name, effective_name_w);
            let qty_pad = cols.qty.saturating_sub(cell_width(&qty_s));
            let price_pad = cols.price.saturating_sub(cell_width(&price_s));
            let total_pad = cols.total.saturating_sub(cell_width(&total_s));

            let line = format!(
                "{:<name_w$}{sep}{:>qty_pad$}{qty_s}{sep}{:>price_pad$}{price_s}{sep}{:>total_pad$}{total_s}",
                name,
                "",
                "",
                "",
                name_w = effective_name_w,
                sep = cols.sep,
                qty_pad = qty_pad,
                price_pad = price_pad,
                total_pad = total_pad,
            );
            b.text(&line);
        }

        if let Some(ref note) = item.note {
            let trimmed = note.trim();
            if !trimmed.is_empty() {
                b.text(&format!("  {trimmed}"));
            }
        }
        if config.show_tax
            && let Some(ref tax) = item.tax_amount
        {
            let tax_str = format_money(tax, config);
            if w <= 32 {
                b.text(&right_line("    Tax:", &tax_str, w));
            } else {
                let indent = cols.name
                    + cell_width(cols.sep)
                    + cols.qty
                    + cell_width(cols.sep)
                    + cols.price
                    + cell_width(cols.sep);
                let tax_line = format!(
                    "{:indent$}Tax: {:>tax_pad$}{tax_str}",
                    "",
                    "",
                    indent = indent,
                    tax_pad = cols.total.saturating_sub(cell_width(&tax_str) + 5)
                );
                b.text(&tax_line);
            }
        }
    }
    if ticket {
        // KITCHEN-CHIT-PRINTS-ZERO-PRICES-01: the ticket ends here. Everything below
        // describes a BILL - subtotal, discount, tax, service, tip, total, tenders,
        // balance due, credit terms, a payment-link QR - and none of it belongs on a
        // document whose prices the caller deliberately left at zero.
        b.feed(3);
        b.cut();
        return b.build();
    }

    b.separator();

    // ── Totals (right-aligned) ────────────────────────
    b.text(&right_line(
        "SUBTOTAL:",
        &format_money(&r.subtotal, config),
        w,
    ));
    // Discount reduces the amount the customer owes, so it prints as a negative
    // line between SUBTOTAL and TAX — the position every till receipt puts it.
    if let Some(ref discount) = r.discount
        && discount.minor_units > 0
    {
        let negated = Money {
            minor_units: -discount.minor_units,
            currency: discount.currency,
        };
        b.text(&right_line("DISCOUNT:", &format_money(&negated, config), w));
    }
    if config.show_tax
        && let Some(ref tax) = r.tax
    {
        b.text(&right_line("TAX:", &format_money(tax, config), w));
    }
    // Both are added ON TOP of the taxed amount (`compute_sale_tax_for_location`:
    // `total + tip + service`), so they belong below the tax line and above TOTAL
    // or the column cannot reach the printed total.
    if let Some(ref service) = r.service_charge
        && service.minor_units > 0
    {
        b.text(&right_line("SERVICE:", &format_money(service, config), w));
    }
    if let Some(ref tip) = r.tip
        && tip.minor_units > 0
    {
        b.text(&right_line("TIP:", &format_money(tip, config), w));
    }
    b.separator();
    b.bold(&right_line("TOTAL:", &format_money(&r.total, config), w));
    b.blank();

    // ── Payments ──────────────────────────────────────
    for pmt in &r.payments {
        b.text(&right_line(
            &pmt.method.to_uppercase(),
            &format_money(&pmt.amount, config),
            w,
        ));
        if let Some(card) = present(pmt.card_last_four.as_ref()) {
            b.text(&format!("  Card: **** {card}"));
        }
        if let Some(ref_code) = present(pmt.reference.as_ref()) {
            b.text(&format!("  Appr: {ref_code}"));
        }
        if let Some(ref chg) = pmt.change {
            b.text(&right_line("CHANGE:", &format_money(chg, config), w));
        }
    }

    // ADR-74 D2: the tender rows were omitted because the reprint could not
    // prove them; say so where the rows would have stood, wrapped to the
    // paper width (the id line is longer than 32-cell narrow paper).
    if let Some(ref note) = r.tenders_unavailable_note
        && !note.trim().is_empty()
    {
        for line in wrap_text(note.trim(), w) {
            b.center(&line);
        }
    }

    // An under-total tender must not read as settled: the marker sits directly
    // under the payment lines, where an operator compares them to TOTAL.
    if let Some(ref due) = r.balance_due
        && due.minor_units > 0
    {
        b.blank();
        b.bold(&right_line("BALANCE DUE:", &format_money(due, config), w));
    }

    // ── Credit Terms & Customer Acknowledgment (pay_later / kasbon) ──
    let has_pay_later = r
        .payments
        .iter()
        .any(|p| p.method.eq_ignore_ascii_case("pay_later"));

    if let Some(ref terms) = r.credit_terms {
        b.blank();
        b.separator();
        b.bold_center("NOTA PIUTANG / KASBON");
        b.separator();
        b.text(&truncate(
            &format!("Pelanggan   : {}", terms.customer_name),
            w,
        ));
        if let Some(phone) = present(terms.customer_phone.as_ref()) {
            b.text(&truncate(&format!("No. Telp    : {phone}"), w));
        }
        if let Some(due) = present(terms.due_date.as_ref()) {
            b.text(&truncate(&format!("Jatuh Tempo : {due}"), w));
        }
        if let Some(ref bal) = terms.outstanding_balance {
            b.bold(&right_line("TOTAL HUTANG:", &format_money(bal, config), w));
        }
        b.blank();
        b.center("Tanda Tangan Pelanggan:");
        b.feed(2);
        b.center("(........................)");
        b.center(&truncate(&terms.customer_name, w));
        b.blank();
    } else if has_pay_later {
        b.blank();
        b.separator();
        b.bold_center("NOTA PIUTANG / KASBON");
        b.separator();
        if let Some(cust) = present(r.customer_name.as_ref()) {
            b.text(&truncate(&format!("Pelanggan   : {cust}"), w));
        }
        b.blank();
        b.center("Tanda Tangan Pelanggan:");
        b.feed(2);
        b.center("(........................)");
        b.blank();
    }

    // ── Footer ────────────────────────────────────────
    if let Some(footer) = present(config.footer.as_ref()) {
        b.separator();
        b.center(footer);
    }

    b.blank();

    // ── Barcode (receipt number) ──────────────────
    if config.barcode_enabled && !r.receipt_number.trim().is_empty() {
        let receipt_barcode = format!("#{}", r.receipt_number);
        b.barcode(escpos::BarcodeType::Code128, receipt_barcode.as_bytes());
    }

    // ── QR code (payment link) ────────────────────
    if let Some(ref template) = config.payment_link_template {
        // Substitution multiplies: a template full of placeholders
        // against a long receipt number would build a huge string only
        // for `escpos::qr_code` to clamp it to a payload no scanner can
        // read. Estimate first (placeholder text included, so this is
        // an upper bound) and skip the QR whole when over the cap — a
        // missing QR is honest, a clamped one is not (RECEIPT-BOUNDS).
        let estimated = template
            .len()
            .saturating_add(
                template
                    .matches("{receipt}")
                    .count()
                    .saturating_mul(r.receipt_number.len()),
            )
            .saturating_add(template.matches("{amount}").count().saturating_mul(20));
        if estimated <= MAX_QR_PAYLOAD_BYTES {
            let qr_data = template
                .replace("{receipt}", &r.receipt_number)
                .replace("{amount}", &r.total.minor_units.to_string());
            // A blank template (or one whose placeholders resolved to
            // nothing) has no link to encode; padding around a real link
            // is not part of the link a customer scans.
            let qr_data = qr_data.trim();
            if !qr_data.is_empty() {
                b.qr_code(qr_data.as_bytes(), 5);
            }
        }
    }

    b.feed(3);
    b.cut();
    b.build()
}

/// Right-pad a string to at least `width` characters with leading spaces.
fn right_pad(s: &str, width: usize) -> String {
    if cell_width(s) >= width {
        s.to_owned()
    } else {
        format!("{s:>width$}")
    }
}

/// Line with the value right-aligned so it ends exactly on the margin:
/// `"LABEL         12.50"`.
///
/// The gap is `width - label - value` cells. The previous version added a
/// `+ 1` to the content width for a separator space that the padding branch
/// then never emitted, so every totals line landed one cell short of the
/// margin that [`right_pad`]-padded line items and `separator()` reach —
/// visible as the `Total` column edge jagging against the item rows.
fn right_line(label: &str, value: &str, width: usize) -> String {
    let cells = cell_width(label) + cell_width(value);
    let gap_cells = width.saturating_sub(cells);
    if gap_cells == 0 {
        if cells == width {
            // Exact fit: the label and value already fill the page, there is
            // no cell left for a separator. Emitting one anyway made the line
            // width+1 and a 32-cell printer wrapped the amount onto a line of
            // its own — the one case where a "right-aligned" amount was not on
            // the same line as its label.
            format!("{label}{value}")
        } else {
            // Genuinely too long: keep the separator so the value stays
            // readable; the line overflows and the printer wraps it.
            format!("{label} {value}")
        }
    } else {
        format!("{label}{}{value}", " ".repeat(gap_cells))
    }
}

// ── EDC Settlement Slip ──────────────────────────────────

/// Format an EDC settlement / batch-close slip as an ESC/POS byte buffer.
pub fn format_edc_settlement_slip(
    settlement: &crate::EdcSettlementResult,
    store: &StoreInfo,
    terminal_id: &str,
    date_str: &str,
    config: &ReceiptConfig,
) -> Vec<u8> {
    let w = config.paper_width.chars();
    let mut bounds = InputBounds::new();
    bounds.add_store(store);
    bounds.add(terminal_id);
    bounds.add(date_str);
    bounds.add_opt(settlement.batch_number.as_ref());
    bounds.add(&settlement.message);
    if bounds.finish().is_none() {
        return refusal_slip(w);
    }
    let mut b = ReceiptBuilder::new(w);
    b.init();
    b.bold_center(&store.name);
    b.center(&store.address);
    b.separator();
    b.bold_center("EDC SETTLEMENT SLIP");
    b.separator();
    b.text(&format!("Date: {date_str}"));
    b.text(&format!("Terminal: {terminal_id}"));
    if let Some(batch) = present(settlement.batch_number.as_ref()) {
        b.text(&format!("Batch: {batch}"));
    }
    b.separator();
    b.text(&right_line(
        "TOTAL TXNS:",
        &settlement.transaction_count.to_string(),
        w,
    ));
    if let Some(ref total) = settlement.total_amount {
        b.bold(&right_line("BATCH TOTAL:", &format_money(total, config), w));
    }
    b.separator();
    let status_str = if settlement.success {
        "SETTLEMENT SUCCESS"
    } else {
        "SETTLEMENT FAILED"
    };
    b.bold_center(status_str);
    if !settlement.message.trim().is_empty() {
        b.center(settlement.message.trim());
    }
    b.feed(3);
    b.cut();
    b.build()
}

// ── Kasbon (Receivable) Settlement Slip ──────────────────

/// A Kasbon / Accounts Receivable settlement receipt.
#[derive(Debug, Clone)]
pub struct KasbonSettlementReceipt {
    /// Store identity printed at the top.
    pub store: StoreInfo,
    /// Transaction date string.
    pub date: String,
    /// Settlement transaction reference number (e.g. "PAY-REC-001").
    pub settlement_number: String,
    /// Customer name.
    pub customer_name: String,
    /// Optional customer phone.
    pub customer_phone: Option<String>,
    /// Receivable or original sale invoice reference (e.g. "REC-001" or "SALE-001").
    pub receivable_reference: Option<String>,
    /// Payment tender method (e.g. "CASH", "QRIS", "BANK_TRANSFER").
    pub payment_method: String,
    /// Total receivable debt before this payment.
    pub previous_balance: Money,
    /// Amount paid in this transaction.
    pub amount_paid: Money,
    /// Remaining balance after this payment.
    pub remaining_balance: Money,
    /// Optional cashier / operator name.
    pub cashier_name: Option<String>,
    /// Optional note.
    pub note: Option<String>,
}

/// Format a Kasbon / Accounts Receivable settlement slip as an ESC/POS byte buffer.
pub fn format_kasbon_settlement_slip(
    slip: &KasbonSettlementReceipt,
    config: &ReceiptConfig,
) -> Vec<u8> {
    let w = config.paper_width.chars();
    let mut bounds = InputBounds::new();
    bounds.add_store(&slip.store);
    bounds.add(&slip.date);
    bounds.add(&slip.settlement_number);
    bounds.add(&slip.customer_name);
    bounds.add_opt(slip.customer_phone.as_ref());
    bounds.add_opt(slip.receivable_reference.as_ref());
    bounds.add(&slip.payment_method);
    bounds.add_opt(slip.cashier_name.as_ref());
    bounds.add_opt(slip.note.as_ref());
    if bounds.finish().is_none() {
        return refusal_slip(w);
    }
    let mut b = ReceiptBuilder::new(w);
    b.init();
    b.blank();

    b.bold_center(&slip.store.name);
    for line in slip.store.address.split('/') {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            b.center(trimmed);
        }
    }
    if let Some(tax_id) = present(slip.store.tax_id.as_ref()) {
        let label = present(slip.store.tax_id_label.as_ref()).unwrap_or("Tax ID");
        b.center(&format!("{label}: {tax_id}"));
    }
    b.blank();
    b.separator();

    b.bold_center("BUKTI PEMBAYARAN KASBON");
    b.center("(RECEIVABLE SETTLEMENT)");
    b.separator();

    let right_num = format!("#{}", slip.settlement_number);
    let left_date = &slip.date;
    let gap = " ".repeat(w.saturating_sub(cell_width(left_date) + cell_width(&right_num)));
    b.text(&format!("{left_date}{gap}{right_num}"));
    b.separator();

    b.text(&truncate(
        &format!("Pelanggan   : {}", slip.customer_name),
        w,
    ));
    if let Some(phone) = present(slip.customer_phone.as_ref()) {
        b.text(&truncate(&format!("No. Telp    : {phone}"), w));
    }
    if let Some(rf) = present(slip.receivable_reference.as_ref()) {
        b.text(&truncate(&format!("No. Piutang : {rf}"), w));
    }
    b.text(&truncate(
        &format!("Metode      : {}", slip.payment_method.to_uppercase()),
        w,
    ));
    b.separator();

    b.text(&right_line(
        "HUTANG AWAL:",
        &format_money(&slip.previous_balance, config),
        w,
    ));
    b.text(&right_line(
        "JUMLAH BAYAR:",
        &format_money(&slip.amount_paid, config),
        w,
    ));
    b.separator();

    b.bold(&right_line(
        "SISA PIUTANG:",
        &format_money(&slip.remaining_balance, config),
        w,
    ));
    b.separator();

    if slip.remaining_balance.minor_units <= 0 {
        b.blank();
        b.bold_center("*** LUNAS / PAID OFF ***");
    }

    if let Some(cashier) = present(slip.cashier_name.as_ref()) {
        b.text(&truncate(&format!("Kasir: {cashier}"), w));
    }
    if let Some(note) = present(slip.note.as_ref()) {
        b.text(&truncate(&format!("Catatan: {note}"), w));
    }

    b.blank();
    b.center("Simpan struk ini sebagai");
    b.center("bukti pembayaran yang sah.");
    b.center("Terima kasih.");

    b.feed(3);
    b.cut();
    b.build()
}

// ── Tests ────────────────────────────────────────────────

#[cfg(test)]
#[path = "receipt_tests.rs"]
mod tests;
