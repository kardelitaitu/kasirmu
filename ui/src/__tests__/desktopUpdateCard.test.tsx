// ── DesktopUpdateCard tests ────────────────────────────────────────
//
// The desktop settings page had NO updater surface: SystemDiagnosticsScreen
// mounted the Android-only card behind isTabletShell(), so on Windows, macOS and
// Linux the diagnostics page said nothing about updates at all.
//
// What these cases actually protect:
//
//   1. The card is a VIEW over the shared probe, not a second probe. A card that
//      called updater.check() would double the plugin's per-endpoint error noise
//      and could disagree with the banner about whether an update exists.
//   2. The manifest floor is a REFUSAL on the desktop, not a warning: the plugin
//      would otherwise install a build the manifest says is too old.
//   3. The install goes through useUpdaterInstall, which is where the backup and
//      the rollback marker live. A local copy of that flow is how the banner and
//      Settings would drift apart.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { DesktopUpdateCard } from '@/features/settings/screens/DesktopUpdateCard';
import { resetUpdaterInstall } from '@/hooks/useUpdaterInstall';
import { useWorkspace } from '@/contexts/WorkspaceContext';

const mocks = vi.hoisted(() => ({
  version: {
    state: 'latest' as 'checking' | 'latest' | 'update' | 'unknown',
    currentVersion: '0.0.41',
    buildId: 'test-build',
    availableVersion: null as string | null,
    instance: null as {
      body?: string | undefined;
      rawJson?: Record<string, unknown>;
      downloadAndInstall: (cb?: (e: unknown) => void) => Promise<void>;
    } | null,
  },
}));

vi.mock('@/hooks/useVersionStatus', () => ({
  useVersionStatus: () => ({
    state: mocks.version.state,
    currentVersion: mocks.version.currentVersion,
    buildId: mocks.version.buildId,
    availableVersion: mocks.version.availableVersion,
    instance: mocks.version.instance,
  }),
  resetVersionStatus: vi.fn(),
}));

const mockCreateBackup = vi.hoisted(() => vi.fn(() => Promise.resolve({ path: '/tmp/backup.db' })));
vi.mock('@/api/data', () => ({ createBackup: mockCreateBackup }));

const openExternal = vi.hoisted(() => vi.fn((_url: string) => Promise.resolve()));
vi.mock('@/api/browser', () => ({
  WEBSITE_ORIGIN: 'https://example.test',
  openExternalUrl: openExternal,
}));

const FTL = [
  'settings-desktop-updater-title = Application Updates',
  'settings-desktop-updater-subtitle = Check whether this build is current.',
  'settings-desktop-updater-current-version = Current version: { $version }',
  'settings-desktop-updater-available-version = Available: v{ $version }',
  'settings-desktop-updater-below-minimum = This release requires v{ $minimum } or newer.',
  'settings-desktop-updater-checking = Checking for updates…',
  'settings-desktop-updater-up-to-date = This build is the latest release.',
  'settings-desktop-updater-unknown = Could not reach the update server.',
  'settings-desktop-updater-installed = The update is installed. Close and reopen the app.',
  'settings-desktop-updater-check-again = Check again',
  'settings-desktop-updater-install = Install update',
  'settings-desktop-updater-installing = Installing…',
  'settings-desktop-updater-downloading = Downloading… { $percent }%',
  'settings-desktop-updater-backing-up = Backing up…',
  'settings-desktop-updater-retry = Try again',
  'settings-desktop-updater-error = The update did not install: { $error }',
  'settings-desktop-updater-download-website = Open the download page',
].join('\n');

function wrapper({ children }: { children: React.ReactNode }) {
  const bundle = new FluentBundle('en');
  bundle.addResource(new FluentResource(FTL));
  return <LocalizationProvider l10n={new ReactLocalization([bundle])}>{children}</LocalizationProvider>;
}

/** Strip the bidi isolation marks Fluent wraps around variables. */
function readable(text: string | null | undefined): string {
  return (text ?? '').replace(/[\u2066-\u2069]/g, '');
}

function setUpdate(options: { rawJson?: Record<string, unknown>; version?: string } = {}) {
  mocks.version.state = 'update';
  mocks.version.availableVersion = options.version ?? '9.9.9';
  mocks.version.instance = {
    rawJson: options.rawJson ?? { version: options.version ?? '9.9.9' },
    downloadAndInstall: vi.fn(() => Promise.resolve()),
  };
}

describe('DesktopUpdateCard', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // BR-S1: pre-update backup is session-gated.
    vi.mocked(useWorkspace).mockReturnValue({ sessionToken: 'test-token' } as ReturnType<typeof useWorkspace>);
    mockCreateBackup.mockResolvedValue({ path: '/tmp/backup.db' });
    // The install state is a module singleton (shared by every surface), so
    // a settled `installed` from one case would be the next case's starting
    // render — and its install button would be gone.
    resetUpdaterInstall();
    mocks.version.state = 'latest';
    mocks.version.currentVersion = '0.0.41';
    mocks.version.availableVersion = null;
    mocks.version.instance = null;
  });

  it('refuses to call an unanswered check up to date', () => {
    // 'latest' is the plugin's ANSWER (check() returned null). A check that
    // never answered is a different fact, and this card used to merge the two:
    // a build with a 404ing endpoint read 'This build is the latest release.'
    mocks.version.state = 'unknown';
    render(<DesktopUpdateCard />, { wrapper });

    expect(screen.getByText(/Could not reach the update server/)).toBeInTheDocument();
    expect(screen.queryByText(/latest release/)).toBeNull();
    // Still actionable: the operator's next move is to ask again.
    expect(screen.getByTestId('desktop-updater-recheck-btn')).toBeInTheDocument();
  });

  it('reports the latest state without offering an install', () => {
    render(<DesktopUpdateCard />, { wrapper });
    expect(screen.getByText(/latest release/)).toBeInTheDocument();
    expect(screen.queryByTestId('desktop-updater-install-btn')).toBeNull();
  });

  it('renders the current version once, with the build stamp, and not a doubled v prefix', () => {
    // formatDisplayVersion returns 'v0.0.41 · test-build', so the FTL message must
    // not carry its own 'v' before the variable. It did: the badge read
    // 'Current version: vv0.0.41 · test-build'. The available-version key still
    // owns its 'v' because availableVersion is a bare '9.9.9' -- different input,
    // different message, so this pins the current-version line alone.
    render(<DesktopUpdateCard />, { wrapper });
    const card = screen.getByTestId('desktop-update-card');
    expect(readable(card.textContent)).toContain('Current version: v0.0.41 · test-build');
    expect(readable(card.textContent)).not.toMatch(/vv\d/);
  });

  it('offers the install when the shared probe found an update', () => {
    setUpdate();
    render(<DesktopUpdateCard />, { wrapper });
    const btn = screen.getByTestId('desktop-updater-install-btn');
    expect(readable(btn.textContent)).toBe('Install update');
  });

  it('REFUSES to install below the manifest floor and says why', () => {
    // A refusal, not a warning: on the desktop the plugin would install this,
    // and the floor is the manifest telling us the result could not run.
    setUpdate({ rawJson: { version: '9.9.9', min_version: '1.0.0' } });
    render(<DesktopUpdateCard />, { wrapper });
    expect(readable(screen.getByRole('alert').textContent)).toContain('requires v1.0.0 or newer');
    expect(screen.queryByTestId('desktop-updater-install-btn')).toBeNull();
  });

  it('sends a blocked build to the website instead of leaving it with no control', async () => {
    // The blocked copy TELLS the operator to download from the website. Before
    // this, the branch rendered no button at all: the `!blocked` guard hid the
    // whole action row, so the one instruction on screen had no affordance.
    const user = userEvent.setup();
    setUpdate({ rawJson: { version: '9.9.9', min_version: '1.0.0' } });
    render(<DesktopUpdateCard />, { wrapper });

    await user.click(screen.getByTestId('desktop-updater-download-website-btn'));

    expect(openExternal.mock.calls[0]?.[0]).toMatch(
      /^https:\/\/example\.test\/[a-z]{2}\/download\/$/,
    );
  });

  it('still lets a blocked build re-check, because the floor can be raised', async () => {
    const user = userEvent.setup();
    setUpdate({ rawJson: { version: '9.9.9', min_version: '1.0.0' } });
    render(<DesktopUpdateCard />, { wrapper });

    await user.click(screen.getByTestId('desktop-updater-recheck-btn'));

    const { resetVersionStatus } = await import('@/hooks/useVersionStatus');
    expect(resetVersionStatus).toHaveBeenCalledTimes(1);
  });

  it('does not refuse an install on a version it could not read', () => {
    // Same sentinel as the banner: '0.0.0' is what the probe reports before
    // getVersion() answers, and `!!'0.0.0'` is true — so the refusal box appeared
    // for a floor that was never compared against a measured version, and the
    // install button vanished with it.
    mocks.version.currentVersion = '0.0.0';
    setUpdate({ rawJson: { version: '9.9.9', min_version: '1.0.0' } });
    render(<DesktopUpdateCard />, { wrapper });

    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.getByTestId('desktop-updater-install-btn')).toBeInTheDocument();
  });

  it('installs above the floor', () => {
    setUpdate({ rawJson: { version: '9.9.9', min_version: '0.0.1' } });
    render(<DesktopUpdateCard />, { wrapper });
    expect(screen.getByTestId('desktop-updater-install-btn')).toBeInTheDocument();
  });

  it('backs up the database before handing off to the installer', async () => {
    // The ORDER is the safety property: a backup that runs after the handoff
    // may never run at all, because downloadAndInstall restarts the app.
    const { createBackup } = await import('@/api/data');
    const user = userEvent.setup();
    setUpdate();
    const downloadAndInstall = vi.fn(() => Promise.resolve());
    mocks.version.instance = { rawJson: { version: '9.9.9' }, downloadAndInstall };

    render(<DesktopUpdateCard />, { wrapper });
    await user.click(screen.getByTestId('desktop-updater-install-btn'));

    await waitFor(() => expect(downloadAndInstall).toHaveBeenCalledTimes(1));
    expect(createBackup).toHaveBeenCalledTimes(1);
  });

  it('says the update is installed when the plugin RESOLVES without exiting', async () => {
    // macOS/Linux install in place and resolve (only Windows exits the process).
    // Before this the card snapped back to its normal row -- "latest release"-
    // style controls with a live install button for a payload already on disk,
    // and a second install would take a second backup.
    const user = userEvent.setup();
    setUpdate();
    mocks.version.instance = {
      rawJson: { version: '9.9.9' },
      downloadAndInstall: vi.fn(() => Promise.resolve()),
    };

    render(<DesktopUpdateCard />, { wrapper });
    await user.click(screen.getByTestId('desktop-updater-install-btn'));

    await waitFor(() =>
      expect(screen.getByText(/The update is installed/)).toBeInTheDocument(),
    );
    expect(screen.queryByTestId('desktop-updater-install-btn')).toBeNull();
  });

  it('installs ONCE when the button is double-tapped', async () => {
    // downloadAndInstall takes its own backup and restarts the app; a replay
    // races two installers over one download directory.
    const user = userEvent.setup();
    setUpdate();
    let release: (() => void) | undefined;
    const downloadAndInstall = vi.fn(
      () => new Promise<void>((res) => { release = res; }),
    );
    mocks.version.instance = { rawJson: { version: '9.9.9' }, downloadAndInstall };

    render(<DesktopUpdateCard />, { wrapper });
    const btn = screen.getByTestId('desktop-updater-install-btn');
    await user.click(btn);
    await user.click(btn);
    await waitFor(() => expect(downloadAndInstall).toHaveBeenCalledTimes(1));
    release?.();
  });

  it('refuses to re-check while an install holds the shared update handle', async () => {
    // A re-check calls resetVersionStatus(), which releases the shared Update
    // handle the running downloadAndInstall is holding. The re-check button is
    // disabled while installing, but the guard must also hold when the click
    // arrives through a code path that ignores the disabled attribute.
    const user = userEvent.setup();
    setUpdate();
    let release: (() => void) | undefined;
    mocks.version.instance = {
      rawJson: { version: '9.9.9' },
      downloadAndInstall: vi.fn(
        () => new Promise<void>((res) => { release = res; }),
      ),
    };
    const { resetVersionStatus } = await import('@/hooks/useVersionStatus');

    render(<DesktopUpdateCard />, { wrapper });
    await user.click(screen.getByTestId('desktop-updater-install-btn'));
    await waitFor(() =>
      expect(mocks.version.instance?.downloadAndInstall).toHaveBeenCalledTimes(1),
    );

    const recheck = screen.getByTestId('desktop-updater-recheck-btn');
    expect(recheck).toBeDisabled();
    await user.click(recheck);
    expect(resetVersionStatus).not.toHaveBeenCalled();
    release?.();
  });

  it('surfaces a failed install instead of silently keeping the button', async () => {
    const user = userEvent.setup();
    setUpdate();
    mocks.version.instance = {
      rawJson: { version: '9.9.9' },
      downloadAndInstall: vi.fn(() => Promise.reject(new Error('disk full'))),
    };

    render(<DesktopUpdateCard />, { wrapper });
    await user.click(screen.getByTestId('desktop-updater-install-btn'));

    // plainErrorMessage deliberately does NOT forward a raw Error message to the
    // user (ERR-05); it surfaces the caller's fallback copy instead.
    await waitFor(() => expect(readable(screen.getByRole('alert').textContent)).toContain('Update failed'));
  });
});
