import { describe, it, expect, vi, beforeAll, beforeEach, afterEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { ThemeProvider } from '@/app/ThemeProvider';
import { BrandProvider } from '@/contexts/BrandContext';
import { DevToolbar } from '@/features/design/DevToolbar';

// ── Module mocks for the spawn-memo flow ──────────────────────────

const { mockCreate, mockPublish, mockLocations } = vi.hoisted(() => ({
  mockCreate: vi.fn(),
  mockPublish: vi.fn(),
  mockLocations: vi.fn(),
}));

vi.mock('@/api/memos', () => ({
  createMemoScoped: (...args: unknown[]) => mockCreate(...args),
  publishMemoScoped: (...args: unknown[]) => mockPublish(...args),
}));

vi.mock('@/api/locations', () => ({
  listLocationsScoped: (...args: unknown[]) => mockLocations(...args),
}));

// The component reads the session from WorkspaceContext; the harness
// default (test-setup.ts) serves a non-null token. Tests that need the
// logged-out state override this with mockReturnValue.
const mockUseWorkspace = vi.hoisted(() => vi.fn());
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: (...args: unknown[]) => mockUseWorkspace(...args),
}));

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({
    l10n: {
      getString: (id: string) => {
        const map: Record<string, string> = {
          'developer-tools-aria': 'Developer tools',
          'theme-selector-aria': 'Theme selector',
        };
        return map[id] || id;
      },
    },
  }),
  Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
  LocalizationProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
  ReactLocalization: class {},
}));

// ── Wrapper with ThemeProvider ─────────────────────────────────────

function renderToolbar() {
  return render(
    <BrandProvider>
      <ThemeProvider>
        <DevToolbar />
      </ThemeProvider>
    </BrandProvider>,
  );
}

// If the test file's matchMedia mock hasn't been set up globally, provide one.
function mockMatchMedia() {
  if (typeof window.matchMedia !== 'function') {
    Object.defineProperty(window, 'matchMedia', {
      writable: true,
      value: vi.fn().mockImplementation((query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addListener: vi.fn(),
        removeListener: vi.fn(),
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        dispatchEvent: vi.fn(),
      })),
    });
  }
}

// ── Tests ──────────────────────────────────────────────────────────

describe('DevToolbar', () => {
  beforeAll(() => {
    mockMatchMedia();
    // Suppress "Test <name> is not wrapped in act" warnings
    vi.spyOn(console, 'error').mockImplementation(() => {});
  });

  beforeEach(() => {
    vi.clearAllMocks();
    mockUseWorkspace.mockReturnValue({ sessionToken: 'tok' });
    mockCreate.mockResolvedValue({ id: 'memo-1' });
    mockPublish.mockResolvedValue({ id: 'memo-1' });
    mockLocations.mockResolvedValue([{ id: 'loc-1', name: 'Main' }]);
  });

  it('renders without crashing', () => {
    const { container } = renderToolbar();
    expect(container.querySelector('.dev-toolbar')).not.toBeNull();
  });

  it('renders two theme buttons', () => {
    renderToolbar();
    expect(screen.getByLabelText('Light theme')).toBeInTheDocument();
    expect(screen.getByLabelText('Dark theme')).toBeInTheDocument();
  });

  it('renders the active theme badge', () => {
    renderToolbar();
    const badge = document.querySelector('.dev-toolbar-badge');
    expect(badge).not.toBeNull();
    expect(badge?.textContent).toMatch(/light|dark/i);
  });

  it('switches theme when a theme button is clicked', () => {
    renderToolbar();
    const lightBtn = screen.getByLabelText('Light theme');
    fireEvent.click(lightBtn);
    expect(lightBtn).toHaveAttribute('aria-checked', 'true');
  });

  it('shows colour swatches matching the current theme', () => {
    renderToolbar();
    const swatches = document.querySelectorAll('.dev-toolbar-swatch');
    expect(swatches.length).toBeGreaterThanOrEqual(1);
  });

  it('renders with correct ARIA role and label', () => {
    renderToolbar();
    expect(screen.getByRole('toolbar', { name: /developer tools/i })).toBeInTheDocument();
  });

  it('allows switching between themes and back', () => {
    renderToolbar();
    const lightBtn = screen.getByLabelText('Light theme');
    const darkBtn = screen.getByLabelText('Dark theme');

    fireEvent.click(lightBtn);
    expect(lightBtn).toHaveAttribute('aria-checked', 'true');

    fireEvent.click(darkBtn);
    expect(darkBtn).toHaveAttribute('aria-checked', 'true');
    expect(lightBtn).not.toHaveAttribute('aria-checked', 'true');
  });

  // ── Spawn memo ─────────────────────────────────────────────────

  it('renders the spawn-memo buttons enabled with a session', () => {
    renderToolbar();
    expect(screen.getByRole('button', { name: /spawn an organization memo/i })).toBeEnabled();
    expect(screen.getByRole('button', { name: /spawn a location memo/i })).toBeEnabled();
  });

  it('spawn buttons are disabled without a session', () => {
    mockUseWorkspace.mockReturnValue({ sessionToken: null });
    renderToolbar();
    expect(screen.getByRole('button', { name: /spawn an organization memo/i })).toBeDisabled();
    expect(screen.getByRole('button', { name: /spawn a location memo/i })).toBeDisabled();
  });

  it('spawning an Organization memo drafts, publishes, and refreshes the banners', async () => {
    const refreshHandler = vi.fn();
    window.addEventListener('memos:refresh', refreshHandler);
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));

    await waitFor(() => expect(mockPublish).toHaveBeenCalledWith('tok', 'memo-1'));
    expect(mockCreate).toHaveBeenCalledWith('tok', expect.objectContaining({
      locationIds: [],
      title: expect.stringContaining('Organization'),
      duration: '12h',
    }));
    await waitFor(() => expect(refreshHandler).toHaveBeenCalled());
    window.removeEventListener('memos:refresh', refreshHandler);
  });

  it('spawning a Location memo targets the first served location', async () => {
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn a location memo/i }));

    await waitFor(() => expect(mockPublish).toHaveBeenCalled());
    expect(mockLocations).toHaveBeenCalledWith('tok');
    expect(mockCreate).toHaveBeenCalledWith('tok', expect.objectContaining({
      locationIds: ['loc-1'],
      title: expect.stringContaining('Location'),
    }));
  });

  it('spawned durations cycle the display-duration ladder', async () => {
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));
    await waitFor(() => expect(mockCreate).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));
    await waitFor(() => expect(mockCreate).toHaveBeenCalledTimes(2));

    // The index is module-level state, so the absolute values depend on how
    // many prior tests in this file spawned — assert the CONTRACT instead:
    // consecutive spawns advance one step through the ladder (wrapping).
    const ladder = ['12h', '24h', '3d', '7d', '30d'];
    const durations = mockCreate.mock.calls.map(
      (call) => (call[1] as { duration: string }).duration,
    );
    const firstIdx = ladder.indexOf(durations[0]!);
    expect(durations[1]).toBe(ladder[(firstIdx + 1) % ladder.length]);
  });

  // ── Memo fixtures ──────────────────────────────────────────────
  // Every spawn must carry the NEXT fixture, so repeated clicks walk all eight
  // (line count × tail) shapes on either scope. The rendered line counts are
  // measured in a real layout engine and cannot be asserted here (jsdom has no
  // layout) — see the band table above MEMO_FIXTURES in DevToolbar.tsx.

  it('exposes the eight fixture shapes in the owner-stated order', async () => {
    const { MEMO_FIXTURES } = await import('@/features/design/DevToolbar');
    expect(MEMO_FIXTURES.map((f) => `${f.lines}L ${f.tail}`)).toEqual([
      '1L short',
      '1L long',
      '2L short',
      '2L long',
      '3L short',
      '3L long',
      '6L short',
      '6L long',
    ]);
    for (const f of MEMO_FIXTURES) expect(f.body.trim().length).toBeGreaterThan(0);
  });

  it('sends the fixture body verbatim and names the fixture in the title', async () => {
    const { MEMO_FIXTURES } = await import('@/features/design/DevToolbar');
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));
    await waitFor(() => expect(mockCreate).toHaveBeenCalledTimes(1));

    const args = mockCreate.mock.calls[0]![1] as { title: string; body: string };
    const idx = MEMO_FIXTURES.findIndex((f) => f.body === args.body);
    expect(idx).toBeGreaterThanOrEqual(0);
    expect(args.title).toContain(`${MEMO_FIXTURES[idx]!.lines}L ${MEMO_FIXTURES[idx]!.tail}`);
    // The duration must NOT ride along in the body: it would break the
    // measured line count of every fixture.
    expect(args.body).not.toMatch(/Duration:/);
  });

  it('advances to the next fixture on every spawn, wrapping at the end', async () => {
    const { MEMO_FIXTURES } = await import('@/features/design/DevToolbar');
    renderToolbar();

    for (let i = 0; i < 3; i++) {
      fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));
      await waitFor(() => expect(mockCreate).toHaveBeenCalledTimes(i + 1));
    }

    const idxs = mockCreate.mock.calls.map((call) =>
      MEMO_FIXTURES.findIndex((f) => f.body === (call[1] as { body: string }).body),
    );
    expect(idxs.every((i) => i >= 0)).toBe(true);
    for (let i = 1; i < idxs.length; i++) {
      expect(idxs[i]).toBe((idxs[i - 1]! + 1) % MEMO_FIXTURES.length);
    }
  });

  it('a failed spawn is logged and never reaches publish', async () => {
    mockCreate.mockRejectedValue(new Error('backend down'));
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));

    await waitFor(() => expect(mockCreate).toHaveBeenCalled());
    expect(mockPublish).not.toHaveBeenCalled();
    const { getDevLog } = await import('@/utils/devLog');
    await waitFor(() =>
      expect(getDevLog().some((entry) => entry.source === 'dev-toolbar' && entry.level === 'error')).toBe(true),
    );
  });

  // ── Spawn outcome reporting ────────────────────────────────────
  // A silent spawn is indistinguishable from a dead button, which is how a
  // refused Location Memo publish read as "the button does not work".

  it('reports a refused publish as the backend message, not "[object Object]"', async () => {
    // Tauri rejects with the typed AppError OBJECT, never an Error instance.
    mockPublish.mockRejectedValue({
      kind: 'invalid',
      message: 'no terminal is registered to receive this memo',
    });
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn a location memo/i }));

    const status = await screen.findByRole('status');
    expect(status.textContent).toContain('no terminal is registered to receive this memo');
    expect(status.textContent).not.toContain('[object Object]');
    expect(status.className).toContain('dev-toolbar-status--error');
  });

  it('reports a published Location memo with its target location', async () => {
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn a location memo/i }));

    const status = await screen.findByRole('status');
    await waitFor(() => expect(status.textContent).toMatch(/Location memo .*published to loc-1/));
    expect(status.className).toContain('dev-toolbar-status--ok');
  });

  it('reports an empty location list instead of returning silently', async () => {
    mockLocations.mockResolvedValue([]);
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn a location memo/i }));

    const status = await screen.findByRole('status');
    expect(status.textContent).toMatch(/no locations exist/i);
    expect(mockCreate).not.toHaveBeenCalled();
  });

  // ── Drag position persistence ────────────────────────────────
  // The saved position must never remount the toolbar off-screen: it is
  // clamped into the CURRENT viewport (48px kept visible), so a stale
  // position from a larger window still comes back. Key mirrors
  // STORAGE_POS in DevToolbar.tsx.
  describe('drag position persistence', () => {
    const STORAGE_POS = 'kasirmu-dev-toolbar-pos';

    afterEach(() => {
      localStorage.removeItem(STORAGE_POS);
    });

    it('clamps a restored off-screen position back into the viewport', () => {
      localStorage.setItem(STORAGE_POS, JSON.stringify({ x: 5000, y: 5000 }));
      renderToolbar();
      const toolbar = document.querySelector('.dev-toolbar') as HTMLElement;
      expect(toolbar.style.left).toBe(`${window.innerWidth - 48}px`);
      expect(toolbar.style.top).toBe(`${window.innerHeight - 48}px`);
    });

    it('keeps an in-viewport stored position untouched', () => {
      localStorage.setItem(STORAGE_POS, JSON.stringify({ x: 100, y: 120 }));
      renderToolbar();
      const toolbar = document.querySelector('.dev-toolbar') as HTMLElement;
      expect(toolbar.style.left).toBe('100px');
      expect(toolbar.style.top).toBe('120px');
    });

    it('falls back to bottom-right on a corrupt stored position', () => {
      localStorage.setItem(STORAGE_POS, JSON.stringify({ x: 'way-off', y: null }));
      renderToolbar();
      const toolbar = document.querySelector('.dev-toolbar') as HTMLElement;
      // No inline left/top — the CSS default (bottom-right) applies.
      expect(toolbar.style.left).toBe('');
      expect(toolbar.style.top).toBe('');
    });
  });
});

// ── The tablet shell, for the refusal arm ─────────────────────────
// DevToolbar is the one module in this suite that reads shellKind, so the
// mock is local to this file; hoisted so the factory can see the box.
const shellBox = vi.hoisted(() => ({ tablet: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shellBox.tablet,
}));

/**
 * The drag gesture, the tier switch, the app-lock event and the four shapes a
 * rejected spawn can arrive in.
 *
 * The cases above exercise the toolbar's DATA paths and its restored
 * positions; the pointer gesture itself and the shell-dependent refusal had
 * never run, and `describeSpawnError` was only ever fed one of its four
 * shapes.
 */
describe('DevToolbar — dragging, the tier switch and the refusal shapes', () => {
  const STORAGE_POS = 'kasirmu-dev-toolbar-pos';

  afterEach(async () => {
    shellBox.tablet = false;
    localStorage.removeItem(STORAGE_POS);
    const { resetMockTier } = await import('@/dev-mock/core/mockTier');
    resetMockTier();
  });

  it('drags the toolbar and settles where the pointer left it', () => {
    localStorage.setItem(STORAGE_POS, JSON.stringify({ x: 100, y: 120 }));
    renderToolbar();
    const toolbar = document.querySelector('.dev-toolbar') as HTMLElement;
    // The grab handle is the header strip, not the whole panel: the body holds
    // the theme/tier buttons and a drag started on a button must stay a click.
    const handle = document.querySelector('.dev-toolbar-header') as HTMLElement;

    fireEvent.mouseDown(handle, { clientX: 110, clientY: 130 });
    // The body is held in a grabbing state for the whole gesture so the text
    // underneath cannot be selected mid-drag.
    expect(document.body.style.cursor).toBe('grabbing');
    expect(document.body.style.userSelect).toBe('none');

    fireEvent.mouseMove(document, { clientX: 140, clientY: 160 });
    expect(toolbar.style.left).toBe('130px');
    expect(toolbar.style.top).toBe('150px');

    fireEvent.mouseUp(document);
    expect(document.body.style.cursor).toBe('');
    expect(document.body.style.userSelect).toBe('');
    expect(JSON.parse(localStorage.getItem(STORAGE_POS) as string)).toEqual({ x: 130, y: 150 });
  });

  it('ignores a move and a release with no drag in progress', () => {
    localStorage.setItem(STORAGE_POS, JSON.stringify({ x: 100, y: 120 }));
    renderToolbar();
    const toolbar = document.querySelector('.dev-toolbar') as HTMLElement;

    // Both document listeners are mounted from the first render, so a stray
    // pointer event must not move the toolbar nobody grabbed.
    fireEvent.mouseMove(document, { clientX: 500, clientY: 500 });
    expect(toolbar.style.left).toBe('100px');
    expect(toolbar.style.top).toBe('120px');
    fireEvent.mouseUp(document);
    expect(document.body.style.cursor).toBe('');
  });

  it('refuses the memo spawn on the tablet shell with its own status line', async () => {
    shellBox.tablet = true;
    renderToolbar();

    fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));

    // The tablet registers neither memo command, so the honest answer is the
    // toolbar's own line — not 'command not found' rendered as if the app broke.
    const status = await screen.findByRole('status');
    expect(status.textContent).toContain('memo authoring is not registered on the tablet shell');
    expect(status.className).toContain('dev-toolbar-status--error');
    expect(mockCreate).not.toHaveBeenCalled();
    expect(mockPublish).not.toHaveBeenCalled();
  });

  it('switches the served mock tier and marks the new radio', async () => {
    renderToolbar();
    const pro = screen.getByRole('radio', { name: 'Pro tier' });
    fireEvent.click(pro);

    expect(pro).toHaveAttribute('aria-checked', 'true');
    const { getMockTier } = await import('@/dev-mock/core/mockTier');
    expect(getMockTier()).toBe('pro');
  });

  it('asks the shell to lock through its own event', () => {
    const lock = vi.fn();
    window.addEventListener('app:lock', lock);
    try {
      renderToolbar();
      fireEvent.click(screen.getByRole('button', { name: 'Lock' }));
      expect(lock).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener('app:lock', lock);
    }
  });

  describe('spawn error shapes', () => {
    const spawnOrg = () => {
      renderToolbar();
      fireEvent.click(screen.getByRole('button', { name: /spawn an organization memo/i }));
    };

    it('keeps the typed subKind in front of the message', async () => {
      mockPublish.mockRejectedValue({ kind: 'invalid', subKind: 'refused', message: 'typed boom' });
      spawnOrg();
      const status = await screen.findByRole('status');
      expect(status.textContent).toContain('refused: typed boom');
    });

    it('falls back to the typed kind when the AppError carries no message', async () => {
      mockPublish.mockRejectedValue({ kind: 'conflict' });
      spawnOrg();
      const status = await screen.findByRole('status');
      expect(status.textContent).toContain('conflict');
      expect(status.textContent).not.toContain('[object Object]');
    });

    it('uses an Error message verbatim', async () => {
      mockPublish.mockRejectedValue(new Error('plain boom'));
      spawnOrg();
      const status = await screen.findByRole('status');
      expect(status.textContent).toContain('plain boom');
    });

    it('stringifies a rejection that is neither typed nor an Error', async () => {
      mockPublish.mockRejectedValue('raw rejection text');
      spawnOrg();
      const status = await screen.findByRole('status');
      expect(status.textContent).toContain('raw rejection text');
    });
  });
});

/*
 * Coverage ceiling, measured (DevToolbar.tsx, 113/114 statements, 50/52
 * branches over this suite):
 *
 *   :292 `if (!sessionToken || spawning) return;` repeats the button's own
 *        `disabled={!sessionToken || spawning}` (DevToolbar.tsx:434-441), so the
 *        exact state that would take the early return is the state in which no
 *        click event fires.
 *   :428 `currentTheme?.label ?? theme` — THEMES (DevToolbar.tsx:72-75) carries
 *        both members of the Theme union, so find() always resolves and the
 *        nullish arm exists only for a theme key the union does not have.
 */
