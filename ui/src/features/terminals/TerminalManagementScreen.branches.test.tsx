// ── TerminalManagementScreen: branch behaviours the flow suites miss ────
//
// The suites in src/__tests__ cover the table, the write paths and the
// double-tap guards. This file lives with the feature and covers the
// branches they never reach: reopening the SAME terminal's edit dialog,
// the reset-overrides write, the binding selectors' store-change arms,
// retry/empty-state recovery, and the register form's trim/null arms.
//
// Boundary mocks are the API modules plus the workspace/subscription hooks;
// the popups, selectors and toggles run real.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, render, screen, waitFor, within, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import TerminalManagementScreen from './TerminalManagementScreen';
import terminalsFtl from '@/locales/terminals.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import type { TerminalDto } from '@/api/terminals';

const { api, workspaces } = vi.hoisted(() => ({
  api: {
    list: vi.fn(),
    register: vi.fn(),
    update: vi.fn(),
    remove: vi.fn(),
    overrides: vi.fn(),
    setOverride: vi.fn(),
    deleteOverride: vi.fn(),
    getBinding: vi.fn(),
    setBinding: vi.fn(),
    clearBinding: vi.fn(),
    locations: vi.fn(),
  },
  workspaces: vi.fn(),
}));

vi.mock('@/api/terminals', () => ({
  listTerminalsScoped: (...a: unknown[]) => api.list(...a),
  registerTerminalScoped: (...a: unknown[]) => api.register(...a),
  updateTerminalScoped: (...a: unknown[]) => api.update(...a),
  deleteTerminalScoped: (...a: unknown[]) => api.remove(...a),
  listTerminalOverridesScoped: (...a: unknown[]) => api.overrides(...a),
  setTerminalOverrideScoped: (...a: unknown[]) => api.setOverride(...a),
  deleteTerminalOverrideScoped: (...a: unknown[]) => api.deleteOverride(...a),
  getDeviceBindingScoped: (...a: unknown[]) => api.getBinding(...a),
  setDeviceBindingScoped: (...a: unknown[]) => api.setBinding(...a),
  clearDeviceBindingScoped: (...a: unknown[]) => api.clearBinding(...a),
}));
vi.mock('@/api/locations', () => ({
  listLocationsScoped: (...a: unknown[]) => api.locations(...a),
}));
vi.mock('@/api/workspaces', () => ({
  listWorkspacesForStoreScoped: (...a: unknown[]) => workspaces(...a),
}));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-1' }),
}));
vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({ session: { user_id: 'user-1' } }),
}));
vi.mock('@/contexts/SubscriptionContext', () => ({
  useSubscription: () => ({ caps: null, state: 'active', loading: false, refresh: vi.fn() }),
}));
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => '+07:00' }));

const bundle = new FluentBundle('en-US');
const errs = bundle.addResource(new FluentResource(terminalsFtl));
bundle.addResource(new FluentResource(sharedFtl));
if (errs.length) throw new Error('terminals.ftl did not parse: ' + errs.join(', '));
const l10n = new ReactLocalization([bundle]);

const renderScreen = () =>
  render(
    <LocalizationProvider l10n={l10n}>
      <ToastProvider>
        <TerminalManagementScreen />
      </ToastProvider>
    </LocalizationProvider>,
  );

const terminal = (over: Partial<TerminalDto> = {}): TerminalDto =>
  ({
    id: 't-1',
    name: 'Front Counter',
    deviceId: 'dev-001',
    isActive: true,
    lastSeenAt: '2026-07-01T12:00:00Z',
    metadata: null,
    createdAt: '2026-01-01T00:00:00Z',
    updatedAt: '2026-07-01T12:00:00Z',
    ...over,
  }) as TerminalDto;

const UNBOUND = { bounded: false, boundStoreId: null, boundInstanceId: null, signatureValid: false };
const BOUND = {
  bounded: true,
  boundStoreId: 'store-1',
  boundInstanceId: 'inst-1',
  signatureValid: true,
};

function rowOf(name: string): HTMLElement {
  const row = screen.getByText(name).closest('tr');
  if (!row) throw new Error('no table row for ' + name);
  return row;
}

const openEdit = async (name = 'Front Counter') => {
  await waitFor(() => expect(screen.getByText(name)).toBeInTheDocument());
  await userEvent.click(within(rowOf(name)).getByRole('button', { name: /edit/i }));
  await waitFor(() =>
    expect(document.querySelector('#terminal-field-name')).not.toBeNull(),
  );
};

beforeEach(() => {
  vi.clearAllMocks();
  api.list.mockResolvedValue([terminal()]);
  api.register.mockResolvedValue({ id: 'new-t' });
  api.update.mockResolvedValue({ id: 't-1' });
  api.remove.mockResolvedValue(undefined);
  api.overrides.mockResolvedValue([]);
  api.setOverride.mockResolvedValue(undefined);
  api.deleteOverride.mockResolvedValue(undefined);
  api.getBinding.mockResolvedValue(UNBOUND);
  api.setBinding.mockResolvedValue(undefined);
  api.clearBinding.mockResolvedValue(undefined);
  api.locations.mockResolvedValue([{ id: 'store-1', name: 'Main', is_primary: true }]);
  workspaces.mockResolvedValue([
    { instance_id: 'inst-1', name: 'Register', type_key: 'pos' },
  ]);
});

describe('TerminalManagementScreen reopening the same terminal', () => {
  it('re-reads overrides and binding when the same terminal is edited again after cancel', async () => {
    api.overrides.mockResolvedValue([
      { feature: 'cloud-sync', enabled: true, terminalId: 't-1' },
    ]);
    api.getBinding.mockResolvedValue(BOUND);
    renderScreen();
    await openEdit();

    // First open: the override is on and the binding claim is shown.
    const toggle = await waitFor(() => {
      const el = document.querySelector('#toggle-cloud-sync');
      expect(el).not.toBeNull();
      return el as HTMLInputElement;
    });
    await waitFor(() => expect((toggle as HTMLInputElement).checked).toBe(true));
    await screen.findByRole('button', { name: /clear binding/i });
    expect(api.overrides).toHaveBeenCalledTimes(1);
    expect(api.getBinding).toHaveBeenCalledTimes(1);

    await userEvent.click(screen.getByTestId('settings-popup-cancel'));
    await waitFor(() =>
      expect(document.querySelector('#terminal-field-name')).toBeNull(),
    );

    // Reopen the SAME terminal. The dialog must show the stored state again,
    // not the cleared lists closeModal left behind: an operator who sees
    // every toggle off and no binding will "fix" state that was never lost.
    await openEdit();
    await waitFor(() => expect(api.overrides).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(api.getBinding).toHaveBeenCalledTimes(2));
    const reopened = document.querySelector('#toggle-cloud-sync') as HTMLInputElement;
    await waitFor(() => expect((reopened as HTMLInputElement).checked).toBe(true));
    expect(
      await screen.findByRole('button', { name: /clear binding/i }),
    ).toBeInTheDocument();
  });
});

describe('TerminalManagementScreen reset overrides latch', () => {
  it('deletes each override once when Reset is double-tapped mid-flight', async () => {
    api.overrides.mockResolvedValue([
      { feature: 'cloud-sync', enabled: true, terminalId: 't-1' },
    ]);
    let release!: () => void;
    api.deleteOverride.mockReturnValue(
      new Promise<void>((res) => { release = () => res(); }),
    );
    renderScreen();
    await openEdit();
    const reset = await screen.findByRole('button', { name: /reset all overrides/i });

    // Two dispatches in one tick: the overrides list (and so the button)
    // only clears when the deletes land, so without a latch the second tap
    // re-deletes the same rows and its NotFound reports a failed reset over
    // one that worked -- the same replay every sibling write guards against.
    act(() => {
      fireEvent.click(reset);
      fireEvent.click(reset);
    });
    expect(api.deleteOverride).toHaveBeenCalledTimes(1);
    expect(api.deleteOverride).toHaveBeenCalledWith('tok-1', 't-1', 'cloud-sync');

    release();
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /reset all overrides/i })).toBeNull(),
    );
  });
});
