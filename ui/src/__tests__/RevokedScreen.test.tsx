// ── RevokedScreen tests ─────────────────────────────────────────────
//
// WHY THIS FILE EXISTS. Both shell suites mock this screen out
// (AppShell.test.tsx:23, TabletAppShell.test.tsx:40) so that they can assert the
// SHELL routes to it. Nothing then tested the screen: its export path had zero
// coverage anywhere, and `exportDataWithoutSession` has exactly one caller — this
// component — so an untested screen meant an untested command.
//
// The screen carries a documented promise (ADR #58 §2.6): a revoked merchant can
// still VIEW AND EXPORT their own data even though §2.5 refuses every session.
// That promise is what these tests hold up.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, screen, waitFor, fireEvent } from '@testing-library/react';
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import RevokedScreen from '@/features/auth/RevokedScreen';
import { DATA_TYPES } from '@/features/settings/dataManagementModel';
import type * as ToastModule from '@/components/Toast';
import sharedFtl from '@/locales/shared.ftl?raw';

const mockPickExportPath = vi.fn();
const mockExport = vi.fn();
const mockAddToast = vi.fn();

vi.mock('@/api/data', () => ({
  pickExportPath: (...args: unknown[]) => mockPickExportPath(...args),
  exportDataWithoutSession: (...args: unknown[]) => mockExport(...args),
}));

vi.mock('@/components/StatusBar', () => ({
  default: () => <div data-testid="status-bar" />,
}));

vi.mock('@/components/Toast', async (importOriginal) => {
  const actual = await importOriginal<typeof ToastModule>();
  return {
    ...actual,
    useToast: () => ({ addToast: (...args: unknown[]) => mockAddToast(...args) }),
  };
});

beforeEach(() => {
  mockPickExportPath.mockReset();
  mockExport.mockReset();
  mockAddToast.mockReset();
});

const renderScreen = () => renderWithProvidersSync(<RevokedScreen />, sharedFtl);

// The package is encrypted with a merchant-chosen password: the core export
// REFUSES an empty/blank one (B50, salt is in the plaintext header), so a
// screen that sends '' can never export. Every export-driving test must
// therefore fill the password fields first, exactly as the merchant does.
const fillExportPassword = (value = 'merchant-pass-1', confirm = value) => {
  fireEvent.change(screen.getByLabelText(/^export password$/i), { target: { value } });
  fireEvent.change(screen.getByLabelText(/confirm export password/i), {
    target: { value: confirm },
  });
};

describe('RevokedScreen — the revoked merchant can still get their data out', () => {
  it('renders the suspension notice and an export control', () => {
    renderScreen();

    expect(screen.getByTestId('revoked-screen')).toBeInTheDocument();
    // The screen is headed and the control is named, so a reader can act on it.
    expect(screen.getByRole('heading', { name: /Account suspended/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Export all local store data/i })).toBeInTheDocument();

    // The aria-label REPLACES the visible text as the accessible name, so a
    // screen-reader user hears the descriptive sentence rather than the button's
    // four visible words. Asserted because this is a deliberate choice: dropping
    // the attribute would silently downgrade the announcement to "Export my data"
    // with no test noticing.
    const button = screen.getByRole('button', { name: /Export all local store data/i });
    expect(button).toHaveAttribute(
      'aria-label',
      'Export all local store data to an encrypted package',
    );
  });

  it('opens ONE save dialog when Export is double-tapped', async () => {
    // Two taps would open two native save dialogs and could start two whole-database
    // exports at once — on the one screen that exists to get a locked-out merchant's
    // data out.
    let release: ((v: string | null) => void) | undefined;
    mockPickExportPath.mockReturnValue(new Promise((res) => { release = res; }));
    mockExport.mockResolvedValue({ path: '/tmp/x.kasirpkg', sizeBytes: 1 });
    renderScreen();
    fillExportPassword();

    const btn = screen.getByRole('button', { name: /Export all local store data/i });
    await act(async () => {
      fireEvent.click(btn);
      fireEvent.click(btn);
    });

    release?.('/tmp/x.kasirpkg');
    await waitFor(() => expect(mockPickExportPath).toHaveBeenCalledTimes(1));
  });

  it('exports every data type the promise covers, with the picked output path', async () => {
    mockPickExportPath.mockResolvedValue('/tmp/merchant-export.kasirpkg');
    mockExport.mockResolvedValue({ path: '/tmp/merchant-export.kasirpkg', sizeBytes: 1 });
    renderScreen();
    fillExportPassword();

    fireEvent.click(screen.getByRole('button', { name: /Export all local store data/i }));

    await waitFor(() => {
      expect(mockExport).toHaveBeenCalledTimes(1);
    });
    // The four types are the promise's shape: a merchant locked out of selling
    // must still recover sales, products, customers and settings. Stock travels
    // inside the product rows, which is why there is no `inventory` arm — and the
    // bridge now refuses a token that names no arm (BRIDGE-EXPORT-TYPES-UNKNOWN-01), so asking for one
    // would fail this export instead of quietly omitting it.
    expect(mockExport).toHaveBeenCalledWith({
      types: ['sales', 'products', 'customers', 'settings'],
      password: 'merchant-pass-1',
      output_path: '/tmp/merchant-export.kasirpkg',
    });

    // Detector for the same drift in either direction: every token this screen
    // sends must be one the wizard can also select, i.e. a real export arm.
    const sent = (mockExport.mock.calls[0]?.[0] as { types: string[] }).types;
    const known = DATA_TYPES.map((t) => t.key as string);
    for (const type of sent) {
      expect(known, `RevokedScreen sent "${type}", which no export arm matches`).toContain(type);
    }
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'success' }),
      );
    });
  });

  it('does NOT export when the merchant cancels the file picker', async () => {
    // pickExportPath resolves null when the user dismisses the dialog. Exporting
    // anyway would write a package the merchant never chose a home for.
    mockPickExportPath.mockResolvedValue(null);
    renderScreen();
    fillExportPassword();

    fireEvent.click(screen.getByRole('button', { name: /Export all local store data/i }));

    await waitFor(() => {
      expect(mockPickExportPath).toHaveBeenCalled();
    });
    expect(mockExport).not.toHaveBeenCalled();
    // And the control must come back, not stay stuck in its exporting state.
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Export all local store data/i })).not.toBeDisabled();
    });
  });

  it('reports a failed export without leaking the backend error text', async () => {
    // ERR-10: raw backend text must never reach a user-facing surface. The toast
    // goes through plainErrorMessage, so the SQL/identifier a Rust error can carry
    // does not appear.
    mockPickExportPath.mockResolvedValue('/tmp/x.kasirpkg');
    mockExport.mockRejectedValue(new Error('SQLITE_ERROR: no such table: secret_table'));
    renderScreen();
    fillExportPassword();

    fireEvent.click(screen.getByRole('button', { name: /Export all local store data/i }));

    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'error' }),
      );
    });
    const toast = mockAddToast.mock.calls.find((c) => (c[0] as { type: string }).type === 'error')![0] as { message: string };
    expect(toast.message).not.toContain('secret_table');
    expect(toast.message).not.toContain('SQLITE_ERROR');
  });

  it('disables the control while an export is in flight', async () => {
    // Exporting is slow and writes a file; a second click must not start a second
    // export over the same path.
    let release: (v: unknown) => void = () => {};
    mockPickExportPath.mockResolvedValue('/tmp/slow.kasirpkg');
    mockExport.mockReturnValue(new Promise((r) => { release = r; }));
    renderScreen();
    fillExportPassword();

    fireEvent.click(screen.getByRole('button', { name: /Export all local store data/i }));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Export all local store data/i })).toBeDisabled();
    });
    release({ path: '/tmp/slow.kasirpkg' });
  });

  it('refuses a short or mismatched export password before opening the picker', async () => {
    // Same rule as the settings export wizard (>= 8, confirmed): an
    // unconfirmed password the merchant mistyped would encrypt their only
    // copy of the data under a key nobody knows, and a short one is the
    // weak-key shape B50 exists to prevent at the empty end.
    renderScreen();
    const btn = screen.getByRole('button', { name: /Export all local store data/i });

    fillExportPassword('short');
    fireEvent.click(btn);
    expect(mockPickExportPath).not.toHaveBeenCalled();
    expect(mockExport).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' }));

    fillExportPassword('merchant-pass-1', 'merchant-pass-2');
    fireEvent.click(btn);
    expect(mockPickExportPath).not.toHaveBeenCalled();
    expect(mockExport).not.toHaveBeenCalled();
  });
});
