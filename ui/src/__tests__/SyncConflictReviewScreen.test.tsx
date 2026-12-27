// Sync-conflict review screen — the Phase 3.4 coverage the work order asked
// for and the original implementation shipped without: the severity filter
// wiring (tabs and resolved-history toggle reaching the IPC args exactly as
// the screen computes them) and the resolve action wiring (each viewer
// button sending the right payload, the refresh that follows, and the
// rejected-resolve branch).
//
// The mock seam is `@/utils/logged-invoke` — the single Tauri boundary — so
// the real `@/api/syncConflicts` client runs end to end: a command rename or
// an args-shape drift breaks here, not only in dev-mock. The tests also
// render against the real `sync.ftl` bundle, so a tab label renamed without
// its key fails too.

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import syncFtl from '@/locales/sync.ftl?raw';
import type { SyncConflictDto } from '@/api/syncConflicts';

import { SyncConflictReviewScreen } from '@/features/sync/SyncConflictReviewScreen';

const SESSION_TOKEN = 'tok-conflicts';

// A REACTIVE workspace token, not a frozen literal. The screen guards both the
// load and the resolve with `if (!sessionToken) return;`, and a constant mock
// makes those guards unreachable by construction — the round-56/97/105 harness
// defect class. The default is the live token so every pre-existing case is
// unaffected; the session cases below flip it.
const wsState = vi.hoisted(() => ({
  token: 'tok-conflicts' as string,
  subs: new Set<() => void>(),
}));

function setSessionToken(token: string) {
  wsState.token = token;
  for (const notify of wsState.subs) notify();
}

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: useSyncExternalStore(
        (onChange: () => void) => {
          wsState.subs.add(onChange);
          return () => wsState.subs.delete(onChange);
        },
        () => wsState.token,
        () => wsState.token,
      ),
    }),
  };
});

const mockInvoke = vi.hoisted(() => vi.fn());
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...args),
}));

/** Every `list_sync_conflicts_scoped` call, with its args object. */
function listCalls(): Array<{ sessionToken: string; args: Record<string, unknown> }> {
  return mockInvoke.mock.calls
    .filter((c) => c[0] === 'list_sync_conflicts_scoped')
    .map((c) => c[1] as { sessionToken: string; args: Record<string, unknown> });
}

function stubListRows(rows: SyncConflictDto[]) {
  mockInvoke.mockImplementation((cmd: string) =>
    cmd === 'list_sync_conflicts_scoped'
      ? Promise.resolve(rows)
      : Promise.resolve({ id: 'sc-1', status: 'resolved', resolution: 'local' }),
  );
}

function makeConflict(overrides: Partial<SyncConflictDto> = {}): SyncConflictDto {
  return {
    id: 'sc-1',
    entity_type: 'stock.adjusted',
    entity_id: 'SKU-42',
    local_terminal_id: 'T-A',
    local_vector: '{"T-A":2}',
    remote_vector: '{"T-B":1}',
    local_payload: '{"quantity":-5}',
    remote_payload: '{"quantity":3}',
    severity: 'high',
    status: 'open',
    resolution: null,
    resolved_by: null,
    resolved_at: null,
    created_at: '2026-09-13T08:00:00.000Z',
    ...overrides,
  };
}

function renderScreen() {
  return renderWithFluentSync(<SyncConflictReviewScreen />, syncFtl);
}

beforeEach(() => {
  mockInvoke.mockReset();
  wsState.token = SESSION_TOKEN;
  stubListRows([]);
});

describe('SyncConflictReviewScreen — severity filter wiring', () => {
  it('loads open High-severity conflicts with the session token on mount', async () => {
    stubListRows([makeConflict()]);
    renderScreen();

    // Generated bindings forward an InvokeOptions argument; unset here, so
    // the invoke mock records an explicit undefined third argument.
    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith(
        'list_sync_conflicts_scoped',
        {
          sessionToken: SESSION_TOKEN,
          args: { status: 'open', severity: 'high' },
        },
        undefined,
      ),
    );
    await waitFor(() =>
      expect(screen.getByTestId('conflict-diff-viewer')).toBeInTheDocument(),
    );
  });

  it('re-queries with the clicked severity, and "All" drops the severity filter', async () => {
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));
    const user = userEvent.setup();

    await user.click(screen.getByRole('tab', { name: 'Medium' }));
    await waitFor(() =>
      expect(listCalls().at(-1)?.args).toEqual({ status: 'open', severity: 'medium' }),
    );
    expect(screen.getByRole('tab', { name: 'Medium' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    expect(screen.getByRole('tab', { name: 'High' })).toHaveAttribute(
      'aria-selected',
      'false',
    );

    await user.click(screen.getByRole('tab', { name: 'All' }));
    await waitFor(() =>
      expect(listCalls().at(-1)?.args).toEqual({ status: 'open', severity: undefined }),
    );
  });

  it('the resolved-history toggle drops the status filter and keeps resolved rows', async () => {
    stubListRows([
      makeConflict({
        id: 'sc-old',
        status: 'resolved',
        resolution: 'remote',
        resolved_by: 'manager-1',
        resolved_at: '2026-09-13T09:00:00.000Z',
      }),
    ]);
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));

    // Even if a resolved row slips back from the server, the default open-only
    // view hides it client-side — the checkbox is the only way to see history.
    expect(screen.queryByTestId('conflict-diff-viewer')).not.toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(screen.getByRole('checkbox', { name: /Show resolved history/i }));
    await waitFor(() =>
      expect(listCalls().at(-1)?.args).toEqual({ status: undefined, severity: 'high' }),
    );
    await waitFor(() =>
      expect(screen.getByTestId('conflict-diff-viewer')).toBeInTheDocument(),
    );
  });

  it('promotes an unrecognised server severity label to the High bucket', async () => {
    // `asSeverity` is the real client function here: a typo'd or newer
    // severity must make a conflict MORE visible, never hide it under a tab
    // that filters to nothing.
    stubListRows([
      makeConflict({ severity: 'urgent' as SyncConflictDto['severity'] }),
    ]);
    renderScreen();

    await waitFor(() => expect(listCalls()).toHaveLength(1));
    const severity = document.querySelector('.conflict-diff__severity');
    expect(severity?.textContent).toBe('high');
    expect(severity?.className).toContain('conflict-diff__severity--high');
  });
});

describe('SyncConflictReviewScreen — resolve action wiring', () => {
  it('Accept Store A sends the local payload and refreshes the list', async () => {
    stubListRows([makeConflict()]);
    // After the manager resolves, the next refresh comes back empty.
    let listCallsSeen = 0;
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd !== 'list_sync_conflicts_scoped') {
        return Promise.resolve({ id: 'sc-1', status: 'resolved', resolution: 'local' });
      }
      listCallsSeen += 1;
      return Promise.resolve(listCallsSeen === 1 ? [makeConflict()] : []);
    });
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: 'Accept Store A' }));
    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith(
        'resolve_sync_conflict_scoped',
        {
          sessionToken: SESSION_TOKEN,
          args: { id: 'sc-1', resolution: '{"quantity":-5}' },
        },
        undefined,
      ),
    );
    await waitFor(() =>
      expect(screen.getByText('No conflicts to review.')).toBeInTheDocument(),
    );
    expect(listCalls()).toHaveLength(2);
  });

  it('Accept Cloud sends the remote payload', async () => {
    stubListRows([makeConflict()]);
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: 'Accept Cloud' }));
    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith(
        'resolve_sync_conflict_scoped',
        {
          sessionToken: SESSION_TOKEN,
          args: { id: 'sc-1', resolution: '{"quantity":3}' },
        },
        undefined,
      ),
    );
  });

  it('Custom Merge sends the custom marker', async () => {
    stubListRows([makeConflict()]);
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: 'Custom Merge' }));
    await waitFor(() =>
      expect(mockInvoke).toHaveBeenCalledWith(
        'resolve_sync_conflict_scoped',
        {
          sessionToken: SESSION_TOKEN,
          args: { id: 'sc-1', resolution: 'custom' },
        },
        undefined,
      ),
    );
  });

  it('a resolve rejected because another terminal won shows the notice and still refreshes', async () => {
    stubListRows([makeConflict()]);
    // The command succeeded over the wire but the row was already gone —
    // the scoped command resolves falsy.
    mockInvoke.mockImplementation((cmd: string) =>
      cmd === 'resolve_sync_conflict_scoped'
        ? Promise.resolve(null)
        : Promise.resolve([makeConflict()]),
    );
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));
    const user = userEvent.setup();

    await user.click(screen.getByRole('button', { name: 'Accept Cloud' }));
    await waitFor(() =>
      expect(
        screen.getByText(/already resolved elsewhere/i),
      ).toBeInTheDocument(),
    );
    await waitFor(() => expect(listCalls().length).toBeGreaterThanOrEqual(2));
  });
});

describe('SyncConflictReviewScreen — sessions and refusals (round 149)', () => {
  it('mounts without a session, issues no read and claims no empty board', async () => {
    wsState.token = '';
    renderScreen();

    // Nothing to await: assert the absence after a flush of the effect.
    await waitFor(() => expect(screen.getByTestId('sync-conflict-review')).toBeInTheDocument());
    expect(listCalls()).toHaveLength(0);
    // Defect proved before the fix: the empty claim rendered here, telling a
    // manager there was nothing to review on a screen that never asked.
    expect(screen.queryByText('No conflicts to review.')).toBeNull();
    expect(document.querySelector('.sync-conflict-review__loading')).toBeNull();
  });

  it('paints the localized load failure and keeps the backend text out', async () => {
    mockInvoke.mockImplementation((cmd: string) =>
      cmd === 'list_sync_conflicts_scoped'
        ? Promise.reject(new Error('db is locked'))
        : Promise.resolve(null),
    );
    renderScreen();

    await waitFor(() =>
      expect(screen.getByText('Failed to load conflicts.')).toBeInTheDocument(),
    );
    expect(screen.queryByText(/db is locked/)).toBeNull();
    // A refused read must not ALSO claim there is nothing to review.
    expect(screen.queryByText('No conflicts to review.')).toBeNull();
  });

  it('paints the localized resolve failure after a rejected write', async () => {
    stubListRows([makeConflict()]);
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));
    mockInvoke.mockImplementation((cmd: string) =>
      cmd === 'resolve_sync_conflict_scoped'
        ? Promise.reject(new Error('disk full'))
        : Promise.resolve([makeConflict()]),
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Accept Cloud' }));

    await waitFor(() =>
      expect(screen.getByText('Failed to record the resolution.')).toBeInTheDocument(),
    );
    expect(screen.queryByText(/disk full/)).toBeNull();
  });

  it('writes nothing when the session lapses after the board loaded', async () => {
    stubListRows([makeConflict()]);
    renderScreen();
    await waitFor(() => expect(listCalls()).toHaveLength(1));

    // Lapse the token and let the re-render land before the click, so the
    // handler closes over the empty token rather than the mounted one.
    setSessionToken('');
    await waitFor(() => expect(screen.getByRole('button', { name: 'Accept Cloud' })).toBeInTheDocument());

    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Accept Cloud' }));
    expect(
      mockInvoke.mock.calls.filter((c) => c[0] === 'resolve_sync_conflict_scoped'),
    ).toHaveLength(0);
  });
});
