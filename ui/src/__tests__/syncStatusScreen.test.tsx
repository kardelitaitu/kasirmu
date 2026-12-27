// ── Settings → Sync Status: the read-only report and its three actions ───
//
// The screen was exercised only indirectly through the Data Sync page, so its
// OUTCOME BRANCHES were untested: a successful ping, a failed ping, a sync that
// reports failures, a sync that throws, a pull that returns counts, a pull that
// returns nothing, and a pull that throws each take a different toast. Those
// branches are the screen's whole job -- a status page that reports the wrong
// outcome is worse than no status page -- so each is pinned here, with the
// draft hook mocked at its boundary (the hook owns IPC and polling).

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import sharedFtl from '@/locales/shared.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import { SyncStatusScreen } from '@/features/settings/screens/SyncStatusScreen';
import type { useDataSyncDraft } from '@/features/settings/hooks/useDataSyncDraft';

const addToast = vi.fn();
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast }),
  ToastProvider: ({ children }: { children: React.ReactNode }) => children,
}));

type Draft = ReturnType<typeof useDataSyncDraft>;
const draft = vi.hoisted(() => ({
  syncServerUrl: 'https://sync.example',
  sync: { enabled: true },
  queueSummary: null as Draft['queueSummary'],
  syncPlan: null as Draft['syncPlan'],
  testSyncConnection: vi.fn(),
  syncRun: vi.fn(),
  syncPull: vi.fn(),
  refreshQueueSummary: vi.fn().mockResolvedValue(undefined),
}));
vi.mock('@/features/settings/hooks/useDataSyncDraft', () => ({
  useDataSyncDraft: () => draft,
}));

const FTL = [sharedFtl, settingsFtl];
const render = () => renderWithFluent(<SyncStatusScreen />, ...FTL);

beforeEach(() => {
  addToast.mockClear();
  draft.syncServerUrl = 'https://sync.example';
  draft.sync = { enabled: true };
  draft.queueSummary = null;
  draft.syncPlan = null;
  draft.testSyncConnection.mockReset();
  draft.syncRun.mockReset();
  draft.syncPull.mockReset();
  draft.refreshQueueSummary.mockClear();
});

describe('SyncStatusScreen configuration gate', () => {
  it('says sync is not configured and offers no actions when there is no server', async () => {
    draft.syncServerUrl = '';
    draft.sync = { enabled: false };
    await render();
    expect(screen.getByText(/Sync is not configured/i)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Test Connection/i })).toBeNull();
    expect(screen.queryByTestId('sync-status-indicator')).toBeNull();
  });
});

describe('SyncStatusScreen reported state', () => {
  it('renders the plan row, queue summary and relative timestamps', async () => {
    draft.syncPlan = { ok: true, plan: 'pro', status: 'ok' };
    draft.queueSummary = {
      pendingCount: 3,
      syncedCount: 41,
      failedCount: 1,
      conflictCount: 2,
      lastSyncedAt: new Date(Date.now() - 2 * 3_600_000).toISOString(),
      oldestPendingAt: new Date(Date.now() - 5 * 60_000).toISOString(),
    } as Draft['queueSummary'];
    await render();
    expect(screen.getByTestId('sync-status-plan-row')).toBeInTheDocument();
    expect(screen.getByTestId('sync-status-queue-summary')).toBeInTheDocument();
    expect(screen.getByText('3')).toBeInTheDocument();
    // Relative wording comes from Fluent, so the sentence -- not a raw ISO string -- is asserted.
    // Fluent renders the relative label ("2h ago" / "5m ago"), never the raw ISO stamp.
    expect(screen.getByTestId('sync-status-queue-summary').textContent).toMatch(/2h ago/);
    expect(screen.getByTestId('sync-status-queue-summary').textContent).toMatch(/5m ago/);
  });

  it('marks a free plan and shows the upgrade hint', async () => {
    draft.syncPlan = { ok: true, plan: 'free', status: 'ok' };
    await render();
    const row = screen.getByTestId('sync-status-plan-row');
    expect(row.className).toContain('settings-sync-plan-row--free');
    expect(row.textContent).toMatch(/upgrade/i);
  });

  it('says "never" rather than rendering a blank when nothing has synced', async () => {
    draft.queueSummary = {
      pendingCount: 1,
      syncedCount: 0,
      failedCount: 0,
      conflictCount: 0,
      lastSyncedAt: null,
      oldestPendingAt: null,
    } as Draft['queueSummary'];
    await render();
    const summary = screen.getByTestId('sync-status-queue-summary');
    expect(summary.textContent).toMatch(/never/i);
  });
});

describe('SyncStatusScreen Test Connection', () => {
  it('reports a successful ping and paints the ok dot', async () => {
    draft.testSyncConnection.mockResolvedValue({ ok: true, status: 'reachable', latencyMs: 42 });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Test Connection/i }));
    expect(draft.testSyncConnection).toHaveBeenCalledTimes(1);
    expect(addToast).toHaveBeenCalledWith({ message: 'reachable', type: 'success' });
    const dot = screen.getByTestId('sync-status-indicator').querySelector('.settings-sync-dot');
    expect(dot?.className).not.toContain('--err');
  });

  it('reports a failed ping as an error toast', async () => {
    draft.testSyncConnection.mockResolvedValue({ ok: false, status: 'refused', latencyMs: null });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Test Connection/i }));
    expect(addToast).toHaveBeenCalledWith({ message: 'refused', type: 'error' });
  });

  it('turns a thrown ping into the localized failure, not a silent no-op', async () => {
    draft.testSyncConnection.mockRejectedValue(new Error('ipc down'));
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Test Connection/i }));
    expect(addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'error', message: expect.any(String) }),
    );
    // The failure lands on the status line, not only in a transient toast.
    await waitFor(() => expect(screen.getByTestId('sync-status-indicator').textContent).not.toBe(''));
  });
});

describe('SyncStatusScreen Sync Now', () => {
  it('refreshes the queue and toasts the counts on success', async () => {
    draft.syncRun.mockResolvedValue({ synced: 7, failed: 0, error: null, plan_required: false });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Sync Now/i }));
    expect(draft.syncRun).toHaveBeenCalledTimes(1);
    expect(draft.refreshQueueSummary).toHaveBeenCalledTimes(1);
    expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });

  it('toasts an error when the run reports failures', async () => {
    draft.syncRun.mockResolvedValue({ synced: 2, failed: 5, error: null, plan_required: false });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Sync Now/i }));
    expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' }));
  });

  it('toasts the run error verbatim when the remote answered with one', async () => {
    draft.syncRun.mockResolvedValue({ synced: 0, failed: 0, error: 'plan required', plan_required: true });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Sync Now/i }));
    expect(addToast).toHaveBeenCalledWith({ message: 'plan required', type: 'error' });
  });

  it('turns a thrown run into the localized failure and still stops the spinner', async () => {
    draft.syncRun.mockRejectedValue(new Error('boom'));
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Sync Now/i }));
    expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'error' }));
    await waitFor(() => expect(screen.getByRole('button', { name: /Sync Now/i })).toBeEnabled());
  });
});

describe('SyncStatusScreen Pull from Server', () => {
  it('requires confirmation before overwriting local rows', async () => {
    draft.syncPull.mockResolvedValue({ products_pulled: 0, tax_rates_pulled: 0, users_pulled: 0, error: null });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Pull from Server/i }));
    // Nothing is pulled until the dialog is confirmed.
    expect(draft.syncPull).not.toHaveBeenCalled();
    await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(draft.syncPull).toHaveBeenCalledWith({ confirmDestructive: true }));
  });

  it('renders the pull counts and toasts success', async () => {
    draft.syncPull.mockResolvedValue({ products_pulled: 12, tax_rates_pulled: 2, users_pulled: 4, error: null });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Pull from Server/i }));
    await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(screen.getByTestId('sync-pull-result')).toBeInTheDocument());
    expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'success' }));
  });

  it('toasts info, not success, when the pull brought nothing', async () => {
    draft.syncPull.mockResolvedValue({ products_pulled: 0, tax_rates_pulled: 0, users_pulled: 0, error: null });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Pull from Server/i }));
    await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(addToast).toHaveBeenCalledWith(expect.objectContaining({ type: 'info' })));
  });

  it('shows a pull error on the result block as well as the toast', async () => {
    draft.syncPull.mockResolvedValue({ products_pulled: 0, tax_rates_pulled: 0, users_pulled: 0, error: 'denied' });
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Pull from Server/i }));
    await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));
    await waitFor(() => expect(screen.getByTestId('sync-pull-result').textContent).toMatch(/denied/));
  });
});

// ── The relative-time floor, a thrown pull and the cancel path (round 119) ──
describe('SyncStatusScreen outcome tails', () => {
  const summaryAt = (iso: string) => ({
    pendingCount: 1, syncedCount: 0, failedCount: 0, conflictCount: 0,
    lastSyncedAt: iso, oldestPendingAt: null,
  }) as NonNullable<Draft['queueSummary']>;

  it('calls a stamp under a minute old just now', async () => {
    draft.queueSummary = summaryAt(new Date(Date.now() - 1_000).toISOString());
    await render();
    expect(screen.getByTestId('sync-status-queue-summary').textContent).toMatch(/just now/i);
  });

  it('counts whole days for an older stamp', async () => {
    draft.queueSummary = summaryAt(new Date(Date.now() - 3 * 86_400_000).toISOString());
    await render();
    expect(screen.getByTestId('sync-status-queue-summary').textContent).toMatch(/3d ago/);
  });

  it('treats an unparseable stamp as never rather than printing it', async () => {
    draft.queueSummary = summaryAt('not-a-date');
    await render();
    const summary = screen.getByTestId('sync-status-queue-summary');
    expect(summary.textContent).toMatch(/never/i);
    expect(summary.textContent).not.toMatch(/not-a-date/);
  });

  it('turns a thrown pull into the localized failure on the block and the toast', async () => {
    draft.syncPull.mockRejectedValue(new Error('socket hang up'));
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Pull from Server/i }));
    await userEvent.click(await screen.findByTestId('confirm-dialog-confirm'));

    await waitFor(() => expect(screen.getByTestId('sync-pull-result').textContent).toMatch(/Sync failed/));
    // ERR-05: the transport text never reaches the operator.
    expect(screen.getByTestId('sync-pull-result').textContent).not.toMatch(/socket hang up/);
    expect(addToast).toHaveBeenCalledWith({ message: 'Sync failed', type: 'error' });
  });

  it('closes the confirm dialog without pulling when the operator cancels', async () => {
    await render();
    await userEvent.click(screen.getByRole('button', { name: /Pull from Server/i }));
    await userEvent.click(await screen.findByTestId('confirm-dialog-cancel'));

    await waitFor(() => expect(screen.queryByTestId('confirm-dialog-confirm')).toBeNull());
    expect(draft.syncPull).not.toHaveBeenCalled();
  });
});
