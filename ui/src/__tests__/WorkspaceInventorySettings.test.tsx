// ── WorkspaceInventorySettings tests ───────────────────────────────
//
// Covers: low stock threshold number input, deduction prefer warehouse
// toggle (gated on locationId), dirty tracking, save flow,
// variant differences.
//
// ADR #22 Phase 1 testing gate (§9).

import { describe, expect, it, vi } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import type { ReactNode, ReactElement } from 'react';
import { LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import { WorkspaceInventorySettings } from '@/features/settings/workspace-cards/WorkspaceInventorySettings';
import { getSettingScoped, setSettingsScoped } from '@/api/settings';

// Resolve the settings IPC instantly (the dev-mock invoke adds a fixed
// 50ms real-timer delay per call). The card's mount load calls setState
// when it lands, which can revert a change made in that window and disable
// Save — skipping onSaved. Microtask resolution makes the load
// deterministic. `null` values parse back to the card's defaults (10,
// false), so dirty tracking starts clean.
vi.mock('@/api/settings', () => ({
  getSettingScoped: vi.fn(() => Promise.resolve(null)),
  setSettingsScoped: vi.fn(() => Promise.resolve()),
}));

vi.mock('@/contexts/SettingsContext', () => ({
  useSettings: () => ({
    settings: {
      receipt: { showCurrency: false, decimalSeparator: 'dot', showTax: true, footer: '',
        paperWidth: 'standard' as const, showTableNumber: false,
        marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0 },
      store: { name: '', address: '', taxId: '', currency: 'USD', branch: '' },
      sync: { serverUrl: null, hasApiKey: false, enabled: false },
      brand: { colour: '#147EFB', storeName: '' },
      preferences: { cardSize: 0, fontSize: 0, fontSmoothing: 'antialiased' },
      currencies: [], appVersion: '',
    },
    loading: false, error: null, hasPartialError: false,
    refetch: vi.fn(), lastChangedKeys: [], markSettingsUpdated: vi.fn(),
  }),
}));

// This card takes sessionToken as a PROP (WorkspaceInventorySettings.tsx:21,
// WorkspaceCardProps) and never calls useWorkspace. The mock below was therefore inert
// as far as the token was concerned -- and its `sessionToken: 'test-session-token'` is
// exactly what made the gap invisible: the file looked like it arranged a session while
// every save went out as setSettingsScoped(null, ...), which the real function rejects
// outright (api/settings.ts:248-250). The sibling restaurant card DOES read the token
// from this context, so this file had copied the wrong card's arrangement.
//
// Removed rather than kept-and-annotated, because leaving it preserves the misleading
// appearance for the next reader.
//
// The reason it was inert is a chain, not an absence, and the distinction matters:
// something in this tree DOES call useWorkspace -- SettingsContext.tsx:280 destructures
// { sessionToken, terminalId } from it. But this file mocks @/contexts/SettingsContext
// too, so that call never runs, and the card itself reads its token from a prop. Two
// mocks cancelling into each other is why the inert mock was harmless-but-blind rather
// than load-bearing.
//
// (Checked by walking the card's local imports two levels deep and separating real
// `useWorkspace()` calls from prose: api/settings.ts mentions the hook three times, all
// inside doc comments, and a scan that matched prose would report a phantom consumer
// there.)

const testL10n = {
  bundles: [], areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string) => {
    const d: Record<string, string> = {
      'workspace-inv-threshold-heading': 'Stock Thresholds',
      'workspace-inv-low-stock': 'Low Stock Alert At',
      'workspace-inv-deduction-heading': 'Deduction Rules',
      'workspace-inv-deduction-warehouse': 'Prefer Warehouse First',
      'save': 'Save',
      'settings-save-error': 'Save failed',
      // Keys the card and the Toast chrome render that this stub map never carried.
      // getString here takes no vars, so the values are the FTL text with each hole
      // collapsed to a single space ('{ $count } items' -> ' items').
      'settings-load-failed': 'Failed to load settings',
      'toast-copied': 'Copied!',
      'toast-copy': 'Copy',
      'toast-copy-aria': 'Copy error details',
      'toast-dismiss-aria': 'Dismiss notification',
      'toast-hide-detail': 'Hide detail',
      'toast-notifications-aria': 'Notifications',
      'toast-show-detail': 'Show detail',
      'workspace-inv-deduction-hint': 'When enabled, stock is deducted from warehouse before store shelves',
      'workspace-inv-threshold-hint': 'Alert when stock falls below this quantity',
      'workspace-inv-units': ' items',
    };
    return d[id] ?? id;
  },
  reportError: () => {}, getBundle: () => null, getChildren: (str: string) => str,
};

function Wrapper({ children }: { children: ReactNode }) {
  return <LocalizationProvider l10n={testL10n}><ToastProvider>{children}</ToastProvider></LocalizationProvider>;
}
function renderCard(overrides: Record<string, unknown> = {}) {
  return render(<Wrapper><WorkspaceInventorySettings
    sessionToken="test-session-token"
    variant="full-page" onSaved={vi.fn()} {...overrides} /></Wrapper>);
}

describe('WorkspaceInventorySettings', () => {
  it('renders Stock Thresholds heading', () => {
    renderCard();
    expect(screen.getByText('Stock Thresholds')).toBeInTheDocument();
  });

  it('renders low stock threshold input with default value', () => {
    renderCard();
    const input = document.getElementById('inv-low-stock') as HTMLInputElement;
    expect(Number(input.value)).toBe(10);
    expect(input.type).toBe('number');
  });

  it('shows Deduction Rules card when locationId is present', () => {
    renderCard({ locationId: 'loc-1' });
    expect(screen.getByText('Deduction Rules')).toBeInTheDocument();
  });

  it('hides Deduction Rules card when locationId is absent', () => {
    renderCard();
    expect(screen.queryByText('Deduction Rules')).not.toBeInTheDocument();
  });

  it('renders prefer warehouse toggle unchecked when locationId present', () => {
    renderCard({ locationId: 'loc-1' });
    const t = document.getElementById('inv-deduction-wh') as HTMLInputElement;
    expect(t.checked).toBe(false);
  });

  // ── Dirty tracking ───────────────────────────────────────────
  // originalsRef starts with current state (10, false), dirty=false

  it('Save button disabled when clean', () => {
    renderCard();
    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
  });

  it('Save button enabled after changing threshold', async () => {
    renderCard();
    const input = document.getElementById('inv-low-stock') as HTMLInputElement;
    fireEvent.change(input, { target: { value: '5' } });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });
  });

  it('calls onSaved after successful save', async () => {
    const onSaved = vi.fn();
    renderCard({ onSaved });
    fireEvent.change(document.getElementById('inv-low-stock')!, { target: { value: '5' } });
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled());
  });

  // ── The save payload ───────────────────────────────────────────
  //
  // The test above asserts the callback fired, never what was sent. setSettingsScoped
  // was mocked and not asserted on in this file, in WorkspaceRestaurantPosSettings, or
  // in WorkspaceKdsSettings -- so no settings card anywhere checked its batch payload.
  // That is how 974388a0's density bug shipped: setSettingsScoped takes
  // Record<string, string> and the Rust command deserializes HashMap<String, String>
  // (commands/settings.rs:1054), so ONE non-string member rejects the whole call and
  // every key in the batch fails with it.
  //
  // This card is currently correct -- both values are wrapped in String() at
  // WorkspaceInventorySettings.tsx:84-85 -- so this is a guard, not a regression pin.
  // Stated plainly because a test that passes on arrival is worth less than one whose
  // failure mode is named.

  it('sends both inventory settings as strings in one batch', async () => {
    // No sessionToken override: renderCard() now supplies one, which is the fix this
    // test exposed. Before it, every save in this file went out as
    // setSettingsScoped(null, ...) -- a call the real function rejects outright -- and
    // the mock resolved it, so the tests validated a path production refuses.
    renderCard();
    fireEvent.change(document.getElementById('inv-low-stock')!, { target: { value: '5' } });
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    vi.mocked(setSettingsScoped).mockClear();
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(setSettingsScoped).toHaveBeenCalled());

    const [token, entries] = vi.mocked(setSettingsScoped).mock.calls[0]!;
    expect(token).toBe('test-session-token');
    expect(Object.keys(entries!).sort()).toEqual([
      'inventory.deduction_prefer_warehouse', 'inventory.low_stock_threshold',
    ]);
    // The wire contract, asserted rather than left to the compiler.
    for (const [k, v] of Object.entries(entries!)) {
      expect(typeof v, `${k} must be serialised as a string`).toBe('string');
    }
    // A number here would be a silent whole-batch rejection at the Rust boundary.
    expect(entries!['inventory.low_stock_threshold']).toBe('5');
  });

  it('keeps Save disabled after a FAILED settings read, even once the user edits (F4)', async () => {
    // The discriminating property is the EDIT: on the buggy path the catch seeded
    // originalsRef from the defaults, so a change made afterwards sets dirty=true
    // and Save ENABLES over values the card never read.
    vi.mocked(getSettingScoped).mockRejectedValue(new Error('ipc down'));

    renderCard();

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Now edit. On the bug this is what re-enables Save.
    fireEvent.change(document.getElementById('inv-low-stock') as HTMLInputElement, { target: { value: '42' } });

    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();

    // Retry must exist: without it `loadFailed` is a one-way latch and the card
    // could never save again this session.
    expect(screen.getByTestId('inv-settings-load-retry-btn')).toBeInTheDocument();
  });

  it('hides Save button in inspector-drawer variant', () => {
    renderCard({ variant: 'inspector-drawer' });
    expect(screen.queryByRole('button', { name: /save/i })).not.toBeInTheDocument();
  });
});

// ── Adoption, the failed save, the switch writer and Retry (round 120) ──
//
// The suite's getSettingScoped always answers null, so the ADOPTION arm (:85) never ran;
// no case made the write reject, so the save toast (:134) was dark; and the deduction
// switch and the Retry control were only ever counted, never driven.
describe('WorkspaceInventorySettings writers and retry', () => {
  it('adopts a stored threshold and deduction preference when untouched', async () => {
    const mockGet = getSettingScoped as ReturnType<typeof vi.fn>;
    mockGet.mockImplementation((_token: unknown, key: string) =>
      Promise.resolve(key === 'inventory.low_stock_threshold' ? '5' : 'true'));
    try {
      renderCard({ locationId: 'loc-1' });

      await waitFor(() => {
        expect((document.getElementById('inv-low-stock') as HTMLInputElement).value).toBe('5');
      });
      expect((document.getElementById('inv-deduction-wh') as HTMLInputElement).checked).toBe(true);
      // The adopted values are the BASELINE: nothing to save.
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    } finally {
      mockGet.mockReset();
      mockGet.mockResolvedValue(null);
    }
  });

  it('reports a refused save and keeps the card dirty', async () => {
    const mockSet = setSettingsScoped as ReturnType<typeof vi.fn>;
    mockSet.mockRejectedValueOnce(new Error('db is locked'));
    renderCard();
    fireEvent.change(document.getElementById('inv-low-stock')!, { target: { value: '5' } });
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => expect(screen.getByText('Save failed')).toBeInTheDocument());
    expect(screen.queryByText(/db is locked/)).toBeNull();
    expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
  });

  it('writes the deduction switch through touched and arms Save', async () => {
    renderCard({ locationId: 'loc-1' });
    const toggle = document.getElementById('inv-deduction-wh') as HTMLInputElement;

    fireEvent.click(toggle);

    await waitFor(() => expect(toggle.checked).toBe(true));
    expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
  });

  it('clears the load-failure banner when Retry answers', async () => {
    const mockGet = getSettingScoped as ReturnType<typeof vi.fn>;
    mockGet.mockRejectedValueOnce(new Error('offline'));
    mockGet.mockResolvedValue(null);
    renderCard();

    await waitFor(() => expect(screen.getByTestId('inv-settings-load-error')).toBeInTheDocument());
    fireEvent.click(screen.getByTestId('inv-settings-load-retry-btn'));

    await waitFor(() => expect(screen.queryByTestId('inv-settings-load-error')).toBeNull());
  });
});
