/**
 * Tests for the restore tab's submit guard (round 143).
 *
 * `submit` in hooks/useRestore is the one write on this surface and it has no
 * re-entry guard: `submitting` drives the button's `loading` prop, and React commits
 * that on its NEXT render -- after the second dispatch of a real double tap.
 */

import { describe, expect, it, vi, beforeEach } from 'vitest';

vi.mock('@/api/data', () => ({
  listRestoreCandidates: vi.fn(),
  getRestoreStatus: vi.fn(),
  prepareRestore: vi.fn(),
}));

const toastSpy = vi.hoisted(() => ({ addToast: vi.fn() }));
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: toastSpy.addToast }),
}));

import { renderHook, act } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import sharedFtl from '@/locales/shared.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import type { ReactNode } from 'react';
import { prepareRestore, listRestoreCandidates, getRestoreStatus, type RestoreCandidate } from '@/api/data';
import { useRestore, verdictId, formatBytes } from '@/features/settings/hooks/useRestore';

const mockPrepare = prepareRestore as ReturnType<typeof vi.fn>;
const mockList = listRestoreCandidates as ReturnType<typeof vi.fn>;
const mockStatus = getRestoreStatus as ReturnType<typeof vi.fn>;

const candidate: RestoreCandidate = {
  generation: 1,
  path: '/db/store.db.bak-1',
  size_bytes: 2048,
  modified: '2026-10-01T00:00:00Z',
  verdict: 'Acceptable',
  restorable: true,
  reason: '',
  candidate_schema: '012',
  build_schema: '012',
};

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(sharedFtl));
// The restore toast copy lives in settings.ftl; without it every assertion here would
// compare message IDs and pass or fail for the wrong reason.
bundle.addResource(new FluentResource(settingsFtl));
const l10n = new ReactLocalization([bundle]);
function FluentWrapper({ children }: { children: ReactNode }) {
  return <LocalizationProvider l10n={l10n}>{children}</LocalizationProvider>;
}

function setup() {
  const { result } = renderHook(() => useRestore({ sessionToken: 'tok-1', open: true }), {
    wrapper: FluentWrapper,
  });
  act(() => { result.current.startConfirm(candidate); });
  act(() => { result.current.setConfirmName('My Store'); });
  return result;
}

describe('useRestore', () => {
  beforeEach(() => {
    mockList.mockReset();
    mockStatus.mockReset();
    mockPrepare.mockReset();
    mockList.mockResolvedValue({ candidates: [] });
    mockStatus.mockResolvedValue({ pending: false });
    toastSpy.addToast.mockReset();
  });

  // RESTORE-REFUSAL-BLAMES-THE-NAME-01: every refusal used to toast 'That store name
  // does not match the backup'. Only ONE bridge error is about the name (the typed
  // confirmation, restore.rs:209-210); the others are a corrupt candidate, a full disk,
  // a path outside the store, a lost permission. An operator who copied the name from
  // the candidate is told to fix the one field that was right, and retries it forever.
  it('names a disk-space refusal as a refusal, not as a wrong store name', async () => {
    mockPrepare.mockRejectedValue({
      kind: 'invalid',
      message: 'insufficient disk space for restore: 512 bytes available, 4096 bytes required',
    });
    const result = setup();
    await act(async () => { await result.current.submit(); });

    const messages = toastSpy.addToast.mock.calls.map((c) => String((c[0] as { message?: string }).message ?? ''));
    expect(
      messages.join(' | '),
      'a full disk was reported as a store-name mismatch',
    ).not.toMatch(/does not match/i);
    expect(messages.join(' | ')).toMatch(/refused/i);
  });

  it('still blames the name when the name is what the bridge refused', async () => {
    mockPrepare.mockRejectedValue({
      kind: 'invalid',
      message: 'the store name typed does not match the name the candidate carries',
    });
    const result = setup();
    await act(async () => { await result.current.submit(); });

    const messages = toastSpy.addToast.mock.calls.map((c) => String((c[0] as { message?: string }).message ?? ''));
    expect(messages.join(' | ')).toMatch(/does not match/i);
  });

  // A double submit must not write the request TWICE.
  //
  // The bridge writes `<db>.restore-request.json` unconditionally (std::fs::write,
  // crates/kasirmu-bridge/src/data/restore.rs:256), so a second write REPLACES the
  // pending request and the LAST WRITE WINS. The pending restore is what actually runs
  // on the next boot, so an operator who double-taps Request restore -- or who picks a
  // different generation in that window -- silently changes which generation is
  // restored. Nothing in the UI reports it: the banner just shows one pending request.
  //
  // SHAPE 3 (round 139): both calls in ONE batch, because `submitting` is state and
  // React commits it after the second call in a real double tap.
  it('writes the restore request once for a double submit', async () => {
    let release: (v: unknown) => void = () => {};
    const held = new Promise((resolve) => { release = resolve; });
    mockPrepare.mockImplementation(() => held as never);
    const result = setup();

    // Both submits before any state commit, which is the real double tap.
    const first = result.current.submit();
    const second = result.current.submit();

    expect(
      mockPrepare.mock.calls.length,
      'a second submit re-wrote the restore request while the first was in flight; the ' +
        'last write wins, so the pending restore silently points at another generation',
    ).toBe(1);

    release(undefined);
    await act(async () => { await first; });
    // The rejected duplicate must not become an unhandled rejection.
    await expect(second).resolves.toBeUndefined();
  });

  it('maps every bridge verdict to its own copy, and an unknown one to corrupt', () => {
    // The default arm is the honest one: an unrecognised verdict is NOT
    // restorable, so it must understate usability rather than overstate it.
    expect(verdictId('Acceptable')).toBe('data-mgmt-restore-verdict-acceptable');
    expect(verdictId('OlderButAcceptable')).toBe('data-mgmt-restore-verdict-older');
    expect(verdictId('NewerThanThisBuild')).toBe('data-mgmt-restore-verdict-newer');
    expect(verdictId('Corrupt')).toBe('data-mgmt-restore-verdict-corrupt');
    expect(verdictId('SomethingFromTheFuture')).toBe('data-mgmt-restore-verdict-corrupt');
  });

  it('formats bytes across all three ranges', () => {
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(2048)).toBe('2.0 KB');
    expect(formatBytes(5 * 1024 * 1024)).toBe('5.0 MB');
  });

  it('reads nothing while the tab is closed, and nothing without a session', async () => {
    const closed = renderHook(() => useRestore({ sessionToken: 'tok-1', open: false }), {
      wrapper: FluentWrapper,
    });
    await act(async () => { await Promise.resolve(); });
    expect(mockList).not.toHaveBeenCalled();
    expect(mockStatus).not.toHaveBeenCalled();
    expect(closed.result.current.restore.loading).toBe(true);

    const noSession = renderHook(() => useRestore({ sessionToken: '', open: true }), {
      wrapper: FluentWrapper,
    });
    await act(async () => { await Promise.resolve(); });
    expect(noSession.result.current.isAvailable).toBe(false);
    expect(mockList).not.toHaveBeenCalled();
  });

  it('drops an answer that lands after the tab closed', async () => {
    let release!: (v: unknown) => void;
    mockList.mockReturnValue(new Promise((r) => { release = r; }));
    const view = renderHook(() => useRestore({ sessionToken: 'tok-1', open: true }), {
      wrapper: FluentWrapper,
    });
    act(() => { view.unmount(); });
    await act(async () => {
      release({ candidates: [candidate] });
      await Promise.resolve();
    });
    // The cancelled guard is what stops a closed tab's answer from writing state
    // (or toasting) into an unmounted hook.
    expect(toastSpy.addToast).not.toHaveBeenCalled();
  });

  it('reports a failed generation read while still letting the status answer land', async () => {
    mockList.mockRejectedValue(new Error('ipc down'));
    mockStatus.mockResolvedValue({ pending: true });
    const result = renderHook(() => useRestore({ sessionToken: 'tok-1', open: true }), {
      wrapper: FluentWrapper,
    }).result;

    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    expect(toastSpy.addToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'error' }),
    );
    // UNKNOWN, not 'no generations': the list read never answered.
    expect(result.current.restore.candidates).toBeUndefined();
    expect(result.current.restore.loading).toBe(false);
  });

  it('clears the typed name on cancel so a reopen never inherits it', async () => {
    const result = setup();
    act(() => { result.current.cancelConfirm(); });
    expect(result.current.restore.confirming).toBeNull();
    expect(result.current.restore.confirmName).toBe('');
    expect(result.current.restore.submitting).toBe(false);
  });

  it('refuses to submit without a candidate or without a typed name', async () => {
    const noCandidate = renderHook(() => useRestore({ sessionToken: 'tok-1', open: true }), {
      wrapper: FluentWrapper,
    }).result;
    await act(async () => { await noCandidate.current.submit(); });
    expect(mockPrepare).not.toHaveBeenCalled();

    const blank = renderHook(() => useRestore({ sessionToken: 'tok-1', open: true }), {
      wrapper: FluentWrapper,
    }).result;
    act(() => { blank.current.startConfirm(candidate); });
    act(() => { blank.current.setConfirmName('   '); });
    await act(async () => { await blank.current.submit(); });
    expect(mockPrepare).not.toHaveBeenCalled();
    expect(blank.current.restore.confirming, 'the dialog stays open to be corrected').not.toBeNull();
  });

  it('sends the typed name trimmed and closes the dialog on success', async () => {
    mockPrepare.mockResolvedValue(undefined);
    const result = setup();
    act(() => { result.current.setConfirmName('  My Store  '); });
    await act(async () => { await result.current.submit(); });

    expect(mockPrepare).toHaveBeenCalledWith('tok-1', {
      candidate_path: candidate.path,
      confirm_store_name: 'My Store',
    });
    expect(result.current.restore.confirming).toBeNull();
    expect(result.current.restore.confirmName).toBe('');
    expect(mockList, 'a successful request refreshes the banner').toHaveBeenCalledTimes(2);
  });
});