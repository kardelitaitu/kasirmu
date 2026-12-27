// ── KdsScreenFooter tests ─────────────────────────────────────────
// Tests the footer renders basic info segments without crashing.

import { describe, expect, it, vi } from 'vitest';
import { act } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { KdsScreenFooter, formatClock } from '@/features/kds/KdsScreenFooter';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const mocks = vi.hoisted(() => ({
  syncState: 'connected' as 'connected' | 'disconnected' | 'checking',
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({ session: { display_name: 'testuser' } }),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ activeInstance: { name: 'KDS-Branch', store_name: '' } }),
}));

vi.mock('@/hooks/useDeviceIp', () => ({
  useDeviceIp: () => ({ ip: '192.168.1.42', source: 'local' }),
}));

vi.mock('@/hooks/useSyncConnection', () => ({
  useSyncConnection: () => ({ state: mocks.syncState, latencyMs: 12 }),
}));

describe('KdsScreenFooter', () => {
  it('renders username, workspace, IP, clock, and sync status', () => {
    mocks.syncState = 'connected';
    const { container } = renderWithFluentSync(<KdsScreenFooter />, sharedFtl, kdsFtl);
    const footer = container.querySelector('.kds-screen-footer');
    expect(footer).not.toBeNull();
    expect(footer?.textContent).toContain('testuser');
    expect(footer?.textContent).toContain('KDS-Branch');
    expect(footer?.textContent).toContain('192.168.1.42');
    expect(footer?.textContent).toContain('Connected');
  });

  it('shows "Disconnected" when sync is down', () => {
    mocks.syncState = 'disconnected';
    const { container } = renderWithFluentSync(<KdsScreenFooter />, sharedFtl, kdsFtl);
    expect(container.querySelector('.kds-screen-footer')?.textContent).toContain('Disconnected');
  });

  it('ticks the clock every 30s and ages the last-sync readout', async () => {
    vi.useFakeTimers();
    try {
      vi.setSystemTime(new Date('2026-07-07T10:59:40'));
      mocks.syncState = 'connected';
      const { container } = renderWithFluentSync(<KdsScreenFooter />, sharedFtl, kdsFtl);
      const text = () => container.querySelector('.kds-screen-footer')?.textContent ?? '';
      expect(text()).toMatch(/10:59/);
      // The connected read stamps "now" once, so the 30s tick is also what
      // ages the last-sync readout between syncs.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(95_000);
      });
      expect(text()).toMatch(/11:01/);
      expect(text()).toContain('1m ago');
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3_600_000);
      });
      expect(text()).toContain('1h ago');
    } finally {
      vi.useRealTimers();
    }
  });

  it('falls back to the host format when Intl rejects the bundle locale', () => {
    // formatClock is the footer's only formatter. A bundle whose locale Intl
    // refuses ('en_US' uses an underscore, which is not BCP-47) must still
    // print a clock rather than throw inside render.
    const stamp = new Date('2026-07-07T10:59:00');
    expect(formatClock(stamp, 'en_US')).toBe(stamp.toLocaleString());
  });
});