import { afterEach, describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import DataManagementScreen from '@/features/settings/DataManagementScreen';
import { useAdminGate } from '@/contexts/SubscriptionContext';
import type * as SubscriptionContextModule from '@/contexts/SubscriptionContext';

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
  // See DataManagementBackup.test.tsx for why both twins must be exported: the screen calls
  // them whenever a session token is present, and a missing mock export is a hard error that
  // takes down every test in the file, not just the scoped ones.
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

// §B gate: defaults OPEN for the regular screen tests; the gate test
// overrides per-test. AdminLockedFeature strings resolve through the
// @fluent/react mock below (mockStrings entry).
vi.mock('@/contexts/SubscriptionContext', async (importOriginal) => {
  const actual = await importOriginal<typeof SubscriptionContextModule>();
  return {
    ...actual,
    useAdminGate: vi.fn().mockReturnValue({ locked: false, state: 'active' }),
  };
});
const adminGate = vi.mocked(useAdminGate);

vi.mock('@fluent/react', () => {
  const mockStrings: Record<string, string> = {
    'admin-locked-title': 'Administrative features locked',
    'data-mgmt-export-select-all': 'Select all / none',
    'data-mgmt-type-products': 'Products',
    'data-mgmt-type-categories': 'Categories',
    'data-mgmt-type-sales': 'Sales',
    'data-mgmt-type-customers': 'Customers',
    'data-mgmt-type-users': 'Users',
    'data-mgmt-type-settings': 'Settings',
    // Keys the component renders that this hand-maintained map never carried.
    // No case here asserts them, so getString returned the raw id silently.
    // Values copied verbatim from shared-ui/locales (curly holes rewritten to the
    // stub's brace form).
    'data-mgmt-import-confirm-title': 'Import Data',
    'data-mgmt-import-confirm-message': 'Importing will overwrite current data with the contents of the backup file. This cannot be undone. Do you want to proceed?',
    'data-mgmt-tabs-aria': 'Data management actions',
    'data-mgmt-toast-export-fail': 'Export failed',
    'data-mgmt-analyse-file': 'Analyse file',
    'data-mgmt-backup-backing-up': 'Backing up…',
    'data-mgmt-backup-create': 'Create backup now',
    'data-mgmt-backup-desc': 'Create an online snapshot of the current database. The backup runs in the background and does not interrupt POS operations.',
    'data-mgmt-backup-label-last': 'Last backup',
    'data-mgmt-backup-label-size': 'Size',
    'data-mgmt-backup-never': 'Never',
    'data-mgmt-backup-status-aria': 'Backup status',
    'data-mgmt-backup-title': 'Database backup',
    'data-mgmt-restore-tablet-unavailable': 'Restoring a backup is not available on the tablet. Open the store database from a desktop install of kasir.mu to restore one.',
    'data-mgmt-encrypt-back': 'Back',
    'data-mgmt-encrypt-confirm': 'Confirm password',
    'data-mgmt-encrypt-confirm-placeholder': 'Re-enter password',
    'data-mgmt-encrypt-desc': 'The export file will be encrypted with AES-256-GCM. Choose a strong password — you will need it to import the data later.',
    'data-mgmt-encrypt-export': 'Export',
    'data-mgmt-encrypt-password': 'Password',
    'data-mgmt-encrypt-password-placeholder': 'At least 8 characters',
    'data-mgmt-encrypt-title': 'Set encryption password',
    'data-mgmt-export-complete': 'Export complete',
    'data-mgmt-export-complete-aria': 'Export complete',
    'data-mgmt-export-date-from': 'From',
    'data-mgmt-export-date-to': 'To',
    'data-mgmt-export-done-text': 'Data exported to:',
    'data-mgmt-export-exporting': 'Exporting…',
    'data-mgmt-export-new-export': 'New export',
    'data-mgmt-export-next': 'Next: Encryption',
    'data-mgmt-export-selected-types': 'Selected types:',
    'data-mgmt-export-title': 'Select data to export',
    'data-mgmt-export-types-aria': 'Data types to export',
    'data-mgmt-export-wizard-aria': 'Export wizard',
    'data-mgmt-import-browse': 'Browse files…',
    'data-mgmt-import-cancel': 'Cancel',
    'data-mgmt-import-complete': 'Import complete',
    'data-mgmt-import-complete-aria': 'Import complete',
    'data-mgmt-import-desc': 'Choose an encrypted .kasirpkg file to import. The file must have been created by kasir.mu export.',
    'data-mgmt-import-done-text': 'All data has been imported successfully.',
    'data-mgmt-import-done-written': '{count} rows written.',
    'data-mgmt-import-done-sales-skipped': '{count} sale(s) were already in this store and were left untouched.',
    'data-mgmt-import-overwrite-note': 'Products, categories, customers, users and settings from the package replace the ones already here. Sales already in this store are left untouched.',
    'data-mgmt-import-package-rows': '{count} rows in this package.',
    'data-mgmt-import-dry-run-complete': 'Importing…',
    'data-mgmt-import-dry-run-title': 'What this package carries',
    'data-mgmt-import-header-unauthenticated-desc': 'This file was created before package headers were signed. Its store name, app version, creation time and data types are readable, but they are not authenticated and tampering with them cannot be detected. Import is still allowed; treat the details above as unverified.',
    'data-mgmt-import-header-unauthenticated-title': 'Legacy package format — header not authenticated',
    'data-mgmt-import-meta-contains': 'Contains',
    'data-mgmt-import-meta-created': 'Created',
    'data-mgmt-import-meta-file': 'File',
    'data-mgmt-import-meta-store': 'Store',
    'data-mgmt-import-meta-version': 'Version',
    'data-mgmt-import-new-import': 'New import',
    'data-mgmt-import-password': 'Decryption password',
    'data-mgmt-import-password-placeholder': 'Enter the export password',
    'data-mgmt-import-preview-title': 'Preview import',
    'data-mgmt-import-start': 'Start import',
    'data-mgmt-import-title': 'Select a backup file',
    'data-mgmt-import-wizard-aria': 'Import wizard',
    'data-mgmt-restore-cancel': 'Cancel',
    'data-mgmt-restore-cli-hint': 'You can also restore from the command line: run the kasir.mu CLI restore command while the app is closed.',
    'data-mgmt-restore-confirm-desc': 'To confirm, type the store name that this BACKUP carries — not the name of the store you are running now. The name is not shown anywhere, on purpose: typing it is the confirmation that you have the right backup.',
    'data-mgmt-restore-confirm-title': 'Restore from this backup?',
    'data-mgmt-restore-desc': 'Replace the live database with one of the backup generations stored beside it. The restore runs the next time kasir.mu starts, before anything opens the database.',
    'data-mgmt-restore-empty': 'No backup generations were found beside the database.',
    'data-mgmt-restore-generation': 'Generation {number}',
    'data-mgmt-restore-label-modified': 'Modified',
    'data-mgmt-restore-label-schema': 'Backup schema',
    'data-mgmt-restore-label-size': 'Size',
    'data-mgmt-restore-loading': 'Reading backup generations…',
    'data-mgmt-restore-next-boot': 'This restore will run the next time kasir.mu starts. You can keep using the app until then.',
    'data-mgmt-restore-pending-aria': 'A restore is already pending',
    'data-mgmt-restore-pending-desc': 'A restore has been requested and will run the next time kasir.mu starts. Requesting another would replace it.',
    'data-mgmt-restore-pending-requested': 'Requested',
    'data-mgmt-restore-pending-title': 'A restore is already pending',
    'data-mgmt-restore-pending-unreadable': 'The pending request could not be read',
    'data-mgmt-restore-request': 'Restore this backup',
    'data-mgmt-restore-schema-unknown': 'Unknown',
    'data-mgmt-restore-status-aria': 'Restore status',
    'data-mgmt-restore-store-name-label': 'Store name in the backup',
    'data-mgmt-restore-store-name-placeholder': 'Type the backup\'s store name',
    'data-mgmt-restore-submit': 'Request restore',
    'data-mgmt-restore-title': 'Restore from backup',
    'data-mgmt-restore-unreadable': 'Could not read the backup generations beside the database.',
    'data-mgmt-title': 'Data Management',
    'data-mgmt-toast-backup-fail': 'Backup failed',
    'data-mgmt-toast-backup-status-fail': 'Failed to load backup status',
    'data-mgmt-toast-backup-success': 'Backup created successfully',
    'data-mgmt-toast-export-password-length': 'Password must be at least 8 characters',
    'data-mgmt-toast-export-password-match': 'Passwords do not match',
    'data-mgmt-toast-export-select-type': 'Select at least one data type to export',
    'data-mgmt-toast-export-success': 'Export complete',
    'data-mgmt-toast-file-picker-fail': 'Failed to open file picker',
    'data-mgmt-toast-import-enter-password': 'Enter the export password',
    'data-mgmt-toast-import-no-file': 'No file selected',
    'data-mgmt-toast-import-success': 'Import complete',
    'data-mgmt-toast-restore-fail': 'Could not request the restore',
    'data-mgmt-toast-restore-store-mismatch': 'That store name does not match the backup',
    'data-mgmt-toast-restore-success': 'Restore requested. It will run the next time kasir.mu starts.',
    'admin-locked-message': 'Administrative SaaS features lock while the subscription is expired, paused, or unavailable. Selling continues under the offline grace policy. Verify your subscription online to restore access.',
  };
  return {
    useLocalization: () => ({
      l10n: {
        getString: (id: string, args?: Record<string, unknown>) => {
          if (args) return `${id} ${JSON.stringify(args)}`;
          return mockStrings[id] ?? id;
        },
      },
    }),
    Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
  };
});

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
const defaultExportResult = { path: '/exports/export_2026.kasirpkg', size_bytes: 524_288, types: ['products', 'categories'] };

beforeEach(() => {
  mockGetBackupStatus.mockResolvedValue(defaultBackupStatus);
  mockCreateBackup.mockResolvedValue({ path: '/backups/backup_2026.db', size_bytes: 12_582_912 });
  mockExportData.mockResolvedValue(defaultExportResult);
  mockImportPreview.mockResolvedValue({
    store_name: 'Test Store', app_version: '0.0.4',
    created_at: new Date('2026-01-15').toISOString(),
    types: ['products', 'categories', 'sales'],
    product_count: 120, category_count: 12, sale_count: 500,
    customer_count: 50, user_count: 5, setting_count: 8,
  });
  mockImportData.mockResolvedValue({
    productsImported: 120, categoriesImported: 12, salesImported: 500,
    customersImported: 50, usersImported: 5, settingsImported: 8,
  });
  mockPickExportPath.mockResolvedValue('/exports/test.kasirpkg');
  mockPickImportFile.mockResolvedValue('/imports/test.kasirpkg');
  mockAddToast.mockReturnValue(undefined);
});

// ── Helpers ──────────────────────────────────────────────────────

describe('DataManagementScreen §B administrative gate', () => {
  afterEach(() => {
    adminGate.mockReturnValue({ locked: false, state: 'active' });
  });

  it('locks the screen while the subscription is not active (grace)', () => {
    // §B: Data Management is an administrative SaaS feature — it locks at
    // expiresAt (grace onward) while operational POS runtime continues.
    adminGate.mockReturnValue({ locked: true, state: 'grace' });
    render(<DataManagementScreen />);
    expect(screen.getByText('Administrative features locked')).toBeInTheDocument();
    // The export surface must not render behind the lock.
    expect(screen.queryByText('Select all / none')).not.toBeInTheDocument();
  });
});

describe('DataManagement — Export', () => {
  // ═══════════════════════════════════════════════════════════════
  // Export wizard — type selection
  // ═══════════════════════════════════════════════════════════════

  it('renders export type checkboxes (all 6)', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Products')).toBeInTheDocument();
      expect(screen.getByText('Categories')).toBeInTheDocument();
      expect(screen.getByText('Sales')).toBeInTheDocument();
      expect(screen.getByText('Customers')).toBeInTheDocument();
      expect(screen.getByText('Users')).toBeInTheDocument();
      expect(screen.getByText('Settings')).toBeInTheDocument();
    });
  });

  it('renders "Select all / none" checkbox', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Select all / none')).toBeInTheDocument();
    });
  });

  it('all types are selected by default', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => {
      const checkboxes = screen.getAllByRole('checkbox');
      const typeCheckboxes = checkboxes.filter((cb) =>
        (cb as HTMLInputElement).id.startsWith('type-'),
      );
      expect(typeCheckboxes).toHaveLength(7);
      typeCheckboxes
        .filter((cb) => cb.id !== 'type-select-all')
        .forEach((cb) => {
          expect((cb as HTMLInputElement).checked).toBe(true);
        });
    });
  });

  it('"Select all / none" checkbox is checked when all types are selected', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => {
      const selectAll = screen.getByLabelText('Select all / none') as HTMLInputElement;
      expect(selectAll.checked).toBe(true);
    });
  });

  it('clicking "Select all / none" deselects all types', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByLabelText('Select all / none')).toBeInTheDocument();
    });
    await user.click(screen.getByLabelText('Select all / none'));
    const checkboxes = screen.getAllByRole('checkbox');
    const typeCheckboxes = checkboxes.filter((cb) =>
      (cb as HTMLInputElement).id.startsWith('type-') && cb.id !== 'type-select-all',
    );
    typeCheckboxes.forEach((cb) => {
      expect((cb as HTMLInputElement).checked).toBe(false);
    });
  });

  it('clicking "Select all / none" twice reselects all types', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByLabelText('Select all / none')).toBeInTheDocument();
    });
    await user.click(screen.getByLabelText('Select all / none'));
    await user.click(screen.getByLabelText('Select all / none'));
    const checkboxes = screen.getAllByRole('checkbox');
    const typeCheckboxes = checkboxes.filter((cb) =>
      (cb as HTMLInputElement).id.startsWith('type-') && cb.id !== 'type-select-all',
    );
    typeCheckboxes.forEach((cb) => {
      expect((cb as HTMLInputElement).checked).toBe(true);
    });
  });

  it('unchecking one type unchecks "Select all / none"', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByLabelText('Products')).toBeInTheDocument();
    });
    await user.click(screen.getByLabelText('Products'));
    const selectAll = screen.getByLabelText('Select all / none') as HTMLInputElement;
    expect(selectAll.checked).toBe(false);
  });

  it('renders date range inputs in export select step', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByLabelText('From')).toBeInTheDocument();
      expect(screen.getByLabelText('To')).toBeInTheDocument();
    });
  });

  it('renders "Next: Encryption" button in export select step', async () => {
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
  });

  // ═══════════════════════════════════════════════════════════════
  // Export wizard — step transitions
  // ═══════════════════════════════════════════════════════════════

  it('moves to encrypt step when "Next: Encryption" is clicked with types selected', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    await waitFor(() => {
      expect(screen.getByText('Set encryption password')).toBeInTheDocument();
    });
  });

  it('shows error toast when "Next: Encryption" is clicked with no types selected', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByLabelText('Select all / none')).toBeInTheDocument();
    });
    await user.click(screen.getByLabelText('Select all / none'));
    await user.click(screen.getByText('Next: Encryption'));
    expect(mockAddToast).toHaveBeenCalledWith(
      expect.objectContaining({ message: 'Select at least one data type to export', type: 'error' }),
    );
    expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
  });

  it('returns to select step when "Back" is clicked in encrypt step', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    await waitFor(() => {
      expect(screen.getByText('Back')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Back'));
    await waitFor(() => {
      expect(screen.getByText('Select data to export')).toBeInTheDocument();
    });
  });

  // ═══════════════════════════════════════════════════════════════
  // Export wizard — encryption & export
  // ═══════════════════════════════════════════════════════════════

  it('shows password length error for short password', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, '1234567');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, '1234567');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    expect(mockAddToast).toHaveBeenCalledWith(
      expect.objectContaining({ message: 'Password must be at least 8 characters', type: 'error' }),
    );
  });

  it('shows password mismatch error', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, 'different456');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    expect(mockAddToast).toHaveBeenCalledWith(
      expect.objectContaining({ message: 'Passwords do not match', type: 'error' }),
    );
  });

  it('starts export and shows spinner on valid password', async () => {
    const user = userEvent.setup();
    mockExportData.mockReturnValue(new Promise(() => {}));
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, 'password123');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => {
      expect(screen.getByTestId('spinner')).toBeInTheDocument();
    });
  });

  it('shows "Export complete" with output file on export success', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, 'password123');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => {
      expect(screen.getByText('Export complete')).toBeInTheDocument();
    });
    expect(screen.getByText('/exports/export_2026.kasirpkg')).toBeInTheDocument();
  });

  it('shows export success toast on completion', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, 'password123');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalledWith(
        expect.objectContaining({ message: 'Export complete', type: 'success' }),
      );
    });
  });

  it('shows error and returns to encrypt step on export failure', async () => {
    const user = userEvent.setup();
    mockExportData.mockRejectedValue(new Error('Disk full'));
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, 'password123');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => {
      expect(screen.getByText('Set encryption password')).toBeInTheDocument();
      expect(screen.getByRole('alert')).toBeInTheDocument();
      expect(screen.getByText('Export failed')).toBeInTheDocument();
    });
  });

  it('returns to encrypt step when file picker is cancelled', async () => {
    const user = userEvent.setup();
    mockPickExportPath.mockResolvedValue(null);
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, 'password123');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => {
      expect(screen.getByText('Set encryption password')).toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  // ═══════════════════════════════════════════════════════════════
  // Export wizard — reset / new export
  // ═══════════════════════════════════════════════════════════════

  it('resets export state when "New export" is clicked', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => {
      expect(screen.getByText('Next: Encryption')).toBeInTheDocument();
    });
    await user.click(screen.getByText('Next: Encryption'));
    const pwInput = screen.getByLabelText('Password') as HTMLInputElement;
    await user.type(pwInput, 'password123');
    const confirmInput = screen.getByLabelText('Confirm password') as HTMLInputElement;
    await user.type(confirmInput, 'password123');
    await user.click(screen.getByRole('button', { name: 'Export' }));
    await waitFor(() => {
      expect(screen.getByText('New export')).toBeInTheDocument();
    });
    await user.click(screen.getByText('New export'));
    await waitFor(() => {
      expect(screen.getByText('Select data to export')).toBeInTheDocument();
    });
    const selectAll = screen.getByLabelText('Select all / none') as HTMLInputElement;
    expect(selectAll.checked).toBe(true);
  });

  it('reveals and re-hides the export password from the eye toggle', async () => {
    const user = userEvent.setup();
    render(<DataManagementScreen />);
    await waitFor(() => expect(screen.getByText('Next: Encryption')).toBeInTheDocument());
    await user.click(screen.getByText('Next: Encryption'));
    await waitFor(() => expect(screen.getByText('Set encryption password')).toBeInTheDocument());
    const input = document.getElementById('export-password') as HTMLInputElement;
    expect(input.type).toBe('password');
    const toggle = document.querySelector('.data-mgmt-password-toggle') as HTMLElement;
    await user.click(toggle);
    expect(input.type, 'the eye reveals the password').toBe('text');
    await user.click(toggle);
    expect(input.type, 'and hides it again').toBe('password');
  });
});
