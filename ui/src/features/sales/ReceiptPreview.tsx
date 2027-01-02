import { Localized, useLocalization } from '@fluent/react';
import { Button } from '@/components/Button';
import { formatMoney, type Money } from '@/types/domain';
import type { PrintSalesReceiptArgs, MoneyDto } from '@/api/sales';
import './ReceiptPreview.css';

/** Convert a MoneyDto (camelCase from IPC) to a Money (snake_case domain type). */
function dtoToMoney(dto: MoneyDto): Money {
  return { minor_units: dto.minorUnits ?? dto.minor_units, currency: dto.currency };
}

export interface ReceiptPreviewProps {
  /** Full receipt data (same shape as printSalesReceipt args). */
  receipt: PrintSalesReceiptArgs;
  /** Whether the receipt is still being generated/loaded. */
  loading?: boolean;
  /** Called when the user clicks "Print". */
  onPrint: () => void;
  /** Called when the user dismisses without printing. */
  onSkip: () => void;
  /** Optional payment link template for QR code rendering. */
  paymentLinkTemplate?: string;
  /** Whether to show a barcode on the receipt. */
  showBarcode?: boolean;
  /** Optional handler to issue a formal Tax Invoice for this sale. */
  onIssueTaxInvoice?: (() => void | Promise<void>) | undefined;
  /** Whether the tax invoice is currently being issued. */
  issuingTaxInvoice?: boolean | undefined;
}


type ReceiptL10n = ReturnType<typeof useLocalization>['l10n'];

// skipcq: JS-0067 -- ES module scope, not the global scope
function formatLine(name: string, qty: number, price: MoneyDto, total: MoneyDto) {
  const nameStr = name.length > 22 ? `${name.slice(0, 20)}…` : name;
  const qtyStr = String(qty);
  const priceStr = formatMoney(dtoToMoney(price));
  const totalStr = formatMoney(dtoToMoney(total));
  return `${nameStr.padEnd(22)} ${qtyStr.padStart(3)}  ${priceStr.padStart(6)} ${totalStr.padStart(6)}`;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptBanners({ receipt }: { receipt: PrintSalesReceiptArgs }) {
  return (
    <>
    {/* ── Tax Invoice Banner ── */}
    {(receipt.isInvoice || receipt.documentKind === 'invoice') && (
      <div className="receipt-preview-invoice-banner" style={{
        textAlign: 'center',
        fontWeight: 700,
        fontSize: '1rem',
        letterSpacing: '1px',
        padding: '0.25rem 0',
        borderBottom: '2px solid var(--border-color, #000)',
        marginBottom: '0.5rem',
        textTransform: 'uppercase',
      }}>
        {receipt.taxRegime === 'PB1' || receipt.taxIdLabel === 'NPWP' ? 'FAKTUR PAJAK / TAX INVOICE' : 'TAX INVOICE'}
      </div>
    )}

    {/* ── Reprint stamp (ADR-74 D2) ── */}
    {receipt.reprintStamp && (
      <div style={{
        textAlign: 'center',
        fontWeight: 700,
        fontSize: '1rem',
        letterSpacing: '1px',
        padding: '0.25rem 0',
        borderBottom: '2px solid var(--border-color, #000)',
        marginBottom: '0.5rem',
        textTransform: 'uppercase',
      }}>
        {receipt.reprintStamp}
      </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptHeader({ receipt, l10n }: { receipt: PrintSalesReceiptArgs; l10n: ReceiptL10n }) {
  return (
    <>
    {/* ── Store Header ── */}
    <header className="receipt-preview-header">
      <div className="receipt-preview-store-name">
        {receipt.storeName || l10n.getString('receipt-preview-store-name', null, 'kasir.mu Store')}
      </div>
      {receipt.taxId && (
        <div className="receipt-preview-tax-id">
          {receipt.taxIdLabel || 'Tax ID'}: {receipt.taxId}
        </div>
      )}
      <div className="receipt-preview-receipt-info">
        <span className="receipt-preview-date">{receipt.date}</span>
        <span className="receipt-preview-receipt-number">{receipt.receiptNumber}</span>
      </div>
      {receipt.tableNumber && (
        <Localized id="receipt-preview-table-number" vars={{ table: receipt.tableNumber }}>
          <div className="receipt-preview-table-info" style={{ marginTop: '0.25rem', fontWeight: 600, fontSize: '0.85rem' }} data-testid="receipt-preview-table">
            {'Table: '}{receipt.tableNumber}
          </div>
        </Localized>
      )}
      {receipt.statutoryNumber && receipt.statutoryNumber !== receipt.receiptNumber && (
        <Localized id="receipt-preview-invoice-number" vars={{ number: receipt.statutoryNumber }}>
          <div className="receipt-preview-statutory-number" style={{ fontWeight: 600, fontSize: '0.85rem' }}>
            {'Invoice No: '}{receipt.statutoryNumber}
          </div>
        </Localized>
      )}
      {(receipt.customerName || receipt.customerTaxId) && (
        <div className="receipt-preview-customer-info" style={{ marginTop: '0.25rem', fontSize: '0.8rem', textAlign: 'left' }}>
          {receipt.customerName && <div>Billed To: {receipt.customerName}</div>}
          {receipt.customerTaxId && <div>Tax ID: {receipt.customerTaxId}</div>}
        </div>
      )}
    </header>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptTotals({ receipt, l10n }: { receipt: PrintSalesReceiptArgs; l10n: ReceiptL10n }) {
  return (
    <>
    {/* ── Totals ── */}
    <div className="receipt-preview-totals">
      <div className="receipt-preview-total-line">
        <span className="receipt-preview-total-label">
          {l10n.getString('receipt-preview-subtotal', null, 'SUBTOTAL:')}
        </span>
        <span className="receipt-preview-total-value">
          {formatMoney(dtoToMoney(receipt.subtotal))}
        </span>
      </div>
      {receipt.discount && (receipt.discount.minorUnits ?? receipt.discount.minor_units) > 0 && (
        <div className="receipt-preview-total-line">
          <span className="receipt-preview-total-label">
            {l10n.getString('receipt-preview-discount', null, 'DISCOUNT:')}
          </span>
          <span className="receipt-preview-total-value">
            {/* Negative on the page because that is how it acts on the total:
                100 000 - 10 000 = 90 000 has to be readable without arithmetic. */}
            {`-${formatMoney(dtoToMoney(receipt.discount))}`}
          </span>
        </div>
      )}
      {receipt.tax && (
        <div className="receipt-preview-total-line">
          <span className="receipt-preview-total-label">
            {receipt.taxRegime
              ? `${receipt.taxRegime}:`
              : l10n.getString('receipt-preview-tax', null, 'TAX:')}
          </span>
          <span className="receipt-preview-total-value">
            {formatMoney(dtoToMoney(receipt.tax))}
          </span>
        </div>
      )}
      {receipt.tip && (receipt.tip.minorUnits ?? receipt.tip.minor_units) > 0 && (
        <div className="receipt-preview-total-line">
          <span className="receipt-preview-total-label">
            {l10n.getString('receipt-preview-tip', null, 'TIP:')}
          </span>
          <span className="receipt-preview-total-value">
            {formatMoney(dtoToMoney(receipt.tip))}
          </span>
        </div>
      )}
      {receipt.serviceCharge && (receipt.serviceCharge.minorUnits ?? receipt.serviceCharge.minor_units) > 0 && (
        <div className="receipt-preview-total-line">
          <span className="receipt-preview-total-label">
            {l10n.getString('receipt-preview-service-charge', null, 'SERVICE CHARGE:')}
          </span>
          <span className="receipt-preview-total-value">
            {formatMoney(dtoToMoney(receipt.serviceCharge))}
          </span>
        </div>
      )}
      <div className="receipt-preview-separator" aria-hidden="true" />
      <div className="receipt-preview-grand-total">
        <span className="receipt-preview-grand-label">
          {l10n.getString('receipt-preview-total', null, 'TOTAL:')}
        </span>
        <span className="receipt-preview-grand-value">
          {formatMoney(dtoToMoney(receipt.total))}
        </span>
      </div>
    </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptBarcodeQr({ receipt, l10n, showBarcode, qrUrl }: {
  receipt: PrintSalesReceiptArgs;
  l10n: ReceiptL10n;
  showBarcode: boolean;
  qrUrl: string | null;
}) {
  return (
    <>
    {/* ── Barcode ── */}
    {showBarcode && (
      <div className="receipt-preview-barcode">
        <div className="receipt-preview-barcode-visual" aria-hidden="true">
          {generateBarcodeBars(receipt.receiptNumber)}
        </div>
        <div className="receipt-preview-barcode-text">{receipt.receiptNumber}</div>
      </div>
    )}

    {/* ── QR Code (placeholder) ── */}
    {qrUrl && (
      <div className="receipt-preview-qr">
        <div className="receipt-preview-qr-label">
          {l10n.getString('receipt-preview-qr-label', null, 'Scan to pay')}
        </div>
        <div className="receipt-preview-qr-visual" aria-label={qrUrl} title={qrUrl}>
          <svg viewBox="0 0 33 33" className="receipt-preview-qr-svg" role="img" aria-label={l10n.getString('receipt-preview-qr-aria', null, 'Payment QR code')}>
            {generateQrModules(33).map((row, y) =>
              row.map((filled, x) =>
                filled ? (
                  <rect
                    key={`${x}-${y}`}
                    x={x}
                    y={y}
                    width={1}
                    height={1}
                    fill="var(--color-ink, #000000)"
                  />
                ) : null,
              ),
            )}
          </svg>
        </div>
        <div className="receipt-preview-qr-url">{qrUrl}</div>
      </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReceiptActions({ receipt, l10n, loading, onPrint, onSkip, onIssueTaxInvoice, issuingTaxInvoice }: {
  receipt: PrintSalesReceiptArgs;
  l10n: ReceiptL10n;
  loading: boolean;
  onPrint: () => void;
  onSkip: () => void;
  onIssueTaxInvoice: ReceiptPreviewProps['onIssueTaxInvoice'];
  issuingTaxInvoice: boolean;
}) {
  return (
    <>
    {/* ── Action Buttons ── (a div: the section already owns the layout,
        and a footer here would be a landmark at the dialog's edge) */}
    <div className="receipt-preview-actions">
      <Button variant="ghost" onClick={onSkip} disabled={loading || issuingTaxInvoice}>
        {l10n.getString('receipt-preview-skip', null, 'Skip')}
      </Button>
      {onIssueTaxInvoice && !receipt.isInvoice && (
        <Button variant="secondary" onClick={onIssueTaxInvoice} loading={issuingTaxInvoice} disabled={loading}>
          {l10n.getString('receipt-preview-issue-invoice', null, 'Issue Tax Invoice')}
        </Button>
      )}
      <Button variant="primary" onClick={onPrint} loading={loading} disabled={issuingTaxInvoice}>
        {l10n.getString('receipt-preview-print', null, 'Print Receipt')}
      </Button>
    </div>
    </>
  );
}

/**
 * Styled receipt preview shown after a successful sale, before the physical
 * receipt is printed. Users can review the receipt, then choose Print or Skip.
 */
export default function ReceiptPreview({
  receipt,
  loading = false,
  onPrint,
  onSkip,
  paymentLinkTemplate,
  showBarcode = false,
  onIssueTaxInvoice,
  issuingTaxInvoice = false,
}: ReceiptPreviewProps) {
  const { l10n } = useLocalization();

  // Build the QR code URL if a template is provided
  const qrUrl = paymentLinkTemplate
    ? paymentLinkTemplate
        .replace('{receipt}', receipt.receiptNumber)
        .replace('{amount}', String(receipt.total.minorUnits ?? receipt.total.minor_units))
    : null;

  return (
    <section className="receipt-preview" aria-label={l10n.getString('receipt-preview-aria', null, 'Receipt Preview')}>
      <article className="receipt-preview-paper">
        <ReceiptBanners receipt={receipt} />

        <ReceiptHeader receipt={receipt} l10n={l10n} />

        <div className="receipt-preview-separator" aria-hidden="true" />

        {/* ── Column Headers ── */}
        <div className="receipt-preview-col-headers">
          <span className="receipt-preview-col-name">{l10n.getString('receipt-preview-col-item', null, 'Item')}</span>
          <span className="receipt-preview-col-qty">{l10n.getString('receipt-preview-col-qty', null, 'Qty')}</span>
          <span className="receipt-preview-col-price">{l10n.getString('receipt-preview-col-price', null, 'Price')}</span>
          <span className="receipt-preview-col-total">{l10n.getString('receipt-preview-col-total', null, 'Total')}</span>
        </div>

        <div className="receipt-preview-separator-thin" aria-hidden="true" />

        {/* ── Line Items ── */}
        <div className="receipt-preview-items">
          {receipt.items.map((item, i) => (
            <div key={i} className="receipt-preview-item">
              <span className="receipt-preview-item-line">
                {formatLine(item.name, item.quantity, item.unitPrice, item.totalPrice)}
              </span>
              {item.note && (
                <span className="receipt-preview-item-note">
                  {item.note}
                </span>
              )}
              {item.taxAmount && (
                <Localized id="receipt-preview-item-tax" vars={{ amount: formatMoney(dtoToMoney(item.taxAmount)) }}>
                  <span className="receipt-preview-item-tax">
                    {'Tax: '}{formatMoney(dtoToMoney(item.taxAmount))}
                  </span>
                </Localized>
              )}
            </div>
          ))}
        </div>

        <div className="receipt-preview-separator" aria-hidden="true" />

        <ReceiptTotals receipt={receipt} l10n={l10n} />

        {/* ── Payments ── */}
        <div className="receipt-preview-payments">
          {receipt.payments.map((pmt, i) => (
            <div key={i} className="receipt-preview-payment-line">
              <span className="receipt-preview-payment-method">{pmt.method}</span>
              <span className="receipt-preview-payment-amount">
                {formatMoney(dtoToMoney(pmt.amount))}
              </span>
            </div>
          ))}
          {receipt.tendersUnavailableNote && (
            <div className="receipt-preview-payment-line">
              <span className="receipt-preview-payment-method">{receipt.tendersUnavailableNote}</span>
            </div>
          )}
          {receipt.payments.map((pmt) =>
            pmt.change ? (
              <div key={`change-${pmt.method}`} className="receipt-preview-payment-line">
                <span className="receipt-preview-payment-method">
                  {l10n.getString('receipt-preview-change', null, 'CHANGE:')}
                </span>
                <span className="receipt-preview-payment-amount">
                  {formatMoney(dtoToMoney(pmt.change))}
                </span>
              </div>
            ) : null,
          )}
        </div>

        <ReceiptBarcodeQr receipt={receipt} l10n={l10n} showBarcode={showBarcode} qrUrl={qrUrl} />

        {/* ── Footer ── */}
        <footer className="receipt-preview-footer">
          {l10n.getString('receipt-preview-thanks', null, 'Thank you for your purchase!')}
        </footer>
      </article>

      <ReceiptActions
        receipt={receipt}
        l10n={l10n}
        loading={loading}
        onPrint={onPrint}
        onSkip={onSkip}
        onIssueTaxInvoice={onIssueTaxInvoice}
        issuingTaxInvoice={issuingTaxInvoice}
      />
    </section>
  );
}

/**
 * Generate a simplified Code128 barcode-like pattern.
 * Uses vertical bars of varying widths proportional to the ASCII values.
 */
function generateBarcodeBars(code: string): string {
  const chars = code.split('');
  const bars = chars.map((c) => {
    const val = c.charCodeAt(0);
    const width = (val % 4) + 1;
    return '█'.repeat(width) + ' '.repeat(5 - width);
  });
  return '  ███ ' + bars.join('') + ' ███  ';
}

/**
 * Generate a simplified QR code module grid for preview.
 * Creates a deterministic pattern based on a hash of the position.
 */
function generateQrModules(size: number): boolean[][] {
  const grid: boolean[][] = [];
  for (let i = 0; i < size; i++) {
    const row: boolean[] = [];
    for (let j = 0; j < size; j++) {
      row.push(false);
    }
    grid.push(row);
  }

  // Finder patterns (3 corners)
  const drawFinder = (ox: number, oy: number) => {
    for (let y = 0; y < 7; y++) {
      for (let x = 0; x < 7; x++) {
        const isOuter = y === 0 || y === 6 || x === 0 || x === 6;
        const isInner = y >= 2 && y <= 4 && x >= 2 && x <= 4;
        if (isOuter || isInner) {
          if (ox + x < size && oy + y < size) {
             
            grid[oy + y]![ox + x] = true;
          }
        }
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(size - 7, 0);
  drawFinder(0, size - 7);

  // Timing patterns
  for (let i = 8; i < size - 8; i++) {
     
    grid[6]![i] = i % 2 === 0;
     
    grid[i]![6] = i % 2 === 0;
  }

  // Data area — scattered modules for visual texture
  for (let y = 9; y < size - 8; y += 2) {
    for (let x = 9; x < size - 8; x += 2) {
       
      grid[y]![x] = ((x * y) % 7) < 3;
    }
  }

  return grid;
}
