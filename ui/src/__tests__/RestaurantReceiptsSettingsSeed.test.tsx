// ── Where the receipts form SEEDS FROM, and the one race it arbitrates ──
//
// The 2,267-line RestaurantReceiptsScreen suite renders this screen without a
// SettingsProvider, so `useOptionalSettings()` is null and the form seeds from
// FALLBACK_SETTINGS (RestaurantReceiptsScreen.tsx:49-72) in every case it has.
// Four seed arms therefore measured zero:
//
//   * :284  `if (settingsCtx?.loading) return;` — the gate that stops the form
//           seeding itself from a settings snapshot that has not arrived. Its
//           effect dependency list carries `settingsCtx?.loading` (:559) so the
//           seed re-runs the moment the load finishes.
//   * :291-299 the `?? 'half_up'` / `?? ''` / `|| 5` fallbacks and the
//           store-name title branch, all of which only execute when the REAL row
//           carries no value. The fallback constants carry values, so the arms
//           were unreachable from that suite.
//   * :347  `initialShowThousandsSep = localThousandsSep === 'true';` — the
//           browser-cache seed, reachable only when the STORE row has no value at
//           all (an older bridge, or a store that never set the key). With the
//           fallback settings the row always says 'none', so the guard at :346
//           was false every time.
//
// The last case drives the scoped-layout overlay's anti-clobber else-arm (:671):
// the layout read is held open, the operator flips Show Currency, and the overlay
// must keep the operator's value instead of overwriting it with content.showCurrency.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { useEffect, useMemo, useState, act } from 'react';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import RestaurantReceiptsScreen from '@/features/restaurant/screens/RestaurantReceiptsScreen';
import type * as SettingsApi from '@/api/settings';
import type * as ReceiptFormatApi from '@/api/receipt-format';
import type * as HardwareApi from '@/api/hardware';
import type * as LocationsApi from '@/api/locations';
import type * as SalesApi from '@/api/sales';
import type * as KdsApi from '@/api/kds';
import type * as SettingsContextModule from '@/contexts/SettingsContext';

// The one handle this file needs: a context whose `loading` we can flip and
// whose `settings` we can shape per case.
const mockSettingsCtx = vi.hoisted(() => ({ current: null as unknown }));
const setSettingScopedMock = vi.hoisted(() => vi.fn().mockResolvedValue(undefined));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: {
      user_id: 'user-1',
      username: 'test',
      role_name: 'manager',
      token: 't',
      role_id: 'r',
      display_name: 'Test',
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: true,
    isOwner: false,
  }),
}));

vi.mock('@/contexts/SettingsContext', async (importOriginal) => {
  const actual = await importOriginal<typeof SettingsContextModule>();
  return {
    ...actual,
    useOptionalSettings: () => mockSettingsCtx.current,
  };
});

vi.mock('@/api/settings', async (importOriginal) => {
  const actual = await importOriginal<typeof SettingsApi>();
  return {
    ...actual,
    getUserPreferencesScoped: vi.fn().mockResolvedValue({}),
    setSettingScoped: setSettingScopedMock,
    setUserPreferencesScoped: vi.fn().mockResolvedValue(undefined),
    getReceiptSettingsScoped: vi.fn().mockResolvedValue({ showTableNumber: false }),
    setReceiptSettingsScoped: vi.fn().mockResolvedValue(undefined),
    // Returns undefined: the hook tolerates `await undefined`, and a null profile
    // keeps the hardware half of the form on its own defaults.
    getHardwareSettingsScoped: vi.fn(),
    setHardwareSettingsScoped: vi.fn().mockResolvedValue(undefined),
  };
});

vi.mock('@/api/locations', async (importOriginal) => {
  const actual = await importOriginal<typeof LocationsApi>();
  return {
    ...actual,
    getPrimaryLocationScoped: vi.fn().mockResolvedValue({ id: 'ws-1' }),
  };
});

vi.mock('@/api/receipt-format', async (importOriginal) => {
  const actual = await importOriginal<typeof ReceiptFormatApi>();
  return {
    ...actual,
    getReceiptFormatScoped: vi.fn().mockResolvedValue(null),
    setReceiptLayoutScoped: vi.fn().mockResolvedValue({}),
  };
});

vi.mock('@/api/hardware', async () => {
  const actual = await vi.importActual<typeof HardwareApi>('@/api/hardware');
  return {
    ...actual,
    listDisplays: vi.fn(() => Promise.resolve([])),
    displayShow: vi.fn(() => Promise.resolve()),
    displayClear: vi.fn(() => Promise.resolve()),
    openCashDrawerScoped: vi.fn().mockResolvedValue({ opened: true }),
  };
});

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<typeof SalesApi>();
  return { ...actual, printSalesReceipt: vi.fn().mockResolvedValue({ printed: true }) };
});

vi.mock('@/api/kds', async (importOriginal) => {
  const actual = await importOriginal<typeof KdsApi>();
  return { ...actual, printKdsChitScoped: vi.fn().mockResolvedValue(true) };
});

import { getReceiptFormatScoped } from '@/api/receipt-format';

import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';

const FTL = [salesFtl, productsFtl, inventoryFtl, settingsFtl];

/** The scoped layout the overlay reads: 80 mm, 5/8/3/3, currency grouping OFF. */
const LAYOUT_EFFECTIVE = {
  layout: {
    paperWidthMm: 80,
    marginTopMm: 5,
    marginBottomMm: 8,
    marginLeftMm: 3,
    marginRightMm: 3,
    showLogo: null,
    printCopies: null,
    showTableNumber: false,
    footerNote: '',
  },
  content: {
    showTax: true,
    showCurrency: false,
    footerText: '',
    decimalSeparator: 'dot',
    requiredFields: [],
  },
  contentSource: 'workspace',
  layoutSource: 'workspace',
};

/** A receipt row with every value an older bridge would have shipped. */
const FULL_RECEIPT = {
  showCurrency: false,
  decimalSeparator: 'dot',
  showTax: true,
  footer: '',
  paperWidth: 'standard',
  showTableNumber: false,
  marginTop: 5,
  marginBottom: 8,
  marginLeft: 3,
  marginRight: 3,
  taxRoundingMode: 'half_up',
};

/** A receipt row from a bridge that never sent the geometry or the footer. */
const SPARSE_RECEIPT = {
  showCurrency: false,
  decimalSeparator: 'dot',
  showTax: true,
  paperWidth: 'standard',
  showTableNumber: false,
};

type Row = Record<string, unknown>;

function makeSettings(over: { receipt?: Row; store?: Row } = {}) {
  return {
    receipt: { ...FULL_RECEIPT, ...over.receipt },
    store: {
      name: '',
      address: '',
      taxId: '',
      currency: 'IDR',
      branch: '',
      logo: '',
      thousandsSeparator: 'none',
      ...over.store,
    },
  };
}

function makeCtx(settings: unknown, extra: Row = {}) {
  return {
    settings,
    loading: false,
    error: null,
    hasPartialError: false,
    refetch: vi.fn().mockResolvedValue(undefined),
    lastChangedKeys: [],
    markSettingsUpdated: vi.fn(),
    ...extra,
  };
}

/**
 * A context that reports `loading: true` first and `false` once revealed — the
 * shape a cold start has, and the only way :284 can execute.
 */
let revealLoaded: (() => void) | null = null;
function LoadingGateHarness({ settings }: { settings: unknown }) {
  const [loading, setLoading] = useState(true);
  // Assigned from an effect, not during render: the component must stay pure, and
  // the test only needs the handle after the mount flush anyway.
  useEffect(() => {
    revealLoaded = () => setLoading(false);
    return () => {
      revealLoaded = null;
    };
  }, []);
  const ctx = useMemo(() => makeCtx(settings, { loading }), [settings, loading]);
  mockSettingsCtx.current = ctx;
  return <RestaurantReceiptsScreen />;
}

beforeEach(() => {
  mockSettingsCtx.current = null;
  revealLoaded = null;
  vi.mocked(getReceiptFormatScoped).mockReset();
  vi.mocked(getReceiptFormatScoped).mockResolvedValue(LAYOUT_EFFECTIVE as never);
  setSettingScopedMock.mockClear();
});

describe('RestaurantReceiptsScreen — the settings row it seeds from', () => {
  it('leaves the form unseeded until the settings context finishes loading', async () => {
    // Store name present: the title input must stay empty while loading and then
    // carry the uppercased name, which is :284 followed by :298's THEN arm.
    const settings = makeSettings({ store: { name: 'Warung Budi' } });
    await renderWithProviders(<LoadingGateHarness settings={settings} />, ...FTL);

    const title = screen.getByLabelText(/Receipt Title/i) as HTMLInputElement;
    expect(title.value).toBe('');
    expect(mockSettingsCtx.current).toMatchObject({ loading: true });

    await act(async () => {
      revealLoaded?.();
    });

    await waitFor(() => expect(title.value).toBe('WARUNG BUDI'));
    expect(mockSettingsCtx.current).toMatchObject({ loading: false });
  });

  it('falls back to the built-in geometry, title and digit grouping on a sparse row', async () => {
    // The cache says grouping ON; the store row carries NO value at all (:346
    // true), so the cache is the only seed left — :347.
    localStorage.setItem('resto_rcpt_thousands_sep:default', 'true');
    // Built EXACTLY, not merged: the fallback arms only run when the key is absent,
    // and a merged fixture keeps it present-but-empty, which is a different branch.
    const settings = {
      receipt: SPARSE_RECEIPT,
      store: { name: 'Warung Budi', currency: 'IDR', thousandsSeparator: undefined },
    };
    mockSettingsCtx.current = makeCtx(settings);
    await renderWithProviders(<RestaurantReceiptsScreen />, ...FTL);

    // :293-296 — `Math.max(3, undefined || default)` for all four margins.
    expect((screen.getByLabelText(/Top/i) as HTMLInputElement).value).toBe('5');
    expect((screen.getByLabelText(/Bottom/i) as HTMLInputElement).value).toBe('8');
    expect((screen.getByLabelText(/Left/i) as HTMLInputElement).value).toBe('3');
    expect((screen.getByLabelText(/Right/i) as HTMLInputElement).value).toBe('3');

    // :291 `?? 'half_up'`, :292 `?? ''`, :297 `?? ''`, :299 `?? ''` — the arms
    // whose observable is "the built-in value stands", plus :298's THEN arm.
    expect((screen.getByLabelText(/Receipt Title/i) as HTMLInputElement).value).toBe('WARUNG BUDI');
    expect((screen.getByLabelText(/Header Line 1/i) as HTMLInputElement).value).toBe('');

    expect(screen.getByLabelText(/Show Thousands Separator/i)).toHaveAttribute('aria-checked', 'true');
  });

  it('keeps the store digit-grouping value when the browser cache disagrees', async () => {
    // The STORE is authoritative (:341-344): a cached 'false' must not resurrect a
    // choice another terminal has since changed.
    localStorage.setItem('resto_rcpt_thousands_sep:default', 'false');
    const settings = makeSettings({ store: { thousandsSeparator: 'dot' } });
    mockSettingsCtx.current = makeCtx(settings);
    await renderWithProviders(<RestaurantReceiptsScreen />, ...FTL);

    expect(screen.getByLabelText(/Show Thousands Separator/i)).toHaveAttribute('aria-checked', 'true');
  });

  it('keeps a toggle the operator changed while the scoped layout was still in flight', async () => {
    // The overlay applies content.showCurrency=false when it lands. By then the
    // operator has switched currency ON, so `cur !== originalsRef.showCurrency`
    // and the updater must return `cur` (:671) rather than the loaded value.
    const settings = makeSettings();
    mockSettingsCtx.current = makeCtx(settings);

    let release: (v: unknown) => void = () => {};
    const pending = new Promise((resolve) => {
      release = resolve;
    });
    vi.mocked(getReceiptFormatScoped).mockReturnValueOnce(pending as never);

    const user = userEvent.setup();
    await renderWithProviders(<RestaurantReceiptsScreen />, ...FTL);

    const toggle = screen.getByLabelText(/Show Currency/i);
    expect(toggle).toHaveAttribute('aria-checked', 'false');

    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-checked', 'true');

    await act(async () => {
      release(LAYOUT_EFFECTIVE);
      await pending;
    });

    await waitFor(() => expect(toggle).toHaveAttribute('aria-checked', 'true'));
    // The preview still renders the currency prefix — the loaded layout did not
    // win the field back.
    expect(screen.getByText('Rp 109000')).toBeInTheDocument();
  });
});
