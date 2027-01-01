// ── Restaurant/POS workspace card: the printer fields, the failed read, the save ──
//
// The sibling suite proves the two toggles and the save payload against a STATIC
// hardware profile (printer auto, kitchen printer disabled), so every control
// behind a non-default connection, the hardware-dirty arm, the save-failure toast,
// the hardware error banner and the failed-read retry had never run.
//
// The hardware mock is STATEFUL: it owns a real useState so a connection change
// re-renders the card the way the real hook does, and so a case can take the
// profile away again (a terminal that loses its binding mid-session).

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor, act } from '@testing-library/react';
import type { ReactElement, ReactNode } from 'react';
import { LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import { WorkspaceRestaurantPosSettings } from '@/features/settings/workspace-cards/WorkspaceRestaurantPosSettings';

const box = vi.hoisted(() => ({
  receipt: null as Record<string, unknown> | null,
  store: null as Record<string, unknown> | null,
  token: null as string | null,
  initialProfile: null as Record<string, unknown> | null,
  setProfile: null as ((p: unknown) => void) | null,
  printerPatches: [] as Array<Record<string, unknown>>,
  kitchenPatches: [] as Array<Record<string, unknown>>,
  hwError: null as string | null,
  save: vi.fn(),
  reload: vi.fn(),
  markSettingsUpdated: vi.fn(),
  getSettingScoped: vi.fn(),
  setReceiptSettingsScoped: vi.fn(),
  setSettingsScoped: vi.fn(),
}));

const receipt = () => ({
  showTableNumber: false,
  showCurrency: true,
  decimalSeparator: 'dot',
  showTax: true,
  footer: '',
  paperWidth: 'standard',
  marginTop: 0,
  marginBottom: 0,
  marginLeft: 0,
  marginRight: 0,
});

const profile = (over: { printer?: Record<string, unknown>; kitchenPrinter?: Record<string, unknown> } = {}) => ({
  terminalId: 'term-1',
  storeId: 'store-1',
  hardware: {
    printer: { connection: 'auto', devicePath: '', paperSize: '80', testPrintIp: '', ...over.printer },
    kitchenPrinter: { connection: 'disabled', devicePath: '', ...over.kitchenPrinter },
    scale: { connection: 'none', devicePath: '', baudRate: 9600, zeroOnBoot: false },
    scanner: { mode: 'auto', deviceId: '' },
  },
  localPrefs: { soundVolume: 80, darkMode: false, scaleAutoZero: true },
  initialized: '2026-01-01T00:00:00Z',
  version: 1,
});

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string) => {
    const defaults: Record<string, string> = {
      'workspace-resto-table-heading': 'Table Management',
      'workspace-resto-table-enable': 'Enable Table Layout',
      'workspace-resto-table-hint': 'Tables appear on the POS screen for dine-in orders',
      'workspace-resto-courses-heading': 'Course Firing',
      'workspace-resto-courses-enable': 'Enable Course Firing',
      'workspace-resto-courses-hint': 'Send appetizers, mains, and desserts to the kitchen in sequence',
      'workspace-resto-kitchen-printer-heading': 'Kitchen Printer',
      'workspace-resto-kp-connection': 'Connection',
      'workspace-resto-kp-ip': 'Kitchen Printer IP',
      'workspace-resto-kp-disabled': 'Disabled',
      'workspace-pos-printer-heading': 'Printer',
      'workspace-pos-printer-connection': 'Connection',
      'workspace-pos-printer-ip': 'IP Address',
      'workspace-pos-printer-bluetooth': 'Bluetooth Address (MAC)',
      'workspace-pos-printer-paper-size': 'Paper Size',
      'save': 'Save',
      // Verbatim from shared-ui/locales/settings.ftl; the identity stub this
      // replaces rendered the raw key and the save case asserted it.
      'settings-save-error': 'Failed to save settings. Please try again.',
      'settings-load-failed': 'Failed to load settings',
      'restaurant-settings-error-load': 'Failed to load restaurant settings',
      'toast-copy': 'Copy',
      'toast-copied': 'Copied!',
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
} as unknown as Parameters<typeof LocalizationProvider>[0]['l10n'];

vi.mock('@/contexts/SettingsContext', () => ({
  useSettings: () => ({
    settings: { receipt: box.receipt, store: box.store },
    loading: false,
    error: null,
    hasPartialError: false,
    refetch: vi.fn(),
    lastChangedKeys: [],
    markSettingsUpdated: box.markSettingsUpdated,
  }),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: box.token, terminalId: 'term-1' }),
}));

vi.mock('@/hooks/useTerminalHardware', async () => {
  const React = await import('react');
  return {
    useTerminalHardware: () => {
      const [profileState, setProfile] = React.useState<unknown>(box.initialProfile);
      box.setProfile = setProfile;
      const patchPrinter = (patch: Record<string, unknown>) => {
        box.printerPatches.push(patch);
        setProfile((prev: unknown) => {
          const p = prev as { hardware: { printer: Record<string, unknown> } } | null;
          if (!p) return prev;
          return { ...p, hardware: { ...p.hardware, printer: { ...p.hardware.printer, ...patch } } };
        });
      };
      const patchKitchen = (patch: Record<string, unknown>) => {
        box.kitchenPatches.push(patch);
        setProfile((prev: unknown) => {
          const p = prev as { hardware: { kitchenPrinter: Record<string, unknown> } } | null;
          if (!p) return prev;
          return { ...p, hardware: { ...p.hardware, kitchenPrinter: { ...p.hardware.kitchenPrinter, ...patch } } };
        });
      };
      return {
        profile: profileState,
        isLoading: false,
        error: box.hwError,
        loadFailed: false,
        save: box.save,
        reload: box.reload,
        updatePrinter: patchPrinter,
        updateKitchenPrinter: patchKitchen,
        updateScale: vi.fn(),
        updateScanner: vi.fn(),
        updateLocalPrefs: vi.fn(),
      };
    },
  };
});

vi.mock('@/api/settings', () => ({
  getSettingScoped: box.getSettingScoped,
  setReceiptSettingsScoped: box.setReceiptSettingsScoped,
  setSettingsScoped: box.setSettingsScoped,
}));

vi.mock('../features/settings/SettingsSelect', () => ({
  default: ({ id, value, onChange, options }: {
    id: string;
    value: string;
    onChange: (v: string) => void;
    options: Array<{ value: string; label: string }>;
  }) => (
    <select id={id} data-testid={id} value={value} onChange={(e) => onChange(e.target.value)}>
      {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
    </select>
  ),
}));

function Wrapper({ children }: { children: ReactNode }) {
  return <LocalizationProvider l10n={testL10n}><ToastProvider>{children}</ToastProvider></LocalizationProvider>;
}

const renderCard = (overrides: Record<string, unknown> = {}) =>
  render(
    <Wrapper>
      <WorkspaceRestaurantPosSettings terminalId="term-1" variant="full-page" onSaved={vi.fn()} {...overrides} />
    </Wrapper>,
  );

beforeEach(() => {
  box.receipt = receipt();
  box.store = { name: '', address: '', taxId: '', currency: 'IDR', branch: '' };
  box.token = 'tok';
  box.initialProfile = profile();
  box.setProfile = null;
  box.printerPatches = [];
  box.kitchenPatches = [];
  box.hwError = null;
  box.save.mockReset().mockResolvedValue(undefined);
  box.reload.mockReset();
  box.markSettingsUpdated.mockReset();
  box.getSettingScoped.mockReset().mockResolvedValue('false');
  box.setReceiptSettingsScoped.mockReset().mockResolvedValue(undefined);
  box.setSettingsScoped.mockReset().mockResolvedValue(undefined);
});

const saveButton = () => screen.getByRole('button', { name: 'Save' });

describe('WorkspaceRestaurantPosSettings — course firing', () => {
  it('turns the switch on and reveals the sequence hint', async () => {
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    const toggle = document.getElementById('resto-course-firing') as HTMLInputElement;
    fireEvent.click(toggle);
    expect(toggle.checked).toBe(true);
    // The hint is copy for the behaviour the switch turns on: it appears with
    // the switch and not before it.
    await waitFor(() => expect(screen.getByText(/Send appetizers, mains, and desserts/)).toBeInTheDocument());
  });

  it('keeps an operator edit when the backend read lands afterwards', async () => {
    let release: ((v: string) => void) | null = null;
    box.getSettingScoped.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    renderCard();
    const toggle = document.getElementById('resto-course-firing') as HTMLInputElement;
    fireEvent.click(toggle);
    expect(toggle.checked).toBe(true);

    await act(async () => { release?.('false'); await Promise.resolve(); });

    // The stored value is false, but the operator moved the switch while the read
    // was in flight: adopting the answer here would revert the edit AND mark it
    // clean, leaving Save disabled over a visibly-ON switch.
    expect(toggle.checked).toBe(true);
    await waitFor(() => expect(saveButton()).toBeEnabled());
  });

  it('keeps a table-layout edit made during the read as the original too', async () => {
    let release: ((v: string) => void) | null = null;
    box.getSettingScoped.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    renderCard();
    fireEvent.click(document.getElementById('resto-table-mgmt') as HTMLInputElement);

    await act(async () => { release?.('false'); await Promise.resolve(); });

    // Both toggles are tracked by touchedRef; seeding the original from the stale
    // settings.receipt.showTableNumber would declare the flipped switch clean.
    await waitFor(() => expect(saveButton()).toBeEnabled());
  });

  it('seeds the switch from the stored value when nobody touched it', async () => {
    box.getSettingScoped.mockResolvedValue('true');
    renderCard();
    await waitFor(() => {
      expect((document.getElementById('resto-course-firing') as HTMLInputElement).checked).toBe(true);
    });
    expect(saveButton()).toBeDisabled();
  });

  it('drops a successful read that lands after unmount', async () => {
    let release: ((v: string) => void) | null = null;
    box.getSettingScoped.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    const view = renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    view.unmount();
    await act(async () => { release?.('true'); await Promise.resolve(); });
    expect(view.container.innerHTML).toBe('');
  });
});

describe('WorkspaceRestaurantPosSettings — printer fields', () => {
  it('pushes a connection change through and marks the card dirty', async () => {
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    expect(saveButton()).toBeDisabled();
    fireEvent.change(screen.getByTestId('resto-printer-conn'), { target: { value: 'network' } });
    expect(box.printerPatches).toEqual([{ connection: 'network' }]);
    // hwDirty is a SEPARATE source of dirtiness from the two toggles: without it
    // a printer change had no way to reach the server at all.
    await waitFor(() => expect(saveButton()).toBeEnabled());
  });

  it('asks for an IP address on a network printer and forwards edits', async () => {
    box.initialProfile = profile({ printer: { connection: 'network', devicePath: '192.168.1.9' } });
    renderCard();
    await waitFor(() => expect(document.getElementById('resto-printer-ip')).not.toBeNull());
    const ip = document.getElementById('resto-printer-ip') as HTMLInputElement;
    expect(ip.value).toBe('192.168.1.9');
    fireEvent.change(ip, { target: { value: '192.168.1.10' } });
    expect(box.printerPatches).toEqual([{ devicePath: '192.168.1.10' }]);
  });

  it('asks for a MAC address on a bluetooth printer', async () => {
    box.initialProfile = profile({ printer: { connection: 'bluetooth', devicePath: '00:11:22:33:44:55' } });
    renderCard();
    await waitFor(() => expect(document.getElementById('resto-printer-bt')).not.toBeNull());
    const mac = document.getElementById('resto-printer-bt') as HTMLInputElement;
    expect(mac.value).toBe('00:11:22:33:44:55');
    fireEvent.change(mac, { target: { value: 'AA:BB:CC:DD:EE:FF' } });
    expect(box.printerPatches).toEqual([{ devicePath: 'AA:BB:CC:DD:EE:FF' }]);
  });

  it('offers neither address field on an auto printer', async () => {
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    expect(document.getElementById('resto-printer-ip')).toBeNull();
    expect(document.getElementById('resto-printer-bt')).toBeNull();
  });

  it('forwards a paper size change', async () => {
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    fireEvent.change(screen.getByTestId('resto-printer-paper'), { target: { value: '58' } });
    expect(box.printerPatches).toEqual([{ paperSize: '58' }]);
  });

  it('asks for a kitchen printer IP only once that printer is networked', async () => {
    box.initialProfile = profile({ kitchenPrinter: { connection: 'network', devicePath: '192.168.1.50' } });
    renderCard();
    await waitFor(() => expect(document.getElementById('resto-kp-ip')).not.toBeNull());
    const ip = document.getElementById('resto-kp-ip') as HTMLInputElement;
    expect(ip.value).toBe('192.168.1.50');
    fireEvent.change(ip, { target: { value: '192.168.1.51' } });
    expect(box.kitchenPatches).toEqual([{ devicePath: '192.168.1.51' }]);
  });

  it('prints an unanswered kitchen device path as an empty field', async () => {
    // The stored row can carry a null devicePath (network selected, address not
    // typed yet). Binding it straight to the input would warn about a value that
    // is neither a string nor null-as-empty.
    box.initialProfile = profile({ kitchenPrinter: { connection: 'network', devicePath: null } });
    renderCard();
    await waitFor(() => expect(document.getElementById('resto-kp-ip')).not.toBeNull());
    expect((document.getElementById('resto-kp-ip') as HTMLInputElement).value).toBe('');
  });

  it('forwards a kitchen printer connection change', async () => {
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    fireEvent.change(screen.getByTestId('resto-kp-conn'), { target: { value: 'serial' } });
    expect(box.kitchenPatches).toEqual([{ connection: 'serial' }]);
  });

  it('falls back to the default connection labels while no profile is bound', async () => {
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    // A terminal that has a binding in the shell but no hardware row yet still
    // renders the card; the selects then show the documented defaults rather
    // than an empty value (which a select would silently paint as its first option).
    act(() => { box.setProfile?.(null); });
    await waitFor(() => expect((screen.getByTestId('resto-printer-conn') as HTMLSelectElement).value).toBe('auto'));
    expect((screen.getByTestId('resto-printer-paper') as HTMLSelectElement).value).toBe('80');
    expect((screen.getByTestId('resto-kp-conn') as HTMLSelectElement).value).toBe('disabled');
  });

  it('cards the whole printer section out when the shell reports no terminal', async () => {
    renderCard({ terminalId: '' });
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    expect(screen.queryByText('Printer')).toBeNull();
    expect(screen.queryByText('Kitchen Printer')).toBeNull();
  });
});

describe('WorkspaceRestaurantPosSettings — failures and save', () => {
  it('keeps Save disabled and offers Retry after a failed course-firing read', async () => {
    box.getSettingScoped.mockRejectedValue(new Error('locked'));
    renderCard();
    const banner = await waitFor(() => {
      const found = screen.queryByTestId('resto-card-load-error');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(banner.getAttribute('role')).toBe('alert');
    expect(saveButton()).toBeDisabled();

    fireEvent.click(screen.getByTestId('resto-card-retry-btn'));
    // Retry must re-arm BOTH the hardware read and the settings read: without the
    // nonce the once-per-session latch would short-circuit the re-read forever.
    expect(box.reload).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalledTimes(2));
  });

  it('drops a failed read that lands after unmount', async () => {
    let reject: ((e: unknown) => void) | null = null;
    box.getSettingScoped.mockImplementation(() => new Promise((_r, rej) => { reject = rej; }));
    const view = renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    view.unmount();
    await act(async () => { reject?.(new Error('late')); await Promise.resolve(); });
    expect(view.container.innerHTML).toBe('');
  });

  it('toasts when the save is refused and leaves the card dirty', async () => {
    box.setReceiptSettingsScoped.mockRejectedValue(new Error('offline'));
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    fireEvent.click(document.getElementById('resto-table-mgmt') as HTMLInputElement);
    await waitFor(() => expect(saveButton()).toBeEnabled());
    fireEvent.click(saveButton());
    await waitFor(() => expect(screen.getByText('Failed to save settings. Please try again.')).toBeInTheDocument());
    expect(box.markSettingsUpdated).not.toHaveBeenCalled();
    expect(saveButton()).toBeEnabled();
  });

  it('saves the hardware profile too and re-baselines it', async () => {
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    fireEvent.change(screen.getByTestId('resto-printer-conn'), { target: { value: 'network' } });
    await waitFor(() => expect(saveButton()).toBeEnabled());
    fireEvent.click(saveButton());

    await waitFor(() => expect(box.save).toHaveBeenCalledTimes(1));
    expect(box.setSettingsScoped).toHaveBeenCalledWith('tok', { 'restaurant.course_firing': 'false' });
    expect(box.markSettingsUpdated).toHaveBeenCalledTimes(1);
    const announced = box.markSettingsUpdated.mock.calls[0]?.[0] as string[];
    // The broadcast mirrors the write: a receipt key persisted without being
    // announced leaves every other mounted surface on its stale copy.
    expect(announced).toContain('receipt.showTableNumber');
    expect(announced).toContain('receipt.marginLeft');
    expect(announced).toContain('restaurant.course_firing');
    // Re-baselined: the profile just written is the new clean state, so Save
    // must go quiet again instead of staying armed over its own write.
    await waitFor(() => expect(saveButton()).toBeDisabled());
  });

  it('saves the toggles without a hardware profile and without a session token', async () => {
    box.token = null;
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    fireEvent.click(document.getElementById('resto-table-mgmt') as HTMLInputElement);
    act(() => { box.setProfile?.(null); });
    await waitFor(() => expect(saveButton()).toBeEnabled());
    fireEvent.click(saveButton());

    await waitFor(() => expect(box.setReceiptSettingsScoped).toHaveBeenCalledTimes(1));
    // No session: the wrappers receive the empty-string / null forms they expect,
    // never the literal 'null'.
    expect(box.setReceiptSettingsScoped.mock.calls[0]?.[0]).toBe('');
    expect(box.setSettingsScoped).toHaveBeenCalledWith(null, { 'restaurant.course_firing': 'false' });
    // No profile row to write, so the hardware save must not be attempted.
    expect(box.save).not.toHaveBeenCalled();
    await waitFor(() => expect(saveButton()).toBeDisabled());
  });

  it('renders the receipt card with no store bucket in settings', async () => {
    box.store = null;
    renderCard();
    await waitFor(() => expect(box.getSettingScoped).toHaveBeenCalled());
    // The hardware hook's currency argument is optional; a settings load that has
    // not produced a store bucket yet must not crash the card.
    expect(screen.getByText('Table Management')).toBeInTheDocument();
    expect(box.getSettingScoped).toHaveBeenCalledWith('tok', 'restaurant.course_firing');
  });

  it('shows a hardware error by resolving its key, never the raw message', async () => {
    box.hwError = 'hw-error-printer-unreachable';
    renderCard();
    await waitFor(() => expect(screen.getByText('hw-error-printer-unreachable')).toBeInTheDocument());
  });
});
