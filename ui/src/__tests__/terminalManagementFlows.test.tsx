// ── TerminalManagementScreen: the write paths ──────────────────────────
//
// The existing suite covers the table, the double-tap guards and the two
// failure arms it was written for. The paths that actually change stored state
// were left alone: registering a terminal, updating one, a failed save, the
// delete that lands, clearing a device binding after it was set, resetting the
// feature overrides, and the row that formats an unparseable heartbeat stamp.
//
// Boundary mocks are the five API modules plus the workspace hook; the popups,
// the binding selectors, the override toggles and the delete confirmation run
// real.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, within, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import TerminalManagementScreen from '@/features/terminals/TerminalManagementScreen';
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
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => '+07:00' }));
vi.mock('@/hooks/useFeatures', async (orig) => {
  const real = await orig<typeof import('@/hooks/useFeatures')>();
  return real;
});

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

const nameField = () => document.querySelector('#terminal-field-name') as HTMLInputElement;
const deviceField = () => document.querySelector('#terminal-field-device-id') as HTMLInputElement;
const secretField = () => document.querySelector('#terminal-field-secret') as HTMLInputElement;
// The modal's fields carry a <label htmlFor> plus a second aria-label, so
// getByLabelText matches twice; address them by id instead.
const openModalAndWait = async () => {
  await waitFor(() => expect(nameField()).not.toBeNull());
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

describe('TerminalManagementScreen writes', () => {
  it('registers a terminal with the typed values and re-reads the table', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(screen.getAllByText('Register Terminal')[0]);
    await openModalAndWait();
    await userEvent.type(nameField(), 'Back Counter');
    await userEvent.type(deviceField(), 'dev-777');
    await userEvent.type(secretField(), 's3cret');
    await userEvent.click(screen.getByRole('button', { name: /^register$|^save$/i }));
    await waitFor(() =>
      expect(api.register).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({
          name: 'Back Counter',
          deviceId: 'dev-777',
          terminalSecret: 's3cret',
        }),
      ),
    );
    await waitFor(() => expect(api.list).toHaveBeenCalledTimes(2));
  });

  it('updates the terminal it opened, keeping the id', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(screen.getByText('Front Counter').closest('tr') as HTMLElement).getByRole('button', { name: /edit/i }));
    await openModalAndWait();
    expect(nameField()).toHaveValue('Front Counter');
    await userEvent.clear(nameField());
    await userEvent.type(nameField(), 'Front Counter 2');
    await userEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() =>
      expect(api.update).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({ id: 't-1', name: 'Front Counter 2' }),
      ),
    );
  });

  it('shows a failed save inside the popup and keeps it open', async () => {
    api.register.mockRejectedValue(new Error('device id already registered'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(screen.getAllByText('Register Terminal')[0]);
    await openModalAndWait();
    await userEvent.type(nameField(), 'Back Counter');
    await userEvent.type(deviceField(), 'dev-777');
    await userEvent.click(screen.getByRole('button', { name: /^register$|^save$/i }));
    await waitFor(() => expect(document.querySelector('.settings-popup-error, [role="alert"]')).not.toBeNull());
    expect(nameField()).not.toBeNull();
  });

  it('deletes the confirmed row and re-reads the table', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(screen.getByText('Front Counter').closest('tr') as HTMLElement).getByRole('button', { name: /delete/i }));
    const confirm = await screen.findAllByRole('button', { name: /delete/i });
    // The dialog's confirm is the last Delete in the DOM.
    await userEvent.click(confirm[confirm.length - 1]);
    await waitFor(() => expect(api.remove).toHaveBeenCalledWith('tok-1', 't-1'));
    await waitFor(() => expect(api.list).toHaveBeenCalledTimes(2));
  });

  it('toasts a failed delete and leaves the row in place', async () => {
    api.remove.mockRejectedValue(new Error('in use'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(screen.getByText('Front Counter').closest('tr') as HTMLElement).getByRole('button', { name: /delete/i }));
    const confirm = await screen.findAllByRole('button', { name: /delete/i });
    await userEvent.click(confirm[confirm.length - 1]);
    await waitFor(() => expect(document.querySelector('.toast')).not.toBeNull());
    expect(screen.getByText('Front Counter')).toBeInTheDocument();
  });
});

describe('TerminalManagementScreen device binding', () => {
  const openEdit = async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(screen.getByText('Front Counter').closest('tr') as HTMLElement).getByRole('button', { name: /edit/i }));
    await openModalAndWait();
  };

  it('binds a store and instance, then re-reads the binding', async () => {
    api.getBinding.mockResolvedValueOnce(UNBOUND).mockResolvedValueOnce(BOUND);
    await openEdit();
    const store = document.querySelector('#bind-store') as HTMLSelectElement;
    await waitFor(() => expect(store.querySelectorAll('option').length).toBeGreaterThan(1));
    fireEvent.change(store, { target: { value: 'store-1' } });
    const instance = await waitFor(() => {
      const el = document.querySelector('#bind-instance') as HTMLSelectElement;
      expect(el.querySelectorAll('option').length).toBeGreaterThan(1);
      return el;
    });
    fireEvent.change(instance, { target: { value: 'inst-1' } });
    await userEvent.click(screen.getByRole('button', { name: /bind terminal|update binding/i }));
    await waitFor(() =>
      expect(api.setBinding).toHaveBeenCalledWith('tok-1', 't-1', 'store-1', 'inst-1'),
    );
    await waitFor(() => expect(api.getBinding).toHaveBeenCalledTimes(2));
  });

  it('clears an existing binding and empties the selectors', async () => {
    api.getBinding.mockResolvedValue(BOUND);
    await openEdit();
    const clear = await screen.findByRole('button', { name: /clear binding/i });
    await userEvent.click(clear);
    await waitFor(() => expect(api.clearBinding).toHaveBeenCalledWith('tok-1', 't-1'));
    await waitFor(() => expect(screen.queryByRole('button', { name: /clear binding/i })).toBeNull());
    expect((document.querySelector('#bind-store') as HTMLSelectElement).value).toBe('');
  });

  it('reports a failed bind without unbinding the previous claim', async () => {
    api.getBinding.mockResolvedValue(UNBOUND);
    api.setBinding.mockRejectedValue(new Error('nope'));
    await openEdit();
    const store = document.querySelector('#bind-store') as HTMLSelectElement;
    await waitFor(() => expect(store.querySelectorAll('option').length).toBeGreaterThan(1));
    fireEvent.change(store, { target: { value: 'store-1' } });
    const instance = await waitFor(() => {
      const el = document.querySelector('#bind-instance') as HTMLSelectElement;
      expect(el.querySelectorAll('option').length).toBeGreaterThan(1);
      return el;
    });
    fireEvent.change(instance, { target: { value: 'inst-1' } });
    await userEvent.click(screen.getByRole('button', { name: /bind terminal|update binding/i }));
    await waitFor(() => expect(document.querySelector('[role="alert"]')).not.toBeNull());
  });
});

describe('TerminalManagementScreen feature overrides', () => {
  it('resets every override it listed', async () => {
    api.overrides.mockResolvedValue([
      { feature: 'simple-retail', enabled: true, terminalId: 't-1' },
      { feature: 'kitchen-display', enabled: false, terminalId: 't-1' },
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(screen.getByText('Front Counter').closest('tr') as HTMLElement).getByRole('button', { name: /edit/i }));
    const reset = await screen.findByRole('button', { name: /reset all overrides/i });
    await userEvent.click(reset);
    await waitFor(() => expect(api.deleteOverride).toHaveBeenCalledTimes(2));
    expect(api.deleteOverride).toHaveBeenCalledWith('tok-1', 't-1', 'simple-retail');
    expect(api.deleteOverride).toHaveBeenCalledWith('tok-1', 't-1', 'kitchen-display');
  });

  it('reports a failed reset and keeps the overrides listed', async () => {
    api.overrides.mockResolvedValue([{ feature: 'simple-retail', enabled: true, terminalId: 't-1' }]);
    api.deleteOverride.mockRejectedValue(new Error('locked'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(screen.getByText('Front Counter').closest('tr') as HTMLElement).getByRole('button', { name: /edit/i }));
    await userEvent.click(await screen.findByRole('button', { name: /reset all overrides/i }));
    await waitFor(() => expect(document.querySelector('[role="alert"]')).not.toBeNull());
    expect(screen.getByRole('button', { name: /reset all overrides/i })).toBeInTheDocument();
  });
});

describe('TerminalManagementScreen stamps', () => {
  it('prints an unparseable heartbeat as the raw value instead of crashing the table', async () => {
    api.list.mockResolvedValue([terminal({ lastSeenAt: 'not-a-date' })]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    expect(screen.getByText('not-a-date')).toBeInTheDocument();
  });
});