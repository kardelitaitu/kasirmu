import { describe, expect, it, vi, beforeEach } from 'vitest';
import { readFileSync } from 'fs';
import { resolve } from 'path';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import salesFtl from '@/locales/sales.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import kdsFtl from '@/locales/kds.ftl?raw';
import PosScreen from '@/features/sales/PosScreen';
import RestaurantReceiptsScreen from '@/features/restaurant/screens/RestaurantReceiptsScreen';
import type { Product } from '@/types/domain';
import type * as SettingsApi from '@/api/settings';
import type * as HardwareApi from '@/api/hardware';

const mockProducts = [
  {
    sku: 'NASI-GORENG',
    name: 'Nasi Goreng',
    category: 'Makanan',
    productType: 'restaurant',
    price: { minor_units: 25000, currency: 'IDR' },
    inStock: true,
    createdAt: '2026-01-01',
  },
] as Product[];

const mockActiveWorkspace = vi.hoisted(() => ({ current: 'restaurant-pos' }));
const mockLogout = vi.hoisted(() => vi.fn());
const mockGoToWorkspacePicker = vi.hoisted(() => vi.fn());
const mockGetActiveShift = vi.hoisted(() => vi.fn().mockResolvedValue(null));
const mockIsManager = vi.hoisted(() => ({ current: false }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    activeWorkspace: mockActiveWorkspace.current,
    setActiveWorkspace: vi.fn(),
    activeInstance: null,
    setActiveInstance: vi.fn(),
    availableWorkspaces: [],
    workspaceScreens: [],
    loading: false,
    error: null,
    retry: vi.fn(),
    lastWorkspace: null,
    switchStore: vi.fn(),
    resolvedStoreId: 'default',
    sessionToken: null,
    swapSessionToken: vi.fn(),
  }),
  useWorkspaceScope: () => ({ storeId: 'default', instanceId: 'default', typeKey: 'default' }),
  WorkspaceProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock('@/features/products/useProducts', () => ({
  useProducts: () => ({
    products: mockProducts,
    categories: ['Makanan'],
    categoryMeta: [],
    loading: false,
  }),
}));

vi.mock('@/hooks/useWorkspaceNav', () => ({
  useWorkspaceNav: () => ({ goToWorkspacePicker: mockGoToWorkspacePicker }),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', username: 'test', role_name: mockIsManager.current ? 'manager' : 'cashier', token: 't', role_id: 'r', display_name: 'Test' },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: mockLogout,
    clearError: vi.fn(),
    isManager: mockIsManager.current,
    isOwner: false,
    // No `permissions` on this session, so the real hook falls back to the role —
    // which is what this suite exercises (mockIsManager drives it).
    hasPermission: (_perm: string, fallback: boolean) => fallback,
  }),
}));

vi.mock('@/app/ThemeProvider', () => ({
  useTheme: () => ({ theme: 'light', toggleTheme: vi.fn() }),
  ThemeProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock('@/hooks/useFullscreen', () => ({
  useFullscreen: () => ({ toggleFullscreen: vi.fn() }),
}));

vi.mock('@/features/sales/useBarcodeScanner', async () => {
  const { createBarcodeScannerModuleMock } =
    await import('@/__tests__/test-utils/mocks/barcodeScanner');
  return createBarcodeScannerModuleMock();
});

vi.mock('@/api/settings', async (importOriginal) => {
  const actual = await importOriginal<typeof SettingsApi>();
  return {
    ...actual,
    getReceiptSettingsScoped: vi.fn().mockResolvedValue({ showTableNumber: false }),
    getReceiptSettings: vi.fn().mockResolvedValue({ showTableNumber: false }),
    getUserPreferencesScoped: vi.fn().mockResolvedValue({}),
    setUserPreferencesScoped: vi.fn().mockResolvedValue(undefined),
    getUserPreferences: vi.fn().mockResolvedValue({}),
    setUserPreferences: vi.fn().mockResolvedValue(undefined),
  };
});

vi.mock('@/api/shifts', () => ({
  getActiveShiftScoped: mockGetActiveShift,
  getActiveShift: mockGetActiveShift,
}));

vi.mock('@/api/hardware', async () => {
  const actual = await vi.importActual<typeof HardwareApi>('@/api/hardware');
  return {
    ...actual,
    listDisplays: vi.fn(() => Promise.resolve([])),
    displayShow: vi.fn(() => Promise.resolve()),
    displayClear: vi.fn(() => Promise.resolve()),
  };
});

describe('RestaurantPosSidebar', () => {
  beforeEach(() => {
    localStorage.clear();
    // The retail cases below flip this, so the restaurant cases must not
    // inherit whatever the previous test left behind.
    mockActiveWorkspace.current = 'restaurant-pos';
    mockLogout.mockClear();
    mockGoToWorkspacePicker.mockClear();
    mockGetActiveShift.mockReset().mockResolvedValue(null);
    mockIsManager.current = false;
  });

  it('hides the CartPanel when restaurant sidebar is toggled open and restores it when closed', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    const cartPanel = document.querySelector('.pos-cart-panel') as HTMLElement;
    const resizeHandle = document.querySelector('.pos-resize-handle') as HTMLElement;
    expect(cartPanel).toBeInTheDocument();
    expect(cartPanel.style.display).not.toBe('none');
    expect(resizeHandle.style.display).not.toBe('none');

    // Toggle button in RestaurantMenu header
    const toggleBtn = document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement;
    expect(toggleBtn).toBeInTheDocument();
    expect(toggleBtn.getAttribute('aria-expanded')).toBe('false');

    // Click toggle button to open sidebar
    await user.click(toggleBtn);

    // Sidebar is open
    expect(toggleBtn.getAttribute('aria-expanded')).toBe('true');
    const sidebar = document.querySelector('.restaurant-sidebar');
    expect(sidebar).toBeInTheDocument();
    expect(screen.getByText('Exit Terminal')).toBeInTheDocument();

    // CartPanel & handle play exit animation then are hidden
    expect(cartPanel).toHaveClass('pos-cart-panel--exiting');
    expect(resizeHandle).toHaveClass('pos-resize-handle--exiting');
    await waitFor(() => {
      expect(cartPanel.style.display).toBe('none');
    });
    expect(resizeHandle.style.display).toBe('none');

    // Click toggle button again to close sidebar
    await user.click(toggleBtn);

    // Sidebar is closed (plays exit animation then unmounts)
    expect(toggleBtn.getAttribute('aria-expanded')).toBe('false');
    expect(document.querySelector('.restaurant-sidebar')).toHaveClass('restaurant-sidebar--exiting');

    // CartPanel & handle play entering animation and are visible again
    expect(cartPanel).toHaveClass('pos-cart-panel--entering');
    expect(resizeHandle).toHaveClass('pos-resize-handle--entering');
    expect(cartPanel.style.display).not.toBe('none');
    expect(resizeHandle.style.display).not.toBe('none');

    await waitFor(() => {
      expect(document.querySelector('.restaurant-sidebar')).not.toBeInTheDocument();
    });
  });

  // The sidebar item is labelled "Lock Terminal", so it has to lock the
  // terminal: fire the shell's `app:lock` contract (AppShell / TabletAppShell
  // swap in SessionLockScreen) and leave the auth session in place. It used to
  // call logout(), which ended the cashier's session and dropped the open cart
  // into a full staff login.
  it('Lock Terminal fires app:lock without logging the session out', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement);
    expect(document.querySelector('.restaurant-sidebar')).toBeInTheDocument();

    mockLogout.mockClear();
    const lockEvents: Event[] = [];
    const record = (e: Event) => lockEvents.push(e);
    // PosScreen alone is mounted here — no shell listener — so this spy sees
    // exactly the event the button dispatched.
    window.addEventListener('app:lock', record);
    try {
      await user.click(screen.getByRole('button', { name: 'Lock Terminal' }));
    } finally {
      window.removeEventListener('app:lock', record);
    }

    expect(lockEvents).toHaveLength(1);
    expect(mockLogout).not.toHaveBeenCalled();
    // The popover closes on the lock, like every other item in it.
    await waitFor(() => {
      expect(document.querySelector('.restaurant-sidebar')).not.toBeInTheDocument();
    });
  });

  it('Exit Terminal shows confirmation dialog when shift is closed, and exits on confirm', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement);
    expect(document.querySelector('.restaurant-sidebar')).toBeInTheDocument();

    const exitBtn = screen.getByRole('button', { name: 'Exit Terminal' });
    expect(exitBtn).toBeInTheDocument();

    // Click Exit Terminal -> opens exit confirmation dialog
    await user.click(exitBtn);

    // Sidebar closes
    await waitFor(() => {
      expect(document.querySelector('.restaurant-sidebar')).not.toBeInTheDocument();
    });

    // Exit confirmation modal appears
    expect(screen.getByText('Exit Workspace')).toBeInTheDocument();
    expect(mockGoToWorkspacePicker).not.toHaveBeenCalled();

    // Confirm exit
    const confirmExitBtn = screen.getByRole('button', { name: 'Exit' });
    await user.click(confirmExitBtn);

    expect(mockGoToWorkspacePicker).toHaveBeenCalledTimes(1);
  });

  // ⚠️ THIS CASE USED TO ASSERT THE OPPOSITE, and it was asserting a defect.
  //
  // Its previous form was named 'Exit Terminal prompts to close shift when an active shift
  // exists' and asserted `queryByText('Exit Workspace')` is NULL and the Close shift dialog
  // opens — i.e. the exit control must be DIVERTED into the shift flow. That is exactly the
  // dead end fixed in round 297: close-shift refuses when the cart is not empty and when a
  // tab is outstanding, so the diversion left the operator unable to exit and unable to close,
  // with no second route (setShowExitConfirm was only reachable with `activeShift === null`).
  //
  // Measured in a browser before the fix, with an open tab:
  //   PROBE RESULT homescreen=false closeshift=false opentab=true
  //
  // The two actions are genuinely different, so they are no longer merged:
  //   · Exit Workspace — navigation, always available, warns that a shift is open
  //   · Close Shift    — cash reconciliation, stays guarded
  //
  // The Close Shift row keeps its own coverage in `usePosShifts.openTabGuard.test.tsx` and
  // `restaurant-shift-close-open-tab.spec.ts`; this case now grades the exit.
  it('Exit Terminal offers the exit — it does not divert into the shift flow', async () => {
    mockGetActiveShift.mockResolvedValue({
      id: 'shift-1',
      cashier_id: 'user-1',
      opened_at: '2026-09-18T08:00:00Z',
      opening_balance_minor: 100000,
      opening_balance: 100000,
      total_sales_minor: 0,
      total_sales: 0,
      cash_sales_minor: 0,
    });

    const user = userEvent.setup();
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement);
    expect(document.querySelector('.restaurant-sidebar')).toBeInTheDocument();

    const exitBtn = screen.getByRole('button', { name: 'Exit Terminal' });
    await user.click(exitBtn);

    // Sidebar closes
    await waitFor(() => {
      expect(document.querySelector('.restaurant-sidebar')).not.toBeInTheDocument();
    });

    // The EXIT dialog appears. This is the assertion the old form inverted.
    expect(screen.getByText('Exit Workspace')).toBeInTheDocument();
    // The Close shift dialog must NOT — the exit is not a shift close.
    expect(screen.queryByRole('dialog', { name: 'Close shift' })).toBeNull();
    // And nothing navigates until the operator confirms: the dialog is a confirmation,
    // not a formality that already left.
    expect(mockGoToWorkspacePicker).not.toHaveBeenCalled();
  });

  it('removes the back button from header and exposes sidebar and hamburger buttons', async () => {
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    expect(document.querySelector('.restaurant-back-btn')).toBeNull();
    expect(document.querySelector('.restaurant-sidebar-btn')).toBeInTheDocument();
    expect(document.querySelector('.restaurant-hamburger-btn')).toBeInTheDocument();
  });

  it('opens preferences popover from hamburger button containing sort, size, font size, theme, and fullscreen', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    const hamburgerBtn = document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;
    expect(hamburgerBtn).toBeInTheDocument();
    expect(document.querySelector('.restaurant-hamburger-dropdown')).toBeNull();

    await user.click(hamburgerBtn);
    const dropdown = document.querySelector('.restaurant-hamburger-dropdown') as HTMLElement;
    expect(dropdown).toBeInTheDocument();
    expect(within(dropdown).getByText('Manual')).toBeInTheDocument();
    expect(within(dropdown).getByText('Size')).toBeInTheDocument();
    expect(within(dropdown).getByText('Font Size')).toBeInTheDocument();
    expect(within(dropdown).getByText(/Mode/i)).toBeInTheDocument();
    expect(within(dropdown).getByText('Toggle Fullscreen')).toBeInTheDocument();
  });

  // The restaurant cart header is an order list now, not a toolbar: every
  // button that used to sit in `.pos-cart-header` is either relocated into this
  // sidebar (shift, deduction override, tables, history, KDS) or replaced by
  // the "Lock Terminal" row. The shift STATUS stays in the panel — it is a fact
  // about the order, not a control.
  it('hosts the relocated cart-header buttons and leaves none of them in the cart panel', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    await renderWithProviders(
      <PosScreen onNavigate={onNavigate} />,
      salesFtl, productsFtl, inventoryFtl, settingsFtl, tablesFtl, kdsFtl,
    );

    const cartPanel = document.querySelector('.pos-cart-panel') as HTMLElement;
    expect(cartPanel.querySelector('.pos-cart-header-actions')).toBeNull();
    // ⚠️ These NEGATIVES are the dangerous half. Addressed by copy, they pass for the
    // worst reason once the copy changes — the name they look for simply is not
    // there any more, in the panel OR anywhere else. Addressed by testid they still
    // mean "the row is not in this container", which is what the case claims.
    expect(within(cartPanel).queryByTestId('restaurant-sidebar-kds')).toBeNull();
    expect(within(cartPanel).queryByTestId('restaurant-sidebar-open-shift')).toBeNull();
    expect(within(cartPanel).queryByRole('button', { name: 'Lock' })).toBeNull();
    await waitFor(() => {
      expect(cartPanel.querySelector('.pos-cart-header-shift')?.textContent).toContain('No active shift');
    });

    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement);
    const sidebar = document.querySelector('.restaurant-sidebar') as HTMLElement;

    // ⚠️ These rows are now addressed by TESTID, not by their bundle copy.
    //
    // They used to be `getByRole('button', { name: 'Open a new shift' })` — an
    // accessible name that comes from `pos-shift-open-aria` in the FTL bundle. A
    // copy edit or a translation change would therefore break the test with a
    // confusing "unable to find role" error, and the NEGATIVE assertions below
    // would have gone on passing for the worst reason: the name they checked had
    // simply changed. Five of the six sidebar rows carried no testid at all
    // (only the deduction override, Menu Editor and Settings did), so there was
    // nothing else to query. Adding them is the fix; this file is the reason.
    expect(within(sidebar).getByTestId('restaurant-sidebar-open-shift')).toBeInTheDocument();
    expect(within(sidebar).getByTestId('restaurant-sidebar-history')).toBeInTheDocument();
    // Table Management is feature-gated and this harness enables no features, so
    // the row is absent rather than rendered-and-disabled.
    expect(within(sidebar).queryByTestId('restaurant-sidebar-tables')).toBeNull();

    // The visible copy is still asserted — but as a SECONDARY check, so a bundle
    // change surfaces as a copy failure rather than as a missing element.
    expect(
      within(sidebar).getByTestId('restaurant-sidebar-open-shift').textContent,
    ).toContain('Open a new shift');

    // Kitchen Display is feature-gated for the same reason Table Management is, and
    // this harness enables no features — so the row is ABSENT, not rendered-and-disabled.
    // (Round 128: the row used to be computed with `isPageAccessible` alone, and the
    // `kds` page carries only a FEATURE gate, which that predicate does not read — so
    // it returned true for every role and the row never hid. It is now AND-ed with
    // `FEATURES.KITCHEN_DISPLAY`, which is what makes it hidden here.)
    expect(within(sidebar).queryByTestId('restaurant-sidebar-kds')).toBeNull();

    // The row is the header's old button, not a stub: it drives the same navigation
    // and closes the popover. Asserted in its own case, where the feature is on.
    await user.click(within(sidebar).getByTestId('restaurant-sidebar-history'));
    await waitFor(() => {
      expect(document.querySelector('.restaurant-sidebar')).not.toBeInTheDocument();
    });
  });

  it('keeps the cart header buttons in the cart panel for the retail workspace', async () => {
    mockActiveWorkspace.current = 'store-pos';
    await renderWithProviders(
      <PosScreen />,
      salesFtl, productsFtl, inventoryFtl, settingsFtl, tablesFtl, kdsFtl,
    );

    const cartPanel = document.querySelector('.pos-cart-panel') as HTMLElement;
    expect(cartPanel.querySelector('.pos-cart-header-actions')).not.toBeNull();
    // ⚠️ The cart panel's KDS button is ICON-ONLY: its accessible name comes from
    // `requiredLocalized(l10n, 'kds-title')`, so a copy change moved this lookup as
    // well. It now has its own testid (`pos-cart-kds-btn`) — distinct from the
    // SIDEBAR's `restaurant-sidebar-kds`, which is a different element on the other
    // branch of the same feature. Verified while converting the block above: renaming
    // `kds-title` broke this assertion and nothing else, which is how the coupling
    // was found rather than assumed.
    expect(within(cartPanel).getByTestId('pos-cart-kds-btn')).toBeInTheDocument();
    expect(within(cartPanel).getByRole('button', { name: 'Lock' })).toBeInTheDocument();
    // Retail has no sidebar to relocate them into.
    expect(document.querySelector('.restaurant-sidebar-btn')).not.toBeInTheDocument();
    expect(document.querySelector('.restaurant-hamburger-btn')).not.toBeInTheDocument();
  });

  it('keeps CartPanel visible in retail POS workspace', async () => {
    mockActiveWorkspace.current = 'store-pos';
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    const cartPanel = document.querySelector('.pos-cart-panel') as HTMLElement;
    const resizeHandle = document.querySelector('.pos-resize-handle') as HTMLElement;
    expect(cartPanel).toBeInTheDocument();
    expect(cartPanel.style.display).not.toBe('none');
    expect(resizeHandle.style.display).not.toBe('none');

    // Restaurant hamburger/sidebar button is not present in Retail POS
    expect(document.querySelector('.restaurant-sidebar-btn')).not.toBeInTheDocument();
    expect(document.querySelector('.restaurant-hamburger-btn')).not.toBeInTheDocument();
  });
  it('names the product at the foot of the panel: version and copyright', async () => {
    const user = userEvent.setup();
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement);

    // The same two lines the login screen carries bottom-left.
    const footer = document.querySelector('.restaurant-sidebar-footer') as HTMLElement;
    expect(footer).toBeInTheDocument();
    // `getVersion()` throws outside Tauri, so the shared probe settles on its
    // '0.0.0' placeholder here. The footer now renders the shared formatter,
    // which treats that sentinel as 'no answer' and prints only the build
    // stamp — never a bogus v0.0.0.
    expect(within(footer).getByText(/^(v\d+\.\d+\.\d+ · )?[0-9a-f]{7}(\+dirty)?$/)).toBeInTheDocument();
    expect(footer.querySelector('.restaurant-sidebar-version')?.textContent).not.toContain('v0.0.0');
    expect(within(footer).getByText(/All rights reserved/)).toBeInTheDocument();
  });

  it('greys out Receipts and Payments buttons with Manager+ badge when cashier is not a manager', async () => {
    const user = userEvent.setup();
    mockIsManager.current = false;
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    const toggleBtn = document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement;
    await user.click(toggleBtn);

    // Addressed by testid, not by bundle copy: commit cf3e064fb moved the sibling
    // rows onto testids precisely so a translation edit cannot break them, and
    // these two were missed. A /Receipts/i name match also collides with any
    // future row that mentions the word.
    const receiptsBtn = screen.getByTestId('restaurant-sidebar-receipts');
    const paymentsBtn = screen.getByTestId('restaurant-sidebar-payments');

    expect(receiptsBtn).toBeDisabled();
    expect(receiptsBtn).toHaveClass('restaurant-sidebar-item--disabled');
    expect(within(receiptsBtn).getByText('Manager+')).toBeInTheDocument();

    expect(paymentsBtn).toBeDisabled();
    expect(paymentsBtn).toHaveClass('restaurant-sidebar-item--disabled');
    expect(within(paymentsBtn).getByText('Manager+')).toBeInTheDocument();
  });

  it('enables Receipts and Payments for manager and opens full-page sub-screen with back button', async () => {
    const user = userEvent.setup();
    mockIsManager.current = true;
    await renderWithProviders(<PosScreen />, salesFtl, productsFtl, inventoryFtl, settingsFtl);

    const toggleBtn = document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement;
    await user.click(toggleBtn);

    const receiptsBtn = screen.getByTestId('restaurant-sidebar-receipts');
    expect(receiptsBtn).not.toBeDisabled();
    expect(receiptsBtn).not.toHaveClass('restaurant-sidebar-item--disabled');
    expect(within(receiptsBtn).queryByText('Manager+')).toBeNull();

    // Click Receipts opens the full-page sub-screen
    await user.click(receiptsBtn);
    expect(screen.getByText('Receipt & Printer Settings')).toBeInTheDocument();

    // Click Back returns to POS
    const backBtn = screen.getByRole('button', { name: /Back/i });
    expect(backBtn).toBeInTheDocument();
    await user.click(backBtn);
    expect(screen.queryByText('Receipt & Printer Settings')).toBeNull();

    // Open sidebar again and test Payments sub-screen
    await user.click(document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement);
    const paymentsBtn = screen.getByTestId('restaurant-sidebar-payments');
    expect(paymentsBtn).not.toBeDisabled();
    await user.click(paymentsBtn);
    expect(screen.getByText('Payment Settings')).toBeInTheDocument();

    // Click Back returns to POS
    const paymentsBackBtn = screen.getByRole('button', { name: /Back/i });
    await user.click(paymentsBackBtn);
    expect(screen.queryByText('Payment Settings')).toBeNull();
  });
});

/**
 * Row alignment — a layout bug that no other guard could see.
 *
 * The global `button` reset centres its content (`ui/src/theme/reset.css:82`),
 * and `.restaurant-sidebar-item` never overrode it. Measured 2026-09-19 in the
 * running app: every row centred itself, so the shortest label ("History")
 * drifted right of the longest and the icon tiles never formed a column. All
 * 422 UI tests passed on that broken layout, because every other guard reads
 * class names and token values and none of them reads `justify-content`.
 *
 * This pins the OVERRIDE, not the pixels: it cannot prove the tiles line up,
 * only that the declaration without which they cannot is still there.
 */
describe('RestaurantPosSidebar — row alignment', () => {
  const RESTAURANT_CSS = resolve(__dirname, '../features/restaurant/RestaurantMenu.css');

  it('left-aligns the rows instead of inheriting the button reset centring', () => {
    const css = readFileSync(RESTAURANT_CSS, 'utf-8');

    // Every rule whose selector names the row, so reordering the sheet or
    // splitting the rule cannot silently drop the declaration.
    const bodies = [...css.matchAll(/\.restaurant-sidebar-item[^{]*\{([^}]*)\}/g)].map(
      (m) => m[1] ?? '',
    );
    expect(
      bodies.length,
      'no `.restaurant-sidebar-item` rule found in RestaurantMenu.css — the reader is broken, not the CSS',
    ).toBeGreaterThan(0);

    expect(
      bodies.some((body) => /justify-content:\s*flex-start/.test(body)),
      'ui/src/theme/reset.css:82 gives every <button> `justify-content: center`. Without ' +
        '`justify-content: flex-start` on .restaurant-sidebar-item each row centres its own ' +
        'content, so a short label drifts right of a long one and the icon tiles stop forming ' +
        'a column.',
    ).toBe(true);
  });
});

describe('RestaurantReceiptsScreen — Font Size & Table Number Gating', () => {
  it('renders 4 font size options with medium active by default, and switches classes on click', async () => {
    const user = userEvent.setup();
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={true} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    const verySmallBtn = screen.getByRole('button', { name: 'Very Small' });
    const smallBtn = screen.getByRole('button', { name: 'Small' });
    const mediumBtn = screen.getByRole('button', { name: 'Medium' });
    const largeBtn = screen.getByRole('button', { name: 'Large' });

    expect(verySmallBtn).toBeInTheDocument();
    expect(smallBtn).toBeInTheDocument();
    expect(mediumBtn).toBeInTheDocument();
    expect(largeBtn).toBeInTheDocument();

    // Default is medium
    expect(mediumBtn).toHaveClass('resto-segmented-btn--active');
    const paper = document.querySelector('.resto-receipt-paper');
    expect(paper).toHaveClass('resto-receipt-paper--font-medium');

    // Switch to Very Small
    await user.click(verySmallBtn);
    expect(verySmallBtn).toHaveClass('resto-segmented-btn--active');
    expect(paper).toHaveClass('resto-receipt-paper--font-very-small');

    // Switch to Large
    await user.click(largeBtn);
    expect(largeBtn).toHaveClass('resto-segmented-btn--active');
    expect(paper).toHaveClass('resto-receipt-paper--font-large');
  });

  it('hides the Show Table Number toggle when tablesEnabled is false', async () => {
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={false} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    expect(screen.queryByLabelText(/Show Table Number/i)).toBeNull();
    expect(screen.queryByText('TABLE 4')).toBeNull();
  });

  it('shows the Show Table Number toggle and table pill when tablesEnabled is true', async () => {
    const user = userEvent.setup();
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={true} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    const tableToggle = screen.getByLabelText(/Show Table Number/i);
    expect(tableToggle).toBeInTheDocument();
    expect(tableToggle).toHaveAttribute('aria-checked', 'false');

    // Click to enable table number
    await user.click(tableToggle);
    expect(tableToggle).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText('TABLE 4')).toBeInTheDocument();
  });

  it('renders logo in left column and centered title and lines in right column when logo is enabled', async () => {
    const user = userEvent.setup();
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={true} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    // Enter a business logo (via text input)
    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i);
    await user.clear(logoInput);
    await user.type(logoInput, 'https://example.com/logo.png');

    // Header row should appear with logo on left and text on right
    const headerRow = document.querySelector('.resto-receipt-header-row');
    expect(headerRow).toBeInTheDocument();
    const logoCol = document.querySelector('.resto-receipt-header-logo-col');
    expect(logoCol).toBeInTheDocument();
    const textCol = document.querySelector('.resto-receipt-header-text-col');
    expect(textCol).toBeInTheDocument();

    // Configure custom title and lines
    const titleInput = screen.getByLabelText('Receipt Title');
    const line1Input = screen.getByLabelText('Header Line 1');
    const line2Input = screen.getByLabelText(/Header Line 2/i);

    await user.clear(titleInput);
    await user.type(titleInput, 'WARUNG NUSANTARA');
    await user.clear(line1Input);
    await user.type(line1Input, 'Jl. Sudirman 45, Jakarta');
    await user.clear(line2Input);
    await user.type(line2Input, 'Tel: 021-123456');

    expect(within(textCol as HTMLElement).getByText('WARUNG NUSANTARA')).toBeInTheDocument();
    expect(within(textCol as HTMLElement).getByText('Jl. Sudirman 45, Jakarta')).toBeInTheDocument();
    expect(within(textCol as HTMLElement).getByText('Tel: 021-123456')).toBeInTheDocument();
  });

  it('allows configuring logo position to top, left, and right', async () => {
    const user = userEvent.setup();
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={true} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    // Enter a business logo (via text input)
    const logoInput = screen.getByPlaceholderText(/Or paste Image URL \/ SVG code/i);
    await user.clear(logoInput);
    await user.type(logoInput, 'https://example.com/logo.png');

    // Default position is 'left'
    let headerRow = document.querySelector('.resto-receipt-header-row');
    expect(headerRow).toBeInTheDocument();
    expect(headerRow).not.toHaveClass('resto-receipt-header-row--right');

    // Switch to 'top' position
    const topBtn = screen.getByRole('button', { name: 'Top' });
    await user.click(topBtn);

    expect(document.querySelector('.resto-receipt-header-row')).toBeNull();
    const logoWrap = document.querySelector('.resto-receipt-logo-wrap');
    expect(logoWrap).toBeInTheDocument();

    // Switch to 'right' position
    const rightBtn = screen.getByRole('button', { name: 'Right' });
    await user.click(rightBtn);

    headerRow = document.querySelector('.resto-receipt-header-row');
    expect(headerRow).toBeInTheDocument();
    expect(headerRow).toHaveClass('resto-receipt-header-row--right');
    expect(document.querySelector('.resto-receipt-logo-wrap')).toBeNull();

    // Switch back to 'left' position
    const leftBtn = screen.getByRole('button', { name: 'Left' });
    await user.click(leftBtn);

    headerRow = document.querySelector('.resto-receipt-header-row');
    expect(headerRow).toBeInTheDocument();
    expect(headerRow).not.toHaveClass('resto-receipt-header-row--right');
  });

  it('displays correct preview math and showcases tax rounding segmented toggle', async () => {
    const user = userEvent.setup();
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={true} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    // Initial state: default 10% tax, 'half_up' rounding mode
    // Net price is 100/110 of gross price:
    // Item 1: 35.000 * 100/110 * 1 = 31818.1818... -> shown: 31818
    // Item 2: 16.000 * 100/110 * 2 = 29090.9090... -> shown: 29091
    // Item 3: 42.000 * 100/110 * 1 = 38181.8181... -> shown: 38182
    // Exact subtotal: 99090.9090... -> shown: 99091
    // 99090.9090... * 0.10 = 9909.0909... -> round = 9909 -> Total: 99091 + 9909 = 109000
    // The preview mirrors the ESC/POS renderer: the major part is verbatim,
    // with no thousands grouping (formatPrice in receiptLogic).
    expect(screen.getByText('PB1/TAX (10%)')).toBeInTheDocument();
    expect(screen.getByText('31818')).toBeInTheDocument();
    expect(screen.getByText('29091')).toBeInTheDocument();
    expect(screen.getByText('38182')).toBeInTheDocument();
    expect(screen.getByText('99091')).toBeInTheDocument();
    expect(screen.getByText('9909')).toBeInTheDocument();
    expect(screen.getByText('109000')).toBeInTheDocument();
    // The sample tenders Rp 120.000 (PREVIEW-SAMPLE-CASH-BELOW-TOTAL-01): the
    // cash row and the change row must subtract to each other, so `Cash 120000`
    // and `Change 11000` — the old assertion expected the 100.000/0 pair that
    // read as an underpaid document.
    expect(screen.getByText('120000')).toBeInTheDocument();
    expect(screen.getByText('11000')).toBeInTheDocument();

    // Switch to Truncate (Legacy)
    const truncateBtn = screen.getByRole('button', { name: 'Truncate (Legacy)' });
    await user.click(truncateBtn);

    // In truncate mode the extraction happens PER LINE, as the DB does it
    // (`compute_line_tax` = `gross * bps / (10000 + bps)`, sales.rs:752-779):
    // floor(35.000*1000/11000)=3181, floor(32.000*1000/11000)=2909,
    // floor(42.000*1000/11000)=3818 -> tax 9.908 and net rows 31.819/29.091/38.182.
    // Truncating the AGGREGATE instead (the old behaviour) said 9.909, which no
    // per-line computation can produce and made subtotal + tax miss the gross.
    expect(screen.getByText('PB1/TAX (10%)')).toBeInTheDocument();
    expect(screen.getByText('9908')).toBeInTheDocument();
    expect(screen.getByText('109000')).toBeInTheDocument();

    // Switch back to Round Half Up
    const halfUpBtn = screen.getByRole('button', { name: 'Round Half Up' });
    await user.click(halfUpBtn);

    expect(screen.getByText('PB1/TAX (10%)')).toBeInTheDocument();
    expect(screen.getByText('9909')).toBeInTheDocument();
    expect(screen.getByText('109000')).toBeInTheDocument();

  });

  it('renders menu order note pedas under Nasi Goreng Spesial and toggles with showItemNotes', async () => {
    const user = userEvent.setup();
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={true} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    // Note 'pedas' is visible by default under 1x Nasi Goreng Spesial
    expect(screen.getByText('1x Nasi Goreng Spesial')).toBeInTheDocument();
    const noteEl = screen.getByText('pedas');
    expect(noteEl).toBeInTheDocument();
    expect(noteEl).toHaveClass('resto-receipt-item-note');

    // Toggle off Menu Order Notes
    const toggleNotes = screen.getByRole('switch', { name: 'Show Menu Order Notes' });
    expect(toggleNotes).toHaveAttribute('aria-checked', 'true');
    await user.click(toggleNotes);

    expect(toggleNotes).toHaveAttribute('aria-checked', 'false');
    expect(screen.queryByText('pedas')).toBeNull();

    // Toggle back on
    await user.click(toggleNotes);
    expect(toggleNotes).toHaveAttribute('aria-checked', 'true');
    expect(screen.getByText('pedas')).toBeInTheDocument();
  });

  it('moves receipt code to first row alongside staff name when Date & Time is disabled', async () => {
    const user = userEvent.setup();
    await renderWithProviders(
      <RestaurantReceiptsScreen tablesEnabled={false} />,
      salesFtl,
      productsFtl,
      inventoryFtl,
      settingsFtl,
    );

    // Default: Date & Time enabled -> Row 1 has date and staff name, Row 2 has receipt code
    let metaRows = document.querySelectorAll('.resto-receipt-meta');
    expect(metaRows.length).toBe(2);
    expect(within(metaRows[0] as HTMLElement).getByText('29/09/2026 21:15')).toBeInTheDocument();
    expect(within(metaRows[0] as HTMLElement).getByText('Test')).toBeInTheDocument();
    expect(within(metaRows[1] as HTMLElement).getByText('01-01-260929-01-000042')).toBeInTheDocument();

    // Toggle off Show Date & Time
    const toggleDateTime = screen.getByRole('switch', { name: /Show Date/i });
    expect(toggleDateTime).toHaveAttribute('aria-checked', 'true');
    await user.click(toggleDateTime);
    expect(toggleDateTime).toHaveAttribute('aria-checked', 'false');

    // Now receipt code moves up to row 1, resulting in only 1 meta row
    metaRows = document.querySelectorAll('.resto-receipt-meta');
    expect(metaRows.length).toBe(1);
    expect(within(metaRows[0] as HTMLElement).getByText('01-01-260929-01-000042')).toBeInTheDocument();
    expect(within(metaRows[0] as HTMLElement).getByText('Test')).toBeInTheDocument();
    expect(screen.queryByText('29/09/2026 21:15')).toBeNull();
  });
});




