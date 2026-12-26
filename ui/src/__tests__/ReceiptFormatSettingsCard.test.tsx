/**
 * @file ReceiptFormatSettingsCard.test.tsx
 * @description The statutory-content editor (W2-C): the card must submit the
 * whole ReceiptContentArgs record through set_receipt_content_scoped, seeded
 * from the effective read and updated by the picker/footer/decimal controls.
 */

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import { ReceiptFormatSettingsCard } from '@/features/settings/screens/ReceiptFormatSettingsCard';
import settingsFtl from '@/locales/settings.ftl?raw';

const mocks = vi.hoisted(() => ({
  getFormat: vi.fn(),
  setContent: vi.fn(),
  setLayout: vi.fn(),
}));

vi.mock('@/api/receipt-format', () => ({
  getReceiptFormatScoped: (...args: unknown[]) => mocks.getFormat(...args),
  setReceiptContentScoped: (...args: unknown[]) => mocks.setContent(...args),
  setReceiptLayoutScoped: (...args: unknown[]) => mocks.setLayout(...args),
}));
vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: vi.fn(() => Promise.resolve({ id: 'loc-1' })),
}));
const wsBox = vi.hoisted(() => ({ token: 'tok-1' as string | null }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsBox.token }),
}));

/** A full effective-format read; the real wire mirrors the core serde. */
const EFFECTIVE = {
  content: {
    requiredFields: ['store_name', 'tax_id'],
    footerText: 'thank you',
    showTax: true,
    showCurrency: false,
    decimalSeparator: 'dot',
  },
  contentSource: 'entity',
  layout: {
    paperWidthMm: 58,
    marginTopMm: 2,
    marginBottomMm: 1,
    marginLeftMm: 0,
    marginRightMm: 0,
    showLogo: true,
    printCopies: 1,
    showTableNumber: false,
    footerNote: null,
  },
  layoutSource: 'workspace',
};

function renderCard() {
  return renderWithProvidersSync(<ReceiptFormatSettingsCard />, settingsFtl);
}

beforeEach(() => {
  mocks.getFormat.mockReset();
  mocks.setContent.mockReset();
  mocks.setLayout.mockReset();
  wsBox.token = 'tok-1';
  mocks.getFormat.mockResolvedValue(EFFECTIVE);
  mocks.setContent.mockResolvedValue(EFFECTIVE);
  mocks.setLayout.mockResolvedValue(EFFECTIVE);
});

describe('ReceiptFormatSettingsCard statutory-content editor', () => {
  it('seeds the editor from the effective content read', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByLabelText('Footer text')).toHaveValue('thank you');
    });
    expect(screen.getByLabelText('Tax registration')).toBeChecked();
    expect(screen.getByLabelText('Tax')).not.toBeChecked();
    expect(screen.getByLabelText('Items')).not.toBeChecked();
  });

  it('submits the whole content record on save', async () => {
    renderCard();
    const footer = await screen.findByLabelText('Footer text');
    fireEvent.change(footer, { target: { value: 'statutory footer' } });
    fireEvent.click(screen.getByLabelText('Items'));
    fireEvent.click(screen.getByRole('button', { name: 'Save statutory content' }));
    await waitFor(() => {
      expect(mocks.setContent).toHaveBeenCalledTimes(1);
    });
    expect(mocks.setContent).toHaveBeenCalledWith(
      'tok-1',
      expect.objectContaining({
        footerText: 'statutory footer',
        showTax: true,
        showCurrency: false,
        decimalSeparator: 'dot',
      }),
    );
    const args = mocks.setContent.mock.calls[0]?.[1] as { requiredFields: string[] };
    expect(args.requiredFields).toContain('items');
    expect(args.requiredFields).toContain('store_name');
    expect(args.requiredFields).toContain('tax_id');
  });

  it('writes once per document when each save button is double-tapped', async () => {
    // Both saves are last-write-wins over their own keys, so a replay cannot corrupt the
    // stored format. What it CAN do is share one \`saveError\` / \`saved\` pair between two
    // in-flight writes and show the operator the failure of the tap that raced. Each save
    // carries its own ref, so neither can block the other.
    renderCard();
    await screen.findByLabelText('Footer text');

    const contentBtn = screen.getByRole('button', { name: 'Save statutory content' });
    await act(async () => {
      fireEvent.click(contentBtn);
      fireEvent.click(contentBtn);
    });
    await waitFor(() => expect(mocks.setContent).toHaveBeenCalledTimes(1));

    const layoutBtn = screen.getByRole('button', { name: 'Save receipt format' });
    await act(async () => {
      fireEvent.click(layoutBtn);
      fireEvent.click(layoutBtn);
    });
    await waitFor(() => expect(mocks.setLayout).toHaveBeenCalledTimes(1));
  });

  it('renders both save actions distinctly', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save statutory content' })).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: 'Save receipt format' })).toBeInTheDocument();
  });

  it('names inherited content and a terminal-level layout as provenance', async () => {
    mocks.getFormat.mockResolvedValue({
      ...EFFECTIVE,
      contentSource: 'legacy',
      layoutSource: 'terminal',
    });
    renderCard();
    await screen.findByLabelText('Footer text');
    expect(screen.getByText('Inherited from store defaults')).toBeInTheDocument();
    expect(screen.getByText('Set at this terminal')).toBeInTheDocument();
  });

  it('falls back to not-configured for a provenance it does not know', async () => {
    mocks.getFormat.mockResolvedValue({
      ...EFFECTIVE,
      contentSource: 'mystery',
      layoutSource: 'mystery',
    });
    renderCard();
    await screen.findByLabelText('Footer text');
    expect(screen.getAllByText('Not configured')).toHaveLength(2);
    expect(screen.queryByText('No market content configured.')).toBeNull();
  });

  it('says no market content is configured when the source is literally unset', async () => {
    mocks.getFormat.mockResolvedValue({ ...EFFECTIVE, contentSource: 'unset' });
    renderCard();
    await screen.findByLabelText('Footer text');
    expect(screen.getByText('No market content configured.')).toBeInTheDocument();
    expect(screen.getByText('Not configured')).toBeInTheDocument();
  });

  it('reports a refused format read without quoting the backend', async () => {
    mocks.getFormat.mockRejectedValue(new Error('db is locked'));
    renderCard();
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Could not load the receipt format.');
    expect(alert).not.toHaveTextContent('db is locked');
  });

  it('reads nothing at all while there is no session', async () => {
    wsBox.token = null;
    renderCard();
    await act(async () => {
      await Promise.resolve();
    });
    expect(mocks.getFormat).not.toHaveBeenCalled();
    expect(screen.getByText('Loading…')).toBeInTheDocument();
  });

  it('keeps the draft on screen when the layout write is refused', async () => {
    mocks.setLayout.mockRejectedValue(new Error('boom'));
    renderCard();
    await screen.findByLabelText('Footer text');
    fireEvent.click(screen.getByRole('button', { name: 'Save receipt format' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Could not save the receipt format.');
    expect(screen.getByLabelText('Paper width (mm, 20–120)')).toHaveValue(58);
  });

  it('reports a refused statutory write separately from the layout one', async () => {
    mocks.setContent.mockRejectedValue(new Error('boom'));
    renderCard();
    await screen.findByLabelText('Footer text');
    fireEvent.click(screen.getByRole('button', { name: 'Save statutory content' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Could not save the statutory content.');
    expect(mocks.setLayout).not.toHaveBeenCalled();
  });

  it('sends the switches and separator the operator picked, and can untick a required element', async () => {
    renderCard();
    await screen.findByLabelText('Footer text');
    fireEvent.click(screen.getByLabelText('Print tax line'));
    fireEvent.click(screen.getByLabelText('Currency symbol prefix'));
    fireEvent.change(screen.getByLabelText('Decimal separator'), { target: { value: 'comma' } });
    fireEvent.click(screen.getByLabelText('Store name'));
    fireEvent.click(screen.getByRole('button', { name: 'Save statutory content' }));
    await waitFor(() => expect(mocks.setContent).toHaveBeenCalledTimes(1));
    const args = mocks.setContent.mock.calls[0]?.[1] as {
      requiredFields: string[];
      showTax: boolean;
      showCurrency: boolean;
      decimalSeparator: string;
    };
    expect(args.showTax).toBe(false);
    expect(args.showCurrency).toBe(true);
    expect(args.decimalSeparator).toBe('comma');
    expect(args.requiredFields).toEqual(['tax_id']);
  });

  it('carries every edited layout field into the write, blanks included', async () => {
    renderCard();
    await screen.findByLabelText('Footer text');
    fireEvent.change(screen.getByLabelText('Paper width (mm, 20–120)'), { target: { value: '80' } });
    const top = screen.getByLabelText('Top margin (mm)');
    fireEvent.change(top, { target: { value: '3' } });
    fireEvent.change(top, { target: { value: '' } });
    fireEvent.change(screen.getByLabelText('Bottom margin (mm)'), { target: { value: '4' } });
    fireEvent.click(screen.getByLabelText('Show table number'));
    fireEvent.click(screen.getByLabelText('Print store logo'));
    expect(screen.queryByText('Receipt format saved.')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Save receipt format' }));
    await waitFor(() => expect(mocks.setLayout).toHaveBeenCalledTimes(1));
    expect(mocks.setLayout.mock.calls[0]?.[1]).toBe('loc-1');
    expect(mocks.setLayout.mock.calls[0]?.[2]).toMatchObject({
      paperWidthMm: 80,
      marginTopMm: null,
      marginBottomMm: 4,
      showTableNumber: true,
      showLogo: false,
    });
    expect(await screen.findByText('Receipt format saved.')).toBeInTheDocument();
  });

  it('names an inherited layout as inherited', async () => {
    mocks.getFormat.mockResolvedValue({ ...EFFECTIVE, layoutSource: 'legacy' });
    renderCard();
    await screen.findByLabelText('Footer text');
    expect(screen.getByText('Inherited from store defaults')).toBeInTheDocument();
  });

  it('explains there is nothing to configure when the workspace has no location yet', async () => {
    const locations = await import('@/api/locations');
    vi.mocked(locations.getPrimaryLocationScoped).mockResolvedValueOnce(null);
    renderCard();
    expect(await screen.findByText('No location to configure yet.')).toBeInTheDocument();
    expect(mocks.getFormat).not.toHaveBeenCalled();
  });
});
