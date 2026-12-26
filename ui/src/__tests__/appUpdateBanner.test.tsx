// ── app/UpdateBanner tests ────────────────────────────────────────
//
// WHY THIS FILE EXISTS, and what changed beneath it. It was written when the tree
// held TWO UpdateBanner components: a dead twin at `ui/src/components/UpdateBanner.tsx`,
// reachable only from its own test, and the shipped one at `ui/src/app/UpdateBanner.tsx`,
// imported by `AppLayout.tsx:5`. This file was added to cover the SHIPPED banner, which
// had no test at all.
//
// THE TWIN IS NOW GONE. Measured 2026-10-14 (round 152): the only `UpdateBanner` files
// in `ui/src` are `app/UpdateBanner.tsx`, `app/UpdateBanner.css` and this test. The dead
// component and its `UpdateBanner.test.tsx` were both retired, so the title above is
// stale and the file is now simply the shipped banner's suite — the reason it is named
// `app…` rather than `UpdateBanner…` is history, not a distinction still to draw.
//
// Three regressions are pinned here, all of them found by reading the shipped
// component against the manifest it actually receives:
//
// 1. `versionBlocked` was a ONE-WAY LATCH. It was set when the running build was
//    below the update's `min_version`, and never cleared — while its render branch
//    returns BEFORE the `updateAvailable` check. One probe reporting an incompatible
//    release therefore replaced the update banner for the rest of the session.
// 2. `min_version` was read out of the release BODY (the notes text), where the
//    generator never puts it. `body` is "Release v0.0.42"; the floor is a top-level
//    MANIFEST field, exposed as `Update.rawJson`. So the gate could not fire for any
//    real release — it was dead code whose ONLY green test was one feeding a shape
//    the manifest does not have.
// 3. The rollback marker was written before the install and cleared by NOTHING, so
//    the first boot after every SUCCESSFUL update said "Update may have failed".

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, render, screen, waitFor, fireEvent } from '@testing-library/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import UpdateBanner from '@/app/UpdateBanner';
import { setShellKind } from '@/utils/shellKind';
import {
  DOWNLOAD_TIMEOUT_MS,
  isUpdaterInstallRunning,
  resetUpdaterInstall,
} from '@/hooks/useUpdaterInstall';
import { useWorkspace } from '@/contexts/WorkspaceContext';

type DownloadEvent =
  | { event: 'Started'; data: { contentLength?: number } }
  | { event: 'Progress'; data: { chunkLength: number } }
  | { event: 'Finished' };

const mocks = vi.hoisted(() => ({
  version: {
    state: 'latest' as 'checking' | 'latest' | 'update' | 'unknown',
    currentVersion: '0.0.41',
    availableVersion: null as string | null,
    instance: null as {
      body?: string | undefined;
      rawJson?: Record<string, unknown>;
      downloadAndInstall: (onEvent?: (e: unknown) => void) => Promise<void>;
      close?: () => Promise<void>;
    } | null,
  },
}));

vi.mock('@/hooks/useVersionStatus', () => ({
  useVersionStatus: () => ({
    state: mocks.version.state,
    currentVersion: mocks.version.currentVersion,
    buildId: 'test-build',
    availableVersion: mocks.version.availableVersion,
    instance: mocks.version.instance,
  }),
}));

vi.mock('@/api/settings', () => ({
  getSetting: vi.fn(() => Promise.resolve(null)),
  setSetting: vi.fn(() => Promise.resolve()),
}));

const mockCreateBackup = vi.hoisted(() => vi.fn(() => Promise.resolve({ path: '/tmp/b.db' })));
vi.mock('@/api/data', () => ({ createBackup: mockCreateBackup }));

// The blocked banner's only action leaves the app, so the route is mocked: a real
// `openUrl` in jsdom is not available and the assertion is about the URL, not the OS.
const openExternal = vi.hoisted(() => vi.fn((_url: string) => Promise.resolve()));
vi.mock('@/api/browser', () => ({
  WEBSITE_ORIGIN: 'https://example.test',
  openExternalUrl: openExternal,
}));

const FTL = [
  'update-banner-title = Update available:',
  'update-banner-new-version = new version',
  'update-banner-install = Install',
  'update-banner-installing = Installing…',
  'update-banner-restart-title = Update installed:',
  'update-banner-restart-desc = Close and reopen the app to start the new version.',
  'update-banner-install-aria = Install update',
  'update-banner-installing-aria = Installing update',
  'update-banner-backing-up = Backing up',
  'update-banner-backing-up-aria = Backing up',
  'update-banner-dismiss = Dismiss',
  'update-banner-dismiss-aria = Dismiss update banner',
  'update-banner-downloading = Downloading… { $percent }%',
  'update-banner-retry = Retry update',
  'update-banner-retry-aria = Retry downloading and installing the update',
  'update-banner-version-blocked-title = Update not available:',
  'update-banner-version-blocked-desc = Your version { $current } is below minimum { $minimum }.',
  'update-banner-version-blocked-action = Download from the website',
  'update-banner-version-blocked-aria = Open the download page in your browser',
  'update-banner-rollback-title = Update may have failed:',
  'update-banner-rollback-desc = This app is running version { $current }, which is older than version { $previous }, the version that started the update.',
  'update-banner-rollback = Get the previous version',
  'update-banner-rollback-aria = Open the GitHub releases page in your browser',
].join('\n');

function wrapper({ children }: { children: React.ReactNode }) {
  const bundle = new FluentBundle('en');
  bundle.addResource(new FluentResource(FTL));
  return (
    <LocalizationProvider l10n={new ReactLocalization([bundle])}>
      {children}
    </LocalizationProvider>
  );
}

/**
 * Strip Fluent's bidi isolation marks (U+2068 / U+2069) from a rendered string.
 *
 * A message with a variable renders as `Downloading… \u206825\u2069%`, so a plain
 * `getByText('Downloading… 25%')` never matches even though the screen shows
 * exactly that. Normalising at the assertion keeps the expected text readable
 * instead of embedding invisible code points in it.
 */
function readable(text: string | null | undefined): string {
  return (text ?? '').replace(/[\u2066-\u2069]/g, '');
}

/** The banner's primary action button, normalised for assertion. */
function primaryButtonText(): string {
  return readable(document.querySelector('.update-banner-btn--primary')?.textContent);
}

/**
 * Build a probe result the way the plugin reports one: notes in `body`, the
 * manifest verbatim in `rawJson`.
 */
function setUpdate(options: {
  notes?: string;
  rawJson?: Record<string, unknown>;
  version?: string;
  downloadAndInstall?: (onEvent?: (e: DownloadEvent) => void) => Promise<void>;
  close?: () => Promise<void>;
} = {}) {
  mocks.version.state = 'update';
  mocks.version.availableVersion = options.version ?? '9.9.9';
  mocks.version.instance = {
    body: options.notes,
    rawJson: options.rawJson ?? { version: options.version ?? '9.9.9' },
    downloadAndInstall: options.downloadAndInstall ?? vi.fn(() => Promise.resolve()),
    close: options.close ?? vi.fn(() => Promise.resolve()),
  };
}

/** A manifest carrying a compatibility floor, in the generator's real shape. */
function manifestWithMinVersion(min: string) {
  return { version: '9.9.9', min_version: min, platforms: {} };
}

beforeEach(() => {
  // The shell enum is module state; a case that leaves it on 'tablet' would make
  // every later case render nothing.
  setShellKind('desktop');
  // So is the install state: it is shared with the Settings card on purpose,
  // and a settled `installed` from one case would be the next case's starting
  // render.
  resetUpdaterInstall();
  vi.mocked(useWorkspace).mockReturnValue({ sessionToken: 'test-token' } as ReturnType<typeof useWorkspace>);
    mockCreateBackup.mockResolvedValue({ path: '/tmp/b.db' });
  mocks.version.state = 'latest';
  mocks.version.currentVersion = '0.0.41';
  mocks.version.availableVersion = null;
  mocks.version.instance = null;
});

describe('app/UpdateBanner (the SHIPPED banner)', () => {
  it('renders nothing when no update is available', () => {
    render(<UpdateBanner />, { wrapper });
    expect(screen.queryByText(/Update available/i)).toBeNull();
  });

  it('stays out of the tablet shell, which has its own updater card', () => {
    // The tablet app does not register the desktop updater plugin, so this
    // banner has nothing to drive there -- and `useVersionStatus` cannot tell a
    // missing plugin from an unanswered check, so it would have offered a
    // downloadAndInstall on a null instance.
    setShellKind('tablet');
    setUpdate({ notes: 'Bug fixes' });

    const { container } = render(<UpdateBanner />, { wrapper });

    expect(screen.queryByText(/Update available/i)).toBeNull();
    expect(screen.queryByRole('button', { name: /install/i })).toBeNull();

    // Not just the update branch: the rollback and blocked branches rendered
    // there too, so the assertion is that the banner contributes nothing.
    window.localStorage.setItem('updater.previous_version', '0.0.41');
    mocks.version.currentVersion = '0.0.40';
    const view = render(<UpdateBanner />, { wrapper });
    expect(screen.queryByText(/Update may have failed/i)).toBeNull();
    view.unmount();
    expect(container.childElementCount).toBe(0);
    window.localStorage.clear();
  });

  it('renders the update banner when an update is available', async () => {
    setUpdate({ notes: 'Bug fixes' });
    render(<UpdateBanner />, { wrapper });
    await waitFor(() => expect(screen.getByText(/Update available/i)).toBeInTheDocument());
  });

  it('blocks the install when the running build is below the manifest minimum', async () => {
    // The floor is a TOP-LEVEL manifest field, which is what `rawJson` carries.
    setUpdate({ rawJson: manifestWithMinVersion('1.0.0') });
    render(<UpdateBanner />, { wrapper });

    await waitFor(() => expect(screen.getByText(/Update not available/i)).toBeInTheDocument());
    // The incompatible banner REPLACES the update banner — no install control.
    expect(screen.queryByText(/^Install$/)).toBeNull();
  });

  it('does NOT read min_version out of the release notes', async () => {
    // The dead branch, pinned. This is the shape the old code searched: the
    // floor written into `body` as JSON. The generator never emits that — `body`
    // is the notes text — so a release shaped this way must be treated as having
    // no floor at all. If this test ever goes red, someone has re-introduced the
    // notes-parsing branch and the gate is dead again for real manifests.
    setUpdate({ notes: JSON.stringify({ min_version: '1.0.0' }) });
    render(<UpdateBanner />, { wrapper });

    await waitFor(() => expect(screen.getByText(/Update available/i)).toBeInTheDocument());
    expect(screen.queryByText(/Update not available/i)).toBeNull();
  });

  it('honours a per-platform min_version, taking the LOWEST', async () => {
    // The generator's `--merge` path can put a floor under `platforms[...]`.
    // The JS Update exposes no `target`, so the banner cannot tell which entry
    // the plugin selected; the floor is the safe reading — and it is the FLOOR
    // specifically, which is what makes this test discriminating: the highest
    // value here (1.0.0) is above the running build, so a max-taking
    // implementation would render the blocked banner instead.
    setUpdate({
      rawJson: {
        version: '9.9.9',
        platforms: {
          'darwin-aarch64': { signature: 'x', url: 'https://e/x', min_version: '1.0.0' },
          'windows-x86_64': { signature: 'y', url: 'https://e/y', min_version: '0.0.1' },
        },
      },
    });
    render(<UpdateBanner />, { wrapper });

    await waitFor(() => expect(screen.getByText(/Update available/i)).toBeInTheDocument());
    expect(screen.queryByText(/Update not available/i)).toBeNull();
  });

  it('blocks when EVERY per-platform floor is above the running build', async () => {
    setUpdate({
      rawJson: {
        version: '9.9.9',
        platforms: {
          'darwin-aarch64': { signature: 'x', url: 'https://e/x', min_version: '1.0.0' },
          'windows-x86_64': { signature: 'y', url: 'https://e/y', min_version: '2.0.0' },
        },
      },
    });
    render(<UpdateBanner />, { wrapper });

    await waitFor(() => expect(screen.getByText(/Update not available/i)).toBeInTheDocument());
  });

  it('does not block a build whose version could not be read', async () => {
    // `currentVersion` is the string '0.0.0' until getVersion() answers, and the
    // inline `!!currentVersion` guard was TRUE for it — so a failed version read
    // compared as 0.0.0 against any floor, took over the screen with the
    // blocked banner, and hid the install the user could have completed.
    mocks.version.currentVersion = '0.0.0';
    setUpdate({ rawJson: manifestWithMinVersion('1.0.0') });
    render(<UpdateBanner />, { wrapper });

    await waitFor(() => expect(screen.getByText(/Update available/i)).toBeInTheDocument());
    expect(screen.queryByText(/Update not available/i)).toBeNull();
    expect(screen.getByRole('button', { name: /install|update now|download/i })).toBeInTheDocument();
  });

  it('dismisses the version-blocked banner when Dismiss is clicked', async () => {
    // The Priority-2 (version-blocked) branch returns BEFORE the `dismissed` check,
    // and did not consult it at all -- so this button set state that nothing read.
    // A control that silently does nothing is worse than no control.
    setUpdate({ rawJson: manifestWithMinVersion('1.0.0') });
    render(<UpdateBanner />, { wrapper });
    await waitFor(() => expect(screen.getByText(/Update not available/i)).toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: /dismiss/i }));

    await waitFor(() => expect(screen.queryByText(/Update not available/i)).toBeNull());
  });

  it('CLEARS the block when a later probe reports a compatible update (the latch)', async () => {
    // The regression: `versionBlocked` was set but never reset, and its render
    // branch returns before the updateAvailable check — so the blocked banner
    // outlived the condition that produced it, for the rest of the session.
    setUpdate({ rawJson: manifestWithMinVersion('1.0.0') });
    const view = render(<UpdateBanner />, { wrapper });
    await waitFor(() => expect(screen.getByText(/Update not available/i)).toBeInTheDocument());

    // The SAME running build, but the probe now reports a compatible release.
    setUpdate({ rawJson: manifestWithMinVersion('0.0.1'), version: '9.9.10' });
    view.rerender(<UpdateBanner />);

    await waitFor(() => expect(screen.getByText(/Update available/i)).toBeInTheDocument());
    expect(screen.queryByText(/Update not available/i)).toBeNull();
  });

  it('offers the website download from the blocked banner', async () => {
    // The blocked banner's own sentence says "reinstall from the website", and its
    // ONLY control was Dismiss -- so the one state where the operator must act
    // offered no route to the action. The desktop updater refuses to install below
    // the manifest floor by design, so a hand download is the only way forward.
    openExternal.mockClear();
    setUpdate({ rawJson: manifestWithMinVersion('1.0.0') });
    render(<UpdateBanner />, { wrapper });
    await waitFor(() => expect(screen.getByText(/Update not available/i)).toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: /download page/i }));

    await waitFor(() => expect(openExternal).toHaveBeenCalledTimes(1));
    // Path-prefixed locale plus the download page: the website serves /en/… and
    // /id/… only, so a bare origin would 404.
    expect(openExternal.mock.calls[0]?.[0]).toMatch(/^https:\/\/example\.test\/[a-z]{2}\/download\/$/);
  });

  it('installs ONCE when Install is double-tapped', async () => {
    // downloadAndInstall() downloads, installs AND restarts, and it is preceded by a full
    // database backup -- so a replay takes two backups and races two installers over one
    // download directory.
    let release: (() => void) | undefined;
    const downloadAndInstall = vi.fn(
      () => new Promise<void>((res) => { release = res; }),
    );
    setUpdate({ notes: 'Plain text release notes', downloadAndInstall });

    render(<UpdateBanner />, { wrapper });
    const installBtn = await screen.findByRole('button', { name: /install/i });
    await act(async () => {
      fireEvent.click(installBtn);
      fireEvent.click(installBtn);
    });

    release?.();
    await waitFor(() => expect(downloadAndInstall).toHaveBeenCalledTimes(1));
  });

  it('gives the desktop download a finite total timeout so a dead socket cannot hang the install forever', async () => {
    // Without a timeout option the plugin keeps Update.timeout = None and the
    // reqwest client has none of its own; a socket that connects and stops
    // sending leaves downloadAndInstall pending, the shared store stuck on
    // installing: true and every surface's Install button disabled, with no
    // cancel control. The option is a TOTAL deadline (ClientBuilder::timeout),
    // so the pin checks it is passed at all rather than its exact value.
    const downloadAndInstall = vi.fn(
      (_onEvent?: (e: DownloadEvent) => void, _options?: { timeout?: number }) => Promise.resolve(),
    );
    const instance = {
      rawJson: { version: '9.9.9' },
      downloadAndInstall,
    };
    mocks.version.state = 'update';
    mocks.version.availableVersion = '9.9.9';
    mocks.version.instance = instance;

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });

    await waitFor(() => expect(downloadAndInstall).toHaveBeenCalledTimes(1));
    expect(downloadAndInstall.mock.calls[0]?.[1]).toMatchObject({ timeout: DOWNLOAD_TIMEOUT_MS });
    expect(Number.isFinite(downloadAndInstall.mock.calls[0]?.[1]?.timeout)).toBe(true);
  });

  it('says the update is installed when the plugin RESOLVES without exiting', async () => {
    // macOS and Linux install in place and resolve; only Windows exits. Treating
    // the bare resolution as nothing special put the bar back to a green 'Update
    // available' with a live install button for a payload already on disk.
    const downloadAndInstall = vi.fn(() => Promise.resolve());
    setUpdate({ downloadAndInstall });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });

    await waitFor(() => expect(screen.getByText(/Update installed/i)).toBeInTheDocument());
    // The install offer is gone: a second install would take another backup and
    // rewrite the rollback marker for a build that is already replaced.
    expect(screen.queryByRole('button', { name: /^install/i })).toBeNull();
  });

  it('shows download progress while the payload arrives', async () => {
    // A 30-100 MB desktop payload over a shop connection: the banner used to sit
    // on "Installing…" for the whole download, so a slow link was indistinguishable
    // from a hang.
    let emit: ((e: DownloadEvent) => void) | undefined;
    let release: (() => void) | undefined;
    const downloadAndInstall = vi.fn((onEvent?: (e: DownloadEvent) => void) => {
      emit = onEvent;
      return new Promise<void>((res) => { release = res; });
    });
    setUpdate({ downloadAndInstall });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });

    await act(async () => {
      emit?.({ event: 'Started', data: { contentLength: 100 } });
      emit?.({ event: 'Progress', data: { chunkLength: 25 } });
    });
    await waitFor(() => expect(primaryButtonText()).toBe('Downloading… 25%'));

    await act(async () => {
      emit?.({ event: 'Progress', data: { chunkLength: 25 } });
    });
    await waitFor(() => expect(primaryButtonText()).toBe('Downloading… 50%'));

    // The last chunk clamps at 100 even if the server overshoots its own header.
    await act(async () => {
      emit?.({ event: 'Progress', data: { chunkLength: 500 } });
    });
    await waitFor(() => expect(primaryButtonText()).toBe('Downloading… 100%'));

    release?.();
  });

  it('shows no percentage when the server sends no Content-Length', async () => {
    // Without a total there is no share to report; inventing one would be a lie
    // that never reaches 100%.
    let emit: ((e: DownloadEvent) => void) | undefined;
    let release: (() => void) | undefined;
    const downloadAndInstall = vi.fn((onEvent?: (e: DownloadEvent) => void) => {
      emit = onEvent;
      return new Promise<void>((res) => { release = res; });
    });
    setUpdate({ downloadAndInstall });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });

    await act(async () => {
      emit?.({ event: 'Started', data: {} });
      emit?.({ event: 'Progress', data: { chunkLength: 25 } });
    });

    expect(primaryButtonText()).not.toContain('Downloading');
    expect(primaryButtonText()).toBe('Installing…');
    release?.();
  });

  it('offers a retry after a failed install instead of staying dead', async () => {
    // The catch left `installing` false, so the button was live again — but it
    // still read "Install" with no sign the previous attempt failed. A retry that
    // looks like a first attempt is how a failing update gets tapped forever.
    const downloadAndInstall = vi
      .fn()
      .mockRejectedValueOnce(new Error('network down'))
      .mockResolvedValueOnce(undefined);
    setUpdate({ downloadAndInstall });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });

    const retry = await screen.findByRole('button', {
      name: /retry downloading and installing/i,
    });
    expect(readable(retry.textContent)).toBe('Retry update');
    // The failure itself is on screen, not just implied by the label.
    expect(screen.getByText(/Update failed/i)).toBeInTheDocument();

    // The retry really re-enters — the guard must have been released.
    await act(async () => {
      fireEvent.click(retry);
    });
    await waitFor(() => expect(downloadAndInstall).toHaveBeenCalledTimes(2));
  });


  it('reports the shared install guard as running for the whole install attempt', async () => {
    // The status bar's version pill checks this synchronous mirror to refuse a
    // probe reset while a backup/download/install is in flight.
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => {
      finish = resolve;
    });
    setUpdate({ downloadAndInstall: vi.fn(() => pending) });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });
    await waitFor(() => expect(isUpdaterInstallRunning()).toBe(true));

    await act(async () => {
      finish();
    });
    await waitFor(() => expect(isUpdaterInstallRunning()).toBe(false));
  });

  it('keeps the banner mounted while an install is in flight (Dismiss disabled)', async () => {
    // Dismissing mid-install hides the ONLY surface showing progress, the
    // "Update installed" restart prompt, and any install error, while the
    // download/install keeps running in the shared store. The control must stay
    // inert until the attempt settles so the operator cannot lose sight of it.
    let finish!: () => void;
    const pending = new Promise<void>((resolve) => {
      finish = resolve;
    });
    setUpdate({ downloadAndInstall: vi.fn(() => pending) });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });
    await waitFor(() => expect(isUpdaterInstallRunning()).toBe(true));

    const dismiss = screen.getByRole('button', { name: /dismiss update banner/i });
    expect(dismiss).toBeDisabled();

    // Clicking it while disabled must not hide the banner.
    fireEvent.click(dismiss);
    expect(screen.getByText(/Update available/i)).toBeInTheDocument();

    await act(async () => {
      finish();
    });
    await waitFor(() => expect(screen.getByText(/Update installed/i)).toBeInTheDocument());
  });

  it('releases the Update resource after a successful install', async () => {
    // download_and_install does not close the update handle on the Rust side,
    // and Resource has no finalizer, so the rid stays in the webview's resource
    // table until the next probe reset. A successful install has no use for it.
    const close = vi.fn(() => Promise.resolve());
    setUpdate({ close });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });

    await waitFor(() => expect(screen.getByText(/Update installed/i)).toBeInTheDocument());
    await waitFor(() => expect(close).toHaveBeenCalledTimes(1));
  });

  it('keeps the Update resource when an install fails, so the retry uses the same handle', async () => {
    const close = vi.fn(() => Promise.resolve());
    const downloadAndInstall = vi
      .fn()
      .mockRejectedValueOnce(new Error('network down'))
      .mockResolvedValueOnce(undefined);
    setUpdate({ downloadAndInstall, close });

    render(<UpdateBanner />, { wrapper });
    await act(async () => {
      fireEvent.click(await screen.findByRole('button', { name: /install/i }));
    });
    await screen.findByRole('button', { name: /retry downloading and installing/i });
    expect(close).not.toHaveBeenCalled();

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /retry downloading and installing/i }));
    });
    await waitFor(() => expect(close).toHaveBeenCalledTimes(1));
  });

  it('treats a release with no min_version as compatible', async () => {
    setUpdate({ notes: 'Plain text release notes' });
    render(<UpdateBanner />, { wrapper });
    await waitFor(() => expect(screen.getByText(/Update available/i)).toBeInTheDocument());
    expect(screen.queryByText(/Update not available/i)).toBeNull();
  });
});

// ── Rollback marker lifecycle ───────────────────────────────────────
//
// The marker is written before the install and read at the next boot. The read
// used to be `prev !== currentVersion`, which fires exactly when the update
// SUCCEEDED and stays silent when it failed — inverted. Nothing cleared it, so
// every good update was followed by one "Update may have failed" banner.

describe('rollback marker lifecycle', () => {
  it('says nothing after a SUCCESSFUL update, and drops the stale markers', async () => {
    // The ordinary path: 0.0.41 started the install, the app restarts on 0.0.42.
    window.localStorage.setItem('updater.previous_version', '0.0.41');
    window.localStorage.setItem('updater.last_backup_path', '/tmp/pre.db');
    mocks.version.currentVersion = '0.0.42';

    render(<UpdateBanner />, { wrapper });

    await waitFor(() =>
      expect(window.localStorage.getItem('updater.previous_version')).toBeNull(),
    );
    expect(window.localStorage.getItem('updater.last_backup_path')).toBeNull();
    expect(screen.queryByText(/Update may have failed/i)).toBeNull();
  });

  it('reports a rollback when the running build is OLDER than the replaced one', async () => {
    // Nobody asked to run 0.0.40 after 0.0.41 was installed; that is the anomaly
    // worth surfacing, and the only one the banner still reports.
    window.localStorage.setItem('updater.previous_version', '0.0.41');
    mocks.version.currentVersion = '0.0.40';

    render(<UpdateBanner />, { wrapper });

    await waitFor(() =>
      expect(screen.getByText(/Update may have failed/i)).toBeInTheDocument(),
    );
    // The marker survives: the operator has not resolved anything yet.
    expect(window.localStorage.getItem('updater.previous_version')).toBe('0.0.41');

    // The sentence names BOTH versions correctly: the running build (0.0.40) and
    // the one the marker recorded before the install (0.0.41). Passing the
    // marker alone as "the running version" inverted both halves of the report.
    const desc = readable(document.querySelector('.update-banner-text')?.textContent);
    expect(desc).toContain('running version 0.0.40');
    expect(desc).toContain('older than version 0.0.41');
    expect(desc).not.toContain('running version 0.0.41');
  });

  // The rollback action did not do what it said, and its link could not be
  // trusted to resolve. Measured 2026-12-14 against the live repository:
  // releases/tag/v0.0.41 responded 404, while the releases index answered 200.
  // Nothing asserted the link target, so a dead link under a "Restore Previous
  // Version" button shipped.
  it('sends the rollback to the releases index, which resolves, and promises no in-place restore', async () => {
    window.localStorage.setItem('updater.previous_version', '0.0.41');
    mocks.version.currentVersion = '0.0.40';
    openExternal.mockClear();

    render(<UpdateBanner />, { wrapper });

    const button = await screen.findByRole('button', { name: /github releases page/i });
    expect(button).toHaveTextContent(/get the previous version/i);

    // The copy must not claim a restore this banner cannot perform: it opens a
    // page in the OS browser, and the operator does the rest.
    expect(screen.queryByText(/click to restore/i)).toBeNull();

    fireEvent.click(button);
    await waitFor(() => expect(openExternal).toHaveBeenCalledTimes(1));
    // The index, never a tag URL: a tag for the build that was running usually
    // was never published, so a tag link 404s exactly when it is needed.
    expect(openExternal.mock.calls[0]?.[0]).toBe(
      'https://github.com/kardelitaitu/kasirmu/releases',
    );
  });

  it('shares the install state with the Settings card, so one install is one install', async () => {
    // The banner and Settings -> System Diagnostics both mount this hook, and
    // each used to own its own `useState`. Installing from the banner therefore
    // left the card rendering a live "Install update" button for a payload that
    // was already downloading -- a second click took a SECOND database backup
    // and raced a second installer over one download directory. The guard could
    // not stop it: it guarded one hook instance, and these are two.
    //
    // Both surfaces are mounted here, which is exactly the state Settings is in.
    const desktopCard = await import('@/features/settings/screens/DesktopUpdateCard');
    let release: (() => void) | undefined;
    const downloadAndInstall = vi.fn(
      () =>
        new Promise<void>((res) => {
          release = res;
        }),
    );
    setUpdate({ downloadAndInstall });

    const { container } = render(
      <>
        <UpdateBanner />
        <desktopCard.DesktopUpdateCard />
      </>,
      { wrapper },
    );

    // Start the install from the BANNER.
    await act(async () => {
      fireEvent.click(container.querySelector('.update-banner-btn--primary') as Element);
    });

    // The CARD must now show the same install in flight, not a fresh button.
    await waitFor(() =>
      expect(screen.getByTestId('desktop-updater-install-btn')).toBeDisabled(),
    );
    expect(primaryButtonText()).toMatch(/Backing up|Installing|Downloading/);

    release?.();
  });

  it('does not invent a rollback when the install never took', async () => {
    // Same version as the marker means the install did not happen -- and
    // handleInstall has already reported that failure in its own error slot.
    // Announcing a rollback too would be a second, wrong story about one event.
    window.localStorage.setItem('updater.previous_version', '0.0.41');
    mocks.version.currentVersion = '0.0.41';

    render(<UpdateBanner />, { wrapper });

    await waitFor(() =>
      expect(window.localStorage.getItem('updater.previous_version')).toBeNull(),
    );
    expect(screen.queryByText(/Update may have failed/i)).toBeNull();
  });
});