//! Pure, deterministic helpers for the restaurant receipt settings screen.
//!
//! The RestaurantReceiptsScreen previously hosted a block of bespoke arithmetic
//! (paper geometry, font-size column estimation, id-ID price formatting and the
//! tax-preview sample totals) inline inside the component. Extracting that logic
//! here makes it exhaustively unit-testable without a DOM and keeps the screen
//! focused on state + rendering. Every function is deterministic: no globals,
//! no currency tables beyond the IDR-vs-other prefix rule and the canonical
//! minor-unit exponent (`minorUnitExponent`) that `formatPrice` needs to cap the
//! fractional digits it may show — the same exponent the printer's
//! `foundation::format_minor` applies.

import { minorUnitExponent } from '@/types/domain';

export type ReceiptFontSize = 'very_small' | 'small' | 'medium' | 'large';
export type ReceiptLogoPosition = 'top' | 'left' | 'right';
export type PaperWidth = 'standard' | 'narrow';
export type TaxRoundingMode = 'half_up' | 'truncate';

/** Clamp a value into [min, max]; NaN falls back to `min`. */
export const clamp = (val: number, min: number, max: number): number =>
  Math.max(min, Math.min(max, isNaN(val) ? min : val));

/** Physical roll width in mm for a paper-width preset. */
export const rollWidthMm = (paperWidth: PaperWidth): number => (paperWidth === 'narrow' ? 58 : 80);

/** Printable horizontal span after subtracting left+right margins, floored at 15mm. */
export const printableAreaMm = (rollWidth: number, marginLeft: number, marginRight: number): number =>
  Math.max(15, rollWidth - (marginLeft + marginRight));

/**
 * Approximate printable character columns for a paper/font combination.
 *
 * Mirror of the screen's inline logic: a base column count is derived from the
 * printable area (narrow and standard each have their own density formula and a
 * floor), then scaled by a per-font-size multiplier (very_small 1.25, small
 * 1.1, large 0.85, medium 1.0).
 */
export const approxCols = (
  paperWidth: PaperWidth,
  printableArea: number,
  fontSize: ReceiptFontSize,
): number => {
  const baseCols =
    paperWidth === 'narrow'
      ? Math.max(16, Math.round((printableArea / 52) * 32))
      : Math.max(20, Math.round((printableArea / 74) * 44));
  switch (fontSize) {
    case 'very_small':
      return Math.round(baseCols * 1.25);
    case 'small':
      return Math.round(baseCols * 1.1);
    case 'large':
      return Math.round(baseCols * 0.85);
    case 'medium':
    default:
      return baseCols;
  }
};

/** How fractional digits are displayed — mirrors the HAL `DecimalSeparator`. */
export type DecimalSeparator = 'dot' | 'comma' | 'none';

/**
 * Format a price for receipt display.
 *
 * ⚠️ WHAT THIS MIRRORS, AND WHAT IT DOES NOT (corrected 2026-10-13, round 45).
 *
 * This doc used to say "so the preview cannot silently diverge from what actually
 * prints" — a flat claim contradicted 30 lines later by this function's own body,
 * which caps the fraction and admits the printer has no decimals field. Both
 * halves were half-truths. The measured contract, per ReceiptConfig:
 *
 * | knob            | ReceiptConfig field            | this fn arg            |
 * |-----------------|-------------------------------|------------------------|
 * | grouping        | receipt.rs:236 `grouping` (since D6)     | `showThousandsSeparator` |
 * | decimal sep     | receipt.rs:224 `decimal_separator`       | `decimalSeparator`    |
 * | fraction digits | **NONE — the printer cannot**  | `fractionDigits`       |
 *
 * So grouping and the separator ARE the printer's settings, and the master toggle
 * default is what makes the symmetry hold. `fractionDigits` is preview-ONLY:
 * against the printer an IDR amount renders its bare major regardless of what the
 * caller asks for, because `format_money` (receipt.rs:333-365) takes the fraction
 * from `foundation::format_minor`'s canonical exponent and drops `frac` when
 * that currency has none. An integer renders identically under all three
 * separators, as it does on paper, so the knob only diverges where an
 * exp-0 currency is rendered against a finer request — which is the cap below.
 */
/**
 * The symbol the PRINTED receipt puts in front of an amount.
 *
 * PREVIEW-CURRENCY-PREFIX-01: `formatPrice` used to prefix `${currency} `, so an SGD
 * store previewed `SGD 35000.00` while the paper prints `$35.00`. This mirrors
 * `currency_symbol` (kasirmu-hal/src/drivers/receipt.rs:403-421) arm for arm — the
 * test `receiptPreviewPrintAgreement` reads that function's source and fails if the
 * two tables drift. Note it is deliberately NOT `formatMoney`'s table (domain.ts:629):
 * the printer maps SGD and HKD to `$`, and the preview's job is to match the paper.
 *
 * An unknown code falls back to the code itself, exactly as the printer does.
 */
export function receiptCurrencySymbol(currency: string | null | undefined): string {
  switch ((currency ?? '').toUpperCase()) {
    case 'USD':
    case 'SGD':
    case 'HKD':
      return '$';
    case 'EUR':
      return '€';
    case 'GBP':
      return '£';
    case 'JPY':
      return '¥';
    case 'IDR':
      return 'Rp';
    case 'MYR':
      return 'RM';
    case 'PHP':
      return '₱';
    case 'THB':
      return '฿';
    case 'KRW':
      return '₩';
    case 'BRL':
      return 'R$';
    default:
      return (currency ?? '').toUpperCase();
  }
}

export const formatPrice = (
  amountMinor: number,
  showCurrency: boolean,
  currency: string,
  decimalSeparator: DecimalSeparator = 'dot',
  fractionDigits = 0,
  showThousandsSeparator = false,
): string => {
  const negative = amountMinor < 0;
  // PREVIEW-CURRENCY-MAJOR-UNITS-01: the sample figures are MINOR units, exactly like
  // every `Money` in the app and like the renderer's `format_money`
  // (kasirmu-hal/src/drivers/receipt.rs:357), which divides by the currency exponent
  // before printing. This function used to print the raw integer, so for an exp-0
  // currency (IDR — the default screen) nothing looked wrong, while a USD/SGD store
  // previewed `$ 35000` for a receipt that prints `$350.00`: a hundredfold error on
  // every line of the document a merchant uses to check the paper.
  // An empty code keeps the screen's long-standing IDR default (exp 0), the same
  // fallback the prefix below uses.
  const code = currency || 'IDR';
  const exponent = minorUnitExponent(code);
  const factor = 10 ** exponent;
  const abs = Math.abs(Math.trunc(amountMinor));
  const rawMajor = Math.trunc(abs / factor).toString();
  const rawFrac = abs % factor;

  const sep = decimalSeparator === 'comma' ? ',' : '.';
  const thousandChar = sep === ',' ? '.' : ',';
  const major = showThousandsSeparator
    ? rawMajor.replace(/\B(?=(\d{3})+(?!\d))/g, thousandChar)
    : rawMajor;
  // The fraction is capped by the CURRENCY'S canonical exponent, because that is the
  // only thing the printer can render (receipt.rs:357-389 delegates the decimal math
  // to `foundation::format_minor`). IDR is exp-0, so asking for 2 digits yields none —
  // the preview used to render `Rp 1.500,00` while the paper printed `Rp 1500`.
  //
  // The EXPONENT decides, exactly as the renderer's does. `fractionDigits` is kept for
  // signature compatibility but cannot shorten the fraction: a caller asking for 0 on
  // a USD amount would otherwise print `$ 852` for $852.55 — a wrong number rather
  // than a shorter one. The paper prints the cents whatever the preview toggle says,
  // so the faithful choice is to print them too.
  void fractionDigits;
  const showsFraction = decimalSeparator !== 'none' && exponent > 0;
  const fraction = showsFraction ? `${sep}${String(rawFrac).padStart(exponent, '0')}` : '';
  // The paper prefixes the symbol and no space (`Rp109.000`); the preview keeps one
  // space for legibility, which is the ONE difference this formatter still owns.
  // An empty code keeps the screen's long-standing IDR default.
  const prefix = showCurrency ? `${receiptCurrencySymbol(code)} ` : '';
  return `${negative ? '-' : ''}${prefix}${major}${fraction}`;
};

/** The paper modifier class token for each font-size preset. */
export const FONT_SIZE_CLASS: Record<ReceiptFontSize, string> = {
  very_small: 'resto-receipt-paper--font-very-small',
  small: 'resto-receipt-paper--font-small',
  medium: 'resto-receipt-paper--font-medium',
  large: 'resto-receipt-paper--font-large',
};

/** Look up the CSS class token for a font-size preset. */
export const fontSizeClass = (fontSize: ReceiptFontSize): string => FONT_SIZE_CLASS[fontSize];

export interface ReceiptPreviewInput {
  taxRatePercent: number;
  showTax: boolean;
  taxRoundingMode: TaxRoundingMode;
}

export interface ReceiptPreviewResult {
  /** Rounded per-line item prices (Nasi Goreng 35k, Es Teh 16k, Ayam Bakar 42k net of tax). */
  itemPrices: [number, number, number];
  subtotal: number;
  tax: number;
  total: number;
  /**
   * The fixed cash note the sample tenders (Rp 120.000).
   *
   * PREVIEW-SAMPLE-CASH-SPLIT-01: the screen printed its own literal
   * `sampleCash = 100000` while this function tendered 120000, so the preview
   * showed `Cash 100000` and `Change 11000` — a document whose own two numbers
   * do not subtract to its change, and whose cash line is below its total. The
   * note is part of the sample, so it is returned here and displayed from here.
   */
  cash: number;
  /**
   * Change from the fixed Rp 120.000 cash note.
   *
   * The sample used to tender Rp 100.000 against a Rp 109.000 bill, so every preview
   * showed `Change Rp 0` — a document whose headline number says the customer
   * underpaid. A preview exists to show what a COMPLETED sale prints; the tender is
   * part of the sample, so it has to clear the total
   * (PREVIEW-SAMPLE-CASH-BELOW-TOTAL-01).
   */
  change: number;
}

/**
 * Compute the thermal-preview sample totals.
 *
 * The three sample unit prices (35.000 / 16.000 / 42.000) carry quantities
 * (1 / 2 / 1), so `itemPrices` holds LINE TOTALS — the convention the real
 * receipt uses (`completedSale.ts:265`, `:644` both compute
 * `unit_price.minor_units * qty`).
 *
 * With tax shown, each line's tax is extracted with the DB's own inclusive
 * formula (`gross * bps / (10_000 + bps)`, `sales.rs:752-779`, rounded per the
 * configured mode) and the displayed row is the net remainder — so
 * `Σ rows + Σ tax` reproduces the gross total exactly at every rate, which is
 * what the customer paid. With tax hidden, gross lines are shown and the total
 * is their sum. Change is floored at zero.
 */
export const computeReceiptPreview = ({
  taxRatePercent,
  showTax,
  taxRoundingMode,
}: ReceiptPreviewInput): ReceiptPreviewResult => {
  // The quantities the preview's own labels assert: 1x / 2x / 1x.
  const QUANTITIES: [number, number, number] = [1, 2, 1];
  const GROSS_UNITS: [number, number, number] = [35000, 16000, 42000];
  const grossLines: [number, number, number] = [
    GROSS_UNITS[0] * QUANTITIES[0],
    GROSS_UNITS[1] * QUANTITIES[1],
    GROSS_UNITS[2] * QUANTITIES[2],
  ];
  const grossTotal = grossLines[0] + grossLines[1] + grossLines[2];

  // PREVIEW-TOTAL-DRIFTS-FROM-GROSS-01: the tax is extracted PER LINE with the
  // same formula the DB uses — `compute_line_tax(base, bps, inclusive=true)`
  // = `base * bps / (10_000 + bps)` (kasirmu-core/src/db/sales.rs:752-779) — and
  // the line's net is the remainder. Rounding the aggregate instead made
  // `subtotal + tax` miss the gross total by a unit at 11% (98.199 + 10.802 =
  // 109.001 for a 109.000 sale). Because every figure is derived from the same
  // per-line split, `subtotal + tax` now always equals what the customer paid.
  const bps = Math.round(taxRatePercent * 100);
  const divisor = 10_000 + bps;
  const extract = (gross: number): number => {
    const numerator = gross * bps;
    return taxRoundingMode === 'truncate'
      ? Math.floor(numerator / divisor)
      : Math.round(numerator / divisor);
  };
  const taxPerLine: [number, number, number] = [
    extract(grossLines[0]),
    extract(grossLines[1]),
    extract(grossLines[2]),
  ];
  // Net rows are the displayed figures when tax is shown (the preview's
  // documented inclusive mode, see docs/records/audits/two-samples-two-tax-modes.md).
  const itemPrices: [number, number, number] = showTax
    ? [
        grossLines[0] - taxPerLine[0],
        grossLines[1] - taxPerLine[1],
        grossLines[2] - taxPerLine[2],
      ]
    : [grossLines[0], grossLines[1], grossLines[2]];
  const subtotal = itemPrices.reduce((sum, price) => sum + price, 0);
  const tax = showTax ? taxPerLine.reduce((sum, t) => sum + t, 0) : 0;
  // Inclusive pricing never adds tax on top: the total IS the gross, and the
  // tax line reports the part already inside it.
  const total = showTax ? subtotal + tax : grossTotal;
  const cash = 120000;
  const change = Math.max(0, cash - total);

  return { itemPrices, subtotal, tax, total, cash, change };
};

// ── Test Print Result Codes & Logic ────────────────────────────────

export const TEST_PRINT_CODES = {
  /** Success: Test receipt sent and accepted by printer driver. */
  SUCCESS: 'PRN_SUCCESS_200',
  /** Error: User authentication token is missing or expired. */
  ERR_AUTH_REQUIRED: 'PRN_ERR_AUTH_REQUIRED',
  /** Error: Printer connection is set to 'disabled'. */
  ERR_PRINTER_DISABLED: 'PRN_ERR_DISABLED',
  /** Error: Network connection selected but IP address / hostname is empty. */
  ERR_MISSING_HOST: 'PRN_ERR_MISSING_HOST',
  /** Error: USB/Serial connection selected but device port/path is empty. */
  ERR_MISSING_PORT: 'PRN_ERR_MISSING_PORT',
  /** Error: No printer registered in HAL or driver not found. */
  ERR_PRINTER_NOT_FOUND: 'PRN_ERR_NOT_FOUND',
  /** Error: Paper out, paper jam, or cover open. */
  ERR_PAPER_FAULT: 'PRN_ERR_PAPER_FAULT',
  /** Error: Connection timeout or unreachable network host. */
  ERR_TIMEOUT: 'PRN_ERR_TIMEOUT',
  /** Error: Device or port currently busy with another print job. */
  ERR_BUSY: 'PRN_ERR_BUSY',
  /** Error: System permission denied accessing printer device or port. */
  ERR_PERMISSION_DENIED: 'PRN_ERR_PERMISSION_DENIED',
  /** Error: I/O or serial/USB port communication failure. */
  ERR_COMMUNICATION: 'PRN_ERR_COMMUNICATION',
  /** Error: Printer completed job without output confirmation. */
  ERR_UNCONFIRMED: 'PRN_ERR_UNCONFIRMED',
  /** Error: Generic fallback print failure. */
  ERR_GENERAL: 'PRN_ERR_GENERAL',
} as const;

export type TestPrintCode = (typeof TEST_PRINT_CODES)[keyof typeof TEST_PRINT_CODES];

export interface TestPrintResult {
  code: TestPrintCode;
  /**
   * Fluent message id for the user-facing text — NOT the text itself.
   *
   * The twelve messages below used to be English literals returned from this pure
   * function, so the status card and every toast rendered in English under every
   * locale (§6.3). Returning the KEY keeps this function pure and unit-testable
   * while making the bundle the single source of truth; the screen resolves it
   * with `l10n.getString(messageId, { detail })`.
   */
  messageId: string;
  /** Interpolated into messages that carry a `{ $detail }` variable. */
  detail?: string;
  type: 'success' | 'error';
  timestamp: number;
}

/**
 * Map a canonical test print code to its Fluent message id.
 *
 * Pure by design: no `l10n` dependency, so the mapping stays cheap to test and
 * the caller owns rendering. Codes that embed a backend detail pick a
 * `-detail` variant of the key when one is supplied.
 */
export function formatTestPrintResult(
  code: TestPrintCode,
  customDetail?: string,
): { code: TestPrintCode; messageId: string; detail?: string; type: 'success' | 'error' } {
  if (code === TEST_PRINT_CODES.ERR_COMMUNICATION) {
    return customDetail
      ? { code, type: 'error', messageId: 'restaurant-test-print-msg-communication-detail', detail: customDetail }
      : { code, type: 'error', messageId: 'restaurant-test-print-msg-communication' };
  }
  const simple = simpleTestPrintResult(code);
  if (simple) return simple;
  return customDetail
    ? { code: TEST_PRINT_CODES.ERR_GENERAL, type: 'error', messageId: 'restaurant-test-print-msg-general-detail', detail: customDetail }
    : { code: TEST_PRINT_CODES.ERR_GENERAL, type: 'error', messageId: 'restaurant-test-print-msg-general' };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function simpleTestPrintResult(
  code: TestPrintCode,
): { code: TestPrintCode; messageId: string; type: 'success' | 'error' } | null {
  switch (code) {
    case TEST_PRINT_CODES.SUCCESS:
      return { code, type: 'success', messageId: 'restaurant-test-print-msg-success' };
    case TEST_PRINT_CODES.ERR_AUTH_REQUIRED:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-auth-required' };
    case TEST_PRINT_CODES.ERR_PRINTER_DISABLED:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-printer-disabled' };
    case TEST_PRINT_CODES.ERR_MISSING_HOST:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-missing-host' };
    case TEST_PRINT_CODES.ERR_MISSING_PORT:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-missing-port' };
    case TEST_PRINT_CODES.ERR_PRINTER_NOT_FOUND:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-printer-not-found' };
    case TEST_PRINT_CODES.ERR_PAPER_FAULT:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-paper-fault' };
    case TEST_PRINT_CODES.ERR_TIMEOUT:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-timeout' };
    case TEST_PRINT_CODES.ERR_BUSY:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-busy' };
    case TEST_PRINT_CODES.ERR_PERMISSION_DENIED:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-permission-denied' };
    case TEST_PRINT_CODES.ERR_UNCONFIRMED:
      return { code, type: 'error', messageId: 'restaurant-test-print-msg-unconfirmed' };
    default:
      return null;
  }
}

/** Classify an unknown error thrown during test printing into a canonical code. */
export function classifyTestPrintError(err: unknown): { code: TestPrintCode; detail?: string } {
  const raw = rawTestPrintError(err);
  const lower = raw.toLowerCase();
  for (const rule of TEST_PRINT_ERROR_RULES) {
    if (rule.keywords.some((keyword) => lower.includes(keyword))) {
      return rule.withDetail ? { code: rule.code, detail: raw } : { code: rule.code };
    }
  }
  return { code: TEST_PRINT_CODES.ERR_GENERAL, detail: raw };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function rawTestPrintError(err: unknown): string {
  if (typeof err === 'string') {
    return err;
  } else if (err instanceof Error) {
    return err.message;
  } else if (typeof err === 'object' && err !== null) {
    if ('message' in err && typeof (err as { message: unknown }).message === 'string') {
      return (err as { message: string }).message;
    } else {
      return JSON.stringify(err);
    }
  }
  return '';
}

const TEST_PRINT_ERROR_RULES: Array<{
  keywords: readonly string[];
  code: TestPrintCode;
  withDetail?: boolean;
}> = [
  {
    keywords: [
      'no receipt printer registered',
      'no printer registered',
      'printer not registered',
      'printer not found',
      'device not found',
    ],
    code: TEST_PRINT_CODES.ERR_PRINTER_NOT_FOUND,
  },
  {
    keywords: [
      'paper supply',
      'cover',
      'out of paper',
      'paper jam',
      'not ready',
      'check paper',
    ],
    code: TEST_PRINT_CODES.ERR_PAPER_FAULT,
  },
  {
    keywords: [
      'timed out',
      'timeout',
      'connection refused',
      'unreachable',
      'econnrefused',
      'etimedout',
      'host unreachable',
    ],
    code: TEST_PRINT_CODES.ERR_TIMEOUT,
  },
  {
    keywords: ['busy', 'in use', 'conflict', 'device locked'],
    code: TEST_PRINT_CODES.ERR_BUSY,
  },
  {
    keywords: ['permission', 'access denied', 'forbidden', 'unauthorized'],
    code: TEST_PRINT_CODES.ERR_PERMISSION_DENIED,
  },
  {
    keywords: ['io error', 'serial', 'usb', 'socket', 'pipe', 'broken'],
    code: TEST_PRINT_CODES.ERR_COMMUNICATION,
    withDetail: true,
  },
];
