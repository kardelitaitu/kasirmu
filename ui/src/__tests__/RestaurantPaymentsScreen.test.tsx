/**
 * @file RestaurantPaymentsScreen.test.tsx
 * @description Component-level suite for the restaurant payment-rails screen —
 * the UI half of the restaurant POS payment settings surface (the pure logic
 * lives in paymentRailsLogic.ts and has its own 100% suite). This file drives
 * the screen's own branches: loading/load-error, the rails list + toggles, the
 * QRIS-only static-QR card, add/remove custom rail, the EDC terminal select and
 * test-connection flow, dirty-state gating of Save, the save payload shape, and
 * back navigation.
 *
 * The static-QR codec (read/writeStaticQrPayload) is kept REAL — a QR edit must
 * land inside the parameters bag without dropping sibling keys, which only the
 * real codec can prove. Only the IPC/network-facing names are stubbed.
 *
 * Localization: assertions are written against the ENGLISH values in
 * settings.ftl + products.ftl, mounted as the real bundles.
 */

import fs from 'node:fs';
import path from 'node:path';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import RestaurantPaymentsScreen from '@/features/restaurant/screens/RestaurantPaymentsScreen';
import productsFtl from '@/locales/products.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';

const FTL = [productsFtl, settingsFtl];

// jsdom implements no layout, so `scrollIntoView` does not exist on an element.
// `SettingsSelect` calls it to keep the active option in view when its list opens
// (SettingsSelect.tsx:232), which is reached the moment this suite drives one of the
// Stripe selects. Stubbed per-file, matching SettingsSelect.test.tsx:13 and
// SegmentedTabs.test.tsx:21 — the repo's convention for this browser API.
Element.prototype.scrollIntoView = vi.fn();

/**
 * Read a message's ENGLISH value out of a raw FTL bundle.
 *
 * For assertions about copy whose exact wording is not what is under test. Pinning
 * such an assertion to a typed literal is how this file went stale once already
 * (round 15 localized the Midtrans string and the test kept asserting the literal);
 * reading the bundle means the assertion tracks the copy instead of duplicating it.
 */
function productsFtlLine(id: string): string {
  const line = productsFtl.split('\n').find((l: string) => l.startsWith(id + ' = '));
  if (!line) throw new Error('no FTL entry for ' + id + ' — the key was renamed or removed');
  return line.slice((id + ' = ').length).trim();
}

// ── The Midtrans channel keys, read from the source rather than typed ────────
//
// The channel chips are generated from a six-entry array in the screen and addressed
// by a TEMPLATE testid (`midtrans-channel-${ch.key}`), so their ids exist only at
// runtime. A test that names them has to know the key strings — and a key string typed
// into a test goes stale silently the day the source list changes.
//
// Parsing keeps the test honest in the direction that matters: adding a seventh channel
// makes the parsed length rise, and the case that consumes this has an explicit length
// assertion so it fails and asks to be re-read rather than silently widening.
const PAYMENTS_SCREEN_PATH = path.resolve(
  __dirname,
  '../features/restaurant/screens/RestaurantPaymentsScreen.tsx',
);

function readChannelKeysFromSource(): string[] {
  const src = fs.readFileSync(PAYMENTS_SCREEN_PATH, 'utf-8');
  // Matches the array-literal shape the JSX uses: `{ key: 'gopay', label: l10n.getString(...)
  const keys = [...src.matchAll(
    /\{ key: '([a-z_0-9]+)', label: l10n\.getString\('restaurant-payment-midtrans-channel-/g,
  )].flatMap((m) => m[1] ?? []);
  return [...new Set(keys)];
}

/**
 * Each channel's DEFAULT on-state, parsed from the same screen's `useState` seed.
 *
 * Needed because three channels start ON (gopay/shopeepay/bca_va) and three bank VAs
 * start OFF. Asserting a chip's default without knowing which is which would pass
 * against a default that had flipped — the guest_count class of bug this plan has
 * recorded before, where a screen and its consumer disagreed about an unset value.
 */
const DEFAULT_CHANNELS: Record<string, boolean> = (() => {
  const src = fs.readFileSync(PAYMENTS_SCREEN_PATH, 'utf-8');
  const seed = src.match(/useState<Record<string, boolean>>\(\{([^}]*)\}\)/);
  const body = seed?.[1] ?? '';
  const out: Record<string, boolean> = {};
  for (const m of body.matchAll(/([a-z_0-9]+):\s*(true|false)/g)) {
    const key = m[1];
    if (key !== undefined) out[key] = m[2] === 'true';
  }
  return out;
})();

// ── Mocks ─────────────────────────────────────────────────────────
const mocks = vi.hoisted(() => ({
  getPrimary: vi.fn(),
  getMethods: vi.fn(),
  setMethods: vi.fn(),
  listEdc: vi.fn(),
  edcStatus: vi.fn(),
  hwSave: vi.fn(),
  getGateway: vi.fn(),
  setGateway: vi.fn(),
  localPrefsEdc: '' as string,
  profilePresent: true,
  sessionToken: 'tok-1' as string,
  // Live listeners for the reactive Workspace mock below. A stale-session case
  // must load the rails FIRST and only then lose the token — mounting without
  // one leaves every card empty because the load effect returns at :395.
  tokenListeners: new Set<() => void>(),
}));

vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: (...args: unknown[]) => mocks.getPrimary(...args),
}));

vi.mock('@/api/local-payment', async (importOriginal) => {
  // The static-QR codec must stay REAL (see file header).
  const real = (await importOriginal()) as Record<string, unknown>;
  return {
    ...real,
    getLocalPaymentMethodsScoped: (...args: unknown[]) => mocks.getMethods(...args),
    setLocalPaymentMethodsScoped: (...args: unknown[]) => mocks.setMethods(...args),
  };
});

vi.mock('@/api/payment-gateways', () => ({
  getPaymentGatewayConfigScoped: (...args: unknown[]) => mocks.getGateway(...args),
  setPaymentGatewayConfigScoped: (...args: unknown[]) => mocks.setGateway(...args),
  listPaymentGatewaysScoped: vi.fn().mockResolvedValue([]),
  deletePaymentGatewayScoped: vi.fn().mockResolvedValue(true),
}));

vi.mock('@/api/edc', () => ({
  listEdcTerminalsScoped: (...args: unknown[]) => mocks.listEdc(...args),
  edcTerminalStatusScoped: (...args: unknown[]) => mocks.edcStatus(...args),
}));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const React = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: React.useSyncExternalStore(
        (listener: () => void) => {
          mocks.tokenListeners.add(listener);
          return () => {
            mocks.tokenListeners.delete(listener);
          };
        },
        () => mocks.sessionToken,
      ),
      terminalId: 'term-1',
    }),
  };
});

// Stable-ish profile object pegged to the hoisted flag so a per-test profile
// can inject a default EDC preference. The screen's effect only fires when the
// profile reference itself is truthy; it mis-fires if the ref changes per call.
vi.mock('@/hooks/useTerminalHardware', () => ({
  useTerminalHardware: () => {
    if (!mocks.profilePresent) {
      return {
        profile: null,
        isLoading: false,
        error: null,
        updatePrinter: vi.fn(),
        updateScale: vi.fn(),
        updateScanner: vi.fn(),
        updateLocalPrefs: vi.fn(),
        save: mocks.hwSave,
        reload: vi.fn(),
      };
    }
    return {
      profile: {
        terminalId: 'term-1',
        hardware: {
          printer: { connection: 'usb', devicePath: '/dev/usb/lp0', paperSize: '80' as const, testPrintIp: '' },
          scale: { connection: 'none' as const, devicePath: '', baudRate: 9600, zeroOnBoot: false },
          scanner: { mode: 'keyboard' as const, deviceId: '' },
        },
        localPrefs: { defaultEdcTerminalId: mocks.localPrefsEdc },
        initialized: '2026-01-01T00:00:00Z',
        version: 1,
      },
      isLoading: false,
      error: null,
      updatePrinter: vi.fn(),
      updateScale: vi.fn(),
      updateScanner: vi.fn(),
      updateLocalPrefs: vi.fn(),
      save: mocks.hwSave,
      reload: vi.fn(),
    };
  },
}));

const QRIS_BAG = JSON.stringify({ static_qr_payload: '00020120440014', merchant: 'KIOSK-A' });
// card is core (non-removable, disabled), gopay is a persisted custom rail.
const RAILS = [
  { rail_code: 'card', label: 'Card', is_enabled: false, parameters: '{}', scope: 'entity' as const },
  { rail_code: 'gopay', label: 'GoPay', is_enabled: true, parameters: '{}', scope: 'location' as const },
];
const EDC_TERMINALS = [
  {
    id: 'term_lane_1',
    name: 'Counter Lane 1',
    connectionType: 'wired',
    transport: 'serial',
    address: 'COM3',
    vendor: 'ingenico',
    model: 'iCT250',
    isActive: true,
    createdAt: '2026-01-01T00:00:00Z',
    updatedAt: '2026-01-01T00:00:00Z',
  },
];

function renderScreen(props: { terminalId?: string; onSaved?: () => void; onBack?: () => void } = {}) {
  return renderWithProviders(<RestaurantPaymentsScreen {...props} />, ...FTL);
}

function deferred<T>() {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

beforeEach(() => {
  mocks.getPrimary.mockReset();
  mocks.getMethods.mockReset();
  mocks.setMethods.mockReset();
  mocks.listEdc.mockReset();
  mocks.edcStatus.mockReset();
  mocks.hwSave.mockReset();
  mocks.getGateway.mockReset();
  mocks.setGateway.mockReset();
  mocks.localPrefsEdc = '';
  mocks.profilePresent = true;
  mocks.sessionToken = 'tok-1';

  mocks.getPrimary.mockResolvedValue({ id: 'loc-1' });
  mocks.getMethods.mockResolvedValue(RAILS.map((r) => ({ ...r })));
  mocks.setMethods.mockResolvedValue([]);
  mocks.listEdc.mockResolvedValue(EDC_TERMINALS);
  mocks.edcStatus.mockResolvedValue({ status: 'ready' });
  mocks.hwSave.mockResolvedValue(undefined);
  mocks.getGateway.mockResolvedValue(null);
  mocks.setGateway.mockResolvedValue({ id: 'gw-1' });
});

describe('RestaurantPaymentsScreen — loading & load error', () => {
  it('shows the loading line before the reads resolve, then the rails list', async () => {
    let gate!: (v: unknown) => void;
    const pending = new Promise((res) => { gate = res; });
    mocks.getMethods.mockReturnValue(pending);

    await renderScreen();
    expect(screen.getByText('Loading…')).toBeInTheDocument();

    gate(RAILS.map((r) => ({ ...r })));
    await waitFor(() => {
      expect(screen.getByText('GoPay')).toBeInTheDocument();
    });
    expect(screen.queryByText('Loading…')).not.toBeInTheDocument();
  });

  it('surfaces the load-error toast (localised copy, not the raw rejection) and drops the editor', async () => {
    mocks.getMethods.mockRejectedValue(new Error('raw backend text'));

    await renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Could not load the payment methods.')).toBeInTheDocument();
    });
    expect(screen.queryByText(/raw backend text/)).not.toBeInTheDocument();
    expect(screen.queryByText('GoPay')).not.toBeInTheDocument();
  });

  it('stays stuck on the loading line and never asks for rails when there is no session token', async () => {
    mocks.sessionToken = '';
    await renderScreen();

    expect(await screen.findByText('Loading…')).toBeInTheDocument();
    expect(mocks.getPrimary).not.toHaveBeenCalled();
    expect(mocks.getMethods).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: 'Save' })).not.toBeInTheDocument();
  });
});

describe('RestaurantPaymentsScreen — rails list & toggles', () => {
  it('renders core and custom rails; custom only gets a remove button', async () => {
    await renderScreen();
    await screen.findByText('GoPay');

    // card is core -> no remove button; gopay is custom -> has one.
    const cardRow = screen.getByText('Card').closest('.restaurant-rail-row') as HTMLElement;
    const gopayRow = screen.getByText('GoPay').closest('.restaurant-rail-row') as HTMLElement;
    expect(within(cardRow).queryByRole('button', { name: /remove/i })).toBeNull();
    expect(within(gopayRow).getByRole('button', { name: /remove/i })).toBeInTheDocument();

    // Both render the code chip.
    expect(screen.getByText('gopay')).toBeInTheDocument();
  });

  it('toggling a rail onto a dirty screen enables Save', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onSaved = vi.fn();
    await renderScreen({ onSaved });

    await screen.findByText('GoPay');
    const saveBtn = screen.getByRole('button', { name: 'Save' });
    expect(saveBtn).toBeDisabled();

    // card is seeded disabled; toggling it on is dirty. The rail inputs use
    // role="switch", and the accessible name is the rail label (the <label
    // htmlFor> wins over the sr-only span).
    const cardToggle = screen.getByRole('switch', { name: 'Card' });
    expect(cardToggle).not.toBeChecked();
    await user.click(cardToggle);
    expect(cardToggle).toBeChecked();
    expect(saveBtn).toBeEnabled();
  });

  it('toggles Cash and QRIS off and back on', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('Cash');

    const cashToggle = screen.getByRole('switch', { name: 'Cash' });
    expect(cashToggle).toBeChecked();
    await user.click(cashToggle);
    expect(cashToggle).not.toBeChecked();

    const qrisToggle = screen.getByRole('switch', { name: 'QRIS' });
    expect(qrisToggle).toBeChecked();
    await user.click(qrisToggle);
    expect(qrisToggle).not.toBeChecked();

    // Toggle back on
    await user.click(cashToggle);
    expect(cashToggle).toBeChecked();
  });
  // ── The core rails the screen FORGETS (F17) ──────────────────────
  //
  // `CORE_RAIL_CODES` (paymentRailsLogic.ts:11) names FIVE rails that always exist
  // and cannot be removed: cash, card, qris, open_bill, credit. The screen renders
  // dedicated cards only for cash / qris / card / midtrans / stripe, and it EXCLUDES
  // open_bill and credit from the Other-Rails list:
  //
  //     const internalHiddenCodes = ['open_bill', 'credit'];   (:839)
  //     !internalHiddenCodes.includes(d.rail_code.toLowerCase()),   (:844)
  //
  // So those two render NOWHERE — no card and no other-rails row. The operator
  // cannot see the rail, cannot toggle it, and gets no hint it exists. That is
  // worse than a toggle that does nothing (F16): at least a dead toggle is visible.
  //
  // It matters more since round 52, because the charge modal now HONOURS the
  // open_bill flag: `coreRailWithheld` reads `is_enabled`, and the rail row is
  // seeded `is_enabled: true`. So open_bill shows at checkout with no way to turn
  // it off from this screen — the operator's only recourse is the checkout itself.
  it('offers a toggle for EVERY core rail, including open_bill and credit', async () => {
    // The fixture seeds only card + gopay, so open_bill/credit resolve from the
    // screen's own CORE_DEFAULTS merge. They must still be visible: a core rail is
    // non-removable, not non-renderable.
    await renderScreen();
    await screen.findByText('Cash');

    // Labels come from `CORE_DEFAULTS` (paymentRailsLogic.ts:37-42), except `card`,
    // which the fixture seeds with a shorter label of its own.
    for (const label of ['Cash', 'Card', 'QRIS', 'Open Bill (Table Tab)', 'Customer Credit']) {
      expect(
        screen.queryByRole('switch', { name: label }),
        `core rail "${label}" has no toggle on this screen`,
      ).not.toBeNull();
    }
  });

  it('lets the operator switch open_bill OFF, which the charge modal now honours', async () => {
    // The end-to-end point of the gate: a rail the modal reads must be reachable.
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('Cash');

    const openBill = screen.getByRole('switch', { name: 'Open Bill (Table Tab)' });
    expect(openBill).toBeChecked();
    await user.click(openBill);
    expect(openBill).not.toBeChecked();
  });

  it('does NOT require a rail toggle for midtrans or stripe (gateway cards, not rails)', async () => {
    // The guard against over-correcting: those two are operator-configured
    // GATEWAYS with their own cards and their own enable switch, and they are not
    // in CORE_RAIL_CODES. A "fix" that demanded a rail switch for them would
    // duplicate the gateway's own control.
    await renderScreen();
    await screen.findByText('Cash');
    expect(screen.queryByRole('switch', { name: 'Midtrans' })).toBeNull();
    expect(screen.queryByRole('switch', { name: 'Stripe' })).toBeNull();
  });
});

describe('RestaurantPaymentsScreen — QRIS static QR card', () => {
  it('offers the static-QR editor only when qris is present and enabled', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    mocks.getMethods.mockResolvedValue([
      { rail_code: 'qris', label: 'QRIS', is_enabled: true, parameters: QRIS_BAG, scope: 'entity' as const },
      { rail_code: 'va-bca', label: 'BCA VA', is_enabled: false, parameters: '{}', scope: 'location' as const },
    ]);

    await renderScreen();
    await screen.findByText('QRIS');

    const area = screen.getByLabelText('Static QR payload (EMVCo string)');
    expect(area).toHaveValue('00020120440014');

    // Editing writes into the bag without dropping the sibling key.
    const user2 = user;
    await user2.clear(area);
    await user2.type(area, 'NEW-PAYLOAD');
    expect(area).toHaveValue('NEW-PAYLOAD');

    // Save and confirm the bag preserved `merchant`. mergeCoreRails orders the
    // save payload by core order (cash, card, qris, ...), so find the qris row
    // by its rail code instead of assuming index 0.
    await user2.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(mocks.setMethods).toHaveBeenCalledTimes(1);
    });
    const payload = mocks.setMethods.mock.calls[0]?.[2] as { rail_code: string; parameters: string }[];
    const qrisEntry = payload.find((r) => r.rail_code === 'qris')!;
    const qris = JSON.parse(qrisEntry.parameters) as Record<string, string>;
    expect(qris['static_qr_payload']).toBe('NEW-PAYLOAD');
    expect(qris['merchant']).toBe('KIOSK-A');
  });

  it('hides the QRIS card when the persisted qris rail is disabled', async () => {
    // mergeCoreRails guarantees core rails always exist, so a disabled qris is
    // the only way the static-QR card is gated off.
    mocks.getMethods.mockResolvedValue([
      { rail_code: 'qris', label: 'QRIS', is_enabled: false, parameters: QRIS_BAG, scope: 'entity' as const },
      { rail_code: 'gopay', label: 'GoPay', is_enabled: true, parameters: '{}', scope: 'location' as const },
    ]);

    await renderScreen();
    await screen.findByText('GoPay');
    expect(screen.queryByLabelText('Static QR payload (EMVCo string)')).not.toBeInTheDocument();
  });
});

describe('RestaurantPaymentsScreen — custom payment methods & card expand/collapse', () => {
  it('removes a custom payment method via its remove button', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');

    const gopayRow = screen.getByText('GoPay').closest('.restaurant-rail-row') as HTMLElement;
    await user.click(within(gopayRow).getByRole('button', { name: /remove/i }));
    expect(screen.queryByText('GoPay')).not.toBeInTheDocument();
    // card (core) stays.
    expect(screen.getByText('Card')).toBeInTheDocument();
  });

  it('expands and collapses cards on header click', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');

    const cashCard = screen.getByTestId('payment-card-cash');
    expect(cashCard).toHaveClass('resto-payment-card-wrapper--expanded');

    // Click expand button to collapse
    const expandBtn = screen.getByRole('button', { name: /collapse cash/i });
    await user.click(expandBtn);
    expect(cashCard).toHaveClass('resto-payment-card-wrapper--collapsed');

    // Click button again to re-expand
    const reExpandBtn = screen.getByRole('button', { name: /expand cash/i });
    await user.click(reExpandBtn);
    expect(cashCard).toHaveClass('resto-payment-card-wrapper--expanded');
  });
});

describe('RestaurantPaymentsScreen — EDC terminal', () => {
  it('lists active EDC terminals in the default select', async () => {
    await renderScreen();
    await screen.findByText('GoPay');

    const select = document.querySelector('#resto-default-edc') as HTMLSelectElement;
    expect(select).toBeInTheDocument();
    // The seeded active terminal is an option.
    expect(within(select).getByText(/Counter Lane 1/)).toBeInTheDocument();
  });

  // The EDC list read used to be swallowed to [] with no flag — the identical
  // mistake the gateway reads below it already avoid. A rejected
  // list_edc_terminals_scoped then rendered an empty terminal list, a green
  // "All changes saved" and an ENABLED Save, so saving wrote a blank/default
  // EDC binding over the real one.
  it('flags a failed EDC terminal read instead of showing an empty terminal list', async () => {
    mocks.listEdc.mockRejectedValue(new Error('Server offline'));
    await renderScreen();
    await screen.findByText('GoPay');

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-payments-load-error')).toBeInTheDocument();
    });
    // The screen must not claim everything is saved over a read that failed.
    expect(screen.queryByText('All changes saved')).not.toBeInTheDocument();
    // And Save must be refused, not offered over default values.
    expect(screen.getByTestId('restaurant-payments-save-btn')).toBeDisabled();
  });

  it('shows Test Connection only after a default EDC is chosen and runs a status query', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');

    expect(screen.queryByRole('button', { name: 'Test Connection' })).not.toBeInTheDocument();

    const select = document.querySelector('#resto-default-edc') as HTMLSelectElement;
    await user.selectOptions(select, 'term_lane_1');
    const testBtn = screen.getByRole('button', { name: 'Test Connection' });
    expect(testBtn).toBeInTheDocument();

    await user.click(testBtn);
    await waitFor(() => {
      expect(mocks.edcStatus).toHaveBeenCalledWith('tok-1', 'term_lane_1');
    });
    // ready -> success toast with the uppercased status.
    await waitFor(() => {
      expect(screen.getByText(/Test Connection: READY/)).toBeInTheDocument();
    });
  });

  it('falls back to an empty EDC list and still renders rails when the terminal list rejects', async () => {
    mocks.listEdc.mockRejectedValue(new Error('edc service down'));

    await renderScreen();
    await screen.findByText('GoPay');

    // Rails still load because the EDC rejection is swallowed by the .catch.
    expect(screen.getByText('Card')).toBeInTheDocument();
    // The EDC select degrades to the manual-entry-only option.
    const select = document.querySelector('#resto-default-edc') as HTMLSelectElement;
    expect(within(select).getByText('None (Manual Card Entry)')).toBeInTheDocument();
    expect(within(select).queryByText(/Counter Lane 1/)).not.toBeInTheDocument();
  });

  it('reports an error toast when the EDC status query rejects', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    mocks.edcStatus.mockRejectedValue(new Error('offline'));
    await renderScreen();
    await screen.findByText('GoPay');

    const select = document.querySelector('#resto-default-edc') as HTMLSelectElement;
    await user.selectOptions(select, 'term_lane_1');
    await user.click(screen.getByRole('button', { name: 'Test Connection' }));

    await waitFor(() => {
      expect(screen.getByText(/Test Connection: ERROR/)).toBeInTheDocument();
    });
  });
});

describe('RestaurantPaymentsScreen — save, dirty state & back', () => {
  it('saves a dirty change: writes rails + hardware pref and calls onSaved', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onSaved = vi.fn();
    mocks.localPrefsEdc = 'term_lane_1';
    await renderScreen({ onSaved });

    await screen.findByText('GoPay');
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();

    // Toggle card -> dirty. Rails are role="switch" named by the rail label.
    await user.click(screen.getByRole('switch', { name: 'Card' }));
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();

    await user.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => {
      expect(mocks.setMethods).toHaveBeenCalledTimes(1);
    });
    // Rails written for the right location with the toggled card state.
    expect(mocks.setMethods).toHaveBeenCalledWith('tok-1', 'loc-1', expect.arrayContaining([
      expect.objectContaining({ rail_code: 'card', is_enabled: true }),
    ]));
    // Hardware EDC preference is saved too.
    expect(mocks.hwSave).toHaveBeenCalledTimes(1);

    // Success toast + onSaved.
    await waitFor(() => {
      expect(onSaved).toHaveBeenCalledTimes(1);
    });
    expect(screen.getByText('Settings saved successfully')).toBeInTheDocument();
  });

  it('does NOT clear the dirty flag or claim success when only a LATER write in the batch fails', async () => {
    // `handleSave` fans four independent writes into one `Promise.all` (:794): the market
    // rails, the Midtrans gateway, the Stripe gateway, and the hardware pref. A rejection
    // in ANY of them lands in the same catch (:808) and shows the same error toast — which
    // is correct. What was NOT correct is the success branch: it sits after `await`,
    // so it runs only when every write resolved. The hazard is the ORDER of writes.
    //
    // The rails write is the one carrying the operator's actual toggle. When the FIRST
    // write resolves and a LATER one rejects, the rails change HAS already landed
    // server-side. The screen must therefore (a) not call onSaved, (b) not toast success,
    // and (c) keep the form dirty so the operator can retry the part that did not land.
    //
    // This pins (a)-(c) against the one arrangement the existing suite does not cover:
    // every current save test rejects the FIRST task (setMethods), so the batch never
    // reaches a state where an earlier write succeeded and a later one failed.
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onSaved = vi.fn();
    await renderScreen({ onSaved });

    await screen.findByText('GoPay');
    await user.click(screen.getByRole('switch', { name: 'Card' }));
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();

    // The rails write SUCCEEDS; the Stripe gateway write (pushed after it) FAILS.
    mocks.setMethods.mockResolvedValue([]);
    mocks.setGateway.mockImplementation((_token: unknown, args: unknown) => {
      const name = (args as { gatewayName?: string })?.gatewayName;
      if (name === 'stripe') return Promise.reject(new Error('STRIPE_DOWN'));
      return Promise.resolve({ id: 'gw-1' });
    });

    await user.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => {
      expect(screen.getByText('Failed to save settings. Please try again.')).toBeInTheDocument();
    });

    // (a) and (b): no false success.
    expect(onSaved).not.toHaveBeenCalled();
    expect(screen.queryByText('Settings saved successfully')).not.toBeInTheDocument();
    // (c): the part that did not land is still retryable — Save must stay enabled.
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();
  });

  it('saves gateway credentials to setPaymentGatewayConfigScoped separately from market rails', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');

    // Toggle midtrans -> dirty
    const midtransSwitch = screen.getByRole('switch', { name: 'Midtrans Gateway' });
    await user.click(midtransSwitch);

    // Save
    await user.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => {
      expect(mocks.setGateway).toHaveBeenCalledWith('tok-1', expect.objectContaining({
        gatewayName: 'midtrans',
        isActive: true,
      }));
    });
  });

  it('reports an error toast when the rail save rejects and does not call onSaved', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onSaved = vi.fn();
    mocks.setMethods.mockRejectedValue(new Error('FORBIDDEN'));
    await renderScreen({ onSaved });

    await screen.findByText('GoPay');
    await user.click(screen.getByRole('switch', { name: 'Card' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => {
      expect(screen.getByText('Failed to save settings. Please try again.')).toBeInTheDocument();
    });
    expect(onSaved).not.toHaveBeenCalled();
  });

  it('does not rewrite the hardware pref when there is no profile', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    mocks.profilePresent = false;
    await renderScreen();

    await screen.findByText('GoPay');
    await user.click(screen.getByRole('switch', { name: 'Card' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => {
      expect(mocks.setMethods).toHaveBeenCalledTimes(1);
    });
    expect(mocks.hwSave).not.toHaveBeenCalled();
  });

  it('fires onBack when the header back button is clicked', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onBack = vi.fn();
    await renderScreen({ onBack });

    await screen.findByText('GoPay');
    await user.click(screen.getByTestId('restaurant-payments-back-btn'));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('shows unsaved-changes dialog when back is clicked with dirty form', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onBack = vi.fn();
    await renderScreen({ onBack });

    await screen.findByText('GoPay');
    // Make form dirty by toggling Card switch
    await user.click(screen.getByRole('switch', { name: 'Card' }));

    await user.click(screen.getByTestId('restaurant-payments-back-btn'));
    // Dialog should appear; onBack not yet called
    expect(screen.getByTestId('unsaved-dialog-discard')).toBeInTheDocument();
    expect(onBack).not.toHaveBeenCalled();
  });

  it('calls onBack when Discard is clicked in the unsaved dialog', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onBack = vi.fn();
    await renderScreen({ onBack });

    await screen.findByText('GoPay');
    await user.click(screen.getByRole('switch', { name: 'Card' }));

    await user.click(screen.getByTestId('restaurant-payments-back-btn'));
    await user.click(screen.getByTestId('unsaved-dialog-discard'));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('closes dialog and stays when Cancel is clicked in the unsaved dialog', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const onBack = vi.fn();
    await renderScreen({ onBack });

    await screen.findByText('GoPay');
    await user.click(screen.getByRole('switch', { name: 'Card' }));

    await user.click(screen.getByTestId('restaurant-payments-back-btn'));
    await user.click(screen.getByTestId('unsaved-dialog-cancel'));
    expect(onBack).not.toHaveBeenCalled();
    expect(screen.queryByTestId('unsaved-dialog-discard')).toBeNull();
  });

  // ── The KEYBOARD path, which every test above missed ─────────────────
  //
  // Every unsaved-changes case in this file drives the BACK BUTTON. Escape is the
  // path an operator actually uses at a till, and it is not the same code path: the
  // button calls `handleRequestBack` directly, while Escape goes through a
  // `document`-level listener that competes with `PosScreen`'s own Escape cascade
  // (`PosScreen.tsx:2051`). Measured 2026-10-18: all three restaurant sub-screens had
  // ZERO Escape coverage, so the only thing asserting the race was the manual run.
  it('opens the unsaved-changes dialog on Escape, not just on the back button', async () => {
    const onBack = vi.fn();
    await renderScreen({ onBack });

    await screen.findByText('GoPay');
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await user.click(screen.getByRole('switch', { name: 'Card' }));

    // Dispatch from an ELEMENT, not `document`: the handler calls `e.target.closest(...)`,
    // and a document node has no `closest` — which threw a TypeError before this fix and
    // made the first version of this test fail for a harness reason, not a product one.
    fireEvent.keyDown(screen.getByTestId('restaurant-payments-back-btn'), { key: 'Escape' });

    expect(
      screen.getByTestId('unsaved-dialog-discard'),
      'Escape must reach the screen own handler, not the parent cascade',
    ).toBeInTheDocument();
    expect(onBack, 'a dirty screen must not leave without asking').not.toHaveBeenCalled();
  });

  it('leaves immediately on Escape when there is nothing to lose', async () => {
    const onBack = vi.fn();
    await renderScreen({ onBack });

    await screen.findByText('GoPay');
    fireEvent.keyDown(screen.getByTestId('restaurant-payments-back-btn'), { key: 'Escape' });

    expect(onBack).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId('unsaved-dialog-discard')).toBeNull();
  });
  it('does not render a back button when onBack is omitted', async () => {
    await renderScreen();
    await screen.findByText('GoPay');
    expect(screen.queryByTestId('restaurant-payments-back-btn')).not.toBeInTheDocument();
  });

  it('ignores a late rails response after the screen is unmounted mid-load', async () => {
    const gate = deferred<unknown[]>();
    mocks.getMethods.mockReturnValue(gate.promise);

    const result = await renderScreen();
    await waitFor(() => {
      expect(mocks.getPrimary).toHaveBeenCalled();
    });

    // Unmount before the rails read resolves, then let it land: the cancellation
    // guard must swallow the late result without setting state or crashing.
    result.unmount();
    gate.resolve(RAILS.map((r) => ({ ...r })));

    // No rails were rendered after unmount, and no state-set-after-unmount crash.
    expect(screen.queryByText('GoPay')).not.toBeInTheDocument();
  });

  it('ignores a late primary-location read after the screen unmounts before the first Promise.all settles', async () => {
    const gate = deferred<{ id: string }>();
    mocks.getPrimary.mockReturnValue(gate.promise);
    // With getPrimary pending, Promise.all([getPrimary, listEdc]) cannot settle,
    // so the continuation only runs after we unmount and then release it.
    const result = await renderScreen();
    await waitFor(() => {
      expect(mocks.listEdc).toHaveBeenCalled();
    });

    result.unmount();
    gate.resolve({ id: 'loc-1' });

    // The cancelled guard swallows the late location; no location-keyed state lands.
    expect(screen.queryByText('GoPay')).not.toBeInTheDocument();
  });
});

describe('RestaurantPaymentsScreen — card controls and interactive elements', () => {
  it('interacts with Cash drawer switches and preset chips via data-testid', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('Cash');

    // Label input
    const labelInput = screen.getByTestId('cash-custom-label-input');
    expect(labelInput).toHaveValue('Cash');
    await user.clear(labelInput);
    await user.type(labelInput, 'Cash Money');
    expect(labelInput).toHaveValue('Cash Money');

    // Auto kick switch
    const autoKickSwitch = screen.getByTestId('cash-drawer-kick-toggle');
    expect(autoKickSwitch).toBeChecked();
    await user.click(autoKickSwitch);
    expect(autoKickSwitch).not.toBeChecked();

    // Preset chips
    const exactChip = screen.getByTestId('cash-preset-exact');
    expect(exactChip).toHaveAttribute('aria-pressed', 'true');
    await user.click(exactChip);
    expect(exactChip).toHaveAttribute('aria-pressed', 'false');

    const chip1k = screen.getByTestId('cash-preset-1000');
    expect(chip1k).toHaveAttribute('aria-pressed', 'true');
    await user.click(chip1k);
    expect(chip1k).toHaveAttribute('aria-pressed', 'false');

    const chip10k = screen.getByTestId('cash-preset-10000');
    expect(chip10k).toHaveAttribute('aria-pressed', 'true');
    await user.click(chip10k);
    expect(chip10k).toHaveAttribute('aria-pressed', 'false');

    const chip100k = screen.getByTestId('cash-preset-100000');
    expect(chip100k).toHaveAttribute('aria-pressed', 'true');
    await user.click(chip100k);
    expect(chip100k).toHaveAttribute('aria-pressed', 'false');
  });

  it('interacts with QRIS mode buttons and inputs via data-testid', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('QRIS');

    const dynamicBtn = screen.getByTestId('qris-mode-dynamic');
    await user.click(dynamicBtn);
    expect(dynamicBtn).toHaveClass('resto-segmented-btn--active');

    const staticBtn = screen.getByTestId('qris-mode-static');
    await user.click(staticBtn);
    expect(staticBtn).toHaveClass('resto-segmented-btn--active');

    // NMID input
    const nmidInput = screen.getByTestId('qris-nmid-input');
    await user.clear(nmidInput);
    await user.type(nmidInput, 'ID999999999');
    expect(nmidInput).toHaveValue('ID999999999');

    // Surcharge input
    const surchargeInput = screen.getByTestId('qris-surcharge-input');
    await user.clear(surchargeInput);
    await user.type(surchargeInput, '0.5');
    expect(surchargeInput).toHaveValue('0.5');
  });

  it('interacts with EDC select via data-testid', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('Card');

    // Expand Card to ensure body is visible
    const cardToggle = screen.getByTestId('payment-card-toggle-card');
    await user.click(cardToggle);

    // Check EDC select trigger data-testid
    const selectTrigger = screen.getByTestId('edc-default-select');
    expect(selectTrigger).toBeInTheDocument();
  });

  it('interacts with Midtrans and Stripe configuration buttons via data-testid', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('Midtrans Gateway');

    // Expand Midtrans
    const midtransToggle = screen.getByTestId('payment-card-toggle-midtrans');
    await user.click(midtransToggle);

    const prodBtn = screen.getByTestId('midtrans-env-production');
    await user.click(prodBtn);
    expect(prodBtn).toHaveClass('resto-segmented-btn--active');

    const sandboxBtn = screen.getByTestId('midtrans-env-sandbox');
    await user.click(sandboxBtn);
    expect(sandboxBtn).toHaveClass('resto-segmented-btn--active');

    // Inputs
    const merchantIdInput = screen.getByTestId('midtrans-merchant-id-input');
    await user.type(merchantIdInput, 'M123');
    expect(merchantIdInput).toHaveValue('M123');

    const clientKeyInput = screen.getByTestId('midtrans-client-key-input');
    await user.type(clientKeyInput, 'CK-123');
    expect(clientKeyInput).toHaveValue('CK-123');

    const serverKeyInput = screen.getByTestId('midtrans-server-key-input');
    await user.type(serverKeyInput, 'SK-123');
    expect(serverKeyInput).toHaveValue('SK-123');

    // Channels
    const gopayChip = screen.getByTestId('midtrans-channel-gopay');
    expect(gopayChip).toHaveAttribute('aria-pressed', 'true');
    await user.click(gopayChip);
    expect(gopayChip).toHaveAttribute('aria-pressed', 'false');

    const testKeysBtn = screen.getByTestId('midtrans-test-api-btn');
    await user.click(testKeysBtn);
    // Assert the copy the BUNDLE renders, not a literal typed here.
    //
    // This line used to read /Midtrans credentials format verified/i. That string was
    // a raw literal in the screen until round 15 of the current objective localized it
    // to `restaurant-payment-midtrans-keys-valid` ("Midtrans keys format valid
    // ({ $env })"). The test kept asserting the old English, so it failed — correctly,
    // and for a reason worth keeping: a test pinned to a literal the source no longer
    // contains is a stale test, and the localization pass is exactly the change that
    // makes literals disappear.
    //
    // Derived from the FTL so this cannot drift again: if the copy changes, this reads
    // the new value and only fails if the SCREEN stops rendering it.
    const midtransVerified = productsFtlLine('restaurant-payment-midtrans-keys-valid')
      .replace('{ $env }', 'SANDBOX');
    expect(screen.getByText(midtransVerified)).toBeInTheDocument();
  });

  // ── The Midtrans channel chips: all six, and the write that survives ─────────
  //
  // WHY: the case above asserts ONE channel's aria-pressed — the whole of the channel
  // coverage. Six exist, and their testids are generated from a TEMPLATE
  // (`midtrans-channel-${ch.key}`), so the only way to address five of them is to know
  // the key strings — which nothing in the repo pins. Round 264 recorded the
  // template-literal class as how the coverage scan once took a wrong reading on this
  // very screen.
  //
  // And a chip that flips aria-pressed is not proof the operator's choice survives. The
  // chips feed `updateRailParams('midtrans', { channels: next })`, and `handleSave`
  // sanitises the result into the rail parameters via the `midtrans: ['channels']`
  // allow-list. A toggle that stored the key wrongly — dropping it instead of writing
  // `false` — would flip the button correctly and then have the load path re-seed the
  // default `true`, silently restoring a channel the merchant turned off. Only the
  // SAVED PAYLOAD shows which shape actually persists, which is what this reads.
  //
  // The key list is PARSED FROM THE SOURCE, not typed here: the ids are derived from
  // data, so a seventh channel has to be asserted by a test that reads the array. The
  // explicit length check is the signal to re-read rather than a silent widening.
  it('derives all six channel chips from the source and persists every one of them', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');
    await user.click(screen.getByTestId('payment-card-toggle-midtrans'));

    const CHANNEL_KEYS = readChannelKeysFromSource();
    expect(
      CHANNEL_KEYS.length,
      'no channels parsed from the source — the parser is broken, so the case below is vacuous',
    ).toBe(6);

    // Every derived chip exists and starts in its DEFAULT state, so a chip that
    // stopped rendering — or whose testid stopped matching its key — cannot pass.
    for (const key of CHANNEL_KEYS) {
      const chip = screen.getByTestId(`midtrans-channel-${key}`);
      expect(chip, `${key} chip missing`).toBeInTheDocument();
      expect(chip).toHaveAttribute('aria-pressed', String(DEFAULT_CHANNELS[key] ?? false));
    }

    // Flip EVERY channel exactly once, from whatever its default is, and record the
    // resulting state. Three channels default ON (gopay/shopeepay/bca_va) and three
    // default OFF, so "flip all to false" would be wrong for half of them — a flip
    // from OFF lands on ON. Deriving the expected value from the default rather than
    // hardcoding it keeps this honest for any default set, which is the point: the
    // merchant's choice is what persists, not a hardcoded list.
    const expectedAfterFlip: Record<string, boolean> = {};
    for (const key of CHANNEL_KEYS) {
      await user.click(screen.getByTestId(`midtrans-channel-${key}`));
      expectedAfterFlip[key] = !DEFAULT_CHANNELS[key];
    }
    for (const key of CHANNEL_KEYS) {
      expect(
        screen.getByTestId(`midtrans-channel-${key}`),
        `${key} did not flip from its default ${String(DEFAULT_CHANNELS[key])}`,
      ).toHaveAttribute('aria-pressed', String(expectedAfterFlip[key]));
    }

    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(mocks.setMethods).toHaveBeenCalledTimes(1);
    });

    // The durable write carries the FULL six-key map with the flipped values.
    //
    // `toEqual`, not `objectContaining`: a key DROPPED from the map is invisible to a
    // partial matcher and is exactly the shape that would make a reload re-seed the
    // default for that channel. This is the only assertion in the suite that sees it.
    const payload = (mocks.setMethods.mock.calls[0]?.[2] ?? []) as Array<{
      rail_code: string;
      parameters: string;
    }>;
    const midtransRail = payload.find((r) => r.rail_code === 'midtrans');
    expect(
      midtransRail,
      'no midtrans rail in the save payload — the chips wrote nowhere at all',
    ).toBeDefined();
    if (!midtransRail) return;
    const savedParams = JSON.parse(midtransRail.parameters);
    expect(savedParams.channels).toEqual(expectedAfterFlip);
  });

  it('interacts with Midtrans and Stripe configuration buttons via data-testid (continued)', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');
    await user.click(screen.getByTestId('payment-card-toggle-stripe'));

    const liveBtn = screen.getByTestId('stripe-mode-live');
    await user.click(liveBtn);
    expect(liveBtn).toHaveClass('resto-segmented-btn--active');

    const testBtn = screen.getByTestId('stripe-mode-test');
    await user.click(testBtn);
    expect(testBtn).toHaveClass('resto-segmented-btn--active');

    const pubKeyInput = screen.getByTestId('stripe-pub-key-input');
    await user.type(pubKeyInput, 'pk_live_123');
    expect(pubKeyInput).toHaveValue('pk_live_123');

    const secKeyInput = screen.getByTestId('stripe-sec-key-input');
    await user.type(secKeyInput, 'sk_live_123');
    expect(secKeyInput).toHaveValue('sk_live_123');

    const verifyKeysBtn = screen.getByTestId('stripe-verify-keys-btn');
    await user.click(verifyKeysBtn);
    expect(screen.getByText(/Stripe keys format valid/i)).toBeInTheDocument();
  });

  // ── The Stripe Card Reader and Currency selects ────────────────────────
  //
  // WHY THIS CASE EXISTS, and why it is not the same thing as the two suites that
  // already surround it.
  //
  // These two controls were the LAST unasserted interactive ids on this screen, and
  // they are the only pair the repo-wide scan reports as referenced by NOTHING — not
  // by an e2e spec, not by a unit case. Every sibling control in the same card IS
  // asserted somewhere (the mode segmented buttons, the two key inputs, the verify
  // button, all five above), so the pair stood out rather than blending in.
  //
  // The surrounding coverage does NOT close them, and each existing suite stops one
  // hop short of the wiring this case drives:
  //
  //   `paymentRailsParams.test.ts` proves the PURE sanitizer keeps `reader`/`currency`
  //     and strips the credentials. It calls the function directly; it cannot see
  //     whether any control is attached to it.
  //   the save-payload cases prove `setLocalPaymentMethodsScoped` receives the drafts.
  //     They toggle a rail and assert `rail_code`/`is_enabled`; none reads `parameters`.
  //
  // So a regression that disconnected either select's `onChange` from
  // `updateRailParams` — the exact wiring these two lines exist to provide — would
  // keep BOTH suites green while the operator's choice silently stopped persisting.
  // This case asserts the whole chain instead: select -> rail params -> save payload,
  // which is the only place the three hops are visible together.
  //
  // The destination is deliberate and is the thing worth pinning: reader and currency
  // belong to the MARKET surface (`local_payment_methods.parameters`, allow-listed in
  // paymentRailsLogic.ts), NOT to the encrypted gateway config. `handleSave`'s Stripe
  // `configJson` carries only publishableKey/secretKey/mode. Asserting the rail
  // parameters therefore also pins that split — if someone "fixes" this by moving the
  // reader into the gateway config, the value disappears from the payload and this
  // fails.
  it('persists the Stripe Card Reader and Currency choices into the rail parameters', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');

    // Stripe's card is collapsed by default; expand it to reach its controls.
    await user.click(screen.getByTestId('payment-card-toggle-stripe'));

    const readerSelect = screen.getByTestId('stripe-reader-select');
    const currencySelect = screen.getByTestId('stripe-currency-select');

    // Option LABELS come from the English bundle, not from literals typed here — the
    // rule this file's header and `productsFtlLine()` already record (round 15: a
    // typed literal survived a localization pass and made a green feature look broken).
    const WISEPOS = productsFtlLine('restaurant-payment-reader-wisepos');
    const S700 = productsFtlLine('restaurant-payment-reader-s700');
    const IDR = productsFtlLine('restaurant-payment-currency-idr');
    const USD = productsFtlLine('restaurant-payment-currency-usd');

    // Defaults, read from the source's own useState seeds — asserted so a change to
    // either default is a deliberate edit rather than a silent drift.
    expect(readerSelect).toHaveTextContent(WISEPOS);
    expect(currencySelect).toHaveTextContent(IDR);

    // Drive the custom dropdown: click the trigger, then the option in the portal.
    // `SettingsSelect` renders its list into document.body, not inside the container,
    // so the option is found via the portal class the component owns.
    async function choose(trigger: HTMLElement, label: string) {
      await user.click(trigger);
      const dropdown = document.querySelector('.ssel-dropdown')!;
      const option = Array.from(dropdown.querySelectorAll('.ssel-option')).find(
        (el) => el.textContent === label,
      )!;
      await user.click(option);
    }

    await choose(readerSelect, S700);
    await choose(currencySelect, USD);

    // The trigger reflects the choice...
    expect(screen.getByTestId('stripe-reader-select')).toHaveTextContent(S700);
    expect(screen.getByTestId('stripe-currency-select')).toHaveTextContent(USD);

    // ...and choosing is an EDIT, so Save becomes reachable.
    const saveBtn = screen.getByRole('button', { name: 'Save' });
    expect(saveBtn).toBeEnabled();
    await user.click(saveBtn);

    await waitFor(() => {
      expect(mocks.setMethods).toHaveBeenCalledTimes(1);
    });

    // The durable write carries both choices in the stripe rail's parameters bag.
    //
    // Narrowed with an explicit guard rather than a `!`: `Array.find` returns
    // `T | undefined` and `expect(...).toBeTruthy()` does not narrow the static type, so
    // the two reads below tripped TS2532 on the clean tree. The guard is also the
    // assertion — it fails with the same message and for the same reason.
    const payload = (mocks.setMethods.mock.calls[0]?.[2] ?? []) as Array<{
      rail_code: string;
      parameters: string;
    }>;
    const stripeRail = payload.find((r) => r.rail_code === 'stripe');
    expect(stripeRail, 'no stripe rail in the save payload — the selects wrote nowhere').toBeDefined();
    if (!stripeRail) return;
    expect(JSON.parse(stripeRail.parameters)).toMatchObject({ reader: 'reader_s700', currency: 'USD' });

    // And the credential split still holds: no provider secret rode along into the
    // market surface. This is the property `sanitizeRailParams` exists to guarantee,
    // asserted here at the call site rather than only on the pure function.
    expect(stripeRail.parameters).not.toContain('sk_');
  });

  it('adds and removes a custom payment rail via the add custom rail card', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByText('GoPay');

    expect(screen.getByTestId('add-custom-rail-card')).toBeInTheDocument();
    const codeInput = screen.getByTestId('new-rail-code-input');
    const labelInput = screen.getByTestId('new-rail-label-input');
    const addBtn = screen.getByTestId('add-custom-rail-btn');

    expect(addBtn).toBeDisabled();

    // Type new rail details
    await user.type(codeInput, 'dana');
    await user.type(labelInput, 'DANA Wallet');
    expect(addBtn).toBeEnabled();

    await user.click(addBtn);

    // The new card should be in the list
    expect(screen.getByTestId('payment-card-dana')).toBeInTheDocument();
    expect(screen.getByText('DANA Wallet')).toBeInTheDocument();
    expect(codeInput).toHaveValue('');
    expect(labelInput).toHaveValue('');

    // Attempt to add duplicate code
    await user.type(codeInput, 'dana');
    await user.click(addBtn);
    expect(screen.getByText('A payment method with this code already exists')).toBeInTheDocument();

    // Remove the newly added rail
    const removeBtn = screen.getByTestId('payment-card-remove-dana');
    await user.click(removeBtn);
    expect(screen.queryByTestId('payment-card-dana')).not.toBeInTheDocument();
  });
});

// ── F4 on THIS screen: a failed gateway read must not look clean ────────
//
// The drafts baseline is seeded at `:377`, BEFORE the two gateway reads at
// `:453-456`. Those reads used to `.catch(() => null)` independently, and the
// setters are behind `if (midtransGw)` / `if (stripeGw)`. So a failed read left
// the screen looking CLEAN while showing empty fields — and saving then wrote
// those blanks over the stored credentials.
//
// ⚠️ The assertion shape matters. "Save is disabled after a failure" passes
// against the BUG too, because on the buggy path `dirty` is already false, so
// Save is disabled either way. The discriminating property is the EDIT: on the
// bug, editing afterwards sets `dirty` true and RE-ENABLES Save over defaults
// that were never read. That is the round-4 lesson from the plan, applied here.
describe('RestaurantPaymentsScreen — a failed gateway read is not silent (F4)', () => {
  it('flags the failure, blocks Save, and refuses to claim the settings are saved', async () => {
    mocks.getGateway.mockRejectedValue(new Error('gateway read failed'));

    await renderScreen();

    // 1. The operator is told.
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-payments-load-error')).toBeInTheDocument();
    });

    // 2. The header does NOT claim success over values it never read.
    expect(screen.queryByText('All changes saved')).not.toBeInTheDocument();

    // 3. The discriminating half: make an EDIT, which is what re-enables Save
    //    on the buggy path.
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const toggle = await screen.findByTestId('payment-card-toggle-cash');
    await user.click(toggle);

    // 4. Save stays disabled despite `dirty` now being true.
    const save = screen.getByTestId('restaurant-payments-save-btn');
    expect(save).toBeDisabled();
  });

  it('offers a Retry, and Retry CLEARS the flag so Save can return', async () => {
    // A flag that disables a control is a one-way latch without this path —
    // round 8 of the F4 campaign shipped four Save-gates and no recovery.
    mocks.getGateway.mockRejectedValueOnce(new Error('first read fails'));

    await renderScreen();
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-payments-load-error')).toBeInTheDocument();
    });

    const user = await import('@testing-library/user-event').then((m) => m.default);
    // The retry succeeds.
    mocks.getGateway.mockResolvedValue(null);
    await user.click(screen.getByTestId('restaurant-payments-load-retry-btn'));

    await waitFor(() => {
      expect(screen.queryByTestId('restaurant-payments-load-error')).not.toBeInTheDocument();
    });
  });

  it('a successful read shows NO failure banner (the flag is not always-on)', async () => {
    // Guards the guard: if the banner rendered unconditionally, both cases above
    // would pass while telling the operator nothing true.
    await renderScreen();
    await waitFor(() => {
      expect(screen.getByText('GoPay')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('restaurant-payments-load-error')).not.toBeInTheDocument();
  });
});

// ── P6 i18n sweep, third screen ─────────────────────────────────────────
//
// This screen hardcoded 24 user-visible strings — 14 `resto-compact-label` /
// `resto-compact-block-title` text nodes, 10 `aria-label`s, and 3 English
// placeholders. They now read from `products.ftl` / `products.id.ftl` as
// `restaurant-payment-*`.
//
// These cases assert the BUNDLE VALUES render, not merely that something
// appeared. A regression to a hardcoded literal would show the SAME visible
// text, so a weaker assertion would pass on it — the round-15 lesson from the
// plan, where an "is it there" check survived the bug it was written for.
describe('RestaurantPaymentsScreen — P6 i18n sweep (no hardcoded English)', () => {
  // The keys this screen must own. Each was a literal before the sweep.
  const SWEPT = [
    'restaurant-payment-display-label',
    'restaurant-payment-auto-cash-drawer',
    'restaurant-payment-cash-presets',
    'restaurant-payment-drawer-verification',
    'restaurant-payment-mode',
    'restaurant-payment-print-pay-at-table',
    'restaurant-payment-card-networks',
    'restaurant-payment-require-approval',
    'restaurant-payment-environment',
    'restaurant-payment-payment-channels',
    'restaurant-payment-instant-webhook',
    'restaurant-payment-connection',
    'restaurant-payment-qr-mode',
    'restaurant-payment-qr-payload',
    'restaurant-payment-midtrans-env',
    'restaurant-payment-stripe-mode',
    'restaurant-payment-custom-code-example',
    'restaurant-payment-custom-label-example',
    'restaurant-payment-cash-placeholder',
  ];

  /** products.ftl as shipped, read from disk so the test cannot agree with a literal. */
  function readProductsBundle(): string {
    return fs.readFileSync(
      path.resolve(process.cwd(), '../shared-ui/locales/products.ftl'),
      'utf-8',
    );
  }

  /** The bundle's value for a key, looked up rather than retyped. */
  function bundleValue(bundle: string, key: string): string {
    return (bundle.match(new RegExp('^' + key + ' = (.*)$', 'm')) ?? [])[1] ?? '';
  }

  it('every swept key exists in the English bundle', () => {
    const bundle = readProductsBundle();
    for (const key of SWEPT) {
      expect(
        bundle,
        `${key} is missing from products.ftl — if this screen went back to a ` +
          'hardcoded literal, that is the regression this case exists for',
      ).toMatch(new RegExp('^' + key + ' = ', 'm'));
    }
  });

  it('renders those values from the bundle', async () => {
    await renderScreen();
    await waitFor(() => {
      expect(screen.getByText('GoPay')).toBeInTheDocument();
    });
    const bundle = readProductsBundle();
    // Looked up by KEY, so this cannot drift into agreeing with a literal.
    //
    // These three are on the DEFAULT-rendered panel. `restaurant-payment-connection`
    // deliberately is NOT in this list: it lives inside the collapsed Stripe/EDC
    // cards at :1534/:1689, so asserting it here would fail on layout rather than
    // on i18n. The key's presence is covered by the case above.
    for (const key of [
      'restaurant-payment-display-label',
      'restaurant-payment-cash-presets',
      'restaurant-payment-auto-cash-drawer',
    ]) {
      expect(screen.getByText(bundleValue(bundle, key))).toBeInTheDocument();
    }
  });

  it('leaves no hardcoded English label, aria-label or placeholder in the source', () => {
    // The source-level half: a literal can render the right words and still BE a
    // literal. Only reading the file catches that.
    const src = fs.readFileSync(
      path.resolve(
        process.cwd(),
        'src/features/restaurant/screens/RestaurantPaymentsScreen.tsx',
      ),
      'utf-8',
    );
    const offenders = src
      .split('\n')
      .map((line, i) => ({ n: i + 1, line }))
      .filter(({ line }) =>
        /aria-label="[A-Z]/.test(line) ||
        /<span className="resto-compact-(label|block-title)">[A-Z]/.test(line) ||
        /placeholder="(Cash|e\.g\.)/.test(line) ||
        // The card copy swept in the sibling round: the five PaymentMethodCard
        // descriptions/badges, the option labels on every SettingsSelect, and
        // the EDC "None" row were literals until then.
        /(description|badge)="[A-Z]/.test(line) ||
        // A SettingsSelect option label, but NOT a `DraftRail` seed row: the two
        // seed rows (midtrans/stripe) carry a persisted `rail_code` and their
        // label is STORED, so localizing it would write a locale-dependent value
        // into the merchant's database. Display copy is what this guard owns.
        (/label: '[A-Z]/.test(line) && !/rail_code:/.test(line)) ||
        /^\s*(Currency|Verify Keys)$/.test(line) ||
        /(title|message): '[A-Z]/.test(line));
    expect(
      offenders.map((o) => `${o.n}: ${o.line.trim().slice(0, 70)}`),
      'these lines hardcode user-visible English again — route them through l10n.getString',
    ).toEqual([]);
  });
});

// ── The device's condition: NO persisted rails (F40) ────────────────────
//
// ⚠️ WHAT THESE CASES DO AND DO NOT PROVE — read before trusting them.
//
// THEY DO distinguish the two branches of `mergeCoreRails` — the `match` branch
// (a persisted row) from the `else` branch (`CORE_DEFAULTS`). The pre-existing
// case for this property supplies `card` as a persisted row, so the DEFAULTED
// branch had no test at all.
//
// THEY DO NOT reproduce the device bug. These pass against the real component,
// while the tablet — with the same condition, an empty rail table — leaves the
// screen clean and Save disabled. jsdom and the device disagree here, so the cause
// is NOT in this component's dirty logic as exercised by these mocks, and a fix
// aimed at this file alone would be aimed at the wrong thing.
//
// The open question this leaves, recorded rather than guessed at: what differs
// between the mocked load and the real IPC one. Candidates checked so far — the
// load effect is NOT re-running on render (a re-run would emit its failure toast),
// and `drafts` IS updated by the toggle (the card's `isExpanded` side effect
// fires). See the F40 note in `todo-restaurant-pos-reliability.md` for the device
// evidence and the reproduction steps.
//
// `mergeCoreRails` fills every core rail from `CORE_DEFAULTS` when the store has
// no matching row (`paymentRailsLogic.ts:70-77`). The tablet's store database
// holds ZERO rail rows, so that is the branch it takes — and on that branch,
// toggling a core rail did NOT mark the screen dirty: the header stayed on
// "All changes saved" and Save stayed disabled, so the operator's change could
// not be persisted at all.
//
// The existing case (`toggling a rail onto a dirty screen enables Save`) passes
// because its fixture supplies `card` as a PERSISTED row, taking the `match`
// branch at `:62-69` instead. Both branches were therefore never distinguished:
// one had a test and the other, the one the real device is on, did not.
//
// This case supplies an EMPTY rail list, which is what the tablet actually
// returns, and asserts the same property.
describe('RestaurantPaymentsScreen — dirty tracking with NO persisted rails (F40)', () => {
  it('toggling a DEFAULTED core rail marks the screen dirty and enables Save', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    // The device's condition: the store has no rail rows at all.
    mocks.getMethods.mockResolvedValue([]);

    await renderScreen();
    // The core set is synthesised from CORE_DEFAULTS, so the cards render.
    const cashToggle = await screen.findByTestId('payment-card-toggle-cash');
    const saveBtn = screen.getByTestId('restaurant-payments-save-btn');
    expect(cashToggle).toBeChecked();
    expect(saveBtn).toBeDisabled();

    await user.click(cashToggle);
    expect(cashToggle).not.toBeChecked();

    // The property under test: a real change on a defaulted rail is DIRTY.
    // On the defect this stays disabled, because the baseline was seeded from
    // the same defaulted array and the toggle never diverges from it.
    expect(
      saveBtn,
      'a toggled core rail left the screen CLEAN, so the change cannot be saved — ' +
        'this is the state the tablet is in when its store holds no rail rows',
    ).toBeEnabled();
  });

  it('the dirty header agrees with the Save button on a defaulted rail', async () => {
    // The header is the operator-facing half of the same computation; a screen
    // that forbids Save while saying "All changes saved" is worse than one that
    // merely disables it.
    const user = await import('@testing-library/user-event').then((m) => m.default);
    mocks.getMethods.mockResolvedValue([]);
    await renderScreen();

    expect(screen.getByText('All changes saved')).toBeInTheDocument();
    await user.click(await screen.findByTestId('payment-card-toggle-cash'));
    expect(
      screen.getByText('Unsaved changes'),
      'the header still claims everything is saved after an unsaved edit',
    ).toBeInTheDocument();
  });

  it('a persisted rail still marks dirty (guards the case above)', async () => {
    // Confirms the two branches are genuinely different, so a fix for the
    // defaulted case cannot silently regress the persisted one.
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    const card = await screen.findByTestId('payment-card-toggle-card');
    expect(card).not.toBeChecked();
    await user.click(card);
    expect(screen.getByTestId('restaurant-payments-save-btn')).toBeEnabled();
  });
});

// ── F40: the baseline must be seeded even when there is no primary location ──
//
// The tablet's observed state: rails RENDER, but toggling one leaves the header on
// "All changes saved" and Save disabled, and the store's `local_payment_methods`
// table keeps ZERO rows — so the change cannot be persisted at all.
//
// Cause: `originalsRef` starts as `{ drafts: [] }` and was filled only inside
// `if (primary)`. With a falsy `primary` the screen still renders rails (they come
// from the `useState` initializer), but the `dirty` memo hits `length === 0` and
// returns false for ever.
describe('RestaurantPaymentsScreen — no primary location still tracks dirty (F40)', () => {
  it('a rail toggle is dirty when the location lookup returns nothing', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    // The device's condition: no primary location, so the load's seeding block
    // (:377-395) never runs.
    mocks.getPrimary.mockResolvedValue(null);

    await renderScreen();

    const cashToggle = await screen.findByTestId('payment-card-toggle-cash');
    const saveBtn = screen.getByTestId('restaurant-payments-save-btn');
    expect(cashToggle).toBeChecked();
    expect(saveBtn).toBeDisabled();

    await user.click(cashToggle);
    expect(cashToggle).not.toBeChecked();

    expect(
      saveBtn,
      'with no primary location the rail toggle cannot be saved at all — the ' +
        'baseline stayed empty, so `dirty` was pinned false. This is the tablet state.',
    ).toBeEnabled();
  });

  it('the header agrees once an edit is made without a primary location', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    mocks.getPrimary.mockResolvedValue(null);
    await renderScreen();

    expect(screen.getByText('All changes saved')).toBeInTheDocument();
    await user.click(await screen.findByTestId('payment-card-toggle-cash'));
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument();
  });
});

// ── F40 follow-up: a Retry must leave the baseline consistent ─────────────
//
// The F40 fix seeds the dirty baseline in the load's `finally` when it is still
// empty — the only path that reaches it is one where the loaded-path seeding at
// `:407` never ran. This case exercises the sequence that would expose an
// inconsistency: the first load FAILS, then Retry SUCCEEDS, and the screen must
// come back CLEAN with Save disabled.
//
// It guards the conditional `length === 0` guard: if that guard re-seeded on the
// retry while the loaded path also seeded, the baseline could disagree with the
// drafts the screen is showing, and the screen would report "Unsaved changes" the
// moment it loaded.
describe('RestaurantPaymentsScreen — a Retry after a failure loads clean (F40)', () => {
  it('comes back clean and disables Save once the retry succeeds', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    // First read fails outright.
    mocks.getMethods.mockRejectedValueOnce(new Error('rail read failed'));
    await renderScreen();

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-payments-load-error')).toBeInTheDocument();
    });

    // Retry succeeds with the normal fixture (a primary location and rails).
    mocks.getMethods.mockResolvedValue(RAILS.map((r) => ({ ...r })));
    await user.click(screen.getByTestId('restaurant-payments-load-retry-btn'));

    await waitFor(() => {
      expect(screen.queryByTestId('restaurant-payments-load-error')).not.toBeInTheDocument();
    });

    // The loaded values and the baseline must agree, so the screen is clean.
    expect(
      screen.getByTestId('restaurant-payments-save-btn'),
      'the screen reports dirty immediately after a successful load — the baseline ' +
        'and the rendered drafts disagree, so Save is enabled with nothing to save',
    ).toBeDisabled();
    expect(screen.getByText('All changes saved')).toBeInTheDocument();

    // And a real edit afterwards must still be dirty — the fix must not have
    // traded a stuck-clean screen for a stuck-dirty one.
    await user.click(await screen.findByTestId('payment-card-toggle-card'));
    expect(screen.getByTestId('restaurant-payments-save-btn')).toBeEnabled();
  });
});

describe('RestaurantPaymentsScreen — the MDR field', () => {
  // The Midtrans card asks for an "MDR Fee (%)" and stores it in the qris rail's
  // parameters bag. Nothing in this repo reads that key: not the QRIS charge path
  // (useAutoQr / qris_auto_charge_scoped pass the payable amount, no fee), not the
  // bridge (crates/kasirmu-bridge/src/qris_auto.rs), not the core, not reporting —
  // `grep -rn surcharge crates apps modules platform` finds no reader at all. The
  // field was therefore a control that promised a surcharge and applied none, and
  // it accepted any text, so the bag could hold a value the QRIS fee engine
  // (crates/qris-core/src/amount.rs calculate_percentage_fee) would refuse.
  const mountQris = async () => {
    mocks.getMethods.mockResolvedValue([
      { rail_code: 'qris', label: 'QRIS', is_enabled: true, parameters: QRIS_BAG, scope: 'entity' as const },
    ]);
    await renderScreen();
    await screen.findByText('QRIS');
    return screen.getByTestId('qris-surcharge-input');
  };

  const savedQrisBag = () => {
    const payload = mocks.setMethods.mock.calls[0]?.[2] as { rail_code: string; parameters: string }[];
    const entry = payload.find((r) => r.rail_code === 'qris')!;
    return JSON.parse(entry.parameters) as Record<string, unknown>;
  };

  it('shows no fee a store never configured', async () => {
    const input = await mountQris();
    // QRIS_BAG carries no surcharge key, so the field must be empty: 0.7 was the
    // useState seed and it made every merchant look like they had set a fee.
    expect(input).toHaveValue('');
  });

  it('refuses text the fee engine could not read, and keeps it out of the bag', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const input = await mountQris();

    await user.type(input, 'abc');

    expect(screen.getByTestId('qris-surcharge-error')).toBeInTheDocument();
    expect(input).toHaveAttribute('aria-invalid', 'true');

    // Save must not quietly persist every other edit while dropping this rate:
    // with an unreadable rate typed, the button stays off even once the screen is
    // dirty for another reason (the card toggle here).
    await user.type(screen.getByTestId('qris-nmid-input'), 'ID1');
    const save = screen.getByRole('button', { name: 'Save' });
    expect(save).toBeDisabled();
    await user.click(save);
    expect(mocks.setMethods).not.toHaveBeenCalled();
  });

  it('stores a rate the engine can read, and says what it is for', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);
    const input = await mountQris();

    await user.type(input, '0.75');

    expect(screen.queryByTestId('qris-surcharge-error')).toBeNull();
    expect(screen.getByTestId('qris-surcharge-hint')).toHaveTextContent(
      productsFtlLine('restaurant-payment-midtrans-mdr-hint'),
    );

    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(mocks.setMethods).toHaveBeenCalledTimes(1);
    });
    expect(savedQrisBag()['surcharge']).toBe('0.75');
  });

  it('shows no merchant NMID the store never owned either', async () => {
    // Same class as the rate above, on the field next to it: the NMID seeded
    // 'ID1020030040050', an example from the placeholder, so every merchant's card
    // displayed an NMID that is not theirs while the bag held no nmid key at all.
    await mountQris();
    expect(screen.getByTestId('qris-nmid-input')).toHaveValue('');
  });
});

describe('RestaurantPaymentsScreen — parameter hydration and stale-session guards', () => {
  // Measured 2026-12-26 over this file plus paymentsSaveLocationRace: 398/450
  // statements. What was left was the hydration of the stored parameters bags (the
  // suite only ever returned '{}'), the unknown-rail arms of the two updaters, the
  // stale-session guard on Test Connection and on Save, and the Escape/unsaved pair.
  const railOf = (code: string, label: string, parameters: string, isEnabled = true) => ({
    rail_code: code,
    label,
    is_enabled: isEnabled,
    parameters,
    scope: 'entity' as const,
  });

  // An ENABLED card starts expanded (PaymentMethodCard seeds isExpanded from
  // `enabled`), so an unconditional click there COLLAPSES it and the body
  // unmounts — which is exactly how this describe first failed.
  const expandCard = async (
    user: { click: (el: Element) => Promise<void> },
    id: string,
  ): Promise<void> => {
    const button = screen.getByTestId('payment-card-expand-' + id);
    if (button.getAttribute('aria-expanded') !== 'true') await user.click(button);
  };

  // Lose the session AFTER the rails have loaded. Mounting with an empty token
  // never reaches the cards at all: the load effect returns at :395, so the
  // stale-session guards are only reachable through this flip.
  const loseSession = async (): Promise<void> => {
    await act(async () => {
      mocks.sessionToken = '';
      mocks.tokenListeners.forEach((listener) => listener());
    });
  };

  it('hydrates every rail bag and both gateway configs over the stored row', async () => {
    mocks.getMethods.mockResolvedValue([
      railOf('cash', 'Cash', JSON.stringify({ autoKick: true, presets: ['1000', 'exact'] })),
      railOf('qris', 'QRIS', JSON.stringify({ mode: 'dynamic', nmid: 'ID99', surcharge: '0.5' })),
      railOf('card', 'Card', '{}', false),
      railOf('midtrans', 'Midtrans', JSON.stringify({
        env: 'sandbox', merchantId: 'M-1', clientKey: 'CK-1', serverKey: 'SK-1',
        channels: { gopay: true },
      })),
      railOf('stripe', 'Stripe', JSON.stringify({
        mode: 'live', publishableKey: 'pk-1', secretKey: 'sk-1', reader: 'reader-1', currency: 'USD',
      })),
    ]);
    // The gateway row is the authority for the two credentials: it must win over the
    // rail bag copy, which is what F4's split ever wrote.
    mocks.getGateway.mockImplementation((_token: string, code: string) =>
      Promise.resolve(
        code === 'midtrans'
          ? { isActive: true, configJson: JSON.stringify({ env: 'production', merchantId: 'M-2', clientKey: 'CK-2', serverKey: 'SK-2' }) }
          : { isActive: false, configJson: JSON.stringify({ mode: 'test', publishableKey: 'pk-2', secretKey: 'sk-2' }) },
      ),
    );
    const user = await import('@testing-library/user-event').then((m) => m.default);

    await renderScreen();
    await screen.findByText('Stripe');

    await expandCard(user, 'cash');
    expect(screen.getByTestId('cash-drawer-kick-toggle')).toHaveAttribute('aria-checked', 'true');
    // The chips are a FIXED list; the stored presets only decide which are pressed.
    expect(screen.getByTestId('cash-preset-1000')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('cash-preset-exact')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('cash-preset-2000')).toHaveAttribute('aria-pressed', 'false');

    await expandCard(user, 'qris');
    expect(screen.getByTestId('qris-nmid-input')).toHaveValue('ID99');
    expect(screen.getByTestId('qris-surcharge-input')).toHaveValue('0.5');

    await expandCard(user, 'midtrans');
    expect(screen.getByTestId('midtrans-merchant-id-input')).toHaveValue('M-2');
    expect(screen.getByTestId('midtrans-client-key-input')).toHaveValue('CK-2');
    expect(screen.getByTestId('midtrans-server-key-input')).toHaveValue('SK-2');
    // The channels map survived as an OBJECT (the string arm is ignored).
    expect(screen.getByTestId('midtrans-channel-gopay')).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByTestId('midtrans-channel-shopeepay')).toHaveAttribute('aria-pressed', 'false');

    await expandCard(user, 'stripe');
    expect(screen.getByTestId('stripe-pub-key-input')).toHaveValue('pk-2');
    expect(screen.getByTestId('stripe-sec-key-input')).toHaveValue('sk-2');
  });

  it('treats an unreadable parameters bag as empty instead of dropping the rail', async () => {
    mocks.getMethods.mockResolvedValue([railOf('cash', 'Cash', '{not json')]);
    const user = await import('@testing-library/user-event').then((m) => m.default);

    await renderScreen();
    await screen.findByText('Cash');
    await expandCard(user, 'cash');
    // A preset chip, not the drawer switch: both call updateRailParams, but the
    // chip is a plain <button> — the switch's input lives inside its own <label
    // htmlFor> pair, so its activation toggles twice and a click from unchecked
    // lands back on the same value (SwitchToggle.test.tsx pins that activation).
    await user.click(screen.getByTestId('cash-preset-100000'));
    await waitFor(() => expect(screen.getByTestId('restaurant-payments-save-btn')).toBeEnabled());
    await user.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(mocks.setMethods).toHaveBeenCalledTimes(1));
    const payload = mocks.setMethods.mock.calls[0]?.[2] as { rail_code: string; parameters: string }[];
    const cash = payload.find((r) => r.rail_code === 'cash')!;
    // The unreadable bag was replaced by a real object rather than dropped: the
    // write is valid JSON holding ONLY the new key, and the clicked chip (which
    // the default set had pressed) is the one the merge removed.
    const written = JSON.parse(cash.parameters) as { presets?: string[] };
    expect(Array.isArray(written.presets)).toBe(true);
    expect(written.presets).not.toContain('100000');
    expect(cash.rail_code).toBe('cash');
  });

  // CEILINGS, measured after this describe landed: 441/450 statements,
  // 115/115 functions, 250/296 branches. The nine statements left are all
  // unreachable from the UI, not unwritten:
  //   :633-648 / :659   updateRailParams / updateRailLabel append arm — every
  //                     code the screen can call them with comes from a rendered
  //                     draft, and mergeCoreRails always merges the five core
  //                     rails into the list.
  //   :675              handleToggleRail out-of-range guard — the index is
  //                     drafts.indexOf(rail), taken from the list being rendered.
  //   :696-710          handleToggleCode append arm — same reason.
  //   :736-740          the code-required toast — sanitizeRailCode turns every
  //                     disallowed character into '-', so it can only return ''
  //                     for an input whose trim() is empty, and Add is disabled
  //                     for exactly that input.
  //   :796              handleSave mdrInvalid guard — the same condition
  //                     disables the button.

  it('adds a custom rail under its sanitized code when the label is blank', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);

    await renderScreen();
    await screen.findByText('GoPay');
    await user.type(screen.getByTestId('new-rail-code-input'), 'BCA VA');
    await user.click(screen.getByTestId('add-custom-rail-btn'));

    // label falls back to the sanitized code, uppercased, and the card appears.
    expect(await screen.findByText('BCA-VA')).toBeInTheDocument();
    expect(screen.getByTestId('payment-card-toggle-bca-va')).toBeInTheDocument();
  });

  it('reports Test Connection against a session that has gone', async () => {
    // The suite mounts products/settings only; the auth sentence lives in sales.ftl.
    const salesFtl = (await import('@/locales/sales.ftl?raw')).default;
    const user = await import('@testing-library/user-event').then((m) => m.default);
    // The Test button only exists once a default EDC terminal is chosen, and
    // that value is seeded from the hardware profile, never from the rail bag.
    mocks.localPrefsEdc = 'edc-1';

    await renderWithProviders(<RestaurantPaymentsScreen />, productsFtl, settingsFtl, salesFtl);
    await screen.findByText('Card');
    await loseSession();
    await user.click(screen.getByTestId('edc-test-connection-btn'));

    const auth = salesFtl.split('\n').find((l: string) => l.startsWith('pos-toast-auth-required = '))!;
    expect(await screen.findByText(auth.slice('pos-toast-auth-required = '.length).trim())).toBeInTheDocument();
    expect(mocks.edcStatus).not.toHaveBeenCalled();
  });

  it('refuses to save when the session has gone, and says nothing else', async () => {
    const user = await import('@testing-library/user-event').then((m) => m.default);

    await renderScreen();
    await screen.findByText('GoPay');
    await loseSession();
    await user.click(screen.getByTestId('payment-card-toggle-gopay'));
    await user.click(screen.getByTestId('restaurant-payments-save-btn'));
    await new Promise((r) => setTimeout(r, 30));

    expect(mocks.setMethods).not.toHaveBeenCalled();
    expect(mocks.setGateway).not.toHaveBeenCalled();
  });

  it('goes back on Escape when clean, and keeps the key for an open dialog', async () => {
    const onBack = vi.fn();
    await renderScreen({ onBack });
    await screen.findByText('GoPay');

    // A key pressed inside a dialog belongs to the dialog. This screen has no
    // confirm dialog — remove is immediate — so the open dialog is the
    // unsaved-changes one, reached by dirtying a rail and then pressing Back.
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await user.click(screen.getByTestId('payment-card-toggle-gopay'));
    await user.click(screen.getByTestId('restaurant-payments-back-btn'));
    const dialog = await screen.findByTestId('unsaved-dialog-save');
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(onBack).not.toHaveBeenCalled();

    // The dialog's own Escape handler closes it; the screen's listener must not
    // have fired along the way, because the wrapper element carried role=dialog.
    await waitFor(() => expect(screen.queryByTestId('unsaved-dialog-save')).toBeNull());
    expect(onBack).not.toHaveBeenCalled();

    // Any other key is ignored outright.
    fireEvent.keyDown(document, { key: 'a' });
    expect(onBack).not.toHaveBeenCalled();

    // Once the dialog is gone the same key is the screen's again.
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(await screen.findByTestId('unsaved-dialog-save')).toBeInTheDocument();
    await user.click(screen.getByTestId('unsaved-dialog-discard'));
    await waitFor(() => expect(onBack).toHaveBeenCalled());
  });

  it('saves from the unsaved-changes dialog and closes it', async () => {
    const onBack = vi.fn();
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen({ onBack });
    await screen.findByText('GoPay');

    await user.click(screen.getByTestId('payment-card-toggle-gopay'));
    await user.click(screen.getByTestId('restaurant-payments-back-btn'));
    await screen.findByTestId('unsaved-dialog-save');
    await user.click(screen.getByTestId('unsaved-dialog-save'));

    await waitFor(() => expect(mocks.setMethods).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByTestId('unsaved-dialog-save')).toBeNull());
    expect(onBack).not.toHaveBeenCalled();
  });
});

// ── Half-configured gateways (round 246) ─────────────────────────────────────
//
// Every gateway fixture in this file is either EMPTY or COMPLETE. The hydration
// blocks read each key behind its own `if (p.key)`, so a bag carrying one key and
// not the others had never been loaded — and the two credential buttons had only
// ever been pressed with both fields filled.
describe('RestaurantPaymentsScreen — half-configured gateways (round 246)', () => {
  const railOf = (code: string, label: string, parameters: string, isEnabled = true) => ({
    rail_code: code,
    label,
    is_enabled: isEnabled,
    parameters,
    scope: 'entity' as const,
  });

  const expandCard = async (user: { click: (el: Element) => Promise<void> }, id: string) => {
    const button = screen.getByTestId('payment-card-expand-' + id);
    if (button.getAttribute('aria-expanded') !== 'true') await user.click(button);
  };

  it('loads a Midtrans bag that carries only a merchant id, and still asks for keys', async () => {
    mocks.getMethods.mockResolvedValue([
      railOf('cash', 'Cash', '{}'),
      railOf('qris', 'QRIS', '{}'),
      railOf('card', 'Card', '{}', false),
      railOf('midtrans', 'Midtrans', JSON.stringify({ merchantId: 'M-3' })),
      railOf('stripe', 'Stripe', '{}'),
    ]);
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByTestId('payment-card-midtrans');

    await expandCard(user, 'midtrans');
    // The one key that IS in the bag reached the field; the three that are not
    // stayed empty rather than inheriting a neighbour's value.
    expect(screen.getByTestId('midtrans-merchant-id-input')).toHaveValue('M-3');
    expect(screen.getByTestId('midtrans-client-key-input')).toHaveValue('');
    expect(screen.getByTestId('midtrans-server-key-input')).toHaveValue('');

    await user.click(screen.getByTestId('midtrans-test-api-btn'));
    expect(screen.getByText('Please enter Client Key and Server Key')).toBeInTheDocument();
  });

  it('loads a Stripe bag that carries only a publishable key, and asks for the secret', async () => {
    mocks.getMethods.mockResolvedValue([
      railOf('cash', 'Cash', '{}'),
      railOf('qris', 'QRIS', '{}'),
      railOf('card', 'Card', '{}', false),
      railOf('midtrans', 'Midtrans', '{}'),
      railOf('stripe', 'Stripe', JSON.stringify({ publishableKey: 'pk-3' })),
    ]);
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByTestId('payment-card-stripe');

    await expandCard(user, 'stripe');
    expect(screen.getByTestId('stripe-pub-key-input')).toHaveValue('pk-3');
    expect(screen.getByTestId('stripe-sec-key-input')).toHaveValue('');

    await user.click(screen.getByTestId('stripe-verify-keys-btn'));
    expect(screen.getByText('Please enter Publishable Key and Secret Key')).toBeInTheDocument();
  });

  it('reports a terminal that is not ready instead of a green test', async () => {
    mocks.localPrefsEdc = EDC_TERMINALS[0]!.id;
    mocks.edcStatus.mockResolvedValue({ status: 'offline' });
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByTestId('payment-card-card');

    // The button only exists once a terminal is selected, so this is the only
    // state from which Test Connection can run at all.
    await expandCard(user, 'card');
    await user.click(screen.getByTestId('edc-test-connection-btn'));

    expect(await screen.findByText('Test Connection: OFFLINE')).toBeInTheDocument();
    expect(mocks.edcStatus).toHaveBeenCalledWith('tok-1', EDC_TERMINALS[0]!.id);
  });
  it('lets a stored gateway config with one key win, and leaves the rest empty', async () => {
    // The gateway row is read AFTER the rail bag and only exists for a configured
    // provider, so its own partial payload is a second place the `if (p.key)` guards
    // run — the complete-config fixture was the only one that had ever been loaded.
    mocks.getMethods.mockResolvedValue([
      railOf('cash', 'Cash', '{}'),
      railOf('qris', 'QRIS', '{}'),
      railOf('card', 'Card', '{}', false),
      railOf('midtrans', 'Midtrans', '{}'),
      railOf('stripe', 'Stripe', '{}'),
    ]);
    mocks.getGateway.mockImplementation((_token: string, code: string) =>
      Promise.resolve(
        code === 'midtrans'
          ? { isActive: true, configJson: JSON.stringify({ merchantId: 'M-4' }) }
          : { isActive: true, configJson: JSON.stringify({ publishableKey: 'pk-4' }) },
      ),
    );
    const user = await import('@testing-library/user-event').then((m) => m.default);
    await renderScreen();
    await screen.findByTestId('payment-card-midtrans');

    await expandCard(user, 'midtrans');
    expect(screen.getByTestId('midtrans-merchant-id-input')).toHaveValue('M-4');
    expect(screen.getByTestId('midtrans-client-key-input')).toHaveValue('');
    expect(screen.getByTestId('midtrans-server-key-input')).toHaveValue('');

    await expandCard(user, 'stripe');
    expect(screen.getByTestId('stripe-pub-key-input')).toHaveValue('pk-4');
    expect(screen.getByTestId('stripe-sec-key-input')).toHaveValue('');
  });
});
