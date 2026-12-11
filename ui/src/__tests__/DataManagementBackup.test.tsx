import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import DataManagementScreen from '@/features/settings/DataManagementScreen';
import { HARNESS_SESSION_TOKEN } from '@/__tests__/test-utils/harnessDefaults';
// Overridden per-test through vi.mocked, the pattern ui/src/test-setup.ts:136 documents.
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { isTabletShell } from '@/utils/shellKind';

// ── Shared mocks ─────────────────────────────────────────────────

const mockGetBackupStatus = vi.fn();
const mockCreateBackup = vi.fn();
// Separate fns rather than delegating to the unscoped pair: with one shared mock, an assertion
// like `expect(mockCreateBackup).toHaveBeenCalled()` passes whichever command the component
// chose, so the security property -- that the permission-checked variant ran -- would be
// unasserted. Distinct mocks let the tests below name the path they require.
const mockGetBackupStatusScoped = vi.fn();
const mockCreateBackupScoped = vi.fn();
const mockExportData = vi.fn();
const mockImportPreview = vi.fn();
const mockImportData = vi.fn();
const mockPickExportPath = vi.fn();
const mockPickImportFile = vi.fn();
// The tablet's own backup door. Without these two exports the mocked module has no such
// name, so the tablet cases below would throw "No createBackupTo export is defined on the
// @/api/data mock" instead of asserting which command ran -- the same hard error the
// getBackupStatusScoped note below records.
const mockPickBackupPath = vi.fn();
const mockCreateBackupTo = vi.fn();

vi.mock('@/api/data', () => ({
  getBackupStatus: () => mockGetBackupStatus(),
  createBackup: () => mockCreateBackup(),
  // DataManagementScreen now routes through the scoped twins when a session token is present --
  // they enforce permissions::DATA_EXPORT, which the unscoped commands do not at all. Without
  // these exports the mocked module has no such name and every render throws "No
  // getBackupStatusScoped export is defined on the @/api/data mock", a hard error that fails all
  // 29 tests in this pair rather than only the scoped ones. Same defect as the branding mock
  // (bf257ece), WeightScaleWidget (65971d0f), useBarcodeScanner (0b7f9e18), ScaleIndicator
  // (29bb5586) and useWarehouseScanner. Delegates to the same fns so a test asserting either
  // path sees one value.
  getBackupStatusScoped: (token: string) => mockGetBackupStatusScoped(token),
  createBackupScoped: (token: string) => mockCreateBackupScoped(token),
  exportData: (args: unknown) => mockExportData(args),
  importPreview: (filePath: string, password: string) => mockImportPreview(filePath, password),
  importData: (filePath: string, password: string) => mockImportData(filePath, password),
  pickExportPath: () => mockPickExportPath(),
  pickImportFile: () => mockPickImportFile(),
  pickBackupPath: () => mockPickBackupPath(),
  createBackupTo: (token: string, path: string) => mockCreateBackupTo(token, path),
}));

// Which shell is rendering. Mocked rather than driven through setShellKind because the
// module holds one non-reactive value per bundle (utils/shellKind.ts:14) and the real
// default is 'desktop', so a default of `false` here reproduces today's behaviour for
// every case above and lets the tablet cases below flip it per-test.
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: vi.fn().mockReturnValue(false),
}));

const mockAddToast = vi.fn();

vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast }),
}));

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({
    l10n: {
      getString: (id: string, args?: Record<string, unknown>) => {
        if (args) return `${id} ${JSON.stringify(args)}`;
        return id;
      },
    },
  }),
  Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, shadow }: { children: React.ReactNode; shadow?: string }) => (
    <div data-testid="card" data-shadow={shadow}>{children}</div>
  ),
}));

vi.mock('@/components/Button', () => ({
  Button: ({ children, onClick, variant, disabled, loading }: {
    children: React.ReactNode; onClick?: () => void; variant?: string;
    disabled?: boolean; loading?: boolean;
  }) => (
    <button onClick={onClick} className={`btn btn--${variant ?? 'primary'}`}
      disabled={disabled || loading} data-loading={loading || undefined}>
      {children}
    </button>
  ),
}));

vi.mock('@/components/Spinner', () => ({
  Spinner: ({ size }: { size?: string }) => (
    <div data-testid="spinner" data-size={size}>Loading…</div>
  ),
}));

// ── Default API responses ────────────────────────────────────────

const defaultBackupStatus = { last_backup: null, last_backup_size: null };

beforeEach(() => {
  mockGetBackupStatus.mockResolvedValue(defaultBackupStatus);
  mockCreateBackup.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
  // Configured in parallel rather than by delegating the scoped mock to the unscoped one: a
  // mirror (`mockImplementation(() => mockGetBackupStatus())`) registers a call on the unscoped
  // spy, which makes `expect(mockGetBackupStatus).not.toHaveBeenCalled()` unprovable and would
  // have quietly defeated the point of asserting which command ran.
  mockGetBackupStatusScoped.mockResolvedValue(defaultBackupStatus);
  mockCreateBackupScoped.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
  mockExportData.mockResolvedValue({ path: '/exports/export_2026.kasirpkg', size_bytes: 524_288, types: [] });
  mockImportPreview.mockResolvedValue({
    store_name: 'Test Store', app_version: '0.0.4',
    created_at: new Date('2026-01-15').toISOString(),
    types: [], product_count: 0, category_count: 0, sale_count: 0,
    customer_count: 0, user_count: 0, setting_count: 0,
  });
  mockImportData.mockResolvedValue({
    productsImported: 0, categoriesImported: 0, salesImported: 0,
    customersImported: 0, usersImported: 0, settingsImported: 0,
  });
  mockPickExportPath.mockResolvedValue('/exports/test.kasirpkg');
  mockPickImportFile.mockResolvedValue('/imports/test.kasirpkg');
  mockPickBackupPath.mockResolvedValue('/cache/backup-1.db');
  mockCreateBackupTo.mockResolvedValue({ path: '/sdcard/chosen.db', size_bytes: 12_582_912 });
  mockAddToast.mockReturnValue(undefined);
  // Default the shell to desktop: clearAllMocks does not reset a mockReturnValue, so a
  // tablet case below would otherwise leak its shell into every later test.
  vi.mocked(isTabletShell).mockReturnValue(false);
});

// ── Helpers ──────────────────────────────────────────────────────

async function clickTab(label: string) {
  const user = userEvent.setup();
  const tabs = screen.getAllByRole('tab');
  const tab = tabs.find((t) => t.textContent?.includes(label));
  if (!tab) throw new Error(`Tab "${label}" not found`);
  await user.click(tab);
}

describe('DataManagement — Backup', () => {
  it('shows "Never" when no backup has been created', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => {
      expect(screen.getByText('data-mgmt-backup-never')).toBeInTheDocument();
    });
  });

  it('shows last backup time when a backup exists', async () => {
    mockGetBackupStatus.mockResolvedValue({
      last_backup: '2026-07-13 14:30:00', last_backup_size: '12.0 MB',
    });
    mockGetBackupStatusScoped.mockResolvedValue({
      last_backup: '2026-07-13 14:30:00', last_backup_size: '12.0 MB',
    });
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => {
      expect(screen.getByText('2026-07-13 14:30:00')).toBeInTheDocument();
    });
  });

  it('shows backup size when available', async () => {
    mockGetBackupStatus.mockResolvedValue({
      last_backup: '2026-07-13 14:30:00', last_backup_size: '15.7 MB',
    });
    mockGetBackupStatusScoped.mockResolvedValue({
      last_backup: '2026-07-13 14:30:00', last_backup_size: '15.7 MB',
    });
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => expect(screen.getByText('15.7 MB')).toBeInTheDocument());
  });

  it('calls createBackup when "Create backup now" is clicked', async () => {
    const user = userEvent.setup();
    mockCreateBackup.mockReturnValue(new Promise(() => {}));
    mockCreateBackupScoped.mockReturnValue(new Promise(() => {}));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => expect(screen.getByText('Create backup now')).toBeInTheDocument());
    await user.click(screen.getByText('Create backup now'));
    // Was `expect(mockCreateBackup).toHaveBeenCalled()`. The harness provides a session token
    // (test-setup.ts:161 -> HARNESS_SESSION_TOKEN), so the screen takes the permission-checked
    // path and the unscoped mock is never called -- the old assertion only passed while the
    // scoped mock delegated to it. Asserting the scoped command is the whole point: create_backup
    // writes a full copy of the database and enforces nothing, while create_backup_scoped
    // requires permissions::DATA_EXPORT.
    expect(mockCreateBackupScoped).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN);
    expect(mockCreateBackup).not.toHaveBeenCalled();
  });

  it('reads backup status through the scoped command, passing the session token', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    expect(mockGetBackupStatusScoped).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN);
    expect(mockGetBackupStatus).not.toHaveBeenCalled();
  });

  it('shows "Backing up…" text while backup is in progress', async () => {
    const user = userEvent.setup();
    mockCreateBackup.mockReturnValue(new Promise(() => {}));
    mockCreateBackupScoped.mockReturnValue(new Promise(() => {}));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => expect(screen.getByText('Create backup now')).toBeInTheDocument());
    await user.click(screen.getByText('Create backup now'));
    await waitFor(() => expect(screen.getByText('Backing up…')).toBeInTheDocument());
  });

  it('updates last backup time on backup success', async () => {
    const user = userEvent.setup();
    mockCreateBackup.mockResolvedValue({ path: '/backups/backup_now.db', size_bytes: 5_000_000 });
    mockCreateBackupScoped.mockResolvedValue({ path: '/backups/backup_now.db', size_bytes: 5_000_000 });
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => expect(screen.getByText('Create backup now')).toBeInTheDocument());
    await user.click(screen.getByText('Create backup now'));
    await waitFor(() => {
      expect(screen.getByText('4.8 MB')).toBeInTheDocument();
      expect(screen.queryByText('data-mgmt-backup-never')).not.toBeInTheDocument();
    });
  });

  it('shows success toast on backup success', async () => {
    const user = userEvent.setup();
    mockCreateBackup.mockResolvedValue({ path: '/backups/backup_now.db', size_bytes: 5_000_000 });
    mockCreateBackupScoped.mockResolvedValue({ path: '/backups/backup_now.db', size_bytes: 5_000_000 });
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => expect(screen.getByText('Create backup now')).toBeInTheDocument());
    await user.click(screen.getByText('Create backup now'));
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'data-mgmt-toast-backup-success', type: 'success' }),
      );
    });
  });

  it('shows error toast on backup failure', async () => {
    const user = userEvent.setup();
    mockCreateBackup.mockRejectedValue(new Error('Disk full'));
    mockCreateBackupScoped.mockRejectedValue(new Error('Disk full'));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => expect(screen.getByText('Create backup now')).toBeInTheDocument());
    await user.click(screen.getByText('Create backup now'));
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'data-mgmt-toast-backup-fail', type: 'error' }),
      );
    });
    expect(screen.queryByText('Backing up…')).not.toBeInTheDocument();
  });

  // ── Three states, two of them honest ───────────────────────────
  // "Never" is a compliance claim: it asserts that no snapshot exists. A read that
  // FAILED cannot support it, and the toast that used to say so expires after a few
  // seconds while the null does not. Pinned in BOTH directions, because a fix that
  // rendered "unknown" on every path would only replace one false claim with another.
  it('does not render "never" when the backup-status read FAILS', async () => {
    mockGetBackupStatus.mockRejectedValue(new Error('IPC unavailable'));
    mockGetBackupStatusScoped.mockRejectedValue(new Error('IPC unavailable'));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => {
      expect(screen.getByText('data-mgmt-toast-backup-status-fail')).toBeInTheDocument();
    });
    expect(screen.queryByText('data-mgmt-backup-never')).not.toBeInTheDocument();
  });

  it('still renders "never" when the read ANSWERS that no backup exists', async () => {
    // The beforeEach default already resolves { last_backup: null } -- an answered-empty
    // read, which is a real state and must keep looking exactly the way it does today.
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => {
      expect(screen.getByText('data-mgmt-backup-never')).toBeInTheDocument();
    });
    expect(screen.queryByText('data-mgmt-toast-backup-status-fail')).not.toBeInTheDocument();
  });

  it('handles getBackupStatus failure gracefully', async () => {
    // The body used to end with expect(getByText('data-mgmt-backup-never')) -- the suite PINNED
    // the collapse: a failed read had to render the same compliance claim as an answered-empty
    // one. Graceful now means both halves: the toast still fires, and the panel declines to
    // claim 'never'.
    mockGetBackupStatus.mockRejectedValue(new Error('Network error'));
    mockGetBackupStatusScoped.mockRejectedValue(new Error('Network error'));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
    await clickTab('Backup');
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'data-mgmt-toast-backup-status-fail', type: 'error' }),
      );
    });
    expect(screen.getByText('data-mgmt-toast-backup-status-fail')).toBeInTheDocument();
    expect(screen.queryByText('data-mgmt-backup-never')).not.toBeInTheDocument();
  });
});

// ── KNOWN-HAZARD PIN ───────────────────────────────────────────────────

/**
 * What the screen does TODAY with no workspace session token: it calls the
 * UNGATED pair, which checks no permission at all, so permissions::DATA_EXPORT is
 * skipped on a path a human clicks. Recorded, not endorsed.
 *
 * The state is reachable in a normal install, not a corner: the token is minted
 * only when an instance is resolvable, so ui/src/contexts/WorkspaceContext.tsx
 * :469-473 returns without ever minting one and :463 returns without a user id,
 * while :215, :274, :319 and :507 null an EXISTING token with this screen still
 * mounted. The page's own requiredRole: 'owner' gate does not cover it either,
 * because AppShell.tsx:368 reads session?.role_name — a different credential.
 *
 * Every other test in this file was blind to it: ui/src/test-setup.ts:161 seeds
 * HARNESS_SESSION_TOKEN for all renders, so all of them take the gated path.
 *
 * IF BACKUP GATING LANDS, INVERT THIS TEST, DO NOT DELETE IT. Once
 * create_backup / get_backup_status enforce the permission in Rust (see event
 * backup_ungated_no_session in crates/kasirmu-bridge/src/data.rs), or the screen stops
 * calling them tokenlessly, flip these expectations to the scoped names or to a
 * refusal. A flipped test keeps recording the decision; a deleted one leaves the
 * fix as unobserved as the hole was.
 */
describe('DataManagement — Backup with NO session token (known hazard, not a goal)', () => {
  it('calls the UNGATED backup pair when no session token exists', async () => {
    const user = userEvent.setup();
    // Nothing else in this file ever reaches the unscoped mocks, so this is the
    // first test whose call counts could be polluted in either direction.
    vi.clearAllMocks();
    mockGetBackupStatus.mockResolvedValue(defaultBackupStatus);
    mockGetBackupStatusScoped.mockResolvedValue(defaultBackupStatus);
    mockCreateBackup.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
    mockCreateBackupScoped.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
    const harnessWorkspace = useWorkspace();
    vi.mocked(useWorkspace).mockReturnValue({ ...harnessWorkspace, sessionToken: null });
    try {
      render(<DataManagementScreen />);
      await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
      // Mount path: the else branch of the ternary in DataManagementScreen.tsx.
      // Messages name the command, so a red run says which door was used instead
      // of saying "a spy was not called".
      expect(
        mockGetBackupStatus,
        "expected the UNGATED get_backup_status (checks no permission) to be the command called",
      ).toHaveBeenCalled();
      expect(
        mockGetBackupStatusScoped,
        "expected get_backup_status_scoped NOT to run; a call there means DATA_EXPORT was checked",
      ).not.toHaveBeenCalled();

      await clickTab('Backup');
      await waitFor(() => expect(screen.getByText('Create backup now')).toBeInTheDocument());
      await user.click(screen.getByText('Create backup now'));
      await waitFor(() => expect(mockCreateBackup).toHaveBeenCalled());
      expect(
        mockCreateBackup,
        "expected the UNGATED create_backup (writes a full db copy, checks nothing) to be the command called",
      ).toHaveBeenCalled();
      expect(
        mockCreateBackupScoped,
        "expected create_backup_scoped NOT to run; a call there means DATA_EXPORT was checked",
      ).not.toHaveBeenCalled();
    } finally {
      vi.mocked(useWorkspace).mockReturnValue(harnessWorkspace);
    }
  });
});

// ── TABLET: never ask for a name the tablet does not register ──────────────
//
// `get_backup_status` / `get_backup_status_scoped` are DESKTOP-registered only
// (apps/desktop-tauri/src/commands/data.rs:36-37/:133, lib.rs:964-965). apps/mobile-tauri
// defines and registers neither, so on the tablet shell the invoke rejects with an
// unknown-command error, the catch fires a spurious failure toast, and the panel claims
// a failed read on every mount. These cases fail if that call ever comes back.
//
// They are mock-level by necessity -- a unit test cannot load a second Tauri binary --
// so the mocks are the tablet's real surface: `pickBackupPath` and `createBackupTo`
// are the only two names this file exposes that the tablet registers
// (apps/mobile-tauri/src/lib.rs:1143 AS OF 697192c46).
describe('DataManagement — Backup on the TABLET shell', () => {
  // Named as a hook because it IS one: it reads the seeded value through
  // useWorkspace() before overriding the mock. react-hooks/rules-of-hooks requires
  // any function that calls a hook to start with "use" -- under the plain name
  // tabletWith (44c06dc55) the UI lint job failed on this line. The callers are
  // test bodies, the same position the case above reads the harness from at :355.
  const useTabletHarness = (sessionToken: string | null) => {
    vi.mocked(isTabletShell).mockReturnValue(true);
    const harnessWorkspace = useWorkspace();
    vi.mocked(useWorkspace).mockReturnValue({ ...harnessWorkspace, sessionToken });
    return harnessWorkspace;
  };

  // One case per token state rather than a loop in one test: each render must unmount
  // before the next, and two mounted screens make getByText('Backup') ambiguous.
  it.each([
    ['a session token', HARNESS_SESSION_TOKEN],
    ['no session token', null],
  ])('does NOT invoke get_backup_status or its scoped twin with %s', async (_label, token) => {
    vi.clearAllMocks();
    mockGetBackupStatus.mockResolvedValue(defaultBackupStatus);
    mockGetBackupStatusScoped.mockResolvedValue(defaultBackupStatus);
    const harnessWorkspace = useTabletHarness(token);
    try {
      render(<DataManagementScreen />);
      await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
      // The regression this pins: on the tablet the hook used to run
      // `getBackupStatus()` / `getBackupStatusScoped()` -- names that exist only in the
      // desktop binary -- so the invoke rejected and the catch reported a failure the
      // operator could do nothing about.
      expect(
        mockGetBackupStatusScoped,
        'the tablet registers no get_backup_status_scoped; this call is an unknown command there',
      ).not.toHaveBeenCalled();
      expect(
        mockGetBackupStatus,
        'the tablet registers no get_backup_status; this call is an unknown command there',
      ).not.toHaveBeenCalled();
    } finally {
      vi.mocked(useWorkspace).mockReturnValue(harnessWorkspace);
    }
  });

  it('renders the honest not-answered state, never the "Never" compliance claim', async () => {
    vi.clearAllMocks();
    mockGetBackupStatus.mockResolvedValue(defaultBackupStatus);
    mockGetBackupStatusScoped.mockResolvedValue(defaultBackupStatus);
    const harnessWorkspace = useTabletHarness(HARNESS_SESSION_TOKEN);
    try {
      render(<DataManagementScreen />);
      await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
      await clickTab('Backup');
      await waitFor(() => {
        // `undefined` = the read never answered. BackupSection renders the failure
        // string for it, NOT 'data-mgmt-backup-never' -- which would assert that this
        // store has no snapshot, a claim no tablet command can support.
        expect(screen.getByText('data-mgmt-toast-backup-status-fail')).toBeInTheDocument();
      });
      expect(screen.queryByText('data-mgmt-backup-never')).not.toBeInTheDocument();
    } finally {
      vi.mocked(useWorkspace).mockReturnValue(harnessWorkspace);
    }
  });

  it('takes a backup through create_backup_to and never through the desktop pair', async () => {
    const user = userEvent.setup();
    vi.clearAllMocks();
    mockGetBackupStatus.mockResolvedValue(defaultBackupStatus);
    mockGetBackupStatusScoped.mockResolvedValue(defaultBackupStatus);
    mockPickBackupPath.mockResolvedValue('/cache/backup-1.db');
    mockCreateBackupTo.mockResolvedValue({ path: '/sdcard/chosen.db', size_bytes: 12_582_912 });
    mockCreateBackup.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
    mockCreateBackupScoped.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
    const harnessWorkspace = useTabletHarness(HARNESS_SESSION_TOKEN);
    try {
      render(<DataManagementScreen />);
      await waitFor(() => expect(screen.getByText('Backup')).toBeInTheDocument());
      await clickTab('Backup');
      await waitFor(() => expect(screen.getByText('Create backup now')).toBeInTheDocument());
      await user.click(screen.getByText('Create backup now'));
      await waitFor(() => {
        expect(mockCreateBackupTo).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN, '/cache/backup-1.db');
      });
      // The two desktop names are unregistered on the tablet for the same reason the
      // status read is: create_backup writes to default_backup_path, which on Android
      // is private storage the operator cannot open.
      expect(mockCreateBackup).not.toHaveBeenCalled();
      expect(mockCreateBackupScoped).not.toHaveBeenCalled();
    } finally {
      vi.mocked(useWorkspace).mockReturnValue(harnessWorkspace);
    }
  });
});
