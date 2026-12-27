// useImportWizard - the import state machine, driven through every guard.
//
// The hook had no suite of its own: it was only reached through
// DataManagementScreen, whose cases never touched the five refusal arms (no file,
// no password) or the file-picker catch.
import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { LocalizationProvider, ReactLocalization } from '@fluent/react';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import type { ReactNode } from 'react';
import { useImportWizard } from '@/features/settings/hooks/useImportWizard';
import { importData, importPreview, pickImportFile } from '@/api/data';
import type { ImportDataResult, ImportPreviewResult } from '@/api/data';
import { INITIAL_IMPORT } from '@/features/settings/dataManagementModel';

const { toasts, flash } = vi.hoisted(() => ({
  toasts: [] as Array<{ message: string; type?: string }>,
  flash: vi.fn(),
}));

vi.mock('@/components/Toast', () => ({
  useToast: () => ({
    addToast: (t: { message: string; type?: string }) => { toasts.push(t); },
  }),
}));

vi.mock('@/api/data', () => ({
  pickImportFile: vi.fn(),
  importPreview: vi.fn(),
  importData: vi.fn(),
}));

const FTL = [
  'data-mgmt-toast-file-picker-fail = Could not open the file picker.',
  'data-mgmt-toast-import-enter-password = Enter the package password.',
  'data-mgmt-toast-import-no-file = Choose a package first.',
  'data-mgmt-toast-import-fail = Import failed.',
  'data-mgmt-toast-import-success = Import complete.',
].join('\n');

function wrapper({ children }: { children: ReactNode }) {
  const bundle = new FluentBundle('en-US');
  bundle.addResource(new FluentResource(FTL));
  return <LocalizationProvider l10n={new ReactLocalization([bundle])}>{children}</LocalizationProvider>;
}

const PREVIEW: ImportPreviewResult = {
  store_name: 'Toko Lama',
  app_version: '0.0.44',
  created_at: '2026-12-01T00:00:00Z',
  types: ['products', 'sales'],
  product_count: 10,
  category_count: 3,
  sale_count: null,
  customer_count: null,
  user_count: null,
  setting_count: null,
  header_authenticated: true,
};

const RESULT: ImportDataResult = {
  products_imported: 10,
  categories_imported: 3,
  sales_imported: 7,
  sales_skipped: 4,
  customers_imported: 2,
  users_imported: 1,
  settings_imported: 5,
};

function renderWizard() {
  return renderHook(() => useImportWizard({ sessionToken: 'tok-1', triggerFlash: flash }), {
    wrapper,
  });
}

beforeEach(() => {
  toasts.length = 0;
  vi.clearAllMocks();
});

describe('useImportWizard', () => {
  it('leaves the wizard untouched when the picker is dismissed', async () => {
    vi.mocked(pickImportFile).mockResolvedValue(null);
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });

    // A cancelled dialog is not an error: no toast and no step change.
    expect(toasts).toEqual([]);
    expect(result.current.importState).toEqual(INITIAL_IMPORT);
  });

  it('reports a picker that fails to open', async () => {
    vi.mocked(pickImportFile).mockRejectedValue(new Error('no portal'));
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });

    expect(toasts).toEqual([{ message: 'Could not open the file picker.', type: 'error' }]);
  });

  it('moves to analysing with a cleared password and metadata', async () => {
    vi.mocked(pickImportFile).mockResolvedValue('C:/pkg/store.kasirpkg');
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });

    expect(result.current.importState.selectedFile).toBe('C:/pkg/store.kasirpkg');
    expect(result.current.importState.step).toBe('analysing');
    expect(result.current.importState.password).toBe('');
    expect(result.current.importState.metadata).toBeNull();
  });

  it('refuses to analyse without a password', async () => {
    const { result } = renderWizard();
    await act(async () => {
      await result.current.handleFileSelect();
    });

    await act(async () => {
      await result.current.handleAnalyse();
    });

    expect(toasts.at(-1)?.message).toBe('Enter the package password.');
    expect(importPreview).not.toHaveBeenCalled();
  });

  it('refuses to analyse without a file', async () => {
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleAnalyse();
    });

    // The password arm wins when BOTH are missing, so the file arm needs one.
    expect(toasts.at(-1)?.message).toBe('Enter the package password.');

    act(() => {
      result.current.setImportState((prev) => ({ ...prev, password: 'secret' }));
    });
    toasts.length = 0;

    await act(async () => {
      await result.current.handleAnalyse();
    });

    expect(toasts.at(-1)?.message).toBe('Choose a package first.');
    expect(importPreview).not.toHaveBeenCalled();
  });

  it('builds the preview metadata and counts only the rows the package carries', async () => {
    vi.mocked(pickImportFile).mockResolvedValue('/pkg/store.kasirpkg');
    vi.mocked(importPreview).mockResolvedValue(PREVIEW);
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });
    act(() => {
      result.current.setImportState((prev) => ({ ...prev, password: 'secret' }));
    });

    await act(async () => {
      await result.current.handleAnalyse();
    });

    const state = result.current.importState;
    expect(importPreview).toHaveBeenCalledWith('tok-1', '/pkg/store.kasirpkg', 'secret');
    expect(state.step).toBe('preview');
    expect(state.progress).toBe(30);
    expect(state.analysing).toBe(false);
    expect(state.metadata).toEqual({
      name: 'Toko Lama',
      version: '0.0.44',
      types: ['products', 'sales'],
      created: '2026-12-01T00:00:00Z',
      headerAuthenticated: true,
    });
    // 3 categories + 10 products + the four nulls read as ZERO, never as missing.
    expect(state.packageRows).toBe(13);
    expect(flash).toHaveBeenCalledWith('import-preview');
  });

  it('treats a version-1 package header as UNVERIFIED', async () => {
    vi.mocked(pickImportFile).mockResolvedValue('/pkg/v1.kasirpkg');
    const v1 = { ...PREVIEW } as Record<string, unknown>;
    delete v1['header_authenticated'];
    vi.mocked(importPreview).mockResolvedValue(v1 as unknown as ImportPreviewResult);
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });
    act(() => {
      result.current.setImportState((prev) => ({ ...prev, password: 'secret' }));
    });
    await act(async () => {
      await result.current.handleAnalyse();
    });

    // Only a literal true clears the warning: a MISSING key must stay unverified.
    expect(result.current.importState.metadata?.headerAuthenticated).toBe(false);
  });

  it('keeps the file and reports a refused analyse', async () => {
    vi.mocked(pickImportFile).mockResolvedValue('/pkg/locked.kasirpkg');
    vi.mocked(importPreview).mockRejectedValue(new Error('wrong password'));
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });
    act(() => {
      result.current.setImportState((prev) => ({ ...prev, password: 'bad' }));
    });
    await act(async () => {
      await result.current.handleAnalyse();
    });

    const state = result.current.importState;
    expect(state.analysing).toBe(false);
    expect(state.error).toBe('Import failed.');
    expect(state.selectedFile).toBe('/pkg/locked.kasirpkg');
    expect(flash).not.toHaveBeenCalledWith('import-preview');
  });

  it('opens the confirmation only when the package and password are both present', async () => {
    const { result } = renderWizard();
    await act(async () => {
      await result.current.startImport();
    });
    expect(result.current.showImportConfirm).toBe(false);
    expect(toasts.at(-1)?.message).toBe('Enter the package password.');

    act(() => {
      result.current.setImportState((prev) => ({
        ...prev,
        selectedFile: '/pkg/store.kasirpkg',
        password: 'secret',
      }));
    });
    await act(async () => {
      await result.current.startImport();
    });

    expect(result.current.showImportConfirm).toBe(true);
    expect(importData).not.toHaveBeenCalled();
  });

  it('refuses a confirmation whose draft was cleared underneath it', async () => {
    const { result } = renderWizard();
    act(() => {
      result.current.setShowImportConfirm(true);
    });

    await act(async () => {
      await result.current.confirmImport();
    });

    // The dialog closes either way; the guard is what stops the write.
    expect(result.current.showImportConfirm).toBe(false);
    expect(importData).not.toHaveBeenCalled();
    expect(toasts.at(-1)?.message).toBe('Enter the package password.');
  });

  it('writes the import and reports written rows separately from skipped ones', async () => {
    vi.mocked(pickImportFile).mockResolvedValue('/pkg/store.kasirpkg');
    vi.mocked(importData).mockResolvedValue(RESULT);
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });
    act(() => {
      result.current.setImportState((prev) => ({ ...prev, password: 'secret' }));
    });

    await act(async () => {
      await result.current.confirmImport();
    });

    const state = result.current.importState;
    expect(importData).toHaveBeenCalledWith('tok-1', '/pkg/store.kasirpkg', 'secret');
    expect(state.step).toBe('done');
    expect(state.progress).toBe(100);
    // 10 + 3 + 7 + 2 + 1 + 5 written; the 4 skipped sales are NOT added in.
    expect(state.imported).toEqual({ written: 28, salesSkipped: 4 });
    expect(flash).toHaveBeenCalledWith('import-done');
    expect(toasts.at(-1)).toEqual({ message: 'Import complete.', type: 'success' });
  });

  it('falls back to preview with the error when the write fails', async () => {
    vi.mocked(pickImportFile).mockResolvedValue('/pkg/store.kasirpkg');
    vi.mocked(importData).mockRejectedValue(new Error('constraint failed'));
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });
    act(() => {
      result.current.setImportState((prev) => ({ ...prev, password: 'secret' }));
    });
    await act(async () => {
      await result.current.confirmImport();
    });

    const state = result.current.importState;
    expect(state.step).toBe('preview');
    expect(state.error).toBe('Import failed.');
    expect(toasts.at(-1)).toEqual({ message: 'Import failed.', type: 'error' });
    expect(flash).not.toHaveBeenCalledWith('import-done');
  });

  it('resets to the initial state', async () => {
    const { result } = renderWizard();
    act(() => {
      result.current.setImportState((prev) => ({ ...prev, step: 'preview', password: 'x' }));
    });

    act(() => {
      result.current.resetImport();
    });

    expect(result.current.importState).toEqual(INITIAL_IMPORT);
  });

  it('reads a result that omits the skipped count as zero skips', async () => {
    vi.mocked(pickImportFile).mockResolvedValue('/pkg/legacy.kasirpkg');
    const legacy = { ...RESULT } as Record<string, unknown>;
    delete legacy['sales_skipped'];
    vi.mocked(importData).mockResolvedValue(legacy as unknown as ImportDataResult);
    const { result } = renderWizard();

    await act(async () => {
      await result.current.handleFileSelect();
    });
    act(() => {
      result.current.setImportState((prev) => ({ ...prev, password: 'secret' }));
    });
    await act(async () => {
      await result.current.confirmImport();
    });

    // An older answer that carries no skipped count must not print NaN.
    expect(result.current.importState.imported?.salesSkipped).toBe(0);
  });});