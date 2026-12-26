// ── Terminal Management ───────────────────────────────────────────
//
// Specta migration: DTOs are generated from Rust. The twelve shared
// doors are registered on both shells (generated/tablet.ts); the
// terminal-profile doors are desktop-only (generated/desktop.ts), so
// they reject on tablet exactly as the hand-invoked calls did.
//
// Wire truth the hand mirrors got wrong: `TerminalFeatureOverride`
// is snake_case (`terminal_id`/`created_at`/`updated_at`, no serde
// rename in kasirmu-core), not camelCase; `UpdateTerminalArgs`
// fields are all optional-nullable and it carries `terminalSecret`.

import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type {
  DeviceBindingDto_Serialize,
  RegisterTerminalArgs_Deserialize,
  RegisterTerminalResult as GeneratedRegisterTerminalResult,
  TerminalDto_Serialize,
  TerminalFeatureOverride as GeneratedTerminalFeatureOverride,
  UpdateTerminalArgs_Deserialize,
  UpdateTerminalResult as GeneratedUpdateTerminalResult,
} from './generated/tablet';
import type { TerminalProfileDto_Serialize } from './generated/desktop';

/** A registered POS terminal (generated). */
export type TerminalDto = TerminalDto_Serialize;

/** Arguments for registering a new POS terminal (generated). */
export type RegisterTerminalArgs = RegisterTerminalArgs_Deserialize;

/** Result of registering a terminal (generated). */
export type RegisterTerminalResult = GeneratedRegisterTerminalResult;

/** Arguments for updating an existing terminal (generated). */
export type UpdateTerminalArgs = UpdateTerminalArgs_Deserialize;

/** Result of updating a terminal (generated). */
export type UpdateTerminalResult = GeneratedUpdateTerminalResult;

/** List all registered terminals (session-scoped — ADR #7). */
export const listTerminals = (sessionToken: string): Promise<TerminalDto[]> =>
  commands.listTerminalsScoped(sessionToken);

/** List terminals (scoped — ADR #7). */
export const listTerminalsScoped = (sessionToken: string): Promise<TerminalDto[]> =>
  commands.listTerminalsScoped(sessionToken);

/** Get a single terminal by its identifier (session-scoped — ADR #7). */
export const getTerminal = (sessionToken: string, id: string): Promise<TerminalDto | null> =>
  commands.getTerminalScoped(sessionToken, id);

/** Get a terminal (scoped — ADR #7). */
export const getTerminalScoped = (sessionToken: string, id: string): Promise<TerminalDto | null> =>
  commands.getTerminalScoped(sessionToken, id);

/** Register a new POS terminal (session-scoped — ADR #7). */
export const registerTerminal = (
  sessionToken: string,
  args: RegisterTerminalArgs,
): Promise<RegisterTerminalResult> => commands.registerTerminalScoped(sessionToken, args);

/** Register a terminal (scoped — ADR #7). */
export const registerTerminalScoped = (
  sessionToken: string,
  args: RegisterTerminalArgs,
): Promise<RegisterTerminalResult> => commands.registerTerminalScoped(sessionToken, args);

/** Update an existing terminal's details (session-scoped — ADR #7). */
export const updateTerminal = (
  sessionToken: string,
  args: UpdateTerminalArgs,
): Promise<UpdateTerminalResult> => commands.updateTerminalScoped(sessionToken, args);

/** Update a terminal (scoped — ADR #7). */
export const updateTerminalScoped = (
  sessionToken: string,
  args: UpdateTerminalArgs,
): Promise<UpdateTerminalResult> => commands.updateTerminalScoped(sessionToken, args);

/** Ping a terminal to check it is reachable (session-scoped — ADR #7). */
export const pingTerminal = async (sessionToken: string, id: string): Promise<void> => {
  await commands.pingTerminalScoped(sessionToken, id);
};

/** Ping a terminal (scoped — ADR #7). */
export const pingTerminalScoped = async (sessionToken: string, id: string): Promise<void> => {
  await commands.pingTerminalScoped(sessionToken, id);
};

/** Delete a terminal registration (session-scoped — ADR #7). */
export const deleteTerminal = async (sessionToken: string, id: string): Promise<void> => {
  await commands.deleteTerminalScoped(sessionToken, id);
};

/** Delete a terminal (scoped — ADR #7). */
export const deleteTerminalScoped = async (sessionToken: string, id: string): Promise<void> => {
  await commands.deleteTerminalScoped(sessionToken, id);
};

// ── Feature Overrides ──────────────────────────────────────────────

/** A feature override applied to a specific terminal (generated, snake_case wire). */
export type TerminalFeatureOverride = GeneratedTerminalFeatureOverride;

/** List terminal overrides (scoped — ADR #7). */
export const listTerminalOverridesScoped = (
  sessionToken: string,
  terminalId: string,
): Promise<TerminalFeatureOverride[]> =>
  commands.listTerminalOverridesScoped(sessionToken, terminalId);

/** Set terminal override (scoped — ADR #7). */
export const setTerminalOverrideScoped = async (
  sessionToken: string,
  terminalId: string,
  feature: string,
  enabled: boolean,
): Promise<void> => {
  await commands.setTerminalOverrideScoped(sessionToken, terminalId, feature, enabled);
};

/** Delete terminal override (scoped — ADR #7). */
export const deleteTerminalOverrideScoped = async (
  sessionToken: string,
  terminalId: string,
  feature: string,
): Promise<void> => {
  await commands.deleteTerminalOverrideScoped(sessionToken, terminalId, feature);
};

// ── Terminal Profiles (desktop-only doors) ─────────────────────────

/** A terminal profile defining its locked screen and profile type (generated). */
export type TerminalProfileDto = TerminalProfileDto_Serialize;

/** Get terminal profile (scoped — ADR #7). Desktop-only. */
export const getTerminalProfileScoped = (
  sessionToken: string,
  terminalId: string,
): Promise<TerminalProfileDto | null> =>
  desktopCommands.getTerminalProfileScoped(sessionToken, terminalId);

/** Set terminal profile (scoped — ADR #7). Desktop-only. */
export const setTerminalProfileScoped = async (
  sessionToken: string,
  terminalId: string,
  profileType: string,
  lockedScreen: string | null,
): Promise<void> => {
  await desktopCommands.setTerminalProfileScoped(sessionToken, {
    terminalId,
    profileType,
    lockedScreen,
  });
};

/** List terminal profiles (scoped — ADR #7). Desktop-only. */
export const listTerminalProfilesScoped = (sessionToken: string): Promise<TerminalProfileDto[]> =>
  desktopCommands.listTerminalProfilesScoped(sessionToken);

/** Delete terminal profile (scoped — ADR #7). Desktop-only. */
export const deleteTerminalProfileScoped = async (
  sessionToken: string,
  terminalId: string,
): Promise<void> => {
  await desktopCommands.deleteTerminalProfileScoped(sessionToken, terminalId);
};

// ── Device Binding (ADR #4 Phase 3) ────────────────────────────────

/** Device binding status with HMAC signature validation result (generated). */
export type DeviceBindingDto = DeviceBindingDto_Serialize;

/** Get device binding (scoped — ADR #7). */
export const getDeviceBindingScoped = (
  sessionToken: string,
  terminalId: string,
): Promise<DeviceBindingDto> => commands.getDeviceBindingScoped(sessionToken, terminalId);

/** Set device binding (scoped — ADR #7). */
export const setDeviceBindingScoped = async (
  sessionToken: string,
  terminalId: string,
  boundStoreId: string,
  boundInstanceId: string,
): Promise<void> => {
  await commands.setDeviceBindingScoped(sessionToken, {
    terminalId,
    boundStoreId,
    boundInstanceId,
  });
};

/** Clear device binding (scoped — ADR #7). */
export const clearDeviceBindingScoped = async (
  sessionToken: string,
  terminalId: string,
): Promise<void> => {
  await commands.clearDeviceBindingScoped(sessionToken, terminalId);
};
