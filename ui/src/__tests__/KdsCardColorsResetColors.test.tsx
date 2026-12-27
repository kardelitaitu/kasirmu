/**
 * KdsCardColorsProvider — resetColors() writes the theme defaults back.
 *
 * WHY THIS FILE EXISTS. The KDS hamburger panel offers "reset card colours"
 * (KdsHamburgerPanel.tsx:462 → resetColors()), and KdsHamburgerPanel.test.tsx
 * asserts the button CALLS the callback — with the hook mocked, so the real
 * provider's implementation never ran. Coverage agreed: the provider's
 * resetColors body (KdsCardColorsContext.tsx:82-84) carried no hits in the
 * 2026-12-27 pair, both branches. A wiring test cannot see a wrong default,
 * and the light/dark selection is exactly the kind of thing that drifts.
 *
 * What it pins: reset restores the DEFAULT PALETTE for the CURRENT theme,
 * persists it through saveColors (so a reload does not resurrect the old
 * colours), and keeps doing so when the theme is light rather than dark.
 * The theme is mocked at its own seam (useOptionalTheme), which is also how
 * the provider learns it — the real ThemeProvider is not needed to test a
 * palette choice.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import {
  KdsCardColorsProvider,
  STORAGE_KEY,
  useKdsCardColors,
} from '@/features/kds/KdsCardColorsContext';
import {
  DEFAULT_COLORS_DARK,
  DEFAULT_COLORS_LIGHT,
  type KdsCardColors,
} from '@/features/kds/kdsCardColors';

const mockTheme = vi.hoisted(() => ({ current: 'dark' as 'dark' | 'light' }));

vi.mock('@/app/ThemeProvider', () => ({
  useOptionalTheme: () => ({
    theme: mockTheme.current,
    setTheme: vi.fn(),
    toggleTheme: vi.fn(),
  }),
}));

function Probe() {
  const { colors, updateColor, resetColors } = useKdsCardColors();
  return (
    <>
      <span data-testid="dinein">{colors.dinein}</span>
      <button type="button" onClick={() => updateColor('dinein', '#010203')}>paint</button>
      <button type="button" onClick={() => resetColors()}>reset</button>
    </>
  );
}

/** What saveColors() last wrote, parsed the way loadColors() reads it. */
function saved(): { dark?: KdsCardColors; light?: KdsCardColors } {
  return JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}');
}

beforeEach(() => {
  localStorage.clear();
  mockTheme.current = 'dark';
});

describe('KdsCardColorsProvider resetColors', () => {
  it('restores the dark defaults and persists them when the theme is dark', () => {
    render(
      <KdsCardColorsProvider>
        <Probe />
      </KdsCardColorsProvider>,
    );

    // The probe starts on the dark palette, and a custom colour survives a save.
    expect(screen.getByTestId('dinein').textContent).toBe(DEFAULT_COLORS_DARK.dinein);
    fireEvent.click(screen.getByText('paint'));
    expect(screen.getByTestId('dinein').textContent).toBe('#010203');
    expect(saved().dark?.dinein).toBe('#010203');

    fireEvent.click(screen.getByText('reset'));
    expect(screen.getByTestId('dinein').textContent).toBe(DEFAULT_COLORS_DARK.dinein);
    // Persisted, not merely rendered: a reload must not resurrect '#010203'.
    expect(saved().dark).toEqual(DEFAULT_COLORS_DARK);
  });

  it('restores the light defaults when the theme is light', () => {
    mockTheme.current = 'light';
    render(
      <KdsCardColorsProvider>
        <Probe />
      </KdsCardColorsProvider>,
    );

    expect(screen.getByTestId('dinein').textContent).toBe(DEFAULT_COLORS_LIGHT.dinein);
    fireEvent.click(screen.getByText('paint'));
    fireEvent.click(screen.getByText('reset'));

    expect(screen.getByTestId('dinein').textContent).toBe(DEFAULT_COLORS_LIGHT.dinein);
    expect(saved().light).toEqual(DEFAULT_COLORS_LIGHT);
    // The dark slot is left exactly as it was: reset is per-theme.
    expect(saved().dark).toBeUndefined();
  });
});
