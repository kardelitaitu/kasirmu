// ── Data Management IPC: backup, export/import .kasirpkg ──────────
//
// Specta migration: DTOs are generated from Rust. Shared doors
// (export/import/create_backup_to/export without session) use
// generated/tablet.ts; backup-status/create-backup/restore doors are
// desktop-only (generated/desktop.ts). Wire keys are snake_case
// throughout these DTOs (no serde rename_all) — including
// ExportDataArgs (`output_path`/`date_from`/`date_to`), which the
// hand mirror claimed were camelCase, so a real export call carried
// no output_path and was refused by serde.

import { open, save } from '@tauri-apps/plugin-dialog';
import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  BackupResult as GeneratedBackupResult,
  BackupStatus_Serialize,
  ExportDataArgs_Deserialize,
  ExportDataResult as GeneratedExportDataResult,
  ImportDataResult as GeneratedImportDataResult,
  ImportPreviewResult_Serialize,
  ListRestoreCandidatesResult_Serialize,
  RestoreCandidate_Serialize,
  RestorePrepareArgs as GeneratedRestorePrepareArgs,
  RestorePrepareResult_Serialize,
  RestoreStatus_Serialize,
} from './generated/desktop';
import {
  cachePathFor,
  copyCacheToUri,
  copyUriToCache,
  isContentUri,
} from '@/api/file-bridge';

// ── Types (generated; snake_case wire) ────────────────────────

/** Current backup status information (generated). */
export type BackupStatus = BackupStatus_Serialize;

/** Result of a backup operation (generated). */
export type BackupResult = GeneratedBackupResult;

/** Arguments for exporting store data to an .kasirpkg file (generated). */
export type ExportDataArgs = ExportDataArgs_Deserialize;

/** Result of a data export operation (generated). */
export type ExportDataResult = GeneratedExportDataResult;

/** Preview of an .kasirpkg import file before actually importing (generated). */
export type ImportPreviewResult = ImportPreviewResult_Serialize;

/** Result of an import operation with per-type counts (generated). */
export type ImportDataResult = GeneratedImportDataResult;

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
  desktopCommands.getBackupStatusScoped(sessionToken);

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
  desktopCommands.getBackupStatusScoped(sessionToken);

/** Create a new database backup (session + DATA_EXPORT; BR-S1 removed the ungated twin). */
export const createBackup = (sessionToken: string): Promise<BackupResult> =>
  desktopCommands.createBackupScoped(sessionToken);

/**
 * Session-scoped variant of [`createBackup`], enforcing `permissions::DATA_EXPORT`.
 *
 * Without it any session -- including one with no data-export right -- can write a full copy of
 * the database to disk, because the unscoped `create_backup` takes no session token at all.
 */
export const createBackupScoped = (sessionToken: string): Promise<BackupResult> =>
  desktopCommands.createBackupScoped(sessionToken);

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
  const result = await commands.createBackupTo(sessionToken, targetPath);

  const pending = pendingBackup;
  if (!pending || pending.cachePath !== targetPath) return result;

  pendingBackup = null;
  await copyCacheToUri(pending.cachePath, pending.destination);
  return { ...result, path: pending.destination };
};

/**
 * Export store data to an encrypted .kasirpkg file.
 *
 * `args.output_path` must be what `pickExportPath` returned. On Android that is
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
  const result = await commands.exportData(sessionToken, args);

  const pending = pendingExport;
  if (!pending || pending.cachePath !== args.output_path) return result;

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
  const result = await desktopCommands.exportDataWithoutSession(args);

  const pending = pendingExport;
  if (!pending || pending.cachePath !== args.output_path) return result;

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
  commands.importPreview(sessionToken, { file_path: filePath, password });

/** Import data from an encrypted .kasirpkg file. */
export const importData = (
  sessionToken: string,
  filePath: string,
  password: string,
): Promise<ImportDataResult> =>
  commands.importData(sessionToken, { file_path: filePath, password });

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
export type RestoreCandidate = RestoreCandidate_Serialize;

/** Result of listing the generations beside the live database. */
export type ListRestoreCandidatesResult = ListRestoreCandidatesResult_Serialize;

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
export type RestorePrepareArgs = GeneratedRestorePrepareArgs;

/** Result of requesting a restore. The restore itself happens on the NEXT boot. */
export type RestorePrepareResult = RestorePrepareResult_Serialize;

/** Whether a restore request file is pending beside the live database. */
export type RestoreStatus = RestoreStatus_Serialize;

/** List the backup generations beside the live database, each with its verdict. */
export const listRestoreCandidates = (
  sessionToken: string,
): Promise<ListRestoreCandidatesResult> =>
  desktopCommands.listRestoreCandidates(sessionToken);

/** Read whether a restore request is already pending. */
export const getRestoreStatus = (sessionToken: string): Promise<RestoreStatus> =>
  desktopCommands.restoreStatus(sessionToken);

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
  desktopCommands.restorePrepare(sessionToken, args);
