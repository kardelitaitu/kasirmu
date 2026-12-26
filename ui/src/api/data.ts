// ── Data Management IPC: backup, export/import .kasirpkg ──────────

import { loggedInvoke } from '@/utils/logged-invoke';
import { open, save } from '@tauri-apps/plugin-dialog';
import {
  cachePathFor,
  copyCacheToUri,
  copyUriToCache,
  isContentUri,
} from '@/api/file-bridge';

// ── Types ─────────────────────────────────────────────────────

/**
 * Current backup status information.
 *
 * FIELD NAMES ARE THE WIRE'S, NOT THE UI'S CONVENTION: the Rust `BackupStatus`
 * derives `Serialize` with no `rename_all`, so the IPC keys are snake_case.
 * Reading `lastBackup` here silently yielded `undefined` — which
 * `BackupSection` renders as the load-FAILURE state, a wrong compliance claim.
 * Every fixture and the dev-mock used to agree with the camelCase reading, so
 * nothing could detect it; `api-data-contract.test.ts` now pins the real keys.
 */
export interface BackupStatus {
  last_backup: string | null;
  last_backup_size: string | null;
  // dbPath intentionally removed — M-7: never expose filesystem path in unauth'd DTO.
}

/** Result of a backup operation. Wire keys are snake_case — see [`BackupStatus`]. */
export interface BackupResult {
  path: string;
  size_bytes: number;
}

/** Arguments for exporting store data to an .kasirpkg file. */
export interface ExportDataArgs {
  types: string[];
  password: string;
  outputPath: string;
  dateFrom?: string;
  dateTo?: string;
}

/** Result of a data export operation. Wire keys are snake_case — see [`BackupStatus`]. */
export interface ExportDataResult {
  path: string;
  size_bytes: number;
  types: string[];
}

/**
 * Preview of an .kasirpkg import file before actually importing.
 * Wire keys are snake_case — see [`BackupStatus`].
 */
export interface ImportPreviewResult {
  store_name: string;
  app_version: string;
  created_at: string;
  types: string[];
  product_count: number;
  category_count: number;
  sale_count: number | null;
  customer_count: number | null;
  user_count: number | null;
  setting_count: number | null;
  /**
   * Whether the package's plaintext header is authenticated.
   *
   * `false` for a v1 `.kasirpkg`: the header — store name, app version,
   * creation time and data types — is merely READABLE, and anyone holding the
   * file could have rewritten it before this preview opened it. The payload
   * may still be authentic (decryption proves that) but the header is not, so
   * a successful decrypt must never be read as verifying the fields above.
   * Wire key is `header_authenticated` — see
   * `crates/kasirmu-bridge/src/data/dto.rs:109`.
   */
  header_authenticated: boolean;
}

/**
 * Result of an import operation with per-type counts.
 * Wire keys are snake_case — see [`BackupStatus`].
 */
export interface ImportDataResult {
  products_imported: number;
  categories_imported: number;
  /** Sales this import actually WROTE. Existing sales are skipped, not updated. */
  sales_imported: number;
  /** Sales the package carried that this store already had and the import left alone. */
  sales_skipped: number;
  customers_imported: number;
  users_imported: number;
  settings_imported: number;
}

// ── File dialog helpers ───────────────────────────────────────
//
// Both pickers return a string that the callers pass straight to Rust as a
// path, and a `content://` URI is not one. So each of them bridges what the
// dialog gave it (see `@/api/file-bridge` for the mechanism and for the
// scope asymmetry that makes a cache path need an `fs:scope` entry while a URI
// does not). The bridge changes what the string *is*, never its type — no
// caller in `features/settings/` learns that Android has two kinds of file.
//
// Each stem below is mirrored by an `$APPCACHE/` allow-pattern in
// `apps/mobile-tauri/capabilities/mobile.json`.

/** Leading part of the export's cache filename. Mirrored by `$APPCACHE/export-*`. */
const EXPORT_STEM = 'export-';

/** Leading part of the import's cache filename. Mirrored by `$APPCACHE/import-*`. */
const IMPORT_STEM = 'import-';

/** Leading part of the backup's cache filename. Mirrored by `$APPCACHE/backup-*`. */
const BACKUP_STEM = 'backup-';

/** Extension of a `.kasirpkg` package, on both sides of the bridge. */
const PACKAGE_EXTENSION = '.kasirpkg';

/**
 * Where the user's chosen export destination is, while the export is in flight.
 *
 * The outbound bridge needs two values but `exportData` only receives one:
 * Rust can write to a cache path and cannot write to a URI, so the command is
 * handed the cache path and the URI the user actually picked has to survive
 * until the bytes exist. A single slot, overwritten by the next pick and
 * cleared by the export that consumes it — not a registry, because only one
 * export can be in flight (`useExportWizard` guards with `exportingRef`).
 */
let pendingExport: { cachePath: string; destination: string } | null = null;

/**
 * Where the user's chosen backup destination is, while the backup is in flight.
 *
 * The tablet's `create_backup_to` writes to a cache path (Rust cannot open a
 * `content://` URI), and the bytes are walked out to the destination the user
 * actually picked afterwards — the same two-leg cross `pendingExport` drives for
 * export. A single slot, overwritten by the next pick and cleared by the backup
 * that consumes it.
 */
let pendingBackup: { cachePath: string; destination: string } | null = null;

/**
 * Open a save dialog to choose an export destination.
 *
 * Returns a path `export_data` can write to — which on Android is a cache path,
 * not the destination the user chose. The real destination is carried by
 * `pendingExport` and applied by `exportData`, so the caller's contract is
 * unchanged: hand back what this returned.
 *
 * Returns `null` when the user dismissed the dialog, on both shells.
 */
export const pickExportPath = async (): Promise<string | null> => {
  const chosen = await save({
    defaultPath: `kasir_export_${new Date().toISOString().slice(0, 10)}.kasirpkg`,
    filters: [{ name: 'kasir.mu Package', extensions: ['kasirpkg', 'ozpkg'] }],
  });
  if (!chosen) return null;

  // Desktop: the chosen value is already a writable path.
  if (!isContentUri(chosen)) {
    pendingExport = null;
    return chosen;
  }

  const cachePath = await cachePathFor(EXPORT_STEM, PACKAGE_EXTENSION);
  pendingExport = { cachePath, destination: chosen };
  return cachePath;
};

/**
 * Open a file picker to select an `.kasirpkg` import file.
 *
 * On Android the picked URI is copied into the app cache and the copy's path is
 * returned, because `import_preview` and `import_data` read the file with
 * `tokio::fs` and a URI is not openable that way.
 *
 * The copy is deliberately **not** deleted afterwards. It is read twice — once
 * to preview, once to import — with a password prompt and a confirm dialog in
 * between, so it has to outlive this call, and there is no point in the flow
 * where every consumer is known to be finished. Android reclaims the app cache
 * on its own; a package left there costs disk the OS was going to take back
 * anyway. (Contrast the image pickers, whose single ingest call is followed by
 * an explicit `release`.) What is shown to the operator as the selected file is
 * this path, which is the same kind of absolute path desktop already showed.
 *
 * Returns `null` when the user dismissed the dialog, on both shells.
 */
export const pickImportFile = async (): Promise<string | null> => {
  const picked = await open({
    filters: [{ name: 'kasir.mu Package', extensions: ['kasirpkg', 'ozpkg'] }],
    multiple: false,
  });
  if (!picked) return null;

  const source = Array.isArray(picked) ? picked[0] : picked;
  if (!source) return null;

  if (!isContentUri(source)) return source;

  const bridged = await copyUriToCache(source, IMPORT_STEM, PACKAGE_EXTENSION);
  return bridged.path;
};

/**
 * Open a save dialog to choose a backup destination (tablet only).
 *
 * The desktop's `create_backup` / `create_backup_scoped` write to the shell's
 * `default_backup_path` with no destination, so the tablet uses a different
 * command, `create_backup_to`, which takes the path this returns. On Android that
 * is a cache path, not the destination the user chose — the real destination rides
 * `pendingBackup` and is applied by `createBackupTo`, so the caller's contract is
 * unchanged: hand back what this returned.
 *
 * Returns `null` when the user dismissed the dialog, on both shells.
 */
export const pickBackupPath = async (): Promise<string | null> => {
  const chosen = await save({
    defaultPath: `kasir_backup_${new Date().toISOString().slice(0, 10)}.backup.db`,
    filters: [{ name: 'kasir.mu Backup', extensions: ['backup.db', 'db'] }],
  });
  if (!chosen) return null;

  // Desktop: the chosen value is already a writable path.
  if (!isContentUri(chosen)) {
    pendingBackup = null;
    return chosen;
  }

  const cachePath = await cachePathFor(BACKUP_STEM, '.backup.db');
  pendingBackup = { cachePath, destination: chosen };
  return cachePath;
};

// ── IPC calls ─────────────────────────────────────────────────

/** Get the current backup status (session + DATA_EXPORT; BR-S1 removed the ungated twin). */
export const getBackupStatus = (sessionToken: string): Promise<BackupStatus> =>
  loggedInvoke<BackupStatus>('get_backup_status_scoped', { sessionToken });

/**
 * Session-scoped variant of [`getBackupStatus`].
 *
 * The Rust command `get_backup_status_scoped` was added in 62e30fd7 as an F-017 security-audit
 * item and enforces `permissions::DATA_EXPORT` before delegating to the unscoped handler. It was
 * registered in the desktop shell's `generate_handler!` and documented in api-reference.md:96, but nothing in ui/src ever
 * called it -- so the audit item was recorded complete while every UI path still used the
 * unchecked command. Same for `createBackupScoped` below.
 */
export const getBackupStatusScoped = (sessionToken: string): Promise<BackupStatus> =>
  loggedInvoke<BackupStatus>('get_backup_status_scoped', { sessionToken });

/** Create a new database backup (session + DATA_EXPORT; BR-S1 removed the ungated twin). */
export const createBackup = (sessionToken: string): Promise<BackupResult> =>
  loggedInvoke<BackupResult>('create_backup_scoped', { sessionToken });

/**
 * Session-scoped variant of [`createBackup`], enforcing `permissions::DATA_EXPORT`.
 *
 * Without it any session -- including one with no data-export right -- can write a full copy of
 * the database to disk, because the unscoped `create_backup` takes no session token at all.
 */
export const createBackupScoped = (sessionToken: string): Promise<BackupResult> =>
  loggedInvoke<BackupResult>('create_backup_scoped', { sessionToken });

/**
 * Backup to an operator-chosen destination (tablet only).
 *
 * `targetPath` must be what `pickBackupPath` returned. On Android that is a cache
 * path, so once the command has written it the bytes still have to reach the
 * destination the user actually chose — `copyCacheToUri` moves them and drops the
 * cache copy, mirroring `exportData`. `result.path` is reported as the user's
 * destination rather than the cache path, for the same reason export does.
 *
 * The desktop never calls this: it keeps `create_backup` / `create_backup_scoped`,
 * which take no destination. Only the tablet shell registers `create_backup_to`.
 */
export const createBackupTo = async (
  sessionToken: string,
  targetPath: string,
): Promise<BackupResult> => {
  const result = await loggedInvoke<BackupResult>('create_backup_to', {
    sessionToken,
    targetPath,
  });

  const pending = pendingBackup;
  if (!pending || pending.cachePath !== targetPath) return result;

  pendingBackup = null;
  await copyCacheToUri(pending.cachePath, pending.destination);
  return { ...result, path: pending.destination };
};

/**
 * Export store data to an encrypted .kasirpkg file.
 *
 * `args.outputPath` must be what `pickExportPath` returned. On Android that is
 * a cache path, so once the command has written it the bytes still have to
 * reach the destination the user actually chose — `copyCacheToUri` moves them
 * and drops the cache copy.
 *
 * `result.path` is reported as the user's destination rather than the cache
 * path, because the cache copy is gone by the time the caller shows it, and
 * "Data exported to:" pointing at a deleted temp file is worse than pointing at
 * the URI the user picked.
 */
export const exportData = async (
  sessionToken: string,
  args: ExportDataArgs,
): Promise<ExportDataResult> => {
  const result = await loggedInvoke<ExportDataResult>('export_data', {
    sessionToken,
    args,
  });

  const pending = pendingExport;
  if (!pending || pending.cachePath !== args.outputPath) return result;

  pendingExport = null;
  await copyCacheToUri(pending.cachePath, pending.destination);
  return { ...result, path: pending.destination };
};

/**
 * Export data WITHOUT a session token — the read-only local twin (ADR #58 §4a Q-A
 * option 3). Called from the revoked-tenant screen when sessions are refused and
 * `export_data` is therefore unreachable. Read-only and local-only by construction:
 * the Rust twin shares `export_data`'s body and emits `export_ungated_no_session`
 * to the operator log.
 */
export const exportDataWithoutSession = async (
  args: ExportDataArgs,
): Promise<ExportDataResult> => {
  const result = await loggedInvoke<ExportDataResult>('export_data_without_session', {
    args,
  });

  const pending = pendingExport;
  if (!pending || pending.cachePath !== args.outputPath) return result;

  pendingExport = null;
  await copyCacheToUri(pending.cachePath, pending.destination);
  return { ...result, path: pending.destination };
};


/** Preview an .kasirpkg import file to see its contents before importing. */
export const importPreview = (
  sessionToken: string,
  filePath: string,
  password: string,
): Promise<ImportPreviewResult> =>
  loggedInvoke<ImportPreviewResult>('import_preview', {
    sessionToken,
    args: { file_path: filePath, password },
  });

/** Import data from an encrypted .kasirpkg file. */
export const importData = (
  sessionToken: string,
  filePath: string,
  password: string,
): Promise<ImportDataResult> =>
  loggedInvoke<ImportDataResult>('import_data', {
    sessionToken,
    args: { file_path: filePath, password },
  });

// ── C8 S5b: the restore surface ───────────────────────────────
//
// All three commands are DESKTOP-only and every one of them resolves a session
// on the Rust side (apps/desktop-tauri/src/commands/data.rs:144-209), so unlike
// `getBackupStatus` there is no unscoped twin to fall back to: without a
// session token these cannot be called at all, and the UI says so rather than
// firing a doomed invoke.
//
// WIRE KEYS ARE SNAKE_CASE throughout — the Rust DTOs in
// crates/kasirmu-bridge/src/data/dto.rs:117-191 derive `Serialize` with no
// `rename_all`, the same trap `BackupStatus` documents above. `size_bytes`,
// `candidate_schema` and `candidate_path` are NOT camelCase on the wire.

/**
 * One backup generation found beside the live database.
 *
 * `verdict` is the core's stable wire name (`Acceptable`, `OlderButAcceptable`,
 * `NewerThanThisBuild`, `Corrupt`), never a bool — an operator has to be told
 * *why* a generation is unusable, which is what `reason` carries. A generation
 * that exists but FAILS validation is still listed, as `Corrupt`: omitting it
 * would hide the one thing the list exists to show.
 *
 * NOTE there is deliberately no `store_name` field. See {@link prepareRestore}.
 */
export interface RestoreCandidate {
  generation: number;
  path: string;
  size_bytes: number;
  modified: string | null;
  verdict: string;
  restorable: boolean;
  reason: string;
  candidate_schema: string | null;
  build_schema: string | null;
}

/** Result of listing the generations beside the live database. */
export interface ListRestoreCandidatesResult {
  candidates: RestoreCandidate[];
  generations_examined: number;
}

/**
 * Arguments for requesting a restore.
 *
 * `confirm_store_name` is the operator retyping the store name that the
 * CANDIDATE database carries — not the live store's name, because the live
 * database is the one being replaced.
 *
 * ⚠️ THE UI MUST NOT PRE-FILL, SUGGEST OR DISPLAY THIS VALUE. The bridge
 * derives the expected name itself and deliberately does not echo it back
 * (crates/kasirmu-bridge/src/data/restore.rs:209-210: "the confirmation is only
 * a real barrier if the answer is not in the error"). `RestoreCandidate`
 * therefore carries no store name, and a UI that surfaced one — from the live
 * store, from an export preview, from anywhere — would hand the operator the
 * answer and reduce a deliberate barrier to a copy-paste. The field is a typed
 * confirmation on purpose.
 */
export interface RestorePrepareArgs {
  candidate_path: string;
  confirm_store_name: string;
}

/** Result of requesting a restore. The restore itself happens on the NEXT boot. */
export interface RestorePrepareResult {
  candidate_path: string;
  request_path: string;
  requested_at: string;
  verdict: string;
  candidate_schema: string | null;
}

/** Whether a restore request file is pending beside the live database. */
export interface RestoreStatus {
  pending: boolean;
  candidate_path: string | null;
  requested_at: string | null;
  verdict: string | null;
  /** Set when the request file exists but could not be read or parsed. */
  error: string | null;
}

/** List the backup generations beside the live database, each with its verdict. */
export const listRestoreCandidates = (
  sessionToken: string,
): Promise<ListRestoreCandidatesResult> =>
  loggedInvoke<ListRestoreCandidatesResult>('list_restore_candidates', { sessionToken });

/** Read whether a restore request is already pending. */
export const getRestoreStatus = (sessionToken: string): Promise<RestoreStatus> =>
  loggedInvoke<RestoreStatus>('restore_status', { sessionToken });

/**
 * Request a restore of `args.candidate_path` on the next boot.
 *
 * REFUSED rather than queued: an unusable candidate, or a store name that does
 * not match the candidate's own, returns an error and writes no request file.
 */
export const prepareRestore = (
  sessionToken: string,
  args: RestorePrepareArgs,
): Promise<RestorePrepareResult> =>
  loggedInvoke<RestorePrepareResult>('restore_prepare', { sessionToken, args });
