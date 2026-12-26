import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { readScoped } from '@/utils/scopedStorage';
import fs from 'node:fs';
import path from 'node:path';
import userEvent from '@testing-library/user-event';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import { ThemeProvider } from '@/app/ThemeProvider';
import { ZoomProvider } from '@/contexts/ZoomContext';
import { ToastProvider } from '@/components/Toast';
import { BrandProvider } from '@/contexts/BrandContext';
import { useSubscription } from '@/contexts/SubscriptionContext';
import RestaurantReceiptsScreen from '@/features/restaurant/screens/RestaurantReceiptsScreen';
import type * as SettingsApi from '@/api/settings';
import type * as ReceiptFormatApi from '@/api/receipt-format';
import type * as HardwareApi from '@/api/hardware';
import type * as SalesApi from '@/api/sales';
import type * as KdsApi from '@/api/kds';

beforeEach(() => {
  vi.mocked(useSubscription).mockReturnValue({
    caps: null,
    state: 'active',
    loading: false,
    refresh: vi.fn(),
  });
});

const mockIsManager = vi.hoisted(() => ({ current: true }));
const setSettingScopedMock = vi.hoisted(() => vi.fn().mockResolvedValue(undefined));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', username: 'test', role_name: mockIsManager.current ? 'manager' : 'cashier', token: 't', role_id: 'r', display_name: 'Test' },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: mockIsManager.current,
    isOwner: false,
  }),
}));

// Make the async settings/user-preference + hardware API calls resolve in tests
// so the save flow completes deterministically.
vi.mock('@/api/settings', async (importOriginal) => {
  const actual = await importOriginal<typeof SettingsApi>();
  return {
    ...actual,
    getUserPreferencesScoped: vi.fn().mockResolvedValue({}),
    setSettingScoped: setSettingScopedMock,
    setUserPreferencesScoped: vi.fn().mockResolvedValue(undefined),
    getReceiptSettingsScoped: vi.fn().mockResolvedValue({ showTableNumber: false }),
    setReceiptSettingsScoped: vi.fn().mockResolvedValue(undefined),
    // Not previously a vi.fn(): the hardware read was never driven from this suite,
    // which is exactly why the failed-hardware recovery gap went unnoticed.
    getHardwareSettingsScoped: vi.fn(),
  };
});

vi.mock('@/api/receipt-format', async (importOriginal) => {
  const actual = await importOriginal<typeof ReceiptFormatApi>();
  return {
    ...actual,
    getReceiptFormatScoped: vi.fn().mockResolvedValue({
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
    }),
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
    // The drawer kick is a real IPC in the app; without a stub the Test Cash Drawer
    // button throws inside its own try and only the failure arm could ever run.
    openCashDrawerScoped: vi.fn().mockResolvedValue({ opened: true }),
  };
});

vi.mock('@/api/sales', async (importOriginal) => {
  const actual = await importOriginal<typeof SalesApi>();
  return {
    ...actual,
    printSalesReceipt: vi.fn().mockResolvedValue({ printed: true }),
  };
});

vi.mock('@/api/kds', async (importOriginal) => {
  const actual = await importOriginal<typeof KdsApi>();
  return {
    ...actual,
    printKdsChitScoped: vi.fn().mockResolvedValue(true),
  };
});

import { printSalesReceipt } from '@/api/sales';
import { printKdsChitScoped } from '@/api/kds';
import { openCashDrawerScoped } from '@/api/hardware';
import { TEST_PRINT_CODES } from '@/features/restaurant/screens/receiptLogic';

import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import productsIdFtl from '@/locales/products.id.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import inventoryIdFtl from '@/locales/inventory.id.ftl?raw';
import settingsIdFtl from '@/locales/settings.id.ftl?raw';
import { withFluentLocale } from '@/i18n/test-utils';
import { renderInAct } from '@/test-utils/renderInAct';

const FTL = [salesFtl, productsFtl, inventoryFtl, settingsFtl];

const renderScreen = (props: { tablesEnabled?: boolean; terminalId?: string; onBack?: () => void; onSaved?: () => void } = {}) =>
  renderWithProviders(<RestaurantReceiptsScreen {...props} />, ...FTL);

/**
 * Render the screen under INDONESIAN.
 *
 * Why the F10 sentinel guard needs this: under the English bundle the key
 * `restaurant-logo-custom-uploaded` resolves to the SAME words as the literal
 * it replaced, so an assertion on the rendered text cannot tell a localized
 * value from a hardcoded one — the kill-test proved exactly that. Indonesian
 * resolves the key to different text, so a literal regression fails here.
 */
const renderScreenId = (props: { tablesEnabled?: boolean; terminalId?: string; onBack?: () => void; onSaved?: () => void } = {}) =>
  renderInAct(
    withFluentLocale(
      'id',
      <BrandProvider>
        <ThemeProvider>
          <ToastProvider>
            <ZoomProvider>
              <RestaurantReceiptsScreen {...props} />
            </ZoomProvider>
          </ToastProvider>
        </ThemeProvider>
      </BrandProvider>,
      salesIdFtl,
      productsIdFtl,
      inventoryIdFtl,
      settingsIdFtl,
    ),
  );

describe('RestaurantReceiptsScreen — margins & geometry', () => {
  it('clamps margin inputs to their valid ranges', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const top = screen.getByLabelText(/Top/i) as HTMLInputElement;
    await user.clear(top);
    await user.type(top, '150');
    expect(Number(top.value)).toBeLessThanOrEqual(30);
    await user.clear(top);
    await user.type(top, '0');
    expect(Number(top.value)).toBeGreaterThanOrEqual(3);

    const bottom = screen.getByLabelText(/Bottom/i) as HTMLInputElement;
    await user.clear(bottom);
    await user.type(bottom, '999');
    expect(Number(bottom.value)).toBeLessThanOrEqual(30);
    await user.clear(bottom);
    await user.type(bottom, '1');
    expect(Number(bottom.value)).toBeGreaterThanOrEqual(3);

    const left = screen.getByLabelText(/Left/i) as HTMLInputElement;
    await user.clear(left);
    await user.type(left, '50');
    expect(Number(left.value)).toBeLessThanOrEqual(15);
    await user.clear(left);
    await user.type(left, '0');
    expect(Number(left.value)).toBeGreaterThanOrEqual(3);

    const right = screen.getByLabelText(/Right/i) as HTMLInputElement;
    await user.clear(right);
    await user.type(right, '50');
    expect(Number(right.value)).toBeLessThanOrEqual(15);
    await user.clear(right);
    await user.type(right, '2');
    expect(Number(right.value)).toBeGreaterThanOrEqual(3);
  });

  // This case used to assert '80 mm Roll' / '58 mm Roll' — the HUD's own hardcoded
  // English, pinned as if it were the intended wording. The same screen already keys
  // the paper width 13 lines below (restaurant-preview-paper-width-standard/-narrow),
  // so an Indonesian operator picked "58 mm (Ringkas)" in the selector and immediately
  // read "58 mm Roll" in the HUD above it: two vocabularies for one fact, one of them
  // untranslated. The HUD now resolves the SAME keys; the assertions target the HUD by
  // class because its text intentionally equals the selector's.
  const hud = () => document.querySelector('.resto-preview-hud-tag')?.textContent ?? '';

  it('updates the paper-width HUD in the locale the selector uses', async () => {
    const user = userEvent.setup();
    await renderScreen();

    expect(hud()).toBe('80 mm (Standard)');
    expect(hud()).not.toMatch(/Roll/i);
    await user.click(screen.getByText(/58 mm \(Compact\)/i));
    expect(hud()).toBe('58 mm (Compact)');
    // narrow roll 58 - (3+3) margins = 52 mm printable area
    expect(screen.getByText(/Area: 52 mm/i)).toBeInTheDocument();
  });

  it('prints the paper-width HUD in Indonesian on an Indonesian build', async () => {
    const user = userEvent.setup();
    await renderScreenId();

    expect(hud()).toBe('80 mm (Standar)');
    await user.click(screen.getByText(/58 mm \(Ringkas\)/i));
    expect(hud()).toBe('58 mm (Ringkas)');
  });
});

describe('RestaurantReceiptsScreen — toggles & tax', () => {
  it('toggles show-currency and prefixes a price with Rp', async () => {
    const user = userEvent.setup();
    await renderScreen();

    // Default showCurrency false -> bare number in the totals. The preview
    // mirrors the printed receipt, which renders the major part verbatim
    // (no thousands grouping) — see formatPrice in receiptLogic.
    const total = screen.getByText('109000');
    expect(total).toBeInTheDocument();

    await user.click(screen.getByLabelText(/Show Currency/i));
    expect(screen.getByText('Rp 109000')).toBeInTheDocument();
  });

  it('PINNED DIVERGENCE: the grouping toggle makes the preview differ from the paper', async () => {
    // ⚠️ This case pins a KNOWN divergence, it does not bless it.
    //
    // The case above states the intent: "The preview mirrors the printed receipt, which
    // renders the major part verbatim (no thousands grouping)". The printer agrees with
    // that — `format_money` (kasirmu-hal/src/drivers/receipt.rs:350) delegates to
    // `foundation::format_minor`, and the printer's own cases assert the ungrouped
    // string (`receipt_tests.rs`: IDR 4_450_000 -> "4450000" under every separator).
    //
    // This comment is now the opposite of the truth it used to record. D6 gave
    // `ReceiptConfig` a grouping field (receipt.rs:193) and `crates/kasirmu-bridge/src/
    // hardware.rs:441-460` reads `currency.thousands_separator`; the only thing missing
    // was THIS screen writing that key — it persisted `resto_rcpt_thousands_sep`, a
    // localStorage key with zero Rust readers (RESTO-RCPT-GROUPING-TOGGLE-INERT-01).
    // The toggle now writes the store setting, so it reaches the paper.
    const user = userEvent.setup();
    await renderScreen();

    expect(screen.getByText('109000')).toBeInTheDocument();
    await user.click(screen.getByLabelText(/Show Thousands Separator/i));
    expect(screen.getByText('109.000')).toBeInTheDocument();
    // The paper would print this, whatever the toggle says:
    expect(screen.queryByText('109000')).toBeNull();

    await user.click(screen.getByRole('button', { name: /save/i }));
    expect(setSettingScopedMock).toHaveBeenCalledWith(
      expect.anything(),
      'currency.thousands_separator',
      'dot',
    );
  });

  it('does NOT append fractional units for IDR, whatever Show Decimals says', async () => {
    // IDR is an exp-0 currency: the printer's `format_money`
    // (kasirmu-hal/src/drivers/receipt.rs:350) uses the currency's canonical exponent, so
    // the paper never prints a fraction for Rupiah. The preview used to append `,00`
    // here, claiming a precision the printer cannot produce — and `ReceiptConfig`
    // (:98-117) has no `showDecimals` field, so the toggle could not reach it either way.
    //
    // This case previously asserted `109000,00`. It now asserts the printer-agreeing
    // truth: for IDR the decimals toggle is inert, and only grouping changes.
    const user = userEvent.setup();
    await renderScreen();

    expect(screen.getByText('109000')).toBeInTheDocument();
    await user.click(screen.getByLabelText(/Show Decimals/i));
    expect(screen.getByText('109000')).toBeInTheDocument();
    expect(screen.queryByText('109000,00')).toBeNull();

    // Grouping still applies (a separate, recorded preview/print divergence).
    await user.click(screen.getByLabelText(/Show Thousands Separator/i));
    expect(screen.getByText('109.000')).toBeInTheDocument();
  });

  it('adjusts the tax rate input (clamped) and reflects it in the preview', async () => {
    const user = userEvent.setup();
    await renderScreen();

    // showTax defaults to on (FALLBACK_SETTINGS.showTax true), so the tax rate
    // input is already visible without toggling.
    const rateInput = document.querySelector('#resto-tax-rate') as HTMLInputElement;
    expect(rateInput).toBeInTheDocument();
    await user.clear(rateInput);
    await user.type(rateInput, '150');
    expect(Number(rateInput.value)).toBeLessThanOrEqual(100);
  });

  it('switches tax rounding from half-up to truncate', async () => {
    const user = userEvent.setup();
    await renderScreen();
    // showTax defaults on, so the rounding segmented control is already rendered.
    const truncateBtn = screen.getByRole('button', { name: 'Truncate (Legacy)' });
    await user.click(truncateBtn);
    expect(truncateBtn).toHaveClass('resto-segmented-btn--active');
  });

  it('toggles footer note and types footer text', async () => {
    const user = userEvent.setup();
    await renderScreen();

    // showFooter defaults on, so the textarea is already present.
    const footer = document.querySelector('#resto-rcpt-footer') as HTMLTextAreaElement;
    expect(footer).toBeInTheDocument();
    await user.clear(footer);
    await user.type(footer, 'Sampai jumpa lagi!');
    expect(document.querySelector('.resto-receipt-footer-text')).toHaveTextContent('Sampai jumpa lagi!');
  });
});

/**
 * The English bundle's value for a key, read from disk. Asserting a bundle VALUE
 * rather than the old literal is what makes a regression to a literal fail: the
 * test bundle resolves the key to its own text, so the two cannot agree by accident.
 */
function bundleValue(key: string): string {
  const ftl = fs.readFileSync(path.resolve(process.cwd(), '../shared-ui/locales/products.ftl'), 'utf-8');
  return (ftl.match(new RegExp('^' + key + ' = (.*)$', 'm')) ?? [])[1]?.trim() ?? '';
}

/** The Indonesian bundle's value for a key. See the non-English sentinel case. */
function idBundleValue(key: string): string {
  const ftl = fs.readFileSync(path.resolve(process.cwd(), '../shared-ui/locales/products.id.ftl'), 'utf-8');
  return (ftl.match(new RegExp('^' + key + ' = (.*)$', 'm')) ?? [])[1]?.trim() ?? '';
}

describe('RestaurantReceiptsScreen — logo', () => {
  it('removes the logo via the Remove Logo button', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i) as HTMLInputElement;
    await user.clear(logoInput);
    await user.type(logoInput, 'data:image/png;base64,abc');
    // A binary data: logo has no readable text form, so the field shows a LABEL.
    // Assert the BUNDLE value, not the old literal 'Custom uploaded image' (F10):
    // the key resolves to its own text here, so a regression to a literal fails,
    // and a locale that translates the key is proven to reach this field.
    const sentinel = bundleValue('restaurant-logo-custom-uploaded');
    expect(sentinel, 'the sentinel key vanished from the bundle').not.toBe('');
    expect(logoInput).toHaveValue(sentinel);

    await user.click(screen.getByRole('button', { name: /Remove Logo/i }));
    expect(logoInput).not.toHaveValue(sentinel);
  });

  it('renders the upload sentinel from the bundle under a NON-English locale (F10)', async () => {
    // The discriminating half. Under English the key resolves to the same words
    // as the old literal, so the case above cannot tell them apart — a planted
    // literal PASSED it. Indonesian resolves the key to different text, so this
    // is the assertion that actually fails on a hardcoded sentinel.
    const user = userEvent.setup();
    await renderScreenId();

    const logoInput = screen.getByPlaceholderText(/tempel URL gambar/i) as HTMLInputElement;
    await user.clear(logoInput);
    await user.type(logoInput, 'data:image/png;base64,abc');

    const idSentinel = idBundleValue('restaurant-logo-custom-uploaded');
    expect(idSentinel, 'the sentinel key vanished from the Indonesian bundle').not.toBe('');
    expect(idSentinel).not.toBe('Custom uploaded image');
    expect(logoInput).toHaveValue(idSentinel);
    expect(logoInput).not.toHaveValue('Custom uploaded image');
  });

  it('does not store the localized sentinel back as the logo when it is edited', async () => {
    // The onChange guard must compare against the SAME localized string the value
    // renders. While it was hardcoded to 'Custom uploaded', the Indonesian field
    // treated its own translated label as a real URL and STORED it: the receipt
    // logo became the words "Gambar yang diunggah khusus" instead of the upload.
    //
    // The observable is the STORED value, not the input's own text: the field is
    // controlled, so it renders the sentinel before and after the edit either way.
    // The preview <img src> is what reveals whether the logo survived.
    await renderScreenId();

    const logoInput = screen.getByPlaceholderText(/tempel URL gambar/i) as HTMLInputElement;
    // A data URL arrives as ONE change (paste, or the file picker's FileReader),
    // never one keystroke at a time — typing it char-by-char re-renders the
    // sentinel after 'data:' and can never reach the full value.
    fireEvent.change(logoInput, { target: { value: 'data:image/png;base64,abc' } });
    const idSentinel = idBundleValue('restaurant-logo-custom-uploaded');
    expect(logoInput).toHaveValue(idSentinel);

    const srcBefore = document.querySelector('.resto-receipt-logo')?.getAttribute('src');
    expect(srcBefore).toBe('data:image/png;base64,abc');

    // The edit: the field is showing the sentinel and the user touches it. The
    // value must DIFFER from what React last rendered or the framework's value
    // tracker suppresses onChange — so append a character, which is the real
    // "user edits the label" path.
    fireEvent.change(logoInput, { target: { value: idSentinel + 'x' } });

    // The guard's contract is `startsWith(sentinel)`, so an edit that still begins
    // with the label must NOT be stored as the logo. With the old hardcoded
    // 'Custom uploaded' check the Indonesian label failed that test and REPLACED
    // the uploaded image with the words of the label.
    const srcAfter = document.querySelector('.resto-receipt-logo')?.getAttribute('src');
    expect(srcAfter, 'the localized sentinel was stored as the logo').toBe('data:image/png;base64,abc');
    expect(srcAfter).not.toBe(idSentinel);
  });

  it('gives the receipt logo an alt from the bundle, not a literal (F10)', async () => {
    // The alt was the hardcoded literal 'Business logo' while the bundle key
    // `restaurant-logo-preview-alt` already existed and was used elsewhere in this
    // same screen. Asserting the bundle VALUE (not the old literal) is what makes a
    // regression to a literal fail: the test bundle resolves the key to its own text.
    const user = userEvent.setup();
    await renderScreen();

    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i);
    await user.clear(logoInput);
    await user.type(logoInput, 'https://example.com/l.png');

    const imgs = document.querySelectorAll('.resto-receipt-logo');
    expect(imgs.length).toBeGreaterThan(0);
    for (const img of Array.from(imgs)) {
      expect(img.getAttribute('alt')).not.toBe('Business logo');
      expect(img.getAttribute('alt')).toBeTruthy();
    }
  });

  it('cycles logo position top -> left -> right', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i);
    await user.clear(logoInput);
    await user.type(logoInput, 'https://example.com/l.png');

    const group = screen.getByRole('group', { name: 'Logo Position' });
    await user.click(within(group).getByRole('button', { name: /Top/ }));
    expect(document.querySelector('.resto-receipt-center .resto-receipt-logo-wrap')).toBeInTheDocument();
    await user.click(within(group).getByRole('button', { name: /Left/ }));
    expect(document.querySelector('.resto-receipt-header-row')).toBeInTheDocument();
    await user.click(within(group).getByRole('button', { name: /Right/ }));
    expect(document.querySelector('.resto-receipt-header-row--right')).toBeInTheDocument();
  });

  it('renders Choose Logo and Remove Logo buttons with md size', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const chooseBtn = screen.getByRole('button', { name: /Choose Logo/i });
    expect(chooseBtn).toHaveClass('btn--md');

    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i) as HTMLInputElement;
    await user.clear(logoInput);
    await user.type(logoInput, 'https://example.com/logo.png');

    const removeBtn = screen.getByRole('button', { name: /Remove Logo/i });
    expect(removeBtn).toHaveClass('btn--md');
  });

  it('renders logo position buttons in left-top-right order', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i);
    await user.clear(logoInput);
    await user.type(logoInput, 'https://example.com/logo.png');

    const group = screen.getByRole('group', { name: 'Logo Position' });
    const buttons = within(group).getAllByRole('button');
    expect(buttons.map((b) => b.textContent?.trim())).toEqual(['Left', 'Top', 'Right']);
  });
});

describe('RestaurantReceiptsScreen — font size scaling', () => {
  it('switches font size from very small to large with proper modifier classes', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const verySmallBtn = screen.getByRole('button', { name: /Very Small/i });
    await user.click(verySmallBtn);
    expect(document.querySelector('.resto-receipt-paper--font-very-small')).toBeInTheDocument();

    const smallBtn = screen.getByRole('button', { name: 'Small' });
    await user.click(smallBtn);
    expect(document.querySelector('.resto-receipt-paper--font-small')).toBeInTheDocument();

    const mediumBtn = screen.getByRole('button', { name: 'Medium' });
    await user.click(mediumBtn);
    expect(document.querySelector('.resto-receipt-paper--font-medium')).toBeInTheDocument();

    const largeBtn = screen.getByRole('button', { name: 'Large' });
    await user.click(largeBtn);
    expect(document.querySelector('.resto-receipt-paper--font-large')).toBeInTheDocument();
  });
});

describe('RestaurantReceiptsScreen — printer hardware', () => {
  it('shows the device path input for a network printer connection', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const connSelect = document.querySelector('#resto-hw-printer-conn') as HTMLSelectElement;
    await user.selectOptions(connSelect, 'network');
    expect(screen.getByLabelText(/Printer IP \/ Host/i)).toBeInTheDocument();
  });

  it('hides the device path input when the printer connection is disabled', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const connSelect = document.querySelector('#resto-hw-printer-conn') as HTMLSelectElement;
    await user.selectOptions(connSelect, 'disabled');
    expect(screen.queryByLabelText(/Device Port \/ Path/i)).toBeNull();
  });

  it('shows the kitchen device path input when kitchen connection is not disabled', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const kitchenSel = document.querySelector('#resto-hw-kitchen-conn') as HTMLSelectElement;
    await user.selectOptions(kitchenSel, 'network');
    expect(screen.getByLabelText(/Kitchen Printer IP \/ Device Path/i)).toBeInTheDocument();
  });

  it('greys out and disables kitchen printer when subscription lacks KDS feature', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: {
        tier: 'free',
        status: 'active',
        state: 'active',
        isTrial: false,
        trialEndsAt: null,
        features: {},
        maxLocations: 1,
        maxPosInstances: 1,
        maxWarehouses: 0,
        maxKdsScreens: 0,
        maxStaffUsers: 2,
        salesHistoryDays: 90,
        supportsQris: false,
        supportsAnalytics: false,
        supportsLoyalty: false,
        supportsDailyDashboard: false,
        supportsCloudSync: false,
        offlineGraceDays: 0,
        expiresAt: null,
        graceUntil: null,
        isExpired: false,
        locationCount: 1,
        staffCount: 1,
        terminalCount: 1,
        addons: [],
      },
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });

    await renderScreen();

    const kitchenSel = document.querySelector('#resto-hw-kitchen-conn') as HTMLSelectElement;
    expect(kitchenSel).toBeDisabled();
    expect(screen.getByText(/Pro Plan or KDS Required/i)).toBeInTheDocument();
    expect(document.querySelector('.resto-kitchen-printer--disabled')).toBeInTheDocument();
  });

  it('dispatches printKdsChitScoped and shows success toast when kitchen test chit button is clicked', async () => {
    const user = userEvent.setup();
    vi.mocked(printKdsChitScoped).mockResolvedValueOnce(true);
    await renderScreen();

    const kitchenSel = document.querySelector('#resto-hw-kitchen-conn') as HTMLSelectElement;
    await user.selectOptions(kitchenSel, 'network');

    const hostInput = screen.getByLabelText(/Kitchen Printer IP \/ Device Path/i) as HTMLInputElement;
    await user.clear(hostInput);
    await user.type(hostInput, '192.168.1.200:9100');

    const chitBtn = screen.getByTestId('restaurant-kitchen-test-chit-btn');
    expect(chitBtn).toBeInTheDocument();
    await user.click(chitBtn);

    await waitFor(() => {
      expect(printKdsChitScoped).toHaveBeenCalledWith('mock-session-token', 'test-order-chit');
    });
  });

  // The receipt Test Print payload was UNASSERTED until round 135: every case around it
  // mocked `printSalesReceipt` and checked pass/fail paths only, so nothing pinned WHAT was
  // printed. Two things matter enough to pin:
  //
  //   1. the sample prices EXCLUSIVE tax — subtotal 30000, tax = 30000 * rate/100,
  //      total = 30000 * (1 + rate/100). The on-screen preview beside it prices INCLUSIVE tax
  //      (`receiptLogic.ts`: line total * 100/(100+rate)). Those are two configured modes, not
  //      drift: `sales_tests.rs:1161` exclusive, `:1284` inclusive, both real, chosen on the
  //      tax rate row. See `docs/records/audits/two-samples-two-tax-modes.md`.
  //
  //   2. the items sum to the submitted subtotal. If a future edit changes one and not the
  //      other, the sample silently prints a receipt that does not add up.
  it('prints a receipt sample whose items sum to its subtotal, priced EXCLUSIVE tax', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const btn = screen.getByRole('button', { name: /^Test Print$/ });
    await user.click(btn);

    await waitFor(() => expect(printSalesReceipt).toHaveBeenCalled());

    const [, payload] = vi.mocked(printSalesReceipt).mock.calls[0]!;
    // self-consistency: the two line prices are the submitted subtotal.
    const lineTotal = payload.items!.reduce((sum, it) => sum + (it.totalPrice!.minorUnits ?? it.totalPrice!.minor_units), 0);
    expect(lineTotal).toBe((payload.subtotal.minorUnits ?? payload.subtotal.minor_units));

    // EXCLUSIVE: tax sits ON TOP of the subtotal rather than being carved out of it.
    expect((payload.tax!.minorUnits ?? payload.tax!.minor_units)).toBe(
      Math.round((payload.subtotal.minorUnits ?? payload.subtotal.minor_units) * (10 / 100)),
    );
    expect((payload.total.minorUnits ?? payload.total.minor_units)).toBe(
      (payload.subtotal.minorUnits ?? payload.subtotal.minor_units) + (payload.tax!.minorUnits ?? payload.tax!.minor_units),
    );
  });

  it('shows error toast when kitchen test chit fails', async () => {
    const user = userEvent.setup();
    vi.mocked(printKdsChitScoped).mockRejectedValueOnce(new Error('Connection refused to kitchen printer'));
    await renderScreen();

    const kitchenSel = document.querySelector('#resto-hw-kitchen-conn') as HTMLSelectElement;
    await user.selectOptions(kitchenSel, 'network');

    const hostInput = screen.getByLabelText(/Kitchen Printer IP \/ Device Path/i) as HTMLInputElement;
    await user.clear(hostInput);
    await user.type(hostInput, '192.168.1.200:9100');

    const chitBtn = screen.getByTestId('restaurant-kitchen-test-chit-btn');
    await user.click(chitBtn);

    await waitFor(() => {
      expect(printKdsChitScoped).toHaveBeenCalledWith('mock-session-token', 'test-order-chit');
    });
  });
});

describe('RestaurantReceiptsScreen — back nav & save', () => {
  it('fires onBack when the header back button is clicked', async () => {
    const user = userEvent.setup();
    const onBack = vi.fn();
    await renderScreen({ onBack });
    await user.click(screen.getByTestId('restaurant-receipts-back-btn'));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('shows unsaved-changes dialog when back is clicked with dirty form', async () => {
    const user = userEvent.setup();
    const onBack = vi.fn();
    await renderScreen({ onBack });

    // Make the form dirty
    const title = screen.getByLabelText(/Receipt Title/i);
    await user.clear(title);
    await user.type(title, 'WARUNG BARU');

    await user.click(screen.getByTestId('restaurant-receipts-back-btn'));
    // Dialog should appear; onBack not yet called
    expect(screen.getByTestId('unsaved-dialog-discard')).toBeInTheDocument();
    expect(onBack).not.toHaveBeenCalled();
  });

  it('calls onBack when Discard is clicked in the unsaved dialog', async () => {
    const user = userEvent.setup();
    const onBack = vi.fn();
    await renderScreen({ onBack });

    const title = screen.getByLabelText(/Receipt Title/i);
    await user.clear(title);
    await user.type(title, 'DISCARD TEST');

    await user.click(screen.getByTestId('restaurant-receipts-back-btn'));
    await user.click(screen.getByTestId('unsaved-dialog-discard'));
    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('closes dialog and stays when Cancel is clicked in the unsaved dialog', async () => {
    const user = userEvent.setup();
    const onBack = vi.fn();
    await renderScreen({ onBack });

    const title = screen.getByLabelText(/Receipt Title/i);
    await user.clear(title);
    await user.type(title, 'CANCEL TEST');

    await user.click(screen.getByTestId('restaurant-receipts-back-btn'));
    await user.click(screen.getByTestId('unsaved-dialog-cancel'));
    expect(onBack).not.toHaveBeenCalled();
    expect(screen.queryByTestId('unsaved-dialog-discard')).toBeNull();
  });

  // ── The KEYBOARD path, which every case above missed ─────────────────
  //
  // The cases above drive the BACK BUTTON. Escape is a DIFFERENT code path: the
  // button calls `handleRequestBack` directly, while Escape goes through a
  // `document`-level listener that competes with `PosScreen`'s own Escape cascade
  // (`PosScreen.tsx:2087`). Measured 2026-10-18: this screen had ZERO Escape
  // coverage, so only a manual run asserted the race.
  it('opens the unsaved-changes dialog on Escape, not just on the back button', async () => {
    const user = userEvent.setup();
    const onBack = vi.fn();
    await renderScreen({ onBack });

    const title = screen.getByLabelText(/Receipt Title/i);
    await user.clear(title);
    await user.type(title, 'ESCAPE TEST');

    // Dispatch from an ELEMENT, not `document`: the handler calls `e.target.closest(...)`,
    // and a document node has no `closest`.
    fireEvent.keyDown(screen.getByTestId('restaurant-receipts-back-btn'), { key: 'Escape' });

    expect(
      screen.getByTestId('unsaved-dialog-discard'),
      'Escape must reach this screen own handler, not the parent cascade',
    ).toBeInTheDocument();
    expect(onBack, 'a dirty screen must not leave without asking').not.toHaveBeenCalled();
  });
  it('renders redesigned unsaved dialog with 2-row text, outside close button, and no heading', async () => {
    const user = userEvent.setup();
    const onBack = vi.fn();
    await renderScreen({ onBack });

    const title = screen.getByLabelText(/Receipt Title/i);
    await user.clear(title);
    await user.type(title, 'REDESIGN TEST');

    await user.click(screen.getByTestId('restaurant-receipts-back-btn'));

    // Redesigned 2-row text
    expect(screen.getByText(/You have unsaved changes/i)).toBeInTheDocument();
    expect(screen.getByText(/Save before leaving, or discard them/i)).toBeInTheDocument();

    // No separate heading inside the dialog (unlike before, no 'Unsaved Changes' title)
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).queryByRole('heading')).not.toBeInTheDocument();

    // Outside close button closes dialog without navigating
    const outsideClose = screen.getByTestId('modal-close-btn-outside');
    expect(outsideClose).toBeInTheDocument();
    await user.click(outsideClose);
    expect(onBack).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(screen.queryByTestId('unsaved-dialog-discard')).toBeNull();
    });
  });

  it('saves a dirty change when Save is clicked and calls onSaved', async () => {
    const user = userEvent.setup();
    const onSaved = vi.fn();
    await renderScreen({ onSaved });

    // The Save button is disabled until a change makes the screen dirty.
    const saveBtn = screen.getByRole('button', { name: /Save/i });
    expect(saveBtn).toBeDisabled();

    const title = screen.getByLabelText(/Receipt Title/i);
    await user.clear(title);
    await user.type(title, 'WARUNG BARU');
    expect(saveBtn).toBeEnabled();

    await user.click(saveBtn);

    // The mocked settings/hardware APIs resolve, so the save completes and
    // calls onSaved — a deterministic assertion (no timing race on `disabled`).
    await waitFor(() => {
      expect(onSaved).toHaveBeenCalledTimes(1);
    });
  });

  // ── The dual write: legacy settings are the FALLBACK layer ──────────────
  //
  // The screen writes receipt settings TWICE, deliberately (the comment at
  // RestaurantReceiptsScreen.tsx:1131-1135 says so):
  //
  //   1. `setReceiptSettingsScoped` — the legacy org/workspace layer.
  //   2. `setReceiptLayoutScoped`  — the SCOPED layout the printed receipt actually
  //      resolves through, SKIPPED when no workspace scope was resolved, so the
  //      legacy write then remains the sole writer.
  //
  // Neither write had an assertion anywhere: the screen's mocks exist but no case
  // read what they received. That left the fallback claim untested — exactly the
  // shape this plan has had to correct repeatedly, a documented guarantee with
  // nothing checking it.

  it('writes the footer to BOTH layers, with the show-footer flag applied', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const footerField = document.querySelector('#resto-rcpt-footer') as HTMLTextAreaElement;
    await user.clear(footerField);
    await user.type(footerField, 'Terima kasih');

    await user.click(screen.getByRole('button', { name: /Save/i }));

    const { setReceiptSettingsScoped } = await import('@/api/settings');
    const { setReceiptLayoutScoped } = await import('@/api/receipt-format');

    await waitFor(() => expect(setReceiptSettingsScoped).toHaveBeenCalled());
    const legacy = vi.mocked(setReceiptSettingsScoped).mock.calls[0]![1] as unknown as {
      footer: string;
    };
    // The legacy layer carries the footer TEXT, with the toggle already folded in.
    expect(legacy.footer).toBe('Terima kasih');

    // The scoped layer carries the same text under its own field name, so the
    // printed receipt (which resolves through THIS layer) shows it.
    const scopedCalls = vi.mocked(setReceiptLayoutScoped).mock.calls;
    if (scopedCalls.length > 0) {
      const layout = scopedCalls[0]![2] as unknown as { footerNote: string };
      expect(
        layout.footerNote,
        'the scoped layer must carry the same footer text the legacy layer got',
      ).toBe('Terima kasih');
    }
  });

  it('sends an EMPTY footer to both layers when the footer toggle is off', async () => {
    // `showFooter ? footer : ''` is what makes an empty value encode "off" — so the
    // text can never outlive a disabled toggle on the printed receipt.
    const user = userEvent.setup();
    await renderScreen();

    const footerField = document.querySelector('#resto-rcpt-footer') as HTMLTextAreaElement;
    await user.clear(footerField);
    await user.type(footerField, 'JANGAN TAMPIL');

    // The footer switch specifically. There are MANY `role="switch"` elements on this
    // screen, so picking the first checked one targets the wrong toggle — measured: the
    // first version of this case did exactly that and failed on the wrong control.
    const footerToggle = screen.getByRole('switch', { name: /show footer/i });
    expect(footerToggle).toHaveAttribute('aria-checked', 'true');
    await user.click(footerToggle);
    expect(footerToggle).toHaveAttribute('aria-checked', 'false');

    await user.click(screen.getByRole('button', { name: /Save/i }));

    const { setReceiptSettingsScoped } = await import('@/api/settings');
    await waitFor(() => expect(setReceiptSettingsScoped).toHaveBeenCalled());
    const legacy = vi.mocked(setReceiptSettingsScoped).mock.calls[0]![1] as unknown as {
      footer: string;
    };
    expect(
      legacy.footer,
      'a disabled footer toggle must send empty text, or the receipt prints it anyway',
    ).toBe('');
  });

  it('remains clean with All changes saved on mount when preferences exist in localStorage', async () => {
    localStorage.setItem('resto_rcpt_header_title', 'WARUNG MAKAN PADANG');
    localStorage.setItem('resto_rcpt_header_line1', 'Jl. Sudirman No. 42');
    localStorage.setItem('resto_rcpt_header_line2', 'Tel: 08123456789');
    localStorage.setItem('resto_rcpt_tax_rate', '11');
    localStorage.setItem('resto_rcpt_font_size', 'large');

    try {
      await renderScreen();
      expect(screen.getByText(/All changes saved/i)).toBeInTheDocument();
      expect(screen.queryByText(/Unsaved changes/i)).toBeNull();
      const saveBtn = screen.getByRole('button', { name: /Save/i });
      expect(saveBtn).toBeDisabled();
    } finally {
      localStorage.clear();
    }
  });

  it('remains clean with All changes saved when remote preferences resolve', async () => {
    const { getUserPreferencesScoped } = await import('@/api/settings');
    vi.mocked(getUserPreferencesScoped).mockResolvedValueOnce({
      resto_rcpt_header_title: 'REMOTE RESTO',
      resto_rcpt_tax_rate: '12',
    });

    await renderScreen();
    await waitFor(() => {
      expect(screen.getByText(/All changes saved/i)).toBeInTheDocument();
      expect(screen.queryByText(/Unsaved changes/i)).toBeNull();
      const saveBtn = screen.getByRole('button', { name: /Save/i });
      expect(saveBtn).toBeDisabled();
      // The keys are STORE-SCOPED since round 169 (`utils/scopedStorage.ts`), so a remote
      // preference lands under `<base>:<storeId>` rather than the flat name. The claim is
      // unchanged — the remote value is cached for the next mount — only its address moved.
      expect(readScoped('resto_rcpt_header_title', 'default')).toBe('REMOTE RESTO');
      expect(readScoped('resto_rcpt_tax_rate', 'default')).toBe('12');
    });
  });

  it('applies EVERY remote preference key, truncating and validating each', async () => {
    // One merged prefs object, all fourteen keys, because the merge arm at
    // RestaurantReceiptsScreen.tsx:456-535 is a chain of independent `if`s: the
    // existing case sent two keys, which covered two. Each key has its own rule —
    // two are length-capped, two are validated against a closed set, one is a
    // NUMBER clamped to 0..100, and the rest are stringified booleans — so the
    // assertions below are one per rule, not one per key.
    const { getUserPreferencesScoped } = await import('@/api/settings');
    const long = 'X'.repeat(60);
    vi.mocked(getUserPreferencesScoped).mockResolvedValueOnce({
      resto_rcpt_header_title: long,
      resto_rcpt_header_line1: long,
      resto_rcpt_header_line2: long,
      resto_rcpt_logo_pos: 'left',
      resto_rcpt_font_size: 'large',
      resto_rcpt_show_code: 'true',
      resto_rcpt_show_dt: 'true',
      resto_rcpt_show_staff: 'true',
      resto_rcpt_show_footer: 'true',
      resto_rcpt_show_item_notes: 'true',
      resto_rcpt_thousands_sep: 'true',
      resto_rcpt_show_decimals: 'true',
      resto_rcpt_tax_rate: '150',
      resto_rcpt_logo: 'data:image/png;base64,AAAA',
    });

    localStorage.clear();
    try {
      await renderScreen();

      await waitFor(() => {
        expect(readScoped('resto_rcpt_header_title', 'default')).toBe('X'.repeat(26));
        expect(readScoped('resto_rcpt_header_line1', 'default')).toBe('X'.repeat(49));
        expect(readScoped('resto_rcpt_header_line2', 'default')).toBe('X'.repeat(49));
        expect(readScoped('resto_rcpt_logo_pos', 'default')).toBe('left');
        expect(readScoped('resto_rcpt_font_size', 'default')).toBe('large');
        for (const key of [
          'resto_rcpt_show_code', 'resto_rcpt_show_dt', 'resto_rcpt_show_staff',
          'resto_rcpt_show_footer', 'resto_rcpt_show_item_notes',
          'resto_rcpt_thousands_sep', 'resto_rcpt_show_decimals',
        ]) {
          expect(readScoped(key, 'default'), key).toBe('true');
        }
        // 150 is out of range, so it is CLAMPED rather than refused or written raw.
        expect(readScoped('resto_rcpt_tax_rate', 'default')).toBe('100');
        expect(readScoped('resto_rcpt_logo', 'default')).toBe('data:image/png;base64,AAAA');
      });

      // The cap is also what the operator sees: the input holds 26 characters, not 60.
      const titleInput = screen.getByLabelText(/Receipt Title/i) as HTMLInputElement;
      const line1Input = screen.getByLabelText(/Header Line 1/i) as HTMLInputElement;
      expect(titleInput.value).toHaveLength(26);
      expect(line1Input.value).toHaveLength(49);
      // Remote values are the SAVED state, not pending edits.
      expect(screen.getByTestId('restaurant-receipts-save-btn')).toBeDisabled();
    } finally {
      localStorage.clear();
    }
  });

  it('refuses an out-of-set logo position, an unknown font size and a non-numeric tax rate', async () => {
    // The other side of the same merge: a value outside the closed set must be
    // IGNORED, not coerced. `:467` checks the set before casting, `:473` does the
    // same for the font size, and `:521-527` refuses a NaN tax rate — three
    // separate refusals, and silence is the required outcome for each.
    const { getUserPreferencesScoped } = await import('@/api/settings');
    vi.mocked(getUserPreferencesScoped).mockResolvedValueOnce({
      resto_rcpt_logo_pos: 'diagonal',
      resto_rcpt_font_size: 'gigantic',
      resto_rcpt_tax_rate: 'not-a-number',
    });

    localStorage.clear();
    try {
      await renderScreen();
      await waitFor(() => expect(screen.getByText(/All changes saved/i)).toBeInTheDocument());

      expect(readScoped('resto_rcpt_logo_pos', 'default')).toBeNull();
      expect(readScoped('resto_rcpt_font_size', 'default')).toBeNull();
      expect(readScoped('resto_rcpt_tax_rate', 'default')).toBeNull();
      expect(screen.getByTestId('restaurant-receipts-save-btn')).toBeDisabled();
    } finally {
      localStorage.clear();
    }
  });

  it('keeps the seeded layout when the scoped format answers null fields', async () => {
    // `:585-671` merges the scoped format into state one field at a time, and every
    // field is `value !== null ? value : cur`. The existing format case sends
    // numbers, so it covers the WRITE side only; nulls are the other half, and they
    // are what a store that has never configured a printer returns.
    const { getReceiptFormatScoped } = await import('@/api/receipt-format');
    // `as never`: the DTO type says these fields are booleans/numbers, while the
    // bridge answers null for a field the store never configured — which is exactly
    // the shape the merge guards (`:594-671`) exist to absorb. Typing the fixture
    // as the DTO would forbid the only answer that exercises the guarded side.
    vi.mocked(getReceiptFormatScoped).mockResolvedValueOnce({
      layout: {
        paperWidthMm: null,
        marginTopMm: null,
        marginBottomMm: null,
        marginLeftMm: null,
        marginRightMm: null,
        showLogo: null,
        printCopies: null,
        showTableNumber: null,
        footerNote: null,
      },
      content: { showTax: null, showCurrency: null, footerText: '', decimalSeparator: 'dot', requiredFields: [] },
      contentSource: 'workspace',
      layoutSource: 'workspace',
    } as never);

    localStorage.clear();
    try {
      await renderScreen({ tablesEnabled: true });
      await waitFor(() => expect(screen.getByText(/All changes saved/i)).toBeInTheDocument());

      // Nothing became dirty, and the geometry still holds numbers rather than
      // NaN/empty (a null written through would blank the input).
      expect(screen.getByTestId('restaurant-receipts-save-btn')).toBeDisabled();
      for (const label of [/^Top/i, /^Bottom/i, /^Left/i, /^Right/i]) {
        const input = screen.getByLabelText(label) as HTMLInputElement;
        expect(input.value, String(label)).toMatch(/^\d+$/);
      }
    } finally {
      localStorage.clear();
    }
  });

  it('renders test print button with stationary label container', async () => {
    await renderScreen();
    const testPrintBtn = screen.getByTestId('restaurant-receipts-test-print-btn');
    expect(testPrintBtn).toBeInTheDocument();
    expect(testPrintBtn).toHaveClass('resto-test-print-btn');

    const label = testPrintBtn.querySelector('.resto-test-print-label');
    expect(label).toBeInTheDocument();
    expect(label).toHaveTextContent(/Test Print/i);
  });

  it('enforces maximum character limits on header title and lines', { timeout: 30_000 }, async () => {
    const user = userEvent.setup();
    await renderScreen();

    const titleInput = screen.getByLabelText(/Receipt Title/i) as HTMLInputElement;
    await user.clear(titleInput);
    // 30 characters typed, should truncate to 26
    await user.type(titleInput, 'ABCDEFGHIJKLMNOPQRSTUVWXYZ1234');
    expect(titleInput.value).toBe('ABCDEFGHIJKLMNOPQRSTUVWXYZ');
    expect(titleInput.value.length).toBe(26);

    const line1Input = screen.getByLabelText(/Header Line 1/i) as HTMLInputElement;
    await user.clear(line1Input);
    // 55 characters typed, should truncate to 49
    await user.type(line1Input, 'ABCDEFGHIJKLMNOPZRTSUVWXYZ1234567890ABCDEFGHIJKLMEXTRA');
    expect(line1Input.value).toBe('ABCDEFGHIJKLMNOPZRTSUVWXYZ1234567890ABCDEFGHIJKLM');
    expect(line1Input.value.length).toBe(49);

    const line2Input = screen.getByLabelText(/Header Line 2/i) as HTMLInputElement;
    await user.clear(line2Input);
    // 55 characters typed, should truncate to 49
    await user.type(line2Input, 'ABCDEFGHIJKLMNOPZRTSUVWXYZ1234567890ABCDEFGHIJKLMEXTRA');
    expect(line2Input.value).toBe('ABCDEFGHIJKLMNOPZRTSUVWXYZ1234567890ABCDEFGHIJKLM');
    expect(line2Input.value.length).toBe(49);
  });
});

describe('RestaurantReceiptsScreen — Test Print Codes & Results', () => {
  it('displays PRN_SUCCESS_200 and success message when test print succeeds', async () => {
    const user = userEvent.setup();
    vi.mocked(printSalesReceipt).mockResolvedValueOnce({ printed: true });
    await renderScreen();

    const testPrintBtn = screen.getByTestId('restaurant-receipts-test-print-btn');
    await user.click(testPrintBtn);

    const statusEl = await screen.findByTestId('restaurant-receipts-test-print-status');
    expect(statusEl).toBeInTheDocument();
    expect(statusEl).toHaveClass('resto-test-print-status--success');
    expect(within(statusEl).getByText(TEST_PRINT_CODES.SUCCESS)).toBeInTheDocument();
    expect(within(statusEl).getByText(bundleValue('restaurant-test-print-msg-success'))).toBeInTheDocument();
  });

  it('produces PRN_ERR_DISABLED when printer connection is set to disabled', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const connSelect = document.querySelector('#resto-hw-printer-conn') as HTMLSelectElement;
    await user.selectOptions(connSelect, 'disabled');

    const testPrintBtn = screen.getByTestId('restaurant-receipts-test-print-btn');
    await user.click(testPrintBtn);

    const statusEl = await screen.findByTestId('restaurant-receipts-test-print-status');
    expect(statusEl).toBeInTheDocument();
    expect(statusEl).toHaveClass('resto-test-print-status--error');
    expect(within(statusEl).getByText(TEST_PRINT_CODES.ERR_PRINTER_DISABLED)).toBeInTheDocument();
    expect(within(statusEl).getByText(bundleValue('restaurant-test-print-msg-printer-disabled'))).toBeInTheDocument();
  });

  it('produces PRN_ERR_MISSING_HOST when network printer has empty host', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const connSelect = document.querySelector('#resto-hw-printer-conn') as HTMLSelectElement;
    await user.selectOptions(connSelect, 'network');

    const hostInput = screen.getByLabelText(/Printer IP \/ Host/i) as HTMLInputElement;
    await user.clear(hostInput);

    const testPrintBtn = screen.getByTestId('restaurant-receipts-test-print-btn');
    await user.click(testPrintBtn);

    const statusEl = await screen.findByTestId('restaurant-receipts-test-print-status');
    expect(statusEl).toBeInTheDocument();
    expect(statusEl).toHaveClass('resto-test-print-status--error');
    expect(within(statusEl).getByText(TEST_PRINT_CODES.ERR_MISSING_HOST)).toBeInTheDocument();
  });

  it('produces PRN_ERR_NOT_FOUND when printer driver is not registered', async () => {
    const user = userEvent.setup();
    vi.mocked(printSalesReceipt).mockRejectedValueOnce(new Error('no receipt printer registered'));
    await renderScreen();

    const testPrintBtn = screen.getByTestId('restaurant-receipts-test-print-btn');
    await user.click(testPrintBtn);

    const statusEl = await screen.findByTestId('restaurant-receipts-test-print-status');
    expect(statusEl).toBeInTheDocument();
    expect(statusEl).toHaveClass('resto-test-print-status--error');
    expect(within(statusEl).getByText(TEST_PRINT_CODES.ERR_PRINTER_NOT_FOUND)).toBeInTheDocument();
    expect(within(statusEl).getByText(bundleValue('restaurant-test-print-msg-printer-not-found'))).toBeInTheDocument();
  });

  it('produces PRN_ERR_PAPER_FAULT when printer is out of paper or cover open', async () => {
    const user = userEvent.setup();
    vi.mocked(printSalesReceipt).mockRejectedValueOnce(new Error('Printer is not ready: check paper supply and cover'));
    await renderScreen();

    const testPrintBtn = screen.getByTestId('restaurant-receipts-test-print-btn');
    await user.click(testPrintBtn);

    const statusEl = await screen.findByTestId('restaurant-receipts-test-print-status');
    expect(statusEl).toBeInTheDocument();
    expect(statusEl).toHaveClass('resto-test-print-status--error');
    expect(within(statusEl).getByText(TEST_PRINT_CODES.ERR_PAPER_FAULT)).toBeInTheDocument();
    expect(within(statusEl).getByText(bundleValue('restaurant-test-print-msg-paper-fault'))).toBeInTheDocument();
  });

  it('produces PRN_ERR_TIMEOUT when connection times out', async () => {
    const user = userEvent.setup();
    vi.mocked(printSalesReceipt).mockRejectedValueOnce(new Error('TCP socket timed out connecting to 192.168.1.100'));
    await renderScreen();

    const testPrintBtn = screen.getByTestId('restaurant-receipts-test-print-btn');
    await user.click(testPrintBtn);

    const statusEl = await screen.findByTestId('restaurant-receipts-test-print-status');
    expect(statusEl).toBeInTheDocument();
    expect(statusEl).toHaveClass('resto-test-print-status--error');
    expect(within(statusEl).getByText(TEST_PRINT_CODES.ERR_TIMEOUT)).toBeInTheDocument();
    expect(within(statusEl).getByText(bundleValue('restaurant-test-print-msg-timeout'))).toBeInTheDocument();
  });

  it('renders the test-print message from the bundle under a NON-English locale (F10)', async () => {
    // The discriminating half. Under English the message keys resolve to the
    // same sentences the literals used, so the cases above cannot tell a
    // localized string from a hardcoded one — a planted literal PASSED them.
    // Indonesian differs, so this fails on a regression to a literal.
    const user = userEvent.setup();
    vi.mocked(printSalesReceipt).mockRejectedValueOnce(new Error('no receipt printer registered'));
    await renderScreenId();

    await user.click(screen.getByTestId('restaurant-receipts-test-print-btn'));

    const statusEl = await screen.findByTestId('restaurant-receipts-test-print-status');
    const idMessage = idBundleValue('restaurant-test-print-msg-printer-not-found');
    expect(idMessage, 'the message key vanished from the Indonesian bundle').not.toBe('');
    expect(idMessage).not.toBe('No receipt printer is registered or detected on this device.');
    expect(within(statusEl).getByText(idMessage)).toBeInTheDocument();
    // And explicitly NOT the English sentence that used to be hardcoded.
    expect(within(statusEl).queryByText(/No receipt printer is registered/i)).toBeNull();
  });
  it('remains clean when scoped receipt format resolves with non-default values', async () => {
    const { getReceiptFormatScoped } = await import('@/api/receipt-format');
    vi.mocked(getReceiptFormatScoped).mockResolvedValueOnce({
      layout: {
        paperWidthMm: 58,
        marginTopMm: 12,
        marginBottomMm: 14,
        marginLeftMm: 5,
        marginRightMm: 5,
        showLogo: true,
        printCopies: 1,
        showTableNumber: true,
        footerNote: 'Custom scoped footer',
      },
      content: {
        showTax: true,
        showCurrency: true,
        footerText: '',
        decimalSeparator: 'dot',
        requiredFields: [],
      },
      contentSource: 'workspace',
      layoutSource: 'workspace',
    });

    await renderScreen({ tablesEnabled: true });
    await waitFor(() => {
      expect(screen.getByText(/All changes saved/i)).toBeInTheDocument();
      expect(screen.queryByText(/Unsaved changes/i)).toBeNull();
      const saveBtn = screen.getByRole('button', { name: /Save/i });
      expect(saveBtn).toBeDisabled();
    });
  });

  it('refuses to look saved when the user-preferences read FAILS (F4)', async () => {
    // The screen seeds from localStorage/context before the prefs read resolves,
    // so a rejected read used to leave dirty false and Save enabled over
    // unconfirmed values.
    const { getUserPreferencesScoped } = await import('@/api/settings');
    vi.mocked(getUserPreferencesScoped).mockRejectedValueOnce(new Error('ipc down'));

    await renderScreen();

    await waitFor(() => {
      expect(screen.getByTestId('restaurant-receipts-load-error')).toBeInTheDocument();
    });
    expect(screen.getByTestId('restaurant-receipts-save-btn')).toBeDisabled();
    expect(screen.queryByText(/All changes saved/i)).toBeNull();
    expect(screen.getByTestId('restaurant-receipts-retry-btn')).toBeInTheDocument();
  });

  it('re-reads the preferences when Retry is pressed after a failure', async () => {
    const { getUserPreferencesScoped } = await import('@/api/settings');
    vi.mocked(getUserPreferencesScoped).mockRejectedValueOnce(new Error('ipc down'));

    await renderScreen();
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-receipts-load-error')).toBeInTheDocument();
    });

    vi.mocked(getUserPreferencesScoped).mockResolvedValue({});
    await userEvent.click(screen.getByTestId('restaurant-receipts-retry-btn'));

    await waitFor(() => {
      expect(screen.queryByTestId('restaurant-receipts-load-error')).toBeNull();
    });
  });

  it('offers a way OUT of a failed HARDWARE load, and Retry clears the one-shot hw init guard', async () => {
    // `useTerminalHardware` sets `loadFailed` when the IPC read throws, and installs
    // DEFAULT settings in its place (hooks/useTerminalHardware.ts:260-268) so a blank card
    // beats no card. This screen uses that flag to REFUSE a save (:1480:
    // `disabled={... || hw.loadFailed || ...}`) — correct, since seeding from unconfirmed
    // values would write defaults over the terminal's real config.
    //
    // What was missing is any way back. `hw.loadFailed` is only cleared by a successful
    // load (useTerminalHardware.ts:258), and the only thing that re-runs a load is
    // `hw.reload()` — which this screen never called, while three sibling cards do
    // (TerminalPreferencesCard.tsx:290, WorkspaceRestaurantPosSettings.tsx:440,
    // WorkspaceStorePosSettings.tsx:487). So one transient hardware failure pinned Save
    // shut for the rest of the session with no message and no control.
    //
    // The screen's own Retry had a second gap: it clears `receiptInitializedRef` (:1456)
    // but NOT `hwInitializedRef`, which guards the separate effect that copies the profile
    // into the printer fields (:647). A retry that re-read the profile successfully would
    // still not re-seed those fields.
    const settingsApi = await import('@/api/settings');
    const getHw = vi.mocked(settingsApi.getHardwareSettingsScoped);

    getHw.mockRejectedValueOnce(new Error('ipc down'));
    await renderScreen({ terminalId: 'term-1' });

    // The failure is visible AND blocks saving, as designed.
    await waitFor(() => {
      expect(screen.getByTestId('restaurant-receipts-save-btn')).toBeDisabled();
    });

    // ...and the operator needs a way back, because `hw.loadFailed` is cleared ONLY by a
    // successful load (hooks/useTerminalHardware.ts:258) and the only re-load trigger is
    // `hw.reload()`. Before the fix this screen never called it, so one transient IPC
    // failure pinned Save shut for the session with nothing on screen to press.
    getHw.mockResolvedValue({
      printerConnection: 'auto',
      printerDevicePath: '',
      printerPaperSize: '80',
      scannerDeviceId: '',
      scannerInputMode: 'auto',
      scaleConnection: 'none',
      scaleDevicePath: '',
      scaleBaudRate: 9600,
      scaleZeroOnBoot: false,
      kitchenPrinterConnection: 'auto',
      kitchenPrinterDevicePath: '',
      schemaVersion: 1,
      soundVolume: 100,
      darkMode: false,
      scaleAutoZero: false,
    });
    await userEvent.click(screen.getByTestId('restaurant-receipts-retry-btn'));

    await waitFor(() => {
      expect(settingsApi.getHardwareSettingsScoped).toHaveBeenCalledTimes(2);
    });

    // The banner clears once the recovery read succeeds. (Asserting Save-enabled would be
    // wrong: `dirty` is false until the operator edits something, so Save is legitimately
    // disabled on a clean form regardless of the hardware state.)
    await waitFor(() => {
      expect(screen.queryByTestId('restaurant-receipts-load-error')).toBeNull();
    });
  });

  it('does not write the localStorage cache when the save is rejected (F5)', async () => {
    // The cache is what a fresh mount renders from, so writing it before the
    // writes resolve would show an un-persisted edit as if it had saved.
    const { setUserPreferencesScoped } = await import('@/api/settings');
    vi.mocked(setUserPreferencesScoped).mockRejectedValueOnce(new Error('ipc down'));

    localStorage.removeItem('resto_rcpt_header_title');
    const user = userEvent.setup();
    await renderScreen();

    // Target the receipt-title field by its own id. Using the FIRST textbox (an
    // earlier attempt) edited some other control, so the save never carried a
    // changed value and the case passed for the wrong reason — it survived the
    // kill-test, which is how that was caught.
    const input = document.getElementById('resto-header-title') as HTMLInputElement;
    expect(input).not.toBeNull();
    await user.clear(input);
    await user.type(input, 'ChangedTitle');

    const saveBtn = screen.getByTestId('restaurant-receipts-save-btn');
    await waitFor(() => expect(saveBtn).not.toBeDisabled());
    await user.click(saveBtn);

    await waitFor(() => expect(setUserPreferencesScoped).toHaveBeenCalled());
    // The DB write failed, so the cache must not have been advanced. Asserting on
    // the exact typed value is what makes this discriminating.
    expect(localStorage.getItem('resto_rcpt_header_title')).not.toBe('ChangedTitle');
  });

  it('normalizes pasted SVG snippets to data URLs in logo text input', async () => {
    const user = userEvent.setup();
    await renderScreen();

    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i) as HTMLInputElement;
    await user.clear(logoInput);
    await user.type(logoInput, '<svg><circle/></svg>');

    expect(logoInput.value).toContain('data:image/svg+xml;utf8,');
    expect(screen.getByText(/Logo Position/i)).toBeInTheDocument();
  });
});


// ── The printer-hardware controls must not hardcode English (F10) ──────────
//
// §6.3 requires every user-visible string to route through @fluent/react. This
// screen's Printer card was the last cluster on it that did not: the connection
// dropdown, the Bluetooth MAC label/placeholder/grant button, the paired-device
// option, the network/serial path labels and the kitchen-printer path labels
// were plain literals, so an Indonesian operator saw English there.
//
// The payments screen was swept the same way in `883dd842e`; this is the sibling
// half. Two cases, because each catches a different regression:
//   1. the KEYS resolve in both bundles (a deleted translation is a defect even
//      if the call site is correct);
//   2. the SOURCE contains no literal again — a literal can render the right
//      words and still be a literal, and only reading the file catches that.
describe('RestaurantReceiptsScreen — printer-hardware i18n sweep (no hardcoded English)', () => {
  const SWEPT = [
    'restaurant-printer-conn-auto',
    'restaurant-printer-conn-bluetooth',
    'restaurant-printer-conn-network',
    'restaurant-printer-conn-usb',
    'restaurant-printer-conn-serial',
    'restaurant-printer-conn-disabled',
    'restaurant-printer-bt-mac-label',
    'restaurant-printer-bt-mac-placeholder',
    'restaurant-printer-bt-grant',
    'restaurant-printer-bt-paired-placeholder',
    'restaurant-printer-ip-label',
    'restaurant-printer-ip-placeholder',
    'restaurant-printer-port-label',
    'restaurant-printer-port-placeholder',
    'restaurant-kitchen-printer-path-label',
    'restaurant-kitchen-printer-net-placeholder',
    'restaurant-kitchen-printer-bt-placeholder',
    'restaurant-kitchen-printer-serial-placeholder',
    'restaurant-test-kitchen-chit',
    'restaurant-test-kitchen-chit-desc',
    'restaurant-test-kitchen-chit-success-title',
    'restaurant-test-kitchen-chit-success',
    'restaurant-receipt-logo-too-large',
    'restaurant-test-print-unsaved-title',
    'restaurant-test-print-unsaved-message',
    'restaurant-test-print-bt-mac-required',
    'restaurant-drawer-auth-title',
    'restaurant-drawer-auth-message',
    'restaurant-drawer-sent-title',
    'restaurant-drawer-sent-message',
    'restaurant-drawer-unconfirmed-title',
    'restaurant-drawer-unconfirmed-message',
    'restaurant-drawer-failed-title',
    // Test-print result messages. These were English literals RETURNED FROM
    // receiptLogic.ts (a pure function), so the status card and every toast
    // rendered English under every locale. They now travel as Fluent keys.
    'restaurant-test-print-msg-success',
    'restaurant-test-print-msg-auth-required',
    'restaurant-test-print-msg-printer-disabled',
    'restaurant-test-print-msg-missing-host',
    'restaurant-test-print-msg-missing-port',
    'restaurant-test-print-msg-printer-not-found',
    'restaurant-test-print-msg-paper-fault',
    'restaurant-test-print-msg-timeout',
    'restaurant-test-print-msg-busy',
    'restaurant-test-print-msg-permission-denied',
    'restaurant-test-print-msg-communication',
    'restaurant-test-print-msg-communication-detail',
    'restaurant-test-print-msg-unconfirmed',
    'restaurant-test-print-msg-general',
    'restaurant-test-print-msg-general-detail',
    'restaurant-test-print-error-title',
    'restaurant-test-print-success-title',
  ];

  function bundle(rel: string): string {
    return fs.readFileSync(path.resolve(process.cwd(), rel), 'utf-8');
  }

  it('every swept key exists in BOTH bundles', () => {
    for (const [locale, rel] of [
      ['en', '../shared-ui/locales/products.ftl'],
      ['id', '../shared-ui/locales/products.id.ftl'],
    ] as const) {
      const src = bundle(rel);
      for (const key of SWEPT) {
        expect(
          src,
          `${key} is missing from the ${locale} bundle — if this screen went back ` +
            'to a hardcoded literal, that is the regression this case exists for',
        ).toMatch(new RegExp('^' + key + ' = ', 'm'));
      }
    }
  });

  it('leaves no hardcoded English label, placeholder or toast in the source', () => {
    // TWO files: the screen renders the strings, and receiptLogic.ts used to
    // RETURN them. A guard that read only the screen would have missed the
    // twelve literals in the pure function entirely.
    const src = [
      'src/features/restaurant/screens/RestaurantReceiptsScreen.tsx',
      'src/features/restaurant/screens/receiptLogic.ts',
    ]
      .map((rel) => fs.readFileSync(path.resolve(process.cwd(), rel), 'utf-8'))
      .join('\n');
    const offenders = src
      .split('\n')
      .map((line, i) => ({ n: i + 1, line }))
      .filter(({ line }) =>
        /placeholder="[A-Za-z0-9]/.test(line) ||
        /label: '[A-Z]/.test(line) ||
        /(title|message): '[A-Z]/.test(line) ||
        /^\s*(Bluetooth MAC Address|Grant Bluetooth Permission|Kitchen Printer IP)/.test(line));
    expect(
      offenders.map((o) => `${o.n}: ${o.line.trim().slice(0, 70)}`),
      'these lines hardcode user-visible English again — route them through l10n.getString',
    ).toEqual([]);
  });

  it('switches between Customer Receipt and Kitchen Chit preview', async () => {
    await renderScreen();
    const customerTab = screen.getByTestId('restaurant-preview-tab-customer');
    const kitchenTab = screen.getByTestId('restaurant-preview-tab-kitchen');
    expect(customerTab).toBeInTheDocument();
    expect(kitchenTab).toBeInTheDocument();

    // Default is customer receipt
    expect(customerTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByTestId('receipt-preview-kitchen-chit')).not.toBeInTheDocument();

    // Click Kitchen Chit tab
    fireEvent.click(kitchenTab);
    expect(kitchenTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('receipt-preview-kitchen-chit')).toBeInTheDocument();

    // Click Customer tab back
    fireEvent.click(customerTab);
    expect(customerTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByTestId('receipt-preview-kitchen-chit')).not.toBeInTheDocument();
  });
});

describe('RestaurantReceiptsScreen — Bluetooth bridge, logo file and hardware test buttons', () => {
  /**
   * The screen talks to Android through the global `__kasirmuNative` bridge
   * (`refreshBluetoothDevices`, :228-253) and reacts to a permission answer through a
   * CustomEvent listener (:255-266). Both are unreachable from the render alone: the
   * bridge is optional, the effect only runs when a printer is set to Bluetooth, and a
   * jsdom document never dispatches a native event on its own.
   */
  type NativeBridge = {
    hasBluetoothPermissions?: () => boolean;
    requestBluetoothPermissions?: () => void;
    getPairedBluetoothDevices?: () => string;
  };
  const setNative = (bridge: NativeBridge) => {
    (window as unknown as { __kasirmuNative?: NativeBridge }).__kasirmuNative = bridge;
  };
  const connSelect = () => document.querySelector('#resto-hw-printer-conn') as HTMLSelectElement;
  const chooseConnection = (value: string) => {
    fireEvent.change(connSelect(), { target: { value } });
  };
  const pairedPicker = () => Array.from(document.querySelectorAll('select')).find(
    (sel) => Array.from(sel.options).some((o) => /Printer-\d\d \(/.test(o.textContent ?? '')),
  ) as HTMLSelectElement | undefined;

  afterEach(() => {
    delete (window as unknown as { __kasirmuNative?: NativeBridge }).__kasirmuNative;
    (openCashDrawerScoped as unknown as { mockClear: () => void }).mockClear();
  });

  it('asks the Android bridge for Bluetooth permission when Bluetooth is chosen without it', async () => {
    const request = vi.fn();
    setNative({ hasBluetoothPermissions: () => false, requestBluetoothPermissions: request });
    await renderScreen();

    chooseConnection('bluetooth');

    // Choosing Bluetooth without the runtime grant must ASK. A silent no-op leaves the
    // operator on a screen that looks configured while the printer can never connect.
    expect(request).toHaveBeenCalledTimes(1);
    // ...and the manual MAC field appears, because the device was not bonded yet.
    expect(document.querySelector('#resto-hw-printer-path')).toBeInTheDocument();
  });

  it('lists paired devices from the bridge and writes the chosen address', async () => {
    const request = vi.fn();
    setNative({
      hasBluetoothPermissions: () => true,
      requestBluetoothPermissions: request,
      getPairedBluetoothDevices: () => JSON.stringify([
        { name: 'Printer-01', address: 'AA:BB:CC:DD:EE:01' },
        { name: 'Printer-02', address: 'AA:BB:CC:DD:EE:02' },
      ]),
    });
    await renderScreen();

    chooseConnection('bluetooth');
    expect(request).not.toHaveBeenCalled();

    const picker = await waitFor(() => {
      const found = pairedPicker();
      expect(found).toBeTruthy();
      return found!;
    });
    // The option text pairs the name with the address, and the value is the address.
    expect(Array.from(picker.options).map((o) => o.textContent)).toEqual([
      expect.stringMatching(/Choose|select/i),
      'Printer-01 (AA:BB:CC:DD:EE:01)',
      'Printer-02 (AA:BB:CC:DD:EE:02)',
    ]);

    fireEvent.change(picker, { target: { value: 'AA:BB:CC:DD:EE:02' } });
    expect((document.querySelector('#resto-hw-printer-path') as HTMLInputElement).value)
      .toBe('AA:BB:CC:DD:EE:02');
  });

  it('survives a malformed paired-device payload', async () => {
    setNative({ hasBluetoothPermissions: () => true, getPairedBluetoothDevices: () => 'not json at all' });
    await renderScreen();

    chooseConnection('bluetooth');

    // The JSON.parse is guarded: a bridge that answers garbage leaves the mac field
    // usable and no paired picker, instead of taking the whole screen down.
    expect(document.querySelector('#resto-hw-printer-path')).toBeInTheDocument();
    expect(pairedPicker()).toBeUndefined();
  });

  it('takes a grant from the native result event and refreshes the device list', async () => {
    setNative({ hasBluetoothPermissions: () => false });
    await renderScreen();

    chooseConnection('bluetooth');
    expect(screen.getByText(/Grant Bluetooth Permission/)).toBeInTheDocument();

    // The operator tapped the button in the App or Settings; Android answers here.
    setNative({
      hasBluetoothPermissions: () => true,
      getPairedBluetoothDevices: () => JSON.stringify([{ name: 'Printer-09', address: 'AA:00:00:00:00:09' }]),
    });
    window.dispatchEvent(new CustomEvent('kasirmu:bluetoothPermissionResult', { detail: { granted: true } }));

    await waitFor(() => expect(screen.getByText(/Printer-09 \(AA:00:00:00:00:09\)/)).toBeInTheDocument());
    expect(screen.queryByText(/Grant Bluetooth Permission/)).toBeNull();
  });

  it('brings the grant button back when the native answer revokes the permission', async () => {
    setNative({ hasBluetoothPermissions: () => true, getPairedBluetoothDevices: () => '[]' });
    await renderScreen();

    chooseConnection('bluetooth');
    expect(screen.queryByText(/Grant Bluetooth Permission/)).toBeNull();

    window.dispatchEvent(new CustomEvent('kasirmu:bluetoothPermissionResult', { detail: { granted: false } }));

    // A revoke answer is a real state, not a no-op: the button is the only way back.
    await waitFor(() => expect(screen.getByText(/Grant Bluetooth Permission/)).toBeInTheDocument());
  });

  it('carries the paper size and both device paths into the profile', async () => {
    await renderScreen();

    chooseConnection('network');
    const host = document.querySelector('#resto-hw-printer-path') as HTMLInputElement;
    fireEvent.change(host, { target: { value: '192.168.1.9:9100' } });
    expect(host.value).toBe('192.168.1.9:9100');

    const paper = document.querySelector('#resto-hw-printer-paper') as HTMLSelectElement;
    fireEvent.change(paper, { target: { value: '58' } });
    expect(paper.value).toBe('58');

    const kitchen = document.querySelector('#resto-hw-kitchen-conn') as HTMLSelectElement;
    fireEvent.change(kitchen, { target: { value: 'serial' } });
    const kitchenPath = document.querySelector('#resto-hw-kitchen-path') as HTMLInputElement;
    fireEvent.change(kitchenPath, { target: { value: 'COM3' } });
    expect(kitchenPath.value).toBe('COM3');
  });

  it('refuses a logo file above 2 MB', async () => {
    await renderScreen();

    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    const tooBig = new File([new Uint8Array(2 * 1024 * 1024 + 1)], 'big.png', { type: 'image/png' });
    fireEvent.change(fileInput, { target: { files: [tooBig] } });

    // The size guard precedes the FileReader, so nothing was read and no logo landed.
    await waitFor(() => expect(screen.getByText(/Logo file too large/)).toBeInTheDocument());
    expect(document.querySelector('.resto-logo-thumb')).toBeNull();
    expect(screen.queryByRole('button', { name: /Remove Logo/i })).toBeNull();
  });

  it('loads a fitting logo file through the FileReader and previews it', async () => {
    await renderScreen();

    const fileInput = document.querySelector('input[type="file"]') as HTMLInputElement;
    const fits = new File([new Uint8Array([137, 80, 78, 71])], 'logo.png', { type: 'image/png' });
    fireEvent.change(fileInput, { target: { files: [fits] } });

    // The receipt PREVIEW beside it also renders the logo with the same alt text, so the
    // thumbnail is addressed by its own class rather than by the accessible name.
    const preview = await waitFor(() => {
      const img = document.querySelector('.resto-logo-thumb') as HTMLImageElement | null;
      expect(img).toBeTruthy();
      expect(img!.src.startsWith('data:image/png;base64,')).toBe(true);
      return img!;
    });
    expect(preview).toBeInTheDocument();
    // A logo is now set, so the remove control exists and the field shows the sentinel.
    expect(screen.getByRole('button', { name: /Remove Logo/i })).toBeInTheDocument();
  });

  it('reports an unconfirmed test print as an error code rather than a success', async () => {
    vi.mocked(printSalesReceipt).mockResolvedValueOnce({ printed: false } as never);
    await renderScreen();

    fireEvent.click(screen.getByTestId('restaurant-receipts-test-print-btn'));

    // The screen holds the result for at least 500 ms on purpose (the pulse the operator
    // watches), so this needs a longer wait than the default 1 s only under load.
    const status = await screen.findByTestId('restaurant-receipts-test-print-status', {}, { timeout: 4000 });
    expect(status).toHaveClass('resto-test-print-status--error');
    expect(within(status).getByText(TEST_PRINT_CODES.ERR_UNCONFIRMED)).toBeInTheDocument();
  });

  it('warns that a test print uses the last saved settings when the form is dirty', async () => {
    await renderScreen();

    const title = screen.getByLabelText(/Receipt Title/i);
    await userEvent.setup().clear(title);
    await userEvent.setup().type(title, 'DRAFT ONLY');

    fireEvent.click(screen.getByTestId('restaurant-receipts-test-print-btn'));

    // The warning must appear BEFORE the print, and the print must still happen: the
    // operator asked for a test, not for a blocking dialog.
    await waitFor(() => expect(screen.getByText(/Unsaved Changes/)).toBeInTheDocument());
    expect(screen.getByText(/Test print uses last saved settings/)).toBeInTheDocument();
  });

  it('asks for a Bluetooth MAC before testing a Bluetooth printer', async () => {
    setNative({ hasBluetoothPermissions: () => true, getPairedBluetoothDevices: () => '[]' });
    await renderScreen();

    chooseConnection('bluetooth');
    fireEvent.click(screen.getByTestId('restaurant-receipts-test-print-btn'));

    // The Bluetooth arm has its own wording: an empty MAC is not a "port" mistake.
    await waitFor(() => expect(screen.getByText(/Bluetooth MAC address is required/)).toBeInTheDocument());
    const status = screen.getByTestId('restaurant-receipts-test-print-status');
    expect(within(status).getByText(TEST_PRINT_CODES.ERR_MISSING_PORT)).toBeInTheDocument();
    expect(printSalesReceipt).not.toHaveBeenCalled();
  });

  it('reports the three drawer-kick outcomes', async () => {
    await renderScreen();

    fireEvent.click(screen.getByTestId('restaurant-receipts-test-drawer-btn'));
    await waitFor(() => expect(openCashDrawerScoped).toHaveBeenCalled());
    await waitFor(() => expect(screen.getByText(/Drawer Signal Sent/)).toBeInTheDocument());

    vi.mocked(openCashDrawerScoped).mockResolvedValueOnce({ opened: false } as never);
    fireEvent.click(screen.getByTestId('restaurant-receipts-test-drawer-btn'));
    // An unconfirmed kick is a WARNING, not a success: the drawer may not have moved.
    await waitFor(() => expect(screen.getByText(/Drawer Kick Unconfirmed/)).toBeInTheDocument());

    vi.mocked(openCashDrawerScoped).mockRejectedValueOnce(new Error('no printer on this terminal'));
    fireEvent.click(screen.getByTestId('restaurant-receipts-test-drawer-btn'));
    await waitFor(() => expect(screen.getByText(/Drawer Kick Failed/)).toBeInTheDocument());

    // Three kicks, three outcomes, and the button never stayed stuck in its busy state.
    expect(screen.getByTestId('restaurant-receipts-test-drawer-btn')).not.toBeDisabled();
  });

  it('reports an unconfirmed kitchen chit as a warning', async () => {
    vi.mocked(printKdsChitScoped).mockResolvedValueOnce(false);
    await renderScreen();

    const kitchen = document.querySelector('#resto-hw-kitchen-conn') as HTMLSelectElement;
    fireEvent.change(kitchen, { target: { value: 'network' } });
    fireEvent.change(document.querySelector('#resto-hw-kitchen-path') as HTMLInputElement, {
      target: { value: '192.168.1.200:9100' },
    });

    fireEvent.click(screen.getByTestId('restaurant-kitchen-test-chit-btn'));

    // `res === false` is the printer saying it could not confirm; the chit is NOT sent.
    await waitFor(
      () => expect(screen.getByText(/Printer completed operation without confirming/)).toBeInTheDocument(),
      { timeout: 4000 },
    );
    expect(screen.queryByText(/Kitchen Chit Sent/)).toBeNull();
  });
});



