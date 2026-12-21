// ── useVersionStatus tests ───────────────────────────────────────
//
// Covers: initial 'checking' state, 'latest' when the updater returns
// null or the plugin is unavailable (browser/dev), 'update' when an
// update exists, version fallback on getVersion failure, unmount
// safety (late resolutions must not touch state), and the shared
// in-flight check (concurrent consumers issue ONE `check()`).
//
// Mocks: @/api/tauri (getVersion) and @tauri-apps/plugin-updater
// (check — vi.mock intercepts the hook's dynamic import too).

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, waitFor, act } from '@testing-library/react';
import {
  CHECK_TIMEOUT_MS,
  useVersionStatus,
  resetVersionStatus,
} from '@/hooks/useVersionStatus';
import { getVersion } from '@/api/tauri';
import { check as updaterCheck } from '@tauri-apps/plugin-updater';
import { setShellKind } from '@/utils/shellKind';

vi.mock('@/api/tauri', () => ({
  getVersion: vi.fn(),
}));

vi.mock('@tauri-apps/plugin-updater', () => ({
  check: vi.fn(),
}));

// ── Tests ────────────────────────────────────────────────────────────

describe('useVersionStatus', () => {
  beforeEach(() => {
    // The shell enum is module state too; a tablet case must not leak into the
    // desktop cases that follow it.
    setShellKind('desktop');
    // The probe is module-level, so a case that leaves one unsettled would
    // otherwise hand its promise to the next case.
    resetVersionStatus();
    vi.mocked(getVersion).mockReset();
    vi.mocked(updaterCheck).mockReset();
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('starts in the checking state with version 0.0.0', () => {
    vi.mocked(getVersion).mockReturnValue(new Promise(() => {}));
    vi.mocked(updaterCheck).mockReturnValue(new Promise(() => {}));

    const { result } = renderHook(() => useVersionStatus());
    expect(result.current.state).toBe('checking');
    expect(result.current.currentVersion).toBe('0.0.0');
    expect(result.current.availableVersion).toBeNull();
  });

  it('reports latest when the updater check returns null', async () => {
    vi.mocked(getVersion).mockResolvedValue('0.0.37');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('latest'));

    expect(result.current.currentVersion).toBe('0.0.37');
    expect(result.current.availableVersion).toBeNull();
  });

  it('does not claim latest when the check threw', async () => {
    // This case used to assert 'latest' for a THROWN check, which is what the
    // hook really did: an offline device, a rate-limited endpoint, or a release
    // URL that does not exist yet (GitHub 404s releases/latest/download until
    // the first release is cut) rendered a green 'Version up to date' tick.
    // 'latest' now means the plugin ANSWERED; a non-webview has nothing to answer.
    vi.mocked(getVersion).mockResolvedValue('0.0.37');
    vi.mocked(updaterCheck).mockRejectedValue(new Error('plugin missing'));

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('unknown'));

    expect(result.current.currentVersion).toBe('0.0.37');
    expect(result.current.availableVersion).toBeNull();
  });

  it('reports update with the available version when an update exists', async () => {
    vi.mocked(getVersion).mockResolvedValue('0.0.36');
    vi.mocked(updaterCheck).mockResolvedValue({ version: '0.0.37' } as Awaited<ReturnType<typeof updaterCheck>>);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('update'));

    expect(result.current.currentVersion).toBe('0.0.36');
    expect(result.current.availableVersion).toBe('0.0.37');
  });

  it('falls back to version 0.0.0 when getVersion fails', async () => {
    vi.mocked(getVersion).mockRejectedValue(new Error('not tauri'));
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('latest'));

    expect(result.current.currentVersion).toBe('0.0.0');
  });

  it('ignores late resolutions after unmount', async () => {
    vi.mocked(getVersion).mockResolvedValue('9.9.9');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const { result, unmount } = renderHook(() => useVersionStatus());
    unmount();

    // Let the pending promises resolve — the hook must not setState.
    await new Promise((r) => setTimeout(r, 10));

    expect(result.current.state).toBe('checking');
    expect(result.current.currentVersion).toBe('0.0.0');
  });

  // ── Shared probe (one per app session) ─────────────────────────
  //
  // `updater.check()` walks every endpoint in tauri.conf.json and logs one
  // error per endpoint that does not answer with a success status. A
  // per-component probe multiplied that noise by the number of mounted
  // consumers — and by StrictMode's double-invoke in dev. One probe now
  // serves every consumer, which is what lets the update banner stop
  // issuing a second one of its own.

  it('shares one check between simultaneous mounts', async () => {
    vi.mocked(getVersion).mockResolvedValue('0.0.39');
    // Never settles: the assertion is about how many requests the two
    // consumers ISSUE, so the window must stay open across the flush.
    vi.mocked(updaterCheck).mockReturnValue(new Promise(() => {}));

    renderHook(() => useVersionStatus());
    renderHook(() => useVersionStatus());

    // Flush getVersion + the dynamic import for BOTH hooks, so the count is
    // read only once each consumer has had every chance to call check().
    await act(async () => { await new Promise((r) => setTimeout(r, 0)); });

    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);
  });

  it('reuses the settled answer for a later mount', async () => {
    vi.mocked(getVersion).mockResolvedValue('0.0.39');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const first = renderHook(() => useVersionStatus());
    await waitFor(() => expect(first.result.current.state).toBe('latest'));
    first.unmount();

    const second = renderHook(() => useVersionStatus());
    // No waitFor: a cached answer must be readable synchronously on the
    // very first render, or the banner would flash its "checking" state.
    expect(second.result.current.state).toBe('latest');
    expect(second.result.current.currentVersion).toBe('0.0.39');

    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);
  });

  it('runs a fresh check after an explicit reset', async () => {
    vi.mocked(getVersion).mockResolvedValue('0.0.39');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const first = renderHook(() => useVersionStatus());
    await waitFor(() => expect(first.result.current.state).toBe('latest'));
    first.unmount();

    resetVersionStatus();

    const second = renderHook(() => useVersionStatus());
    await waitFor(() => expect(second.result.current.state).toBe('latest'));

    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(2);
  });

  it('re-probes a MOUNTED consumer when an explicit reset is requested', async () => {
    // The bug this pins: resetVersionStatus only replaced module state. A mounted
    // consumer watched a store that was never NOTIFIED, so it kept rendering the
    // old answer; and no probe was restarted, because ensureProbe runs from
    // subscribe(), which does not fire again. A "check again" control wired to
    // this function was therefore a no-op that looked like it worked.
    vi.mocked(getVersion).mockResolvedValue('0.0.39');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('latest'));
    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);

    // The endpoint comes back with an update: the second probe must see it
    // WITHOUT the component remounting.
    vi.mocked(updaterCheck).mockResolvedValue({
      version: '0.0.40',
    } as Awaited<ReturnType<typeof updaterCheck>>);

    act(() => resetVersionStatus());

    await waitFor(() => expect(result.current.state).toBe('update'));
    expect(result.current.availableVersion).toBe('0.0.40');
    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(2);
  });

  it('does not probe when nothing is listening', async () => {
    // resetVersionStatus is called by tests, and could be called by tooling with
    // no UI mounted. Spending a request that no consumer can display is waste.
    vi.mocked(getVersion).mockResolvedValue('0.0.39');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const first = renderHook(() => useVersionStatus());
    await waitFor(() => expect(first.result.current.state).toBe('latest'));
    first.unmount();

    act(() => resetVersionStatus());
    await act(async () => { await new Promise((r) => setTimeout(r, 10)); });

    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);
  });


  it('retries a failed check when the network comes back, without a manual tap', async () => {
    // A settled answer is cached for the whole session: `ensureProbe` returns
    // early unless the state is still 'checking', and only `resetVersionStatus`
    // clears it. That is right for a "latest"/"update" answer, which cannot go
    // stale within one session — but WRONG for 'unknown', whose usual cause is
    // the machine coming up before the network did. A till boots, the check
    // fails, and the status pill reads "Update status unknown" for the rest of
    // the day unless the operator happens to open Settings and press Check
    // again. Coming back online is exactly the moment to ask once more.
    vi.mocked(getVersion).mockResolvedValue('0.0.42');
    vi.mocked(updaterCheck).mockRejectedValueOnce(new Error('offline'));
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('unknown'));

    act(() => {
      window.dispatchEvent(new Event('online'));
    });

    await waitFor(() => expect(result.current.state).toBe('latest'));
    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(2);
  });

  it('does not re-probe on a network return when the answer is already settled', async () => {
    // The retry is for the UNKNOWN state only. A 'latest' answer is a fact for
    // this session, and re-checking it on every connectivity blip would spend
    // the plugin's per-endpoint requests to learn what is already known.
    vi.mocked(getVersion).mockResolvedValue('0.0.42');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('latest'));

    act(() => {
      window.dispatchEvent(new Event('online'));
    });

    // Let any re-probe that the mutation would start actually reach `check()`.
    // A bare synchronous assertion here passes even when the code re-probes,
    // because the probe is async -- the assertion has to outlive the mistake it
    // is looking for.
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);
  });

  it('asks again when the operator returns to a stale unknown answer', async () => {
    // A till stays up for days and never reloads. The 'online' listener only
    // covers a device that booted before its network; an endpoint that was down
    // at mount or a rate-limited API never fires it, so the status bar wore
    // "Update status unknown" for the rest of the shift.
    //
    // The trigger is the operator coming BACK to the app — not a timer. A timer
    // armed here leaked into unrelated suites that flush pending timers, and it
    // polled a device whose pill nobody was looking at.
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-12-14T10:00:00Z'));
      vi.mocked(getVersion).mockResolvedValue('0.0.42');
      vi.mocked(updaterCheck).mockRejectedValueOnce(new Error('endpoint down'));
      vi.mocked(updaterCheck).mockResolvedValue(null);

      const { result } = renderHook(() => useVersionStatus());
      await vi.waitFor(() => expect(result.current.state).toBe('unknown'));
      expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);

      // Still inside the stale window: returning to the app must NOT re-ask.
      act(() => {
        document.dispatchEvent(new Event('visibilitychange'));
      });
      await vi.advanceTimersByTimeAsync(1000);
      expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);

      // Past it: the next return asks again.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5 * 60 * 1000 + 1000);
      });
      act(() => {
        document.dispatchEvent(new Event('visibilitychange'));
      });

      await vi.waitFor(() => expect(result.current.state).toBe('latest'));
      expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it('leaves a settled answer alone when the operator returns', async () => {
    // The retry is for a FAILED question, not a poll. Re-checking a settled
    // 'latest' on every return would spend the plugin's per-endpoint requests
    // all shift to relearn what this build already knows.
    vi.mocked(getVersion).mockResolvedValue('0.0.42');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('latest'));

    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });

    // The assertion has to outlive the mistake it looks for: the probe is async,
    // so a bare synchronous check passes even when the code re-probes.
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1);
  });

  it('bounds the check so a stalled connection cannot hang the probe', async () => {
    // The plugin's own default is NO timeout: `check()` builds its reqwest client
    // with `timeout: None` and reqwest's connect/read/total timeouts all default
    // to None. A socket that connects and then goes silent therefore left this
    // promise pending forever, and the state at 'checking' — which `ensureProbe`
    // treats as "a probe is already running", and which the Settings card renders
    // as a spinner inside a branch whose action row is gated on
    // `state !== 'checking'`. No control, no retry, restart the app.
    vi.mocked(getVersion).mockResolvedValue('0.0.39');
    vi.mocked(updaterCheck).mockResolvedValue(null);

    renderHook(() => useVersionStatus());
    await waitFor(() => expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1));

    expect(vi.mocked(updaterCheck).mock.calls[0]?.[0]).toEqual({
      timeout: CHECK_TIMEOUT_MS,
    });
    // A budget the operator can wait out, not a whole-shop timeout.
    expect(CHECK_TIMEOUT_MS).toBeGreaterThan(0);
    expect(CHECK_TIMEOUT_MS).toBeLessThanOrEqual(60_000);
  });

  it('exposes the update handle so a second consumer can install it', async () => {
    vi.mocked(getVersion).mockResolvedValue('0.0.36');
    const update = { version: '0.0.37' } as Awaited<ReturnType<typeof updaterCheck>>;
    vi.mocked(updaterCheck).mockResolvedValue(update);

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('update'));

    // The banner needs `downloadAndInstall()` off this object; exposing it
    // is what lets it stop calling `check()` for itself.
    expect(result.current.instance).toBe(update);
  });

  it('does not call the desktop updater plugin on the tablet shell', async () => {
    // The tablet build registers the Android updater commands, not the desktop
    // `tauri-plugin-updater`. Calling `check()` here rejected on every mount and
    // put the status-bar version pill at an `unknown` it could never clear -- a
    // missing plugin reported as an unanswered question. The running version is
    // still read; only the desktop probe is skipped.
    setShellKind('tablet');
    vi.mocked(getVersion).mockResolvedValue('0.0.42');

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(result.current.state).toBe('unknown'));

    expect(result.current.currentVersion).toBe('0.0.42');
    expect(result.current.availableVersion).toBeNull();
    expect(result.current.instance).toBeNull();
    expect(vi.mocked(updaterCheck)).not.toHaveBeenCalled();
  });

  it('closes the updater resource it is about to drop on reset', async () => {
    // `updater.check()` adds an Update to the webview resource table, and
    // `Resource` has no finalizer: the rid is only released by `.close()`.
    // Overwriting the shared snapshot therefore has to close the handle, or
    // every "Check again" on an available release leaks one Rust resource.
    vi.mocked(getVersion).mockResolvedValue('0.0.42');
    const close = vi.fn(() => Promise.resolve());
    vi.mocked(updaterCheck).mockResolvedValue({
      version: '0.0.43',
      close,
    } as unknown as Awaited<ReturnType<typeof updaterCheck>>);

    const first = renderHook(() => useVersionStatus());
    await waitFor(() => expect(first.result.current.state).toBe('update'));

    vi.mocked(updaterCheck).mockResolvedValue(null);
    act(() => resetVersionStatus());

    await waitFor(() => expect(first.result.current.state).toBe('latest'));
    await waitFor(() => expect(close).toHaveBeenCalledTimes(1));
  });

  it('closes a superseded handle even when the reset happens mid-probe', async () => {
    // A probe that resolves AFTER a reset has its answer dropped. The Update
    // resource it minted is still real, so it must be released too; nothing
    // else holds a reference to close it.
    vi.mocked(getVersion).mockResolvedValue('0.0.42');
    const close = vi.fn(() => Promise.resolve());
    let resolveCheck: ((value: unknown) => void) | undefined;
    vi.mocked(updaterCheck).mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveCheck = resolve as unknown as (value: unknown) => void;
        }) as Promise<never>,
    );

    const { result } = renderHook(() => useVersionStatus());
    await waitFor(() => expect(vi.mocked(updaterCheck)).toHaveBeenCalledTimes(1));

    // Reset while check() is still pending, so the answer arrives stale.
    act(() => resetVersionStatus());
    await act(async () => {
      resolveCheck?.({ version: '0.0.43', close });
      await Promise.resolve();
      await Promise.resolve();
    });

    await waitFor(() => expect(close).toHaveBeenCalledTimes(1));
    expect(result.current.state).not.toBe('update');
  });
});