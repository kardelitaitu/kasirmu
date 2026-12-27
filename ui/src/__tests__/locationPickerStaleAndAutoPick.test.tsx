import { describe, expect, it, vi, beforeEach } from 'vitest';
import { useState } from 'react';
import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import inventoryFtl from '@/locales/inventory.ftl?raw';
import LocationPicker from '@/features/inventory/LocationPicker';

// ── A REACTIVE workspace context ───────────────────────────────────
// The sibling suite pins sessionToken to a literal, which makes the
// no-session half of load() unreachable by construction. This file owns a
// store so a case can mount without a session and then hand one over.
const boxes = vi.hoisted(() => ({
  state: { token: 'tok-1' as string | null,
  },
  subs: new Set<() => void>(),
}));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => {
      const token = useSyncExternalStore(
        (cb: () => void) => {
          boxes.subs.add(cb);
          return () => {
            boxes.subs.delete(cb);
          };
        },
        () => boxes.state.token,
      );
      return {
        sessionToken: token,
        activeInstance: { instance_id: 'inst-1', type_key: 'store-pos' },
      };
    },
    useWorkspaceScope: () => null,
  };
});

const mockListLocations = vi.fn();
const mockGetWorkspaceLocations = vi.fn();

vi.mock('@/api/inventory', async (importOriginal) => {
  // eslint-disable-next-line @typescript-eslint/consistent-type-imports
  const actual = await importOriginal<typeof import('@/api/inventory')>();
  return {
    ...actual,
    listInventoryLocations: (...args: unknown[]) => mockListLocations(...args),
    getWorkspaceLocations: (...args: unknown[]) => mockGetWorkspaceLocations(...args),
  };
});

interface PickerLoc {
  id: string;
  name: string;
  type: string;
  description: string;
  is_active: boolean;
  is_primary?: boolean;
  created_at: string;
  updated_at: string;
}

const loc = (id: string, name: string, isPrimary = false): PickerLoc => ({
  id,
  name,
  type: 'store',
  description: '',
  is_active: true,
  is_primary: isPrimary,
  created_at: '2026-01-01T00:00:00Z',
  updated_at: '2026-01-01T00:00:00Z',
});

function setToken(token: string | null) {
  boxes.state.token = token;
  for (const cb of boxes.subs) cb();
}

function RefreshKeyHarness({ onChange }: { onChange: (id: string, name: string) => void }) {
  const [refreshKey, setRefreshKey] = useState(0);
  return (
    <>
      <button type="button" onClick={() => setRefreshKey((k) => k + 1)}>
        bump-refresh
      </button>
      <LocationPicker value="loc-warehouse" onChange={onChange} refreshKey={refreshKey} />
    </>
  );
}

describe('LocationPicker — session, ordering and stale answers (round 154)', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    boxes.state.token = 'tok-1';
    boxes.subs.clear();
    mockListLocations.mockResolvedValue([loc('loc-warehouse', 'Warehouse A'), loc('loc-store', 'Store Front')]);
    mockGetWorkspaceLocations.mockResolvedValue([]);
  });

  it('reads nothing and renders nothing without a session, then loads when one arrives', async () => {
    boxes.state.token = null;
    const onChange = vi.fn();
    await renderWithProviders(<LocationPicker value="" onChange={onChange} />, inventoryFtl);

    expect(mockListLocations).not.toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: /select inventory location/i })).not.toBeInTheDocument();
    expect(onChange).not.toHaveBeenCalled();

    await act(async () => {
      setToken('tok-2');
    });
    await waitFor(() => {
      expect(mockListLocations).toHaveBeenCalledWith('tok-2');
    });
    await waitFor(() => {
      expect(onChange).toHaveBeenCalledWith('loc-warehouse', 'Warehouse A');
    });
  });

  it('drops a workspace-binding answer that lands after the refresh moved on', async () => {
    const user = userEvent.setup();
    let releaseOldBindings!: (v: unknown[]) => void;
    const oldBindings = new Promise<unknown[]>((r) => {
      releaseOldBindings = r;
    });
    mockListLocations.mockReset();
    mockListLocations
      .mockResolvedValueOnce([loc('loc-warehouse', 'Warehouse A'), loc('loc-old', 'Old Depot')])
      .mockResolvedValueOnce([loc('loc-warehouse', 'Warehouse A (renamed)')]);
    mockGetWorkspaceLocations.mockReset();
    mockGetWorkspaceLocations.mockReturnValueOnce(oldBindings).mockResolvedValueOnce([]);

    await renderWithProviders(<RefreshKeyHarness onChange={vi.fn()} />, inventoryFtl);
    await waitFor(() => {
      expect(mockGetWorkspaceLocations).toHaveBeenCalledTimes(1);
    });

    await user.click(screen.getByRole('button', { name: 'bump-refresh' }));
    await waitFor(() => {
      expect(mockGetWorkspaceLocations).toHaveBeenCalledTimes(2);
    });
    await waitFor(() => {
      expect(screen.getByText('Warehouse A (renamed)')).toBeInTheDocument();
    });

    await act(async () => {
      releaseOldBindings([{ location_id: 'loc-old', is_primary: false, allow_negative_stock: false }]);
    });
    expect(screen.queryByText('Old Depot')).not.toBeInTheDocument();
    expect(screen.getByText('Warehouse A (renamed)')).toBeInTheDocument();
  });

  it('drops a stale failure that lands after a newer read succeeded', async () => {
    const user = userEvent.setup();
    let rejectFirst!: (e: unknown) => void;
    const first = new Promise<unknown[]>((_r, reject) => {
      rejectFirst = reject;
    });
    mockListLocations.mockReset();
    mockListLocations.mockReturnValueOnce(first).mockResolvedValueOnce([loc('loc-warehouse', 'Warehouse A')]);

    await renderWithProviders(<RefreshKeyHarness onChange={vi.fn()} />, inventoryFtl);
    await waitFor(() => {
      expect(mockListLocations).toHaveBeenCalledTimes(1);
    });
    await user.click(screen.getByRole('button', { name: 'bump-refresh' }));
    await waitFor(() => {
      expect(screen.getByText('Warehouse A')).toBeInTheDocument();
    });

    await act(async () => {
      rejectFirst(new Error('db is locked'));
    });
    expect(screen.queryByText('Failed to load locations')).not.toBeInTheDocument();
  });

  it('auto-picks the primary location when nothing is selected yet', async () => {
    mockListLocations.mockResolvedValue([
      loc('loc-store', 'Store Front', false),
      loc('loc-warehouse', 'Warehouse A', true),
    ]);
    const onChange = vi.fn();
    await renderWithProviders(<LocationPicker value="" onChange={onChange} />, inventoryFtl);

    await waitFor(() => {
      expect(onChange).toHaveBeenCalledWith('loc-warehouse', 'Warehouse A');
    });
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('falls back to the first returned location when none is primary', async () => {
    mockListLocations.mockResolvedValue([loc('loc-z', 'Zulu Hub'), loc('loc-a', 'Alpha Depot')]);
    const onChange = vi.fn();
    await renderWithProviders(<LocationPicker value="" onChange={onChange} />, inventoryFtl);

    await waitFor(() => {
      expect(onChange).toHaveBeenCalledWith('loc-z', 'Zulu Hub');
    });
  });

  it('never re-picks once a value exists, even if the fresh list is primary elsewhere', async () => {
    mockListLocations.mockResolvedValue([loc('loc-other', 'Other Store', true)]);
    const onChange = vi.fn();
    await renderWithProviders(<LocationPicker value="loc-warehouse" onChange={onChange} />, inventoryFtl);

    await waitFor(() => {
      expect(mockListLocations).toHaveBeenCalledTimes(1);
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(onChange).not.toHaveBeenCalled();
  });

  it('re-seeds the highlight from the selection after the trigger closes the dropdown', async () => {
    const user = userEvent.setup();
    mockListLocations.mockResolvedValue([loc('loc-store', 'Store Front'), loc('loc-warehouse', 'Warehouse A')]);
    await renderWithProviders(<LocationPicker value="loc-store" onChange={vi.fn()} />, inventoryFtl);
    const trigger = await screen.findByRole('button', { name: /select inventory location/i });

    await user.click(trigger);
    const listbox = await screen.findByRole('listbox');
    expect(listbox).toHaveAttribute('aria-activedescendant', 'location-picker-option-loc-store');

    await user.keyboard('{ArrowDown}');
    await waitFor(() => {
      expect(screen.getByRole('listbox')).toHaveAttribute('aria-activedescendant', 'location-picker-option-loc-warehouse');
    });

    await user.click(trigger);
    await waitFor(() => {
      expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
    });

    await user.click(trigger);
    await waitFor(() => {
      expect(screen.getByRole('listbox')).toHaveAttribute('aria-activedescendant', 'location-picker-option-loc-store');
    });
  });
});
