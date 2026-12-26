/*
last audited 31-08-26 by RSA-Agent (user-role campaign, Section H)
findings: clean IPC contract — every call through loggedInvoke (no direct invoke), scoped args carry sessionToken only (no forgeable caller_user_id), identity masked by default (ADR #35 D6), quota rejection surfaced as typed subscriptionLimitExceeded subKind, RoleDto permissions documented display-only
next: batch into the fix-order phase | perf: n/a (presentational)
*/
// ── Staff: Login, Bootstrap, CRUD ──────────────────────────────────
//
// Specta (2026-12-26): auth + staff DTO types and command functions
// are generated from Rust (ui/src/api/generated/tablet.ts — both
// shells register the same eleven auth and sixteen staff commands
// with identical signatures). Generated calls route through
// loggedInvoke. Do not hand-mirror these DTOs here. Response DTOs
// re-export the generated `_Serialize` shape; argument types the
// `_Deserialize` shape. Wire truth the hand interfaces narrowed:
// AssignmentDto.scope_mode/scope_type are plain `string` (not unions);
// StaffMemberDto has no `code` field, `staff_code`/`created_at` are
// absent-or-string (never null) while `avatar`/`phone`/`deleted_at`
// are always present as string|null; ProfileViewDto's optional
// profile fields are always present as null and job_title/notes are
// required strings; RoleDto.deleted_at is always present. The avatar
// doors below are not part of this batch and stay hand-invoked.

import { loggedInvoke } from '@/utils/logged-invoke';
import { appErrorSubKind, parseAppError } from '@/utils/app-error';
import { commands } from './generated/tablet';
import type {
  AssignmentArgs_Deserialize,
  AssignmentDto_Serialize,
  BootstrapOwnerArgs as GeneratedBootstrapOwnerArgs,
  BootstrapOwnerResult_Serialize,
  CheckUsernameArgs as GeneratedCheckUsernameArgs,
  CheckUsernameResult as GeneratedCheckUsernameResult,
  CreateRoleArgs_Deserialize,
  CreateSessionArgs_Deserialize,
  CreateSessionResult_Serialize,
  CreateStaffScopedArgs_Deserialize,
  HasUsersResult as GeneratedHasUsersResult,
  LoginSession_Serialize,
  OrganizationSummary as GeneratedOrganizationSummary,
  PermissionKeyDto as GeneratedPermissionKeyDto,
  ProfileArgs_Deserialize,
  ProfileViewDto_Serialize,
  RefreshPickerTicketResult as GeneratedRefreshPickerTicketResult,
  RoleDto_Serialize,
  RoleHolderDto_Serialize,
  RoleHoldersDto_Serialize,
  SessionContextDto_Serialize,
  StaffLoginArgs_Deserialize,
  StaffLoginResult_Serialize,
  StaffMemberDto_Serialize,
  UpdateRoleArgs_Deserialize,
  UpdateStaffScopedArgs_Deserialize,
} from './generated/tablet';

// ── Auth ──────────────────────────────────────────────────────────

/** Arguments for staff login with PIN. */
export type StaffLoginArgs = StaffLoginArgs_Deserialize;
/** A login session with user and role info. `permissions` may include
 *  the `*` wildcard — use `hasGrantedPermission`, not a raw includes. */
export type LoginSessionDto = LoginSession_Serialize;
/** Result of a successful staff login, with the short-lived picker
 *  ticket for the pre-session workspace picker. */
export type StaffLoginResult = StaffLoginResult_Serialize;
/** Arguments for checking if a username exists. */
export type CheckUsernameArgs = GeneratedCheckUsernameArgs;
/** Result of the uniform username pre-check (STAFF-06): always
 *  `{ proceed: true }`, so it cannot enumerate staff. */
export type CheckUsernameResult = GeneratedCheckUsernameResult;

/** Check if a username exists and is active before proceeding to PIN. */
export const checkUsername = (args: CheckUsernameArgs): Promise<CheckUsernameResult> =>
  commands.staffCheckUsername(args);

/** Authenticate a staff member with username and PIN. */
export const staffLogin = (args: StaffLoginArgs): Promise<StaffLoginResult> =>
  commands.staffLogin(args);

/** Result of the `has_users` pre-auth check. */
export type HasUsersResult = GeneratedHasUsersResult;

/** Check whether any staff accounts exist (pre-auth, no details exposed). */
export const hasUsers = (): Promise<HasUsersResult> => commands.hasUsers();

// ── Bootstrap (first-owner, no auth required) ─────────────────────

/** Arguments for bootstrapping the first owner account. */
export type BootstrapOwnerArgs = GeneratedBootstrapOwnerArgs;
/** Result of bootstrapping the first owner account. */
export type BootstrapOwnerResult = BootstrapOwnerResult_Serialize;

/**
 * Create the first owner user in a fresh installation.
 *
 * Only succeeds when no staff accounts exist yet. Seeds default roles
 * automatically and returns a login session so the front-end can
 * auto-login immediately.
 */
export const bootstrapOwner = (args: BootstrapOwnerArgs): Promise<BootstrapOwnerResult> =>
  commands.bootstrapOwner(args);

// ── Staff Management ──────────────────────────────────────────────

/**
 * A user's single effective assignment (ADR #35 D5 / spec 0048 + ADR #47).
 * Empty lists never mean "all" — the `*_all` flags are the explicit
 * marker, so `list` with no ids is a deny. Legacy users without an
 * assignment row resolve as global all/all organization.
 */
export type AssignmentDto = AssignmentDto_Serialize;

/**
 * The assignment scope carried by the staff create/edit IPC args.
 * The wire struct is serde-default throughout, so every field is
 * optional in the generated shape; omitting scope_type/scope_id keeps
 * the org-wide default.
 */
export type AssignmentArgs = AssignmentArgs_Deserialize;

/** A staff member record. `national_id_masked` is last-4 only (ADR #35
 *  D6); `deleted_at` non-null marks a trash row. */
export type StaffMemberDto = StaffMemberDto_Serialize;

/**
 * ADR #35 D6 profile fields carried by the staff create/edit IPC args.
 * All optional on the wire — the form enforces the required fields
 * locally and the backend validates again at creation.
 */
export type ProfileArgs = ProfileArgs_Deserialize;

/**
 * A staff profile as seen by the caller (ADR #35 D6): full sensitive
 * values only when the explicit grants are held, national id always
 * last-4 masked, reads audited by the backend. `identity_withheld`
 * distinguishes withheld identity fields from genuinely absent ones —
 * don't require or resend them; the backend preserves the stored value.
 */
export type ProfileViewDto = ProfileViewDto_Serialize;

/** A role definition. `permissions` is display-only (may include `*`);
 *  `is_builtin` gates Edit/Delete (never gate on the role name);
 *  `reference_count` is the foreign-key truth that may gate deletion,
 *  `holder_count` the account count, `grant_count` workspace config. */
export type RoleDto = RoleDto_Serialize;

/** Arguments for creating a custom role (ADR #47 ruling 4). Carries no
 *  id: the backend generates one. */
export type CreateRoleArgs = CreateRoleArgs_Deserialize;

/** Arguments for rewriting a custom role. `permissions` replaces the
 *  grant set wholesale — it is not merged with the previous one. */
export type UpdateRoleArgs = UpdateRoleArgs_Deserialize;

/**
 * One account that resolves to a role. The scope fields are null
 * TOGETHER when the account has no assignment row (`has_assignment`
 * tells that apart from scoped-to-nothing); `branch_scope`/
 * `workspace_scope` of `all` means unrestricted despite a zero count.
 */
export type RoleHolderDto = RoleHolderDto_Serialize;

/** A capped page of holders plus the uncapped total and the cap. */
export type RoleHoldersDto = RoleHoldersDto_Serialize;

/** One registered permission key — read from the same registry
 *  enforcement consults (ADR #35). Never hardcode this list. */
export type PermissionKeyDto = GeneratedPermissionKeyDto;

// ── Session-scoped Staff Management (ADR #7 · audit-open-findings STAFF-01) ───
//
// These are the secure replacements. The caller identity is resolved from
// the session token on the backend — the args carry NO caller_user_id.

/** Arguments for creating a staff member via a session-scoped command. */
export type CreateStaffScopedArgs = CreateStaffScopedArgs_Deserialize;

/** Arguments for updating a staff member via a session-scoped command.
 *  Omit `pin` to keep the current one; omit `profile`/`assignment` to
 *  leave those untouched. */
export type UpdateStaffScopedArgs = UpdateStaffScopedArgs_Deserialize;

/** List all staff members (caller resolved from session token). */
export const listStaffScoped = (sessionToken: string): Promise<StaffMemberDto[]> =>
  commands.listStaffScoped(sessionToken);

/** List all roles (caller resolved from session token). */
export const listRolesScoped = (sessionToken: string): Promise<RoleDto[]> =>
  commands.listRolesScoped(sessionToken);

// ── Trash (soft delete, 90-day retention) ─────────────────────────────────
//
// Both reads run the retention sweep server-side before they list, so a row
// whose window has closed is never handed back as restorable.

/**
 * Move a DEACTIVATED member to the trash. Gated on `staff:delete` (owner
 * only by preset). The backend also drops every session the member held.
 */
export const deleteStaffScoped = (sessionToken: string, id: string): Promise<null> =>
  commands.deleteStaffScoped(id, sessionToken);

/**
 * Take a member out of the trash. They come back INACTIVE — reactivating is
 * the separate, audited step.
 */
export const restoreStaffScoped = (sessionToken: string, id: string): Promise<StaffMemberDto> =>
  commands.restoreStaffScoped(id, sessionToken);

/** The staff trash, newest first. */
export const listStaffTrashScoped = (sessionToken: string): Promise<StaffMemberDto[]> =>
  commands.listStaffTrashScoped(sessionToken);

/** Take a custom role out of the trash. Gated on `staff:manage_roles`. */
export const restoreRoleScoped = (sessionToken: string, id: string): Promise<RoleDto> =>
  commands.restoreRoleScoped(id, sessionToken);

/** The role trash, newest first. Gated on `staff:manage_roles`. */
export const listRoleTrashScoped = (sessionToken: string): Promise<RoleDto[]> =>
  commands.listRoleTrashScoped(sessionToken);

// ── Role authoring (ADR #47 ruling 4) ─────────────────────────────────────

/**
 * List the registered permission keys — the vocabulary the role editor
 * offers, from the same registry enforcement consults.
 */
export const listPermissionKeysScoped = (sessionToken: string): Promise<PermissionKeyDto[]> =>
  commands.listPermissionKeysScoped(sessionToken);

/** Create a custom role. The backend generates the id. */
export const createRoleScoped = (sessionToken: string, args: CreateRoleArgs): Promise<RoleDto> =>
  commands.createRoleScoped(sessionToken, args);

/** Rewrite a custom role. Refused for preset ids. */
export const updateRoleScoped = (sessionToken: string, args: UpdateRoleArgs): Promise<RoleDto> =>
  commands.updateRoleScoped(sessionToken, args);

/** Delete a custom role. Refused for preset ids and while referenced. */
export const deleteRoleScoped = (sessionToken: string, id: string): Promise<null> =>
  commands.deleteRoleScoped(id, sessionToken);

/**
 * The accounts that resolve to one role, org-wide, capped server-side.
 * Not store-filtered: users, assignments and roles are tenant-global
 * identity records (ADR #4 / #7).
 */
export const listRoleHoldersScoped = (
  sessionToken: string,
  id: string,
): Promise<RoleHoldersDto> => commands.listRoleHoldersScoped(id, sessionToken);

/** Create a new staff member (caller resolved from session token). */
export const createStaffScoped = (
  sessionToken: string,
  args: CreateStaffScopedArgs,
): Promise<StaffMemberDto> => commands.createStaffScoped(sessionToken, args);

/** Update an existing staff member (caller resolved from session token). */
export const updateStaffScoped = (
  sessionToken: string,
  args: UpdateStaffScopedArgs,
): Promise<StaffMemberDto> => commands.updateStaffScoped(sessionToken, args);

/**
 * Load a staff member's full profile as the session user sees it (ADR #35
 * D6). Sensitive fields are withheld/masked without the explicit grants and
 * reads are audited by the backend.
 */
export const getStaffProfileScoped = (
  sessionToken: string,
  userId: string,
): Promise<ProfileViewDto> => commands.getStaffProfileScoped(sessionToken, userId);

// ── Avatars ────────────────────────────────────────────────────────
//
// `users.avatar` holds the 16-hex-char content hash of an image in the
// content-addressed store — the same value `ProductThumb` resolves to
// `$APPCACHE/images/{hash}.webp`. Only the source file PATH crosses IPC; the
// sniff / transcode / hash / write pipeline runs entirely in Rust and is
// shared with the product images (spec 0046b).

/**
 * Set a user's avatar from the image at `sourcePath`.
 *
 * Self-writes need no grant; writing another user's avatar requires
 * `staff:update`. Returns the content hash now stored in `users.avatar`.
 */
export const setAvatarScoped = (
  sessionToken: string,
  userId: string,
  sourcePath: string,
): Promise<string> => loggedInvoke<string>('set_avatar_scoped', { sessionToken, userId, sourcePath });

/**
 * Clear a user's avatar, falling back to the initials tile.
 *
 * Only the column is cleared; the file is left for the GC sweep, since
 * content-addressed dedup means the bytes may still be referenced elsewhere.
 */
export const clearAvatarScoped = (sessionToken: string, userId: string): Promise<void> =>
  loggedInvoke<void>('clear_avatar_scoped', { sessionToken, userId });

/**
 * Read the SESSION user's own avatar hash, or null when none is set.
 *
 * Takes no user id: the subject is always the caller, so there is nothing to
 * forge. The sidebar header reads this rather than the staff profile, because
 * `get_staff_profile_scoped` requires `staff:read` and a cashier does not
 * hold it.
 */
export const getOwnAvatarScoped = (sessionToken: string): Promise<string | null> =>
  loggedInvoke<string | null>('get_own_avatar_scoped', { sessionToken });

// ── Session Token (ADR #4 / ADR #7) ───────────────────────────────

/** Arguments for creating a session token after login + workspace
 *  selection. `org_id` is a display-only routing hint, never trusted
 *  as authority; omit for the default org. */
export type CreateSessionArgs = CreateSessionArgs_Deserialize;

/** Session context DTO returned alongside the opaque token. */
export type SessionContextDto = SessionContextDto_Serialize;

/** Result of create_session — opaque token + resolved context. */
export type CreateSessionResult = CreateSessionResult_Serialize;

/**
 * Create a new session token after authentication and workspace selection.
 *
 * The returned token must be passed to every subsequent Tauri command
 * as the `sessionToken` parameter. The backend resolves the caller's
 * scope (store, instance, type, user, role, terminal) from this token.
 */
export const createSession = (args: CreateSessionArgs): Promise<CreateSessionResult> =>
  commands.createSession(args);

/** Summary of an Organization (legal entity) available on this device. */
export type OrganizationSummary = GeneratedOrganizationSummary;

/**
 * Enumerate the Organizations (legal entities) this device knows about.
 * Device-local enumeration, callable before authentication (reveals
 * only org ids/names); it is the enumerated allow-list that
 * create_session and switch_organization constrain org selection to.
 */
export const listOrganizations = (): Promise<OrganizationSummary[]> => commands.listOrganizations();

/**
 * Switch the active Organization (legal entity) for an authenticated
 * session. Invalidate-then-mint, authority re-derived from the user
 * assignment (fail-closed); requires a FULL PIN re-auth.
 */
export const switchOrganization = ({
  sessionToken,
  orgId,
  pin,
}: {
  sessionToken: string;
  orgId: string;
  pin: string;
}): Promise<CreateSessionResult> => commands.switchOrganization(sessionToken, orgId, pin);

/** Result of refreshing a picker ticket. */
export type RefreshPickerTicketResult = GeneratedRefreshPickerTicketResult;

/**
 * Mint a fresh picker ticket for a caller who already holds a valid
 * session token, e.g. when returning to the workspace picker after
 * the login ticket expired (>5 min).
 */
export const refreshPickerTicket = (sessionToken: string): Promise<RefreshPickerTicketResult> =>
  commands.refreshPickerTicket(sessionToken);

/** Destroy an active session token (logout or store switch). */
export const destroySession = (sessionToken: string): Promise<void> =>
  commands.destroySession(sessionToken).then(() => undefined);

/**
 * Act as another user within the operator's authorized scope, for
 * support (operator:impersonate). The produced token carries only the
 * target's scope/grants — no privilege amplification.
 */
export const impersonateUserScoped = (
  sessionToken: string,
  targetUserId: string,
): Promise<CreateSessionResult> => commands.impersonateUserScoped(sessionToken, targetUserId);

/**
 * Heartbeat the active session (F-007). Extends the session's sliding
 * expiry; the wire result's refreshed expiry is not surfaced here, as
 * the hand wrapper never exposed it.
 */
export const sessionKeepalive = (sessionToken: string): Promise<void> =>
  commands.sessionKeepalive(sessionToken).then(() => undefined);

/**
 * Verify the current session user's PIN.
 * Used by destructive operations (topology Apply, void, etc.) to
 * confirm the operator's identity before committing.
 */
export const verifyPin = (sessionToken: string, pin: string): Promise<boolean> =>
  commands.verifyPin(sessionToken, pin);

// ── C1.1 staff-quota upgrade detection ─────────────────────────────
//
// The backend rejects staff creation past the tier's `max_staff_users()`
// cap with `CoreError::SubscriptionLimitExceeded` — wire subKind
// `subscriptionLimitExceeded`. Screens branch on this to show the
// localized quota message + upgrade CTA instead of the generic error.

/** True when an IPC failure is the C1.1 staff-user quota rejection. */
export const isStaffQuotaLimitError = (err: unknown): boolean => {
  const parsed = parseAppError(err);
  return parsed !== null && appErrorSubKind(parsed) === 'subscriptionLimitExceeded';
};
