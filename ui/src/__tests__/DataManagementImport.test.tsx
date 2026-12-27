import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import DataManagementScreen from '@/features/settings/DataManagementScreen';

// ── Shared mocks ─────────────────────────────────────────────────

const mockGetBackupStatus = vi.fn();
const mockCreateBackup = vi.fn();
const mockExportData = vi.fn();
const mockImportPreview = vi.fn();
const mockImportData = vi.fn();
const mockPickExportPath = vi.fn();
const mockPickImportFile = vi.fn();

vi.mock('@/api/data', () => ({
  getBackupStatus: () => mockGetBackupStatus(),
  createBackup: () => mockCreateBackup(),
  // DataManagementScreen routes through these whenever a session token is present (the harness
  // supplies one), and a missing mock export is a hard error that fails every test in the file
  // rather than only the scoped ones. See DataManagementBackup.test.tsx for the full rationale.
  getBackupStatusScoped: (token: string) => mockGetBackupStatus(token),
  createBackupScoped: (token: string) => mockCreateBackup(token),
  exportData: (args: unknown) => mockExportData(args),
  importPreview: (filePath: string, password: string) => mockImportPreview(filePath, password),
  importData: (filePath: string, password: string) => mockImportData(filePath, password),
  pickExportPath: () => mockPickExportPath(),
  pickImportFile: () => mockPickImportFile(),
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
const defaultImportPreviewResult = {
  store_name: 'Test Store', app_version: '0.0.4',
  created_at: new Date('2026-01-15').toISOString(),
  types: ['products', 'categories', 'sales'],
  product_count: 120, category_count: 12, sale_count: 500,
  customer_count: 50, user_count: 5, setting_count: 8,
  header_authenticated: true,
};
// Wire shape: the bridge DTO derives Serialize with NO rename_all, so every key
// is snake_case (same trap api/data.ts documents for the restore DTOs). The
// camelCase fixture that stood here made the summary sum NaN, which is why no
// test ever saw what the done card printed.
const defaultImportDataResult = {
  products_imported: 120, categories_imported: 12, sales_imported: 500, sales_skipped: 0,
  customers_imported: 50, users_imported: 5, settings_imported: 8,
};

beforeEach(() => {
  mockGetBackupStatus.mockResolvedValue(defaultBackupStatus);
  mockCreateBackup.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
  mockExportData.mockResolvedValue({ path: '/exports/export_2026.kasirpkg', size_bytes: 524_288, types: [] });
  mockImportPreview.mockResolvedValue(defaultImportPreviewResult);
  mockImportData.mockResolvedValue(defaultImportDataResult);
  mockPickExportPath.mockResolvedValue('/exports/test.kasirpkg');
  mockPickImportFile.mockResolvedValue('/imports/test.kasirpkg');
  mockAddToast.mockReturnValue(undefined);
});

// ── Helpers ──────────────────────────────────────────────────────

async function clickTab(label: string) {
  const user = userEvent.setup();
  const tabs = screen.getAllByRole('tab');
  const tab = tabs.find((t) => t.textContent?.includes(label));
  if (!tab) throw new Error(`Tab "${label}" not found`);
  await user.click(tab);
}

async function confirmImportDialog(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByText('Confirm'));
}

describe('DataManagement — Import', () => {
  // ═══════════════════════════════════════════════════════════════
  // Import wizard — file selection
  // ═══════════════════════════════════════════════════════════════

  it('renders "Browse files…" button in import tab', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    expect(screen.getByText('Browse files…')).toBeInTheDocument();
  });

  it('calls pickImportFile when "Browse files…" is clicked', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    expect(mockPickImportFile).toHaveBeenCalled();
  });

  it('moves to analysing step when a file is selected', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => {
      expect(screen.getByText('Analyse backup file')).toBeInTheDocument();
      expect(screen.getByText('/imports/test.kasirpkg')).toBeInTheDocument();
    });
  });

  it('does nothing when file picker returns null', async () => {
    const user = userEvent.setup();
    mockPickImportFile.mockResolvedValue(null);
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    expect(screen.getByText('Select a backup file')).toBeInTheDocument();
  });

  it('shows error toast when file picker throws', async () => {
    const user = userEvent.setup();
    mockPickImportFile.mockRejectedValue(new Error('Permission denied'));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'data-mgmt-toast-file-picker-fail', type: 'error' }),
      );
    });
  });

  // ═══════════════════════════════════════════════════════════════
  // Import wizard — analysis
  // ═══════════════════════════════════════════════════════════════

  it('disables "Analyse file" button when password is empty', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => {
      const analyseBtn = screen.getByText('Analyse file').closest('button')!;
      expect(analyseBtn).toBeDisabled();
    });
  });

  it('enables "Analyse file" button when password is entered', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => {
      expect(screen.getByText('Analyse backup file')).toBeInTheDocument();
    });
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const analyseBtn = screen.getByText('Analyse file').closest('button')!;
    expect(analyseBtn).not.toBeDisabled();
  });

  it('cancel returns to file selection from analyse step', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => {
      expect(screen.getByText('Analyse backup file')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Cancel'));
    expect(screen.getByText('Select a backup file')).toBeInTheDocument();
  });

  it('shows preview with metadata on successful analysis', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => {
      expect(screen.getByText('Analyse backup file')).toBeInTheDocument();
    });
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => {
      expect(screen.getByText('Preview import')).toBeInTheDocument();
      expect(screen.getByText('Test Store')).toBeInTheDocument();
      expect(screen.getByText('0.0.4')).toBeInTheDocument();
    });
  });

  it('shows error on analysis failure', async () => {
    const user = userEvent.setup();
    mockImportPreview.mockRejectedValue(new Error('Wrong password'));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => {
      expect(screen.getByText('Analyse backup file')).toBeInTheDocument();
    });
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'wrongpwd');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => {
      expect(screen.getByRole('alert')).toBeInTheDocument();
      expect(screen.getByText('data-mgmt-toast-import-fail')).toBeInTheDocument();
    });
  });

  // ═══════════════════════════════════════════════════════════════
  // Import wizard — import execution
  // ═══════════════════════════════════════════════════════════════

  it('renders "Start import" button in preview step', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Start import')).toBeInTheDocument());
  });

  it('shows importing state and spinner after clicking "Start import"', async () => {
    const user = userEvent.setup();
    mockImportData.mockReturnValue(new Promise(() => {}));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Start import')).toBeInTheDocument());
    await user.click(screen.getByText('Start import'));
    await confirmImportDialog(user);
    await waitFor(() => expect(screen.getByTestId('spinner')).toBeInTheDocument());
  });

  it('shows "Import complete" on import success', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Start import')).toBeInTheDocument());
    await user.click(screen.getByText('Start import'));
    await confirmImportDialog(user);
    await waitFor(() => expect(screen.getByText('Import complete')).toBeInTheDocument());
  });

  it('shows success toast on import completion', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Start import')).toBeInTheDocument());
    await user.click(screen.getByText('Start import'));
    await confirmImportDialog(user);
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'data-mgmt-toast-import-success', type: 'success' }),
      );
    });
  });

  it('shows error toast on import failure', async () => {
    const user = userEvent.setup();
    mockImportData.mockRejectedValue(new Error('Disk full'));
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Start import')).toBeInTheDocument());
    await user.click(screen.getByText('Start import'));
    await confirmImportDialog(user);
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'data-mgmt-toast-import-fail', type: 'error' }),
      );
    });
    expect(screen.getByText('Preview import')).toBeInTheDocument();
  });

  it('resets import state when "New import" is clicked after completion', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Start import')).toBeInTheDocument());
    await user.click(screen.getByText('Start import'));
    await confirmImportDialog(user);
    await waitFor(() => expect(screen.getByText('New import')).toBeInTheDocument());
    await user.click(screen.getByText('New import'));
    await waitFor(() => expect(screen.getByText('Select a backup file')).toBeInTheDocument());
  });

  // ═══════════════════════════════════════════════════════════════
  // M10b — a v1 package's header is NOT authenticated
  // ═══════════════════════════════════════════════════════════════

  async function analysePreview(
    user: ReturnType<typeof userEvent.setup>,
    headerAuthenticated: boolean,
  ) {
    mockImportPreview.mockResolvedValue({
      ...defaultImportPreviewResult,
      header_authenticated: headerAuthenticated,
    });
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    await user.type(screen.getByLabelText('Decryption password'), 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Preview import')).toBeInTheDocument());
  }

  it('warns that a v1 package header is unauthenticated, and still allows the import', async () => {
    const user = userEvent.setup();
    await analysePreview(user, false);
    const warning = screen.getByTestId('import-header-unauthenticated');
    // All three facts the operator needs: legacy format, header not
    // authenticated, tampering undetectable.
    expect(warning.textContent).toMatch(/Legacy package format/);
    expect(warning.textContent).toMatch(/not authenticated/);
    expect(warning.textContent).toMatch(/tampering with them cannot be detected/);
    // A WARNING, not a block: a v1 file is legitimate, so the import still starts.
    expect(screen.getByText('Start import')).toBeInTheDocument();
  });

  it('does not warn when the package header is authenticated (v2)', async () => {
    const user = userEvent.setup();
    await analysePreview(user, true);
    expect(screen.queryByTestId('import-header-unauthenticated')).toBeNull();
  });
});

// ═══════════════════════════════════════════════════════════════════
// The summary is the command's answer, not an invented one
// ═══════════════════════════════════════════════════════════════════

describe('DataManagement — import summary honesty', () => {
  async function runImport(user: ReturnType<typeof userEvent.setup>) {
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Start import')).toBeInTheDocument());
    await user.click(screen.getByText('Start import'));
    await confirmImportDialog(user);
  }

  it('reports the rows the command wrote and the sales it left untouched', async () => {
    // A re-import into a store that already holds every sale: the command writes
    // the catalogue rows and SKIPS all 500 sales. Reading a skip as a write is
    // the defect the CLI lane fixed in CLI-IMPORT-SKIPPED-SALES-COUNT-01.
    const user = userEvent.setup();
    mockImportData.mockResolvedValue({
      products_imported: 120, categories_imported: 12,
      sales_imported: 0, sales_skipped: 500,
      customers_imported: 50, users_imported: 5, settings_imported: 8,
    });
    await runImport(user);
    await waitFor(() => expect(screen.getByTestId('import-done-written')).toBeInTheDocument());
    expect(screen.getByTestId('import-done-written').textContent).toContain('"count":195');
    expect(screen.getByTestId('import-done-sales-skipped').textContent).toContain('"count":500');
    // The fabricated breakdown ("0 updated, 0 skipped") must be gone: nothing
    // reports an update count, so the screen must not print one.
    expect(screen.queryByText(/data-mgmt-import-done-summary/)).toBeNull();
    expect(screen.queryByText(/All data has been imported successfully/)).toBeNull();
  });

  it('says how many rows the package carries instead of guessing a new/updated split', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const pwInput = screen.getByLabelText('Decryption password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByTestId('import-package-rows')).toBeInTheDocument());
    // 120 products + 12 categories + 500 sales + 50 customers + 5 users + 8 settings
    expect(screen.getByTestId('import-package-rows').textContent).toContain('"count":695');
    expect(screen.getByTestId('import-overwrite-note')).toBeInTheDocument();
    // The in-flight card used to print "New items / Updated / Skipped" — two of the
    // three counters hardcoded to 0. Nothing may claim that split while the import runs,
    // so hold the import open and read the card it renders meanwhile.
    mockImportData.mockReturnValue(new Promise(() => {}));
    await user.click(screen.getByText('Start import'));
    await confirmImportDialog(user);
    await waitFor(() => expect(screen.getByTestId('spinner')).toBeInTheDocument());
    expect(document.querySelector('.data-mgmt-dry-run')).toBeNull();
  });

  it('reveals and re-hides the decryption password from the eye toggle', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    const input = document.getElementById('import-password') as HTMLInputElement;
    expect(input.type).toBe('password');
    const toggle = document.querySelector('.data-mgmt-password-toggle') as HTMLElement;
    await user.click(toggle);
    expect(input.type, 'the eye reveals the password').toBe('text');
    await user.click(toggle);
    expect(input.type, 'and hides it again').toBe('password');
  });

  it('keeps the import on its confirmation when the operator cancels it', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Import')).toBeInTheDocument());
    await clickTab('Import');
    await user.click(screen.getByText('Browse files…'));
    await waitFor(() => expect(screen.getByText('Analyse backup file')).toBeInTheDocument());
    await user.type(screen.getByLabelText('Decryption password'), 'password123');
    await user.click(screen.getByText('Analyse file'));
    await waitFor(() => expect(screen.getByText('Preview import')).toBeInTheDocument());
    await user.click(screen.getByText('Start import'));
    // The confirm dialog lives OUTSIDE the import panel (DataManagementScreen.tsx:118-125),
    // so its Cancel is the only thing that keeps a stray tap from rewriting the store.
    // NOTE: this file mocks @/components/Button, which drops the ConfirmDialog's
    // data-testid props, so the footer controls are addressed by their label text.
    const before = mockImportData.mock.calls.length;
    // The panel's own Cancel is on screen too (the analyse step), so the dialog's
    // footer is addressed inside the overlay.
    const overlay = document.querySelector('.modal-overlay') as HTMLElement;
    await user.click(within(overlay).getByText('Cancel'));
    await waitFor(() => expect(document.querySelector('.modal-overlay')).toBeNull());
    expect(mockImportData.mock.calls.length, 'cancelling writes nothing').toBe(before);
  });
});
