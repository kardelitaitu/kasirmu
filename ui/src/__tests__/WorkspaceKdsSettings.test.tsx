// ── WorkspaceKdsSettings tests ─────────────────────────────────────
//
// Covers: SLA thresholds (yellow/red sliders), sound toggle,
// auto-acknowledge toggle, ticket display density select,
// dirty tracking, save flow, variant differences.
//
// ADR #22 Phase 1 testing gate (§9).

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import type { ReactNode, ReactElement } from 'react';
import { LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import { WorkspaceKdsSettings } from '@/features/settings/workspace-cards/WorkspaceKdsSettings';
import { DEFAULT_SETTINGS as KDS_DEFAULT_SETTINGS } from '@/features/kds/kdsSettingsModel';
import { getSettingScoped, setSettingsScoped } from '@/api/settings';

const testL10n = {
  bundles: [], areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string) => {
    const d: Record<string, string> = {
      'workspace-kds-sla-heading': 'SLA Escalation',
      'workspace-kds-sound': 'New Order Sound',
      'workspace-kds-yellow-threshold': 'Yellow Alert (min)',
      'workspace-kds-red-threshold': 'Red Alert (min)',
      'workspace-kds-yellow-threshold-aria': 'Yellow escalation threshold in minutes',
      'workspace-kds-red-threshold-aria': 'Red escalation threshold in minutes',
      'workspace-kds-display-heading': 'Ticket Display',
      'workspace-kds-auto-ack': 'Auto-Acknowledge',
      'workspace-kds-density': 'Density',
      'save': 'Save',
      'settings-save-error': 'Save failed',
      // Copy the card renders that this map never spelled out (settings.ftl /
      // shared.ftl), so a hole here no longer renders the raw id.
      'settings-load-failed': 'Failed to load settings',
      'toast-copy': 'Copy',
      'toast-copied': 'Copied!',
      'toast-copy-aria': 'Copy error details',
      'toast-dismiss-aria': 'Dismiss notification',
      'toast-hide-detail': 'Hide detail',
      'toast-notifications-aria': 'Notifications',
      'toast-show-detail': 'Show detail',
    };
    return d[id] ?? id;
  },
  reportError: () => {}, getBundle: () => null, getChildren: (str: string) => str,
};

const mocks = vi.hoisted(() => ({
  fontSmoothing: 'antialiased' as string,
}));

// Stable preferences reference — prevents useEffect([settings.preferences])
// from re-firing on every render (which would cause infinite setDraft loop).
const stablePrefs = {
  cardSize: 0, fontSize: 0,
  get fontSmoothing() { return mocks.fontSmoothing; },
};

vi.mock('@/contexts/SettingsContext', () => ({
  useSettings: () => ({
    settings: {
      preferences: stablePrefs,
      receipt: { showCurrency: false, decimalSeparator: 'dot', showTax: true, footer: '',
        paperWidth: 'standard' as const, showTableNumber: false,
        marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0 },
      store: { name: '', address: '', taxId: '', currency: 'USD', branch: '' },
      sync: { serverUrl: null, hasApiKey: false, enabled: false },
      brand: { colour: '#147EFB', storeName: '' },
      currencies: [], appVersion: '',
    },
    loading: false, error: null, hasPartialError: false,
    refetch: vi.fn(), lastChangedKeys: [], markSettingsUpdated: vi.fn(),
  }),
}));

vi.mock('../features/settings/SettingsSelect', () => ({
  default: ({ id, value, onChange, options }: {
    id: string; value: string; onChange: (v: string) => void;
    options: Array<{ value: string; label: string }>;
  }) => (
    <select id={id} data-testid={id} value={value}
      onChange={(e) => onChange(e.target.value)}>
      {options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
    </select>
  ),
}));

// Resolve the settings IPC deterministically: the dev-mock invoke adds a
// fixed 50ms real-timer delay per call, and its get_setting returns ''
// (which parses to the card defaults). The regression test below also
// overrides a single call via mockImplementationOnce.
vi.mock('@/api/settings', () => ({
  getSettingScoped: vi.fn(() => Promise.resolve(null)),
  setSettingsScoped: vi.fn(() => Promise.resolve()),
}));

function Wrapper({ children }: { children: ReactNode }) {
  return <LocalizationProvider l10n={testL10n}><ToastProvider>{children}</ToastProvider></LocalizationProvider>;
}
function renderCard(overrides: Record<string, unknown> = {}) {
  return render(<Wrapper><WorkspaceKdsSettings
    sessionToken="test-token" variant="full-page" onSaved={vi.fn()} {...overrides} /></Wrapper>);
}

beforeEach(() => { mocks.fontSmoothing = 'antialiased'; });

describe('WorkspaceKdsSettings', () => {
  it('takes its unset-key fallbacks from the model the KDS board reads', async () => {
    // These five defaults were a SECOND hand-written copy of
    // `kdsSettingsModel.DEFAULT_SETTINGS`. The card falls back to them when a key has
    // never been written (`:105`, `:109`, `:114`), and the board falls back to its own
    // copy for the SAME case — so changing one without the other would make Settings
    // display a density the board does not use. Pinned against the model, not against
    // the literals, so a model change flows through instead of failing here.
    renderCard();

    await waitFor(() => expect(screen.getByTestId('kds-density')).toBeInTheDocument());
    // Let the five-key load land: originalsRef is seeded in its .then, and dirty
    // tracking has no baseline before that.
    await new Promise((r) => setTimeout(r, 20));
    expect((screen.getByTestId('kds-density') as HTMLSelectElement).value).toBe(
      String(KDS_DEFAULT_SETTINGS.density),
    );
    expect((document.getElementById('kds-auto-ack') as HTMLInputElement).checked).toBe(
      KDS_DEFAULT_SETTINGS.autoAcknowledge,
    );
    expect((document.getElementById('kds-sound') as HTMLInputElement).checked).toBe(
      KDS_DEFAULT_SETTINGS.soundEnabled,
    );
  });

  it('renders SLA Escalation heading', () => {
    renderCard();
    expect(screen.getByText('SLA Escalation')).toBeInTheDocument();
  });

    it('renders sound toggle (initially checked — default)', () => {
    renderCard();
    const t = document.getElementById('kds-sound') as HTMLInputElement;
    // DEFAULT_KDS.soundEnabled = true
    expect(t.checked).toBe(true);
  });

  it('renders yellow threshold slider', () => {
    renderCard();
    expect(screen.getByLabelText('Yellow escalation threshold in minutes')).toBeInTheDocument();
  });

  it('renders red threshold slider', () => {
    renderCard();
    expect(screen.getByLabelText('Red escalation threshold in minutes')).toBeInTheDocument();
  });

  it('renders Ticket Display heading', () => {
    renderCard();
    expect(screen.getByText('Ticket Display')).toBeInTheDocument();
  });

  it('renders auto-acknowledge toggle', () => {
    renderCard();
    const t = document.getElementById('kds-auto-ack') as HTMLInputElement;
    expect(t.checked).toBe(false);
  });

  it('renders density select', () => {
    renderCard();
    expect(screen.getByTestId('kds-density')).toBeInTheDocument();
  });

  // ── Dirty tracking ───────────────────────────────────────────
  // originalsRef starts matching draft (DEFAULT_KDS), so dirty=false

  it('Save button disabled when clean', () => {
    renderCard();
    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
  });

  it('Save button enabled after toggling auto-acknowledge', async () => {
    renderCard();
    const t = document.getElementById('kds-auto-ack') as HTMLInputElement;
    fireEvent.click(t);
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });
  });

  it('calls onSaved after successful save', async () => {
    const onSaved = vi.fn();
    renderCard({ onSaved });

    // Wait for getSetting calls to resolve
    await new Promise((r) => setTimeout(r, 10));

    const t = document.getElementById('kds-auto-ack') as HTMLInputElement;
    fireEvent.click(t);
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(onSaved).toHaveBeenCalled(), { timeout: 3000 });
  });

  // ── The save payload ───────────────────────────────────────────
  //
  // `calls onSaved after successful save` above asserts the callback fired, never what
  // was sent. setSettingsScoped was mocked and never asserted on -- in this file or in
  // either sibling card's test -- so the entire batch payload had zero coverage. That is
  // how fcfddf79 shipped a regression: it turned DisplayDensity from a string union into
  // a number, converted the read path and the control, and missed the write-back at
  // WorkspaceKdsSettings.tsx:130.
  //
  // The consequence was not cosmetic. setSettingsScoped takes Record<string, string> and
  // the Rust command deserializes HashMap<String, String>
  // (apps/desktop-tauri/src/commands/settings.rs), so a JSON number anywhere in the map
  // fails serde for the WHOLE call. All five keys go in one batch, so saving the sound
  // toggle or a threshold failed too -- not just density -- and the user got the
  // settings-save-error toast. TypeScript caught it; the test suite would not have.

  it('sends every KDS setting as a string, and all five keys in one batch', async () => {
    renderCard();
    await new Promise((r) => setTimeout(r, 10));

    const t = document.getElementById('kds-auto-ack') as HTMLInputElement;
    fireEvent.click(t);
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(setSettingsScoped).toHaveBeenCalled());

    const [token, entries] = vi.mocked(setSettingsScoped).mock.calls[0]!;
    expect(token).toBe('test-token');
    expect(Object.keys(entries!).sort()).toEqual([
      'kds.auto_acknowledge', 'kds.density', 'kds.red_threshold_min',
      'kds.sound_enabled', 'kds.yellow_threshold_min',
    ]);
    // The contract with the Rust command, asserted rather than left to the compiler:
    // one non-string value rejects the entire batch at deserialisation.
    for (const [k, v] of Object.entries(entries!)) {
      expect(typeof v, `${k} must be serialised as a string`).toBe('string');
    }
    expect(entries!['kds.density']).toBe('3');
  });

  it('persists a changed column count as its string form, not a bare number', async () => {
    renderCard();
    await new Promise((r) => setTimeout(r, 10));

    const sel = document.getElementById('kds-density') as HTMLSelectElement;
    fireEvent.change(sel, { target: { value: '5' } });
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    vi.mocked(setSettingsScoped).mockClear();
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(setSettingsScoped).toHaveBeenCalled());

    const [, entries] = vi.mocked(setSettingsScoped).mock.calls[0]!;
    // Regression pin for the exact line that broke: '3' not 3, so serde accepts it.
    expect(entries!['kds.density']).toBe('5');
  });

  it('keeps a toggle made before the settings load lands (no draft-overwrite race)', async () => {
    let releaseLoad!: (v: string | null) => void;
    // Gate the first getSetting call (kds.sound_enabled) so the whole load
    // stays in flight; the remaining four calls resolve via the default
    // mock (null). Releasing it as 'false' makes the *untouched* sound
    // toggle flip only once the load actually lands — our landing signal.
    vi.mocked(getSettingScoped).mockImplementationOnce(
      () => new Promise<string | null>((resolve) => { releaseLoad = resolve; }),
    );

    renderCard();
    const toggle = document.getElementById('kds-auto-ack') as HTMLInputElement;
    // Edit while the load is still in flight.
    fireEvent.click(toggle);
    expect(toggle.checked).toBe(true);

    // Let the load land: the untouched sound toggle (persisted 'false')
    // flips to unchecked — proving the loaded values were applied.
    releaseLoad('false');
    const sound = document.getElementById('kds-sound') as HTMLInputElement;
    await waitFor(() => expect(sound.checked).toBe(false));

    // The user's auto-ack toggle must NOT have been reverted by the load.
    expect(toggle.checked).toBe(true);
  });

  it('keeps Save disabled after a FAILED settings read, even once the user edits (F4)', async () => {
    // The discriminating property is the EDIT: on the buggy path the catch seeded
    // originalsRef from DEFAULT_KDS, so a toggle made afterwards sets dirty=true
    // and Save ENABLES over values the card never read. Asserting only "disabled"
    // before any edit passes on both the bug and the fix, which is what the first
    // version of this test did.
    vi.mocked(getSettingScoped).mockRejectedValue(new Error('ipc down'));

    renderCard();

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Now edit. On the bug this is what re-enables Save.
    fireEvent.click(document.getElementById('kds-auto-ack') as HTMLInputElement);

    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();

    // Retry must exist: without it `loadFailed` is a one-way latch and the card
    // could never save again this session.
    expect(screen.getByTestId('kds-settings-load-retry-btn')).toBeInTheDocument();
  });

  it('hides Save button in inspector-drawer variant', () => {
    renderCard({ variant: 'inspector-drawer' });
    expect(screen.queryByRole('button', { name: /save/i })).not.toBeInTheDocument();
  });

  // ── soundEnabled independence from font smoothing ───────────
  // soundEnabled must NOT be derived from fontSmoothing — those
  // are orthogonal concerns. When fontSmoothing='subpixel' the
  // sound toggle should still default to true.

  it('sound toggle is checked when fontSmoothing is subpixel', () => {
    mocks.fontSmoothing = 'subpixel';
    renderCard();
    const t = document.getElementById('kds-sound') as HTMLInputElement;
    expect(t.checked).toBe(true);
  });

  // ── Boundary values ─────────────────────────────────────────

  it('yellow threshold slider has min=3', () => {
    renderCard();
    const slider = screen.getByLabelText('Yellow escalation threshold in minutes') as HTMLInputElement;
    expect(Number(slider.min)).toBe(3);
    expect(Number(slider.max)).toBe(10);
  });

  it('red threshold slider min depends on yellow threshold + 1', () => {
    // Yellow starts at 5, so red min = max(5+1, 6) = 6
    renderCard();
    const slider = screen.getByLabelText('Red escalation threshold in minutes') as HTMLInputElement;
    expect(Number(slider.min)).toBe(6);
    expect(Number(slider.max)).toBe(15);
  });
// ── Round 144: the three writers and the two failure affordances ──────
//
// A statement map over this suite left four handlers dark: the sound
// switch's onChange, both range sliders' onChange (the Number conversion
// and the update call), the save catch's toast, and the Retry button the
// load-failure banner renders. The card is the write side of the KDS board,
// so a dark writer is a setting an operator can see but never change.
describe('WorkspaceKdsSettings — writers and failure affordances (round 144)', () => {
  // The F4 case above leaves a PERSISTENT mockRejectedValue on the read mock, which
  // makes every later render fail its load and pins Save disabled. Reset to the
  // module factory's defaults so each case here starts from a clean read.
  beforeEach(() => {
    vi.mocked(getSettingScoped).mockReset();
    vi.mocked(getSettingScoped).mockResolvedValue(null);
    vi.mocked(setSettingsScoped).mockReset();
    vi.mocked(setSettingsScoped).mockResolvedValue(undefined as unknown as void);
  });

  it('carries the sound switch and both sliders into the batch', async () => {
    renderCard();
    await waitFor(() => expect(screen.getByTestId('kds-density')).toBeInTheDocument());
    // Let the five-key load land: originalsRef is seeded in its .then, and dirty
    // tracking has no baseline before that.
    await new Promise((r) => setTimeout(r, 20));
    fireEvent.click(document.getElementById('kds-sound') as HTMLInputElement);
    fireEvent.change(screen.getByLabelText('Yellow escalation threshold in minutes'), {
      target: { value: '7' },
    });
    fireEvent.change(screen.getByLabelText('Red escalation threshold in minutes'), {
      target: { value: '12' },
    });
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    vi.mocked(setSettingsScoped).mockClear();
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(setSettingsScoped).toHaveBeenCalled());
    const [, entries] = vi.mocked(setSettingsScoped).mock.calls[0]!;
    // The range inputs hand back strings; Number() is what makes the payload a
    // minute count rather than '7' concatenated into the threshold math.
    expect(entries!['kds.sound_enabled']).toBe('false');
    expect(entries!['kds.yellow_threshold_min']).toBe('7');
    expect(entries!['kds.red_threshold_min']).toBe('12');
  });

  it('reports a failed save and leaves Save armed for a retry', async () => {
    const onSaved = vi.fn();
    vi.mocked(setSettingsScoped).mockRejectedValueOnce(new Error('ipc down'));
    renderCard({ onSaved });
    await waitFor(() => expect(screen.getByTestId('kds-density')).toBeInTheDocument());
    fireEvent.click(document.getElementById('kds-auto-ack') as HTMLInputElement);
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    // The banner text is the localized key; the raw IPC message never reaches the card.
    await waitFor(() => expect(screen.getByText('Save failed')).toBeInTheDocument());
    expect(onSaved).not.toHaveBeenCalled();
    // finally() runs setSaving(false), so the button is usable again.
    expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
  });

  it('re-reads the five keys from the Retry button and clears the banner', async () => {
    vi.mocked(getSettingScoped).mockRejectedValueOnce(new Error('ipc down'));
    renderCard();
    const banner = await screen.findByTestId('kds-settings-load-error');
    expect(banner).toBeInTheDocument();
    const before = vi.mocked(getSettingScoped).mock.calls.length;
    fireEvent.click(screen.getByTestId('kds-settings-load-retry-btn'));
    // reloadNonce bypasses the once-per-session latch, so the effect fires again.
    await waitFor(() =>
      expect(vi.mocked(getSettingScoped).mock.calls.length).toBeGreaterThanOrEqual(before + 5),
    );
    await waitFor(() => expect(screen.queryByTestId('kds-settings-load-error')).toBeNull(), {
      timeout: 3000,
    });
  });
});
  it('reads and saves under a null token when the card mounts before a session exists', async () => {
    // Every read and the write pass the token through `sessionToken ?? null`, so the
    // card can render on the settings screen before a session is minted. A lapse of
    // that guard would seed the card from a refused read and paint it as loaded.
    renderCard({ sessionToken: null });
    await waitFor(() => expect(vi.mocked(getSettingScoped)).toHaveBeenCalledTimes(5));
    for (const call of vi.mocked(getSettingScoped).mock.calls) {
      expect(call[0]).toBeNull();
    }
    await new Promise((r) => setTimeout(r, 20));
    fireEvent.click(document.getElementById('kds-auto-ack') as HTMLInputElement);
    await waitFor(() => expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled());
    vi.mocked(setSettingsScoped).mockClear();
    fireEvent.click(screen.getByRole('button', { name: /save/i }));
    await waitFor(() => expect(setSettingsScoped).toHaveBeenCalled());
    expect(vi.mocked(setSettingsScoped).mock.calls[0]![0]).toBeNull();
  });
});
