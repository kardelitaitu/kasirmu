// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { useResendCooldown } from '../use-resend-cooldown';

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

/**
 * The OTP resend cooldown both auth forms used to duplicate: 120 seconds
 * from the last send, ticking once a second, resend allowed again at 0.
 */
describe('useResendCooldown', () => {
  let container: HTMLDivElement;
  let root: Root;
  let hook: ReturnType<typeof useResendCooldown>;

  function Probe() {
    hook = useResendCooldown();
    return <p>{hook.resendCooldown}</p>;
  }

  beforeEach(() => {
    vi.useFakeTimers();
    container = document.createElement('div');
    document.body.appendChild(container);
    root = createRoot(container);
    act(() => root.render(<Probe />));
  });

  afterEach(() => {
    act(() => root.unmount());
    container.remove();
    vi.useRealTimers();
  });

  it('starts at 0 so resend is allowed before any send', () => {
    expect(hook.resendCooldown).toBe(0);
  });

  it('counts down from 120 once a second after a send', () => {
    act(() => hook.startResendCooldown());
    expect(hook.resendCooldown).toBe(120);
    act(() => vi.advanceTimersByTime(1000));
    expect(hook.resendCooldown).toBe(119);
    act(() => vi.advanceTimersByTime(59_000));
    expect(hook.resendCooldown).toBe(60);
  });

  it('reaches 0 after 120 seconds and stays there', () => {
    act(() => hook.startResendCooldown());
    act(() => vi.advanceTimersByTime(120_000));
    expect(hook.resendCooldown).toBe(0);
    act(() => vi.advanceTimersByTime(10_000));
    expect(hook.resendCooldown).toBe(0);
  });

  it('restarting on a resend resets the full window', () => {
    act(() => hook.startResendCooldown());
    act(() => vi.advanceTimersByTime(100_000));
    expect(hook.resendCooldown).toBe(20);
    act(() => hook.startResendCooldown());
    expect(hook.resendCooldown).toBe(120);
  });
});
