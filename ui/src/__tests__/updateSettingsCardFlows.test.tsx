import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import settingsFtl from '@/locales/settings.ftl?raw';

// ── UpdateSettingsCard — the updater state machine ───────────────────────────
//
// The sibling suite (UpdateSettingsCardOfflineSync.test.tsx) pins the offline safety
// modal. Everything ELSE on this card was dark: the check's failure limb, the download
// guards that exist because a tablet can lose its token mid-flow, the progress event
// bridge, the tablet-only refusal, the unmount listener cleanup, and the whole install
// handler including the visibilitychange rewind that exists so a cancelled installer
// trip is not a dead end. Each case below names the arm it drives.

const ws = vi.hoisted(() => {
  let token: string | null = 'tok-1';
  const subs = new Set<() => void>();
  return {
    get: () => token,
    set: (next: string | null) => {
      token = next;
      subs.forEach((s) => s());
    },
    subscribe: (s: () => void) => {
      subs.add(s);
      return () => { subs.delete(s); };
    },
    reset: () => { token = 'tok-1'; },
  };
});

const mocks = vi.hoisted(() => ({
  pendingCount: vi.fn(),
  retrySync: vi.fn(),
  checkAppUpdate: vi.fn(),
  startApkDownload: vi.fn(),
  prepareAndLaunch: vi.fn(),
  isTabletShell: vi.fn(),
  listen: vi.fn(),
  unlisten: vi.fn(),
  handler: null as ((event: { payload: Record<string, unknown> }) => void) | null,
}));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: useSyncExternalStore(ws.subscribe, ws.get, ws.get),
    }),
  };
});
vi.mock('@/api/offline', () => ({
  pendingOfflineCountScoped: (...a: unknown[]) => mocks.pendingCount(...a),
  retryOfflineSyncScoped: (...a: unknown[]) => mocks.retrySync(...a),
}));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => mocks.isTabletShell(),
  getShellKind: () => 'tablet',
  setShellKind: vi.fn(),
}));
vi.mock('@/api/updater', () => ({
  checkAppUpdate: (...a: unknown[]) => mocks.checkAppUpdate(...a),
  startApkDownload: (...a: unknown[]) => mocks.startApkDownload(...a),
  prepareAndLaunchUpdate: (...a: unknown[]) => mocks.prepareAndLaunch(...a),
}));
vi.mock('@tauri-apps/api/event', () => ({
  listen: (...a: unknown[]) => mocks.listen(...a),
}));
vi.mock('@/hooks/useVersionStatus', () => ({
  useVersionStatus: () => ({ currentVersion: '0.0.41', buildId: 'test', state: 'latest', availableVersion: null, update: null }),
}));
// The card's fallbacks interpolate JSX child lists for the version badges, which the real
// component refuses without a matching FTL entry; only Localized is replaced.
vi.mock('@fluent/react', async (importOriginal) => {
  const real = (await importOriginal()) as Record<string, unknown>;
  return {
    ...real,
    Localized: ({ children }: { children: React.ReactNode }) => <>{children}</>,
  };
});

import { UpdateSettingsCard } from '@/features/settings/screens/UpdateSettingsCard';

interface Bridge {
  canRequestPackageInstalls?: () => boolean;
  openInstallPermissionSettings?: () => void;
  launchPackageInstaller?: (path: string) => boolean;
}

const ANDROID_ONLY = 'In-app updates are available for Android only.';

function mountCard() {
  return renderWithProvidersSync(<UpdateSettingsCard />, settingsFtl);
}

function setBridge(bridge: Bridge | undefined) {
  (window as unknown as { __kasirmuNative?: Bridge | undefined }).__kasirmuNative = bridge;
}

async function reachAvailable() {
  fireEvent.click(await screen.findByTestId('updater-check-btn'));
  return screen.findByTestId('updater-download-btn');
}

function downloadFixture(overrides: Record<string, unknown> = {}) {
  return {
    updateAvailable: true,
    latestVersion: '0.0.42',
    currentVersion: '0.0.41',
    downloadUrl: 'https://example.test/app.apk',
    sha256: 'a'.repeat(64),
    fileSizeBytes: 12 * 1024 * 1024,
    releaseNotes: '',
    abiMatched: 'universal',
    ...overrides,
  };
}

describe('UpdateSettingsCard — updater state machine', () => {
  beforeEach(() => {
    ws.reset();
    mocks.pendingCount.mockReset().mockResolvedValue(0);
    mocks.retrySync.mockReset().mockResolvedValue(undefined);
    mocks.checkAppUpdate.mockReset().mockResolvedValue(downloadFixture());
    mocks.startApkDownload.mockReset().mockResolvedValue('/cache/updates/kasirmu-0.0.42-universal.apk');
    mocks.prepareAndLaunch.mockReset().mockResolvedValue(undefined);
    mocks.isTabletShell.mockReset().mockReturnValue(true);
    mocks.unlisten.mockReset();
    mocks.handler = null;
    mocks.listen.mockReset().mockImplementation(async (_name: string, handler: typeof mocks.handler) => {
      mocks.handler = handler;
      return mocks.unlisten;
    });
    setBridge(undefined);
  });
  afterEach(() => {
    setBridge(undefined);
  });

  it('survives a bridge whose permission probe throws and still offers the check', async () => {
    setBridge({ canRequestPackageInstalls: () => { throw new Error('bridge exploded'); } });
    mountCard();

    expect(await screen.findByTestId('updater-check-btn')).toBeInTheDocument();
    expect(screen.queryByText('Grant Install Permission')).toBeNull();
  });

  it('reports a refused check with the card copy and retries the check, not a leg', async () => {
    mocks.checkAppUpdate.mockRejectedValue(new Error('plugin: updater io failure at /data/app'));
    mountCard();

    fireEvent.click(await screen.findByTestId('updater-check-btn'));
    expect(await screen.findByText(/Could not check for updates\. Try again\./)).toBeInTheDocument();
    expect(screen.queryByText(/plugin: updater io failure/)).toBeNull();

    mocks.checkAppUpdate.mockClear();
    fireEvent.click(screen.getByTestId('updater-retry-btn'));
    await waitFor(() => expect(mocks.checkAppUpdate).toHaveBeenCalledTimes(1));
  });

  it('does not issue a manifest check without a session token', async () => {
    mountCard();
    mocks.checkAppUpdate.mockClear();
    act(() => { ws.set(null); });

    fireEvent.click(screen.getByTestId('updater-check-btn'));
    await act(async () => { await Promise.resolve(); });
    expect(mocks.checkAppUpdate).not.toHaveBeenCalled();
  });

  it('downloads when the offline count cannot be read', async () => {
    mocks.pendingCount.mockRejectedValue(new Error('db locked'));
    let release: ((path: string) => void) | undefined;
    mocks.startApkDownload.mockReturnValue(new Promise<string>((res) => { release = res; }));
    mountCard();

    fireEvent.click(await reachAvailable());
    fireEvent.click(screen.getByTestId('updater-download-btn'));

    expect(await screen.findByRole('progressbar')).toBeInTheDocument();
    expect(mocks.startApkDownload).toHaveBeenCalledTimes(1);
    await act(async () => { release?.('/cache/updates/app.apk'); });
    expect(await screen.findByText(/Ready to install update/)).toBeInTheDocument();
  });

  it('renders the progress the download event reports', async () => {
    mocks.startApkDownload.mockReturnValue(new Promise<string>(() => {}));
    mountCard();

    fireEvent.click(await reachAvailable());
    fireEvent.click(screen.getByTestId('updater-download-btn'));
    const bar = await screen.findByRole('progressbar');
    expect(bar).toHaveAttribute('aria-valuenow', '0');

    await act(async () => {
      mocks.handler?.({ payload: { percentage: 42.4, speedBytesPerSec: 2 * 1024 * 1024, etaSeconds: 7, receivedBytes: 5 * 1024 * 1024, totalBytes: 12 * 1024 * 1024 } });
    });

    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '42');
    expect(screen.getByText(/Downloading: 42% \(2\.0 MB\/s\)/)).toBeInTheDocument();
    expect(screen.getByText(/Estimated time remaining: 7s/)).toBeInTheDocument();
    expect(mocks.handler).not.toBeNull();
  });

  it('refuses the download on a shell that is no longer the tablet', async () => {
    mountCard();
    const download = await reachAvailable();

    mocks.isTabletShell.mockReturnValue(false);
    fireEvent.click(download);

    expect(await screen.findByText(new RegExp(ANDROID_ONLY.replace('.', '\\.')))).toBeInTheDocument();
    expect(mocks.startApkDownload).not.toHaveBeenCalled();
  });

  it('drops the download progress listener when the card unmounts mid-transfer', async () => {
    mocks.startApkDownload.mockReturnValue(new Promise<string>(() => {}));
    const view = mountCard();

    fireEvent.click(await reachAvailable());
    fireEvent.click(screen.getByTestId('updater-download-btn'));
    await screen.findByRole('progressbar');
    expect(mocks.unlisten).not.toHaveBeenCalled();

    view.unmount();
    expect(mocks.unlisten).toHaveBeenCalledTimes(1);
  });

  it('hands the APK to the installer once, and rewinds to ready when the operator comes back', async () => {
    const launch = vi.fn().mockReturnValue(true);
    const canInstall = vi.fn().mockReturnValue(true);
    setBridge({ launchPackageInstaller: launch, canRequestPackageInstalls: canInstall, openInstallPermissionSettings: vi.fn() });
    mountCard();

    fireEvent.click(await reachAvailable());
    fireEvent.click(screen.getByTestId('updater-download-btn'));
    fireEvent.click(await screen.findByTestId('updater-install-btn'));

    expect(await screen.findByText(/The Android installer is open/)).toBeInTheDocument();
    expect(mocks.prepareAndLaunch).toHaveBeenCalledTimes(1);
    expect(launch).toHaveBeenCalledWith('/cache/updates/kasirmu-0.0.42-universal.apk');

    // A return from the installer while the activity is still hidden must not rewind.
    await act(async () => {
      Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(screen.getByText(/The Android installer is open/)).toBeInTheDocument();

    // Coming back grants nothing new; the permission is re-read and the step rewinds.
    await act(async () => {
      Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });
      canInstall.mockReturnValue(false);
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(await screen.findByText('Grant Install Permission')).toBeInTheDocument();
    expect(screen.queryByText(/The Android installer is open/)).toBeNull();
  });

  it('refuses the download when the session lapses while the option is on screen', async () => {
    mountCard();
    const download = await reachAvailable();

    act(() => { ws.set(null); });
    fireEvent.click(download);
    await act(async () => { await Promise.resolve(); });

    // The gate has no token to count with, so it lets the action run; the download
    // leg's own guard then refuses rather than starting a transfer it cannot resume.
    expect(mocks.startApkDownload).not.toHaveBeenCalled();
    expect(screen.getByTestId('updater-download-btn')).toBeInTheDocument();
  });

  it('refuses the install when the session lapses after the APK is on disk', async () => {
    setBridge({ canRequestPackageInstalls: () => true, launchPackageInstaller: vi.fn().mockReturnValue(true) });
    mountCard();

    fireEvent.click(await reachAvailable());
    fireEvent.click(screen.getByTestId('updater-download-btn'));
    const install = await screen.findByTestId('updater-install-btn');

    act(() => { ws.set(null); });
    fireEvent.click(install);
    await act(async () => { await Promise.resolve(); });

    expect(mocks.prepareAndLaunch).not.toHaveBeenCalled();
    expect(screen.getByTestId('updater-install-btn')).toBeInTheDocument();
  });

  it('does not drain the offline queue when the session has gone', async () => {
    mocks.pendingCount.mockResolvedValue(3);
    mountCard();

    fireEvent.click(await reachAvailable());
    fireEvent.click(screen.getByTestId('updater-download-btn'));
    await screen.findByTestId('updater-offline-sync-btn');

    act(() => { ws.set(null); });
    fireEvent.click(screen.getByTestId('updater-offline-sync-btn'));
    await act(async () => { await Promise.resolve(); });

    expect(mocks.retrySync).not.toHaveBeenCalled();
    expect(screen.getByTestId('updater-offline-sync-btn')).toBeInTheDocument();
    expect(mocks.startApkDownload).not.toHaveBeenCalled();
  });
});
