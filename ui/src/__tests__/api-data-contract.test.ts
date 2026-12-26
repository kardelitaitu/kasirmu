import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  createBackup,
  createBackupScoped,
  getBackupStatus,
  getBackupStatusScoped,
  exportData,
  exportDataWithoutSession,
  importPreview,
  importData,
  listRestoreCandidates,
  getRestoreStatus,
  prepareRestore,
} from '@/api/data';

describe('data.ts API contract', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  // ── Wire-key pinning for the data-management RETURN DTOs ──────────────
  //
  // The Rust DTOs (`BackupStatus`, `BackupResult`, `ExportDataResult`,
  // `ImportPreviewResult`, `ImportDataResult`) derive `Serialize` with NO
  // `rename_all`, so the IPC keys are snake_case. This whole suite used to
  // mock camelCase returns and the dev-mock agreed with them, so the UI read
  // `undefined` for every field on a REAL desktop with nothing able to notice:
  // `useBackupStatus` produced a status whose `lastBackup` was undefined, and
  // `BackupSection` renders that as the load-FAILURE string — a wrong
  // compliance claim on the Data screen. These cases pin the real keys.
  it('get_backup_status returns snake_case keys and the hook maps them', async () => {
    mockInvoke.mockResolvedValue({ last_backup: '2026-07-13 14:30:00', last_backup_size: '12.0 MB' });
    const status = await getBackupStatus('tok');
    // The DTO must keep the wire's spelling — renaming it here is the bug.
    expect(status.last_backup).toBe('2026-07-13 14:30:00');
    expect(status.last_backup_size).toBe('12.0 MB');
    expect(status).not.toHaveProperty('lastBackup');
  });

  it('create_backup returns size_bytes, not sizeBytes', async () => {
    mockInvoke.mockResolvedValue({ path: '/backups/db.db', size_bytes: 1024 });
    const result = await createBackup('tok');
    expect(result.size_bytes).toBe(1024);
    expect(result).not.toHaveProperty('sizeBytes');
  });

  it('import_preview returns snake_case counts', async () => {
    mockInvoke.mockResolvedValue({
      store_name: 'Test Store',
      app_version: '0.0.40',
      created_at: '2026-07-13T00:00:00Z',
      types: ['products'],
      product_count: 120,
      category_count: 12,
      sale_count: 500,
      customer_count: null,
      user_count: null,
      setting_count: null,
      header_authenticated: true,
    });
    const preview = await importPreview('tok', '/path/to/file.kasirpkg', 'pass');
    expect(preview.store_name).toBe('Test Store');
    expect(preview.product_count).toBe(120);
    expect(preview).not.toHaveProperty('storeName');
    expect(preview).not.toHaveProperty('productCount');
  });

  // M10b: the bridge's ImportPreviewResult carries `header_authenticated`
  // (crates/kasirmu-bridge/src/data/dto.rs:109) and derives Serialize with NO
  // rename_all, so the key is snake_case like every other one here. A v1
  // .kasirpkg answers `false`; reading it as `headerAuthenticated` would be
  // undefined, which the wizard resolves to "unverified" — so a camelCase slip
  // would warn on EVERY package, v2 included, instead of only the legacy ones.
  it('import_preview carries header_authenticated as a snake_case boolean', async () => {
    mockInvoke.mockResolvedValue({
      store_name: 'Test Store',
      app_version: '0.0.40',
      created_at: '2026-07-13T00:00:00Z',
      types: ['products'],
      product_count: 1,
      category_count: 1,
      sale_count: null,
      customer_count: null,
      user_count: null,
      setting_count: null,
      header_authenticated: false,
    });
    const preview = await importPreview('tok', '/path/to/v1.kasirpkg', 'pass');
    expect(preview.header_authenticated).toBe(false);
    expect(preview).not.toHaveProperty('headerAuthenticated');
  });

  // The two cases below pin the GATED names. get_backup_status_scoped and
  // create_backup_scoped enforce permissions::DATA_EXPORT in Rust (added at
  // 62e30fd7 for F-017, registered in apps/desktop-tauri/src/lib.rs:1459 and :1461
  // AS OF 697192c46);
  // the unscoped commands check nothing, so a session without the data-export right
  // can still reach them. These assertions are what keeps the gated path from being
  // abandoned again by the next refactor.
  it('getBackupStatusScoped calls the gated command and passes the token', async () => {
    mockInvoke.mockResolvedValue({ last_backup: null, last_backup_size: null });
    await getBackupStatusScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('get_backup_status_scoped', { sessionToken: 'tok' });
  });

  it('createBackupScoped calls the gated command and passes the token', async () => {
    mockInvoke.mockResolvedValue({ path: '/backups/db.db' });
    const result = await createBackupScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('create_backup_scoped', { sessionToken: 'tok' });
    expect(result.path).toBe('/backups/db.db');
  });

  // And this records the hole rather than endorsing it: the unscoped wrappers are
  // still exported and still reached from the renderer — from
  // features/settings/DataManagementScreen.tsx whenever sessionToken is the empty
  // string, and from app/UpdateBanner.tsx, which has no token at all.
  // Deleting these two cases would hide that, not fix it.
  // BR-S1 inverted the former known-bypass pins: the plain wrappers now
  // call the gated commands with the token; the ungated names are gone.
  it('getBackupStatus calls the GATED command with the token', async () => {
    mockInvoke.mockResolvedValue({ last_backup: null });
    await getBackupStatus('tok');
    expect(mockInvoke).toHaveBeenCalledWith('get_backup_status_scoped', { sessionToken: 'tok' });
  });

  it('createBackup calls the GATED command with the token', async () => {
    mockInvoke.mockResolvedValue({ path: '/backups/db.db' });
    const result = await createBackup('tok');
    expect(mockInvoke).toHaveBeenCalledWith('create_backup_scoped', { sessionToken: 'tok' });
    expect(result.path).toBe('/backups/db.db');
  });

  it('exportData calls correct command', async () => {
    const args = { types: ['products'], password: 'secret', output_path: '/tmp/export.csv' };
    mockInvoke.mockResolvedValue({ rows: 10 });
    await exportData('tok', args);
    expect(mockInvoke).toHaveBeenCalledWith('export_data', { sessionToken: 'tok', args });
  });

  it('importPreview calls correct command', async () => {
    mockInvoke.mockResolvedValue({ rows: [], errors: [] });
    await importPreview('tok', '/path/to/file.csv', 'pass');
    expect(mockInvoke).toHaveBeenCalledWith('import_preview', { sessionToken: 'tok', args: { file_path: '/path/to/file.csv', password: 'pass' } });
  });

  it('importData calls correct command', async () => {
    mockInvoke.mockResolvedValue({ imported: 5 });
    await importData('tok', '/path/to/file.csv', 'pass');
    expect(mockInvoke).toHaveBeenCalledWith('import_data', { sessionToken: 'tok', args: { file_path: '/path/to/file.csv', password: 'pass' } });
  });

  it('propagates errors', async () => {
    mockInvoke.mockRejectedValue(new Error('backup failed'));
    await expect(createBackup('tok')).rejects.toThrow('backup failed');
  });

  // The restore doors and the no-session export twin (ADR #58 §4a Q-A option
  // 3) were the last dark statements in this module. The restore trio routes
  // to the DESKTOP bindings — the tablet shell does not register them — and the
  // no-session twin is what the revoked-tenant screen calls when sessions are
  // refused, so a wrong command name here fails on the one screen a merchant
  // needs to get their data back.
  it('reads and prepares restores through the desktop doors', async () => {
    const candidates = { candidates: [{ path: '/b1.db', verdict: 'ok' }] };
    mockInvoke.mockResolvedValue(candidates);
    await expect(listRestoreCandidates('tok')).resolves.toEqual(candidates);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_restore_candidates', {
      sessionToken: 'tok',
    });

    const status = { pending: false };
    mockInvoke.mockResolvedValue(status);
    await expect(getRestoreStatus('tok')).resolves.toEqual(status);
    expect(mockInvoke).toHaveBeenLastCalledWith('restore_status', { sessionToken: 'tok' });

    const args = { candidate_path: '/b1.db', store_name: 'Toko' } as unknown as Parameters<
      typeof prepareRestore
    >[1];
    const prepared = { request_path: '/restore.json' };
    mockInvoke.mockResolvedValue(prepared);
    await expect(prepareRestore('tok', args)).resolves.toEqual(prepared);
    expect(mockInvoke).toHaveBeenLastCalledWith('restore_prepare', {
      sessionToken: 'tok',
      args,
    });
  });

  it('exports without a session and reports the path the backend wrote', async () => {
    // No pending export was ever picked in this test file, so the wrapper must
    // hand the backend result straight back — the cache-to-URI rewrite is the
    // picker's business (covered in dataFileBridge.test.ts for the twin).
    const args = { output_path: '/cache/kasir.kasirpkg' } as unknown as Parameters<
      typeof exportDataWithoutSession
    >[0];
    const result = { path: '/cache/kasir.kasirpkg', bytes: 2048 };
    mockInvoke.mockResolvedValue(result);
    await expect(exportDataWithoutSession(args)).resolves.toEqual(result);
    expect(mockInvoke).toHaveBeenLastCalledWith('export_data_without_session', { args });
  });
});
