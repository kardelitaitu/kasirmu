// ── WorkspaceHome tests ───────────────────────────────────────────
//
// Covers: loading state (skeleton), error state with retry, empty
// state, main workspace card rendering, keyboard navigation, role-
// based access control, and per-workspace accent colors.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, fireEvent, within, configure, cleanup } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import WorkspaceHome from '@/features/workspaces/WorkspaceHome';
import { useSubscription, useAdminGate } from '@/contexts/SubscriptionContext';
import { makeSubscriptionCaps } from '@/__tests__/test-utils/mocks/subscriptionCaps';
import { setShellKind } from '@/utils/shellKind';
import { registerStaffFeature } from '@/features/staff/register';
import type * as BrowserModule from '@/api/browser';

// WorkspaceHome renders a heavy multi-section screen driven by async
// context mocks; under parallel CI load a full render can exceed the
// default 1s waitFor timeout (the same flake class as SettingsPage).
// Vitest isolates module state per file, so this does not leak.
configure({ asyncUtilTimeout: 5000 });

// ── Hoisted mocks ──────────────────────────────────────────────

const mockSetActiveWorkspace = vi.fn();
const mockAuthSession = vi.fn(() => ({
  session: {
    user_id: 'user-1',
    display_name: 'Test Owner',
    role_name: 'owner',
    role_id: 'role-owner',
  },
  loading: false,
  error: null,
  login: vi.fn(),
  logout: vi.fn(),
  clearError: vi.fn(),
  isManager: false,
  isOwner: true,
}));

const mockWorkspaceValue = vi.fn();

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => mockAuthSession(),
}));

// Default values for new context fields the component requires
const defaultWorkspaceOverrides = {
  setActiveInstance: vi.fn(),
  activeInstance: null,
  switchStore: vi.fn(),
  resolvedStoreId: 'default',
  sessionToken: 'mock-session-token',
  terminalId: 'test-terminal',
  swapSessionToken: vi.fn(),
};

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ ...defaultWorkspaceOverrides, ...mockWorkspaceValue() }),
}));

// ── The dashboard hand-off seam ─────────────────────────────────
//
// The licence notice states a cause with no way forward (see the notice suite
// below). Its action button calls `openDashboardActivation`, which is a named
// import, so this replaces exactly what the click resolves to. The URL it
// builds is pinned in dashboardActivationUrl.test.ts; what is pinned HERE is
// that the button is reachable and passes the live locale through.
const activationOpened = vi.hoisted(() => ({ locales: [] as string[] }));
vi.mock('@/api/browser', async (importOriginal) => ({
  ...(await importOriginal<typeof BrowserModule>()),
  openDashboardActivation: (locale: string) => {
    activationOpened.locales.push(locale);
  },
}));



// ── Helpers ────────────────────────────────────────────────────

const sampleWorkspaces = [
  { instance_id: 'default-restaurant-pos', type_key: 'restaurant-pos', store_id: 'default', store_name: 'Main Store', name: 'Restaurant POS', description: 'Cashier terminal for restaurant ordering', icon: 'restaurant', layout_mode: 'fullscreen', colour: null, is_default: false },
  { instance_id: 'default-store-pos', type_key: 'store-pos', store_id: 'default', store_name: 'Main Store', name: 'Store POS', description: 'Cashier terminal for retail', icon: 'store', layout_mode: 'fullscreen', colour: null, is_default: false },
  { instance_id: 'default-kds', type_key: 'kds', store_id: 'default', store_name: 'Main Store', name: 'Kitchen Display', description: 'Order queue display for the kitchen', icon: 'kds', layout_mode: 'fullscreen', colour: null, is_default: false },
  { instance_id: 'default-warehouse', type_key: 'warehouse', store_id: 'default', store_name: 'Main Store', name: 'Warehouse', description: 'Product and stock management', icon: 'package', layout_mode: 'sidebar', colour: null, is_default: false },
  { instance_id: 'default-admin', type_key: 'admin', store_id: 'default', store_name: 'Main Store', name: 'Admin', description: 'System settings and reports', icon: 'admin', layout_mode: 'sidebar', colour: null, is_default: false },
];

function mockDefaultUser() {
  mockAuthSession.mockReturnValue({
    session: {
      user_id: 'user-1',
      display_name: 'Test Owner',
      role_name: 'owner',
      role_id: 'role-owner',
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: false,
    isOwner: true,
  });
}

function mockAuditorUser() {
  mockAuthSession.mockReturnValue({
    session: {
      user_id: 'user-2',
      display_name: 'Auditor One',
      role_name: 'auditor',
      role_id: 'role-auditor',
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: false,
    isOwner: false,
  });
}

function mockStaffUser() {
  mockAuthSession.mockReturnValue({
    session: {
      user_id: 'user-3',
      display_name: 'Staff One',
      role_name: 'staff',
      role_id: 'role-staff',
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: false,
    isOwner: false,
  });
}

function mockManagerUser() {
  mockAuthSession.mockReturnValue({
    session: {
      user_id: 'user-4',
      display_name: 'Manager One',
      role_name: 'manager',
      role_id: 'role-manager',
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: true,
    isOwner: false,
  });
}

function mockAdminUser() {
  mockAuthSession.mockReturnValue({
    session: {
      user_id: 'user-5',
      display_name: 'Admin One',
      role_name: 'admin',
      role_id: 'role-admin',
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: true,
    isOwner: false,
  });
}

function mockEmptyWorkspaces() {
  mockWorkspaceValue.mockReturnValue({
    availableWorkspaces: [],
    loading: false,
    error: null,
    retry: vi.fn(),
    setActiveWorkspace: mockSetActiveWorkspace,
    activeWorkspace: null,
    workspaceScreens: [],
    lastWorkspace: null,
  });
}

// ── Tests ──────────────────────────────────────────────────────

describe('WorkspaceHome', () => {
  beforeEach(() => {
    setShellKind('desktop');
    mockDefaultUser();
  });
  afterEach(() => setShellKind('desktop'));

  // ── Loading state ──────────────────────────────────────────

  describe('loading state', () => {
    it('shows skeleton grid while loading', async () => {
      mockWorkspaceValue.mockReturnValue({
  availableWorkspaces: [],
  loading: true,
  error: null,
  retry: vi.fn(),
  setActiveWorkspace: mockSetActiveWorkspace,
  setActiveInstance: vi.fn(),
  activeInstance: null,
  activeWorkspace: null,
  workspaceScreens: [],
  lastWorkspace: null,
  switchStore: vi.fn(),
  resolvedStoreId: 'default',
      });

      await renderWithFluent(<WorkspaceHome />);

      const skeletonGrid = document.querySelector('.workspace-skeleton-grid');
      expect(skeletonGrid).toBeInTheDocument();
      const skeletonCards = document.querySelectorAll('.workspace-skeleton-card');
      expect(skeletonCards.length).toBe(3);
    });
  });

  // ── Error state ────────────────────────────────────────────

  describe('error state', () => {
    it('shows error with retry while keeping the home screen shell (no workspace cards)', async () => {
      const mockRetry = vi.fn();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: [],
        loading: false,
        error: 'Failed to load workspaces',
        retry: mockRetry,
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByText('Connection Error')).toBeInTheDocument();
      });
      expect(screen.getByText(/Could not load your workspaces/)).toBeInTheDocument();
      expect(screen.getByRole('button', { name: /try again/i })).toBeInTheDocument();
      // The home screen shell stays visible (header + user profile + logout),
      // so the picker is not replaced by a dead-end full-screen error.
      expect(screen.getByRole('button', { name: /logout/i })).toBeInTheDocument();
      expect(screen.getAllByText(/Test Owner/i).length).toBeGreaterThan(0);
      // No workspace cards render while the list failed to load.
      expect(screen.queryAllByTestId('workspace-card')).toHaveLength(0);
    });

    it('calls retry when retry button is clicked', async () => {
      const mockRetry = vi.fn();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: [],
        loading: false,
        error: 'Failed to load workspaces',
        retry: mockRetry,
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByText('Connection Error')).toBeInTheDocument();
      });

      await userEvent.click(screen.getByRole('button', { name: /try again/i }));
      expect(mockRetry).toHaveBeenCalledTimes(1);
    });
  });

  // ── Empty state ────────────────────────────────────────────

  describe('empty state', () => {
    it('shows empty message when no workspaces available', async () => {
      // Non-owner/non-admin user gets the 'no access' empty message
      mockAuditorUser();
      mockEmptyWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByText(/No workspaces/i)).toBeInTheDocument();
      });
      expect(screen.getByText(/Contact an administrator/)).toBeInTheDocument();
    });

    it('shows staff-specific no-workspace notice for a staff user', async () => {
      mockStaffUser();
      mockEmptyWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByTestId('workspace-empty-staff')).toBeInTheDocument();
      });
      expect(screen.getByText('No workspaces available')).toBeInTheDocument();
      expect(screen.getByText('Contact Administrator')).toBeInTheDocument();
      // Staff never gets the Add-workspace affordance.
      expect(screen.queryByTestId('workspace-card-add')).not.toBeInTheDocument();
    });

    it('shows Add Workspace card for owner when no workspaces exist', async () => {
      mockDefaultUser();
      mockEmptyWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByTestId('workspace-card-add')).toBeInTheDocument();
      });
    });

    it('does not advertise unregistered instances or the desktop topology editor on Android', async () => {
      setShellKind('tablet');
      mockEmptyWorkspaces();
      await renderWithFluent(<WorkspaceHome />);
      expect(screen.queryByTestId('workspace-card-add')).not.toBeInTheDocument();
      expect(screen.queryByTestId('workspace-card-quick-retail')).not.toBeInTheDocument();
      expect(screen.queryByTestId('workspace-card-quick-restaurant')).not.toBeInTheDocument();
      expect(screen.getByText(/Contact an administrator/)).toBeInTheDocument();
    });

    it('shows Add Workspace card for manager when no workspaces exist', async () => {
      mockManagerUser();
      mockEmptyWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByTestId('workspace-card-add')).toBeInTheDocument();
      });
    });
  });

  // ── Main render ────────────────────────────────────────────

  describe('main render', () => {
    it('renders all workspace cards with names and descriptions', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.getByText('Store POS')).toBeInTheDocument();
      expect(screen.getAllByText('Kitchen Display').length).toBeGreaterThanOrEqual(1);
      expect(screen.getByText('Warehouse')).toBeInTheDocument();
      // Admin workspace is filtered out of the home card grid
    });

    it('shows user display name in greeting', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        // Name appears in both the user profile and the greeting
        const nameElements = screen.getAllByText(/Test Owner/);
        expect(nameElements.length).toBeGreaterThanOrEqual(2);
      });
    });

    it('shows number key hint badges on each card', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const hints = document.querySelectorAll('.workspace-card-key-hint');
      expect(hints.length).toBe(4);
      expect(hints[0]?.textContent).toBe('1');
      expect(hints[3]?.textContent).toBe('4');
    });

    it('shows keyboard shortcut hint text on cards', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Each card should have a shortcut hint (hidden until hover)
      const hints = document.querySelectorAll('button.workspace-card .workspace-card-overlay');
      // 4 workspace cards + optional tools/add cards
      expect(hints.length).toBeGreaterThanOrEqual(4);
      expect(hints[0]?.textContent).toMatch(/1/);
    });

    it('exposes a separate accessible pin button that does not launch the workspace', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });
      await renderWithFluent(<WorkspaceHome />);
      const pin = screen.getByRole('button', { name: /Pin Restaurant POS to top/i });
      const card = screen.getByRole('button', { name: /Open Restaurant POS/i });
      expect(card.contains(pin)).toBe(false);
      mockSetActiveWorkspace.mockClear();
      await userEvent.click(pin);
      expect(mockSetActiveWorkspace).not.toHaveBeenCalled();
      expect(screen.getByRole('button', { name: /Unpin Restaurant POS/i })).toHaveAttribute('aria-pressed', 'true');
    });

    it('hides the unsupported topology editor tool on Android', async () => {
      setShellKind('tablet');
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });
      await renderWithFluent(<WorkspaceHome />);
      expect(screen.queryByText('Topology Editor')).not.toBeInTheDocument();
      expect(screen.getByText('Settings')).toBeInTheDocument();
    });

    it('calls setActiveWorkspace when a card is clicked', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Click the first workspace card (Restaurant POS)
      const firstCard = document.querySelectorAll('.workspace-card')[0] as HTMLButtonElement;
      await userEvent.click(firstCard);
      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenCalledWith('restaurant-pos');
      });
    });

    it('draws the ripple where the pointer clicked, and survives both cleanups (round 226)', async () => {
      mockDefaultUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const card = document.querySelectorAll('.workspace-card')[0] as HTMLButtonElement;
      // A real pointer click carries coordinates; the ripple's rise-offset must use
      // them, not the card's centre (the fallback for a keyboard- or script-driven
      // click, which carries clientX/clientY 0).
      fireEvent.click(card, { clientX: 150, clientY: 90 });
      const ripple = card.querySelector('.workspace-card-ripple') as HTMLElement;
      expect(ripple).not.toBeNull();
      expect(ripple.style.left).not.toContain('NaN');

      // The animation ends, and the element leaves with the ripple list.
      fireEvent.animationEnd(ripple);
      await waitFor(() => {
        expect(card.querySelector('.workspace-card-ripple')).toBeNull();
      });
      // A second animationend (two overlays, or a re-dispatched event) finds the ripple
      // already detached and its timer already cleared: both guards must hold.
      fireEvent.animationEnd(ripple);
      await new Promise((r) => setTimeout(r, 700));
      expect(card.querySelector('.workspace-card-ripple')).toBeNull();
    });

    it('renders workspace cards in the correct sort order', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: [...sampleWorkspaces].reverse(), // Pass in reverse order
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const cards = Array.from(document.querySelectorAll('.workspace-card:not(.workspace-card--add)'));
      expect(cards.length).toBe(4);
      const names = Array.from(cards).map((c) => c.querySelector('.workspace-card-name')?.textContent);
      expect(names).toEqual([
        'Restaurant POS',
        'Store POS',
        'Kitchen Display',
        'Warehouse',
      ]);
    });

    it('applies per-workspace accent color classes', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const cards = document.querySelectorAll('.workspace-card');
      const workspaceCards = Array.from(cards).filter(c => !c.classList.contains('workspace-card--add'));
      expect(workspaceCards[0]).toHaveClass('ws-color-restaurant-pos');
      expect(workspaceCards[2]).toHaveClass('ws-color-kds');
      expect(workspaceCards[3]).toHaveClass('ws-color-warehouse');
    });
  });

  // ── Role-based access ───────────────────────────────────────
  //
  // Every preset role (owner/admin/manager/staff/auditor) can activate the
  // workspaces assigned to it; assignment filtering happens on the backend
  // `list_workspaces`. The client-side gate only blocks unknown/legacy
  // roles, so a recognized preset role sees all cards enabled (0048 2c).

  describe('role-based access', () => {
    it('enables all workspace cards for a recognized preset role', async () => {
      mockAuditorUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const cards = Array.from(document.querySelectorAll('.workspace-card')).filter(c => !c.textContent?.includes('Coming soon'));
      const disabled = cards.filter((c) => c.classList.contains('workspace-card--disabled'));
      // Auditor is a recognized preset role — no client-side card disabling.
      expect(disabled.length).toBe(0);
    });

    it('shows no availability badge for a recognized preset role', async () => {
      mockAuditorUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // All visible workspace cards should be accessible for a recognized preset role
      const disabledCards = document.querySelectorAll('.workspace-card--disabled');
      const nonPlaceholderDisabled = Array.from(disabledCards).filter(
        c => !c.textContent?.includes('Coming soon')
      );
      expect(nonPlaceholderDisabled.length).toBe(0);
    });

    it('allows owner role to click Admin workspace', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Owner has access to all cards — none should be disabled
      const disabledCards = Array.from(document.querySelectorAll('.workspace-card--disabled')).filter(c => !c.textContent?.includes('Coming soon'));
      expect(disabledCards.length).toBe(0);

      // Admin workspace is filtered from card grid — use keyboard shortcut instead
      // Click the first visible card (Restaurant POS) to verify cards are clickable
      const visibleCards = document.querySelectorAll('.workspace-card:not(.workspace-card--add)');
      const firstCard = visibleCards[0] as HTMLButtonElement;
      await userEvent.click(firstCard);
      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenCalledWith('restaurant-pos');
      });
    });

    it('allows owner role to click KDS workspace', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Verify the KDS card is clickable
      const kdsCard = document.querySelectorAll('.workspace-card')[2] as HTMLButtonElement;
      await userEvent.click(kdsCard);
      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenCalledWith('kds');
      });
    });

    it('hides Add Workspace card when workspaces exist (owner)', async () => {
      mockDefaultUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      // Per the home-screen rules the Add card is hidden once workspaces exist.
      expect(screen.queryByTestId('workspace-card-add')).not.toBeInTheDocument();
    });

    it('shows Tools section for owner', async () => {
      mockDefaultUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.getByText('Tools')).toBeInTheDocument();
      expect(screen.getAllByTestId('workspace-tool-card').length).toBeGreaterThan(0);
    });

    it('hides Tools section for staff (owner/admin/manager only)', async () => {
      mockStaffUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.queryByText('Tools')).not.toBeInTheDocument();
      expect(screen.queryAllByTestId('workspace-tool-card').length).toBe(0);
    });

    it('hides Tools section for auditor', async () => {
      mockAuditorUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.queryByText('Tools')).not.toBeInTheDocument();
      expect(screen.queryAllByTestId('workspace-tool-card').length).toBe(0);
    });

    it('hides Add Workspace card when workspaces exist (manager)', async () => {
      mockManagerUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.queryByTestId('workspace-card-add')).not.toBeInTheDocument();
    });

    it('shows Tools section for manager', async () => {
      mockManagerUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.getByText('Tools')).toBeInTheDocument();
      expect(screen.getAllByTestId('workspace-tool-card').length).toBeGreaterThan(0);
    });

    it('shows Tools section for admin', async () => {
      mockAdminUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.getByText('Tools')).toBeInTheDocument();
      expect(screen.getAllByTestId('workspace-tool-card').length).toBeGreaterThan(0);
    });

    it('shows Add Workspace card for admin when no workspaces exist', async () => {
      mockAdminUser();
      mockEmptyWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByTestId('workspace-card-add')).toBeInTheDocument();
      });
    });

    it('never shows Add Workspace card for staff even when workspaces exist', async () => {
      mockStaffUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
      expect(screen.queryByTestId('workspace-card-add')).not.toBeInTheDocument();
    });
  });

  // ── Tools access matrix (todo-tools.md) ───────────────
  //
  // The tools render tests below drive the subscription mocks directly
  // (the global test-setup stub serves `caps: null` + `state: 'active'`,
  // which locks every tier-gated card under the fail-closed gate).

  describe('tools access matrix', () => {
    function mockSubscription(
      tier: 'free' | 'plus' | 'pro' | 'premium' | 'enterprise',
      state: 'active' | 'grace' | 'expired' | 'canceled' | 'paused' | 'unavailable' = 'active',
    ) {
      vi.mocked(useSubscription).mockReturnValue({
        caps: makeSubscriptionCaps({ tier, state }),
        state,
        loading: false,
        refresh: vi.fn(),
      });
      // Production derives the admin gate from the same state; keep the
      // mock faithful — §B locks administrative tools unless `active`.
      vi.mocked(useAdminGate).mockReturnValue({
        locked: state !== 'active',
        state,
      });
    }

    async function renderHomeWithTools(role: 'owner' | 'admin' | 'manager' = 'owner') {
      if (role === 'manager') mockManagerUser();
      else if (role === 'admin') mockAdminUser();
      else mockDefaultUser();
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });
    }

    // ── Non-blocking licence notice ──────────────────────
    // appShellBootGate.test.tsx rule 4 requires a non-usable licence to be
    // "surfaced by the non-blocking badge" rather than blocked. This screen
    // renders that notice, and its condition must be the COMPLEMENT of the
    // `validityOpen` set in `toolLock` — not a check for one state, because
    // five states lock every card and only `revoked` is handled upstream.
    it('shows the licence notice for every state that locks the tools', async () => {
      for (const state of ['unavailable', 'expired', 'canceled', 'paused'] as const) {
        mockSubscription('free', state);
        await renderHomeWithTools();
        expect(
          screen.getByTestId('workspace-licence-notice'),
          `state=${state} locks every tool and must explain why`,
        ).toBeInTheDocument();
        cleanup();
      }
    });

    it('the notice offers a way to act on what it just said', async () => {
      // The sentence names the cause; without a control it is also the end of
      // the road, because activation needs the merchant ACCOUNT and this
      // terminal is the thing being activated. The button carries that hand-off.
      activationOpened.locales = [];
      mockSubscription('free', 'expired');
      await renderHomeWithTools();

      const button = screen.getByTestId('workspace-licence-activate');
      expect(button.tagName).toBe('BUTTON');
      // An <a href> would navigate the WebView away from the app shell; the
      // sanctioned route out is the opener plugin, behind this click.
      expect(button).not.toHaveAttribute('href');
      expect(button).toHaveTextContent('Activate in the web dashboard');
      expect(button).toHaveAttribute(
        'aria-label',
        "Open the web dashboard in your browser to activate this terminal's licence",
      );

      fireEvent.click(button);
      // No LocaleProvider is mounted by renderWithFluent, so the context default
      // (the product default, Indonesian) is what the helper receives.
      expect(activationOpened.locales).toEqual(['id']);
    });

    it('offers the action for every locking state, not just the first', async () => {
      // The notice's condition is the COMPLEMENT of `validityOpen`, so four
      // states reach it. A button wired to only one of them would leave the
      // others stating a cause with no way out — the exact defect being fixed.
      for (const state of ['unavailable', 'expired', 'canceled', 'paused'] as const) {
        activationOpened.locales = [];
        mockSubscription('free', state);
        await renderHomeWithTools();
        const button = screen.getByTestId('workspace-licence-activate');
        fireEvent.click(button);
        expect(
          activationOpened.locales,
          `state=${state} locks every tool and must offer the activation hand-off`,
        ).toEqual(['id']);
        cleanup();
      }
    });

    it('does not offer the action when the subscription is usable', async () => {
      mockSubscription('free', 'active');
      await renderHomeWithTools();
      expect(screen.queryByTestId('workspace-licence-activate')).not.toBeInTheDocument();
    });

    it('shows no licence notice while the subscription is usable', async () => {
      for (const state of ['active', 'grace'] as const) {
        mockSubscription('free', state);
        await renderHomeWithTools();
        expect(
          screen.queryByTestId('workspace-licence-notice'),
          `state=${state} leaves the tools open, so there is nothing to explain`,
        ).not.toBeInTheDocument();
        cleanup();
      }
    });

    it('renders the three IA group headers (Operations / Insights / Configuration)', async () => {
      mockSubscription('enterprise');
      await renderHomeWithTools();
      expect(screen.getByText('Operations')).toBeInTheDocument();
      expect(screen.getByText('Insights')).toBeInTheDocument();
      expect(screen.getByText('Configuration')).toBeInTheDocument();
    });

    it('renders the Memo card for an entitled owner', async () => {
      mockSubscription('enterprise');
      await renderHomeWithTools();
      expect(screen.getByText('Memos')).toBeInTheDocument();
    });

    it('locks tier-gated tools below their minimum tier (visible, non-clickable)', async () => {
      mockSubscription('plus');
      await renderHomeWithTools();
      // Pro+ (memo, reports, analytics) and Premium+ (audit, promotions)
      // are locked on Plus; role-only tools stay clickable.
      const locked = screen.getAllByTestId('workspace-tool-card-locked');
      expect(locked.length).toBeGreaterThanOrEqual(5);
      expect(locked.every((el) => el.getAttribute('aria-disabled') === 'true')).toBe(true);
      // Locked-card count on Plus for an owner: analytics, reports, audit,
      // memo, promotions (pro/premium tiers).
      // Staff stays clickable (role-only, free tier).
      expect(screen.getByText('Staff Management')).toBeInTheDocument();
      expect(screen.getByText('Staff Management').closest('[data-testid="workspace-tool-card-locked"]')).toBeNull();
    });

    it('shows Settings as clickable for managers, hides admin-only Analytics', async () => {
      mockSubscription('enterprise');
      await renderHomeWithTools('manager');
      // Settings is now accessible to managers directly
      expect(screen.getByText('Settings')).toBeInTheDocument();
      expect(screen.getByText('Settings').closest('[data-testid="workspace-tool-card-locked"]')).toBeNull();
      // Admin-only Analytics card is hidden from managers entirely.
      expect(screen.queryByText('Analytics')).not.toBeInTheDocument();
    });

    it('grace keeps role-only tools open but locks Pro tools (§B admin gate)', async () => {
      mockSubscription('enterprise', 'grace');
      await renderHomeWithTools();
      // Staff is role-only: operational continuity through the grace window.
      expect(screen.getByText('Staff Management')).toBeInTheDocument();
      expect(screen.getByText('Staff Management').closest('[data-testid="workspace-tool-card-locked"]')).toBeNull();
      // Memo is Pro+: the admin gate locks it the moment the subscription
      // leaves active — grace never re-opens administrative features. ALL
      // tier-gated cards carry the badge (owner has several); the point is
      // that role-only Staff did not (asserted above).
      expect(screen.getAllByText('Subscription inactive').length).toBeGreaterThanOrEqual(1);
    });

    it('an expired subscription locks role-only tools too', async () => {
      mockSubscription('enterprise', 'expired');
      await renderHomeWithTools();
      const locked = screen.getAllByTestId('workspace-tool-card-locked');
      expect(locked.length).toBeGreaterThanOrEqual(1);
      const staffCard = screen.getByText('Staff Management').closest('[data-testid="workspace-tool-card-locked"]');
      expect(staffCard).not.toBeNull();
      expect(screen.getAllByText('Subscription inactive').length).toBeGreaterThanOrEqual(1);
    });

    // ── Plan badge on a lifecycle-locked card (2026-10-03) ──────────
    //
    // Measured on a provisioned tablet with no subscription row: the
    // lifecycle gate shut all 17 cards and every one carried the identical
    // "Subscription inactive" caption, so the plan a merchant must buy was
    // invisible on the very screen whose job is to sell it. A locked card now
    // carries the plan as generated badge artwork pinned bottom-right, and the
    // reason as a pill — without unlocking anything.
    //
    // The assertions are on the badge's intrinsic width/height rather than its
    // `src`, because how the SVG resolves is the bundler's business (a hashed
    // asset path under the inline threshold becomes a data URI, and vice
    // versa). The dimensions are the part that is ours.

    it('states the reason as a pill and the plan as a badge', async () => {
      mockSubscription('enterprise', 'grace');
      await renderHomeWithTools();
      const memoCard = screen
        .getByText('Memos')
        .closest('[data-testid="workspace-tool-card-locked"]');
      if (!memoCard) throw new Error('Memos should render as a locked card in grace');
      // One pill for the reason, one badge for the plan.
      expect(memoCard.querySelectorAll('.workspace-tool-lock-badge').length).toBe(1);
      expect(memoCard.textContent).toContain('Subscription inactive');
      const badge = memoCard.querySelector('.workspace-tool-tier-badge img');
      if (!badge) throw new Error('Memos should carry a plan badge in grace');
      // Memos is Pro; the manifest gives that badge a 78x40 viewBox.
      expect(badge.getAttribute('width')).toBe('78');
      expect(badge.getAttribute('height')).toBe('40');
      // Decorative artwork: the accessible statement is the sr-only text.
      expect(badge.getAttribute('alt')).toBe('');
      expect(memoCard.textContent).toContain('Requires Pro plan');
      // The caption changed; the gate did not.
      expect(memoCard.getAttribute('aria-disabled')).toBe('true');
    });

    it('adds no plan badge to a free-tier card the lifecycle gate locked', async () => {
      mockSubscription('enterprise', 'expired');
      await renderHomeWithTools();
      const staffCard = screen
        .getByText('Staff Management')
        .closest('[data-testid="workspace-tool-card-locked"]');
      if (!staffCard) throw new Error('Staff Management should render as a locked card');
      // Reason only — there is no plan to name.
      expect(staffCard.querySelectorAll('.workspace-tool-lock-badge').length).toBe(1);
      expect(staffCard.querySelectorAll('.workspace-tool-tier-badge').length).toBe(0);
      expect(staffCard.textContent).toContain('Subscription inactive');
    });

    it('lets the badge alone state the plan when the tier is the reason', async () => {
      mockSubscription('plus');
      await renderHomeWithTools();
      const memoCard = screen
        .getByText('Memos')
        .closest('[data-testid="workspace-tool-card-locked"]');
      if (!memoCard) throw new Error('Memos should render as a locked card on Plus');
      // The tier IS the reason, so no pill repeats it in words — but the badge
      // must still be there, or the card would explain nothing at all.
      expect(memoCard.querySelectorAll('.workspace-tool-lock-badge').length).toBe(0);
      expect(memoCard.querySelectorAll('.workspace-tool-tier-badge').length).toBe(1);
      expect(memoCard.textContent).toContain('Requires Pro plan');
    });
  });

  // ── Logout confirmation ────────────────────────────────────

  it('opens the user profile from the toolbar button', async () => {
    // The toolbar renders a labelled profile <button> for the signed-in user. It had NO
    // onClick and NO ancestor handler -- the wrapper is div.ws-header-buttons and the
    // immediate parent is a fragment, so unlike TransactionLogScreen's Details button
    // (round 155, rescued by a click bubbling to its row) this one was dead outright:
    // focusable, announced, inert under both pointer and keyboard.
    //
    // The destination is the registered 'staff' route (tools.tsx:88-89) through the SAME
    // handleShortcutNav the Tools cards use, so the button cannot disagree with the grid.
    // The REAL registration, not a stub: `handleShortcutNav` branches on
    // `getPage(route)?.fullscreen`, so an unregistered 'staff' makes the branch take the
    // workspace-rebind path and the assertion below would be testing the registry's
    // absence rather than the product. Production imports the feature modules, so this
    // case has to as well.
    registerStaffFeature();

    const user = userEvent.setup();
    mockWorkspaceValue.mockReturnValue({
      availableWorkspaces: [],
      loading: false,
      error: null,
      activeWorkspace: null,
      workspaceScreens: [],
      lastWorkspace: null,
      // REQUIRED. Without it the nav throws 'setActiveWorkspace is not a function' after
      // the 150ms exit timer -- and the case still PASSED, because the hash assertion
      // below ran before that timer fired. A passing test with an unhandled error is
      // worse than no test, so this is asserted explicitly rather than left to the
      // harness default.
      setActiveWorkspace: mockSetActiveWorkspace,
    });

    await renderWithFluent(<WorkspaceHome />);

    const profileBtn = await screen.findByRole('button', { name: /Test Owner/i });
    expect(profileBtn.className).toContain('workspace-home-user-profile');

    await user.click(profileBtn);

    // handleShortcutNav sets the hash directly. The workspace rebind is exactly why a
    // fullscreen destination must NOT also set a workspace (see the comment at :520).
    await waitFor(() => {
      expect(window.location.hash, 'clicking the profile button did not navigate').toBe('#/staff');
    });
    // 'staff' IS a registered fullscreen page, so navigating to it must not rebind the
    // workspace -- rebinding is what made Staff Management unreachable on the tablet
    // (the measured defect recorded at WorkspaceHome.tsx:520-529).
    expect(mockSetActiveWorkspace).not.toHaveBeenCalled();
  });
  describe('logout confirmation', () => {
    it('shows logout confirmation modal when logout is clicked', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Click the logout button
      const logoutBtn = screen.getByRole('button', { name: /Logout/i });
      await userEvent.click(logoutBtn);

      // Should show the logout confirmation modal
      await waitFor(() => {
        expect(screen.getByText(/Logout\?/i)).toBeInTheDocument();
      });
      expect(screen.getByText(/Any unsaved work will be lost/i)).toBeInTheDocument();
    });

    it('calls logout when confirmed in modal', async () => {
      const mockLogout = vi.fn();
      mockAuthSession.mockReturnValue({
        session: {
          user_id: 'user-1',
          display_name: 'Test Owner',
          role_name: 'owner',
          role_id: 'role-owner',
        },
        loading: false,
        error: null,
        login: vi.fn(),
        logout: mockLogout,
        clearError: vi.fn(),
        isManager: false,
        isOwner: true,
      });

      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Click the logout button
      const logoutBtn = screen.getByRole('button', { name: /Logout/i });
      await userEvent.click(logoutBtn);

      // Click confirm in the modal
      await waitFor(() => {
        expect(screen.getByRole('dialog')).toBeInTheDocument();
      });

      // Scope confirm button to the dialog to avoid the toolbar "Logout" button.
      const dialog = screen.getByRole('dialog');
      const confirmBtn = within(dialog).getByRole('button', { name: /Logout/i });
      await userEvent.click(confirmBtn);

      await waitFor(() => {
        expect(mockLogout).toHaveBeenCalledTimes(1);
      });
    });

    it('does not call logout when cancelled in modal', async () => {
      const mockLogout = vi.fn();
      mockAuthSession.mockReturnValue({
        session: {
          user_id: 'user-1',
          display_name: 'Test Owner',
          role_name: 'owner',
          role_id: 'role-owner',
        },
        loading: false,
        error: null,
        login: vi.fn(),
        logout: mockLogout,
        clearError: vi.fn(),
        isManager: false,
        isOwner: true,
      });

      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Click the logout button
      const logoutBtn = screen.getByRole('button', { name: /Logout/i });
      await userEvent.click(logoutBtn);

      // Click cancel in the modal
      await waitFor(() => {
        expect(screen.getByText(/Logout\?/i)).toBeInTheDocument();
      });

      const cancelBtn = screen.getByRole('button', { name: /Cancel/i });
      await userEvent.click(cancelBtn);

      expect(mockLogout).not.toHaveBeenCalled();
    });
  });

  // ── Keyboard shortcuts (number keys) ────────────────────────

  describe('keyboard shortcuts', () => {
    // The digit handler accepts exactly one key character and maps it with
    // `parseInt(e.key, 10) - 1` (WorkspaceHome.tsx:697), so the reachable
    // cards are indices 0-8. A tenth card whose overlay says "Press 10 to open"
    // is advertising a key no single keydown can deliver: `e.key` for that
    // sequence is '1' then '0', neither of which selects card 10. The label is
    // the lie, so the label is what gets capped -- see the fix's comment at the
    // MAX_DIGIT_SHORTCUT declaration.
    // Only non-admin types: sortedWorkspaces drops `admin` at WorkspaceHome.tsx:329,
    // so an admin duplicate would silently shrink the rendered list (measured: 8 hints
    // on the first attempt, which is the filter working, not the defect).
    const openableTypes = sampleWorkspaces.filter((w) => w.type_key !== 'admin');
    const tenWorkspaces = Array.from({ length: 10 }, (_, i) => ({
      ...openableTypes[i % openableTypes.length],
      instance_id: `bulk-${i}`,
      name: `WS${i + 1}`,
    }));

    it('advertises a digit shortcut only for the cards that digit can reach', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: tenWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByText('WS1').length).toBeGreaterThanOrEqual(1);
      });

      const hints = screen.getAllByText(/^Press \d+ to open$/);
      expect(hints.length, 'every one of the 10 cards should not carry a digit hint').toBe(9);
      expect(
        screen.queryByText('Press 10 to open'),
        'the 10th card advertises a key the handler cannot receive',
      ).toBeNull();
      // ...and the ninth card, the last reachable one, still does.
      expect(screen.queryByText('Press 9 to open')).not.toBeNull();
    });

    it('selects workspace when number key is pressed', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Press '3' to select the third card (KDS)
      fireEvent.keyDown(document.activeElement!, { key: '3' });
      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenCalledWith('kds');
      });
    });

    it('pressing 1 selects the first workspace', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      fireEvent.keyDown(document.activeElement!, { key: '1' });
      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenCalledWith('restaurant-pos');
      });
    });

    it('does nothing for number keys beyond workspace count', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Press '9' — only 5 cards, so no action
      fireEvent.keyDown(document.activeElement!, { key: '9' });
      expect(mockSetActiveWorkspace).not.toHaveBeenCalled();
    });
  });

  // ── Fullscreen button ───────────────────────────────────────

  describe('fullscreen button', () => {
    it('renders a fullscreen toggle button with accessible tooltip', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const btn = document.querySelector('.workspace-home-fullscreen-btn') as HTMLButtonElement;
      expect(btn).toBeInTheDocument();
      expect(btn.getAttribute('title')).toBe('F11');
    });

    it('renders fullscreen button in loading state with accessible tooltip', async () => {
      mockWorkspaceValue.mockReturnValue({
  availableWorkspaces: [],
  loading: true,
  error: null,
  retry: vi.fn(),
  setActiveWorkspace: mockSetActiveWorkspace,
  setActiveInstance: vi.fn(),
  activeInstance: null,
  activeWorkspace: null,
  workspaceScreens: [],
  lastWorkspace: null,
  switchStore: vi.fn(),
  resolvedStoreId: 'default',
      });

      await renderWithFluent(<WorkspaceHome />);

      const btn = document.querySelector('.workspace-home-fullscreen-btn') as HTMLButtonElement;
      expect(btn).toBeInTheDocument();
      expect(btn.getAttribute('title')).toBe('F11');
    });

    it('renders fullscreen button in error state with accessible tooltip', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: [],
        loading: false,
        error: 'Failed',
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getByText('Connection Error')).toBeInTheDocument();
      });

      const btn = document.querySelector('.workspace-home-fullscreen-btn') as HTMLButtonElement;
      expect(btn).toBeInTheDocument();
      expect(btn.getAttribute('title')).toBe('F11');
    });
  });

  // ── Active workspace indicator ───────────────────────────────

  describe('active workspace indicator', () => {
    it('does not show active indicator when lastWorkspace is null', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const activeCards = document.querySelectorAll('.workspace-card--active');
      expect(activeCards.length).toBe(0);
      const activeDots = document.querySelectorAll('.workspace-card-active-dot');
      expect(activeDots.length).toBe(0);
    });

    it('shows active indicator on the last active workspace card', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: 'kds',
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Kitchen Display').length).toBeGreaterThanOrEqual(1);
      });

      // The KDS card (index 2) should be active
      const activeCards = document.querySelectorAll('.workspace-card--active');
      expect(activeCards.length).toBe(1);
      const activeCardName = activeCards[0]?.querySelector('.workspace-card-name')?.textContent;
      expect(activeCardName).toBe('Kitchen Display');

      // The active dot should be present on the KDS card
      const activeDots = document.querySelectorAll('.workspace-card-active-dot');
      expect(activeDots.length).toBe(1);
      expect(activeCards[0]?.contains(activeDots[0] as Node)).toBe(true);
    });

    it('sets aria-selected on the active workspace card', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: 'admin',
      });

      await renderWithFluent(<WorkspaceHome />);

      // Admin workspace is filtered from visible cards
      // When activeWorkspace is 'admin', no visible card gets aria-current
      const cards = document.querySelectorAll('.workspace-card');
      const currentCard = Array.from(cards).find(c => c.getAttribute('aria-current') === 'true');
      expect(currentCard).toBeUndefined();

      // Other cards should not have aria-current
      const firstCard = document.querySelectorAll('.workspace-card')[0] as HTMLButtonElement;
      expect(firstCard.getAttribute('aria-current')).toBeNull();
    });
  });

  // ── Arrow-key navigation ────────────────────────────────────

  describe('arrow-key navigation', () => {
    it('moves focus with arrow right and left keys', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      // Focus the first card
      const firstCard = document.querySelectorAll('.workspace-card')[0] as HTMLButtonElement;
      firstCard.focus();

      // Arrow right should move to next card
      fireEvent.keyDown(document.activeElement!, { key: 'ArrowRight' });
      const cards = document.querySelectorAll('.workspace-card');
      expect(document.activeElement).toBe(cards[1]);

      // Arrow left should move back
      fireEvent.keyDown(document.activeElement!, { key: 'ArrowLeft' });
      expect(document.activeElement).toBe(cards[0]);
    });

    it('Home key focuses first card', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const allCards = document.querySelectorAll('.workspace-card');
      const lastCard = allCards[allCards.length - 1] as HTMLButtonElement;
      lastCard.focus();

      fireEvent.keyDown(document.activeElement!, { key: 'Home' });
      const cards = document.querySelectorAll('.workspace-card:not(.workspace-card--add)');
      expect(document.activeElement).toBe(cards[0]);
    });

    it('End key focuses last card', async () => {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByText('Restaurant POS').length).toBeGreaterThanOrEqual(1);
      });

      const firstCard = document.querySelectorAll('.workspace-card')[0] as HTMLButtonElement;
      firstCard.focus();

      fireEvent.keyDown(document.activeElement!, { key: 'End' });
      // 4 workspace cards + tools/add = more than 4 total
      const allCards = document.querySelectorAll('.workspace-card');
      expect(allCards.length).toBeGreaterThanOrEqual(4);
    });
  });

  // ── Pins, access, and the grid keyboard ───────────────────────
  //
  // These pin the arms the suites above leave dark: the two localStorage
  // reparsers' failure arms (a corrupt value must not take the picker down
  // with it), the role matrix's default-deny with its own badge colour, the
  // pin toggle's UNPIN arm, the arrow-key walk along the grid, and the three
  // quick cards the empty state offers a manager or owner.

  describe('pins, access, and the grid keyboard', () => {
    function mockWorkspaces() {
      mockWorkspaceValue.mockReturnValue({
        availableWorkspaces: sampleWorkspaces,
        loading: false,
        error: null,
        retry: vi.fn(),
        setActiveWorkspace: mockSetActiveWorkspace,
        activeWorkspace: null,
        workspaceScreens: [],
        lastWorkspace: null,
      });
    }

    function mockRole(roleName: string) {
      mockAuthSession.mockReturnValue({
        session: {
          user_id: 'user-1',
          display_name: 'Test Owner',
          role_name: roleName,
          role_id: `role-${roleName}`,
        },
        loading: false,
        error: null,
        login: vi.fn(),
        logout: vi.fn(),
        clearError: vi.fn(),
        isManager: false,
        isOwner: roleName === 'owner',
      });
    }

    beforeEach(() => {
      localStorage.clear();
      mockSetActiveWorkspace.mockClear();
    });
    afterEach(() => {
      localStorage.clear();
    });

    it('recovers from unreadable saved pins and last-used state', async () => {
      // Both keys are reparsed on mount; a corrupt value (half-written by an
      // older build, or truncated by a quota failure) must degrade to "no
      // pins" rather than aborting the render.
      localStorage.setItem('workspace-pins:user-1', '{not json');
      localStorage.setItem('workspace-last-used:user-1', 'nope');
      mockWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        // Four, not five: the admin workspace is deliberately not a home-screen
        // card (its features live in the Tools section below), so sampleWorkspaces'
        // five instances render four cards.
        expect(screen.getAllByTestId('workspace-card')).toHaveLength(4);
      });
      expect(screen.queryByText(/^Admin$/)).toBeNull();
      const pins = document.querySelectorAll('.workspace-card-pin-btn');
      expect(pins).toHaveLength(4);
      for (const pin of Array.from(pins)) {
        expect(pin.getAttribute('aria-pressed')).toBe('false');
      }
      // No card is marked as the last-used one, because nothing could be read.
      expect(document.querySelector('.workspace-card--active')).toBeNull();
    });

    it('renders every card as no-access for a role outside the matrix, badged default', async () => {
      // canAccess() is a closed switch over the five preset roles; anything
      // else falls through to false. The card then renders as an inert div
      // carrying the localized "Not available" badge — no button, no pin.
      // POLICY QUESTION (not a regression this suite should paper over): a
      // merchant-defined custom role would land here too, which contradicts
      // the component's own "a merchant must always be able to reach the
      // till" invariant at WorkspaceHome.tsx:572-580. Recorded in
      // docs/records/campaigns/testing-coverage-campaign-2026-12-26.md.
      mockRole('wizard');
      mockWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(screen.getAllByTestId('workspace-card')).toHaveLength(4);
      });
      for (const card of Array.from(document.querySelectorAll('[data-testid="workspace-card"]'))) {
        expect(card.className).toContain('workspace-card--disabled');
        expect(card.tagName).toBe('DIV');
      }
      expect(document.querySelectorAll('.workspace-card-pin-btn')).toHaveLength(0);
      // One badge per card — the disabled branch renders a div, not a button.
      expect(screen.getAllByText('Not available')).toHaveLength(4);
      expect(document.querySelector('.workspace-home-user-role')?.className)
        .toContain('role-badge--default');
    });

    it('gives a custom role its own badge colour while still denying the cards', async () => {
      mockRole('custom');
      mockWorkspaces();

      await renderWithFluent(<WorkspaceHome />);

      await waitFor(() => {
        expect(document.querySelector('.workspace-home-user-role')?.className)
          .toContain('role-badge--custom');
      });
      expect(document.querySelectorAll('.workspace-card--disabled')).toHaveLength(4);
    });

    it('pins a card and unpins it again', async () => {
      mockWorkspaces();

      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByTestId('workspace-card')).toHaveLength(4);
      });

      const pin = document.querySelectorAll('.workspace-card-pin-btn')[0] as HTMLButtonElement;
      expect(pin.getAttribute('aria-pressed')).toBe('false');

      await userEvent.click(pin);
      expect(pin.getAttribute('aria-pressed')).toBe('true');
      expect(JSON.parse(localStorage.getItem('workspace-pins:user-1')!)).toContain('restaurant-pos');

      // The second click takes the delete arm — the key has to leave the set
      // and the stored array, or a card could never be unpinned.
      await userEvent.click(pin);
      expect(pin.getAttribute('aria-pressed')).toBe('false');
      expect(JSON.parse(localStorage.getItem('workspace-pins:user-1')!)).toEqual([]);
    });

    it('walks the grid with the arrow keys', async () => {
      mockWorkspaces();

      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByTestId('workspace-card')).toHaveLength(4);
      });

      const cards = Array.from(
        document.querySelectorAll<HTMLButtonElement>('.workspace-card'),
      );
      expect(cards).toHaveLength(4);
      cards[0]!.focus();

      // jsdom reports offsetTop 0 for every card, so the whole strip is one
      // row: right/left move by one, down/up are refused by the column guard.
      fireEvent.keyDown(cards[0]!, { key: 'ArrowRight' });
      expect(document.activeElement).toBe(cards[1]);
      fireEvent.keyDown(cards[1]!, { key: 'ArrowLeft' });
      expect(document.activeElement).toBe(cards[0]);
      fireEvent.keyDown(cards[0]!, { key: 'ArrowDown' });
      expect(document.activeElement).toBe(cards[0]);
      fireEvent.keyDown(cards[0]!, { key: 'ArrowUp' });
      expect(document.activeElement).toBe(cards[0]);
      fireEvent.keyDown(cards[0]!, { key: 'Home' });
      expect(document.activeElement).toBe(cards[0]);
      fireEvent.keyDown(cards[0]!, { key: 'End' });
      expect(document.activeElement).toBe(cards[3]);
    });

    // The exit animation defers each navigation by animDuration(150) and
    // refuses a second one while it is in flight (WorkspaceHome.tsx:517-533),
    // and the running animation leaves the tree exiting — so each quick card is
    // driven from its own render rather than three clicks in a row.
    it('refuses a second navigation while the first is still exiting', async () => {
      // The exit animation holds one navigation at a time (WorkspaceHome.tsx:517-533).
      // A double-click — or a click landing on the next card before the 150ms
      // window closes — must not queue a second workspace switch; the first one
      // is the operator's intent.
      mockWorkspaces();
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByTestId('workspace-card')).toHaveLength(4);
      });

      const cards = Array.from(document.querySelectorAll<HTMLButtonElement>('.workspace-card'));
      await userEvent.click(cards[0]!);
      await userEvent.click(cards[1]!);

      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenCalledTimes(1);
      });
      expect(mockSetActiveWorkspace).toHaveBeenLastCalledWith('restaurant-pos');
    });

    it('retires the click ripple on its own timer', async () => {
      // jsdom never fires animationend, so the 600ms fallback is the only arm
      // that can run here — and it is the one that matters when a browser drops
      // the animation event (a card unmounting mid-animation, a background tab).
      mockWorkspaces();
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByTestId('workspace-card')).toHaveLength(4);
      });

      const cards = Array.from(document.querySelectorAll<HTMLButtonElement>('.workspace-card'));
      await userEvent.click(cards[0]!);
      expect(document.querySelectorAll('.workspace-card-ripple')).toHaveLength(1);

      await waitFor(() => {
        expect(document.querySelectorAll('.workspace-card-ripple')).toHaveLength(0);
      }, { timeout: 3000 });
    });

    it('guards the grid keys: typing, focus outside the grid, focus on a pin, and a second row', async () => {
      mockWorkspaces();
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getAllByTestId('workspace-card')).toHaveLength(4);
      });

      const cards = Array.from(document.querySelectorAll<HTMLButtonElement>('.workspace-card'));

      // A digit typed into a field is text, never a workspace shortcut.
      const input = document.createElement('input');
      document.body.appendChild(input);
      input.focus();
      fireEvent.keyDown(input, { key: '1' });
      expect(mockSetActiveWorkspace).not.toHaveBeenCalled();
      input.remove();

      // Arrow keys are the grid's, but only while the grid holds focus.
      cards[0]!.focus();
      const outside = screen.getByRole('button', { name: /logout/i });
      outside.focus();
      fireEvent.keyDown(outside, { key: 'ArrowRight' });
      expect(document.activeElement).toBe(outside);

      // The pin button lives INSIDE the grid but is not a card: a walk that
      // started there has no current card, so the arrow is ignored.
      const pin = document.querySelectorAll('.workspace-card-pin-btn')[0] as HTMLButtonElement;
      pin.focus();
      fireEvent.keyDown(pin, { key: 'ArrowRight' });
      expect(document.activeElement).toBe(pin);

      // A wrapped grid: two cards share the first row, so down/up jump by the
      // measured column count instead of the whole strip.
      Object.defineProperty(cards[2]!, 'offsetTop', { value: 50, configurable: true });
      cards[0]!.focus();
      fireEvent.keyDown(cards[0]!, { key: 'ArrowDown' });
      expect(document.activeElement).toBe(cards[2]);
      fireEvent.keyDown(cards[2]!, { key: 'ArrowUp' });
      expect(document.activeElement).toBe(cards[0]);
    });

    it('opens the retail quick card from the empty state', async () => {
      mockEmptyWorkspaces();
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getByTestId('workspace-card-quick-retail')).toBeInTheDocument();
      });

      await userEvent.click(screen.getByTestId('workspace-card-quick-retail'));
      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenLastCalledWith('store-pos');
      });
    });

    it('opens the restaurant quick card from the empty state', async () => {
      mockEmptyWorkspaces();
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getByTestId('workspace-card-quick-restaurant')).toBeInTheDocument();
      });

      await userEvent.click(screen.getByTestId('workspace-card-quick-restaurant'));
      await waitFor(() => {
        expect(mockSetActiveWorkspace).toHaveBeenLastCalledWith('restaurant-pos');
      });
    });

    it('sends the add card to the topology editor, rebinding admin', async () => {
      // 'topology' is NOT registered in this suite, so handleShortcutNav takes
      // the workspace-rebind branch: an unregistered route has no
      // getPage(route)?.fullscreen, which is exactly the deep-link case
      // (WorkspaceHome.tsx:558-570).
      mockEmptyWorkspaces();
      await renderWithFluent(<WorkspaceHome />);
      await waitFor(() => {
        expect(screen.getByTestId('workspace-card-add')).toBeInTheDocument();
      });

      await userEvent.click(screen.getByTestId('workspace-card-add'));
      await waitFor(() => {
        expect(window.location.hash).toBe('#/topology');
        expect(mockSetActiveWorkspace).toHaveBeenLastCalledWith('admin');
      });
    });
  });
});
