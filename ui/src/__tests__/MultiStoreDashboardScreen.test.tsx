// ── MultiStoreDashboardScreen tests ─────────────────────────────────
//
// Covers: loading state, error state with retry, stat cards,
// store cards with primary badge, and data rendering.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import MultiStoreDashboardScreen from '@/features/locations/MultiStoreDashboardScreen';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { makeSubscriptionCaps } from '@/__tests__/test-utils/mocks/subscriptionCaps';
import { HARNESS_SESSION_TOKEN } from '@/__tests__/test-utils/harnessDefaults';

// ── Mocks ──────────────────────────────────────────────────────────

const mockListStores = vi.fn();
const mockListTerminals = vi.fn();
const mockGetPrefix = vi.fn();
const mockSetPrefix = vi.fn();
// Both were bare `vi.fn()` with no alias, so no test could arrange on a REFUSED
// Set-Primary or Delete — which is why their `catch { // silently fail }` went unnoticed.
const mockSetPrimary = vi.fn();
const mockDeleteStore = vi.fn();

vi.mock('@/api/locations', () => ({
  listLocationsScoped: () => mockListStores(),
  setPrimaryLocationScoped: (...args: unknown[]) => mockSetPrimary(...args),
  deleteLocationProfileScoped: (...args: unknown[]) => mockDeleteStore(...args),
  getLocationTicketPrefixScoped: (...args: unknown[]) => mockGetPrefix(...args),
  setLocationTicketPrefixScoped: (...args: unknown[]) => mockSetPrefix(...args),
}));

vi.mock('@/api/terminals', () => ({
  listTerminals: () => mockListTerminals(),
  listTerminalsScoped: () => mockListTerminals(),
}));

// Defaults to desktop. Topology authoring is desktop-only -- TopologyScreen renders
// TopologyTabletNotice on a tablet while PROMISING read-only Locations -- so this
// dashboard must not offer Add location / Configure topology on that shell.
const shell = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  isDesktopShell: () => !shell.tablet,
  getShellKind: () => (shell.tablet ? 'tablet' : 'desktop'),
  setShellKind: () => {},
}));

const mockOpenUpgrade = vi.hoisted(() => vi.fn());
vi.mock('@/utils/upgrade', () => ({
  openUpgradePricing: (...args: unknown[]) => mockOpenUpgrade(...args),
}));

// bundles: the panel below renders for real in this suite (the vi.mock
// path further down names features/terminals, not features/locations),
// and its formatLastSeen date arm spreads l10n.bundles to pick a locale.
// A far-future or >1-day-old heartbeat reaches that arm; without bundles
// the mock crashed the whole dashboard tree. Real Fluent always has them.
const mockL10n = { getString: (id: string) => id, bundles: [] };

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({
    l10n: mockL10n,
  }),
  Localized: ({ children }: { id: string; children: React.ReactNode }) => (
    <>{children}</>
  ),
}));

// TerminalStatusPanel renders nothing in tests.
vi.mock('@/features/terminals/TerminalStatusPanel', () => ({
  default: () => null,
}));

// ── Test data ──────────────────────────────────────────────────────

const sampleStores = [
  {
    id: 'store-1',
    name: 'Main Street',
    is_primary: true,
    address: '123 Main St',
    tax_id: 'TAX-001',
    currency: 'USD',
    timezone: 'America/New_York',
    created_at: '2025-01-01T00:00:00Z',
    updated_at: '2025-01-01T00:00:00Z',
  },
  {
    id: 'store-2',
    name: 'Downtown',
    is_primary: false,
    address: '',
    tax_id: '',
    currency: 'USD',
    timezone: 'America/Chicago',
    created_at: '2025-01-01T00:00:00Z',
    updated_at: '2025-01-01T00:00:00Z',
  },
];

const sampleTerminals = [
  {
    id: 'term-1',
    name: 'Register 1',
    deviceId: 'dev-term-1',
    isActive: true,
    lastSeenAt: new Date().toISOString(),
    metadata: null,
    createdAt: '2025-01-01T00:00:00Z',
    updatedAt: '2025-01-01T00:00:00Z',
  },
  {
    id: 'term-2',
    name: 'Register 2',
    deviceId: 'dev-term-2',
    isActive: false,
    lastSeenAt: null,
    metadata: null,
    createdAt: '2025-01-01T00:00:00Z',
    updatedAt: '2025-01-01T00:00:00Z',
  },
];

// ── Tests ──────────────────────────────────────────────────────────

describe('MultiStoreDashboardScreen', () => {
  beforeEach(() => {
    mockListStores.mockReset();
    mockListTerminals.mockReset();
    mockGetPrefix.mockReset();
    mockSetPrefix.mockReset();
    mockSetPrimary.mockReset().mockResolvedValue({ id: 'store-2' });
    mockDeleteStore.mockReset().mockResolvedValue(undefined);
    mockListStores.mockResolvedValue(sampleStores);
    mockListTerminals.mockResolvedValue(sampleTerminals);
    mockGetPrefix.mockResolvedValue(null);
    mockSetPrefix.mockResolvedValue(null);
    shell.tablet = false;
  });

  it('shows loading skeleton while data is being fetched', () => {
    mockListStores.mockReturnValue(new Promise(() => {}));
    mockListTerminals.mockReturnValue(new Promise(() => {}));

    render(<MultiStoreDashboardScreen />);

    expect(document.querySelector('.multi-store-dashboard-loading-skeleton')).toBeInTheDocument();
  });

  it('shows error message and retry button on fetch failure', async () => {
    mockListStores.mockRejectedValue(new Error('Network error'));

    render(<MultiStoreDashboardScreen />);

    await waitFor(() => {
      expect(screen.getByText('multi-store-error-load')).toBeInTheDocument();
    }, { timeout: 3000 });

    expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
  });

  it('retries when retry button is clicked', async () => {
    mockListStores.mockRejectedValueOnce(new Error('Network error'));

    render(<MultiStoreDashboardScreen />);

    await waitFor(() => {
      expect(screen.getByText('multi-store-error-load')).toBeInTheDocument();
    }, { timeout: 3000 });

    mockListStores.mockResolvedValueOnce(sampleStores);
    mockListTerminals.mockResolvedValueOnce(sampleTerminals);

    await userEvent.click(screen.getByRole('button', { name: /retry/i }));

    await waitFor(() => {
      expect(screen.getByText('Main Street')).toBeInTheDocument();
    }, { timeout: 3000 });
  });

  it('renders stat cards with correct counts', async () => {
    render(<MultiStoreDashboardScreen />);

    await waitFor(() => {
      expect(screen.getByText('Main Street')).toBeInTheDocument();
    }, { timeout: 3000 });

    // "2" appears in Total Stores, Total Terminals, and each store's terminal count.
    const twos = screen.getAllByText('2');
    expect(twos.length).toBe(4);
  });

  it('renders store cards with primary badge', async () => {
    render(<MultiStoreDashboardScreen />);

    await waitFor(() => {
      expect(screen.getByText('Main Street')).toBeInTheDocument();
    }, { timeout: 3000 });

    expect(screen.getByText('Primary')).toBeInTheDocument();
    expect(screen.getByText('Downtown')).toBeInTheDocument();
  });

  // ── C2.2: Pro→Premium store-cap nudge ────────────────────────

  it('shows the 3rd-store upgrade banner when Pro is at its 2-store cap (C2.2)', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'pro', locationCount: 2 }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => {
      expect(screen.getByText('location-limit-upgrade-premium')).toBeInTheDocument();
    }, { timeout: 3000 });
  });

  it('hides the store-cap banner on Premium below its 5-store cap (C2.2)', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'premium', maxLocations: 5, locationCount: 2 }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => {
      expect(screen.getByText('Main Street')).toBeInTheDocument();
    }, { timeout: 3000 });
    expect(screen.queryByText('location-limit-upgrade-premium')).not.toBeInTheDocument();
  });


  // ── The two mutations reported NOTHING on failure ────────────────────
  //
  // `handleSetPrimary` (:71) and `handleDelete` (:82) both end in `catch { // silently
  // fail }`. Both are consequential: Set as Primary decides which store the dashboard and
  // the workspace treat as the default one, and Delete removes a store profile outright.
  //
  // The state setters run AFTER the await, so a refusal leaves the row unmodified — which
  // is why these were not the optimistic-update shape. What the operator got instead was a
  // click that did nothing with no explanation: no toast, no inline error, nothing. The
  // next move is to click again.
  it('says so when Set as Primary is refused', async () => {
    mockSetPrimary.mockRejectedValue(new Error('locked'));

    render(<MultiStoreDashboardScreen />);
    // "Set as Primary" only renders for a NON-primary store (:312), so wait for
    // Downtown, not Main Street — which is the primary in this fixture.
    await waitFor(() => expect(screen.getByText('Downtown')).toBeInTheDocument(),
      { timeout: 3000 });

    // By TEXT, not accessible name: this file's l10n mock returns the raw key, so the
    // `aria-label` on the button is "multi-store-btn-set-primary-label" with the store
    // name substituted — which a /set as primary/i name query cannot match.
    await userEvent.click(screen.getByText('Set as Primary'));

    await waitFor(() => {
      expect(mockSetPrimary).toHaveBeenCalled();
    });
    await waitFor(() => {
      const shown = Array.from(
        document.querySelectorAll('.toast, [role="alert"], [role="status"]'),
      ).map((n) => n.textContent ?? '').join(' | ');
      expect(shown, 'a refused Set-Primary produced no message at all').not.toBe('');
    });
  });

  it('says so when a store Delete is refused', async () => {
    mockDeleteStore.mockRejectedValue(new Error('has dependents'));

    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(),
      { timeout: 3000 });

    // By text — see the Set-Primary case for why a name query cannot match here.
    await userEvent.click(screen.getByText('Delete'));

    await waitFor(() => {
      expect(mockDeleteStore).toHaveBeenCalled();
    });
    // The row is still there (the setter runs after the await), so the ONLY feedback
    // available is a message.
    expect(screen.getByText('Main Street')).toBeInTheDocument();
    await waitFor(() => {
      const shown = Array.from(
        document.querySelectorAll('.toast, [role="alert"], [role="status"]'),
      ).map((n) => n.textContent ?? '').join(' | ');
      expect(shown, 'a refused Delete produced no message at all').not.toBe('');
    });
  });
  // ── Locations → Topology entry points (§"Locations and Topology
  //    navigation") ──────────────────────────────────────────────
  // The dashboard only ROUTES: Configure topology deep-links into the
  // settings hub's topology section scoped to the location, creation
  // hands off to the editor's armed Add Branch form, and View details
  // opens a read-only modal. No mutation happens on this page.
  describe('Locations → Topology entry points', () => {
    const mockSetActiveWorkspace = vi.fn();

    beforeEach(() => {
      window.location.hash = '';
      mockSetActiveWorkspace.mockClear();
      vi.mocked(useWorkspace).mockReturnValue({
        ...(vi.mocked(useWorkspace)()),
        setActiveWorkspace: mockSetActiveWorkspace,
      } as ReturnType<typeof useWorkspace>);
    });

    afterEach(() => {
      window.location.hash = '';
    });

    it('renders Add location and the per-location View details / Configure topology pair', async () => {
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      expect(screen.getByRole('button', { name: 'multi-store-btn-add-location-aria' })).toBeInTheDocument();
      // Every store card gets the pair — including the primary one, whose
      // footer previously held no actions at all.
      expect(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })).toHaveLength(2);
      expect(screen.getAllByRole('button', { name: 'multi-store-btn-configure-topology-label' })).toHaveLength(2);
    });

    it('deep-links Configure topology into the location-scoped topology editor', async () => {
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-configure-topology-label' })[0]!);

      expect(window.location.hash).toBe('#/settings/topology?branch=store-1');
      expect(mockSetActiveWorkspace).toHaveBeenCalledWith('admin');
    });

    it('routes location creation into the topology editor (?create=1)', async () => {
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getByRole('button', { name: 'multi-store-btn-add-location-aria' }));

      expect(window.location.hash).toBe('#/settings/topology?create=1');
      expect(mockSetActiveWorkspace).toHaveBeenCalledWith('admin');
    });

    it('opens the read-only details modal and routes its Configure topology action', async () => {
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
      const dialog = screen.getByRole('dialog');
      expect(within(dialog).getByText('Main Street')).toBeInTheDocument();
      expect(within(dialog).getByText('123 Main St')).toBeInTheDocument();

      await userEvent.click(within(dialog).getByRole('button', { name: 'multi-store-btn-configure-topology-label' }));
      expect(window.location.hash).toBe('#/settings/topology?branch=store-1');
      // The hand-off closes the modal; navigation takes over from here.
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });

    it('closes the details modal without navigating on Close', async () => {
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
      expect(screen.getByRole('dialog')).toBeInTheDocument();

      await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'multi-store-details-close-aria' }));
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(window.location.hash).toBe('');
    });

    // ── W7-A: ticket-prefix editor (frozen-at-stamping contract) ────

    it('prefix editor loads the current prefix and shows the frozen-at-stamping warning', async () => {
      mockGetPrefix.mockResolvedValue('MAIN');
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
      await waitFor(() => {
        expect(mockGetPrefix).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN, 'store-1');
      });
      const input = await within(screen.getByRole('dialog')).findByLabelText('Prefix');
      expect(input).toHaveValue('MAIN');
      // The frozen-at-stamping warning is visible BEFORE any edit: the
      // operator must know a change affects only future tickets.
      expect(
        within(screen.getByRole('dialog')).getByText(/copied onto each ticket/i),
      ).toBeInTheDocument();
    });

    it('unconfigured location prefixes as empty (bare numbering)', async () => {
      mockGetPrefix.mockResolvedValue(null);
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
      const input = await within(screen.getByRole('dialog')).findByLabelText('Prefix');
      expect(input).toHaveValue('');
    });

    it('submits the trimmed draft and pins the backend echo, not local text', async () => {
      // Backend normalizes: 'main ' -> 'MAIN' (the mock mirrors the real
      // command's normalization), and the card must SHOW the echo.
      mockGetPrefix.mockResolvedValue(null);
      mockSetPrefix.mockResolvedValue('MAIN');
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
      const dialog = screen.getByRole('dialog');
      const input = await within(dialog).findByLabelText('Prefix');
      await userEvent.type(input, 'main ');
      await userEvent.click(within(dialog).getByRole('button', { name: 'multi-store-prefix-save-aria' }));

      await waitFor(() => {
        expect(mockSetPrefix).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN, 'store-1', 'main');
      });
      await waitFor(() => {
        expect(within(dialog).getByLabelText('Prefix')).toHaveValue('MAIN');
      });
      // The confirmation renders the normalized prefix — what future
      // tickets will actually carry (echo MAIN123, not typed 'main ').
      expect(within(dialog).getByRole('status').textContent).toMatch(/MAIN123/);
    });

    it('sends one prefix write when the save button is double-tapped', async () => {
      // Why a replay matters even though the backend write is an idempotent
      // UPDATE ... WHERE id = ?: two in-flight writes ECHO into the same
      // `prefixSaved`, so the operator can be shown the value from the tap
      // that lost, and two failures report "the save failed" for a save that
      // landed. The `prefixBusy` state flag cannot refuse the second tap --
      // both clicks run before React re-renders with the button disabled.
      mockGetPrefix.mockResolvedValue(null);
      mockSetPrefix.mockResolvedValue('MAIN');
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
      const dialog = screen.getByRole('dialog');
      const input = await within(dialog).findByLabelText('Prefix');
      await userEvent.type(input, 'main');

      const saveBtn = within(dialog).getByRole('button', { name: 'multi-store-prefix-save-aria' });
      await act(async () => {
        fireEvent.click(saveBtn);
        fireEvent.click(saveBtn);
      });

      await waitFor(() => {
        expect(mockSetPrefix).toHaveBeenCalledTimes(1);
      });
    });

    it('withholds both topology doors on the tablet, and says where setup runs', async () => {
      // Measured 2026-12-24: on a tablet TopologyScreen renders
      // TopologyTabletNotice ("Topology authoring needs the desktop") at both
      // #/topology and the #/settings/topology alias, and TabletAppShell maps
      // settings/topology onto that route -- yet this screen kept Add location,
      // the per-location Configure topology and the details-modal twin, each of
      // which deep-linked a manager into the notice.
      shell.tablet = true;
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      expect(screen.queryByRole('button', { name: 'multi-store-btn-add-location-aria' })).toBeNull();
      expect(screen.queryAllByRole('button', { name: 'multi-store-btn-configure-topology-label' })).toHaveLength(0);
      expect(screen.getByTestId('multi-store-topology-desktop-only')).toBeInTheDocument();
      // Reading the estate still works on the tablet, so the card actions and the
      // read-only details modal stay -- this case cannot pass by the screen having
      // rendered nothing.
      expect(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })).toHaveLength(2);
    });

    it('keeps the topology doors on the desktop, where the editor opens', async () => {
      render(<MultiStoreDashboardScreen />);
      await waitFor(() => {
        expect(screen.getByText('Main Street')).toBeInTheDocument();
      }, { timeout: 3000 });

      expect(screen.getByRole('button', { name: 'multi-store-btn-add-location-aria' })).toBeInTheDocument();
      expect(screen.getAllByRole('button', { name: 'multi-store-btn-configure-topology-label' })).toHaveLength(2);
      expect(screen.queryByTestId('multi-store-topology-desktop-only')).toBeNull();
    });
  });
});

// ── The success arms and the modal's own close ──────────────────────
//
// The suite above arranges the REFUSAL of Set-Primary and Delete and asserts a
// message appears; the successful write, the prefix editor's two failure
// strings, the Pro-cap upgrade hand-off and the details modal's own close
// control were still dark (100/113 statements against this file's own suite).
describe('MultiStoreDashboardScreen — successful writes and the details close', () => {
  beforeEach(() => {
    mockListStores.mockReset().mockResolvedValue(sampleStores);
    mockListTerminals.mockReset().mockResolvedValue(sampleTerminals);
    mockGetPrefix.mockReset().mockResolvedValue(null);
    mockSetPrefix.mockReset().mockResolvedValue(null);
    mockSetPrimary.mockReset().mockResolvedValue({ id: 'store-2' });
    mockDeleteStore.mockReset().mockResolvedValue(undefined);
    mockOpenUpgrade.mockReset();
    shell.tablet = false;
  });

  it('moves the primary badge when Set as Primary succeeds', async () => {
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Downtown')).toBeInTheDocument(), { timeout: 3000 });
    // Exactly one badge before the write; the button only renders on the
    // non-primary row, so the click is unambiguous.
    expect(screen.getAllByText('Primary')).toHaveLength(1);
    await userEvent.click(screen.getByText('Set as Primary'));
    await waitFor(() => expect(mockSetPrimary).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN, 'store-2'));
    await waitFor(() => {
      const badges = screen.getAllByText('Primary');
      expect(badges).toHaveLength(1);
      // The badge followed the write: it now sits in Downtown's card.
      expect(badges[0]!.closest('.multi-store-card')?.textContent).toContain('Downtown');
    });
  });

  it('drops the row when a Delete succeeds, with no error banner', async () => {
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(), { timeout: 3000 });
    // Delete renders only on the non-primary row, so this is Downtown.
    await userEvent.click(screen.getByText('Delete'));
    await waitFor(() => expect(mockDeleteStore).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN, 'store-2'));
    await waitFor(() => expect(screen.queryByText('Downtown')).toBeNull());
    expect(screen.getByText('Main Street')).toBeInTheDocument();
    expect(screen.queryByText('multi-store-error-delete')).toBeNull();
    expect(screen.queryByText('multi-store-error-set-primary')).toBeNull();
  });

  it('reports a ticket-prefix read that fails inside the details modal', async () => {
    mockGetPrefix.mockRejectedValue(new Error('unreachable'));
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(), { timeout: 3000 });
    await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
    await waitFor(() => expect(screen.getByText('multi-store-prefix-error-load')).toBeInTheDocument());
    // The error is a message, not a blank field dressed up as 'no prefix'.
    expect((document.getElementById('multi-store-prefix-input') as HTMLInputElement).value).toBe('');
  });

  it('drops a prefix read that answers after the modal was closed', async () => {
    let release: ((v: string | null) => void) | null = null;
    mockGetPrefix.mockImplementation(() => new Promise((res) => { release = res; }));
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(), { timeout: 3000 });
    await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
    const dialog = await screen.findByRole('dialog');
    await userEvent.click(within(dialog).getByRole('button', { name: 'multi-store-details-close-aria' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 3000 });
    // The read is abandoned: the late answer must not paint a draft (or an
    // error) for a modal that is gone.
    await act(async () => { release!('MS'); });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByText('multi-store-prefix-error-load')).toBeNull();
  });

  it('reports a refused ticket-prefix write and keeps the draft', async () => {
    mockSetPrefix.mockRejectedValue(new Error('locked'));
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(), { timeout: 3000 });
    await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
    const dialog = await screen.findByRole('dialog');
    // By id: /prefix/i also matches the section's own label and heading.
    const input = document.getElementById('multi-store-prefix-input') as HTMLInputElement;
    await userEvent.clear(input);
    await userEvent.type(input, 'ms');
    await userEvent.click(within(dialog).getByRole('button', { name: 'multi-store-prefix-save-aria' }));
    await waitFor(() => expect(screen.getByText('multi-store-prefix-error-save')).toBeInTheDocument());
  });

  it('hands the Pro store-cap CTA to the pricing sheet', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'pro', locationCount: 2 }),
    } as ReturnType<typeof useSubscription>);
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(), { timeout: 3000 });
    await userEvent.click(screen.getByText('location-limit-upgrade-premium-cta'));
    expect(mockOpenUpgrade).toHaveBeenCalledTimes(1);
    expect(mockOpenUpgrade.mock.calls[0]![1]).toBe('premium');
  });

  it('closes the details modal through the header close control', async () => {
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(), { timeout: 3000 });
    await userEvent.click(screen.getAllByRole('button', { name: 'multi-store-btn-details-label' })[0]!);
    const dialog = await screen.findByRole('dialog');
    // The footer's Close calls setDetailsStore(null) directly; the header X goes
    // through Modal's own onClose after its exit fade, which is what :445 owns.
    const closer = dialog.querySelector('.modal-close-btn') as HTMLElement;
    await userEvent.click(closer);
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull(), { timeout: 3000 });
  });
});

// ── Online-terminal freshness window ─────────────────────────────────
//
// The dashboard stat and TerminalStatusPanel each carried their own
// isOnline copy; the panel's was made symmetric (a far-future heartbeat
// from a skewed writer clock is not fresh), the dashboard's stayed
// one-sided, so the same dead terminal read offline in the panel and
// online in the stat above it. These pin the stat to the panel's window.
describe('MultiStoreDashboardScreen — online terminal freshness', () => {
  beforeEach(() => {
    mockListStores.mockReset().mockResolvedValue(sampleStores);
    mockListTerminals.mockReset();
    mockGetPrefix.mockReset().mockResolvedValue(null);
    mockSetPrefix.mockReset().mockResolvedValue(null);
    mockSetPrimary.mockReset().mockResolvedValue({ id: 'store-2' });
    mockDeleteStore.mockReset().mockResolvedValue(undefined);
    shell.tablet = false;
  });

  async function onlineStatFor(lastSeenAts: Array<string | null>): Promise<string | null | undefined> {
    mockListTerminals.mockResolvedValue(
      lastSeenAts.map((lastSeenAt, i) => ({
        ...sampleTerminals[0],
        id: `term-fresh-${i}`,
        name: `Register fresh ${i}`,
        deviceId: `dev-term-fresh-${i}`,
        lastSeenAt,
      })),
    );
    render(<MultiStoreDashboardScreen />);
    await waitFor(() => expect(screen.getByText('Main Street')).toBeInTheDocument(), { timeout: 3000 });
    // Stat order: total stores, active terminals, ONLINE terminals, total terminals.
    return document.querySelectorAll('.multi-store-stat-value')[2]?.textContent;
  }

  it('does not count a far-future heartbeat as online', async () => {
    // A writer clock two hours ahead: unbounded, the negative age passes a
    // one-sided `< 5min` check until real time catches up, masking a dead
    // terminal as online in the stat.
    const twoHoursAhead = new Date(Date.now() + 2 * 3_600_000).toISOString();
    expect(await onlineStatFor([twoHoursAhead])).toBe('0');
  });

  it('still counts a heartbeat slightly ahead of this clock as online', async () => {
    // Small writer/viewer clock skew is normal; within the online window
    // either side of now the terminal is fresh, not penalised for skew.
    const twoMinAhead = new Date(Date.now() + 2 * 60_000).toISOString();
    expect(await onlineStatFor([twoMinAhead])).toBe('1');
  });

  it('does not count a stale heartbeat as online', async () => {
    const tenMinAgo = new Date(Date.now() - 10 * 60_000).toISOString();
    expect(await onlineStatFor([tenMinAgo])).toBe('0');
  });

  it('does not count null or unparseable heartbeats as online', async () => {
    expect(await onlineStatFor([null, 'not-a-timestamp'])).toBe('0');
  });
});
