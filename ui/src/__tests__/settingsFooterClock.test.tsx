/**
 * SettingsFooter — the clock the page reads.
 *
 * useClock aligns its FIRST tick to the next minute boundary, then repeats
 * every 60s, and tears both down on unmount. Nothing exercised the aligned
 * timeout or the interval it starts, so the clock could have stopped after
 * the initial render and every suite would still pass.
 */
import { describe, it, expect, vi } from 'vitest';
import { act } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { SettingsFooter } from '@/features/settings/components/SettingsFooter';
import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

function renderFooter() {
  return renderWithFluentSync(
    <SettingsFooter theme="light" onToggleTheme={vi.fn()} themeSwitcherAvailable appVersion="0.0.44" />,
    settingsFtl,
    sharedFtl,
  );
}

describe('SettingsFooter — the clock actually ticks', () => {
  it('advances at the minute boundary and again every minute', async () => {
    vi.useFakeTimers();
    try {
      // 30s of the minute left: the first tick is due in exactly 30_000ms.
      vi.setSystemTime(new Date('2026-07-07T10:15:30'));
      const { container } = renderFooter();
      const date = () => container.querySelector('.settings-footer-date')?.textContent ?? '';
      expect(date()).toMatch(/10:15/);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(29_000);
      });
      expect(date(), 'nothing before the boundary').toMatch(/10:15/);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(1_000);
      });
      expect(date(), 'the aligned first tick').toMatch(/10:16/);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(60_000);
      });
      expect(date(), 'then the 60s interval').toMatch(/10:17/);
    } finally {
      vi.useRealTimers();
    }
  });

  it('tears the interval down on unmount', async () => {
    vi.useFakeTimers();
    const clearIntervalSpy = vi.spyOn(globalThis, 'clearInterval');
    try {
      vi.setSystemTime(new Date('2026-07-07T10:15:30'));
      const view = renderFooter();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(30_000);
      });
      view.unmount();
      expect(clearIntervalSpy).toHaveBeenCalled();
    } finally {
      clearIntervalSpy.mockRestore();
      vi.useRealTimers();
    }
  });
});
