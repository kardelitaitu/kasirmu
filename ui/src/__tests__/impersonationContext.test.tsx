//! Operators' impersonation context (round 121).
//!
//! No suite covered this module directly: the staff screen mounts it, so start()
//! ran once and nothing ever called stop() - the revoke, the best-effort
//! catch and the no-provider throw were all dark (13/19 statements, 1/4
//! branches). The point of these cases is the revocation contract: the banner
//! always clears, and the token is revoked with the LATEST value even from a
//! stale closure.

import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ReactNode } from 'react';

const mocks = vi.hoisted(() => ({ destroySession: vi.fn(async (_token: string) => undefined) }));

vi.mock('@/api/staff', () => ({ destroySession: mocks.destroySession }));

import {
  ImpersonationProvider,
  useImpersonation,
} from '@/contexts/ImpersonationContext';

function wrapper({ children }: { children: ReactNode }) {
  return <ImpersonationProvider>{children}</ImpersonationProvider>;
}

beforeEach(() => {
  mocks.destroySession.mockReset();
  mocks.destroySession.mockResolvedValue(undefined);
});

describe('ImpersonationContext', () => {
  it('refuses to be read outside its provider', () => {
    // React logs the render throw; the assertion is the message, so mute it.
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    try {
      expect(() => renderHook(() => useImpersonation())).toThrow(
        'useImpersonation must be used within an ImpersonationProvider',
      );
    } finally {
      consoleError.mockRestore();
    }
  });

  it('publishes the minted token and target for the banner', () => {
    const { result } = renderHook(() => useImpersonation(), { wrapper });
    expect(result.current.active).toBeNull();
    act(() => {
      result.current.start('tok-imp', 'user-7', 'Siti');
    });
    expect(result.current.active).toEqual({
      token: 'tok-imp',
      targetUserId: 'user-7',
      targetDisplayName: 'Siti',
    });
  });

  it('revokes the token and clears the banner on stop', async () => {
    const { result } = renderHook(() => useImpersonation(), { wrapper });
    act(() => {
      result.current.start('tok-imp', 'user-7', 'Siti');
    });
    await act(async () => {
      await result.current.stop();
    });
    expect(mocks.destroySession).toHaveBeenCalledWith('tok-imp');
    expect(result.current.active).toBeNull();
  });

  it('clears the banner even when the revoke is refused', async () => {
    mocks.destroySession.mockRejectedValue(new Error('offline'));
    const { result } = renderHook(() => useImpersonation(), { wrapper });
    act(() => {
      result.current.start('tok-imp', 'user-7', 'Siti');
    });
    await act(async () => {
      await result.current.stop();
    });
    expect(mocks.destroySession).toHaveBeenCalledWith('tok-imp');
    expect(result.current.active).toBeNull();
  });

  it('stop without an active impersonation touches nothing', async () => {
    const { result } = renderHook(() => useImpersonation(), { wrapper });
    await act(async () => {
      await result.current.stop();
    });
    expect(mocks.destroySession).not.toHaveBeenCalled();
    expect(result.current.active).toBeNull();
  });

  it('revokes the LATEST token when stop runs from a stale closure', async () => {
    const { result } = renderHook(() => useImpersonation(), { wrapper });
    const staleStop = result.current.stop;
    act(() => {
      result.current.start('tok-first', 'user-7', 'Siti');
    });
    act(() => {
      result.current.start('tok-second', 'user-8', 'Budi');
    });
    await act(async () => {
      await staleStop();
    });
    await waitFor(() => expect(result.current.active).toBeNull());
    expect(mocks.destroySession).toHaveBeenCalledWith('tok-second');
    expect(mocks.destroySession).not.toHaveBeenCalledWith('tok-first');
  });
});