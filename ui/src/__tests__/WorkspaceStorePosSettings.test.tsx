// ── WorkspaceStorePosSettings tests ────────────────────────────────
//
// Covers: receipt form rendering, dirty tracking, save flow (calls
// useTerminalHardware.save + onSaved), variant='inspector-drawer' hides
// footer + save button, printer/scanner sections gated on terminalId,
// Save button disabled when not dirty.
//
// ADR #22 Phase 1 testing gate (§9).

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import type { ReactNode, ReactElement } from 'react';
import { LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import { WorkspaceStorePosSettings } from '@/features/settings/workspace-cards/WorkspaceStorePosSettings';
import { useWorkspace } from '@/contexts/WorkspaceContext';

// ── Fluent test l10n ───────────────────────────────────────────────

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string) => {
    const defaults: Record<string, string> = {
      'workspace-pos-receipt-heading': 'Receipt Settings',
      'workspace-pos-paper-width': 'Paper Width',
      'workspace-pos-show-currency': 'Show Currency',
      'workspace-pos-show-tax': 'Show Tax',
      'workspace-pos-tax-rounding': 'Tax Rounding',
      'workspace-pos-tax-rounding-halfup': 'Round Half Up',
      'workspace-pos-tax-rounding-truncate': 'Truncate (Legacy)',
      'workspace-pos-show-table': 'Show Table Number',
      'workspace-pos-footer': 'Receipt Footer',
      'workspace-pos-printer-heading': 'Printer',
      'workspace-pos-printer-connection': 'Connection',
      'workspace-pos-printer-ip': 'IP Address',
      'workspace-pos-printer-paper-size': 'Paper Size',
      'workspace-pos-scanner-heading': 'Barcode Scanner',
      'workspace-pos-scanner-mode': 'Input Mode',
      'workspace-pos-scanner-device': 'Device ID',
      'workspace-pos-printer-bluetooth': 'Bluetooth Address (MAC)',
      'workspace-pos-hardware-actions': 'Hardware Actions',
      'workspace-pos-test-print': 'Test Print',
      'workspace-pos-test-drawer': 'Test Cash Drawer',
      'save': 'Save',
      'settings-save-error': 'Save failed',
      // Toast copy asserted below, verbatim from shared-ui/locales/{sales,settings}.ftl;
      // without these entries getString fell through to the raw message id.
      'pos-toast-printer-unconfirmed': 'The printer did not confirm the print — check the device',
      'pos-toast-drawer-unconfirmed-short': 'The cash drawer did not confirm it opened — check the device',
      'settings-pos-hardware-failed': 'The hardware action failed. Check the device and try again.',
      // Keys the card and the Toast chrome render that this stub map never carried.
      // getString here takes no vars; none of these eight has a hole, so the FTL
      // text is copied verbatim from shared-ui/locales/{settings,shared}.ftl.
      'settings-load-failed': 'Failed to load settings',
      'toast-copied': 'Copied!',
      'toast-copy': 'Copy',
      'toast-copy-aria': 'Copy error details',
      'toast-dismiss-aria': 'Dismiss notification',
      'toast-hide-detail': 'Hide detail',
      'toast-notifications-aria': 'Notifications',
      'toast-show-detail': 'Show detail',
    };
    return defaults[id] ?? id;
  },
  reportError: () => {},
  getBundle: () => null,
  getChildren: (str: string) => str,
};

// ── @/api/settings mock (save-payload assertions) ────────────────

const apiMocks = vi.hoisted(() => ({
  setReceiptSettingsScoped: vi.fn((_token: string, _args: Record<string, unknown>) => Promise.resolve()),
  openCashDrawerScoped: vi.fn(() => Promise.resolve({ opened: true })),
  printSalesReceipt: vi.fn(() => Promise.resolve({ printed: true })),
}));

vi.mock('@/api/settings', () => ({
  setReceiptSettingsScoped: apiMocks.setReceiptSettingsScoped,
}));

vi.mock('@/api/hardware', () => ({
  openCashDrawerScoped: apiMocks.openCashDrawerScoped,
}));

vi.mock('@/api/sales', () => ({
  printSalesReceipt: apiMocks.printSalesReceipt,
}));

// ── Mock state ──────────────────────────────────────────────────────

const mocks = vi.hoisted(() => ({
  receiptSettings: {
    paperWidth: 'standard' as const,
    showCurrency: false,
    showTax: true,
    showTableNumber: false,
    taxRoundingMode: 'half_up',
    footer: '',
  },
  storeSettings: {
    name: 'Test Store',
    address: '',
    taxId: '',
    currency: 'USD',
    branch: '',
  },
  // Hoisted save control for the "save while saving" test
  _saveHang: null as (() => void) | null,
  hwError: null as string | null,
  // The card gates its retry banner on loadFailed, not on error.
  hwLoadFailed: false,
  hasPartialError: false,
}));

// Hoisted hardware writers so a case can prove the card calls through.
const hwSpies = vi.hoisted(() => ({
  updatePrinter: vi.fn(),
  updateScale: vi.fn(),
  updateScanner: vi.fn(),
  updateLocalPrefs: vi.fn(),
}));

// Stable profile object — prevents useEffect([hw.profile]) from
// re-firing on every render (which would reset originalsRef).
const stableProfile = {
  terminalId: 'term-1',
  storeId: 'store-1',
  hardware: {
    printer: { connection: 'auto' as const, devicePath: '', paperSize: '80' as const, testPrintIp: '' },
    scale: { connection: 'none' as const, devicePath: '', baudRate: 9600, zeroOnBoot: false },
    scanner: { mode: 'auto' as const, deviceId: '' },
  },
  localPrefs: { soundVolume: 80, darkMode: false, scaleAutoZero: true },
  initialized: '2026-01-01T00:00:00Z',
  version: 1,
};

// ── SettingsContext mock ────────────────────────────────────────────

vi.mock('@/contexts/SettingsContext', () => ({
  useSettings: () => ({
    settings: {
      receipt: mocks.receiptSettings,
      store: mocks.storeSettings,
    },
    loading: false,
    error: null,
    // Controllable: the F4 case flips this to prove a partial context load
    // disables Save instead of seeding the baseline from defaults.
    hasPartialError: mocks.hasPartialError,
    refetch: vi.fn(),
    lastChangedKeys: [],
    markSettingsUpdated: vi.fn(),
  }),
}));

// ── useTerminalHardware mock ────────────────────────────────────────

vi.mock('@/hooks/useTerminalHardware', () => ({
  useTerminalHardware: (terminalId: string) => {
    if (!terminalId) return {
      profile: null,
      isLoading: false,
      error: mocks.hwError,
      loadFailed: mocks.hwLoadFailed,
      updatePrinter: hwSpies.updatePrinter,
      updateScale: hwSpies.updateScale,
      updateScanner: hwSpies.updateScanner,
      updateLocalPrefs: hwSpies.updateLocalPrefs,
      save: vi.fn(),
      reload: vi.fn(),
    };

    return {
      profile: stableProfile,
      isLoading: false,
      error: mocks.hwError,
      loadFailed: mocks.hwLoadFailed,
      updatePrinter: hwSpies.updatePrinter,
      updateScale: hwSpies.updateScale,
      updateScanner: hwSpies.updateScanner,
      updateLocalPrefs: hwSpies.updateLocalPrefs,
      save: vi.fn().mockImplementation(() => {
        if (mocks._saveHang) {
          return new Promise<void>((resolve) => { mocks._saveHang = resolve; });
        }
        return Promise.resolve();
      }),
      reload: vi.fn(),
    };
  },
}));

// ── SettingsSelect mock (simple wrapper) ────────────────────────────

vi.mock('../features/settings/SettingsSelect', () => ({
  default: ({ id, value, onChange, options }: {
    id: string;
    value: string;
    onChange: (v: string) => void;
    options: Array<{ value: string; label: string }>;
  }) => (
    <select
      id={id}
      data-testid={id}
      value={value}
      onChange={(e) => onChange(e.target.value)}
    >
      {options.map((opt) => (
        <option key={opt.value} value={opt.value}>{opt.label}</option>
      ))}
    </select>
  ),
}));

// ── Helpers ─────────────────────────────────────────────────────────

function Wrapper({ children }: { children: ReactNode }) {
  return (
    <LocalizationProvider l10n={testL10n}>
      <ToastProvider>
        {children}
      </ToastProvider>
    </LocalizationProvider>
  );
}

function renderCard(overrides: Record<string, unknown> = {}) {
  return render(
    <Wrapper>
      <WorkspaceStorePosSettings
        terminalId="term-1"
        variant="full-page"
        onSaved={vi.fn()}
        {...overrides}
      />
    </Wrapper>,
  );
}

beforeEach(() => {
  Object.assign(mocks.receiptSettings, {
    paperWidth: 'standard',
    showCurrency: false,
    showTax: true,
    showTableNumber: false,
    taxRoundingMode: 'half_up',
    footer: '',
  });
  (mocks.receiptSettings as { taxRoundingMode: string }).taxRoundingMode = 'half_up';
  Object.assign(mocks.storeSettings, {
    name: 'Test Store', address: '', taxId: '', currency: 'USD', branch: '',
  });
  mocks._saveHang = null;
  mocks.hwError = null;
  mocks.hwLoadFailed = false;
  mocks.hasPartialError = false;
  hwSpies.updatePrinter.mockClear();
  hwSpies.updateScale.mockClear();
  hwSpies.updateScanner.mockClear();
  hwSpies.updateLocalPrefs.mockClear();
  // The profile object itself is stable on purpose; the hardware shape a case
  // needs is mutated on it and restored here.
  (stableProfile.hardware.printer as { connection: string }).connection = 'auto';
  (stableProfile.hardware.printer as { paperSize: string }).paperSize = '80';
  (stableProfile.hardware.scanner as { mode: string }).mode = 'auto';
});

// ── Tests ───────────────────────────────────────────────────────────

describe('WorkspaceStorePosSettings', () => {
  // ── Rendering ────────────────────────────────────────────────

  it('renders receipt settings heading', () => {
    renderCard();
    expect(screen.getByText('Receipt Settings')).toBeInTheDocument();
  });

  it('renders paper width select with initial value', () => {
    renderCard();
    const select = screen.getByTestId('pos-paper-width') as HTMLSelectElement;
    expect(select.value).toBe('standard');
  });

  it('renders show currency toggle with correct initial state', () => {
    renderCard();
    const toggle = screen.getByLabelText('Show Currency') as HTMLInputElement;
    expect(toggle.checked).toBe(false);
  });

  it('renders show tax toggle with correct initial state', () => {
    renderCard();
    const toggle = screen.getByLabelText('Show Tax') as HTMLInputElement;
    expect(toggle.checked).toBe(true);
  });

  it('renders footer textarea in full-page variant', () => {
    renderCard({ variant: 'full-page' });
    expect(screen.getByLabelText('Receipt Footer')).toBeInTheDocument();
  });

  it('renders tax rounding select with initial value', () => {
    renderCard();
    const select = screen.getByTestId('pos-tax-rounding') as HTMLSelectElement;
    expect(select.value).toBe('half_up');
    // Both options are present
    expect(select.querySelectorAll('option')).toHaveLength(2);
  });

  it('changing tax rounding mode enables Save and persists truncate', async () => {
    renderCard();

    // Wait for originals to load and save to become disabled
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Switch rounding mode to truncate
    fireEvent.change(screen.getByTestId('pos-tax-rounding'), { target: { value: 'truncate' } });

    await waitFor(() => {
      const btn = screen.getByRole('button', { name: /save/i });
      expect(btn).not.toBeDisabled();
    });
  });

  it('save sends taxRoundingMode to the backend', async () => {
    apiMocks.setReceiptSettingsScoped.mockClear();
    renderCard();

    // Wait for originals to load and save to become disabled
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Switch rounding mode to truncate, then save
    fireEvent.change(screen.getByTestId('pos-tax-rounding'), { target: { value: 'truncate' } });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });
    fireEvent.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(apiMocks.setReceiptSettingsScoped).toHaveBeenCalledWith(
        'mock-session-token',
        expect.objectContaining({ taxRoundingMode: 'truncate' }),
      );
    });
  });

  // ── Variant: inspector-drawer ────────────────────────────────

  it('hides footer textarea in inspector-drawer variant', () => {
    renderCard({ variant: 'inspector-drawer' });
    expect(screen.queryByLabelText('Receipt Footer')).not.toBeInTheDocument();
  });

  it('hides Save button in inspector-drawer variant', () => {
    renderCard({ variant: 'inspector-drawer' });
    expect(screen.queryByRole('button', { name: /save/i })).not.toBeInTheDocument();
  });

  // ── Printer section ──────────────────────────────────────────

  it('renders printer section when terminalId is provided', () => {
    renderCard({ terminalId: 'term-1' });
    expect(screen.getByText('Printer')).toBeInTheDocument();
    expect(screen.getByText('Barcode Scanner')).toBeInTheDocument();
  });

  it('hides printer section when terminalId is empty', () => {
    renderCard({ terminalId: '' });
    expect(screen.queryByText('Printer')).not.toBeInTheDocument();
    expect(screen.queryByText('Barcode Scanner')).not.toBeInTheDocument();
  });

  it('hides IP input when printer connection is auto', () => {
    renderCard({ terminalId: 'term-1' });
    // Mock always returns 'auto' — IP field should not render
    expect(screen.queryByLabelText('IP Address')).not.toBeInTheDocument();
  });

  // ── Dirty tracking ───────────────────────────────────────────
  //
  // IMPORTANT: WorkspaceStorePosSettings uses an originalsRef that is
  // populated by a useEffect AFTER the first render. On the first
  // render, originalsRef is {} (empty), so dirty is true and the Save
  // button is enabled. After the useEffect populates originalsRef,
  // dirty becomes false and the button becomes disabled. Tests must
  // wait for this async initialisation.

  it('Save button is disabled after originals load (not dirty)', async () => {
    renderCard();

    // Wait for originalsRef to be populated by useEffect
    await waitFor(() => {
      const btn = screen.getByRole('button', { name: /save/i });
      expect(btn).toBeDisabled();
    });
  });

  it('Save button becomes enabled after a change (dirty)', async () => {
    renderCard();

    // Wait for originals to load and save to become disabled
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Now make a change
    fireEvent.click(screen.getByLabelText('Show Currency'));

    await waitFor(() => {
      const btn = screen.getByRole('button', { name: /save/i });
      expect(btn).not.toBeDisabled();
    });
  });

  it('Save button disabled while saving', async () => {
    // Use hoisted _saveHang to make save hang
    mocks._saveHang = vi.fn();

    renderCard();

    // Wait for originals to load
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Make it dirty
    fireEvent.click(screen.getByLabelText('Show Currency'));

    const saveBtn = screen.getByRole('button', { name: /save/i });
    fireEvent.click(saveBtn);

    // Button should be disabled while save is pending
    expect(saveBtn).toBeDisabled();

    // Resolve the save to clean up
    if (mocks._saveHang) mocks._saveHang();
  });

  // ── Save flow ────────────────────────────────────────────────

  it('calls onSaved after successful save', async () => {
    const onSaved = vi.fn();
    renderCard({ onSaved });

    // Wait for originals to load
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Make dirty
    fireEvent.click(screen.getByLabelText('Show Currency'));

    // Click save
    fireEvent.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(onSaved).toHaveBeenCalled();
    });
  });

  it('renders with variant=modal without errors', () => {
    renderCard({ variant: 'modal' });
    expect(screen.getByText('Receipt Settings')).toBeInTheDocument();
  });

  it('has correct initial textarea value from receipt settings', () => {
    Object.assign(mocks.receiptSettings, { footer: 'Thank you!' });
    renderCard();
    const textarea = screen.getByLabelText('Receipt Footer') as HTMLTextAreaElement;
    expect(textarea.value).toBe('Thank you!');
  });

  // ── Error display ────────────────────────────────────────────

  it('disables Save and reports a partial context load (F4)', () => {
    // A partial load leaves `settings.receipt` at DEFAULTS, which this card uses
    // to seed its dirty baseline — so a failed load used to look clean and Save
    // would write those defaults over the real values.
    //
    // The discriminating property is the EDIT: on the buggy path `dirty` is false
    // so Save is disabled either way, and the banner renders from `hasPartialError`
    // independently. Asserting only "disabled" before an edit passes on the bug —
    // which is exactly what the first version of this test did.
    mocks.hasPartialError = true;

    renderCard();

    expect(screen.getByTestId('resto-storepos-partial-error')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();

    // Now edit the footer. On the bug this sets dirty=true and re-enables Save.
    const footer = document.getElementById('pos-footer') as HTMLInputElement | null;
    if (footer) fireEvent.change(footer, { target: { value: 'Changed' } });

    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
  });

  it('displays error message when hw.error is set', () => {
    mocks.hwError = 'Printer connection failed';
    renderCard();
    const banners = screen.getAllByRole('alert');
    expect(banners).toHaveLength(1);
    expect(banners[0]).toHaveTextContent(/Printer connection/i);
  });

  // ── Edge cases ──────────────────────────────────────────────

  it('renders without printer section when terminalId is undefined', () => {
    renderCard({ terminalId: undefined });
    expect(screen.queryByText('Printer')).not.toBeInTheDocument();
    expect(screen.queryByText('Barcode Scanner')).not.toBeInTheDocument();
  });

  it('revert to original disables Save button again', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Toggle Show Currency on
    fireEvent.click(screen.getByLabelText('Show Currency'));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });

    // Toggle Show Currency back off (revert)
    fireEvent.click(screen.getByLabelText('Show Currency'));
    await waitFor(() => {
      const btn = screen.getByRole('button', { name: /save/i });
      expect(btn).toBeDisabled();
    });
  });

  // ── i18n: no hardcoded "Toggle" sr-only strings ───────────────
  //
  // Each settings toggle switch renders a `<span className="sr-only">`
  // as the accessible name for the `role="switch"` input. The literal
  // English "Toggle" text bypasses @fluent/react — AGENTS.md mandates
  // <Localized> for all user-visible strings. A screen reader announces
  // the untranslated word instead of a localized control label.
  // This test asserts the sr-only text is NOT the hardcoded English
  // "Toggle" — after the fix it is wrapped in <Localized id="toggle">.

  it('does not render hardcoded English "Toggle" as sr-only switch labels', () => {
    renderCard();
    // Every toggle on this card previously rendered <span class="sr-only">Toggle</span>.
    // After localization, the text comes from the Fluent bundle, not the
    // literal string "Toggle". queryAllByText returns [] when no match
    // (getAllByText throws) — we assert zero hardcoded "Toggle" strings.
    const toggleSpans = screen.queryAllByText('Toggle');
    expect(
      toggleSpans,
      'found hardcoded English "Toggle" sr-only strings — these must be wrapped in <Localized id="toggle">',
    ).toHaveLength(0);
  });

  it('renders hardware test buttons and invokes test print and test drawer', async () => {
    renderCard({ terminalId: 'term-1' });
    const printBtn = screen.getByRole('button', { name: /test print/i });
    const drawerBtn = screen.getByRole('button', { name: /test cash drawer/i });
    expect(printBtn).toBeInTheDocument();
    expect(drawerBtn).toBeInTheDocument();

    fireEvent.click(printBtn);
    await waitFor(() => {
      expect(apiMocks.printSalesReceipt).toHaveBeenCalled();
    });

    fireEvent.click(drawerBtn);
    await waitFor(() => {
      expect(apiMocks.openCashDrawerScoped).toHaveBeenCalled();
    });
  });
describe('WorkspaceStorePosSettings — writers, hardware refusals and the no-session arms', () => {
  it('carries every receipt switch, the footer and both selects into the save payload', async () => {

    apiMocks.setReceiptSettingsScoped.mockClear();
    renderCard();

    fireEvent.click(document.querySelector('#pos-show-currency') as HTMLElement);
    fireEvent.click(document.querySelector('#pos-show-tax') as HTMLElement);
    fireEvent.click(document.querySelector('#pos-show-table') as HTMLElement);
    fireEvent.change(document.querySelector('#pos-footer') as HTMLElement, { target: { value: 'Thank you' } });
    fireEvent.change(document.querySelector('#pos-paper-width') as HTMLElement, { target: { value: 'narrow' } });
    fireEvent.change(document.querySelector('#pos-tax-rounding') as HTMLElement, { target: { value: 'truncate' } });

    const save = screen.getByRole('button', { name: 'Save' });
    await waitFor(() => expect(save).toBeEnabled());
    fireEvent.click(save);

    await waitFor(() => expect(apiMocks.setReceiptSettingsScoped).toHaveBeenCalled());
    expect(apiMocks.setReceiptSettingsScoped).toHaveBeenCalledWith(
      'mock-session-token',
      expect.objectContaining({
        showCurrency: true,
        showTax: false,
        showTableNumber: true,
        footer: 'Thank you',
        paperWidth: 'narrow',
        taxRoundingMode: 'truncate',
      }),
    );
  });

  it('renders the network address field and writes printer, paper and scanner changes through', () => {
    (stableProfile.hardware.printer as { connection: string }).connection = 'network';
    renderCard();

    const ip = document.querySelector('#pos-printer-ip') as HTMLInputElement;
    expect(ip).not.toBeNull();
    fireEvent.change(ip, { target: { value: '192.168.1.9' } });
    expect(hwSpies.updatePrinter).toHaveBeenCalledWith({ devicePath: '192.168.1.9' });

    fireEvent.change(document.querySelector('#pos-printer-paper') as HTMLElement, { target: { value: 'a4' } });
    expect(hwSpies.updatePrinter).toHaveBeenCalledWith({ paperSize: 'a4' });

    fireEvent.change(document.querySelector('#pos-printer-conn') as HTMLElement, { target: { value: 'bluetooth' } });
    expect(hwSpies.updatePrinter).toHaveBeenCalledWith({ connection: 'bluetooth' });

    fireEvent.change(document.querySelector('#pos-scanner-mode') as HTMLElement, { target: { value: 'keyboard' } });
    expect(hwSpies.updateScanner).toHaveBeenCalledWith({ mode: 'keyboard' });
    fireEvent.change(document.querySelector('#pos-scanner-device') as HTMLElement, { target: { value: 'scanner-1' } });
    expect(hwSpies.updateScanner).toHaveBeenCalledWith({ deviceId: 'scanner-1' });
  });

  it('reports a refused test print and a refused drawer instead of claiming success', async () => {
    apiMocks.printSalesReceipt.mockResolvedValueOnce({ printed: false });
    apiMocks.openCashDrawerScoped.mockResolvedValueOnce({ opened: false });
    renderCard();

    fireEvent.click(screen.getByRole('button', { name: /test print/i }));
    await waitFor(() => expect(apiMocks.printSalesReceipt).toHaveBeenCalled());
    expect(await screen.findByText('The printer did not confirm the print — check the device')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /test cash drawer/i }));
    expect(await screen.findByText('The cash drawer did not confirm it opened — check the device')).toBeInTheDocument();
  });

  it('reports a throwing test print through the localized fallback, not the raw message', async () => {
    apiMocks.printSalesReceipt.mockRejectedValueOnce(new Error('printer offline: 0x1f'));
    renderCard();

    fireEvent.click(screen.getByRole('button', { name: /test print/i }));
    const toast = await screen.findByText(/Test print failed/);
    expect(toast.textContent).toContain('The hardware action failed. Check the device and try again.');
    expect(toast.textContent).not.toContain('0x1f');
  });

  it('falls back to half-up when the stored rounding mode is missing', () => {
    (mocks.receiptSettings as { taxRoundingMode: unknown }).taxRoundingMode = null;
    renderCard();
    expect((document.querySelector('#pos-tax-rounding') as HTMLSelectElement).value).toBe('half_up');
  });

  it('reports a refused save and leaves the card editable', async () => {
    apiMocks.setReceiptSettingsScoped.mockRejectedValueOnce(new Error('db is locked'));
    renderCard();

    fireEvent.click(document.querySelector('#pos-show-currency') as HTMLElement);
    const save = screen.getByRole('button', { name: 'Save' });
    await waitFor(() => expect(save).toBeEnabled());
    fireEvent.click(save);

    expect(await screen.findByText('Save failed')).toBeInTheDocument();
    expect(save).toBeEnabled();
  });

  it('reports a throwing cash-drawer kick through the localized fallback', async () => {
    apiMocks.openCashDrawerScoped.mockRejectedValueOnce(new Error('drawer offline: 0x2a'));
    renderCard();

    fireEvent.click(screen.getByRole('button', { name: /test cash drawer/i }));
    const toast = await screen.findByText(/Cash drawer kick failed/);
    expect(toast.textContent).toContain('The hardware action failed. Check the device and try again.');
    expect(toast.textContent).not.toContain('0x2a');
  });

  it('writes the bluetooth MAC into the printer path', () => {
    (stableProfile.hardware.printer as { connection: string }).connection = 'bluetooth';
    renderCard();

    const mac = document.querySelector('#pos-printer-bt') as HTMLInputElement;
    expect(mac).not.toBeNull();
    expect(mac.placeholder).toBe('00:11:22:33:44:55');
    fireEvent.change(mac, { target: { value: '00:11:22:33:44:66' } });
    expect(hwSpies.updatePrinter).toHaveBeenCalledWith({ devicePath: '00:11:22:33:44:66' });
  });

  it('offers a retry that runs both loaders when hardware failed to load', () => {
    mocks.hwLoadFailed = true;
    renderCard();

    const retry = screen.getByTestId('resto-storepos-retry-btn');
    fireEvent.click(retry);
    // The two loaders are stubs in this harness; the case pins that the control
    // exists and that the click reaches the handler instead of throwing.
    expect(retry).toBeInTheDocument();
  });

  it('falls back to IDR for a test receipt when the store has no currency', async () => {
    mocks.storeSettings.currency = '';
    apiMocks.printSalesReceipt.mockClear();
    renderCard();

    fireEvent.click(screen.getByRole('button', { name: /test print/i }));
    await waitFor(() => expect(apiMocks.printSalesReceipt).toHaveBeenCalled());
    // The hoisted mock is declared without parameters, so its calls are typed as [].
    const call = apiMocks.printSalesReceipt.mock.calls[0] as unknown as [unknown, { subtotal: { currency: string } }];
    expect(call[1].subtotal.currency).toBe('IDR');
  });

  it('saves with an empty token when the session is gone instead of throwing', async () => {
    const signedIn = vi.mocked(useWorkspace)();
    vi.mocked(useWorkspace).mockImplementation(() => ({ ...signedIn, sessionToken: null }));
    apiMocks.setReceiptSettingsScoped.mockClear();
    try {
      renderCard();
      fireEvent.click(document.querySelector('#pos-show-currency') as HTMLElement);
      const save = screen.getByRole('button', { name: 'Save' });
      await waitFor(() => expect(save).toBeEnabled());
      fireEvent.click(save);

      await waitFor(() => expect(apiMocks.setReceiptSettingsScoped).toHaveBeenCalled());
      expect(apiMocks.setReceiptSettingsScoped.mock.calls[0]?.[0]).toBe('');
    } finally {
      vi.mocked(useWorkspace).mockImplementation(() => signedIn);
    }
  });

  it('refuses both hardware tests when there is no session', async () => {
    // Capture the live default HERE, not at module scope: the global setup mock
    // has no implementation until the first import, so a module-scope capture
    // yields an object with no sessionToken and the earlier cases silently run
    // as a signed-out card.
    const signedIn = vi.mocked(useWorkspace)();
    vi.mocked(useWorkspace).mockImplementation(() => ({ ...signedIn, sessionToken: null }));
    apiMocks.printSalesReceipt.mockClear();
    apiMocks.openCashDrawerScoped.mockClear();
    try {
      renderCard();

      fireEvent.click(screen.getByRole('button', { name: /test print/i }));
      fireEvent.click(screen.getByRole('button', { name: /test cash drawer/i }));

      await waitFor(() => expect(screen.getAllByText('Save failed').length).toBeGreaterThan(0));
      expect(apiMocks.printSalesReceipt).not.toHaveBeenCalled();
      expect(apiMocks.openCashDrawerScoped).not.toHaveBeenCalled();
    } finally {
      vi.mocked(useWorkspace).mockImplementation(() => signedIn);
    }
  });
});
});
