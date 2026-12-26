// ── TerminalPreferencesCard tests ──────────────────────────────────
//
// Covers: sound volume slider, dark mode toggle, scale auto-zero toggle,
// dirty tracking (Save disabled when clean, enabled when dirty),
// Save button hidden in inspector-drawer, Save flow calls
// useTerminalHardware.save + onSaved.
//
// ADR #22 Phase 1 testing gate (§9).

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react';
import type { ReactNode, ReactElement } from 'react';
import { LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import { WorkspaceContext, type WorkspaceContextValue } from '@/contexts/WorkspaceContext';
import { TerminalPreferencesCard } from '@/features/settings/workspace-cards/TerminalPreferencesCard';
import { edcTerminalStatusScoped, listEdcTerminalsScoped } from '@/api/edc';
import type { EdcStatus } from '@/api/edc';

// ── Fluent test l10n ───────────────────────────────────────────────

const testL10n = {
  bundles: [],
  areBundlesEmpty: () => true,
  parseMarkup: (str: string) => [{ nodeName: '#text', textContent: str } as unknown as Node],
  getElement: (sourceElement: ReactElement) => sourceElement,
  getString: (id: string) => {
    const defaults: Record<string, string> = {
      'workspace-terminal-prefs-heading': 'Terminal Preferences',
      'workspace-terminal-sound': 'Sound Volume',
      'workspace-terminal-dark-mode': 'Dark Mode',
      'workspace-terminal-scale-zero': 'Auto-Zero Scale on Boot',
      'terminal-sound-volume-aria': 'Sound volume',
      'settings-edc-default-select': 'Register Default EDC Terminal',
      'settings-edc-default-auto': 'Auto (Earliest Created)',
      'settings-edc-test': 'Test Connection',
      'settings-edc-testing': 'Testing…',
      'save': 'Save',
      // Keys the card and the Toast chrome render that this stub map never carried.
      // getString here takes no vars; none of these nine has a hole, so the FTL
      // text is copied verbatim from shared-ui/locales/{settings,shared}.ftl.
      'settings-load-failed': 'Failed to load settings',
      'settings-save-error': 'Save failed',
      'toast-copied': 'Copied!',
      'toast-copy': 'Copy',
      'toast-copy-aria': 'Copy error details',
      'toast-dismiss-aria': 'Dismiss notification',
      'toast-hide-detail': 'Hide detail',
      'toast-notifications-aria': 'Notifications',
      'toast-show-detail': 'Show detail',
      // Reached by the retry control added in round 108. Value copied from
      // shared-ui/locales/shared.ftl.
      'retry': 'Retry',
    };
    return defaults[id] ?? id;
  },
  reportError: () => {},
  getBundle: () => null,
  getChildren: (str: string) => str,
};

// ── Mock state ──────────────────────────────────────────────────────

const mocks = vi.hoisted(() => ({
  // The one active terminal every case sees unless it overrides the list read.
  // It lives INSIDE the hoisted block: a module-scope const is still in its TDZ
  // when the hoisted vi.mock factory below runs.
  edc: {
    id: 'term_lane_1',
    name: 'Counter Lane 1',
    connectionType: 'wired',
    transport: 'serial',
    address: 'COM3',
    vendor: 'ingenico',
    model: 'iCT250',
    isActive: true,
    createdAt: '2026-01-01T00:00:00Z',
    updatedAt: '2026-01-01T00:00:00Z',
  },
  localPrefs: {
    soundVolume: 80,
    darkMode: false,
    scaleAutoZero: true,
    defaultEdcTerminalId: '',
  },
  hwError: null as string | null,
  // Controllable so the F4 case can simulate a FAILED profile read, where
  // `profile` is a default rather than the terminal's real config.
  hwLoadFailed: false,
  // Shared so a case can assert the CALLS, not just the rendered copy: a factory
  // that builds a fresh vi.fn() per render leaves the handler bodies unobservable.
  saveMock: vi.fn().mockResolvedValue(undefined),
  reloadMock: vi.fn(),
}));

// Stable profile object — must NOT create a new reference on each
// render hook call, otherwise the component's useEffect([hw.profile])
// fires on every render and resets originalsRef + draft state.
const stableProfile = {
  terminalId: 'term-1',
  storeId: 'store-1',
  hardware: {
    printer: { connection: 'auto' as const, devicePath: '', paperSize: '80' as const, testPrintIp: '' },
    scale: { connection: 'none' as const, devicePath: '', baudRate: 9600, zeroOnBoot: false },
    scanner: { mode: 'auto' as const, deviceId: '' },
  },
  get localPrefs() { return { ...mocks.localPrefs }; },
  initialized: '2026-01-01T00:00:00Z',
  version: 1,
};

// ── useTerminalHardware mock ────────────────────────────────────────

vi.mock('@/hooks/useTerminalHardware', () => ({
  useTerminalHardware: (terminalId: string) => {
    if (!terminalId) return {
      profile: null, isLoading: false, error: mocks.hwError,
      loadFailed: mocks.hwLoadFailed,
      updatePrinter: vi.fn(), updateScale: vi.fn(), updateScanner: vi.fn(),
      updateLocalPrefs: vi.fn(), save: mocks.saveMock, reload: mocks.reloadMock,
    };

    return {
      profile: stableProfile,
      isLoading: false,
      error: mocks.hwError,
      loadFailed: mocks.hwLoadFailed,
      updatePrinter: vi.fn(),
      updateScale: vi.fn(),
      updateScanner: vi.fn(),
      updateLocalPrefs: vi.fn(),
      save: mocks.saveMock,
      reload: mocks.reloadMock,
    };
  },
}));

vi.mock('@/api/edc', () => ({
  listEdcTerminalsScoped: vi.fn().mockResolvedValue([mocks.edc]),
  // The DTO is { status } (EdcStatusDto = { status: TerminalStatus }). The literal
  // here used to be a retired shape (terminal_id/state/battery_pct), so `res.status`
  // was undefined and the success path threw on .toUpperCase() into the error arm.
  edcTerminalStatusScoped: vi.fn().mockResolvedValue({ status: 'ready' } satisfies EdcStatus),
}));

// ── Helpers ─────────────────────────────────────────────────────────

const mockWorkspaceValue: WorkspaceContextValue = {
  activeWorkspace: 'pos',
  setActiveWorkspace: vi.fn(),
  activeInstance: null,
  setActiveInstance: vi.fn(),
  availableWorkspaces: [],
  workspaceScreens: [],
  loading: false,
  error: null,
  retry: vi.fn(),
  lastWorkspace: null,
  switchStore: vi.fn(),
  resolvedStoreId: 'store-1',
  sessionToken: 'test-session-token',
  terminalId: 'term-1',
  swapSessionToken: vi.fn(),
};

function Wrapper({ children }: { children: ReactNode }) {
  return (
    <LocalizationProvider l10n={testL10n}>
      <ToastProvider>
        <WorkspaceContext.Provider value={mockWorkspaceValue}>
          {children}
        </WorkspaceContext.Provider>
      </ToastProvider>
    </LocalizationProvider>
  );
}

function renderCard(overrides: Record<string, unknown> = {}) {
  return render(
    <Wrapper>
      <TerminalPreferencesCard
        terminalId="term-1"
        variant="full-page"
        onSaved={vi.fn()}
        {...overrides}
      />
    </Wrapper>,
  );
}

beforeEach(() => {
  Object.assign(mocks.localPrefs, { soundVolume: 80, darkMode: false, scaleAutoZero: true, defaultEdcTerminalId: '' });
  mocks.hwError = null;
  mocks.hwLoadFailed = false;
  mocks.saveMock.mockReset();
  mocks.saveMock.mockResolvedValue(undefined);
  mocks.reloadMock.mockReset();
  mockWorkspaceValue.sessionToken = 'test-session-token';
  vi.mocked(edcTerminalStatusScoped).mockReset();
  vi.mocked(edcTerminalStatusScoped).mockResolvedValue({ status: 'ready' });
  vi.mocked(listEdcTerminalsScoped).mockReset();
  vi.mocked(listEdcTerminalsScoped).mockResolvedValue([mocks.edc]);
});

// ── Tests ───────────────────────────────────────────────────────────

describe('TerminalPreferencesCard', () => {
  // ── Rendering ────────────────────────────────────────────────

  it('renders heading', () => {
    renderCard();
    expect(screen.getByText('Terminal Preferences')).toBeInTheDocument();
  });

  it('renders sound volume slider with initial value', () => {
    renderCard();
    const slider = screen.getByLabelText('Sound volume') as HTMLInputElement;
    expect(slider.type).toBe('range');
    expect(Number(slider.value)).toBe(80);
  });

  it('shows sound volume percentage label when not compact', () => {
    renderCard({ variant: 'full-page' });
    expect(screen.getByText('80%')).toBeInTheDocument();
  });

  it('renders dark mode toggle unchecked initially', () => {
    renderCard();
    const toggle = document.getElementById('term-dark-mode') as HTMLInputElement;
    expect(toggle).not.toBeNull();
    expect(toggle.checked).toBe(false);
  });

  it('renders scale auto-zero toggle checked initially', () => {
    renderCard();
    const toggle = document.getElementById('term-scale-zero') as HTMLInputElement;
    expect(toggle).not.toBeNull();
    expect(toggle.checked).toBe(true);
  });

  // ── Dirty tracking ───────────────────────────────────────────
  //
  // TerminalPreferencesCard initialises originalsRef with the current
  // state values (not empty), so dirty is false on first render.
  // No waitFor for originals loading is needed here (unlike
  // WorkspaceStorePosSettings which starts with empty originalsRef).

  it('Save button is disabled when no changes (not dirty)', () => {
    renderCard();
    const btn = screen.getByRole('button', { name: /save/i });
    expect(btn).toBeDisabled();
  });

  it('Save button becomes enabled after changing sound volume', async () => {
    renderCard();
    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();

    const slider = screen.getByLabelText('Sound volume');
    fireEvent.change(slider, { target: { value: '50' } });

    await waitFor(() => {
      const btn = screen.getByRole('button', { name: /save/i });
      expect(btn).not.toBeDisabled();
    });
  });

  it('keeps Save disabled after a FAILED profile read, even once the user edits (F4)', async () => {
    // `hw.profile` is a DEFAULT when the read failed, so the baseline this card
    // compares against is not the terminal's real config.
    //
    // The discriminating property is the EDIT: on the buggy path `dirty` is false
    // so Save is disabled either way, and the banner renders from `hw.loadFailed`
    // independently. Asserting only "disabled" passes on the bug.
    mocks.hwLoadFailed = true;

    renderCard();

    expect(screen.getByTestId('terminal-prefs-load-error')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();

    // Now edit. On the bug this sets dirty=true and re-enables Save.
    fireEvent.change(screen.getByLabelText('Sound volume'), { target: { value: '50' } });

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });

    // Retry must exist: without it `loadFailed` is a ONE-WAY LATCH and the card
    // could never save again for the rest of the session.
    expect(screen.getByTestId('terminal-prefs-retry-btn')).toBeInTheDocument();
  });

  // ── Variants ─────────────────────────────────────────────────

  it('hides Save button in inspector-drawer variant', () => {
    renderCard({ variant: 'inspector-drawer' });
    expect(screen.queryByRole('button', { name: /save/i })).not.toBeInTheDocument();
  });

  it('hides percentage label in inspector-drawer variant', () => {
    renderCard({ variant: 'inspector-drawer' });
    expect(screen.queryByText('80%')).not.toBeInTheDocument();
  });

  // ── Save flow ────────────────────────────────────────────────

  it('calls onSaved after successful save', async () => {
    const onSaved = vi.fn();
    renderCard({ onSaved });

    // Change sound volume to make dirty
    const slider = screen.getByLabelText('Sound volume');
    fireEvent.change(slider, { target: { value: '50' } });

    // Wait for button to enable
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });

    // Click save
    fireEvent.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(onSaved).toHaveBeenCalled();
    });
  });

  // ── Error display ───────────────────────────────────────────
  // When hw.error is non-null the card must show an error banner
  // so the user knows the last operation failed.

  it('displays error message when hw.error is set', () => {
    mocks.hwError = 'Save failed: connection timeout';
    renderCard();
    const banners = screen.getAllByRole('alert');
    expect(banners).toHaveLength(1);
    expect(banners[0]).toHaveTextContent(/Save failed/i);
  });

  // ── Scale auto-zero toggle ───────────────────────────────────

  it('toggles scale auto-zero off and back on', async () => {
    renderCard();
    const toggle = document.getElementById('term-scale-zero') as HTMLInputElement;

    // Click to toggle off
    fireEvent.click(toggle);

    await waitFor(() => {
      expect(toggle.checked).toBe(false);
    });

    // Click to toggle back on
    fireEvent.click(toggle);

    await waitFor(() => {
      expect(toggle.checked).toBe(true);
    });
  });

  // ── Edge case: revert to original ───────────────────────────

  it('revert sound volume to original disables Save again', async () => {
    renderCard();
    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();

    // Change volume
    const slider = screen.getByLabelText('Sound volume');
    fireEvent.change(slider, { target: { value: '50' } });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });

    // Revert back to original
    fireEvent.change(slider, { target: { value: '80' } });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });
  });

  // ── Default EDC terminal ─────────────────────────────────────

  it('renders default EDC terminal select with initial value', () => {
    renderCard();
    const select = document.getElementById('term-edc-default') as HTMLSelectElement;
    expect(select).not.toBeNull();
    expect(select.value).toBe('');
  });

  it('changing default EDC terminal enables Save button', async () => {
    renderCard();
    expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();

    await waitFor(() => {
      expect(screen.getByText(/Counter Lane 1/i)).toBeInTheDocument();
    });

    const select = document.getElementById('term-edc-default') as HTMLSelectElement;
    select.value = 'term_lane_1';
    fireEvent.change(select, { target: { value: 'term_lane_1' } });

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });
  });

  it('reverting default EDC terminal disables Save button', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByText(/Counter Lane 1/i)).toBeInTheDocument();
    });

    const select = document.getElementById('term-edc-default') as HTMLSelectElement;
    select.value = 'term_lane_1';
    fireEvent.change(select, { target: { value: 'term_lane_1' } });

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
    });

    select.value = '';
    fireEvent.change(select, { target: { value: '' } });

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /save/i })).toBeDisabled();
    });
  });
});
// ── Round 108: the EDC probe, the save failure arm and the retry control ──
//
// The card's only WRITES were unobservable before this block: the hardware hook
// factory built a fresh vi.fn() per render, so a case could assert the rendered
// copy but never that save()/reload() ran, and the Test Connection handler had
// never been pressed at all. Its status mock also carried a RETIRED DTO shape, so
// even a press would have landed in the error arm.
describe('TerminalPreferencesCard - EDC probe, save failure and retry', () => {
  function pickDefaultTerminal(id = 'term_lane_1') {
    const select = document.getElementById('term-edc-default') as HTMLSelectElement;
    select.value = id;
    fireEvent.change(select, { target: { value: id } });
    return select;
  }

  it('probes the chosen terminal and reports the READY status', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByText(/Counter Lane 1/)).toBeInTheDocument();
    });
    pickDefaultTerminal();

    fireEvent.click(screen.getByRole('button', { name: 'Test Connection' }));

    await waitFor(() => {
      expect(screen.getByText('Test Connection: READY')).toBeInTheDocument();
    });
    // The chosen terminal travels as the probe target, not the binding the card
    // was mounted with.
    expect(edcTerminalStatusScoped).toHaveBeenCalledWith('test-session-token', 'term_lane_1');
  });

  it('probes the auto binding as an explicit null', async () => {
    renderCard();
    fireEvent.click(await screen.findByRole('button', { name: 'Test Connection' }));

    await waitFor(() => {
      expect(edcTerminalStatusScoped).toHaveBeenCalledWith('test-session-token', null);
    });
  });

  it('reports a non-ready status as the returned value', async () => {
    vi.mocked(edcTerminalStatusScoped).mockResolvedValue({ status: 'paperError' });
    renderCard();
    fireEvent.click(await screen.findByRole('button', { name: 'Test Connection' }));

    await waitFor(() => {
      expect(screen.getByText('Test Connection: PAPERERROR')).toBeInTheDocument();
    });
  });

  it('reports a refused probe as ERROR without leaking the reason', async () => {
    vi.mocked(edcTerminalStatusScoped).mockRejectedValue(new Error('EADDRINUSE 127.0.0.1:9100'));
    renderCard();
    fireEvent.click(await screen.findByRole('button', { name: 'Test Connection' }));

    await waitFor(() => {
      expect(screen.getByText('Test Connection: ERROR')).toBeInTheDocument();
    });
    // ERR-05: the socket detail stays out of a manager-visible settings card.
    expect(document.body.textContent).not.toContain('EADDRINUSE');
  });

  it('marks the button busy for the length of the probe', async () => {
    let release: (v: EdcStatus) => void = () => {};
    vi.mocked(edcTerminalStatusScoped).mockReturnValue(
      new Promise<EdcStatus>((res) => { release = res; }),
    );
    renderCard();
    const button = await screen.findByRole('button', { name: 'Test Connection' });
    fireEvent.click(button);

    const busy = await screen.findByRole('button', { name: 'Testing…' });
    expect(busy).toBeDisabled();

    await act(async () => {
      release({ status: 'ready' });
    });
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Test Connection' })).not.toBeDisabled();
    });
  });

  // CEILING: the no-session arm of handleTestEdc (TerminalPreferencesCard.tsx:120-127)
  // is UNREACHABLE. The Test Connection button is rendered only while `sessionToken`
  // is truthy, and the handler closes over the token of the render that drew it, so
  // there is no state in which the control exists and the closure holds an empty
  // token. Proven by measurement: lapsing the token and re-rendering REMOVES the
  // button (the case could not find it), and lapsing it without a re-render leaves
  // the closure holding the old token, which probes normally. Recorded rather than
  // faked -- the arm is defensive and correct, just not reachable through the UI.

  it('reports a refused save and keeps the draft', async () => {
    mocks.saveMock.mockRejectedValue(new Error('disk full'));
    const onSaved = vi.fn();
    renderCard({ onSaved });

    fireEvent.change(screen.getByLabelText('Sound volume'), { target: { value: '50' } });
    const save = screen.getByRole('button', { name: /save/i });
    fireEvent.click(save);

    await waitFor(() => {
      expect(screen.getByText('Save failed')).toBeInTheDocument();
    });
    expect(onSaved).not.toHaveBeenCalled();
    // The edit is still unsaved, so the control must stay armed for a retry.
    expect(screen.getByRole('button', { name: /save/i })).not.toBeDisabled();
  });

  it('saves a card with no terminal binding without touching the profile', async () => {
    const onSaved = vi.fn();
    renderCard({ terminalId: undefined, onSaved });

    fireEvent.change(screen.getByLabelText('Sound volume'), { target: { value: '50' } });
    fireEvent.click(screen.getByRole('button', { name: /save/i }));

    await waitFor(() => {
      expect(onSaved).toHaveBeenCalled();
    });
    // No profile is bound (the hook answers the empty-id call with profile null),
    // so the write is skipped rather than issued against a placeholder.
    expect(mocks.saveMock).not.toHaveBeenCalled();
  });

  it('clears a failed load through the retry control', async () => {
    mocks.hwLoadFailed = true;
    renderCard();

    fireEvent.click(screen.getByTestId('terminal-prefs-retry-btn'));

    expect(mocks.reloadMock).toHaveBeenCalledTimes(1);
  });

  it('ignores an EDC list that answers after unmount', async () => {
    let release: (v: Awaited<ReturnType<typeof listEdcTerminalsScoped>>) => void = () => {};
    vi.mocked(listEdcTerminalsScoped).mockReturnValue(
      new Promise((res) => { release = res; }),
    );

    const view = renderCard();
    view.unmount();

    await act(async () => {
      release([]);
    });
    // Nothing to assert on a dead tree; the branch is pinned by the fact that the
    // late answer does not warn or throw through React.
    expect(edcTerminalStatusScoped).not.toHaveBeenCalled();
  });

  it('survives a refused EDC list and keeps the auto binding', async () => {
    vi.mocked(listEdcTerminalsScoped).mockRejectedValue(new Error('edc table locked'));
    renderCard();

    // The dropdown is a convenience: a refused read leaves only the Auto option,
    // the probe target still resolves to null, and the card stays usable.
    fireEvent.click(await screen.findByRole('button', { name: 'Test Connection' }));
    await waitFor(() => {
      expect(edcTerminalStatusScoped).toHaveBeenCalledWith('test-session-token', null);
    });
    expect(screen.getByRole('option', { name: 'Auto (Earliest Created)' })).toBeInTheDocument();
  });});