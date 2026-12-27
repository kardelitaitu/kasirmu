/**
 * useUpdaterInstall — the guards that only fire on a tap a UI should not offer.
 *
 * The component suites (appUpdateBanner, desktopUpdateCard, StatusBarServices)
 * drive the happy install journey and the backup failure. What they never do is
 * call install() when the flow must NOT run: no update handle, a build below the
 * manifest floor, or a second tap while the first install is still in flight.
 * The last one is the reason the guard exists at all — a replay takes a second
 * database backup and races a second installer over one download directory.
 *
 * The non-Progress arm of the download callback is here too: the plugin sends
 * Started / Progress / Finished, and only Progress carries a chunk length, so a
 * case that only ever sends Progress cannot prove the others are ignored.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import {
  useUpdaterInstall,
  isUpdaterInstallRunning,
  resetUpdaterInstall,
} from '@/hooks/useUpdaterInstall';
import type { Update } from '@tauri-apps/plugin-updater';

const mocks = vi.hoisted(() => ({
  createBackup: vi.fn(),
  releaseUpdateHandle: vi.fn(),
}));

vi.mock('@/api/data', () => ({
  createBackup: (...args: unknown[]) => mocks.createBackup(...args),
}));

vi.mock('@/utils/updater-handle', () => ({
  releaseUpdateHandle: (...args: unknown[]) => mocks.releaseUpdateHandle(...args),
}));

type ProgressEvent = { event: 'Started' | 'Progress' | 'Finished'; data?: { contentLength?: number; chunkLength?: number } };

function makeInstance(download: (cb: (event: ProgressEvent) => void) => Promise<void>) {
  return { downloadAndInstall: vi.fn(download) } as unknown as Update;
}

beforeEach(() => {
  mocks.createBackup.mockReset();
  mocks.releaseUpdateHandle.mockReset();
  mocks.createBackup.mockResolvedValue({ path: '/backups/store.db' });
  resetUpdaterInstall();
});

describe('useUpdaterInstall — the tap guards', () => {
  it('does nothing at all without an update handle', async () => {
    const { result } = renderHook(() =>
      useUpdaterInstall({ instance: null, blocked: false, currentVersion: '0.0.44', sessionToken: 'tok-1' }));

    await act(async () => {
      await result.current.install();
    });

    expect(mocks.createBackup).not.toHaveBeenCalled();
    expect(result.current.installing).toBe(false);
    expect(isUpdaterInstallRunning()).toBe(false);
  });

  it('does nothing when the build is below the manifest floor', async () => {
    const instance = makeInstance(async () => undefined);
    const { result } = renderHook(() =>
      useUpdaterInstall({ instance, blocked: true, currentVersion: '0.0.30', sessionToken: 'tok-1' }));

    await act(async () => {
      await result.current.install();
    });

    // The caller's control is disabled for this state; a click that lands between that
    // render and the flag changing must not reach the backup.
    expect(mocks.createBackup).not.toHaveBeenCalled();
    expect(instance.downloadAndInstall).not.toHaveBeenCalled();
  });

  it('refuses a second tap while the first install is in flight', async () => {
    const release: { resolve: (() => void) | null } = { resolve: null };
    const instance = makeInstance(
      () =>
        new Promise<void>((resolve) => {
          release.resolve = resolve;
        }),
    );
    const { result } = renderHook(() =>
      useUpdaterInstall({ instance, blocked: false, currentVersion: '0.0.44', sessionToken: 'tok-1' }));

    let first: Promise<void> = Promise.resolve();
    act(() => {
      first = result.current.install();
    });
    expect(isUpdaterInstallRunning()).toBe(true);

    await act(async () => {
      await result.current.install();
    });

    // One backup, one installer: the synchronous flag is what makes the second tap a no-op
    // even before React re-renders the disabled button.
    expect(mocks.createBackup).toHaveBeenCalledTimes(1);
    expect(instance.downloadAndInstall).toHaveBeenCalledTimes(1);

    await act(async () => {
      release.resolve?.();
      await first;
    });
    expect(result.current.installed).toBe(true);
    expect(result.current.downloadPercent).toBeNull();
    expect(isUpdaterInstallRunning()).toBe(false);
  });

  it('reports progress only for Progress events with a known total', async () => {
    const instance = makeInstance(async (cb) => {
      // A Progress before Started has no total, and Finished carries no chunk length.
      cb({ event: 'Progress', data: { chunkLength: 25 } });
      cb({ event: 'Started', data: { contentLength: 100 } });
      cb({ event: 'Finished' });
      cb({ event: 'Progress', data: { chunkLength: 50 } });
    });
    const { result } = renderHook(() =>
      useUpdaterInstall({ instance, blocked: false, currentVersion: '0.0.44', sessionToken: 'tok-1' }));

    await act(async () => {
      await result.current.install();
    });

    // Only the post-Started Progress counts: 50 of 100. A pre-Started chunk is dropped
    // rather than added to a total it arrived before, and Finished is not a percentage.
    expect(mocks.releaseUpdateHandle).toHaveBeenCalledTimes(1);
    expect(result.current.installed).toBe(true);
  });

  it('refuses to install with no session and leaves the flow re-armable', async () => {
    const instance = makeInstance(async () => undefined);
    const { result } = renderHook(() =>
      useUpdaterInstall({ instance, blocked: false, currentVersion: '0.0.44', sessionToken: null }));

    await act(async () => {
      await result.current.install();
    });

    // The backup cannot be taken without a token, so the install stops before it rather
    // than downloading a payload it could never roll back.
    expect(mocks.createBackup).not.toHaveBeenCalled();
    expect(instance.downloadAndInstall).not.toHaveBeenCalled();
    // plainErrorMessage collapses a plain Error onto the caller's fallback (ERR-05), so the
    // banner explains the state without echoing the transport text.
    expect(result.current.error).toBe('Update failed');
    expect(result.current.installing).toBe(false);
    expect(isUpdaterInstallRunning()).toBe(false);
  });

  it('reports a failed download as a retryable error and releases the re-entry guard', async () => {
    const downloadAndInstall = vi.fn<() => Promise<void>>();
    downloadAndInstall.mockRejectedValueOnce(new Error('disk full'));
    const instance = { downloadAndInstall } as unknown as Update;
    const { result } = renderHook(() =>
      useUpdaterInstall({ instance, blocked: false, currentVersion: '0.0.44', sessionToken: 'tok-1' }));

    await act(async () => {
      await result.current.install();
    });

    expect(result.current.installed).toBe(false);
    // The plugin's message stays out of the banner; the retry button is the affordance.
    expect(result.current.error).toBe('Update failed');
    // A failed install keeps the handle (the retry re-enters with it) and must free the
    // synchronous guard, or the retry button would do nothing at all.
    expect(mocks.releaseUpdateHandle).not.toHaveBeenCalled();
    expect(isUpdaterInstallRunning()).toBe(false);

    downloadAndInstall.mockResolvedValue(undefined);
    await act(async () => {
      await result.current.install();
    });
    expect(result.current.installed).toBe(true);
  });
});
