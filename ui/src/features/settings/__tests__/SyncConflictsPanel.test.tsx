import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { SyncConflictsPanel } from '../SyncConflictsPanel';
import {
  listRemoteFailuresScoped,
  requeueRemoteFailureScoped,
  type RemoteSyncFailureDto,
} from '@/api/offline';

vi.mock('@/api/offline', () => ({
  listRemoteFailuresScoped: vi.fn(),
  requeueRemoteFailureScoped: vi.fn(),
}));

// A MUTABLE box rather than a frozen literal: the session guards below (the list
// read, the row requeue and the batch requeue) can only be reached by a token that
// LAPSES after the list has loaded, and a frozen mock makes every one of them
// unreachable by construction.
const wsBox = vi.hoisted(() => ({ token: 'test-token' }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsBox.token }),
  useWorkspaceScope: () => null,
}));

const mockL10n = {
  getString: (id: string, vars?: Record<string, unknown> | null) => {
    const map: Record<string, string> = {
      'sync-conflicts-panel-title': 'Quarantined Sync Conflicts',
      'sync-conflicts-panel-empty': 'No dead-lettered conflicts.',
      'sync-conflicts-panel-table-aria': 'Quarantined conflicts table',
      'sync-conflicts-loading': 'Loading…',
      'sync-conflicts-col-action': 'Action',
      'sync-conflicts-col-attempts': 'Attempts',
      'sync-conflicts-col-error': 'Last Error',
      'sync-conflicts-col-actions': 'Actions',
      'sync-conflicts-retry': 'Retry',
      'sync-conflicts-retrying': 'Retrying…',
      'sync-conflicts-retry-aria': `Retry sync for item ${vars?.['id'] ?? ''}`,
      'sync-conflicts-requeue-all': 'Requeue All',
      'sync-conflicts-requeueing-all': 'Requeueing…',
      'sync-conflicts-requeue-all-aria': 'Requeue all quarantined sync conflicts',
      'sync-conflicts-payload-inspect': 'Inspect',
      'sync-conflicts-payload-hide': 'Hide',
      'sync-conflicts-payload-inspect-aria': `Inspect payload for item ${vars?.['id'] ?? ''}`,
      'sync-conflicts-payload-hide-aria': `Hide payload for item ${vars?.['id'] ?? ''}`,
      // The payload block's own heading (settings.ftl:1287). It was the last hole
      // this map was BLESSED to have: scripts/l10n-map-baseline.json carried it as
      // a known miss, so the panel's heading rendered the raw id in every case.
      'sync-conflicts-payload-title': 'JSON Payload',
      'sync-conflicts-payload-copy': 'Copy JSON',
      'sync-conflicts-payload-copied': 'Copied!',
      'sync-conflicts-badge-aria': `${vars?.['count'] ?? ''} quarantined sync conflicts`,
      // Round 220 replaced `setError(String(e))` with l10nErrorMessage, which resolves
      // a typed AppError to the shared app-error-* copy and falls back to the screen's
      // own key. Both are stubbed here so a test can tell which arm fired.
      'sync-conflicts-load-failed': 'Could not load the quarantined conflicts',
      'sync-conflicts-requeue-failed': 'Could not requeue this conflict',
      'sync-conflicts-requeue-partial': 'Some conflicts could not be requeued',
      'app-error-generic': 'Something went wrong. Please try again.',
      'app-error-validation': 'Please check the information you entered and try again.',
    };
    return map[id] ?? id;
  },
};

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({ l10n: mockL10n }),
  Localized: ({ children }: { children: React.ReactNode }) => children,
}));

describe('SyncConflictsPanel', () => {
  const mockFailures: RemoteSyncFailureDto[] = [
    {
      itemId: 'item-1',
      action: 'sale.create',
      payload: '{}',
      attempts: 5,
      lastError: 'Inventory constraint violated',
      deadLettered: true,
    },
    {
      itemId: 'item-2',
      action: 'stock.adjust',
      payload: '{}',
      attempts: 1,
      lastError: 'Connection timeout',
      deadLettered: false,
    },
  ];

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('renders loading state initially and then empty state when no dead-letters exist', async () => {
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce([
      {
        itemId: 'item-transient',
        action: 'sale.create',
        payload: '{}',
        attempts: 1,
        lastError: null as unknown as string,
        deadLettered: false,
      },
    ]);

    render(<SyncConflictsPanel />);

    expect(screen.getByText('Loading…')).toBeInTheDocument();

    await waitFor(() => {
      expect(screen.getByText('No dead-lettered conflicts.')).toBeInTheDocument();
    });
  });

  it('renders dead-lettered conflicts table filtering out non-dead-lettered items', async () => {
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce(mockFailures);

    render(<SyncConflictsPanel />);

    await waitFor(() => {
      expect(screen.getByText('Quarantined Sync Conflicts')).toBeInTheDocument();
    });

    expect(screen.getByText('sale.create')).toBeInTheDocument();
    expect(screen.getByText('5')).toBeInTheDocument();
    expect(screen.getAllByText('Inventory constraint violated')[0]).toBeInTheDocument();

    // item-2 has deadLettered = false, so it should not appear in the dead-lettered list
    expect(screen.queryByText('stock.adjust')).not.toBeInTheDocument();
  });

  it('handles requeue action and reloads failure list', async () => {
    const user = userEvent.setup();
    const onRequeueSuccess = vi.fn();

    vi.mocked(listRemoteFailuresScoped)
      .mockResolvedValueOnce(mockFailures)
      .mockResolvedValueOnce([]); // empty after requeue

    vi.mocked(requeueRemoteFailureScoped).mockResolvedValueOnce(undefined);

    render(<SyncConflictsPanel onRequeueSuccess={onRequeueSuccess} />);

    await waitFor(() => {
      expect(screen.getByText('sale.create')).toBeInTheDocument();
    });

    const retryBtn = screen.getByRole('button', { name: 'Retry sync for item item-1' });
    await user.click(retryBtn);

    expect(requeueRemoteFailureScoped).toHaveBeenCalledWith('test-token', 'item-1');

    await waitFor(() => {
      expect(onRequeueSuccess).toHaveBeenCalledTimes(1);
      expect(screen.getByText('No dead-lettered conflicts.')).toBeInTheDocument();
    });
  });

  it('renders error alert when loading fails', async () => {
    vi.mocked(listRemoteFailuresScoped).mockRejectedValueOnce(new Error('Network failure'));

    render(<SyncConflictsPanel />);

    await waitFor(() => {
      // Same rule on the list-load path, which was the THIRD raw-rejection site in
      // this panel and the one a whole-suite run found after the first two were fixed.
      expect(screen.getByRole('alert')).toHaveTextContent('Could not load the quarantined conflicts');
      expect(screen.getByRole('alert')).not.toHaveTextContent('Network failure');
    });
  });

  it('renders error alert when requeue fails', async () => {
    const user = userEvent.setup();
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce(mockFailures);
    vi.mocked(requeueRemoteFailureScoped).mockRejectedValueOnce(new Error('Requeue failed'));

    render(<SyncConflictsPanel />);

    await waitFor(() => {
      expect(screen.getByText('sale.create')).toBeInTheDocument();
    });

    const retryBtn = screen.getByRole('button', { name: 'Retry sync for item item-1' });
    await user.click(retryBtn);

    await waitFor(() => {
      // The raw rejection must NOT reach the operator; the screen's own key is the
      // fallback for an untyped Error, which is what `new Error('Requeue failed')` is.
      expect(screen.getByRole('alert')).toHaveTextContent('Could not requeue this conflict');
      expect(screen.getByRole('alert')).not.toHaveTextContent('Requeue failed');
    });
  });

  it('toggles payload inspection for an item', async () => {
    const user = userEvent.setup();
    const failuresWithPayload: RemoteSyncFailureDto[] = [
      {
        itemId: 'item-payload',
        action: 'sale.create',
        payload: '{"orderId":"12345","amount":50000}',
        attempts: 3,
        lastError: 'Conflict',
        deadLettered: true,
      },
    ];
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce(failuresWithPayload);

    render(<SyncConflictsPanel />);

    await waitFor(() => {
      expect(screen.getByText('sale.create')).toBeInTheDocument();
    });

    expect(screen.queryByTestId('payload-view-item-payload')).not.toBeInTheDocument();

    const inspectBtn = screen.getByRole('button', { name: 'Inspect payload for item item-payload' });
    await user.click(inspectBtn);

    expect(screen.getByTestId('payload-view-item-payload')).toBeInTheDocument();
    expect(screen.getByText(/"orderId": "12345"/)).toBeInTheDocument();

    const hideBtn = screen.getByRole('button', { name: 'Hide payload for item item-payload' });
    await user.click(hideBtn);

    expect(screen.queryByTestId('payload-view-item-payload')).not.toBeInTheDocument();
  });

  it('handles requeue all when multiple dead-lettered items exist', async () => {
    const user = userEvent.setup();
    const onRequeueSuccess = vi.fn();
    const multiDeadLetters: RemoteSyncFailureDto[] = [
      {
        itemId: 'dead-1',
        action: 'sale.create',
        payload: '{}',
        attempts: 5,
        lastError: 'Err 1',
        deadLettered: true,
      },
      {
        itemId: 'dead-2',
        action: 'stock.adjust',
        payload: '{}',
        attempts: 4,
        lastError: 'Err 2',
        deadLettered: true,
      },
    ];

    vi.mocked(listRemoteFailuresScoped)
      .mockResolvedValueOnce(multiDeadLetters)
      .mockResolvedValueOnce([]);

    vi.mocked(requeueRemoteFailureScoped).mockResolvedValue(undefined);

    render(<SyncConflictsPanel onRequeueSuccess={onRequeueSuccess} />);

    await waitFor(() => {
      expect(screen.getByText('Requeue All')).toBeInTheDocument();
    });

    const requeueAllBtn = screen.getByRole('button', { name: 'Requeue all quarantined sync conflicts' });
    await user.click(requeueAllBtn);

    expect(requeueRemoteFailureScoped).toHaveBeenCalledWith('test-token', 'dead-1');
    expect(requeueRemoteFailureScoped).toHaveBeenCalledWith('test-token', 'dead-2');

    await waitFor(() => {
      expect(onRequeueSuccess).toHaveBeenCalledTimes(1);
      expect(screen.getByText('No dead-lettered conflicts.')).toBeInTheDocument();
    });
  });

  it('calls onCountChange with the count of dead-lettered items', async () => {
    const onCountChange = vi.fn();
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce(mockFailures);

    render(<SyncConflictsPanel onCountChange={onCountChange} />);

    await waitFor(() => {
      expect(onCountChange).toHaveBeenCalledWith(1);
    });
  });
});
// ── Round 105: the session guards, the batch refusal and the payload copier ──
//
// Measured dark before this block: the no-session early return of the list read,
// both no-session requeue guards, the per-row replay guard, the batch outer catch,
// and the whole copy-to-clipboard path (its handler, its 2s revert timer and the
// button that calls it).
describe('SyncConflictsPanel — guards, batch failure and payload copy', () => {
  const dead = (id: string, payload = '{}'): RemoteSyncFailureDto => ({
    itemId: id,
    action: 'sale.create',
    payload,
    attempts: 3,
    lastError: 'Conflict',
    deadLettered: true,
  });

  beforeEach(() => {
    vi.clearAllMocks();
    wsBox.token = 'test-token';
  });

  it('issues no list read at all without a session and still leaves loading', async () => {
    wsBox.token = '';
    render(<SyncConflictsPanel />);

    // The panel must not sit on 'Loading…' forever when there is no session: the
    // guard clears the spinner and returns without touching the IPC layer.
    await waitFor(() => {
      expect(screen.getByText('No dead-lettered conflicts.')).toBeInTheDocument();
    });
    expect(listRemoteFailuresScoped).not.toHaveBeenCalled();
    expect(screen.queryByText('Loading…')).not.toBeInTheDocument();
  });

  it('refuses a row requeue and a batch requeue once the session has lapsed', async () => {
    const user = userEvent.setup();
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce([dead('dead-1'), dead('dead-2')]);
    render(<SyncConflictsPanel />);

    await waitFor(() => {
      expect(screen.getByText('Requeue All')).toBeInTheDocument();
    });

    // Lapse the token, then force a re-render through a control the panel owns:
    // expanding a payload re-renders with the NEW token captured in the handlers.
    wsBox.token = '';
    await user.click(screen.getByRole('button', { name: 'Inspect payload for item dead-1' }));
    expect(screen.getByTestId('payload-view-dead-1')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Retry sync for item dead-1' }));
    await user.click(screen.getByRole('button', { name: 'Requeue all quarantined sync conflicts' }));

    expect(requeueRemoteFailureScoped).not.toHaveBeenCalled();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('sends one requeue for a replayed row tap inside a single batch', async () => {
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => {
      release = resolve;
    });
    vi.mocked(listRemoteFailuresScoped)
      .mockResolvedValueOnce([dead('dead-1')])
      .mockResolvedValueOnce([]);
    vi.mocked(requeueRemoteFailureScoped).mockReturnValue(held as never);

    render(<SyncConflictsPanel />);
    await waitFor(() => {
      expect(screen.getByText('sale.create')).toBeInTheDocument();
    });

    const retry = screen.getByRole('button', { name: 'Retry sync for item dead-1' });
    // Both taps land before React commits the disabled attribute, so the ref --
    // not the button state -- is what has to stop the replay.
    await act(async () => {
      fireEvent.click(retry);
      retry.removeAttribute('disabled');
      fireEvent.click(retry);
    });

    expect(requeueRemoteFailureScoped).toHaveBeenCalledTimes(1);
    release(undefined);
    await waitFor(() => {
      expect(screen.getByText('No dead-lettered conflicts.')).toBeInTheDocument();
    });
  });

  it('reports a throwing host callback instead of freezing the batch controls', async () => {
    const user = userEvent.setup();
    // The reload after the batch answers the SAME two rows, so the control under
    // test still exists once the finally block has run. (With an empty answer the
    // button unmounts and the re-enable is unobservable.)
    vi.mocked(listRemoteFailuresScoped).mockResolvedValue([dead('dead-1'), dead('dead-2')]);
    vi.mocked(requeueRemoteFailureScoped).mockResolvedValue(undefined);
    const onRequeueSuccess = vi.fn(() => {
      throw new Error('host callback exploded');
    });

    render(<SyncConflictsPanel onRequeueSuccess={onRequeueSuccess} />);
    await waitFor(() => {
      expect(screen.getByText('Requeue All')).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'Requeue all quarantined sync conflicts' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Could not requeue this conflict');
    expect(alert).not.toHaveTextContent('host callback exploded');
    // The finally block releases the batch latch, so the control is usable again
    // rather than stuck on 'Requeueing…' for the rest of the session.
    const button = screen.getByRole('button', { name: 'Requeue all quarantined sync conflicts' });
    expect(button).toBeEnabled();
    expect(button).toHaveTextContent('Requeue All');
  });

  it('shows a payload that is not JSON verbatim, and an empty one as an em dash', async () => {
    const user = userEvent.setup();
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce([
      dead('raw-1', 'total: 5 items'),
      dead('raw-2', ''),
    ]);

    render(<SyncConflictsPanel />);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Retry sync for item raw-1' })).toBeInTheDocument();
    });

    await user.click(screen.getByRole('button', { name: 'Inspect payload for item raw-1' }));
    expect(screen.getByTestId('payload-view-raw-1')).toHaveTextContent('total: 5 items');

    await user.click(screen.getByRole('button', { name: 'Inspect payload for item raw-2' }));
    expect(screen.getByTestId('payload-view-raw-2')).toHaveTextContent('—');
  });

  it('copies the pretty-printed payload and clears the copied label again', async () => {
    vi.useFakeTimers();
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    try {
      vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce([
        dead('copy-1', '{"orderId":"12345","amount":50000}'),
      ]);

      render(<SyncConflictsPanel />);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });

      fireEvent.click(screen.getByRole('button', { name: 'Inspect payload for item copy-1' }));
      expect(screen.getByTestId('payload-view-copy-1')).toBeInTheDocument();

      const copy = screen.getByRole('button', { name: 'Copy JSON' });
      await act(async () => {
        fireEvent.click(copy);
      });

      // The clipboard receives the INDENTED form, not the stored one-liner.
      expect(writeText).toHaveBeenCalledWith('{\n  "orderId": "12345",\n  "amount": 50000\n}');
      expect(screen.getByRole('button', { name: 'Copied!' })).toBeInTheDocument();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(screen.getByRole('button', { name: 'Copy JSON' })).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps the copy label when the clipboard refuses', async () => {
    // userEvent.setup() installs its OWN navigator.clipboard stub, so the failure
    // must be planted AFTER the setup call or it is silently replaced.
    const user = userEvent.setup();
    const writeText = vi.fn(() => Promise.reject(new Error('denied')));
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce([dead('copy-2', 'not json')]);

    render(<SyncConflictsPanel />);
    await waitFor(() => {
      expect(screen.getByText('sale.create')).toBeInTheDocument();
    });
    await user.click(screen.getByRole('button', { name: 'Inspect payload for item copy-2' }));
    await user.click(screen.getByRole('button', { name: 'Copy JSON' }));

    expect(writeText).toHaveBeenCalledWith('not json');
    // A refused clipboard is silent by design (best-effort copy): the label must not
    // claim success the operator never got.
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Copy JSON' })).toBeInTheDocument();
    });
    expect(screen.queryByRole('button', { name: 'Copied!' })).not.toBeInTheDocument();
  });

  it('treats a null answer from the list read as an empty panel', async () => {
    // The IPC layer can answer null (an empty table serialised as a missing field).
    // `result ?? []` keeps that from throwing on the .filter below it.
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce(null as never);
    render(<SyncConflictsPanel />);

    await waitFor(() => {
      expect(screen.getByText('No dead-lettered conflicts.')).toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('shows an em dash in the error column for a row with no last error', async () => {
    vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce([
      { ...dead('no-err'), lastError: null as unknown as string },
    ]);
    render(<SyncConflictsPanel />);

    await waitFor(() => {
      expect(screen.getByText('sale.create')).toBeInTheDocument();
    });
    // A row whose failure carries no message must not render 'null' or an empty
    // tooltip trigger: the cell states plainly that there is no error text.
    expect(screen.getByText('—')).toBeInTheDocument();
  });

  it('keeps the copied label on the row copied LAST when an earlier timer fires', async () => {
    vi.useFakeTimers();
    const writeText = vi.fn(() => Promise.resolve());
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    try {
      vi.mocked(listRemoteFailuresScoped).mockResolvedValueOnce([
        dead('copy-a', '{"a":1}'),
        dead('copy-b', '{"b":2}'),
      ]);

      render(<SyncConflictsPanel />);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });

      const copyIn = (id: string) =>
        screen.getByTestId('payload-view-' + id).querySelector('.sync-conflicts-copy-btn') as HTMLElement;

      fireEvent.click(screen.getByRole('button', { name: 'Inspect payload for item copy-a' }));
      fireEvent.click(copyIn('copy-a'));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });

      // The viewer is SINGLE-EXPAND, so opening B closes A. A's 2s timer still
      // runs against the newer copiedId.
      fireEvent.click(screen.getByRole('button', { name: 'Inspect payload for item copy-b' }));
      fireEvent.click(copyIn('copy-b'));

      // A's timer fires while B is the copied row: the updater must leave B alone.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1100);
      });
      expect(copyIn('copy-b')).toHaveTextContent('Copied!');

      // ...and B's own timer still clears B when its window closes.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
      });
      expect(copyIn('copy-b')).toHaveTextContent('Copy JSON');
    } finally {
      vi.useRealTimers();
    }
  });});