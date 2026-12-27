import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import sharedFtl from '@/locales/shared.ftl?raw';
import type { AuditEntryDto, AuditLogPageDto } from '@/api/audit';

// ── A REACTIVE session ─────────────────────────────────────────────
// The sibling suite pins sessionToken to a literal, which makes every
// `if (!sessionToken) return` guard in the screen unreachable by
// construction. A terminal whose session lapses while the audit log is
// open is a real state, and the contract is: read nothing, write
// nothing, never claim a fresh page.
const ws = vi.hoisted(() => ({
  state: { token: 'tok' as string | null },
  subs: new Set<() => void>(),
}));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => {
      const token = useSyncExternalStore(
        (cb: () => void) => {
          ws.subs.add(cb);
          return () => {
            ws.subs.delete(cb);
          };
        },
        () => ws.state.token,
      );
      return { sessionToken: token };
    },
  };
});

const mocks = vi.hoisted(() => ({
  list: vi.fn(),
  review: vi.fn(),
  mark: vi.fn(),
  exportAudit: vi.fn(),
  exportSecurity: vi.fn(),
}));

vi.mock('@/api/audit', () => ({
  listAuditLog: () => mocks.list(),
  listAuditLogScoped: (...a: unknown[]) => mocks.list(...a),
  getAuditReviewStatusScoped: (...a: unknown[]) => mocks.review(...a),
  markAuditReviewedScoped: (...a: unknown[]) => mocks.mark(...a),
  exportAuditLogScoped: (...a: unknown[]) => mocks.exportAudit(...a),
  exportSecurityEventsScoped: (...a: unknown[]) => mocks.exportSecurity(...a),
}));

vi.mock('@/contexts/SubscriptionContext', async (importOriginal) => {
  // eslint-disable-next-line @typescript-eslint/consistent-type-imports
  const actual = await importOriginal<typeof import('@/contexts/SubscriptionContext')>();
  return {
    ...actual,
    useAdminGate: () => ({ locked: false, state: 'active' as const }),
  };
});

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'user-1', username: 'admin', role_name: 'admin', token: 'tok', role_id: 'r1', display_name: 'Admin' },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    swapSession: vi.fn(),
    isManager: true,
    isOwner: true,
    hasPermission: () => true,
  }),
}));

import AuditLogScreen from '@/features/audit/AuditLogScreen';

function makeL10n(source: string): ReactLocalization {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(source), { allowOverrides: true });
  return new ReactLocalization([bundle]);
}

const l10n = makeL10n(sharedFtl);

function makeEntry(overrides: Partial<AuditEntryDto> = {}): AuditEntryDto {
  return {
    id: 'a-1',
    user_id: 'user-1',
    action: 'sale.complete',
    target_type: 'sale',
    target_id: 'sale-1234',
    details: '{"total":50000}',
    outcome: 'success',
    created_at: '2026-07-01T12:00:00Z',
    ...overrides,
  };
}

function makePage(entries: AuditEntryDto[]): AuditLogPageDto {
  return { items: entries, total: entries.length, has_more: false };
}

async function renderScreen() {
  await renderInAct(
    <LocalizationProvider l10n={l10n}>
      <AuditLogScreen />
    </LocalizationProvider>,
  );
}

function lapseSession() {
  act(() => {
    ws.state.token = null;
    for (const cb of ws.subs) cb();
  });
}

describe('AuditLogScreen — a session that lapses while the log is open (round 156)', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    ws.state.token = 'tok';
    ws.subs.clear();
    mocks.list.mockResolvedValue(makePage([makeEntry()]));
    mocks.review.mockResolvedValue({ checkpoint: null, unreviewed_count: 0 });
    mocks.mark.mockResolvedValue(undefined);
    mocks.exportAudit.mockResolvedValue({ path: '/tmp/audit.csv', rows: 1 });
    mocks.exportSecurity.mockResolvedValue({ path: '/tmp/security.csv', rows: 1 });
  });

  it('reads nothing at all without a session', async () => {
    ws.state.token = null;
    await renderScreen();

    expect(mocks.list).not.toHaveBeenCalled();
    expect(mocks.review).not.toHaveBeenCalled();
    expect(mocks.mark).not.toHaveBeenCalled();
    expect(mocks.exportAudit).not.toHaveBeenCalled();
    expect(mocks.exportSecurity).not.toHaveBeenCalled();
  });

  it('refuses Mark Reviewed once the session is gone and writes no checkpoint', async () => {
    mocks.review.mockResolvedValue({ checkpoint: null, unreviewed_count: 3 });
    await renderScreen();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Mark Reviewed' })).toBeInTheDocument());

    lapseSession();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Mark Reviewed' }));
    });
    expect(mocks.mark).not.toHaveBeenCalled();
  });

  it('refuses both exports once the session is gone', async () => {
    await renderScreen();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Export CSV' })).toBeInTheDocument());

    lapseSession();
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Export CSV' }));
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Export security CSV' }));
    });
    expect(mocks.exportAudit).not.toHaveBeenCalled();
    expect(mocks.exportSecurity).not.toHaveBeenCalled();
  });

  it('re-reads the review status when the checkpoint write fails, instead of guessing', async () => {
    mocks.review.mockResolvedValue({ checkpoint: null, unreviewed_count: 3 });
    await renderScreen();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Mark Reviewed' })).toBeInTheDocument());
    expect(mocks.review).toHaveBeenCalledTimes(1);

    mocks.mark.mockRejectedValue(new Error('checkpoint refused'));
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Mark Reviewed' }));
    });

    // The server is authoritative: after a refused attestation the screen asks
    // again rather than leaving a stale 'unreviewed' count on screen.
    await waitFor(() => expect(mocks.review).toHaveBeenCalledTimes(2));
  });

  it('drops a stale failure that lands after a newer page succeeded', async () => {
    let rejectFirst!: (e: unknown) => void;
    const first = new Promise<AuditLogPageDto>((_r, reject) => {
      rejectFirst = reject;
    });
    mocks.list.mockReset();
    mocks.list.mockReturnValueOnce(first).mockResolvedValueOnce(makePage([makeEntry({ id: 'a-2', action: 'sale.void' })]));

    await renderScreen();
    await waitFor(() => expect(mocks.list).toHaveBeenCalledTimes(1));

    // A filter change issues a second read that answers first.
    await act(async () => {
      fireEvent.click(screen.getByRole('radio', { name: 'Failure' }));
    });
    await waitFor(() => expect(mocks.list).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByText('sale.void', { exact: false })).toBeInTheDocument());

    await act(async () => {
      rejectFirst(new Error('ipc down'));
    });
    expect(screen.queryByText(/Failed to load the audit log/i)).not.toBeInTheDocument();
  });

  it('sends exactly one security export for a double tap', async () => {
    let release!: (v: unknown) => void;
    mocks.exportSecurity.mockReturnValue(new Promise((r) => { release = r; }));
    await renderScreen();
    const btn = await screen.findByRole('button', { name: 'Export security CSV' });

    await act(async () => {
      fireEvent.click(btn);
      fireEvent.click(btn);
    });
    expect(mocks.exportSecurity).toHaveBeenCalledTimes(1);

    await act(async () => {
      release({ path: '/tmp/security.csv', rows: 0 });
    });
  });
});
