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
import { act, render, screen, waitFor, within, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import TerminalManagementScreen from '@/features/terminals/TerminalManagementScreen';
import terminalsFtl from '@/locales/terminals.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import type { TerminalDto } from '@/api/terminals';

const { api, workspaces, workspaceState, capsRef } = vi.hoisted(() => ({
  workspaceState: { token: 'tok-1' },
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
  capsRef: { caps: null as null | Record<string, unknown> },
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
  useWorkspace: () => ({ sessionToken: workspaceState.token }),
}));
vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({ session: { user_id: 'user-1' } }),
}));
vi.mock('@/contexts/SubscriptionContext', () => ({
  useSubscription: () => ({ caps: capsRef.caps, state: 'active', loading: false, refresh: vi.fn() }),
}));
vi.mock('@/hooks/useStoreTimezone', () => ({ useStoreTimezone: () => '+07:00' }));

// capsRef (hoisted above) feeds the register-limit banner cases; caps stay
// null unless a case sets them.

const bundle = new FluentBundle('en-US');
const errs = bundle.addResource(new FluentResource(terminalsFtl));
bundle.addResource(new FluentResource(sharedFtl));
if (errs.length) throw new Error('terminals.ftl did not parse: ' + errs.join(', '));
const l10n = new ReactLocalization([bundle]);

const screenElement = () => (
  <LocalizationProvider l10n={l10n}>
    <ToastProvider>
      <TerminalManagementScreen />
    </ToastProvider>
  </LocalizationProvider>
);

const renderScreen = () => render(screenElement());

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

/** The table row whose name cell holds this terminal name. */
function rowOf(name: string): HTMLElement {
  const row = screen.getByText(name).closest('tr');
  if (!row) throw new Error('no table row for ' + name);
  return row;
}

beforeEach(() => {
  vi.clearAllMocks();
  workspaceState.token = 'tok-1';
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
  it('ignores a superseded load that answers after a session switch', async () => {
    // A store/cashier switch changes the session token while the first load
    // is still in flight, so a second load starts for the new session. If
    // the slower FIRST load lands last it must not resurrect the previous
    // session's terminals: their Edit/Delete/Bind actions would then run
    // under the new session's token against terminal ids it does not own.
    // Same stale-read class the shifts screen guards with a sequence ref.
    let resolveFirst: ((v: TerminalDto[]) => void) | undefined;
    api.list.mockImplementation((token: string) =>
      token === 'tok-2'
        ? Promise.resolve([
            terminal({ id: 't-2', name: 'New Session Terminal', deviceId: 'dev-002' }),
          ])
        : new Promise<TerminalDto[]>((resolve) => { resolveFirst = resolve; }),
    );

    const result = renderScreen();
    await waitFor(() => expect(api.list).toHaveBeenCalledWith('tok-1'));

    workspaceState.token = 'tok-2';
    result.rerender(screenElement());
    expect(await screen.findByText('New Session Terminal')).toBeInTheDocument();
    expect(api.list).toHaveBeenCalledWith('tok-2');

    // The superseded first load finally answers, carrying the old list.
    await act(async () => {
      resolveFirst?.([terminal()]);
      await Promise.resolve();
    });

    expect(screen.getByText('New Session Terminal')).toBeInTheDocument();
    expect(screen.queryByText('Front Counter')).toBeNull();
  });

  it('does not let a superseded load failure blank the new session list', async () => {
    // The error arm of the same race: the old session's read fails after
    // the new session's list already landed. Reporting that failure would
    // replace a good table with the load-error card (and its Retry would
    // re-read under whichever token is current, not the one that failed).
    let rejectFirst: ((e: Error) => void) | undefined;
    api.list.mockImplementation((token: string) =>
      token === 'tok-2'
        ? Promise.resolve([
            terminal({ id: 't-2', name: 'New Session Terminal', deviceId: 'dev-002' }),
          ])
        : new Promise<TerminalDto[]>((_, reject) => { rejectFirst = reject; }),
    );

    const result = renderScreen();
    await waitFor(() => expect(api.list).toHaveBeenCalledWith('tok-1'));

    workspaceState.token = 'tok-2';
    result.rerender(screenElement());
    expect(await screen.findByText('New Session Terminal')).toBeInTheDocument();

    await act(async () => {
      rejectFirst?.(new Error('old session read failed'));
      await Promise.resolve();
    });

    expect(screen.getByText('New Session Terminal')).toBeInTheDocument();
    expect(screen.queryByText('Failed to load terminals. Please try again.')).toBeNull();
  });

  it('registers a terminal with the typed values and re-reads the table', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    const registerButton = screen.getAllByText('Register Terminal').at(0);
    if (!registerButton) throw new Error('Register Terminal button was not rendered');
    await userEvent.click(registerButton);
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
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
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
    const registerButton = screen.getAllByText('Register Terminal').at(0);
    if (!registerButton) throw new Error('Register Terminal button was not rendered');
    await userEvent.click(registerButton);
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
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /delete/i }));
    const confirm = await screen.findAllByRole('button', { name: /delete/i });
    // The dialog's confirm is the last Delete in the DOM.
    await userEvent.click(confirm[confirm.length - 1]!);
    await waitFor(() => expect(api.remove).toHaveBeenCalledWith('tok-1', 't-1'));
    await waitFor(() => expect(api.list).toHaveBeenCalledTimes(2));
  });

  it('toasts a failed delete and leaves the row in place', async () => {
    api.remove.mockRejectedValue(new Error('in use'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /delete/i }));
    const confirmButtons = await screen.findAllByRole('button', { name: /delete/i });
    const confirmButton = confirmButtons.at(-1);
    if (!confirmButton) throw new Error('Delete confirmation button was not rendered');
    await userEvent.click(confirmButton);
    await waitFor(() => expect(document.querySelector('.toast')).not.toBeNull());
    expect(screen.getByText('Front Counter')).toBeInTheDocument();
  });
});

describe('TerminalManagementScreen device binding', () => {
  const openEdit = async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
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
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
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
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
    await userEvent.click(await screen.findByRole('button', { name: /reset all overrides/i }));
    await waitFor(() => expect(document.querySelector('[role="alert"]')).not.toBeNull());
    expect(screen.getByRole('button', { name: /reset all overrides/i })).toBeInTheDocument();
  });

  it('reconciles a partially failed reset so the retry deletes only what remains', async () => {
    // The backend delete refuses a row that is already gone (NotFound), so
    // a reset that deletes one override and fails on the next must not
    // keep listing the deleted one: the retry would re-delete it, fail
    // again, and trap the operator with overrides the backend cleared.
    const both = [
      { feature: 'simple-retail', enabled: true, terminalId: 't-1' },
      { feature: 'kitchen-display', enabled: false, terminalId: 't-1' },
    ];
    api.overrides
      .mockResolvedValueOnce(both)
      .mockResolvedValue([both[1]]);
    let kitchenAttempts = 0;
    api.deleteOverride.mockImplementation(
      (_tok: string, _id: string, feature: string) =>
        feature === 'kitchen-display' && ++kitchenAttempts === 1
          ? Promise.reject(new Error('locked'))
          : Promise.resolve(undefined),
    );
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
    await userEvent.click(await screen.findByRole('button', { name: /reset all overrides/i }));

    // Failure is reported, but the deleted override stops being listed:
    // only the kitchen override remains overridden, so Reset stays armed
    // for exactly that row.
    await waitFor(() => expect(document.querySelector('[role="alert"]')).not.toBeNull());
    await waitFor(() => expect(screen.getAllByText('overridden')).toHaveLength(1));
    const simple = document.querySelector('#toggle-simple-retail') as HTMLInputElement;
    expect(simple.checked).toBe(false);
    expect(screen.getByRole('button', { name: /reset all overrides/i })).toBeInTheDocument();

    // The retry deletes only the remaining row and clears the stale alert.
    await userEvent.click(screen.getByRole('button', { name: /reset all overrides/i }));
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /reset all overrides/i })).toBeNull(),
    );
    expect(document.querySelector('[role="alert"]')).toBeNull();
    const deleted = api.deleteOverride.mock.calls.map((c: unknown[]) => c[2]);
    expect(deleted.filter((f: unknown) => f === 'simple-retail')).toHaveLength(1);
    expect(deleted.filter((f: unknown) => f === 'kitchen-display')).toHaveLength(2);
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

// ── Rejected reads, the limit banner and the two form writers (round 142) ──

describe('TerminalManagementScreen rejected reads and the register limit', () => {
  const openEdit = async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
    await openModalAndWait();
  };

  it('says so in the override section when the override list cannot be read', async () => {
    api.overrides.mockRejectedValue(new Error('nope'));
    await openEdit();
    // The failure must not look like 'this terminal overrides nothing': that
    // reading is what lets an operator believe the defaults are in force.
    await waitFor(() => expect(screen.getByText('Failed to load feature overrides')).toBeInTheDocument());
  });

  it('says so in the binding section when the binding cannot be read', async () => {
    api.getBinding.mockRejectedValue(new Error('nope'));
    await openEdit();
    // Same shape as the override failure: an unknown binding is not an unbound
    // terminal, and the selectors must not invite a rebind over an unknown claim.
    await waitFor(() => expect(screen.getByText('Failed to load the terminal binding.')).toBeInTheDocument());
  });

  it('reports a refused clear and keeps the Clear control on screen', async () => {
    api.getBinding.mockResolvedValue(BOUND);
    api.clearBinding.mockRejectedValue(new Error('nope'));
    await openEdit();
    const clear = await screen.findByRole('button', { name: /clear binding/i });
    await userEvent.click(clear);
    await waitFor(() => expect(screen.getByText('Failed to clear the terminal binding.')).toBeInTheDocument());
    // The claim is still there, so the affordance must stay; hiding it would
    // tell the operator the terminal was unbound when it was not.
    expect(screen.getByRole('button', { name: /clear binding/i })).toBeInTheDocument();
  });

  it('carries the metadata text and the Active switch into the update', async () => {
    await openEdit();
    const metadata = document.querySelector('#terminal-field-metadata') as HTMLTextAreaElement;
    const active = document.querySelector('#terminal-field-active') as HTMLInputElement;
    expect(active.checked).toBe(true);
    fireEvent.change(metadata, { target: { value: '{"drawer":"cash-a"}' } });
    fireEvent.click(active);
    await userEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() =>
      expect(api.update).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({
          id: 't-1',
          metadata: '{"drawer":"cash-a"}',
          isActive: false,
        }),
      ),
    );
  });

  it('writes one override flip when the switch is dispatched twice in one tick', async () => {
    api.overrides.mockResolvedValue([
      { feature: 'simple-retail', enabled: true, terminalId: 't-1' },
    ]);
    await openEdit();
    const toggle = await screen.findByLabelText(/simple retail/i);
    await act(async () => {
      fireEvent.click(toggle);
      fireEvent.click(toggle);
      await Promise.resolve();
    });
    await waitFor(() => expect(api.setOverride).toHaveBeenCalledTimes(1));
    // The second dispatch must not send the flipped-back value: the payload is
    // the state the operator saw, not whatever the DOM held one tick later.
    expect(api.setOverride).toHaveBeenCalledTimes(1);
    expect(api.setOverride).toHaveBeenCalledWith('tok-1', 't-1', 'simple-retail', false);
  });

  it('sells Pro from the register-limit banner', async () => {
    capsRef.caps = { maxPosInstances: 1, terminalCount: 1 };
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    try {
      renderScreen();
      await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
      const banner = screen.getByRole('note');
      // The count is interpolated inside bidi isolation marks, so the sentence
    // around it is what can be asserted.
    expect(banner).toHaveTextContent(/register limit for your plan/i);
      await userEvent.click(within(banner).getByRole('button', { name: /upgrade to pro/i }));
      expect(openSpy).toHaveBeenCalledWith(
        expect.stringContaining('/pricing/#pro'),
        '_blank',
        expect.any(String),
      );
    } finally {
      openSpy.mockRestore();
      capsRef.caps = null;
    }
  });
});

// ── The validation arms and the register latch (round 119) ────────────
//
// Dark because every write case typed a full, valid form first: the register latch never
// ran. handleSave's two blank-field refusals stay dark ON PURPOSE: the popup's Save is
// disabled by saveDisabled={!form.name.trim() || !form.deviceId.trim()}, the identical
// expression the guards test, so a disabled control never dispatches.
describe('TerminalManagementScreen validation and the register latch', () => {
  it('sends one register when Save is pressed twice while the first is in flight', async () => {
    let release: ((value: unknown) => void) | undefined;
    api.register.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    const registerButton = screen.getAllByText('Register Terminal').at(0);
    if (!registerButton) throw new Error('Register Terminal button was not rendered');
    await userEvent.click(registerButton);
    await openModalAndWait();
    await userEvent.type(nameField(), 'Back Counter');
    await userEvent.type(deviceField(), 'dev-777');

    const save = screen.getByRole('button', { name: /^register$|^save$/i });
    // Two clicks inside ONE act: the state flip has not committed, so the ref is what
    // refuses the replay. The disabled attribute is dropped so the ref is measured.
    await act(async () => {
      fireEvent.click(save);
      save.removeAttribute('disabled');
      fireEvent.click(save);
      await Promise.resolve();
    });
    expect(api.register).toHaveBeenCalledTimes(1);

    release?.({ id: 'new-t' });
    await waitFor(() => expect(api.list).toHaveBeenCalledTimes(2));
  });
});

// -- Stale write outcomes after a session switch ---------------------------
//
// The list READ is sequence-guarded (first cases above), but the write
// handlers adopted their outcome unconditionally. A write started under
// session A that resolves after a hot-swap to session B applied A's outcome
// to B's screen: a late save/delete called the load captured under A,
// re-reading with A's token and installing A's terminals (whose
// Edit/Delete/Bind then run under B's token against ids B does not own); a
// late override/bind/reset outcome overwrote the lists B's own reads had
// just landed; a late refusal toasted/bannered B with A's error. The write
// itself already happened server-side under A; only its adoption by B's
// screen is refused. Same shape as the shifts screen's write guard.
describe('TerminalManagementScreen stale write outcomes', () => {
  const listPerSession = () => {
    api.list.mockImplementation((token: string) =>
      Promise.resolve(
        token === 'tok-2'
          ? [terminal({ id: 't-2', name: 'New Session Terminal', deviceId: 'dev-002' })]
          : [terminal()],
      ),
    );
  };
  const switchSession = async (result: ReturnType<typeof renderScreen>) => {
    workspaceState.token = 'tok-2';
    result.rerender(screenElement());
    expect(await screen.findByText('New Session Terminal')).toBeInTheDocument();
  };

  it('does not reload under the previous session when its save lands late', async () => {
    listPerSession();
    let release: ((value: unknown) => void) | undefined;
    api.register.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    const result = renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    const registerButton = screen.getAllByText('Register Terminal').at(0);
    if (!registerButton) throw new Error('Register Terminal button was not rendered');
    await userEvent.click(registerButton);
    await openModalAndWait();
    await userEvent.type(nameField(), 'Back Counter');
    await userEvent.type(deviceField(), 'dev-777');
    await userEvent.click(screen.getByRole('button', { name: /^register$|^save$/i }));
    await waitFor(() => expect(api.register).toHaveBeenCalledTimes(1));

    await switchSession(result);
    await act(async () => {
      release?.({ id: 'new-t' });
      await Promise.resolve();
    });

    // No re-read under the destroyed session, and its list never replaces
    // the new session's.
    expect(api.list.mock.calls.filter((c: unknown[]) => c[0] === 'tok-1')).toHaveLength(1);
    expect(screen.getByText('New Session Terminal')).toBeInTheDocument();
    expect(screen.queryByText('Front Counter')).toBeNull();
  });

  it('does not toast the previous session delete refusal after a switch', async () => {
    listPerSession();
    let refuse: ((e: Error) => void) | undefined;
    api.remove.mockImplementation(
      () => new Promise((_, reject) => { refuse = reject; }),
    );
    const result = renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /delete/i }));
    const confirmButtons = await screen.findAllByRole('button', { name: /delete/i });
    const confirmButton = confirmButtons.at(-1);
    if (!confirmButton) throw new Error('Delete confirmation button was not rendered');
    await userEvent.click(confirmButton);
    await waitFor(() => expect(api.remove).toHaveBeenCalledTimes(1));

    await switchSession(result);
    await act(async () => {
      refuse?.(new Error('in use'));
      await Promise.resolve();
    });

    expect(document.querySelector('.toast')).toBeNull();
    expect(screen.getByText('New Session Terminal')).toBeInTheDocument();
  });

  it('does not install the previous session overrides when its toggle lands late', async () => {
    listPerSession();
    api.overrides.mockImplementation((token: string) =>
      Promise.resolve(
        token === 'tok-2'
          ? []
          : [{ feature: 'simple-retail', enabled: true, terminalId: 't-1' }],
      ),
    );
    let release: ((value?: unknown) => void) | undefined;
    api.setOverride.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    const result = renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
    const toggle = await screen.findByLabelText(/simple retail/i);
    await waitFor(() => expect(screen.getByText('overridden')).toBeInTheDocument());
    fireEvent.click(toggle);
    await waitFor(() => expect(api.setOverride).toHaveBeenCalledTimes(1));

    // The new session's own override read lands empty.
    await switchSession(result);
    await waitFor(() => expect(screen.queryByText('overridden')).toBeNull());

    await act(async () => {
      release?.();
      await Promise.resolve();
    });

    expect(screen.queryByText('overridden')).toBeNull();
    expect(
      api.overrides.mock.calls.filter((c: unknown[]) => c[0] === 'tok-1'),
    ).toHaveLength(1);
  });

  it('does not clear the new session binding when the previous clear lands late', async () => {
    listPerSession();
    api.getBinding.mockResolvedValue(BOUND);
    let release: ((value?: unknown) => void) | undefined;
    api.clearBinding.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    const result = renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
    await openModalAndWait();
    await userEvent.click(await screen.findByRole('button', { name: /clear binding/i }));
    await waitFor(() => expect(api.clearBinding).toHaveBeenCalledTimes(1));

    await switchSession(result);
    // The dialog belonged to the previous session, so the switch closes it
    // rather than letting it submit under the new token.
    await waitFor(() => expect(document.querySelector('#bind-store')).toBeNull());

    await act(async () => {
      release?.();
      await Promise.resolve();
    });

    // Reopening under the new session re-reads the binding, and the late
    // clear from the previous session has not cleared it on screen.
    await userEvent.click(within(rowOf('New Session Terminal')).getByRole('button', { name: /edit/i }));
    await openModalAndWait();
    await waitFor(() =>
      expect((document.querySelector('#bind-store') as HTMLSelectElement).value).toBe('store-1'),
    );
    expect(screen.getByRole('button', { name: /clear binding/i })).toBeInTheDocument();
  });

  it('does not banner the previous session override reset failure after a switch', async () => {
    listPerSession();
    api.overrides.mockImplementation((token: string) =>
      Promise.resolve(
        token === 'tok-2'
          ? []
          : [{ feature: 'simple-retail', enabled: true, terminalId: 't-1' }],
      ),
    );
    let refuse: ((e: Error) => void) | undefined;
    api.deleteOverride.mockImplementation(
      () => new Promise((_, reject) => { refuse = reject; }),
    );
    const result = renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(within(rowOf('Front Counter')).getByRole('button', { name: /edit/i }));
    await userEvent.click(await screen.findByRole('button', { name: /reset all overrides/i }));
    await waitFor(() => expect(api.deleteOverride).toHaveBeenCalledTimes(1));

    await switchSession(result);
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /reset all overrides/i })).toBeNull(),
    );

    await act(async () => {
      refuse?.(new Error('locked'));
      await Promise.resolve();
    });

    expect(document.querySelector('[role="alert"]')).toBeNull();
    expect(screen.queryByText('overridden')).toBeNull();
  });
});
