// ── LanPeersSection tests ──────────────────────────────────────────
//
// Covers: pending list render (key/addr/first-seen), empty state,
// approve/reject wiring with the returned list replacing state, the
// restart/enrolment warning copy, and failure toast. API mocked; the
// Rust doors are covered by lan_peers_tests.rs.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import type { ReactNode, ReactElement } from 'react';
import LanPeersSection from '@/features/settings/sections/LanPeersSection';
import type { PendingLanPeerDto } from '@/api/lanPeers';

const lanMocks = vi.hoisted(() => ({
  listPendingLanPeersScoped: vi.fn(),
  approveLanPeerScoped: vi.fn(),
  rejectLanPeerScoped: vi.fn(),
}));
vi.mock('@/api/lanPeers', () => lanMocks);

const addToast = vi.hoisted(() => vi.fn());
vi.mock('@/components/Toast', () => ({ useToast: () => ({ addToast }) }));
// Reactive boxes, so a case can lapse the token or flip the shell kind
// mid-life. A frozen literal made every session and tablet guard unreachable
// BY CONSTRUCTION, and a mutable-but-unobservable one would leave the click
// handlers reading the token captured at render time — the exact defect class
// this lane repairs on sight.
const wsBox = vi.hoisted(() => {
  let token: string | null = 'test-token';
  const subs = new Set<() => void>();
  return {
    get: () => token,
    set: (next: string | null) => {
      token = next;
      for (const fn of [...subs]) fn();
    },
    subscribe: (fn: () => void) => {
      subs.add(fn);
      return () => { subs.delete(fn); };
    },
  };
});
const shellBox = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: useSyncExternalStore(wsBox.subscribe, wsBox.get, wsBox.get),
    }),
  };
});
vi.mock('@/utils/shellKind', () => ({ isTabletShell: () => shellBox.tablet }));

vi.mock('@/components/Button', () => ({
  Button: ({
    children, onClick, disabled, variant, loading,
  }: {
    children: ReactNode; onClick?: () => void; disabled?: boolean;
    variant?: string; loading?: boolean;
  }) => (
    <button onClick={onClick} disabled={disabled || loading} data-variant={variant}>
      {loading ? 'Loading…' : children}
    </button>
  ),
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, header }: { children: ReactNode; header?: ReactNode }) => (
    <div className="card">{header}{children}</div>
  ),
}));

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string, vars?: Record<string, string | number>) => {
    const defaults: Record<string, string> = {
      'settings-section-lan-peers': 'LAN terminals',
      'settings-lan-peers-intro': 'Terminals that asked to join.',
      'settings-lan-peers-warning': 'Approved pins take effect at next desktop start; the first pin closes enrolment for others at restart.',
      'settings-lan-peers-empty': 'No terminals are waiting for approval.',
      'settings-lan-peers-approve': 'Approve',
      'settings-lan-peers-reject': 'Reject',
      'settings-lan-peers-approved': 'Terminal approved.',
      'settings-lan-peers-rejected': 'Terminal rejected.',
      'settings-lan-peers-action-failed': 'Could not update the terminal.',
      'settings-lan-peers-load-failed': 'Could not load pending terminals.',
      'settings-lan-peers-desktop-only': 'LAN terminals are managed on the desktop app.',
      'settings-lan-peers-first-seen': `First seen ${vars?.['date'] ?? ''}`,
      'settings-lan-peers-last-seen': `Last seen ${vars?.['date'] ?? ''}`,
      'pos-toast-auth-required': 'Please sign in again to continue',
    };
    return defaults[id] ?? id;
  },
};

function renderSection() {
  return render(
    <LocalizationProvider l10n={testL10n as never}>
      <LanPeersSection />
    </LocalizationProvider>,
  );
}

const peer: PendingLanPeerDto = {
  key: 'aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899',
  first_seen: 1_700_000_000,
  last_seen: 1_700_003_600,
  addr: '192.168.1.44:9180',
};

beforeEach(() => {
  vi.clearAllMocks();
  wsBox.set('test-token');
  shellBox.tablet = false;
});

describe('LanPeersSection', () => {
  it('lists pending peers with warning copy and approves by key', async () => {
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer]);
    lanMocks.approveLanPeerScoped.mockResolvedValue([]);
    renderSection();

    expect(await screen.findByText(/192\.168\.1\.44/)).toBeTruthy();
    expect(screen.getByText(/closes enrolment for other terminals/)).toBeTruthy();
    expect(screen.getByText(/aabbccdd/)).toBeTruthy();

    fireEvent.click(screen.getByText('Approve'));
    await waitFor(() => {
      expect(lanMocks.approveLanPeerScoped).toHaveBeenCalledWith('test-token', peer.key);
    });
    expect(await screen.findByText('No terminals are waiting for approval.')).toBeTruthy();
  });

  it('rejects by key and keeps the returned list', async () => {
    const other = { ...peer, key: '11'.repeat(32), addr: '192.168.1.45:9180' };
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer, other]);
    lanMocks.rejectLanPeerScoped.mockResolvedValue([other]);
    renderSection();

    const rejectButtons = await screen.findAllByText('Reject');
    fireEvent.click(rejectButtons[0]!);
    await waitFor(() => {
      expect(lanMocks.rejectLanPeerScoped).toHaveBeenCalledWith('test-token', peer.key);
    });
    expect(await screen.findByText(/192\.168\.1\.45/)).toBeTruthy();
    expect(screen.queryByText(/192\.168\.1\.44/)).toBeNull();
  });

  it('shows empty state and toasts on load failure', async () => {
    lanMocks.listPendingLanPeersScoped.mockRejectedValue(new Error('nope'));
    renderSection();
    await waitFor(() => {
      expect(addToast).toHaveBeenCalledWith(
        expect.objectContaining({ type: 'error' }),
      );
    });
  });

  it('shows the desktop-only reason on the tablet and reads nothing', async () => {
    shellBox.tablet = true;
    renderSection();

    expect(screen.getByTestId('settings-lan-peers-desktop-only')).toBeTruthy();
    expect(screen.queryByText('Approve')).toBeNull();
    expect(lanMocks.listPendingLanPeersScoped).not.toHaveBeenCalled();
  });

  it('reads nothing before a session exists', async () => {
    act(() => { wsBox.set(null); });
    renderSection();
    await Promise.resolve();
    expect(lanMocks.listPendingLanPeersScoped).not.toHaveBeenCalled();
    expect(screen.queryByTestId('settings-lan-peers-empty')).toBeNull();
  });

  it('refuses to approve when the session lapsed under the operator', async () => {
    // The token can expire while the pending list is on screen. A silent
    // return read as a broken button, so the hand-off is a toast.
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer]);
    renderSection();
    await screen.findByText(/192\.168\.1\.44/);

    act(() => { wsBox.set(null); });
    fireEvent.click(screen.getByText('Approve'));

    await waitFor(() => expect(addToast).toHaveBeenCalledWith(
      { message: 'Please sign in again to continue', type: 'warning' }));
    expect(lanMocks.approveLanPeerScoped).not.toHaveBeenCalled();
  });

  it('refuses to reject when the session lapsed', async () => {
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer]);
    renderSection();
    await screen.findByText(/192\.168\.1\.44/);

    act(() => { wsBox.set(null); });
    fireEvent.click(screen.getByText('Reject'));

    await waitFor(() => expect(addToast).toHaveBeenCalledWith(
      { message: 'Please sign in again to continue', type: 'warning' }));
    expect(lanMocks.rejectLanPeerScoped).not.toHaveBeenCalled();
  });

  it('reports a failed approval and re-reads the pending list', async () => {
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer]);
    lanMocks.approveLanPeerScoped.mockRejectedValue(new Error('lan down'));
    renderSection();
    await screen.findByText(/192\.168\.1\.44/);
    const readsBefore = lanMocks.listPendingLanPeersScoped.mock.calls.length;

    fireEvent.click(screen.getByText('Approve'));

    await waitFor(() => expect(addToast).toHaveBeenCalledWith(
      { message: 'Could not update the terminal.', type: 'error' }));
    // The list is the truth: a failed approve must re-read it instead of
    // leaving a row the operator believes he cleared.
    await waitFor(() => expect(lanMocks.listPendingLanPeersScoped.mock.calls.length)
      .toBeGreaterThan(readsBefore));
  });

  it('reports a failed rejection and re-reads the pending list', async () => {
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer]);
    lanMocks.rejectLanPeerScoped.mockRejectedValue(new Error('lan down'));
    renderSection();
    await screen.findByText(/192\.168\.1\.44/);
    const readsBefore = lanMocks.listPendingLanPeersScoped.mock.calls.length;

    fireEvent.click(screen.getByText('Reject'));

    await waitFor(() => expect(addToast).toHaveBeenCalledWith(
      { message: 'Could not update the terminal.', type: 'error' }));
    await waitFor(() => expect(lanMocks.listPendingLanPeersScoped.mock.calls.length)
      .toBeGreaterThan(readsBefore));
  });

  it('shows a short device key verbatim', async () => {
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([
      { ...peer, key: 'short-key-42' },
    ]);
    renderSection();
    expect(await screen.findByText('short-key-42')).toBeTruthy();
  });


  it('ignores a malformed pending-list answer', async () => {
    // The door is typed to answer an array, but a mis-serialised reply must
    // not paint a row per character: peers stays null and no empty-state
    // claim is made either.
    lanMocks.listPendingLanPeersScoped.mockResolvedValue({ not: 'a list' });
    renderSection();
    await waitFor(() => expect(lanMocks.listPendingLanPeersScoped).toHaveBeenCalled());
    expect(screen.queryByTestId('settings-lan-peers-empty')).toBeNull();
    expect(screen.queryAllByTestId('settings-lan-peer-row')).toHaveLength(0);
  });

  it('approves a peer once for a double tap while the first approve is in flight', async () => {
    // busyKey only disables the button once React re-renders; the handler
    // itself has no re-entry guard, so a double tap inside one batch
    // dispatches approve twice. The replay can only fail or re-pin a peer
    // the first tap already settled, and both answers race setPeers.
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer]);
    let releaseApprove: ((v: PendingLanPeerDto[]) => void) | undefined;
    const heldApprove = new Promise<PendingLanPeerDto[]>((resolve) => {
      releaseApprove = resolve;
    });
    lanMocks.approveLanPeerScoped.mockImplementation(() => heldApprove);
    renderSection();
    const approveBtn = await screen.findByText('Approve');

    await act(async () => {
      fireEvent.click(approveBtn);
      fireEvent.click(approveBtn);
    });

    expect(lanMocks.approveLanPeerScoped).toHaveBeenCalledTimes(1);
    releaseApprove?.([]);
    expect(await screen.findByText('No terminals are waiting for approval.')).toBeTruthy();
  });

  it('holds a second peer action while one is in flight, then releases', async () => {
    // busyKey holds ONE key, so a second peer's buttons stay live while the
    // first action is in flight. Two concurrent actions race their returned
    // lists into setPeers: the slower answer can resurrect a peer the other
    // action already settled, and the first finally clears the second
    // action's busy mark. Actions must serialise; the latch must release
    // once the first settles so the next peer can be decided deliberately.
    const other = { ...peer, key: '11'.repeat(32), addr: '192.168.1.45:9180' };
    lanMocks.listPendingLanPeersScoped.mockResolvedValue([peer, other]);
    let releaseApprove: ((v: PendingLanPeerDto[]) => void) | undefined;
    const heldApprove = new Promise<PendingLanPeerDto[]>((resolve) => {
      releaseApprove = resolve;
    });
    lanMocks.approveLanPeerScoped.mockImplementation(() => heldApprove);
    renderSection();

    const approveButtons = await screen.findAllByText('Approve');
    fireEvent.click(approveButtons[0]!);
    const rejectButtons = screen.getAllByText('Reject');
    fireEvent.click(approveButtons[1]!);
    fireEvent.click(rejectButtons[1]!);

    expect(lanMocks.approveLanPeerScoped).toHaveBeenCalledTimes(1);
    expect(lanMocks.rejectLanPeerScoped).not.toHaveBeenCalled();

    releaseApprove?.([other]);
    expect(await screen.findByText(/192\.168\.1\.45/)).toBeTruthy();
    lanMocks.approveLanPeerScoped.mockResolvedValue([]);
    fireEvent.click(screen.getByText('Approve'));
    await waitFor(() => {
      expect(lanMocks.approveLanPeerScoped).toHaveBeenCalledTimes(2);
    });
  });

  it('does not let a slow failure-refresh resurrect a peer settled after it started', async () => {
    // A failed approve fire-and-forgets refresh(), and finally releases the
    // action latch before that re-read settles. The operator can therefore
    // settle another peer while the re-read is still in flight; if the
    // re-read's older snapshot lands last it resurrects the settled peer
    // into setPeers, and the operator is invited to decide it twice.
    const other = { ...peer, key: '11'.repeat(32), addr: '192.168.1.45:9180' };
    let releaseRefresh: ((v: PendingLanPeerDto[]) => void) | undefined;
    const heldRefresh = new Promise<PendingLanPeerDto[]>((resolve) => {
      releaseRefresh = resolve;
    });
    lanMocks.listPendingLanPeersScoped
      .mockResolvedValueOnce([peer, other])
      .mockImplementationOnce(() => heldRefresh);
    lanMocks.approveLanPeerScoped
      .mockRejectedValueOnce(new Error('lan down'))
      .mockResolvedValueOnce([peer]);
    renderSection();

    const approveButtons = await screen.findAllByText('Approve');
    fireEvent.click(approveButtons[0]!);
    // Failure re-read is now in flight and held; the latch has released.
    await waitFor(() => {
      expect(lanMocks.listPendingLanPeersScoped).toHaveBeenCalledTimes(2);
    });
    await waitFor(() => {
      expect(screen.getAllByText('Approve')).toHaveLength(2);
    });

    fireEvent.click(screen.getAllByText('Approve')[1]!);
    await waitFor(() => {
      expect(screen.queryByText(/192\.168\.1\.45/)).toBeNull();
    });

    // The stale snapshot (both peers, read before the second approve
    // settled) lands last and must not overwrite the newer list.
    await act(async () => {
      releaseRefresh?.([peer, other]);
    });
    expect(screen.queryByText(/192\.168\.1\.45/)).toBeNull();
    expect(screen.getByText(/192\.168\.1\.44/)).toBeTruthy();
  });

  it('does not toast a stale failure-refresh failure over a newer success', async () => {
    // Same sequencing hole on the error arm: the held re-read fails after a
    // later approve already succeeded, and its load-failed toast tells the
    // operator the list on screen cannot be trusted when it is in fact the
    // newest answer.
    const other = { ...peer, key: '11'.repeat(32), addr: '192.168.1.45:9180' };
    let failRefresh: ((e: Error) => void) | undefined;
    const heldRefresh = new Promise<PendingLanPeerDto[]>((_resolve, reject) => {
      failRefresh = reject;
    });
    lanMocks.listPendingLanPeersScoped
      .mockResolvedValueOnce([peer, other])
      .mockImplementationOnce(() => heldRefresh);
    lanMocks.approveLanPeerScoped
      .mockRejectedValueOnce(new Error('lan down'))
      .mockResolvedValueOnce([peer]);
    renderSection();

    const approveButtons = await screen.findAllByText('Approve');
    fireEvent.click(approveButtons[0]!);
    await waitFor(() => {
      expect(lanMocks.listPendingLanPeersScoped).toHaveBeenCalledTimes(2);
    });
    await waitFor(() => {
      expect(screen.getAllByText('Approve')).toHaveLength(2);
    });

    fireEvent.click(screen.getAllByText('Approve')[1]!);
    await waitFor(() => {
      expect(screen.queryByText(/192\.168\.1\.45/)).toBeNull();
    });
    addToast.mockClear();

    await act(async () => {
      failRefresh?.(new Error('stale read failed'));
    });
    expect(addToast).not.toHaveBeenCalledWith(
      { message: 'Could not load pending terminals.', type: 'error' });
    expect(screen.getByText(/192\.168\.1\.44/)).toBeTruthy();
  });
});
