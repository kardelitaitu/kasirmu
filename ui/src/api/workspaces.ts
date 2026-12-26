// Specta migration: DTOs are generated from Rust. The pre-session
// picker doors, `list_all_workspaces_scoped` and `resolve_boot_store`
// are registered on both shells (generated/tablet.ts); the remaining
// scoped instance doors are desktop-only (generated/desktop.ts), so
// they reject on tablet exactly as the hand-invoked calls did.
//
// Wire truth the hand mirror got wrong: `BootResolution` is
// camelCase with required fields (`isBound`/`storeId`, `instanceId`
// required-nullable) — the snake_case optional twin shape never
// arrives from either shell.

import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  BootResolution_Serialize,
  WorkspaceDto_Serialize,
  WorkspaceScreenDto as GeneratedWorkspaceScreenDto,
  WorkspaceTypeDto as GeneratedWorkspaceTypeDto,
} from './generated/tablet';
import type { CreateInstanceRequest_Deserialize } from './generated/desktop';

// ── Workspace Instance DTO (ADR #4 Phase 1) ────────────────────────────

/**
 * Full workspace instance DTO returned by the backend (generated,
 * snake_case wire). Contains the resolution chain: store → instance → type.
 */
export type WorkspaceDto = WorkspaceDto_Serialize;

/** Screen (nav item) within a workspace type (generated, snake_case wire). */
export type WorkspaceScreenDto = GeneratedWorkspaceScreenDto;

/** Request body for creating a workspace instance (generated, snake_case wire). */
export type CreateInstanceRequest = CreateInstanceRequest_Deserialize;

/** Workspace type row from the scoped listing (generated). */
export type WorkspaceTypeDto = GeneratedWorkspaceTypeDto;

// ── Boot Resolution (ADR #4 Phase 3) ──────────────────────────────────

/** DTO returned by resolve_boot_store (generated, camelCase wire). */
export type BootResolution = BootResolution_Serialize;

/**
 * Resolve the active store and instance from device binding at boot time.
 *
 * Called once before authentication to determine which store database
 * to open and whether to skip the workspace picker.
 *
 * Resolution:
 * 1. Looks up terminal by device_id (hostname).
 * 2. If terminal has valid HMAC-signed device binding:
 *    - If bound to both store + instance → returns both (skip pickers).
 *    - If bound to store only → returns store (skip store picker).
 * 3. Otherwise → returns the primary store.
 */
export async function resolveBootStore(
  deviceId?: string,
): Promise<BootResolution> {
  return commands.resolveBootStore(deviceId ?? null);
}

// ── Scoped Commands (ADR #7, desktop-only unless noted) ───────────────

/** List workspace instances for the session user within their store. ADR #7. Desktop-only. */
export async function listWorkspacesScoped(
  sessionToken: string,
): Promise<WorkspaceDto[]> {
  return desktopCommands.listWorkspacesScoped(sessionToken);
}

/** Get a single workspace instance. `is_default` reflects the session user. ADR #7. Desktop-only. */
export async function getWorkspaceInstanceScoped(
  sessionToken: string,
  instanceId: string,
): Promise<WorkspaceDto> {
  return desktopCommands.getWorkspaceInstanceScoped(sessionToken, instanceId);
}

/** Create a new workspace instance (admin). Permission from session. ADR #7. Desktop-only. */
export async function createWorkspaceInstanceScoped(
  sessionToken: string,
  req: CreateInstanceRequest,
): Promise<WorkspaceDto> {
  return desktopCommands.createWorkspaceInstanceScoped(sessionToken, req);
}

/** Editable fields of a workspace instance. `type_key` and `store_id` are immutable. */
export interface UpdateInstanceFields {
  name: string;
  description?: string;
  colour?: string;
}

/** Update a workspace instance's name/description/colour (admin). ADR #7. Desktop-only. */
export async function updateWorkspaceInstanceScoped(
  sessionToken: string,
  instanceId: string,
  fields: UpdateInstanceFields,
): Promise<void> {
  await desktopCommands.updateWorkspaceInstanceScoped(
    sessionToken,
    instanceId,
    fields.name,
    fields.description ?? null,
    fields.colour ?? null,
  );
}

/** Archive (soft-delete) a workspace instance (admin). ADR #7. Desktop-only. */
export async function archiveWorkspaceInstanceScoped(
  sessionToken: string,
  instanceId: string,
): Promise<void> {
  await desktopCommands.archiveWorkspaceInstanceScoped(sessionToken, instanceId);
}

/** List screens for a workspace type from the store-scoped database. ADR #7. Desktop-only. */
export async function listWorkspaceScreensScoped(
  sessionToken: string,
  typeKey: string,
): Promise<WorkspaceScreenDto[]> {
  return desktopCommands.listWorkspaceScreensScoped(sessionToken, typeKey);
}

/** Replace all instance assignments for a user. Caller permission from session. ADR #7. Desktop-only. */
export async function setUserWorkspaceInstancesScoped(
  sessionToken: string,
  userId: string,
  instanceIds: string[],
  defaultInstanceId?: string,
): Promise<void> {
  await desktopCommands.setUserWorkspaceInstancesScoped(
    sessionToken,
    userId,
    instanceIds,
    defaultInstanceId ?? null,
  );
}

/** Get instance IDs assigned to a user. Permission check from session. ADR #7. Desktop-only. */
export async function getUserWorkspaceInstancesScoped(
  sessionToken: string,
  userId: string,
): Promise<string[]> {
  return desktopCommands.getUserWorkspaceInstancesScoped(sessionToken, userId);
}

// ── Original Commands (deprecated for multi-store — ADR #7) ────────────

/**
 * @deprecated Required only during pre-session workspace selection. Once a
 * session exists, use listWorkspacesScoped so the store and permissions are
 * resolved from the session token.
 *
 * audit-open-findings: the backend resolves the caller's REAL role from the picker
 * ticket — caller-supplied role/user are no longer accepted.
 */
export async function listWorkspaces(
  pickerTicket: string,
  storeId: string,
): Promise<WorkspaceDto[]> {
  return commands.listWorkspaces(pickerTicket, storeId);
}

/**
 * List workspace instances in an explicitly named store for the session
 * user (audit-open-findings). Authenticated replacement for the terminal-management
 * screen's cross-store instance picker. Desktop-only.
 */
export async function listWorkspacesForStoreScoped(
  sessionToken: string,
  storeId: string,
): Promise<WorkspaceDto[]> {
  return desktopCommands.listWorkspacesForStoreScoped(sessionToken, storeId);
}

/**
 * List screens during pre-session workspace selection.
 *
 * The explicit store ID keeps this bootstrap read on the selected store
 * database, but only after the picker ticket (audit-open-findings) proves a real login.
 * Authenticated callers should use listWorkspaceScreensScoped.
 */
export async function listWorkspaceScreens(
  pickerTicket: string,
  typeKey: string,
  storeId: string,
): Promise<WorkspaceScreenDto[]> {
  return commands.listWorkspaceScreens(pickerTicket, typeKey, storeId);
}

// ── Legacy Commands (backward compatible, deprecated) ──────────────────

/** Standard seeded workspace types used as fallback when scoped listing is unavailable. */
export const DEFAULT_WORKSPACE_TYPES: WorkspaceTypeDto[] = [
  {
    key: 'restaurant-pos',
    name: 'Restaurant POS',
    description: 'Cashier terminal for restaurant ordering with menu categories and table management',
    icon: 'restaurant',
  },
  {
    key: 'store-pos',
    name: 'Store POS',
    description: 'Cashier terminal for retail with product lookup, customer management, and loyalty',
    icon: 'store',
  },
  {
    key: 'retail-pos',
    name: 'Retail POS',
    description: 'Cashier terminal for retail checkout',
    icon: 'store',
  },
  {
    key: 'warehouse',
    name: 'Warehouse',
    description: 'Manage products, stock levels, bundles, categories, and inventory reports',
    icon: 'inventory',
  },
  {
    key: 'admin',
    name: 'Admin',
    description: 'System settings, staff management, reports, audit logs, and configuration',
    icon: 'admin',
  },
  {
    key: 'kds',
    name: 'Kitchen Display',
    description: 'Order queue display for the kitchen — tap tickets to advance their status',
    icon: 'kds',
  },
];

/** List all workspace types (scoped — ADR #7). Falls back to standard types if unavailable. */
export async function listAllWorkspacesScoped(
  sessionToken: string,
): Promise<WorkspaceTypeDto[]> {
  return commands.listAllWorkspacesScoped(sessionToken).catch((err) => {
    const msg = typeof err === 'string' ? err : err instanceof Error ? err.message : String(err ?? '');
    if (
      msg.includes('list_all_workspaces_scoped') ||
      msg.toLowerCase().includes('not found') ||
      msg.toLowerCase().includes('unrecognized')
    ) {
      return DEFAULT_WORKSPACE_TYPES;
    }
    throw err;
  });
}

// ── §J Quota Remediation (over-quota suspend / recover) ─────────────────

/**
 * Suspend a store's surplus workspace instances after a tier downgrade
 * (ADR #5 Phase 3c, the §J remediation path). Least-recently-used instances are
 * moved to `quota_suspended`; resolves to the count actually suspended.
 *
 * `storeId` is optional and that optionality is the point: omitted, the command
 * acts on the caller's own store (its historical behaviour). Passed, it acts on
 * that location instead — which is what the owner-facing over-quota card needs,
 * because the card reports the whole tenant while the session is bound to a
 * single store. The backend validates the id against `locations` before opening
 * any store database and rejects an unknown one, so a typo is an error rather
 * than a silent no-op on a freshly created empty store.
 *
 * Desktop-only: not registered on tablet (recorded product choice, the same
 * precedent as memo authoring and payables).
 */
export async function suspendSurplusWorkspaceInstancesScoped(
  sessionToken: string,
  storeId?: string,
): Promise<number> {
  return desktopCommands.suspendSurplusWorkspaceInstancesScoped(sessionToken, storeId ?? null);
}

/**
 * Recover a store's `quota_suspended` workspace instances after a tier upgrade
 * (ADR #5 Phase 3b) — the inverse of {@link suspendSurplusWorkspaceInstancesScoped}
 * and the reason suspension is a safe remediation to offer: nothing is destroyed,
 * so an upgrade can hand the instances back. Returns the count restored.
 *
 * Same optional `storeId` semantics and the same desktop-only registration.
 */
export async function recoverWorkspaceInstancesScoped(
  sessionToken: string,
  storeId?: string,
): Promise<number> {
  return desktopCommands.recoverWorkspaceInstancesScoped(sessionToken, storeId ?? null);
}
