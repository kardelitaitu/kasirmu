// ── TerminalManagementScreen: branch behaviours the flow suites miss ────
//
// The suites in src/__tests__ cover the table, the write paths and the
// double-tap guards. This file lives with the feature and covers the
// branches they never reach: reopening the SAME terminal's edit dialog,
// the reset-overrides write (including its double-failure fallback), the
// binding selectors' store-change arms, retry/empty-state recovery, and
// the register form's trim/null arms.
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

const { api, workspaces, session } = vi.hoisted(() => ({
  session: { token: 'tok-1' },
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
  useWorkspace: () => ({ sessionToken: session.token }),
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

const screenElement = () => (
  <LocalizationProvider l10n={l10n}>
    <ToastProvider>
      <TerminalManagementScreen />
    </ToastProvider>
  </LocalizationProvider>
);

const renderScreen = () => render(screenElement());

/** Hot-swap the signed-in session under the mounted screen, as a cashier
 *  switch does without remounting it. */
const switchSession = (result: ReturnType<typeof renderScreen>) => {
  session.token = 'tok-2';
  result.rerender(screenElement());
};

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
  session.token = 'tok-1';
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

describe('TerminalManagementScreen override write mutual exclusion', () => {
  // Toggle and Reset-all write the SAME override list but held separate
  // latches: a toggle dispatched while a reset was deleting could land
  // after the deletes and resurrect an override the reset had just
  // cleared, and a reset dispatched while a toggle was in flight could
  // be undone by that toggle's refetch/rollback. Each must refuse while
  // the other is in flight (the bind/clear pair already shares a latch
  // for exactly this reason).
  const oneOverride = [
    { feature: 'cloud-sync', enabled: true, terminalId: 't-1' },
  ];

  async function openWithOverride() {
    renderScreen();
    await openEdit();
    const reset = await screen.findByRole('button', {
      name: /reset all overrides/i,
    });
    const toggle = await waitFor(() => {
      const el = document.querySelector('#toggle-cloud-sync');
      expect(el).not.toBeNull();
      expect((el as HTMLInputElement).checked).toBe(true);
      return el as HTMLInputElement;
    });
    return { reset, toggle };
  }

  it('does not write a toggle while a reset is in flight', async () => {
    api.overrides.mockResolvedValue(oneOverride);
    let release!: () => void;
    api.deleteOverride.mockReturnValue(
      new Promise<void>((res) => { release = () => res(); }),
    );
    const { reset, toggle } = await openWithOverride();

    act(() => {
      fireEvent.click(reset);
      fireEvent.click(toggle);
    });
    expect(api.deleteOverride).toHaveBeenCalledTimes(1);
    expect(api.setOverride).not.toHaveBeenCalled();

    release();
    await waitFor(() =>
      expect(
        screen.queryByRole('button', { name: /reset all overrides/i }),
      ).toBeNull(),
    );
  });

  it('does not reset while a toggle write is in flight', async () => {
    api.overrides.mockResolvedValue(oneOverride);
    let release!: () => void;
    api.setOverride.mockReturnValue(
      new Promise<void>((res) => { release = () => res(); }),
    );
    const { reset, toggle } = await openWithOverride();

    act(() => {
      fireEvent.click(toggle);
      fireEvent.click(reset);
    });
    expect(api.setOverride).toHaveBeenCalledTimes(1);
    expect(api.deleteOverride).not.toHaveBeenCalled();

    release();
    await waitFor(() => expect(api.overrides).toHaveBeenCalledTimes(2));
    // The refused reset was not consumed: it is still offered afterwards.
    expect(
      screen.getByRole('button', { name: /reset all overrides/i }),
    ).toBeInTheDocument();
  });
});

describe('TerminalManagementScreen binding selector branches', () => {
  it('shows a tampered signature and no instance for a store-only binding', async () => {
    api.getBinding.mockResolvedValue({
      bounded: true,
      boundStoreId: 'store-1',
      boundInstanceId: null,
      signatureValid: false,
    });
    api.locations.mockResolvedValue([
      { id: 'store-1', name: 'Main', is_primary: true },
      { id: 'store-2', name: 'Branch', is_primary: false },
    ]);
    renderScreen();
    await openEdit();

    // The operator must see the claim is untrusted, not a plain "bound"
    // state: a tampered binding signature is exactly what this line exists
    // to surface.
    await waitFor(() =>
      expect(screen.getByText(/invalid \/ tampered/i)).toBeInTheDocument(),
    );
    expect(screen.queryByText(/instance:/i)).toBeNull();
    // Already bound, so the write is an update; and with no instance chosen
    // it stays disarmed until the operator picks one.
    const update = screen.getByRole('button', { name: /update binding/i });
    expect((update as HTMLButtonElement).disabled).toBe(true);
    const store = document.querySelector('#bind-store') as HTMLSelectElement;
    expect(store.value).toBe('store-1');
    const options = Array.from(store.options).map((o) => o.textContent);
    expect(options).toContain('Main (Primary)');
    expect(options).toContain('Branch');
  });

  it('clears a stale instance selection when the store changes, and reports a failed instance read', async () => {
    api.getBinding.mockResolvedValue(BOUND);
    api.locations.mockResolvedValue([
      { id: 'store-1', name: 'Main', is_primary: true },
      { id: 'store-2', name: 'Branch', is_primary: false },
      { id: 'store-3', name: 'Depot', is_primary: false },
    ]);
    workspaces.mockImplementation((_tok: string, storeId: string) =>
      storeId === 'store-3'
        ? Promise.reject(new Error('ipc down'))
        : Promise.resolve([
            { instance_id: 'inst-1', name: 'Register', type_key: 'pos' },
          ]),
    );
    renderScreen();
    await openEdit();

    const instance = document.querySelector('#bind-instance') as HTMLSelectElement;
    await waitFor(() => expect(instance.value).toBe('inst-1'));

    // Store-2 offers the same instance id, so the selection survives...
    const store = document.querySelector('#bind-store') as HTMLSelectElement;
    fireEvent.change(store, { target: { value: 'store-2' } });
    await waitFor(() => expect(workspaces).toHaveBeenCalledWith('tok-1', 'store-2'));
    await waitFor(() => expect(instance.value).toBe('inst-1'));

    // ...but a store whose instance read fails must not keep the previous
    // store's instance armed for Bind, and must say why the list is empty.
    fireEvent.change(store, { target: { value: 'store-3' } });
    await waitFor(() =>
      expect(
        screen.getByText(/failed to load this store's workspace instances/i),
      ).toBeInTheDocument(),
    );
    expect(instance.value).toBe('');
    expect(
      (screen.getByRole('button', { name: /update binding/i }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
  });

  it('disarms the instance picker when the store selection is cleared', async () => {
    api.getBinding.mockResolvedValue(BOUND);
    renderScreen();
    await openEdit();
    const instance = document.querySelector('#bind-instance') as HTMLSelectElement;
    await waitFor(() => expect(instance.value).toBe('inst-1'));

    const store = document.querySelector('#bind-store') as HTMLSelectElement;
    fireEvent.change(store, { target: { value: '' } });
    await waitFor(() => expect(instance.value).toBe(''));
    expect(instance.disabled).toBe(true);
    expect(
      (screen.getByRole('button', { name: /update binding/i }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    // Clearing the picker is not clearing the binding: the stored claim and
    // its Clear control stay until the operator actually clears it.
    expect(screen.getByRole('button', { name: /clear binding/i })).toBeInTheDocument();
  });
});

describe('TerminalManagementScreen table recovery states', () => {
  it('recovers from a failed load when Retry succeeds', async () => {
    api.list
      .mockRejectedValueOnce(new Error('ipc down'))
      .mockResolvedValue([terminal()]);
    renderScreen();
    const retry = await screen.findByRole('button', { name: /retry/i });
    await userEvent.click(retry);
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    expect(api.list).toHaveBeenCalledTimes(2);
    expect(screen.queryByRole('button', { name: /retry/i })).toBeNull();
  });

  it('opens the register dialog from the empty state action', async () => {
    api.list.mockResolvedValue([]);
    renderScreen();
    await waitFor(() =>
      expect(screen.getByText(/no terminals registered yet/i)).toBeInTheDocument(),
    );
    // Header button plus the empty-state action share the label; the empty
    // state's is the one inside the card, and it must open the same dialog.
    const actions = screen.getAllByRole('button', { name: /register terminal/i });
    expect(actions.length).toBe(2);
    await userEvent.click(actions[actions.length - 1]!);
    await waitFor(() =>
      expect(screen.getByText('Register New Terminal')).toBeInTheDocument(),
    );
  });

  it('shows the terminal code badge only when the terminal carries a code', async () => {
    api.list.mockResolvedValue([
      terminal({ code: 'A7' } as Partial<TerminalDto>),
      terminal({ id: 't-2', name: 'Bar', deviceId: 'dev-002' }),
    ]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    expect(within(rowOf('Front Counter')).getByText('#A7')).toBeInTheDocument();
    expect(within(rowOf('Bar')).queryByText(/^#/)).toBeNull();
  });
});

describe('TerminalManagementScreen register form arms', () => {
  it('trims name and device id and sends empty secret and metadata as null', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(screen.getAllByText('Register Terminal')[0]!);
    const name = await waitFor(() => {
      const el = document.querySelector('#terminal-field-name');
      expect(el).not.toBeNull();
      return el as HTMLInputElement;
    });
    const device = document.querySelector('#terminal-field-device-id') as HTMLInputElement;
    await userEvent.type(name, '  Back Counter  ');
    await userEvent.type(device, '  dev-777  ');
    await userEvent.click(screen.getByRole('button', { name: /^register$/i }));
    await waitFor(() =>
      expect(api.register).toHaveBeenCalledWith('tok-1', {
        name: 'Back Counter',
        deviceId: 'dev-777',
        terminalSecret: null,
        metadata: null,
      }),
    );
  });

  it('sends whitespace-only secret and metadata as null, like empty ones', async () => {
    // Blank is absent for the two optional fields too: the empty-string arm
    // above already sends null, but a field the operator tabbed through and
    // left holding spaces is truthy, so register stored a whitespace secret
    // (a credential no terminal can present as typed) and whitespace
    // metadata verbatim -- while the edit path trims metadata, so the same
    // blank read back differently depending on which door wrote it.
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(screen.getAllByText('Register Terminal')[0]!);
    const name = await waitFor(() => {
      const el = document.querySelector('#terminal-field-name');
      expect(el).not.toBeNull();
      return el as HTMLInputElement;
    });
    const device = document.querySelector('#terminal-field-device-id') as HTMLInputElement;
    const secret = document.querySelector('#terminal-field-secret') as HTMLInputElement;
    const metadata = document.querySelector('#terminal-field-metadata') as HTMLTextAreaElement;
    await userEvent.type(name, 'Back Counter');
    await userEvent.type(device, 'dev-777');
    await userEvent.type(secret, '   ');
    await userEvent.type(metadata, '  ');
    await userEvent.click(screen.getByRole('button', { name: /^register$/i }));
    await waitFor(() =>
      expect(api.register).toHaveBeenCalledWith('tok-1', {
        name: 'Back Counter',
        deviceId: 'dev-777',
        terminalSecret: null,
        metadata: null,
      }),
    );
  });

  it('keeps Register disarmed for whitespace-only name or device id', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(screen.getAllByText('Register Terminal')[0]!);
    const name = await waitFor(() => {
      const el = document.querySelector('#terminal-field-name');
      expect(el).not.toBeNull();
      return el as HTMLInputElement;
    });
    const device = document.querySelector('#terminal-field-device-id') as HTMLInputElement;
    const save = screen.getByRole('button', { name: /^register$/i }) as HTMLButtonElement;
    await userEvent.type(name, '   ');
    await userEvent.type(device, 'dev-777');
    expect(save.disabled).toBe(true);
    await userEvent.clear(name);
    await userEvent.type(name, 'Back Counter');
    await userEvent.clear(device);
    await userEvent.type(device, '   ');
    expect(save.disabled).toBe(true);
    expect(api.register).not.toHaveBeenCalled();
  });
});

describe('TerminalManagementScreen first-time override', () => {
  it('writes a first override and shows it as overridden after the refetch', async () => {
    api.overrides
      .mockResolvedValueOnce([])
      .mockResolvedValue([
        { feature: 'cloud-sync', enabled: true, terminalId: 't-1' },
      ]);
    renderScreen();
    await openEdit();
    const toggle = await waitFor(() => {
      const el = document.querySelector('#toggle-cloud-sync') as HTMLInputElement;
      expect(el).not.toBeNull();
      expect(el.disabled).toBe(false);
      return el;
    });
    expect(toggle.checked).toBe(false);
    await userEvent.click(toggle);
    await waitFor(() =>
      expect(api.setOverride).toHaveBeenCalledWith('tok-1', 't-1', 'cloud-sync', true),
    );
    // The refetched row is what marks the feature overridden (badge + group
    // count + Reset affordance); the optimistic flip alone must not invent it.
    await waitFor(() => expect(toggle.checked).toBe(true));
    await waitFor(() => {
      const count = document.querySelector('.terminal-mgmt-feature-group-count');
      expect(count).not.toBeNull();
      // The count is interpolated inside bidi isolation marks.
      expect(count?.textContent).toMatch(/1.*override/);
    });
    expect(screen.getByText('overridden')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: /reset all overrides/i }),
    ).toBeInTheDocument();
  });
});

describe('TerminalManagementScreen reset when the reconciliation read also fails', () => {
  it('drops confirmed deletes locally so the retry only re-attempts what remains', async () => {
    const both = [
      { feature: 'simple-retail', enabled: true, terminalId: 't-1' },
      { feature: 'kitchen-display', enabled: true, terminalId: 't-1' },
    ];
    // First read lists both; the reconciliation re-read after the partial
    // reset fails too, so the screen cannot learn the remaining list from
    // the backend and must reconcile from the delete outcomes it saw.
    api.overrides
      .mockResolvedValueOnce(both)
      .mockRejectedValue(new Error('ipc down'));
    let kitchenAttempts = 0;
    api.deleteOverride.mockImplementation(
      (_tok: string, _id: string, feature: string) =>
        feature === 'kitchen-display' && ++kitchenAttempts === 1
          ? Promise.reject(new Error('locked'))
          : Promise.resolve(undefined),
    );
    renderScreen();
    await openEdit();
    await userEvent.click(
      await screen.findByRole('button', { name: /reset all overrides/i }),
    );

    // The failure is reported, and the confirmed delete stops being listed
    // even though the re-read never answered: keeping it listed would make
    // every retry re-delete a gone row, fail on its NotFound, and trap the
    // operator with an override the backend already cleared.
    await waitFor(() =>
      expect(document.querySelector('[role="alert"]')).not.toBeNull(),
    );
    await waitFor(() => expect(screen.getAllByText('overridden')).toHaveLength(1));
    const simple = document.querySelector('#toggle-simple-retail') as HTMLInputElement;
    const kitchen = document.querySelector('#toggle-kitchen-display') as HTMLInputElement;
    expect(simple.checked).toBe(false);
    expect(kitchen.checked).toBe(true);

    // The retry deletes only the row that actually remains and clears the
    // stale alert.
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

describe('TerminalManagementScreen store switch to a store without the instance', () => {
  it('clears the stale instance selection on a successful read and disarms Bind', async () => {
    api.getBinding.mockResolvedValue(BOUND);
    api.locations.mockResolvedValue([
      { id: 'store-1', name: 'Main', is_primary: true },
      { id: 'store-2', name: 'Branch', is_primary: false },
    ]);
    workspaces.mockImplementation((_tok: string, storeId: string) =>
      Promise.resolve(
        storeId === 'store-2'
          ? [{ instance_id: 'inst-2', name: 'Branch Register', type_key: 'pos' }]
          : [{ instance_id: 'inst-1', name: 'Register', type_key: 'pos' }],
      ),
    );
    renderScreen();
    await openEdit();
    const instance = document.querySelector('#bind-instance') as HTMLSelectElement;
    await waitFor(() => expect(instance.value).toBe('inst-1'));

    // The new store answers fine but does not offer inst-1: the selection
    // must not survive into a Bind that pairs store-2 with another store's
    // instance, and this is a successful read, so no error is shown.
    const store = document.querySelector('#bind-store') as HTMLSelectElement;
    fireEvent.change(store, { target: { value: 'store-2' } });
    await waitFor(() =>
      expect(Array.from(instance.options).map((o) => o.value)).toContain('inst-2'),
    );
    await waitFor(() => expect(instance.value).toBe(''));
    expect(
      screen.queryByText(/failed to load this store's workspace instances/i),
    ).toBeNull();
    const update = screen.getByRole('button', {
      name: /update binding/i,
    }) as HTMLButtonElement;
    expect(update.disabled).toBe(true);

    // Picking an instance the new store actually offers re-arms the write.
    fireEvent.change(instance, { target: { value: 'inst-2' } });
    await waitFor(() => expect(update.disabled).toBe(false));
  });
});

describe('TerminalManagementScreen clearing metadata on edit', () => {
  it('sends an explicit empty metadata instead of null so the clear lands', async () => {
    // The update DTO reads a null metadata as "leave unchanged" (the
    // bridge only writes Some(meta)), so clearing the textarea and
    // sending null reported success while the old metadata silently
    // came back on reopen. An explicit empty string is the clear the
    // backend actually applies.
    api.list.mockResolvedValue([
      terminal({ metadata: '{"drawer":"cash-a"}' }),
    ]);
    renderScreen();
    await openEdit();
    const metadata = document.querySelector(
      '#terminal-field-metadata',
    ) as HTMLTextAreaElement;
    expect(metadata.value).toBe('{"drawer":"cash-a"}');
    fireEvent.change(metadata, { target: { value: '' } });
    await userEvent.click(screen.getByRole('button', { name: /^save$/i }));
    await waitFor(() =>
      expect(api.update).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({ id: 't-1', metadata: '' }),
      ),
    );
  });
});

describe("TerminalManagementScreen load error versus form error", () => {
  it("keeps the failed-load claim after opening and cancelling Register", async () => {
    // One shared error state served both the list read and the form.
    // Opening Register cleared it, so cancelling the dialog landed on
    // the empty state -- a claim that no terminals exist, made by a
    // screen whose only list read never answered. An operator who
    // believes that registers a duplicate device id against a terminal
    // the backend already holds.
    api.list.mockRejectedValue(new Error("ipc down"));
    renderScreen();
    await screen.findByRole("button", { name: /retry/i });
    await userEvent.click(screen.getByRole("button", { name: /register terminal/i }));
    await waitFor(() =>
      expect(document.querySelector("#terminal-field-name")).not.toBeNull(),
    );
    await userEvent.click(screen.getByTestId("settings-popup-cancel"));
    await waitFor(() =>
      expect(document.querySelector("#terminal-field-name")).toBeNull(),
    );
    expect(screen.getByRole("button", { name: /retry/i })).toBeInTheDocument();
    expect(screen.queryByText(/no terminals registered yet/i)).toBeNull();
  });

  it("keeps the loaded table behind the dialog when a save fails", async () => {
    // The same shared state, other direction: a refused save wrote the
    // form error into the slot the table branch reads as a failed
    // load, so the loaded rows vanished behind a "Failed to load
    // terminals" card while the dialog reported the save refusal.
    api.update.mockRejectedValue(new Error("device id taken"));
    renderScreen();
    await openEdit();
    await userEvent.click(screen.getByRole("button", { name: /^save$/i }));
    await waitFor(() => expect(api.update).toHaveBeenCalledTimes(1));
    expect(await screen.findByText(/failed to save terminal/i)).toBeInTheDocument();
    expect(screen.getByText("Front Counter")).toBeInTheDocument();
    expect(screen.queryByText(/failed to load terminals\. please try again/i)).toBeNull();
  });
});

describe('TerminalManagementScreen dialogs left open across a session switch', () => {
  it('closes an edit dialog typed under the previous session instead of saving it under the new token', async () => {
    // The write guards refuse to ADOPT a tok-1 write that lands after the
    // switch. A dialog merely OPEN across the switch was not covered: the
    // edit form (and its overrides/binding sections) stayed up while the
    // table underneath became tok-2's, so pressing Save then started a NEW
    // write under tok-2 against tok-1's terminal id.
    const result = renderScreen();
    await openEdit();
    const name = document.querySelector('#terminal-field-name') as HTMLInputElement;
    fireEvent.change(name, { target: { value: 'Renamed under tok-1' } });

    switchSession(result);

    await waitFor(() =>
      expect(document.querySelector('#terminal-field-name')).toBeNull(),
    );
    expect(api.update).not.toHaveBeenCalled();
    // The new session's own list read still ran.
    await waitFor(() => expect(api.list).toHaveBeenCalledWith('tok-2'));
  });

  it('closes a delete confirmation for the previous session terminal instead of deleting it under the new token', async () => {
    // Same carryover, destructive arm: the confirmation names tok-1's
    // terminal, and confirming after the swap would delete that id under
    // tok-2's authority.
    const result = renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(
      within(rowOf('Front Counter')).getByRole('button', { name: /delete/i }),
    );
    const confirm = await screen.findByRole('button', { name: /^delete$/i });

    switchSession(result);

    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /^delete$/i })).toBeNull(),
    );
    expect(confirm).not.toBeInTheDocument();
    expect(api.remove).not.toHaveBeenCalled();
  });
});

describe('TerminalManagementScreen dismissal while a write is in flight', () => {
  it('keeps the edit dialog open on Escape and X while saving, so the refusal lands in it', async () => {
    // Cancel is disabled while saving, but Escape, the X and the overlay
    // reach closeModal directly and bypassed that rule -- the shifts
    // dialogs guard the same paths. Closing mid-save cleared the editing
    // target, and the refusal then wrote its error into a closed dialog:
    // the operator reopened the terminal to its old values with no word
    // that the save they typed never landed.
    let rejectSave: (err: Error) => void = () => {};
    api.update.mockImplementation(
      () => new Promise((_res, rej) => { rejectSave = rej; }),
    );
    renderScreen();
    await openEdit();
    const name = document.querySelector('#terminal-field-name') as HTMLInputElement;
    fireEvent.change(name, { target: { value: 'Renamed Counter' } });
    await userEvent.click(screen.getByRole('button', { name: /^save$/i }));
    await waitFor(() => expect(api.update).toHaveBeenCalledTimes(1));

    await userEvent.keyboard('{Escape}');
    expect(document.querySelector('#terminal-field-name')).not.toBeNull();
    await userEvent.click(screen.getByTestId('settings-popup-close'));
    expect(document.querySelector('#terminal-field-name')).not.toBeNull();

    // The write refuses: the error must be visible in the still-open
    // dialog, next to the typed values it refused.
    await act(async () => { rejectSave(new Error('device id taken')); });
    expect(await screen.findByText(/failed to save terminal/i)).toBeInTheDocument();
    expect(
      (document.querySelector('#terminal-field-name') as HTMLInputElement).value,
    ).toBe('Renamed Counter');

    // Once no write is in flight, dismissal works again.
    await userEvent.click(screen.getByTestId('settings-popup-cancel'));
    await waitFor(() =>
      expect(document.querySelector('#terminal-field-name')).toBeNull(),
    );
  });

  it('keeps the delete confirmation open on Escape while deleting', async () => {
    // Same bypass, destructive arm: the confirmation could be dismissed
    // mid-delete, so its outcome arrived with no dialog to report in and
    // the operator could reopen Edit on a terminal being deleted under
    // them.
    let releaseDelete: () => void = () => {};
    api.remove.mockImplementation(
      () => new Promise<void>((res) => { releaseDelete = () => res(); }),
    );
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(
      within(rowOf('Front Counter')).getByRole('button', { name: /delete/i }),
    );
    await userEvent.click(await screen.findByRole('button', { name: /^delete$/i }));
    await waitFor(() => expect(api.remove).toHaveBeenCalledTimes(1));

    await userEvent.keyboard('{Escape}');
    expect(screen.getByRole('button', { name: /^delete$/i })).toBeInTheDocument();

    await act(async () => { releaseDelete(); });
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /^delete$/i })).toBeNull(),
    );
  });

  it('closes the delete confirmation on Escape and Cancel while no delete is in flight (TCV-001)', async () => {
    // The guard's other arm: requestCloseDelete must actually close
    // when deletingRef is clear, or the confirmation traps the
    // operator until they confirm a delete they meant to abandon.
    renderScreen();
    await waitFor(() => expect(screen.getByText('Front Counter')).toBeInTheDocument());
    await userEvent.click(
      within(rowOf('Front Counter')).getByRole('button', { name: /delete/i }),
    );
    expect(await screen.findByRole('button', { name: /^delete$/i })).toBeInTheDocument();

    await userEvent.keyboard('{Escape}');
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /^delete$/i })).toBeNull(),
    );
    expect(api.remove).not.toHaveBeenCalled();

    // Reopen and abandon via Cancel: same close, still no delete.
    await userEvent.click(
      within(rowOf('Front Counter')).getByRole('button', { name: /delete/i }),
    );
    expect(await screen.findByRole('button', { name: /^delete$/i })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /^cancel$/i }));
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: /^delete$/i })).toBeNull(),
    );
    expect(api.remove).not.toHaveBeenCalled();
  });
});

describe('TerminalManagementScreen override toggle when only the refetch fails', () => {
  it('keeps the landed flip and reports the read, not a refused update', async () => {
    // The write and the reconciliation read are two different claims.
    // When the write lands and only the refetch fails, rolling the
    // switch back advertises the state the backend no longer holds,
    // and "Failed to update" tells the operator the flip was refused
    // when it was stored. The honest report is the failed read, with
    // the landed value still showing.
    api.overrides
      .mockResolvedValueOnce([
        { feature: 'cloud-sync', enabled: false, terminalId: 't-1' },
      ])
      .mockRejectedValue(new Error('ipc down'));
    renderScreen();
    await openEdit();
    const toggle = await waitFor(() => {
      const el = document.querySelector('#toggle-cloud-sync') as HTMLInputElement;
      expect(el).not.toBeNull();
      expect(el.disabled).toBe(false);
      return el;
    });
    expect(toggle.checked).toBe(false);

    await userEvent.click(toggle);

    await waitFor(() =>
      expect(api.setOverride).toHaveBeenCalledWith('tok-1', 't-1', 'cloud-sync', true),
    );
    expect(
      await screen.findByText('Failed to load feature overrides'),
    ).toBeInTheDocument();
    expect(screen.queryByText('Failed to update feature override')).toBeNull();
    expect(toggle.checked).toBe(true);
  });
});
