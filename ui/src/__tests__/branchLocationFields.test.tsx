// ---- BranchLocationFields — the serialized blur-persist loop ----------
//
// The component exists because four fields each persist on blur, and naive
// per-field saves race: blurring Address then Currency before the first update
// resolves builds the second payload from the STALE pre-Address profile and
// silently overwrites the address the operator just typed. The component's own
// header says so, and the drain loop is the fix.
//
// Measured before this file existed, over the four topology suites that mount
// it (topologyInspectorDrawer, nodeTopologyEditorTimezoneSelect,
// nodeTopologyEditorWarehouseAndCanvas, nodeTopologyEditorWiresAndShortcuts):
// 54/74 statements = 73.0%. Dark: the persist guard, the queue branch, the
// drain continuation, the failure toast, the no-token load arm, the read
// rejection, the null-profile return, and THREE of the four onChange writers
// (address, currency, tax_id — only timezone was ever driven).
//
// This suite mounts the component DIRECTLY with its real Fluent bundles and a
// reactive session token, because 'what does a blur write' is the component's
// contract and the editor's suites own the integration around it.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { useSyncExternalStore } from 'react';
import { useLocalization } from '@fluent/react';
import { renderWithFluent } from '@/__tests__/test-utils/render';
import { BranchLocationFields } from '@/features/locations/topologyBranchLocationFields';
import type * as locationsApi from '@/api/locations';
import multiLocationFtl from '@/locales/multi-location.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const { mockGet, mockUpdate, mockToast } = vi.hoisted(() => ({
  mockGet: vi.fn(),
  mockUpdate: vi.fn(),
  mockToast: vi.fn(),
}));

vi.mock('@/api/locations', async () => {
  const actual = await vi.importActual<typeof locationsApi>('@/api/locations');
  return {
    ...actual,
    getLocationProfileScoped: (...args: unknown[]) => mockGet(...args),
    updateLocationProfileScoped: (...args: unknown[]) => mockUpdate(...args),
  };
});

vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockToast }),
}));

const { tokenStore } = vi.hoisted(() => {
  let value: string | null = 'tok-1';
  const listeners = new Set<() => void>();
  return {
    tokenStore: {
      get: () => value,
      set: (next: string | null) => { value = next; listeners.forEach((l) => l()); },
      subscribe: (l: () => void) => { listeners.add(l); return () => listeners.delete(l); },
      reset: () => { value = 'tok-1'; },
    },
  };
});

const beginEdit = vi.fn();

function profile(over: Record<string, unknown> = {}) {
  return {
    node_id: 'node-1',
    address: 'Jl. Merdeka 1',
    currency: 'IDR',
    timezone: 'Asia/Jakarta',
    tax_id: '1234567890',
    ...over,
  } as never;
}

/** Mounts the component with a token the test can LAPSE mid-life. */
function mount() {
  function Harness() {
    // The REAL l10n: the component resolves placeholders and the timezone
    // aria-label through it, so a stub would hide which strings the operator
    // actually reads. Labels come from the bundles via <Localized>.
    const { l10n } = useLocalization();
    const token = useSyncExternalStore(tokenStore.subscribe, tokenStore.get);
    return (
      <BranchLocationFields
        nodeId="node-1"
        sessionToken={token}
        l10n={l10n}
        beginInspectorEdit={beginEdit}
      />
    );
  }
  return renderWithFluent(<Harness />, multiLocationFtl, sharedFtl);
}

async function fields() {
  return {
    address: await screen.findByRole('textbox', { name: 'Address' }),
    currency: screen.getByRole('textbox', { name: 'Currency' }),
    timezone: screen.getByRole('combobox', { name: 'Timezone' }),
    taxId: screen.getByRole('textbox', { name: 'Tax ID' }),
  };
}

describe('BranchLocationFields — the serialized blur-persist loop', () => {
  beforeEach(() => {
    mockGet.mockReset();
    mockUpdate.mockReset();
    mockToast.mockReset();
    beginEdit.mockReset();
    tokenStore.reset();
    mockGet.mockResolvedValue(profile());
    mockUpdate.mockImplementation((_token: string, next: unknown) => Promise.resolve(next));
  });

  it('loads the branch profile once and shows all four fields', async () => {
    await mount();
    const f = await fields();
    expect(mockGet).toHaveBeenCalledWith('tok-1', 'node-1');
    expect(f.address).toHaveValue('Jl. Merdeka 1');
    expect(f.currency).toHaveValue('IDR');
    expect(f.timezone).toHaveValue('Asia/Jakarta');
    expect(f.taxId).toHaveValue('1234567890');
  });

  it('keeps the section loading and reads nothing until a session token exists', async () => {
    tokenStore.set(null);
    await mount();
    expect(await screen.findByText('Loading…')).toBeInTheDocument();
    expect(mockGet).not.toHaveBeenCalled();

    // The token arrives (the workspace finishes resolving) -> the scoped read runs.
    await act(async () => { tokenStore.set('tok-2'); });
    await fields();
    expect(mockGet).toHaveBeenCalledWith('tok-2', 'node-1');
  });

  it('renders nothing when the profile read fails, and does not retry in a loop', async () => {
    mockGet.mockRejectedValueOnce(new Error('db is locked'));
    const view = await mount();
    await waitFor(() => expect(mockGet).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(view.container.querySelector('.inspector-section')).toBeNull());
    expect(mockToast).not.toHaveBeenCalled();
  });

  it('persists an address edit on blur and tells the editor it began', async () => {
    await mount();
    const f = await fields();
    fireEvent.change(f.address, { target: { value: 'Jl. Sudirman 2' } });
    expect(beginEdit).toHaveBeenCalledWith('node-1');
    fireEvent.blur(f.address);

    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(1));
    const payload = mockUpdate.mock.calls[0]![1] as Record<string, unknown>;
    expect(payload['address']).toBe('Jl. Sudirman 2');
    // The rest of the profile rides along untouched — the write is a merge, not a patch.
    expect(payload['currency']).toBe('IDR');
    expect(payload['timezone']).toBe('Asia/Jakarta');
    expect(payload['tax_id']).toBe('1234567890');
  });

  it('upper-cases a typed currency before it reaches the draft', async () => {
    await mount();
    const f = await fields();
    fireEvent.change(f.currency, { target: { value: 'usd' } });
    expect(f.currency).toHaveValue('USD');
    fireEvent.blur(f.currency);

    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(1));
    expect((mockUpdate.mock.calls[0]![1] as Record<string, unknown>)['currency']).toBe('USD');
  });

  it('persists a tax-id edit on blur', async () => {
    await mount();
    const f = await fields();
    fireEvent.change(f.taxId, { target: { value: '99' } });
    fireEvent.blur(f.taxId);

    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(1));
    expect((mockUpdate.mock.calls[0]![1] as Record<string, unknown>)['tax_id']).toBe('99');
  });

  it('accepts a preset timezone and refuses anything else client-side', async () => {
    await mount();
    const f = await fields();
    fireEvent.change(f.timezone, { target: { value: 'Asia/Jayapura' } });
    fireEvent.blur(f.timezone);
    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(1));
    expect((mockUpdate.mock.calls[0]![1] as Record<string, unknown>)['timezone']).toBe('Asia/Jayapura');

    // ADR #48 Decision 2: the server accepts the three presets plus the legacy
    // UTC sentinel. A zone outside that set must never enter the draft, so no
    // write and no beginInspectorEdit can follow a programmatic value.
    mockUpdate.mockClear();
    beginEdit.mockClear();
    fireEvent.change(f.timezone, { target: { value: 'Europe/Paris' } });
    fireEvent.blur(f.timezone);
    await act(async () => { await Promise.resolve(); });
    expect(mockUpdate).not.toHaveBeenCalled();
    expect(beginEdit).not.toHaveBeenCalled();
    expect(f.timezone).toHaveValue('Asia/Jayapura');
  });

  it('shows a disabled placeholder for the legacy UTC sentinel and hides it for a preset', async () => {
    mockGet.mockResolvedValueOnce(profile({ timezone: 'UTC' }));
    const view = await mount();
    let f = await fields();
    expect(f.timezone).toHaveValue('');
    const placeholder = Array.from(f.timezone.querySelectorAll('option')).find((o) => o.value === '');
    expect(placeholder).toBeDefined();
    expect(placeholder!.disabled).toBe(true);
    expect(placeholder!.textContent).toBe('Select a timezone…');
    view.unmount();

    await mount();
    f = await fields();
    expect(f.timezone.querySelectorAll('option[value=""]')).toHaveLength(0);
  });

  it('accumulates a second edit that lands mid-save instead of overwriting the first', async () => {
    await mount();
    const f = await fields();

    // Hold the first write open so the second blur provably arrives in flight.
    let release: ((v: unknown) => void) | null = null;
    mockUpdate.mockImplementationOnce((_token: string, _next: unknown) => {
      return new Promise((resolve) => { release = (v: unknown) => resolve(v); }) as never;
    }).mockImplementation((_token: string, next: unknown) => Promise.resolve({ ...(next as object) }));

    fireEvent.change(f.address, { target: { value: 'Jl. Baru 3' } });
    fireEvent.blur(f.address);
    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(1));

    // Second field, still in flight: the persist guard queues it instead of
    // firing a parallel write built from the stale profile.
    fireEvent.change(f.currency, { target: { value: 'USD' } });
    fireEvent.blur(f.currency);
    await act(async () => { await Promise.resolve(); });
    expect(mockUpdate).toHaveBeenCalledTimes(1);

    // Release the first write: the drain loop re-reads the LATEST draft, so the
    // second payload carries BOTH edits and neither is lost.
    await act(async () => {
      release?.({ ...(mockUpdate.mock.calls[0]![1] as object) });
    });
    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(2));
    const second = mockUpdate.mock.calls[1]![1] as Record<string, unknown>;
    expect(second['address']).toBe('Jl. Baru 3');
    expect(second['currency']).toBe('USD');
    // The draft is cleared once the chain settles, so a later blur is a no-op.
    fireEvent.blur(f.address);
    await act(async () => { await Promise.resolve(); });
    expect(mockUpdate).toHaveBeenCalledTimes(2);
  });

  it('keeps the edit on screen and reports the failure when the write is refused', async () => {
    await mount();
    const f = await fields();
    mockUpdate.mockRejectedValueOnce(new Error('validation failed'));
    fireEvent.change(f.address, { target: { value: 'Jl. Gagal 4' } });
    fireEvent.blur(f.address);

    await waitFor(() => expect(mockToast).toHaveBeenCalledTimes(1));
    expect(mockToast).toHaveBeenCalledWith({
      message: 'Could not save branch location',
      type: 'error',
    });
    // The typed value stays visible for a retry — a failed save must not revert it.
    expect(f.address).toHaveValue('Jl. Gagal 4');

    // Retrying the same blur succeeds and clears the draft.
    fireEvent.blur(f.address);
    await waitFor(() => expect(mockUpdate).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(f.address).toHaveValue('Jl. Gagal 4'));
  });

  it('writes nothing when the session lapses after the fields are on screen', async () => {
    await mount();
    const f = await fields();
    tokenStore.set(null);
    await act(async () => { await Promise.resolve(); });
    fireEvent.change(f.address, { target: { value: 'Jl. Tanpa Sesi 5' } });
    fireEvent.blur(f.address);
    await act(async () => { await Promise.resolve(); });
    expect(mockUpdate).not.toHaveBeenCalled();
    expect(mockToast).not.toHaveBeenCalled();
  });
});
