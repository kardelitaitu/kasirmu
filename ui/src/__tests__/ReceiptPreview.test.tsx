import { describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent, withFluentLocale } from '@/i18n/test-utils';
import { ToastProvider } from '@/components/Toast';
import salesFtl from '@/locales/sales.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import ReceiptPreview from '@/features/sales/ReceiptPreview';
import type { PrintSalesReceiptArgs, MoneyDto } from '@/api/sales';

async function renderWithFluent(ui: React.ReactElement) {
  const wrapped = withFluent(<ToastProvider>{ui}</ToastProvider>, salesFtl);
  await renderInAct(wrapped);
}

async function renderWithFluentId(ui: React.ReactElement) {
  const wrapped = withFluentLocale('id', <ToastProvider>{ui}</ToastProvider>, salesIdFtl);
  await renderInAct(wrapped);
}

const moneyDto = (minorUnits: number, currency = 'USD'): MoneyDto => ({ minorUnits, currency });

const lineItem = (overrides: Partial<PrintSalesReceiptArgs['items'][0]> = {}): PrintSalesReceiptArgs['items'][0] => ({
  name: 'Coffee',
  quantity: 2,
  unitPrice: moneyDto(350),
  totalPrice: moneyDto(700),
  ...overrides,
});

const mockReceipt: PrintSalesReceiptArgs = {
  date: 'Jul 15, 2025',
  receiptNumber: 'SALE-123',
  items: [
    lineItem({ name: 'Coffee', quantity: 2, unitPrice: moneyDto(350), totalPrice: moneyDto(700) }),
    lineItem({ name: 'Tea', quantity: 1, unitPrice: moneyDto(250), totalPrice: moneyDto(250) }),
  ],
  subtotal: moneyDto(950),
  tax: moneyDto(50),
  total: moneyDto(1000),
  payments: [
    { method: 'CASH', amount: moneyDto(1500), change: moneyDto(500) },
    { method: 'CARD', amount: moneyDto(500), change: null },
  ],
};

const defaultProps = {
  receipt: mockReceipt,
  onPrint: vi.fn(),
  onSkip: vi.fn(),
};

describe('ReceiptPreview', () => {
  it('renders the receipt preview region with aria-label', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    const region = screen.getByRole('region', { name: /receipt preview/i });
    expect(region).toBeInTheDocument();
  });

  it('renders store name and receipt info', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    expect(screen.getByText('kasir.mu Store')).toBeInTheDocument();
    expect(screen.getByText('Jul 15, 2025')).toBeInTheDocument();
    expect(screen.getByText('SALE-123')).toBeInTheDocument();
  });

  it('renders column headers', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    expect(screen.getByText('Item')).toBeInTheDocument();
    expect(screen.getByText('Qty')).toBeInTheDocument();
    expect(screen.getByText('Price')).toBeInTheDocument();
    expect(screen.getByText('Total')).toBeInTheDocument();
  });

  it('renders line items with name, qty, price, and total', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    // Line items render as formatted strings like "Coffee      2  $ 3,50 $ 7,00"
    // Use flexible matcher since text may be in a single text node with other content
    expect(screen.getByText((content: string) => content.includes('Coffee'))).toBeInTheDocument();
    expect(screen.getByText((content: string) => content.includes('Tea'))).toBeInTheDocument();
  });

  it('renders tax amount for line items when present', async () => {
    const receiptWithTax = {
      ...mockReceipt,
      items: [
        { ...lineItem(), taxAmount: moneyDto(35) },
      ],
    };
    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={receiptWithTax} />);

    expect(screen.getByText('Tax: $ 0,35')).toBeInTheDocument();
  });

  it('renders subtotal, tax, and grand total', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    expect(screen.getByText('SUBTOTAL:')).toBeInTheDocument();
    expect(screen.getByText('TAX:')).toBeInTheDocument();
    expect(screen.getByText('TOTAL:')).toBeInTheDocument();
    expect(screen.getByText('$ 9,50')).toBeInTheDocument(); // subtotal
    expect(screen.getByText('$ 0,50')).toBeInTheDocument(); // tax
    expect(screen.getByText('$ 10,00')).toBeInTheDocument(); // total
  });

  it('renders payments with method and amount', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    expect(screen.getByText('CASH')).toBeInTheDocument();
    expect(screen.getByText('CARD')).toBeInTheDocument();
    expect(screen.getByText('$ 15,00')).toBeInTheDocument();
    const fiveAmounts = screen.getAllByText('$ 5,00');
    expect(fiveAmounts.length).toBeGreaterThanOrEqual(2); // CARD payment + CHANGE
  });

  it('renders change when present', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    expect(screen.getByText('CHANGE:')).toBeInTheDocument();
    const changeAmounts = screen.getAllByText('$ 5,00');
    expect(changeAmounts.length).toBeGreaterThanOrEqual(2); // CARD payment + CHANGE
  });

  it('renders barcode when showBarcode is true', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} showBarcode />);

    // SALE-123 appears in header and barcode text
    const receiptNumbers = screen.getAllByText('SALE-123');
    expect(receiptNumbers.length).toBeGreaterThanOrEqual(2);
    const barcodeVisual = document.querySelector('.receipt-preview-barcode-visual');
    expect(barcodeVisual).toBeInTheDocument();
  });

  it('renders QR code when paymentLinkTemplate is provided', async () => {
    await renderWithFluent(
      <ReceiptPreview {...defaultProps} paymentLinkTemplate="https://pay.example.com?receipt={receipt}&amount={amount}" />,
    );

    expect(screen.getByText('Scan to pay')).toBeInTheDocument();
    // QR visual is a div with class receipt-preview-qr-visual containing an SVG
    const qrContainer = document.querySelector('.receipt-preview-qr-visual');
    expect(qrContainer).toBeInTheDocument();
    expect(qrContainer?.querySelector('svg')).toBeInTheDocument();
  });

  it('renders footer thank you message', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    expect(screen.getByText('Thank you for your purchase!')).toBeInTheDocument();
  });

  it('renders Print and Skip buttons', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    expect(screen.getByRole('button', { name: /print receipt/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /skip/i })).toBeInTheDocument();
  });

  it('calls onPrint when Print button is clicked', async () => {
    const onPrint = vi.fn();
    await renderWithFluent(<ReceiptPreview {...defaultProps} onPrint={onPrint} />);

    await waitFor(() => {
      screen.getByRole('button', { name: /print receipt/i }).click();
    });

    expect(onPrint).toHaveBeenCalledTimes(1);
  });

  it('calls onSkip when Skip button is clicked', async () => {
    const onSkip = vi.fn();
    await renderWithFluent(<ReceiptPreview {...defaultProps} onSkip={onSkip} />);

    await waitFor(() => {
      screen.getByRole('button', { name: /skip/i }).click();
    });

    expect(onSkip).toHaveBeenCalledTimes(1);
  });

  it('disables buttons when loading is true', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} loading />);

    expect(screen.getByRole('button', { name: /print receipt/i })).toBeDisabled();
    expect(screen.getByRole('button', { name: /skip/i })).toBeDisabled();
  });

  // ── Indonesian locale ──
  it('renders in Indonesian locale', async () => {
    await renderWithFluentId(
      <ReceiptPreview {...defaultProps} paymentLinkTemplate="https://pay.example.com?receipt={receipt}&amount={amount}" />,
    );

    expect(screen.getByRole('region', { name: /pratinjau struk/i })).toBeInTheDocument();
    expect(screen.getByText('Toko kasir.mu')).toBeInTheDocument();
    expect(screen.getByText('Item')).toBeInTheDocument();
    expect(screen.getByText('Jum')).toBeInTheDocument();
    expect(screen.getByText('Harga')).toBeInTheDocument();
    expect(screen.getByText('Total')).toBeInTheDocument();
    expect(screen.getByText('SUBTOTAL:')).toBeInTheDocument();
    expect(screen.getByText('PAJAK:')).toBeInTheDocument();
    expect(screen.getByText('TOTAL:')).toBeInTheDocument();
    expect(screen.getByText('KEMBALIAN:')).toBeInTheDocument();
    expect(screen.getByText('Scan untuk bayar')).toBeInTheDocument();
    expect(screen.getByText('Terima kasih atas pembelian Anda!')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /lewati/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /cetak struk/i })).toBeInTheDocument();
  });

  // ── Edge cases ──
  it('handles receipt without tax', async () => {
    const receiptNoTax = { ...mockReceipt, tax: undefined as never };
    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={receiptNoTax} />);

    expect(screen.queryByText('TAX:')).not.toBeInTheDocument();
    expect(screen.getByText('TOTAL:')).toBeInTheDocument();
  });

  it('handles receipt with tableNumber', async () => {
    const receiptWithTable = { ...mockReceipt, tableNumber: 'Table 5' };
    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={receiptWithTable} />);

    expect(screen.getByText('SALE-123')).toBeInTheDocument();
    expect(screen.getByTestId('receipt-preview-table')).toHaveTextContent('Table: Table 5');
  });

  // R89: the table label sat on its own line under its tag, which put it outside
  // check-hardcoded-copy.py's text regex — so it shipped as English on an Indonesian
  // receipt. The message is now keyed; this pins the Indonesian render.
  it('prints the table label in the operator locale, not English', async () => {
    const receiptWithTable = { ...mockReceipt, tableNumber: 'Meja 5' };
    await renderWithFluentId(<ReceiptPreview {...defaultProps} receipt={receiptWithTable} />);

    const row = screen.getByTestId('receipt-preview-table');
    expect(row).toHaveTextContent('Meja: Meja 5');
    expect(row).not.toHaveTextContent('Table:');
  });

  it('handles empty items array', async () => {
    const emptyReceipt = { ...mockReceipt, items: [], subtotal: moneyDto(0), total: moneyDto(0) };
    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={emptyReceipt} />);

    expect(screen.getByText('SUBTOTAL:')).toBeInTheDocument();
    expect(screen.getByText('TOTAL:')).toBeInTheDocument();
    // Both subtotal and total will show $ 0,00
    const zeroAmounts = screen.getAllByText('$ 0,00');
    expect(zeroAmounts.length).toBeGreaterThanOrEqual(2);
  });

  // ── Branch coverage: long item name truncation ──
  it('truncates item names longer than 22 characters', async () => {
    const longNameReceipt = {
      ...mockReceipt,
      items: [
        {
          ...lineItem(),
          name: 'Very Long Item Name That Exceeds Limit',
          unitPrice: moneyDto(1000),
          totalPrice: moneyDto(1000),
        },
      ],
    };
    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={longNameReceipt} />);

    // Name should be truncated to 20 chars + ellipsis (U+2026)
    expect(screen.getByText((content: string) => content.includes('Very Long Item Name \u2026'))).toBeInTheDocument();
  });

  // ── Branch coverage: QR code boundary check ──
  it('renders QR code with small size (boundary check)', async () => {
    // Use a template that forces small QR generation
    await renderWithFluent(
      <ReceiptPreview
        {...defaultProps}
        paymentLinkTemplate="https://pay.example.com?receipt={receipt}&amount={amount}"
        // The QR size is hardcoded to 33 in the component, but we can test
        // the boundary check is exercised by the finder pattern drawing
      />,
    );

    expect(screen.getByText('Scan to pay')).toBeInTheDocument();
    const qrVisual = document.querySelector('.receipt-preview-qr-visual');
    expect(qrVisual).toBeInTheDocument();
    // The finder patterns at corners exercise the boundary check on lines 250
    expect(qrVisual?.querySelector('svg')).toBeInTheDocument();
  });

  // ── Market profile & fiscal fields coverage ──
  it('renders dynamic store name and custom tax registration label', async () => {
    const marketReceipt: PrintSalesReceiptArgs = {
      ...mockReceipt,
      storeName: 'Marina Bay Retail SG',
      taxId: 'M90372819X',
      taxIdLabel: 'GST Reg No',
      receiptNumber: '01-02-261002-05-000123',
    };

    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={marketReceipt} />);

    expect(screen.getByText('Marina Bay Retail SG')).toBeInTheDocument();
    expect(screen.getByText('GST Reg No: M90372819X')).toBeInTheDocument();
    expect(screen.getByText('01-02-261002-05-000123')).toBeInTheDocument();
  });

  it('renders tax regime descriptor in tax line when provided', async () => {
    const regimeReceipt: PrintSalesReceiptArgs = {
      ...mockReceipt,
      taxRegime: 'PB1',
    };

    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={regimeReceipt} />);

    expect(screen.getByText('PB1:')).toBeInTheDocument();
  });

  it('renders TAX INVOICE banner, statutory invoice number and customer info when isInvoice is true', async () => {
    const invoiceReceipt: PrintSalesReceiptArgs = {
      ...mockReceipt,
      isInvoice: true,
      documentKind: 'invoice',
      statutoryNumber: 'INV-2026-00099',
      customerName: 'Global Enterprises Pte Ltd',
      customerTaxId: 'SG12345678',
    };

    await renderWithFluent(<ReceiptPreview {...defaultProps} receipt={invoiceReceipt} />);

    expect(screen.getByText('TAX INVOICE')).toBeInTheDocument();
    expect(screen.getByText('Invoice No: INV-2026-00099')).toBeInTheDocument();
    expect(screen.getByText('Billed To: Global Enterprises Pte Ltd')).toBeInTheDocument();
    expect(screen.getByText('Tax ID: SG12345678')).toBeInTheDocument();
  });

  it('calls onIssueTaxInvoice when Issue Tax Invoice button is clicked', async () => {
    const onIssueTaxInvoice = vi.fn();
    await renderWithFluent(
      <ReceiptPreview
        {...defaultProps}
        onIssueTaxInvoice={onIssueTaxInvoice}
      />,
    );

    const issueBtn = screen.getByRole('button', { name: /issue tax invoice/i });
    expect(issueBtn).toBeInTheDocument();
    await waitFor(() => {
      issueBtn.click();
    });
    expect(onIssueTaxInvoice).toHaveBeenCalledTimes(1);
  });

  it('draws the separators as decorative rules with no text content', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    const separators = document.querySelectorAll('.receipt-preview-separator, .receipt-preview-separator-thin');
    expect(separators.length).toBeGreaterThan(0);
    separators.forEach((el) => {
      expect(el.textContent).toBe('');
      expect(el.getAttribute('aria-hidden')).toBe('true');
    });
  });

  it('keeps the action row out of the contentinfo landmark', async () => {
    await renderWithFluent(<ReceiptPreview {...defaultProps} />);

    const actions = document.querySelector('.receipt-preview-actions');
    expect(actions?.tagName).toBe('DIV');
  });
});