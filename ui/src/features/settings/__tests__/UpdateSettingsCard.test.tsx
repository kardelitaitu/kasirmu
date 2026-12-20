import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { UpdateSettingsCard } from '../screens/UpdateSettingsCard';
import { isTabletShell } from '@/utils/shellKind';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: mockInvoke,
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'mock-session-token' }),
}));

// The in-app updater is Android-only: its three commands exist on the tablet
// shell alone, so the card's real flow is exercised on that shell. The desktop
// shell's inert path is covered by its own case below.
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: vi.fn().mockReturnValue(true),
}));

// The below-floor branch's only action leaves the app for the download page,
// so the route is mocked: jsdom has no OS opener and the assertion is the URL.
const openExternal = vi.hoisted(() => vi.fn((_url: string) => Promise.resolve()));
vi.mock('@/api/browser', () => ({
  WEBSITE_ORIGIN: 'https://example.test',
  openExternalUrl: openExternal,
}));

vi.mock('@fluent/react', () => ({
  Localized: ({ children, id, vars }: { children: React.ReactNode; id: string; vars?: Record<string, string> }) => {
    if (vars) {
      let str = id;
      for (const [k, v] of Object.entries(vars)) {
        str += ` ${k}=${v}`;
      }
      return <>{str}</>;
    }
    return <>{children || id}</>;
  },
  useLocalization: () => ({
    l10n: {
      getString: (id: string, vars?: Record<string, string>) => {
        if (vars) {
          let str = id;
          for (const [k, v] of Object.entries(vars)) {
            str += ` ${k}=${v}`;
          }
          return str;
        }
        return id;
      },
    },
  }),
}));

describe('UpdateSettingsCard', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(isTabletShell).mockReturnValue(true);
    delete window.__kasirmuNative;
  });

  it('renders in idle state with check update button', () => {
    render(<UpdateSettingsCard />);
    expect(screen.getByTestId('update-settings-card')).toBeInTheDocument();
    expect(screen.getByTestId('updater-check-btn')).toBeInTheDocument();
  });

  it('handles up-to-date response', async () => {
    const user = userEvent.setup();
    mockInvoke.mockResolvedValueOnce({
      updateAvailable: false,
      currentVersion: '0.0.41',
      latestVersion: '0.0.41',
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    await waitFor(() => {
      expect(screen.getByText('Your application is up to date.')).toBeInTheDocument();
    });
    expect(mockInvoke).toHaveBeenCalledWith('check_app_update', {
      sessionToken: 'mock-session-token',
      customManifestUrl: null,
    });
    // Up to date means latestVersion reports THIS build. Rendering the
    // Available Version badge then claimed an update that did not exist.
    expect(screen.queryByText(/settings-updater-latest-version/)).not.toBeInTheDocument();
  });

  it('shows the available version badge only for a genuinely newer release', async () => {
    const user = userEvent.setup();
    mockInvoke.mockResolvedValueOnce({
      updateAvailable: true,
      currentVersion: '0.0.41',
      latestVersion: '0.0.42',
      releaseNotes: '',
      downloadUrl: 'https://example.com/app.apk',
      sha256: 'abc123sha',
      fileSizeBytes: 1024,
      abiMatched: 'arm64-v8a',
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    await waitFor(() => {
      expect(screen.getByText(/settings-updater-latest-version/)).toBeInTheDocument();
    });
    // The badge must name the NEWER manifest version, not the running one.
    expect(screen.getByText(/settings-updater-latest-version/).textContent).toContain('version=0.0.42');
  });

  it('shows update available and initiates download when cart and offline queue are clean', async () => {
    const user = userEvent.setup();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          releaseNotes: 'Performance improvements',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
          fileSizeBytes: 52428800,
          abiMatched: 'arm64-v8a',
        });
      }
      if (cmd === 'pending_offline_count_scoped') {
        return Promise.resolve(0);
      }
      if (cmd === 'start_apk_download') {
        return Promise.resolve('/cache/updates/kasirmu-0.0.42-arm64-v8a.apk');
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    await waitFor(() => {
      expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument();
    });
    expect(screen.getByText('Performance improvements')).toBeInTheDocument();

    // Click download
    await user.click(screen.getByTestId('updater-download-btn'));

    // Should reach ready state
    await waitFor(() => {
      expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument();
    });
  });

  // A failed DOWNLOAD is not a failed check. Both used to share the check's
  // sentence, so an operator whose transfer broke was told the app could not
  // reach the server -- a different problem, with a different remedy.
  it('names the download as the failure and retries the transfer, not the check', async () => {
    const user = userEvent.setup();
    let downloadAttempts = 0;
    let checkAttempts = 0;
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        checkAttempts += 1;
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          releaseNotes: 'Performance improvements',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
          fileSizeBytes: 52428800,
          abiMatched: 'arm64-v8a',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') {
        downloadAttempts += 1;
        return downloadAttempts === 1
          ? Promise.reject(new Error('network reset'))
          : Promise.resolve('/cache/updates/kasirmu-0.0.42-arm64-v8a.apk');
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await user.click(await screen.findByTestId('updater-download-btn'));

    // The failure copy names the leg that failed.
    expect(await screen.findByText(/settings-updater-download-failed/)).toBeInTheDocument();
    expect(screen.queryByText(/settings-updater-check-failed/)).not.toBeInTheDocument();

    // Retry re-runs the DOWNLOAD. A check-only retry would leave downloadAttempts
    // at 1 and land the operator back on the same button.
    await user.click(screen.getByTestId('updater-retry-btn'));
    await waitFor(() => expect(downloadAttempts).toBe(2));
    expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument();
    // One check for the whole flow. Re-reading the manifest here is a network
    // round trip the operator did not ask for, and it is what made the retry
    // useless: an unchanged manifest leads straight back to the same button.
    expect(checkAttempts).toBe(1);
  });

  // The same shape on the install leg: by the time it fails, the manifest was read
  // and the APK verified, so "could not check for updates" described work that had
  // already succeeded -- and the retry discarded the verified APK to start over.
  it('names the install as the failure and retries the install with the APK in hand', async () => {
    const user = userEvent.setup();
    let prepareAttempts = 0;
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          releaseNotes: 'Performance improvements',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
          fileSizeBytes: 52428800,
          abiMatched: 'arm64-v8a',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') {
        return Promise.resolve('/cache/updates/kasirmu-0.0.42-arm64-v8a.apk');
      }
      if (cmd === 'prepare_and_launch_update') {
        prepareAttempts += 1;
        return prepareAttempts === 1
          ? Promise.reject(new Error('backup failed'))
          : Promise.resolve({
              ready: true,
              backupPath: '/cache/backups/pre_update_0.0.41_20260101_120000.db',
              apkPath: '/cache/updates/kasirmu-0.0.42-arm64-v8a.apk',
              previousVersion: '0.0.41',
            });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await user.click(await screen.findByTestId('updater-download-btn'));
    await user.click(await screen.findByTestId('updater-install-btn'));

    expect(await screen.findByText(/settings-updater-install-failed/)).toBeInTheDocument();
    expect(screen.queryByText(/settings-updater-check-failed/)).not.toBeInTheDocument();

    // Retry re-runs the install. The download is NOT repeated: the APK on disk
    // was verified, and re-downloading it would be the detour this fixes.
    await user.click(screen.getByTestId('updater-retry-btn'));
    await waitFor(() => expect(prepareAttempts).toBe(2));
  });

  it('warns about unsynced offline transactions before downloading', async () => {
    const user = userEvent.setup();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          releaseNotes: 'Bug fixes',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
          fileSizeBytes: 52428800,
          abiMatched: 'arm64-v8a',
        });
      }
      if (cmd === 'pending_offline_count_scoped') {
        return Promise.resolve(3);
      }
      if (cmd === 'start_apk_download') {
        return Promise.resolve('/cache/updates/app.apk');
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    await waitFor(() => {
      expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument();
    });

    await user.click(screen.getByTestId('updater-download-btn'));

    // Warning modal should appear with count=3
    await waitFor(() => {
      expect(screen.getByTestId('updater-offline-proceed-btn')).toBeInTheDocument();
      expect(screen.getByTestId('updater-offline-sync-btn')).toBeInTheDocument();
    });

    // User chooses to proceed anyway
    await user.click(screen.getByTestId('updater-offline-proceed-btn'));

    await waitFor(() => {
      expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument();
    });
  });

  it('invokes native installer on install click', async () => {
    const user = userEvent.setup();
    const mockLaunchInstaller = vi.fn().mockReturnValue(true);
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => true,
      launchPackageInstaller: mockLaunchInstaller,
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') {
        return Promise.resolve(0);
      }
      if (cmd === 'start_apk_download') {
        return Promise.resolve('/cache/updates/app.apk');
      }
      if (cmd === 'prepare_and_launch_update') {
        return Promise.resolve({
          ready: true,
          backupPath: '/cache/backups/backup.db',
          apkPath: '/cache/updates/app.apk',
          previousVersion: '0.0.41',
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());

    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());

    await user.click(screen.getByTestId('updater-install-btn'));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith('prepare_and_launch_update', {
        sessionToken: 'mock-session-token',
        apkPath: '/cache/updates/app.apk',
      });
      expect(mockLaunchInstaller).toHaveBeenCalledWith('/cache/updates/app.apk');
    });
  });

  it('says the installer did not open when the native bridge refuses', async () => {
    // The bridge's `launchPackageInstaller` returns a boolean and nothing read it.
    // A refusal left the card on "Install Update Now" with no message, and the
    // operator's next tap took a SECOND pre-update backup.
    const user = userEvent.setup();
    const mockLaunchInstaller = vi.fn().mockReturnValue(false);
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => true,
      launchPackageInstaller: mockLaunchInstaller,
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        return Promise.resolve({
          ready: true,
          backupPath: '/cache/backups/backup.db',
          apkPath: '/cache/updates/app.apk',
          previousVersion: '0.0.41',
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-install-btn'));

    await waitFor(() => {
      expect(screen.getByText(/settings-updater-installer-unavailable/)).toBeInTheDocument();
    });
    // The refusal must not be silent: the install button is gone and the error
    // state offers the retry instead.
    expect(screen.queryByTestId('updater-install-btn')).not.toBeInTheDocument();
  });

  it('stops claiming a backup is running once the installer opens', async () => {
    // The success path ended on 'installing', whose body says "Creating pre-update
    // database backup...". The backup finished before the handoff, and the installer
    // can sit in front of the operator for minutes, so the card made a progress claim
    // about work it had already completed.
    const user = userEvent.setup();
    const mockLaunchInstaller = vi.fn().mockReturnValue(true);
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => true,
      launchPackageInstaller: mockLaunchInstaller,
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        return Promise.resolve({
          ready: true,
          backupPath: '/cache/backups/backup.db',
          apkPath: '/cache/updates/app.apk',
          previousVersion: '0.0.41',
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-install-btn'));

    await waitFor(() => {
      expect(mockLaunchInstaller).toHaveBeenCalledWith('/cache/updates/app.apk');
    });
    // The Fluent mock renders a <Localized> element's CHILDREN when it has no
    // vars, so these assertions read the English body rather than the key.
    await waitFor(() => {
      expect(screen.getByText(/The Android installer is open/)).toBeInTheDocument();
    });
    expect(screen.queryByText(/Creating pre-update database backup/)).not.toBeInTheDocument();
    expect(screen.queryByText(/settings-updater-installer-unavailable/)).not.toBeInTheDocument();
  });

  it('offers the install again after cancelling in the OS installer', async () => {
    // Opening the installer backgrounds the activity; cancelling there returns to
    // the SAME WebView with the same React state. 'installer_open' with no way back
    // would be a latch with no control on screen at all.
    const user = userEvent.setup();
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => true,
      launchPackageInstaller: vi.fn().mockReturnValue(true),
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        return Promise.resolve({
          ready: true,
          backupPath: '/cache/backups/backup.db',
          apkPath: '/cache/updates/app.apk',
          previousVersion: '0.0.41',
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-install-btn'));
    await waitFor(() => {
      expect(screen.getByText(/The Android installer is open/)).toBeInTheDocument();
    });

    // The operator cancels in the OS installer and the activity becomes visible again.
    document.dispatchEvent(new Event('visibilitychange'));

    await waitFor(() => {
      expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument();
    });
    expect(screen.queryByText(/The Android installer is open/)).not.toBeInTheDocument();
  });

  it('sends a below-floor device to the download page instead of pointing at nothing', async () => {
    // 'up_to_date' + belowMinSupported means there is NO newer release this
    // device may install from here. The branch used to reuse the 'available'
    // branch's sentence -- "Install the update below to stay current" -- while
    // showing only a re-check button: an instruction naming a control the screen
    // does not have. The action it needs is a hand download.
    const user = userEvent.setup();
    openExternal.mockClear();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: false,
          currentVersion: '0.0.30',
          latestVersion: '0.0.30',
          downloadUrl: null,
          sha256: null,
          minSupportedVersion: '0.0.40',
          belowMinSupported: true,
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByText(/no longer supported/)).toBeInTheDocument());
    expect(screen.queryByText(/up to date/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Install the update below/)).not.toBeInTheDocument();

    const open = screen.getByTestId('updater-download-website-btn');
    await user.click(open);
    await waitFor(() => expect(openExternal).toHaveBeenCalledTimes(1));
    expect(openExternal.mock.calls[0]?.[0]).toMatch(/^https:\/\/example\.test\/[a-z]{2}\/download\/$/);
  });

  it('does not claim a device is current when the release has no build for it', async () => {
    // A newer manifest whose only asset is for another ABI. `updateAvailable` is
    // correctly false -- there is nothing installable -- and the card rendered the
    // green 'up to date' tick for a device that was BEHIND: the exact sentence
    // that stops an operator looking for a download.
    const user = userEvent.setup();
    openExternal.mockClear();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: false,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: null,
          sha256: null,
          abiMatched: null,
          minSupportedVersion: null,
          belowMinSupported: false,
          releaseWithoutAsset: true,
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByText(/no build for this device/)).toBeInTheDocument());
    expect(screen.queryByText(/up to date/i)).not.toBeInTheDocument();

    // Nothing can be installed from here, so the only useful action is the
    // website's download page.
    await user.click(screen.getByTestId('updater-download-website-btn'));
    await waitFor(() => expect(openExternal).toHaveBeenCalledTimes(1));
    expect(openExternal.mock.calls[0]?.[0]).toMatch(/^https:\/\/example\.test\/[a-z]{2}\/download\/$/);
  });

  it('renders ONE warning and one action row when both down-level facts hold', async () => {
    // A release can raise its floor AND ship only the other ABI, which makes
    // `belowMinSupported` and `releaseWithoutAsset` true together. They used to
    // be two sibling branches, each rendering the same warning box with the same
    // action row: the operator saw two stacked warnings and two identical
    // primary buttons, and `data-testid="updater-download-website-btn"` matched
    // two elements, so the screen could not be driven by that handle at all.
    const user = userEvent.setup();
    openExternal.mockClear();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: false,
          currentVersion: '0.0.30',
          latestVersion: '0.0.42',
          downloadUrl: null,
          sha256: null,
          abiMatched: null,
          minSupportedVersion: '0.0.40',
          belowMinSupported: true,
          releaseWithoutAsset: true,
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    // ONE warning, ONE action row. Both handles used to match two elements,
    // which made the screen undrivable by them.
    await waitFor(() =>
      expect(screen.getByText(/no build for this device/)).toBeInTheDocument(),
    );
    expect(screen.getAllByTestId('updater-download-website-btn')).toHaveLength(1);
    expect(screen.queryByText(/up to date/i)).not.toBeInTheDocument();
    // The floor sentence is NOT also printed: both messages end with the same
    // "download ... and install it over this app" remedy, so stacking them
    // repeated the instruction.
    expect(screen.queryByText(/^This version is no longer supported\./)).toBeNull();

    await user.click(screen.getByTestId('updater-download-website-btn'));
    await waitFor(() => expect(openExternal).toHaveBeenCalledTimes(1));
  });

  it('re-reads the install permission when the operator returns from Android settings', async () => {
    // The card decides between "Grant Install Permission" and "Install Update
    // Now" by calling `canRequestPackageInstalls()` DURING RENDER. Returning
    // from the Android settings screen brings the same WebView back with the
    // same React state, and nothing re-renders on its own -- so the card kept
    // showing "Grant Install Permission" for a permission the operator had just
    // granted, and tapping it again only reopened Settings. The same latch the
    // OS-installer return had, one control over.
    const user = userEvent.setup();
    let granted = false;
    const openSettings = vi.fn();
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => granted,
      launchPackageInstaller: vi.fn().mockReturnValue(true),
      openInstallPermissionSettings: openSettings,
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));

    // Permission is missing, so the card offers the fix rather than the install.
    await waitFor(() =>
      expect(screen.getByText('Grant Install Permission')).toBeInTheDocument(),
    );
    expect(screen.queryByTestId('updater-install-btn')).not.toBeInTheDocument();

    // The operator grants it in Android settings and comes back.
    granted = true;
    document.dispatchEvent(new Event('visibilitychange'));

    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());
    expect(screen.queryByText('Grant Install Permission')).not.toBeInTheDocument();
  });


  it('switches to the permission box when a click proves the grant was revoked', async () => {
    // The rendered box comes from state, and state is only refreshed when the
    // activity becomes visible again. Android can also revoke the grant WITHOUT
    // that round trip (a device policy applied while the app stayed foreground),
    // so the click guard re-asks the bridge and must record what it learns --
    // otherwise it opens Settings and leaves a dead "Install Update Now" button
    // behind, which is the very latch this state exists to remove.
    const user = userEvent.setup();
    let granted = true;
    const openSettings = vi.fn();
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => granted,
      launchPackageInstaller: vi.fn().mockReturnValue(true),
      openInstallPermissionSettings: openSettings,
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        return Promise.reject(new Error('must not run without the install permission'));
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());

    // Revoked while we were looking at it: no visibility change, just a tap.
    granted = false;
    await user.click(screen.getByTestId('updater-install-btn'));

    await waitFor(() => expect(openSettings).toHaveBeenCalledTimes(1));
    expect(await screen.findByText('Grant Install Permission')).toBeInTheDocument();
    expect(screen.queryByTestId('updater-install-btn')).not.toBeInTheDocument();
    expect(mockInvoke).not.toHaveBeenCalledWith(
      'prepare_and_launch_update',
      expect.anything(),
    );
  });

  it('treats a missing bridge method as a failed handoff', async () => {
    // This card only mounts on the tablet shell, and that shell always injects
    // `__kasirmuNative`. So an absent method is not "nothing to do" -- the install
    // did not start, and a silent spinner would hide that.
    const user = userEvent.setup();
    window.__kasirmuNative = { canRequestPackageInstalls: () => true };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        return Promise.resolve({
          ready: true,
          backupPath: '/cache/backups/backup.db',
          apkPath: '/cache/updates/app.apk',
          previousVersion: '0.0.41',
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-install-btn'));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith('prepare_and_launch_update', {
        sessionToken: 'mock-session-token',
        apkPath: '/cache/updates/app.apk',
      });
    });
    await waitFor(() => {
      expect(screen.getByText(/settings-updater-installer-unavailable/)).toBeInTheDocument();
    });
  });

  it('refuses to check for updates on the desktop shell', async () => {
    vi.mocked(isTabletShell).mockReturnValue(false);
    const user = userEvent.setup();

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    await waitFor(() => {
      expect(
        screen.getByText(/settings-updater-android-only|updates are Android-only/),
      ).toBeInTheDocument();
    });
    // The desktop shell registers none of the updater doors, so nothing reaches IPC.
    expect(mockInvoke).not.toHaveBeenCalledWith(
      'check_app_update',
      expect.anything(),
    );
  });
  it('refuses the INSTALL leg on a non-tablet shell instead of leaving the spinner up', async () => {
    // The check and download legs each refused a non-tablet shell, but the
    // install leg had no else: it set step 'installing', skipped the tablet
    // branch, and returned, leaving the spinner forever with no control.
    const user = userEvent.setup();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
          fileSizeBytes: 1024,
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') {
        return Promise.resolve('/cache/updates/kasirmu-0.0.42-arm64-v8a.apk');
      }
      return Promise.reject(new Error('Unhandled command: ' + cmd));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await user.click(await screen.findByTestId('updater-download-btn'));
    await screen.findByTestId('updater-install-btn');

    // The shell changes between the download and the tap (or the card was
    // driven by a stale closure): the install leg must refuse rather than spin.
    vi.mocked(isTabletShell).mockReturnValue(false);
    await user.click(screen.getByTestId('updater-install-btn'));

    await waitFor(() => {
      expect(screen.getByText(/settings-updater-android-only/)).toBeInTheDocument();
    });
    expect(screen.queryByText(/settings-updater-backup-creating/)).not.toBeInTheDocument();
  });

  it('warns that the build is unsupported when the manifest floor is above it', async () => {
    // `min_supported_version` was parsed on both sides and read by neither, so a
    // tablet below the release floor was told the same thing as one that was
    // merely out of date. The warning must still OFFER the install: the devices
    // furthest behind are the ones the floor exists for.
    const user = userEvent.setup();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.30',
          latestVersion: '0.0.42',
          releaseNotes: 'Fixes',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'a'.repeat(64),
          fileSizeBytes: 1024,
          abiMatched: 'android-arm64-v8a',
          minSupportedVersion: '0.0.40',
          belowMinSupported: true,
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    await waitFor(() => {
      expect(screen.getByText(/no longer supported/)).toBeInTheDocument();
    });
    // The ordinary availability banner is still there, and so is the download.
    expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument();
  });

  it('offers only the permission box when the grant is revoked after a refused handoff', async () => {
    // Two independent primary buttons on the ready step is how an operator taps
    // the wrong one: a refused handoff leaves errorMessage set, and a revoked
    // grant sets installPermission false. With both facts true the card used to
    // render "Try the installer again" (which would only reopen Settings through
    // executeInstall's permission guard) next to "Grant Install Permission".
    // Permission is the prerequisite, so it is the only action offered.
    const user = userEvent.setup();
    let granted = true;
    const openSettings = vi.fn();
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => granted,
      launchPackageInstaller: vi.fn().mockReturnValue(false),
      openInstallPermissionSettings: openSettings,
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        return Promise.resolve({
          ready: true,
          backupPath: '/cache/backups/backup.db',
          apkPath: '/cache/updates/app.apk',
          previousVersion: '0.0.41',
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-install-btn'));
    await waitFor(() =>
      expect(screen.getByTestId('updater-handoff-retry-btn')).toBeInTheDocument(),
    );

    // The operator comes back from the system UI with the grant revoked.
    granted = false;
    document.dispatchEvent(new Event('visibilitychange'));

    await waitFor(() =>
      expect(screen.getByText('Grant Install Permission')).toBeInTheDocument(),
    );
    expect(screen.queryByTestId('updater-handoff-retry-btn')).not.toBeInTheDocument();
    expect(screen.queryByTestId('updater-install-btn')).not.toBeInTheDocument();
  });

  it('does not claim a below-floor build is up to date', async () => {
    // The nasty case: no NEWER release than the running build, but the manifest
    // says this build is no longer supported. Rendering the green 'up to date'
    // tick here would be a compliance claim that is simply false.
    const user = userEvent.setup();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: false,
          currentVersion: '0.0.30',
          latestVersion: '0.0.30',
          releaseNotes: null,
          downloadUrl: null,
          sha256: null,
          fileSizeBytes: null,
          abiMatched: null,
          minSupportedVersion: '0.0.40',
          belowMinSupported: true,
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));

    await waitFor(() => {
      expect(screen.getByText(/no longer supported/)).toBeInTheDocument();
    });
    expect(screen.queryByText(/up to date/i)).not.toBeInTheDocument();
  });

  it('does not let a re-check race a download still awaiting the offline gate', async () => {
    const user = userEvent.setup();
    let offlineGateCalls = 0;
    let releaseGate: ((count: number) => void) | undefined;
    let downloadCalls = 0;
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
          fileSizeBytes: 1024,
        });
      }
      if (cmd === 'pending_offline_count_scoped') {
        offlineGateCalls += 1;
        if (offlineGateCalls === 1) {
          return new Promise<number>((resolve) => {
            releaseGate = resolve;
          });
        }
        return Promise.resolve(0);
      }
      if (cmd === 'start_apk_download') {
        downloadCalls += 1;
        return Promise.resolve('/cache/updates/app.apk');
      }
      return Promise.reject(new Error('Unhandled command: ' + cmd));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await user.click(await screen.findByTestId('updater-download-btn'));

    // The gate is awaiting its answer, so the card is still on 'available' and
    // its Check button is mounted. Re-checking now used to start a second
    // manifest check that overwrote the step while the download was pending.
    await user.click(screen.getByText('Check for Updates'));
    expect(
      mockInvoke.mock.calls.filter(([cmd]) => cmd === 'check_app_update'),
    ).toHaveLength(1);
    expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument();

    releaseGate?.(0);
    await waitFor(() => expect(downloadCalls).toBe(1));
  });

  it('offers the next step that has a chance when the installer never opened', async () => {
    // By the time `launchPackageInstaller` is asked, `prepare_and_launch_update`
    // has already written the pre-update backup AND the two rollback-marker
    // settings rows -- all of which this card's generic retry re-does, because
    // the retry runs `executeInstall` again. So "Try Again" on this specific
    // failure takes a second vault-sized snapshot for zero progress: the thing
    // that failed is the HANDOFF, and re-preparing cannot fix it.
    //
    // The sentence the operator gets should therefore name what actually went
    // wrong -- the backup is already safe, the install did not start -- and the
    // recovery offered must be one that can succeed. The APK is verified on
    // disk, so going back to 'ready' (a fresh handoff attempt) is the useful
    // retry; the generic error limb is kept for the cases that are really
    // errors.
    const user = userEvent.setup();
    const launchSpy = vi.fn().mockReturnValue(false);
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => true,
      launchPackageInstaller: launchSpy,
    };

    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        return Promise.resolve({
          ready: true,
          backupPath: '/cache/backups/backup.db',
          apkPath: '/cache/updates/app.apk',
          previousVersion: '0.0.41',
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-download-btn'));
    await waitFor(() => expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument());
    await user.click(screen.getByTestId('updater-install-btn'));

    await waitFor(() => {
      expect(screen.getByText(/settings-updater-installer-unavailable/)).toBeInTheDocument();
    });
    expect(mockInvoke).toHaveBeenCalledWith('prepare_and_launch_update', expect.anything());

    // Retry. The handoff is what failed, so the retry must NOT re-run
    // `prepare_and_launch_update`: that command VACUUMs a fresh vault-sized
    // snapshot and rewrites both marker rows before it hands off, and doing it
    // again for a failure that happened AFTER the backup produced nothing but a
    // second copy of the database and a doubled install time.
    const prepareCallsBefore = mockInvoke.mock.calls.filter(
      ([cmd]) => cmd === 'prepare_and_launch_update',
    ).length;
    await user.click(screen.getByTestId('updater-handoff-retry-btn'));

    // Wait on the SECOND HANDOFF ATTEMPT, not on the retry button.
    //
    // The button is already on screen when the click lands, so the previous
    // `waitFor` for it resolved before React had flushed the retry at all and
    // the count below was read too early. That made the assertion pass even with
    // `prepared` missing from `executeInstall`'s dependency list, i.e. with the
    // exact stale-closure bug this test exists to catch. The handoff spy is the
    // real sync point: a retry that skips preparation calls it a second time.
    await waitFor(() => expect(launchSpy).toHaveBeenCalledTimes(2));

    const prepareCallsAfter = mockInvoke.mock.calls.filter(
      ([cmd]) => cmd === 'prepare_and_launch_update',
    ).length;
    // The retry re-arms the SAME ready step, with the failure sentence gone so
    // the operator can see the attempt was taken.
    expect(prepareCallsAfter).toBe(prepareCallsBefore);
  });

  it('downloads ONCE when Download is double-tapped', async () => {
    // Both the offline gate and the download itself await, and the Download
    // button stays mounted until the step changes, so two taps land twice
    // before any re-render. A replay runs two writers on the same `.part`
    // file. The desktop shell's install flow already guards this; the tablet
    // card did not.
    const user = userEvent.setup();
    let downloads = 0;
    let release: ((path: string) => void) | undefined;
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') {
        downloads += 1;
        return new Promise<string>((resolve) => { release = resolve; });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    const downloadBtn = await screen.findByTestId('updater-download-btn');
    await act(async () => {
      fireEvent.click(downloadBtn);
      fireEvent.click(downloadBtn);
    });
    release?.('/cache/updates/app.apk');
    await waitFor(() => expect(downloads).toBe(1));
  });

  it('hands the APK to the installer ONCE when Install is double-tapped', async () => {
    const user = userEvent.setup();
    const launchSpy = vi.fn().mockReturnValue(true);
    window.__kasirmuNative = {
      canRequestPackageInstalls: () => true,
      launchPackageInstaller: launchSpy,
    };
    let prepares = 0;
    let release: (() => void) | undefined;
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') return Promise.resolve('/cache/updates/app.apk');
      if (cmd === 'prepare_and_launch_update') {
        prepares += 1;
        return new Promise((resolve) => {
          release = () => resolve({
            ready: true,
            backupPath: '/cache/backups/backup.db',
            apkPath: '/cache/updates/app.apk',
            previousVersion: '0.0.41',
          });
        });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await user.click(await screen.findByTestId('updater-download-btn'));
    const installBtn = await screen.findByTestId('updater-install-btn');
    await act(async () => {
      fireEvent.click(installBtn);
      fireEvent.click(installBtn);
    });
    release?.();
    await waitFor(() => expect(launchSpy).toHaveBeenCalledTimes(1));
    expect(prepares).toBe(1);
  });

  it('passes the manifest APK size to the storage pre-flight and surfaces its refusal', async () => {
    // The Rust download pre-flight refuses to open the .part file when the
    // cache volume cannot hold (APK * 2) + 100 MB. The renderer must hand it
    // the manifest's advertised size, and a typed InsufficientStorage
    // rejection must reach the operator as the dedicated low-storage copy
    // rather than the generic "check your connection" fallback.
    const user = userEvent.setup();
    mockInvoke.mockImplementation((cmd: string) => {
      if (cmd === 'check_app_update') {
        return Promise.resolve({
          updateAvailable: true,
          currentVersion: '0.0.41',
          latestVersion: '0.0.42',
          downloadUrl: 'https://example.com/app.apk',
          sha256: 'abc123sha',
          fileSizeBytes: 52428800,
          abiMatched: 'android-arm64-v8a',
        });
      }
      if (cmd === 'pending_offline_count_scoped') return Promise.resolve(0);
      if (cmd === 'start_apk_download') {
        return Promise.reject({ kind: 'insufficientStorage', requiredMb: 350, availableMb: 40 });
      }
      return Promise.reject(new Error(`Unhandled command: ${cmd}`));
    });

    render(<UpdateSettingsCard />);
    await user.click(screen.getByTestId('updater-check-btn'));
    await user.click(await screen.findByTestId('updater-download-btn'));

    await waitFor(() => {
      expect(screen.getByText(/app-error-insufficient-storage/)).toBeInTheDocument();
    });
    const downloadCall = mockInvoke.mock.calls.find(([cmd]) => cmd === 'start_apk_download');
    expect(downloadCall).toBeDefined();
    expect(downloadCall?.[1]).toMatchObject({
      sessionToken: 'mock-session-token',
      expectedSizeBytes: 52428800,
    });
  });
});
