// ── Sync Conflicts ────────────────────────────────────────────────
//
// Client for the manager-facing conflict review surface. The severity
// vocabulary mirrors the `severity` CHECK constraint on `sync_conflicts`
// (`high` | `medium` | `low`) — no second vocabulary may be invented here,
// or the filter tabs would silently stop matching rows.
//
// Specta migration: both doors are collected on the desktop shell
// (generated/desktop.ts); the tablet registers the same names
// hand-written with identical bridge DTOs, so the generated calls
// work on both shells until the tablet files join the registry.
// Generated calls route through loggedInvoke; the severity/status
// narrowing is kept as a documented UI-side intersection.
//
// Wire truth the hand mirror got wrong: `SyncConflictDto` carries no
// `tenant_id`, and `resolve_sync_conflict_scoped` returns a boolean
// (`false` when the row was not open), not a result object.

import { commands as desktopCommands } from './generated/desktop';
import type {
  ListSyncConflictsArgs_Deserialize,
  ResolveSyncConflictArgs as GeneratedResolveSyncConflictArgs,
  SyncConflictDto_Serialize,
} from './generated/desktop';

/** How urgent a flagged conflict is. Mirrors the SQL CHECK constraint. */
export type ConflictSeverity = 'high' | 'medium' | 'low';

/** Lifecycle of a conflict row. Mirrors the SQL CHECK constraint. */
export type ConflictStatus = 'open' | 'resolved' | 'dismissed';

/** A flagged divergence between two mutations of the same entity (generated, narrowed). */
export type SyncConflictDto = Omit<SyncConflictDto_Serialize, 'severity' | 'status'> & {
  severity: ConflictSeverity;
  status: ConflictStatus;
};

/** Optional filters for the list call. Omitted means "no filter" (generated, narrowed). */
export type ListSyncConflictsArgs = Omit<ListSyncConflictsArgs_Deserialize, 'status' | 'severity'> & {
  status?: ConflictStatus | null | undefined;
  severity?: ConflictSeverity | null | undefined;
};

/** Arguments for resolving a conflict (generated). */
export type ResolveSyncConflictArgs = GeneratedResolveSyncConflictArgs;

/** Human-readable labels for the severity filter tabs. */
export const SEVERITY_ORDER: readonly ConflictSeverity[] = ['high', 'medium', 'low'];

/** Narrow an untrusted string to a valid severity, defaulting to `high`. */
///
/// Fail toward the most urgent bucket: an unrecognised label should make a
/// conflict MORE visible, never hide it.
export function asSeverity(value: string | null | undefined): ConflictSeverity {
  return value === 'medium' || value === 'low' ? value : 'high';
}

/** List the current store's conflicts, newest first. */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function listSyncConflictsScoped(
  sessionToken: string,
  args: ListSyncConflictsArgs = {},
): Promise<SyncConflictDto[]> {
  return desktopCommands.listSyncConflictsScoped(sessionToken, args as ListSyncConflictsArgs_Deserialize) as Promise<SyncConflictDto[]>;
}

/** Record a manager's decision on a conflict. Returns `false` when the row was not open. */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function resolveSyncConflictScoped(
  sessionToken: string,
  args: ResolveSyncConflictArgs,
): Promise<boolean> {
  return desktopCommands.resolveSyncConflictScoped(sessionToken, args);
}
