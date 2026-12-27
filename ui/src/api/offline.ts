// ── Offline Queue & Cloud Sync ────────────────────────────────────

import { commands } from './generated/tablet';
import type {
  EnqueueOfflineArgs_Deserialize,
  OfflineQueueItemDto_Serialize,
  OfflineQueueSummaryDto_Serialize,
  RemoteSyncFailureDto as GeneratedRemoteSyncFailureDto,
  SyncResult_Serialize,
} from './generated/tablet';
import type {
  PingResult_Serialize,
  PullResult_Serialize,
  SyncAttemptResult_Serialize,
  SyncPullArgs as GeneratedSyncPullArgs,
  SyncSettingsDto_Serialize,
  TenantPlanResult_Serialize,
  TokenResult_Serialize,
  UpdateSyncSettingsArgs_Deserialize,
} from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  PgDaemonStatus_Serialize,
  PgSyncSettingsDto_Serialize,
  SyncIdleReason as GeneratedSyncIdleReason,
  UpdatePgSyncSettingsArgs_Deserialize,
} from './generated/desktop';

// ── Offline Queue ────────────────────────────────────────────────
//
// Specta migration: the queue DTOs are generated from Rust
// (generated/tablet.ts; both shells register the same nine doors).
// Response shapes re-export the generated `_Serialize` type; the
// enqueue argument is the `_Deserialize` type with the priority
// narrowing kept as a documented UI-side intersection. Generated
// calls route through loggedInvoke; wrapper signatures are preserved.
// Wire truth the hand mirror got wrong: SyncResult.planRequired is
// always present, not optional. The enqueue/list-pending doors have
// no UI wrapper (registry-only, as before).

/** An item in the offline action queue (generated). */
export type OfflineQueueItemDto = OfflineQueueItemDto_Serialize;

/** Arguments for enqueuing an offline action (generated, priority narrowed). */
export type EnqueueOfflineArgs = Omit<EnqueueOfflineArgs_Deserialize, 'priority'> & {
  priority?: 'critical' | 'normal' | 'low' | null;
};

/** Result of a manual retry of the pending offline queue (generated). */
export type SyncResult = SyncResult_Serialize;

/** Summary of offline queue status (P1-6 sync observability) (generated). */
export type OfflineQueueSummaryDto = OfflineQueueSummaryDto_Serialize;

/** Get offline queue status summary (scoped — ADR #7). */
export const getOfflineQueueStatusSummaryScoped = (
  sessionToken: string,
): Promise<OfflineQueueSummaryDto> => commands.offlineQueueStatusSummaryScoped(sessionToken);

/** List all offline actions (scoped — ADR #7). */
export const listAllOfflineScoped = (sessionToken: string): Promise<OfflineQueueItemDto[]> =>
  commands.listAllOfflineScoped(sessionToken);

/** Get the count of pending offline actions (scoped — ADR #7). */
export const pendingOfflineCountScoped = (sessionToken: string): Promise<number> =>
  commands.pendingOfflineCountScoped(sessionToken);

/** Retry syncing all pending offline actions (scoped — ADR #7). */
export const retryOfflineSyncScoped = (sessionToken: string): Promise<SyncResult> =>
  commands.retryOfflineSyncScoped(sessionToken);

/** Delete an offline queue item (scoped). */
export const deleteOfflineItemScoped = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteOfflineItemScoped(sessionToken, id).then(() => undefined);

// ── Remote Dead-Letter (quarantined pulls) ────────────────────────

/**
 * A remote sync item that repeatedly failed to apply during a pull and
 * was quarantined in `sync_remote_failures` (SYNC-09 / SYNC-11) (generated).
 */
export type RemoteSyncFailureDto = GeneratedRemoteSyncFailureDto;

/** List remote failures (scoped — ADR #7). */
export const listRemoteFailuresScoped = (
  sessionToken: string,
): Promise<RemoteSyncFailureDto[]> => commands.listRemoteFailuresScoped(sessionToken);

/** Requeue a dead-lettered remote item (scoped). */
export const requeueRemoteFailureScoped = (sessionToken: string, itemId: string): Promise<void> =>
  commands.requeueRemoteFailureScoped(sessionToken, { itemId }).then(() => undefined);

// ── Cloud Sync Settings ──────────────────────────────────────────
//
// Specta migration: the ten cloud-sync doors are collected on BOTH
// shells with identical bridge/core DTOs (verified type-identical in
// the generated bindings); their wrappers route through the tablet
// bindings (generated/tablet.ts) — identical invoke names and named
// payloads work on the desktop shell too. Positional order follows
// the tablet signatures, which differ from desktop on
// update_sync_settings_scoped / sync_pull_scoped (session token
// first). The PG trio, PG settings pair and settings-changed sink
// (sixteen desktop sync doors in total) stay on the desktop bindings
// and reject on tablet exactly as the hand-invoked calls did.
// Generated calls route through loggedInvoke; wrapper signatures are
// preserved, with the plan narrowing kept as a UI-side intersection.
//
// Wire truth the hand mirrors got wrong: `SyncAttemptResult` is
// snake_case (`plan_required`, always present), not optional
// `planRequired`; `PullResult` counts are snake_case
// (`products_pulled`/`tax_rates_pulled`/`users_pulled`), not
// camelCase; `PgSyncSettingsDto` carries `requireTls` and
// `UpdatePgSyncSettingsArgs` carries optional `requireTls`;
// `PgDaemonStatus` carries `idleReason`
// (`sync_disabled` | `pg_sync_disabled` | null).

/** Cloud sync configuration (generated). */
export type SyncSettingsDto = SyncSettingsDto_Serialize;

/** Arguments for updating cloud sync settings (generated). */
export type UpdateSyncSettingsArgs = UpdateSyncSettingsArgs_Deserialize;

/** Result of a sync run, including per-batch success/failure counts (generated). */
export type SyncAttemptResult = SyncAttemptResult_Serialize;

/** Result of pulling data from the cloud server (generated, snake_case wire). */
export type PullResult = PullResult_Serialize;

/** Get cloud sync settings resolved from a session token. ADR #7. */
export const getSyncSettingsScoped = (sessionToken: string): Promise<SyncSettingsDto> =>
  commands.getSyncSettingsScoped(sessionToken);

/** Update the cloud sync settings (scoped — ADR #7). */
export const updateSyncSettingsScoped = async (
  sessionToken: string,
  args: UpdateSyncSettingsArgs,
): Promise<void> => {
  await commands.updateSyncSettingsScoped(sessionToken, args);
};

/** Run a sync cycle (scoped — ADR #7). */
export const syncRunScoped = (sessionToken: string): Promise<SyncAttemptResult> =>
  commands.syncRunScoped(sessionToken);

// ── PostgreSQL sync settings & daemon ──────────────────────────────

/** PostgreSQL sync configuration (generated). */
export type PgSyncSettingsDto = PgSyncSettingsDto_Serialize;

/** Arguments for updating PostgreSQL sync settings (generated). `password`
 *  is only written when provided — omit it to keep the stored secret
 *  untouched. */
export type UpdatePgSyncSettingsArgs = UpdatePgSyncSettingsArgs_Deserialize;

/** Why a sync daemon cycle idled by configuration (generated). */
export type SyncIdleReason = GeneratedSyncIdleReason;

/** Snapshot of the PG sync daemon's state (generated). `pendingCount` /
 *  `deadLetterCount` are -1 when the count could not be read: -1 is
 *  unknown, not an empty queue. */
export type PgDaemonStatusDto = PgDaemonStatus_Serialize;

/** Get the PostgreSQL sync settings (scoped — ADR #7). Desktop-only. */
export const getPgSyncSettingsScoped = (sessionToken: string): Promise<PgSyncSettingsDto> =>
  desktopCommands.getPgSyncSettingsScoped(sessionToken);

/** Update the PostgreSQL sync settings (scoped — ADR #7). Desktop-only. */
export const updatePgSyncSettingsScoped = async (
  sessionToken: string,
  args: UpdatePgSyncSettingsArgs,
): Promise<void> => {
  await desktopCommands.updatePgSyncSettingsScoped(args, sessionToken);
};

/** Get the PG sync daemon's current status (scoped — ADR #7). Desktop-only. */
export const pgSyncStatusScoped = (sessionToken: string): Promise<PgDaemonStatusDto> =>
  desktopCommands.pgSyncStatusScoped(sessionToken);

/** Start the background PG sync daemon (scoped — ADR #7). Desktop-only. */
export const pgSyncStartScoped = async (sessionToken: string): Promise<void> => {
  await desktopCommands.pgSyncStartScoped(sessionToken);
};

/** Stop the background PG sync daemon (scoped — ADR #7). Desktop-only. */
export const pgSyncStopScoped = async (sessionToken: string): Promise<void> => {
  await desktopCommands.pgSyncStopScoped(sessionToken);
};

/**
 * Arguments for a destructive snapshot pull (generated).
 *
 * SYNC-03: `confirmDestructive` must be `true` for the backend command
 * to proceed — it rejects any call without explicit user consent.
 */
export type SyncPullArgs = GeneratedSyncPullArgs;

/**
 * Pull data (products, tax rates, users) from the cloud server.
 *
 * SYNC-03: the destructive consent is part of the IPC contract — the
 * caller must pass `{ confirmDestructive: true }` after showing a
 * confirmation dialog. (scoped — ADR #7)
 */
export const syncPullScoped = (sessionToken: string, args: SyncPullArgs): Promise<PullResult> =>
  commands.syncPullScoped(sessionToken, args);

// ── Tenant plan (ADR sync-plan-gating) ─────────────────────────

/** Result of reading the caller's own sync plan from the server
 *  (generated, plan narrowed). */
export type SyncPlanResult = Omit<TenantPlanResult_Serialize, 'plan'> & {
  plan: 'free' | 'pro' | null;
};

/** Get sync plan (scoped — ADR #7). */
export const getSyncPlanScoped = (sessionToken: string): Promise<SyncPlanResult> =>
  commands.getSyncPlanScoped(sessionToken) as Promise<SyncPlanResult>;

// ── Connection Test ──────────────────────────────────────────────

/**
 * Result of pinging the cloud server's health endpoint (generated).
 * `auth` is optional on the wire (skip-serializing when no credential
 * check was made): absence means "not checked", never success.
 */
export type PingResult = PingResult_Serialize;

/** Test connectivity to the configured cloud server (H-6: URL always resolved from saved settings). */
export const testSyncConnection = (): Promise<PingResult> => commands.testSyncConnection();

/** Test connectivity (scoped — ADR #7). */
export const testSyncConnectionScoped = (sessionToken: string): Promise<PingResult> =>
  commands.testSyncConnectionScoped(sessionToken);

// ── Token Request ────────────────────────────────────────────────

/** Result of requesting a new JWT API token from the cloud server (generated). */
export type TokenResult = TokenResult_Serialize;

/** Request a new JWT token (scoped — ADR #7). */
export const requestSyncTokenScoped = (sessionToken: string): Promise<TokenResult> =>
  commands.requestSyncTokenScoped(sessionToken);
