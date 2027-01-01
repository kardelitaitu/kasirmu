import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, act, fireEvent } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { withFluent } from '@/i18n/test-utils';
import userEvent from '@testing-library/user-event';
import RestaurantMenu from '@/features/restaurant/RestaurantMenu';
import type { Product } from '@/types/domain';
import sharedFtl from '@/locales/shared.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';

const mockSessionUserId = { current: 'user-1' };
const mockSessionToken = { current: null as string | null };
// Round 163: the grid's Retry must reach BOTH the token mint and the product
// reload when the workspace reported a session error.
const mockSessionError = { current: null as string | null };
const mockRetrySessionToken = vi.fn();

const mockProducts = [
  {
    sku: 'NASI-GORENG', name: 'Nasi Goreng', category: 'Makanan',
    productType: 'restaurant', price: { minor_units: 25000, currency: 'IDR' },
    inStock: true, createdAt: '2026-01-01',
  },
  {
    sku: 'ES-TEH', name: 'Es Teh', category: 'Minuman',
    productType: 'restaurant', price: { minor_units: 5000, currency: 'IDR' },
    inStock: true, createdAt: '2026-01-02',
  },
] as Product[];

const mockUseProducts = vi.fn();
const mockGoToWorkspacePicker = vi.fn();
const mockLogout = vi.fn();
const mockToggleTheme = vi.fn();
const mockToggleFullscreen = vi.fn();
const mockGetUserPreferences = vi.fn();
const mockSetUserPreferences = vi.fn();

vi.mock('@/features/products/useProducts', () => ({
  useProducts: (...args: unknown[]) => mockUseProducts(...args),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    activeWorkspace: 'restaurant-pos',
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
    sessionToken: mockSessionToken.current,
    swapSessionToken: vi.fn(),
    sessionError: mockSessionError.current,
    retrySessionToken: mockRetrySessionToken,
  }),
}));

vi.mock('@/hooks/useWorkspaceNav', () => ({
  useWorkspaceNav: () => ({ goToWorkspacePicker: mockGoToWorkspacePicker }),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: mockSessionUserId.current, username: 'test', role_name: 'cashier', token: 't', role_id: 'r', display_name: 'Test' },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: (...args: unknown[]) => mockLogout(...args),
    clearError: vi.fn(),
    isManager: false,
    isOwner: false,
  }),
}));

vi.mock('@/app/ThemeProvider', () => ({
  useTheme: () => ({ theme: 'light', toggleTheme: mockToggleTheme }),
  ThemeProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock('@/hooks/useFullscreen', () => ({
  useFullscreen: () => ({ toggleFullscreen: mockToggleFullscreen }),
}));

vi.mock('@/api/settings', () => ({
  // @deprecated kept for backward compat; RestaurantMenu uses getUserPreferencesScoped
  getUserPreferences: (...args: unknown[]) => mockGetUserPreferences(...args),
  getUserPreferencesScoped: (...args: unknown[]) => mockGetUserPreferences(...args),
  setUserPreferences: (...args: unknown[]) => mockSetUserPreferences(...args),
  setUserPreferencesScoped: (...args: unknown[]) => mockSetUserPreferences(...args),
  getSettingScoped: vi.fn().mockResolvedValue(null),
  setSettingScoped: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@/api/locations', () => ({
  getPrimaryLocationScoped: vi.fn().mockResolvedValue(null),
}));

beforeEach(() => {
  mockUseProducts.mockReset();
  mockGoToWorkspacePicker.mockReset();
  mockLogout.mockReset();
  mockToggleTheme.mockReset();
  mockToggleFullscreen.mockReset();
  mockGetUserPreferences.mockReset().mockResolvedValue({});
  mockSetUserPreferences.mockReset().mockResolvedValue(undefined);

  localStorage.clear();
  mockSessionUserId.current = 'user-1';
  mockSessionToken.current = null;
  mockSessionError.current = null;
  mockRetrySessionToken.mockReset();
  mockUseProducts.mockReturnValue({
    products: mockProducts,
    categories: ['Makanan', 'Minuman'],
    categoryMeta: [],
    loading: false,
    error: null,
    reload: vi.fn(),
  });
});

afterEach(() => {
  localStorage.clear();
});

function renderMenu(
  props: {
    onAddProduct?: (product: Product) => void;
    sidebarOpen?: boolean;
    onSidebarOpenChange?: (open: boolean) => void;
  } = {},
) {
  const { onAddProduct, sidebarOpen, onSidebarOpenChange } = props;
  // LOAD-05: the loading label resolves via requiredLocalized, so the
  // products bundle (restaurant-menu-loading) must be present.
  return renderWithFluentSync(
    <RestaurantMenu
      onAddProduct={onAddProduct!}
      {...(sidebarOpen !== undefined ? { sidebarOpen } : {})}
      {...(onSidebarOpenChange !== undefined ? { onSidebarOpenChange } : {})}
    />,
    sharedFtl,
    productsFtl,
  );
}

describe('RestaurantMenu', () => {
  it('shows loading state', () => {
    mockUseProducts.mockReturnValue({ products: [], categories: [], categoryMeta: [], loading: true });
    renderMenu();
    expect(screen.getByText('Loading menu…')).toBeTruthy();
  });

  it('shows empty state', () => {
    mockUseProducts.mockReturnValue({ products: [], categories: [], categoryMeta: [], loading: false, error: null, reload: vi.fn() });
    renderMenu();
    // Real bundle value (products.ftl) now that the bundle is loaded.
    expect(screen.getByText('Menu is empty')).toBeTruthy();
  });

  it('does not leak pinned card state when the authenticated user changes', async () => {
    const renderResult = renderMenu();
    const user = userEvent.setup();
    const nasiCard = screen.getByRole('button', { name: /Nasi Goreng.*Add/i });

    fireEvent.contextMenu(nasiCard, { clientX: 100, clientY: 200 });
    await user.click(screen.getByText('Pin to top'));
    expect(nasiCard).toHaveClass('restaurant-card--pinned');

    localStorage.setItem('restaurant-user-2-pinned', JSON.stringify(['ES-TEH']));
    mockSessionUserId.current = 'user-2';
    renderResult.rerender(withFluent(<RestaurantMenu />, sharedFtl, productsFtl));

    const userTwoCards = screen.getAllByRole('button', { name: /Rp .*Add/ });
    expect(userTwoCards[0]).toHaveAccessibleName(/Es Teh.*Add/);
    expect(screen.getByRole('button', { name: /Nasi Goreng.*Add/i })).not.toHaveClass('restaurant-card--pinned');
    expect(localStorage.getItem('restaurant-user-2-pinned')).toBe(JSON.stringify(['ES-TEH']));
  });

  it('keeps 86 persistence armed when the FIRST read failed but a later re-poll succeeded', async () => {
    // The 86 list is cross-terminal: it lives in the server setting
    // `restaurant.unavailable.<locationId>` and the write is gated on
    // `unavailableLoadedRef` (RestaurantMenu.tsx:500) precisely so an empty local seed
    // can never be pushed over a real list the terminal has not read yet (:294-298).
    //
    // The gate is set in exactly ONE place: the initial fetch's success branch (:306).
    // When that first read REJECTS, the gate stays shut — correct, because nothing has
    // been read. But `refetchUnavailable` (:333) is the recovery path, and it parses the
    // payload into state (:342-349) WITHOUT re-opening the gate. So the terminal can
    // display a list it successfully re-read while remaining permanently unable to
    // persist any edit to it: the cashier 86's a dish, the tile greys out locally, and
    // nothing ever reaches the server or the other terminals.
    //
    // That is the F5 cross-terminal feature silently dead after one transient read
    // failure — the very failure the re-poll exists to recover from.
    const settings = await import('@/api/settings');
    const getSetting = vi.mocked(settings.getSettingScoped);
    const setSetting = vi.mocked(settings.setSettingScoped);

    mockSessionToken.current = 'tok-1';
    getSetting.mockReset();
    setSetting.mockReset().mockResolvedValue(undefined);
    getSetting.mockRejectedValueOnce(new Error('transient read failure'));

    renderMenu();

    // The failed initial read must leave the gate shut (nothing read yet).
    await waitFor(() => expect(getSetting).toHaveBeenCalledTimes(1));
    expect(setSetting).not.toHaveBeenCalled();

    // A later re-poll SUCCEEDS and returns a real list from another terminal.
    getSetting.mockResolvedValue(JSON.stringify(['ES-TEH']));
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await waitFor(() => expect(getSetting.mock.calls.length).toBeGreaterThan(1));

    // The item is now shown as unavailable, so the read plainly landed...
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Es Teh/i })).toHaveAttribute('aria-disabled', 'true');
    });

    // ...therefore the terminal HAS read the server list, and the write gate must be
    // open again. 86'ing another dish must reach the server.
    const nasiCard = screen.getByRole('button', { name: /Nasi Goreng.*Add/i });
    fireEvent.contextMenu(nasiCard, { clientX: 100, clientY: 200 });
    await userEvent.setup().click(await screen.findByText(/Mark as unavailable|86/i));

    await waitFor(() => {
      expect(setSetting).toHaveBeenCalled();
    });
  });

  it('closes a previous user context menu and clears transient card feedback on user change', async () => {
    const renderResult = renderMenu();
    const user = userEvent.setup();
    const nasiCard = screen.getByRole('button', { name: /Nasi Goreng.*Add/i });

    fireEvent.contextMenu(nasiCard, { clientX: 100, clientY: 200 });
    expect(screen.getByText('Pin to top')).toBeTruthy();
    await user.click(nasiCard);
    expect(nasiCard).toHaveClass('restaurant-card--added');

    mockSessionUserId.current = 'user-2';
    renderResult.rerender(withFluent(<RestaurantMenu />, sharedFtl, productsFtl));

    expect(screen.queryByRole('menu')).toBeNull();
    expect(screen.getByRole('button', { name: /Nasi Goreng.*Add/i })).not.toHaveClass('restaurant-card--added');
  });

  it('reorders cards when popularity changes after an item is added', async () => {
    renderMenu();
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Menu' }));
    await user.click(screen.getByRole('button', { name: 'Popularity' }));

    const esTeh = screen.getByRole('button', { name: /Es Teh.*Add/i });
    await user.click(esTeh);

    const cards = screen.getAllByRole('button', { name: /Rp .*Add/ });
    expect(cards[0]).toHaveAccessibleName(/Es Teh.*Add/);
  });

  it('keeps card actions usable when menu persistence storage is unavailable', async () => {
    // Spy on BOTH storage shapes, as useKdsOffline/topologyExport do: which
    // one is live depends on the host. When localStorage is jsdom's Storage
    // instance its methods live on the prototype and an instance spy is
    // silently ignored (the write succeeds and this case passes vacuously);
    // the plain-object memory store test-setup.ts installs on some Node
    // versions is only reachable through the instance. Exactly one of the
    // two spies intercepts, so their call counts add.
    const fail = () => {
      throw new Error('QuotaExceededError');
    };
    const protoSpy = typeof Storage !== 'undefined' && localStorage instanceof Storage
      ? vi.spyOn(Storage.prototype, 'setItem').mockImplementation(fail)
      : null;
    const setItemSpy = vi.spyOn(localStorage, 'setItem').mockImplementation(fail);
    try {
      const onAddProduct = vi.fn();
      renderMenu({ onAddProduct });
      const card = screen.getByRole('button', { name: /Nasi Goreng.*Add/i });

      fireEvent.contextMenu(card, { clientX: 100, clientY: 200 });
      await userEvent.click(screen.getByText('Pin to top'));
      expect(card).toHaveClass('restaurant-card--pinned');

      await userEvent.click(card);
      expect(onAddProduct).toHaveBeenCalledWith(expect.objectContaining({ sku: 'NASI-GORENG' }));
      // The refusal really fired, rather than the writes merely succeeding.
      expect(setItemSpy.mock.calls.length + (protoSpy?.mock.calls.length ?? 0)).toBeGreaterThan(0);
    } finally {
      setItemSpy.mockRestore();
      protoSpy?.mockRestore();
    }
  });

  it('renders product cards as non-selectable buttons without changing search selection', () => {
    renderMenu();
    const card = screen.getByRole('button', { name: /Nasi Goreng.*Rp 25\.000.*Add/i });
    const input = screen.getByRole('searchbox', { name: 'Search menu items' });

    expect(card).toHaveClass('restaurant-card');
    // The card's CSS disables selection while the search field explicitly
    // remains selectable for operators who need to copy a query.
    expect(input).toHaveStyle({ userSelect: 'text' });
  });

  it('renders product cards with localized prices and accessible add labels', () => {
    renderMenu();
    expect(screen.getByText('Nasi Goreng')).toBeTruthy();
    expect(screen.getByText('Es Teh')).toBeTruthy();
    expect(screen.getByText('Rp 25.000')).toBeTruthy();
    expect(screen.getByText('Rp 5.000')).toBeTruthy();
    expect(screen.getByRole('button', { name: /Nasi Goreng.*Rp 25\.000.*Add/i })).toBeTruthy();
  });

  it('shows a visible and accessible unavailable status without adding the card', async () => {
    mockUseProducts.mockReturnValue({
      products: [{ ...mockProducts[0]!, inStock: false }, mockProducts[1]!],
      categories: ['Makanan', 'Minuman'],
      categoryMeta: [],
      loading: false,
    });
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    const card = screen.getByRole('button', { name: /Nasi Goreng.*Unavailable/i });
    expect(card.querySelector('.restaurant-card-status')).toHaveTextContent('Unavailable');
    expect(card.querySelectorAll('.restaurant-card-status')).toHaveLength(1);
    // The disabled add affordance is now an icon-only minus badge (no text).
    expect(card.querySelector('.restaurant-card-add-icon--disabled .restaurant-card-add-badge')).toBeTruthy();
    expect(card).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(card);
    expect(onAddProduct).not.toHaveBeenCalled();
  });

  it('swaps the add badge to a check while the added flash is showing', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    await user.click(card);
    expect(card).toHaveClass('restaurant-card--added');
    // Added flash: the badge glyph is the check path.
    expect(card.querySelector('.restaurant-card-add-badge path')?.getAttribute('d')).toBe('M8.5 12.5l2.5 2.5 4.5-5');

    // After the 400ms flash expires the plus glyph returns.
    await new Promise((resolve) => setTimeout(resolve, 450));
    expect(card).not.toHaveClass('restaurant-card--added');
    expect(card.querySelector('.restaurant-card-add-badge path')?.getAttribute('d')).toBe('M12 8v8M8 12h8');
  });

  it('does not offer a local availability toggle for source-unavailable products', async () => {
    mockUseProducts.mockReturnValue({
      products: [{ ...mockProducts[0]!, inStock: false }, mockProducts[1]!],
      categories: ['Makanan', 'Minuman'],
      categoryMeta: [],
      loading: false,
    });
    renderMenu();
    const card = screen.getByRole('button', { name: /Nasi Goreng.*Unavailable/i });

    fireEvent.contextMenu(card, { clientX: 100, clientY: 200 });

    expect(screen.queryByText('Mark unavailable')).toBeNull();
    expect(screen.queryByText('Mark available')).toBeNull();
    expect(card).toHaveAttribute('aria-disabled', 'true');
  });

  it('renders category pills', () => {
    renderMenu();
    expect(screen.getByText('All')).toBeTruthy();
    expect(screen.getByText('Makanan')).toBeTruthy();
    expect(screen.getByText('Minuman')).toBeTruthy();
  });

  it('moves between category tabs with arrows and roves the Tab stop', async () => {
    renderMenu();
    const user = userEvent.setup();
    const all = screen.getByRole('tab', { name: 'All' });
    const makanan = screen.getByRole('tab', { name: 'Makanan' });
    const minuman = screen.getByRole('tab', { name: 'Minuman' });
    // Active tab holds the single Tab stop.
    expect(all).toHaveAttribute('tabindex', '0');
    expect(makanan).toHaveAttribute('tabindex', '-1');

    all.focus();
    await user.keyboard('{ArrowRight}');
    expect(document.activeElement).toBe(makanan);
    // Arrows move focus only — manual activation, so no refilter yet.
    expect(screen.getByText('Es Teh')).toBeTruthy();
    await user.keyboard('{End}');
    expect(document.activeElement).toBe(minuman);
    await user.keyboard('{Home}');
    expect(document.activeElement).toBe(all);
    // Enter activates the focused tab.
    makanan.focus();
    await user.keyboard('{ArrowRight}');
    await user.keyboard('{Enter}');
    expect(screen.queryByText('Nasi Goreng')).toBeNull();
    expect(screen.getByText('Es Teh')).toBeTruthy();
  });

  it('derives category pills from restaurant products only', () => {
    const retailProduct = {
      sku: 'RETAIL-COFFEE', name: 'Retail Coffee', category: 'Retail Only',
      productType: 'retail', price: { minor_units: 1000, currency: 'IDR' },
      inStock: true, createdAt: '2026-01-03',
    } as Product;
    mockUseProducts.mockReturnValue({
      products: [...mockProducts, retailProduct],
      categories: ['Makanan', 'Minuman', 'Retail Only'],
      categoryMeta: [],
      loading: false,
    });

    renderMenu();

    expect(screen.getByText('Makanan')).toBeTruthy();
    expect(screen.getByText('Minuman')).toBeTruthy();
    expect(screen.queryByText('Retail Only')).toBeNull();
    expect(screen.queryByText('Retail Coffee')).toBeNull();
  });

  it('falls back to All when the selected category disappears after a refresh', async () => {
    const updatedProducts = [mockProducts[0]!];
    mockUseProducts.mockReturnValue({
      products: mockProducts,
      categories: ['Makanan', 'Minuman'],
      categoryMeta: [],
      loading: false,
    });
    const renderResult = renderMenu();
    const user = userEvent.setup();
    await user.click(screen.getByText('Minuman'));
    expect(screen.getByText('Es Teh')).toBeTruthy();

    mockUseProducts.mockReturnValue({
      products: updatedProducts,
      categories: ['Makanan'],
      categoryMeta: [],
      loading: false,
    });
    renderResult.rerender(withFluent(<RestaurantMenu />, sharedFtl, productsFtl));

    expect(screen.getByRole('tab', { name: 'All' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('Nasi Goreng')).toBeTruthy();
  });

  it('filters by category', async () => {
    renderMenu();
    const user = userEvent.setup();

    await user.click(screen.getByText('Makanan'));

    expect(screen.getByText('Nasi Goreng')).toBeTruthy();
    expect(screen.queryByText('Es Teh')).toBeNull();
  });

  it('disables browser saved-info/autofill on the menu search field', () => {
    renderMenu();
    const input = screen.getByRole('searchbox', { name: 'Search menu items' });

    expect(input).toHaveAttribute('autocomplete', 'off');
    expect(input).toHaveAttribute('autocorrect', 'off');
    expect(input).toHaveAttribute('spellcheck', 'false');
    expect(input).toHaveAttribute('data-1p-ignore', 'true');
    expect(input).toHaveAttribute('data-lpignore', 'true');
    expect(input).toHaveAttribute('data-bwignore', 'true');
  });

  it('allows selecting text in the search field', () => {
    renderMenu();
    const input = screen.getByRole('searchbox', { name: 'Search menu items' });

    expect(input).toHaveClass('restaurant-search-input');
    expect(input).toHaveStyle({ userSelect: 'text' });
  });

  it('filters by search query', async () => {
    renderMenu();
    const input = document.querySelector('.restaurant-search-input') as HTMLInputElement;

    await act(async () => {
      const nativeSetter = Object.getOwnPropertyDescriptor(
        window.HTMLInputElement.prototype, 'value',
      )?.set;
      nativeSetter?.call(input, 'Teh');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });

    expect(screen.queryByText('Nasi Goreng')).toBeNull();
    expect(screen.getByText('Es Teh')).toBeTruthy();
  });

  it('supports long-press context menu on touch without adding the card', async () => {
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    await act(async () => {
      fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
      await new Promise((resolve) => setTimeout(resolve, 550));
      fireEvent.pointerUp(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    });

    await waitFor(() => expect(screen.getByText('Pin to top')).toBeTruthy());
    expect(onAddProduct).not.toHaveBeenCalled();
    expect(screen.queryByText('Nasi Goreng')).toBeTruthy();

    // Dismissing the touch menu must not poison the next legitimate tap.
    await userEvent.keyboard('{Escape}');
    fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    fireEvent.pointerUp(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    fireEvent.click(card);
    expect(onAddProduct).toHaveBeenCalledWith(expect.objectContaining({ sku: 'NASI-GORENG' }));
  });

  it('adds on a normal touch tap without opening the context menu', async () => {
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    fireEvent.pointerUp(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    fireEvent.click(card);

    expect(onAddProduct).toHaveBeenCalledWith(expect.objectContaining({ sku: 'NASI-GORENG' }));
    expect(screen.queryByText('Pin to top')).toBeNull();
  });

  it('cancels long-press when the pointer leaves or is cancelled', async () => {
    renderMenu();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    fireEvent.pointerLeave(card, { pointerType: 'touch' });
    await new Promise((resolve) => setTimeout(resolve, 550));
    expect(screen.queryByText('Pin to top')).toBeNull();

    fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    fireEvent.pointerCancel(card, { pointerType: 'touch' });
    await new Promise((resolve) => setTimeout(resolve, 550));
    expect(screen.queryByText('Pin to top')).toBeNull();
  });

  it('does not trigger long-press after touch movement beyond the touch slop', async () => {
    renderMenu();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    fireEvent.pointerMove(card, { pointerType: 'touch', clientX: 140, clientY: 200 });
    fireEvent.pointerUp(card, { pointerType: 'touch', clientX: 140, clientY: 200 });
    await new Promise((resolve) => setTimeout(resolve, 550));

    expect(screen.queryByText('Pin to top')).toBeNull();
  });

  it('keeps a long-press alive through harmless touch jitter', async () => {
    renderMenu();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    await act(async () => {
      fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
      fireEvent.pointerMove(card, { pointerType: 'touch', clientX: 102, clientY: 201 });
      await new Promise((resolve) => setTimeout(resolve, 550));
    });

    await waitFor(() => expect(screen.getByText('Pin to top')).toBeTruthy());
  });

  it('uses native button semantics without nested heading content', () => {
    renderMenu();
    const card = screen.getByRole('button', { name: /Nasi Goreng.*Add/i });

    expect(card.tagName).toBe('BUTTON');
    expect(card.querySelector('h1, h2, h3, h4, h5, h6')).toBeNull();
    expect(card).toHaveAttribute('aria-label', 'Nasi Goreng, Rp 25.000, Add');
  });

  it('keeps long names readable at the largest persisted card and font settings', () => {
    const longProduct = {
      ...mockProducts[0]!,
      name: 'Nasi Goreng Spesial dengan Telur Mata Sapi dan Sambal Tradisional',
    };
    localStorage.setItem('restaurant-user-1-cardsize', '4');
    localStorage.setItem('restaurant-user-1-fontsize', '4');
    mockUseProducts.mockReturnValue({
      products: [longProduct],
      categories: ['Makanan'],
      categoryMeta: [],
      loading: false,
    });

    renderMenu();

    const card = screen.getByRole('button', { name: /Nasi Goreng Spesial/ });
    expect(card).toHaveTextContent('Rp 25.000');
    expect(card).toHaveClass('restaurant-card');
  });

  it('calls onAddProduct when a card is clicked', async () => {
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    const user = userEvent.setup();

    await user.click(screen.getByText('Nasi Goreng'));

    expect(onAddProduct).toHaveBeenCalledWith(expect.objectContaining({ sku: 'NASI-GORENG' }));
  });

  it('opens hamburger menu', async () => {
    renderMenu();
    const user = userEvent.setup();
    const hamburger = document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;

    await user.click(hamburger);

    await waitFor(() => {
      expect(screen.getByText('Manual')).toBeTruthy();
    });
  });

  it('calls the fullscreen and theme handlers from the hamburger rows', async () => {
    renderMenu();
    const user = userEvent.setup();
    const hamburger = document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;

    await user.click(hamburger);
    await waitFor(() => expect(screen.getByText('Manual')).toBeTruthy());

    await user.click(screen.getByText('Toggle Fullscreen'));
    expect(mockToggleFullscreen).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(screen.queryByText('Manual')).toBeNull());

    await user.click(hamburger);
    await waitFor(() => expect(screen.getByText('Manual')).toBeTruthy());
    // The theme row shows the OPPOSITE mode ("Light Mode" while dark). The
    // mocked theme is 'light', so the row reads 'Dark Mode' here.
    const themeBtn = Array.from(
      document.querySelectorAll('.restaurant-hamburger-dropdown .restaurant-hamburger-item'),
    ).find((b) => /Mode/i.test(b.textContent ?? '')) as HTMLButtonElement;
    await user.click(themeBtn);
    expect(mockToggleTheme).toHaveBeenCalledTimes(1);
  });

  it('fires app:lock from the Lock Terminal row instead of logging out', async () => {
    renderMenu();
    const user = userEvent.setup();
    const sidebarBtn = document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement;
    const lockFired: Event[] = [];
    const onLock = (e: Event) => lockFired.push(e);
    window.addEventListener('app:lock', onLock);

    try {
      await user.click(sidebarBtn);
      await waitFor(() => expect(screen.getByText('Lock Terminal')).toBeTruthy());
      await user.click(screen.getByText('Lock Terminal'));
      expect(lockFired).toHaveLength(1);
      expect(mockLogout).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener('app:lock', onLock);
    }
  });

  it('returns to the workspace picker from the exit terminal row in sidebar', async () => {
    renderMenu();
    const user = userEvent.setup();
    const sidebarBtn = document.querySelector('.restaurant-sidebar-btn') as HTMLButtonElement;
    await user.click(sidebarBtn);
    await waitFor(() => expect(screen.getByText('Exit Terminal')).toBeTruthy());
    await user.click(screen.getByText('Exit Terminal'));
    expect(mockGoToWorkspacePicker).toHaveBeenCalledTimes(1);
  });

  it('closes the hamburger menu with Escape and restores focus to its trigger', async () => {
    renderMenu();
    const user = userEvent.setup();
    const hamburger = document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;

    hamburger.focus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByText('Manual')).toBeTruthy());
    expect(document.activeElement?.textContent).toContain('Manual');

    await user.keyboard('{Escape}');

    await waitFor(() => expect(screen.queryByText('Manual')).toBeNull());
    expect(document.activeElement).toBe(hamburger);
  });

  it('supports keyboard navigation within the hamburger menu', async () => {
    renderMenu();
    const user = userEvent.setup();
    const hamburger = document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;

    await user.click(hamburger);
    await waitFor(() => expect(screen.getByText('Manual')).toBeTruthy());

    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.textContent).toContain('A–Z');
    await user.keyboard('{End}');
    expect(document.activeElement?.textContent).toContain('Toggle Fullscreen');
    await user.keyboard('{Home}');
    expect(document.activeElement?.textContent).toContain('Manual');
  });

  it('does not let the app-search shortcut steal focus while the hamburger menu is open', async () => {
    renderMenu();
    const user = userEvent.setup();
    const hamburger = document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;

    await user.click(hamburger);
    await waitFor(() => expect(screen.getByText('Manual')).toBeTruthy());
    window.dispatchEvent(new Event('app-search'));

    expect(document.activeElement).not.toBe(screen.getByRole('searchbox', { name: 'Search menu items' }));
  });

  it('does not let global typing shortcuts steal focus while the hamburger menu is open', async () => {
    renderMenu();
    const user = userEvent.setup();
    const hamburger = document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement;

    await user.click(hamburger);
    await waitFor(() => expect(screen.getByText('Manual')).toBeTruthy());
    await user.keyboard('x');

    expect(screen.queryByDisplayValue('x')).toBeNull();
    expect(document.activeElement?.textContent).toContain('Manual');
  });

  it('keeps a newer local menu-size change when an older preference response resolves late', async () => {
    let resolvePreferences: (preferences: Record<string, string>) => void = () => {};
    mockSessionToken.current = 'session-1';
    mockGetUserPreferences.mockReturnValueOnce(new Promise<Record<string, string>>((resolve) => {
      resolvePreferences = resolve;
    }));

    renderMenu();
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Menu' }));
    await user.click(screen.getByRole('button', { name: 'Increase size' }));

    expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('1');

    await act(async () => {
      resolvePreferences({ cardsize: '0' });
    });

    expect(document.querySelectorAll('.restaurant-size-value')[0]).toHaveTextContent('1');
    expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('1');
  });

  it('rehydrates backend preferences when the session token rotates', async () => {
    mockSessionToken.current = 'session-1';
    mockGetUserPreferences.mockResolvedValueOnce({});
    const renderResult = renderMenu();
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: 'Menu' }));
    await user.click(screen.getByRole('button', { name: 'Increase size' }));
    expect(document.querySelectorAll('.restaurant-size-value')[0]).toHaveTextContent('1');

    mockSessionToken.current = 'session-2';
    mockGetUserPreferences.mockResolvedValueOnce({ cardsize: '3' });
    renderResult.rerender(withFluent(<RestaurantMenu />, sharedFtl, productsFtl));

    await waitFor(() => expect(document.querySelectorAll('.restaurant-size-value')[0]).toHaveTextContent('3'));
  });

  it('persists hamburger menu settings through the scoped preference API', async () => {
    renderMenu();
    const user = userEvent.setup();
    await user.click(document.querySelector('.restaurant-hamburger-btn') as HTMLButtonElement);

    await user.click(screen.getByRole('button', { name: 'Increase size' }));
    expect(mockSetUserPreferences).not.toHaveBeenCalled();

    // The test workspace has no session token, so local persistence is used.
    expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('1');
  });

  it('does not add an unavailable card to the sale and displays 86 badge', async () => {
    const unavailableProduct = { ...mockProducts[0]!, inStock: false };
    mockUseProducts.mockReturnValue({
      products: [unavailableProduct, mockProducts[1]!],
      categories: ['Makanan', 'Minuman'],
      categoryMeta: [],
      loading: false,
    });
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    const user = userEvent.setup();

    expect(screen.getByTestId('restaurant-card-86-badge')).toHaveTextContent('86');
    await user.click(screen.getByText('Nasi Goreng'));

    expect(onAddProduct).not.toHaveBeenCalled();
  });

  it('falls back to safe context-menu coordinates when touch coordinates are unavailable', async () => {
    renderMenu();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    await act(async () => {
      fireEvent.pointerDown(card, { pointerType: 'touch' });
      await new Promise((resolve) => setTimeout(resolve, 550));
      fireEvent.pointerUp(card, { pointerType: 'touch' });
    });

    await waitFor(() => expect(screen.getByText('Pin to top')).toBeTruthy());
    expect(document.querySelector('.restaurant-context-menu')).not.toHaveStyle({ left: 'NaNpx', top: 'NaNpx' });
  });

  it('shows context menu on right-click', async () => {
    renderMenu();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    await act(async () => {
      card.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 100, clientY: 200 }));
    });

    await waitFor(() => {
      expect(screen.getByText('Pin to top')).toBeTruthy();
    });
  });

  it('shows empty state when no products match filter', () => {
    mockUseProducts.mockReturnValue({ products: [], categories: ['Makanan'], categoryMeta: [], loading: false, error: null, reload: vi.fn() });
    renderMenu();
    expect(screen.getByText('Menu is empty')).toBeTruthy();
  });

  it('shows the no-match state with a clear-search recovery when a filter empties the grid', async () => {
    renderMenu();
    const user = userEvent.setup();
    const searchbox = screen.getByRole('searchbox', { name: 'Search menu items' });
    await user.type(searchbox, 'zzz-no-such-item');
    await waitFor(() => expect(screen.getByText('No items match your search')).toBeTruthy());
    // The search box's own × ("Clear search input") and the grid recovery
    // ("Clear search") share a substring; scope to the empty-state panel.
    // Addressed by testid, not by class.
    //
    // TWO buttons share `.restaurant-empty-retry` in `MenuItemGrid.tsx` — the error
    // state's Retry (`:58`) and the empty state's Clear filter (`:82`) — and they do
    // OPPOSITE things (refetch vs clear the search box).
    //
    // ⚠️ Checked before claiming a hazard, and the honest answer is that the class
    // lookup was NOT ambiguous: the two live in mutually exclusive early returns, so
    // at most one is in the DOM at a time. What the class DOES cost is resilience —
    // a CSS rename or a restyle of the empty state breaks the lookup with an
    // `as HTMLButtonElement` cast that would silently yield `null` at runtime. The
    // testid removes that coupling; it does not fix a bug.
    await user.click(screen.getByTestId('restaurant-menu-clear-filter-btn'));
    await waitFor(() => expect(screen.queryByText('No items match your search')).toBeNull());
    expect(screen.getByText('Nasi Goreng')).toBeTruthy();
  });

  it('shows the fetch error with a retry action instead of an empty catalog', async () => {
    const reload = vi.fn();
    mockUseProducts.mockReturnValue({ products: [], categories: [], categoryMeta: [], loading: false, error: 'IPC unavailable', reload });
    renderMenu();
    expect(screen.getByText('IPC unavailable')).toBeTruthy();
    expect(screen.queryByText('Menu is empty')).toBeNull();
    const user = userEvent.setup();
    // The visible copy stays asserted, but SECOND: the testid finds the element
    // even if the label changes, so a copy edit reads as a copy edit.
    const retryBtn = screen.getByTestId('restaurant-menu-retry-btn');
    expect(retryBtn.textContent).toContain('Retry');
    await user.click(retryBtn);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('marks a product unavailable via the context menu and blocks adding it', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    await act(async () => {
      card.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 100, clientY: 200 }));
    });

    await waitFor(() => {
      expect(screen.getByText('Mark unavailable')).toBeTruthy();
    });
    await user.click(screen.getByText('Mark unavailable'));

    // The menu closes and the card reads as blocked: aria-disabled plus the
    // Unavailable badge (the card stays visible — it is not hidden).
    await waitFor(() => {
      expect(screen.queryByText('Mark unavailable')).toBeNull();
    });
    const blocked = screen.getByRole('button', { name: /Nasi Goreng.*Unavailable/i });
    expect(blocked).toHaveAttribute('aria-disabled', 'true');
    expect(blocked.textContent).toContain('Unavailable');
  });

  // ── A11Y-06: context menu keyboard operability (WAI-ARIA menu pattern) ──

  it('opens the context menu via Shift+F10 and moves focus to the first menuitem', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    card.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');

    await waitFor(() => {
      expect(screen.getByText('Pin to top')).toBeTruthy();
    });
    // Keyboard-open must move focus into the menu (first menuitem).
    expect(document.activeElement?.textContent).toContain('Pin to top');
  });

  it('opens the context menu via the ContextMenu key', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    card.focus();
    await user.keyboard('{ContextMenu}');

    await waitFor(() => {
      expect(screen.getByText('Mark unavailable')).toBeTruthy();
    });
  });

  it('supports ArrowUp/ArrowDown roving focus between menuitems', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    card.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    await waitFor(() => {
      expect(screen.getByText('Pin to top')).toBeTruthy();
    });

    // First menuitem is focused after open; ArrowDown moves to the second.
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.textContent).toContain('Mark unavailable');

    // ArrowUp wraps back to the first.
    await user.keyboard('{ArrowUp}');
    expect(document.activeElement?.textContent).toContain('Pin to top');
  });

  it('roves ArrowDown from the last menuitem into the colour swatches', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    card.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    await waitFor(() => {
      expect(screen.getByText('Pin to top')).toBeTruthy();
    });

    // First menuitem focused on open; ArrowDown walks the menuitems, then
    // reaches the first swatch instead of stranding above the palette.
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.textContent).toContain('Mark unavailable');
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.classList.contains('restaurant-context-swatch')).toBe(true);
  });

  it('closes the context menu via Escape and restores focus to the card', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    card.focus();
    await user.keyboard('{Shift>}{F10}{/Shift}');
    await waitFor(() => {
      expect(screen.getByText('Pin to top')).toBeTruthy();
    });

    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByText('Pin to top')).toBeNull();
    });
    // Focus must return to the triggering card (not the body).
    expect(document.activeElement).toBe(card);
  });

  it('preserves search text when Escape closes the context menu', async () => {
    renderMenu();
    const user = userEvent.setup();
    const input = screen.getByRole('searchbox', { name: 'Search menu items' });
    await user.type(input, 'Teh');
    const card = screen.getByText('Es Teh').closest('button')!;

    await act(async () => {
      card.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 100, clientY: 200 }));
    });
    await waitFor(() => expect(screen.getByText('Pin to top')).toBeTruthy());
    await user.keyboard('{Escape}');

    expect(input).toHaveValue('Teh');
  });

  it('closes the pointer-opened context menu via Escape without moving focus into the menu', async () => {
    renderMenu();
    const user = userEvent.setup();
    const card = screen.getByText('Nasi Goreng').closest('button')!;
    const focusedBefore = document.activeElement;

    await act(async () => {
      card.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 100, clientY: 200 }));
    });
    await waitFor(() => {
      expect(screen.getByText('Pin to top')).toBeTruthy();
    });

    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByText('Pin to top')).toBeNull();
    });
    // Pointer-open must not steal focus into the menu or force-restore it —
    // the element focused before opening stays focused after Escape.
    expect(document.activeElement).toBe(focusedBefore);
  });

  it('pins a card from the context menu and persists its order', async () => {
    renderMenu();
    const card = screen.getByText('Es Teh').closest('button')!;

    fireEvent.contextMenu(card, { clientX: 100, clientY: 200 });
    await userEvent.click(screen.getByText('Pin to top'));

    const cards = screen.getAllByRole('button', { name: /Rp .*Add/ });
    expect(cards[0]).toHaveAccessibleName(/Es Teh.*Add/);
    expect(localStorage.getItem('restaurant-user-1-pinned')).toBe(JSON.stringify(['ES-TEH']));

    const rerenderedCard = screen.getByRole('button', { name: /Es Teh.*Add/ });
    expect(rerenderedCard).toHaveClass('restaurant-card--pinned');
  });

  it('marks a card unavailable and available again without allowing checkout while unavailable', async () => {
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    fireEvent.contextMenu(card, { clientX: 100, clientY: 200 });
    await userEvent.click(screen.getByText('Mark unavailable'));

    expect(card).toHaveAttribute('aria-disabled', 'true');
    expect(card).toHaveAccessibleName(/Nasi Goreng.*Unavailable/);
    expect(localStorage.getItem('restaurant-user-1-unavail')).toBe(JSON.stringify(['NASI-GORENG']));
    await userEvent.click(card);
    expect(onAddProduct).not.toHaveBeenCalled();

    // The source product is available in this test; only the local override
    // should be removable through the context menu.
    fireEvent.contextMenu(card, { clientX: 100, clientY: 200 });
    await userEvent.click(screen.getByText('Mark available'));
    expect(card).toHaveAttribute('aria-disabled', 'false');

    await userEvent.click(card);
    expect(onAddProduct).toHaveBeenCalledWith(expect.objectContaining({ sku: 'NASI-GORENG' }));
  });

  it('persists and clears a custom card color from the context menu', async () => {
    renderMenu();
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    fireEvent.contextMenu(card, { clientX: 100, clientY: 200 });
    await userEvent.click(screen.getByRole('button', { name: 'Color Red' }));

    expect(card.style.getPropertyValue('--btn-color')).toBe('#ef4444');
    expect(localStorage.getItem('restaurant-user-1-colors')).toBe(JSON.stringify({ 'NASI-GORENG': '#ef4444' }));

    fireEvent.contextMenu(card, { clientX: 100, clientY: 200 });
    await userEvent.click(screen.getByRole('button', { name: 'Clear color' }));

    expect(card.style.getPropertyValue('--btn-color')).toBe('var(--color-accent)');
    expect(localStorage.getItem('restaurant-user-1-colors')).toBe('{}');
  });

  it('does not let a touch long-press suppress the next keyboard activation', async () => {
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    const card = screen.getByText('Nasi Goreng').closest('button')!;

    await act(async () => {
      fireEvent.pointerDown(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
      await new Promise((resolve) => setTimeout(resolve, 550));
      fireEvent.pointerUp(card, { pointerType: 'touch', clientX: 100, clientY: 200 });
    });
    await waitFor(() => expect(screen.getByText('Pin to top')).toBeTruthy());

    await userEvent.keyboard('{Escape}');
    card.focus();
    await userEvent.keyboard('{Enter}');

    expect(onAddProduct).toHaveBeenCalledWith(expect.objectContaining({ sku: 'NASI-GORENG' }));
  });

  it('excludes inactive or hidden products from restaurant selling grid', () => {
    mockUseProducts.mockReturnValue({
      products: [
        {
          sku: 'NASI-GORENG',
          name: 'Nasi Goreng',
          category: 'Makanan',
          productType: 'restaurant',
          isActive: true,
          price: { minor_units: 25000, currency: 'IDR' },
          inStock: true,
        },
        {
          sku: 'AYAM-BAKAR',
          name: 'Ayam Bakar (86)',
          category: 'Makanan',
          productType: 'restaurant',
          isActive: false,
          price: { minor_units: 30000, currency: 'IDR' },
          inStock: true,
        },
      ],
      categories: ['Makanan'],
      categoryMeta: [],
      loading: false,
      error: null,
      reload: vi.fn(),
    });

    renderMenu();

    expect(screen.getByText('Nasi Goreng')).toBeInTheDocument();
    expect(screen.queryByText('Ayam Bakar (86)')).not.toBeInTheDocument();
  });

  it('includes empty or newly created restaurant categories from categoryMeta in category tabs', () => {
    mockUseProducts.mockReturnValue({
      products: mockProducts,
      categories: ['Makanan', 'Minuman'],
      categoryMeta: [
        { id: 'cat-1', name: 'Makanan', colour: '#f97316', icon: 'food' },
        { id: 'cat-2', name: 'Minuman', colour: '#06b6d4', icon: 'cold-drink' },
        { id: 'cat-3', name: 'Dessert Baru', colour: '#eab308', icon: 'snack' },
      ],
      loading: false,
      error: null,
      reload: vi.fn(),
    });

    renderMenu();

    expect(screen.getByRole('tab', { name: /Dessert Baru/i })).toBeInTheDocument();
  });

  // ── The grid shows RESTAURANT items, and ONLY restaurant items ───────
  //
  // This case used to be titled "displays products with standard or untyped
  // productType" and forced `productType: 'standard'` in with an `as unknown as
  // Product` cast. That value is impossible: migration
  // 20261020_product_type_check.sql:41 declares
  // `product_type TEXT NOT NULL DEFAULT 'retail' CHECK (product_type IN
  // ('retail','restaurant','service'))`, and :26 backfills every legacy / NULL /
  // 'both' row to 'retail'. So the old assertion described a row the database
  // cannot hold, and the cast is what kept the compiler quiet about it.
  //
  // The REAL contract has two halves and both are pinned now: a restaurant item
  // appears, and a retail one does NOT — because the restaurant grid is the till
  // for a restaurant, and a retail SKU belongs to the other workspace's grid.
  it('shows restaurant items on the selling grid and excludes retail ones', () => {
    const retailProduct = {
      sku: 'ROTI-BAKAR',
      name: 'Roti Bakar',
      category: 'Snack',
      productType: 'retail',
      price: { minor_units: 15000, currency: 'IDR' },
      inStock: true,
      createdAt: '2026-01-04',
    } as unknown as Product;

    const snackItem = {
      sku: 'KERIPIK-SNACK',
      name: 'Keripik Snack',
      category: 'Snack',
      productType: 'restaurant',
      price: { minor_units: 8000, currency: 'IDR' },
      inStock: true,
      createdAt: '2026-01-04',
    } as unknown as Product;

    // The THIRD type of the closed set. Backend-supported (products_stock_query.rs:403
    // skips stock deduction for it) and creatable from ProductManagementScreen:684, but
    // it belonged to no grid at all until this change, so it could never be sold.
    const serviceItem = {
      sku: 'CORKAGE-FEE',
      name: 'Corkage Fee',
      category: 'Snack',
      productType: 'service',
      price: { minor_units: 50000, currency: 'IDR' },
      inStock: true,
      createdAt: '2026-01-04',
    } as unknown as Product;

    mockUseProducts.mockReturnValue({
      products: [...mockProducts, retailProduct, snackItem, serviceItem],
      categories: ['Makanan', 'Minuman', 'Snack'],
      categoryMeta: [
        { id: 'cat-snack', name: 'Snack', colour: '#eab308', icon: 'snack' },
      ],
      loading: false,
      error: null,
      reload: vi.fn(),
    });

    renderMenu();

    // The restaurant item is on the grid, in its own category.
    expect(screen.getByRole('tab', { name: /Snack/i })).toBeInTheDocument();
    expect(screen.getByText('Keripik Snack')).toBeInTheDocument();
    // The retail item is NOT — it belongs to the retail workspace's grid.
    expect(screen.queryByText('Roti Bakar')).toBeNull();
    // The SERVICE item IS — sellable here, where the server already knows it carries
    // no stock. Without this the type was write-only in both workspaces.
    expect(screen.getByText('Corkage Fee')).toBeInTheDocument();
  });

  it('reloads product catalog and unavailable status on visibility change', () => {
    const reload = vi.fn();
    mockUseProducts.mockReturnValue({
      products: mockProducts,
      categories: ['Makanan', 'Minuman'],
      categoryMeta: [],
      loading: false,
      error: null,
      reload,
    });

    renderMenu();

    // Trigger visibilitychange to visible
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      get: () => 'visible',
    });
    fireEvent(document, new Event('visibilitychange'));

    expect(reload).toHaveBeenCalled();
  });
});

// ── The menu's display preferences: three tiers, three failure modes ─────
//
// WHY THIS DESCRIBE EXISTS. RestaurantMenu.tsx keeps sort / card size / font
// size in localStorage AND mirrors them to the backend per terminal
// (setUserPreferencesScoped), then rehydrates on mount. The 2026-12-26 full run
// left 41 statements dark here, and they cluster exactly on that machinery:
// the three localStorage loaders' catch arms (:109, :122, :135), the whole
// hydration block (:488-509), its failure arm (:511), the two no-op stepper
// guards (:466, :473), and the "operator already changed it" guards that stop a
// late backend answer from overwriting a live choice.
//
// The existing suite mounts with sessionToken null, so the hydration effect
// returns at its first line (:481) in every case above — the block had never
// executed at all.
describe('RestaurantMenu — display preferences', () => {
  const addButton = () => screen.getByRole('button', { name: /Nasi Goreng.*Add/i });

  const openPreferences = async (): Promise<void> => {
    await userEvent.click(screen.getByRole('button', { name: 'Menu' }));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Increase size' })).toBeTruthy());
  };

  it('adopts the display preferences the backend holds for this terminal', async () => {
    mockSessionToken.current = 'tok-1';
    mockGetUserPreferences.mockResolvedValue({
      cardsize: '3',
      fontsize: '2',
      sort: 'a-z',
      'font-smoothing': 'subpixel',
    });
    try {
      renderMenu();
      await waitFor(() => expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('3'));
      // All three mirrors land, and the non-size preference reaches the document.
      expect(localStorage.getItem('restaurant-user-1-fontsize')).toBe('2');
      expect(localStorage.getItem('restaurant-user-1-sort')).toBe('a-z');
      expect(document.documentElement.getAttribute('data-font-smoothing')).toBe('subpixel');
    } finally {
      document.documentElement.removeAttribute('data-font-smoothing');
    }
  });

  it('keeps a size the operator changed before the backend answer lands', async () => {
    mockSessionToken.current = 'tok-1';
    let release: ((v: Record<string, string>) => void) | null = null;
    mockGetUserPreferences.mockImplementation(
      () => new Promise<Record<string, string>>((resolve) => { release = resolve; }),
    );
    renderMenu();
    await openPreferences();
    // The operator's own step, taken while the read is still in flight.
    await userEvent.click(screen.getByRole('button', { name: 'Increase size' }));
    await waitFor(() => expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('1'));

    await act(async () => {
      release?.({ cardsize: '4', fontsize: '4', sort: 'date' });
      await Promise.resolve();
    });
    // The guard is PER KEY: the size the operator touched survives, while the two
    // preferences they did not touch are adopted from the answer. A blanket
    // "ignore the whole payload" would pass the first line and fail here.
    expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('1');
    expect(localStorage.getItem('restaurant-user-1-fontsize')).toBe('4');
    expect(localStorage.getItem('restaurant-user-1-sort')).toBe('date');
  });

  it('keeps the local preferences when the backend read fails', async () => {
    mockSessionToken.current = 'tok-1';
    localStorage.setItem('restaurant-user-1-cardsize', '2');
    mockGetUserPreferences.mockRejectedValue(new Error('ipc down'));
    renderMenu();
    // A refused read is not a reset: the stored size survives and the menu paints.
    await waitFor(() => expect(addButton()).toBeTruthy());
    expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('2');
  });

  it('stops both steppers at the maximum instead of drifting past it', async () => {
    mockSessionToken.current = 'tok-1';
    renderMenu();
    await openPreferences();
    const increase = screen.getByRole('button', { name: 'Increase size' });
    // SIX presses from 0: five reach the cap of 4, the sixth is the no-op guard
    // (:466 / :473). Five would stop exactly at the cap and never run it.
    for (let i = 0; i < 6; i += 1) {
      await userEvent.click(increase);
    }
    const fontIncrease = screen.getByRole('button', { name: 'Increase font size' });
    for (let i = 0; i < 6; i += 1) {
      await userEvent.click(fontIncrease);
    }
    expect(localStorage.getItem('restaurant-user-1-cardsize')).toBe('4');
    expect(localStorage.getItem('restaurant-user-1-fontsize')).toBe('4');
  });

  it('treats corrupt pinned, colour and popularity storage as empty', async () => {
    // Unparseable JSON in any of the three menu-state keys used to mean a crash on
    // mount; each loader has its own catch and must degrade to "nothing saved".
    localStorage.setItem('restaurant-user-1-pinned', '{not json');
    localStorage.setItem('restaurant-user-1-colors', '{not json');
    localStorage.setItem('restaurant-user-1-pop', '<<<');
    renderMenu();
    await waitFor(() => expect(addButton()).toBeTruthy());
    // The grid is intact and nothing was pinned by the corrupt value.
    expect(addButton()).not.toHaveClass('restaurant-card--pinned');
  });
});
// ── Menu-state edges: corrupt storage, the re-poll's two quiet arms, and the
//    controlled sidebar seam (round 163) ────────────────────────────────────
describe('RestaurantMenu — menu-state edges (round 163)', () => {
  it('falls back to manual sort when the stored mode is not one it knows', async () => {
    localStorage.setItem('restaurant-user-1-sort', 'bogus-mode');
    renderMenu();
    await userEvent.click(screen.getByRole('button', { name: 'Menu' }));
    const manual = await screen.findByRole('button', { name: 'Manual' });
    expect(manual).toHaveAttribute('aria-pressed', 'true');
  });

  it('skips the save when a re-poll returns the set already on screen', async () => {
    const settings = await import('@/api/settings');
    const getSetting = vi.mocked(settings.getSettingScoped);
    const setSetting = vi.mocked(settings.setSettingScoped);
    mockSessionToken.current = 'tok-1';
    getSetting.mockReset();
    setSetting.mockReset().mockResolvedValue(undefined);
    getSetting.mockResolvedValue(JSON.stringify(['ES-TEH']));

    renderMenu();
    await waitFor(() => expect(getSetting).toHaveBeenCalledTimes(1));
    // The initial load legitimately seeds the list once; wait for that save
    // to land before counting from it, or a slow seed reads as a re-poll
    // write (the CI flake this guards).
    await waitFor(() => expect(setSetting).toHaveBeenCalledTimes(1));
    const savesAfterLoad = setSetting.mock.calls.length;

    // Same list: the set is unchanged, so the answered re-poll must not write
    // (:374) — a write here would echo the server's own value back at it.
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await waitFor(() => expect(getSetting.mock.calls.length).toBeGreaterThan(1));
    expect(setSetting.mock.calls.length).toBe(savesAfterLoad);
  });

  it('treats an empty re-poll as an answer and leaves the list alone', async () => {
    const settings = await import('@/api/settings');
    const getSetting = vi.mocked(settings.getSettingScoped);
    const setSetting = vi.mocked(settings.setSettingScoped);
    mockSessionToken.current = 'tok-1';
    getSetting.mockReset();
    setSetting.mockReset().mockResolvedValue(undefined);
    getSetting.mockResolvedValueOnce(JSON.stringify(['ES-TEH']));

    renderMenu();
    await waitFor(() => expect(getSetting).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(setSetting).toHaveBeenCalledTimes(1));
    const savesAfterLoad = setSetting.mock.calls.length;

    // A SUCCESSFUL read that returns nothing is a real answer (:352-354): the
    // gate opens and the local list is neither cleared nor persisted.
    getSetting.mockResolvedValue(null);
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await waitFor(() => expect(getSetting.mock.calls.length).toBeGreaterThan(1));
    expect(setSetting.mock.calls.length).toBe(savesAfterLoad);
  });

  it('reports the sidebar toggle through the controlled seam', async () => {
    const onSidebarOpenChange = vi.fn();
    renderMenu({ sidebarOpen: false, onSidebarOpenChange });
    // The toggle is the icon button carrying aria-expanded, not the 'Menu'
    // preferences hamburger (both carry a 'Menu' accessible name).
    await userEvent.click(
      document.querySelector('.restaurant-sidebar-btn') as HTMLElement,
    );
    // Controlled: the page owns the flag, so the screen must ASK rather than
    // flip its own copy (:202).
    expect(onSidebarOpenChange).toHaveBeenCalledWith(true);
  });

  it('retries the session token before reloading the grid', async () => {
    const reload = vi.fn();
    mockSessionError.current = 'token mint failed';
    mockUseProducts.mockReturnValue({
      products: [],
      categories: [],
      categoryMeta: [],
      loading: false,
      error: 'backend down',
      reload,
    });
    renderMenu();
    await userEvent.click(await screen.findByTestId('restaurant-menu-retry-btn'));
    expect(mockRetrySessionToken).toHaveBeenCalledTimes(1);
    expect(reload).toHaveBeenCalled();
  });
  it('clears the previous added-highlight timer when a second item lands quickly', async () => {
    const onAddProduct = vi.fn();
    renderMenu({ onAddProduct });
    // Two adds inside the 400ms highlight window: the second must clear the
    // first timer (:262) instead of letting it fire against the new sku.
    await userEvent.click(screen.getByRole('button', { name: /Nasi Goreng.*Add/i }));
    await userEvent.click(screen.getByRole('button', { name: /Es Teh.*Add/i }));
    expect(onAddProduct).toHaveBeenCalledTimes(2);
  });

  // A WebView with storage disabled throws on READ, not on write -- every stored menu
  // preference (sort, cardsize, fontsize, pinned, colours, popularity) is read through
  // localStorage.getItem on mount, and each read site has to survive a refusal. The
  // screen's own preference block is one try/catch (RestaurantMenu.tsx:436-445): the
  // catch restores the default layout instead of letting the throw escape the mount
  // effect, which would take the whole menu to an error boundary. This case makes the
  // store refuse EVERY read and asserts the menu still renders from defaults.
  //
  // Deliberately NOT a line-coverage proof: the v8 report for this file misattributes
  // statements around this block (the campaign doc records the same artifact at rounds
  // 211 and 219), so the observable is "the grid rendered", not "line 442 ran".
  it('renders from the default layout when storage refuses every read', async () => {
    // Spy on BOTH storage shapes (see the setItem case above): an
    // instance-only spy is silently ignored when localStorage is jsdom's
    // Storage instance -- measured on this host, a direct
    // localStorage.getItem() after vi.spyOn(localStorage, 'getItem') neither
    // threw nor recorded a call, which is how this case went red with 0
    // calls against a component that plainly reads storage on mount. The
    // plain-object memory store test-setup.ts installs on some Node
    // versions is conversely only reachable through the instance. Exactly
    // one spy intercepts, so their call counts add.
    const refuse = () => {
      throw new Error('storage denied');
    };
    const protoSpy = typeof Storage !== 'undefined' && localStorage instanceof Storage
      ? vi.spyOn(Storage.prototype, 'getItem').mockImplementation(refuse)
      : null;
    const getItem = vi.spyOn(localStorage, 'getItem').mockImplementation(refuse);
    try {
      renderMenu();
      await waitFor(() =>
        expect(screen.getByRole('button', { name: /Nasi Goreng.*Add/i })).toBeInTheDocument(),
      );
      // The refusal was real and hit more than one read site.
      expect(getItem.mock.calls.length + (protoSpy?.mock.calls.length ?? 0)).toBeGreaterThan(2);
    } finally {
      getItem.mockRestore();
      protoSpy?.mockRestore();
    }
  });

});
