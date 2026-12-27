// ── KdsHeaderRight — the shift consent and the panel wiring ─────────
//
// The a11y suite renders this cluster but keeps prefsLoading=true so the
// hamburger panel stays out of its surface, and it never CLICKS anything. So
// the shift button's two branches (start directly / ask for consent to end),
// the onOk the consent carries, and all ten panel callbacks had never run.
// This suite drives exactly those: the panel is replaced by a probe that
// hands its props back, because the panel's own markup has its own suite and
// what is under test here is the WIRING between screen state and panel props.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { LocalizationProvider } from '@fluent/react';
import { createEnUsLocalization } from '@/i18n/createEnUsLocalization';
import { KdsHeaderRight } from '@/features/kds/components/KdsHeaderRight';
import { DEFAULT_SETTINGS } from '@/features/kds/kdsSettingsModel';
import { clampRedThreshold, clampYellowFollowingRed, clampYellowThreshold } from '@/features/kds/kdsThresholdMinutes';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import type * as KdsApi from '@/api/kds';

const { mockListDevices, probe } = vi.hoisted(() => ({
  mockListDevices: vi.fn(),
  probe: { hamburger: null as Record<string, unknown> | null },
}));

vi.mock('@/api/kds', async (importOriginal) => ({
  ...(await importOriginal<typeof KdsApi>()),
  listKdsDevicesScoped: () => mockListDevices(),
}));

vi.mock('@/app/ThemeProvider', () => ({ useOptionalTheme: () => null }));
vi.mock('@/contexts/HardwareAccelContext', () => ({ useOptionalHardwareAccel: () => null }));
vi.mock('@/hooks/useFocusTrap', () => ({ useFocusTrap: () => {} }));
vi.mock('@/hooks/useSwipe', () => ({
  useSwipe: () => ({ onTouchStart: vi.fn(), onTouchEnd: vi.fn() }),
}));
vi.mock('@/features/kds/KdsCardColorsContext', () => ({
  useKdsCardColors: () => ({ colors: {}, updateColor: vi.fn(), resetColors: vi.fn() }),
}));
// The panel itself is replaced: this suite is about the props handed to it.
vi.mock('@/features/kds/KdsHamburgerPanel', () => ({
  KdsHamburgerPanel: (props: Record<string, unknown>) => {
    probe.hamburger = props;
    return <div data-testid="hamburger-probe" />;
  },
}));

function makeLocalization() {
  const l10n = createEnUsLocalization();
  void kdsFtl;
  void sharedFtl;
  return l10n;
}

function makeProps(overrides: Record<string, unknown> = {}) {
  return {
    inShift: false,
    setInShift: vi.fn(),
    setConfirm: vi.fn(),
    sessionToken: 'tok',
    setShowEnrollment: vi.fn(),
    prefs: {
      layout: 'kanban',
      showOrderId: true,
      showTableNumber: false,
      kdsZone: '',
      autoAcknowledge: false,
      acknowledgeDelayMin: 2,
    },
    prefsLoading: false,
    settings: { ...DEFAULT_SETTINGS, autoAcknowledge: true, redThresholdMin: 10, yellowThresholdMin: 5 },
    setSettings: vi.fn(),
    setAutoAcknowledge: vi.fn(),
    setShowOrderId: vi.fn(),
    setShowTableNumber: vi.fn(),
    cardAnimations: true,
    setCardAnimations: vi.fn(),
    ...overrides,
  } as React.ComponentProps<typeof KdsHeaderRight>;
}

function renderHeader(overrides: Record<string, unknown> = {}) {
  const props = makeProps(overrides);
  render(
    <LocalizationProvider l10n={makeLocalization()}>
      <KdsHeaderRight {...props} />
    </LocalizationProvider>,
  );
  return props;
}

// The settings updater is a FUNCTION the setter receives; the panel's onChange
// hands it a value and expects React to apply it. Calling it here is what the
// real setState would do, so the assertion reads the settings that would result.
function appliedSettings(setSettings: ReturnType<typeof vi.fn>, previous: unknown) {
  const updater = setSettings.mock.calls[0]![0] as (s: unknown) => unknown;
  return updater(previous) as Record<string, unknown>;
}

describe('KdsHeaderRight — the shift consent', () => {
  beforeEach(() => {
    mockListDevices.mockResolvedValue([]);
    probe.hamburger = null;
  });

  it('starts a shift without asking, and does not arm a confirm', () => {
    const props = renderHeader();
    const button = screen.getByTestId('kds-topbar-shift');
    expect(button.className).not.toContain('is-active');
    fireEvent.click(button);
    expect(props.setInShift).toHaveBeenCalledWith(true);
    expect(props.setConfirm).not.toHaveBeenCalled();
  });

  it('asks before ending one, and only the confirm clears the shift', () => {
    const props = renderHeader({ inShift: true });
    const button = screen.getByTestId('kds-topbar-shift');
    expect(button.className).toContain('is-active');
    expect(button.getAttribute('aria-label')).toBe('End Shift');
    fireEvent.click(button);
    // Clicking must not end anything by itself - that is the point of the dialog.
    expect(props.setInShift).not.toHaveBeenCalled();
    const request = (props.setConfirm as ReturnType<typeof vi.fn>).mock.calls[0]![0] as {
      title: string; message: string; onOk: () => void; danger?: boolean;
    };
    expect(request.danger).toBe(true);
    expect(request.title.length).toBeGreaterThan(0);
    expect(request.title).not.toBe('kds-shift-end-title');
    expect(request.message.length).toBeGreaterThan(0);
    request.onOk();
    expect(props.setInShift).toHaveBeenCalledWith(false);
  });
});

describe('KdsHeaderRight — the panel wiring', () => {
  beforeEach(() => {
    mockListDevices.mockResolvedValue([]);
    probe.hamburger = null;
  });

  it('withholds the panel while prefs load, and keeps the device indicator', () => {
    renderHeader({ prefsLoading: true });
    expect(probe.hamburger).toBeNull();
    expect(screen.queryByTestId('hamburger-probe')).toBeNull();
    expect(screen.getByRole('button', { name: 'Start Shift' })).toBeTruthy();
  });

  it('hands the panel the prefs-owned toggles, not the settings copies', () => {
    renderHeader();
    const panel = probe.hamburger!;
    // autoAcknowledge lives in TWO stores; the panel is handed the PREF value,
    // which is what the operator actually chose.
    expect((panel['settings'] as Record<string, unknown>)['autoAcknowledge']).toBe(false);
    expect((panel['settings'] as Record<string, unknown>)['redThresholdMin']).toBe(10);
    expect(panel['showOrderId']).toBe(true);
    expect(panel['showTableNumber']).toBe(false);
    expect(panel['cardAnimations']).toBe(true);
  });

  it('routes the sound, density and animation controls into settings', () => {
    const props = renderHeader();
    const panel = probe.hamburger!;
    (panel['onChangeSound'] as (v: boolean) => void)(true);
    const afterSound = appliedSettings(props.setSettings as ReturnType<typeof vi.fn>, props.settings);
    expect(afterSound['soundEnabled']).toBe(true);
    expect(afterSound['density']).toBe(props.settings.density);

    (props.setSettings as ReturnType<typeof vi.fn>).mockClear();
    (panel['onChangeDensity'] as (v: string) => void)('compact');
    const afterDensity = appliedSettings(props.setSettings as ReturnType<typeof vi.fn>, props.settings);
    expect(afterDensity['density']).toBe('compact');

    expect((panel['onChangeCardAnimations'] as (v: boolean) => void)).toBeTypeOf('function');
    (panel['onChangeCardAnimations'] as (v: boolean) => void)(false);
    expect(props.setCardAnimations).toHaveBeenCalledWith(false);
  });

  it('clamps the yellow threshold against the red one', () => {
    const props = renderHeader();
    const panel = probe.hamburger!;
    (panel['onChangeYellowThreshold'] as (v: number) => void)(99);
    const after = appliedSettings(props.setSettings as ReturnType<typeof vi.fn>, props.settings);
    expect(after['yellowThresholdMin']).toBe(clampYellowThreshold(99, 10));
    expect(after['yellowThresholdMin']).not.toBe(99);
    expect(after['redThresholdMin']).toBe(10);
  });

  it('clamps red first and then drags yellow down behind it', () => {
    const props = renderHeader();
    const panel = probe.hamburger!;
    (panel['onChangeRedThreshold'] as (v: number) => void)(1);
    const after = appliedSettings(props.setSettings as ReturnType<typeof vi.fn>, props.settings);
    expect(after['redThresholdMin']).toBe(clampRedThreshold(1));
    expect(after['yellowThresholdMin']).toBe(
      clampYellowFollowingRed(5, clampRedThreshold(1)),
    );
    // The invariant that matters on screen: yellow never sits past red.
    expect(Number(after['yellowThresholdMin'])).toBeLessThanOrEqual(
      Number(after['redThresholdMin']),
    );
  });

  it('routes the per-user toggles to their own setters', () => {
    const props = renderHeader();
    const panel = probe.hamburger!;
    (panel['onChangeAutoAcknowledge'] as (v: boolean) => void)(true);
    expect(props.setAutoAcknowledge).toHaveBeenCalledWith(true);
    (panel['onToggleOrderId'] as (v: boolean) => void)(false);
    expect(props.setShowOrderId).toHaveBeenCalledWith(false);
    (panel['onToggleTableNumber'] as (v: boolean) => void)(true);
    expect(props.setShowTableNumber).toHaveBeenCalledWith(true);
  });

  it('opens enrollment from the device indicator', async () => {
    const props = renderHeader();
    // The indicator paints its zero-device branch only once the status read
    // answers, so the control does not exist in the first frame.
    const enroll = await screen.findByTestId('kds-device-status-enroll');
    expect(enroll.getAttribute('aria-label')).toBe('Open the KDS device enrollment dialog');
    fireEvent.click(enroll);
    expect(props.setShowEnrollment).toHaveBeenCalledWith(true);
  });
});
