// ── Brand / White-label API ────────────────────────────────────────
//
// Specta migration: the DTO is generated from Rust
// (generated/tablet.ts; both shells register the same five shared
// doors — the tablet's native BrandSettingsDto is field-identical to
// the bridge twin). The two logo-picker doors are desktop-only
// (AppHandle injected, not wire) and route through
// generated/desktop.ts. Generated calls route through loggedInvoke;
// wrapper argument order is preserved (session token first).

import { commands } from './generated/tablet';
import { commands as desktopCommands } from './generated/desktop';
import type { BrandSettingsDto_Serialize } from './generated/tablet';

/** Brand and white-label settings for the store (generated). */
export type BrandSettings = BrandSettingsDto_Serialize;

/** Get the current brand settings. */
export const getBrandSettings = (): Promise<BrandSettings> => commands.getBrandSettings();

/** Get brand settings resolved from a session token. ADR #7. */
export const getBrandSettingsScoped = (sessionToken: string): Promise<BrandSettings> =>
  commands.getBrandSettingsScoped(sessionToken);

/**
 * Set the brand primary colour.
 *
 * The Rust command resolves the session from `sessionToken` and enforces
 * the SETTINGS_EDIT permission (F-017) — the unscoped `set_brand_
 * primary_colour` is NOT registered, so calls without a token fail at
 * the IPC boundary with "command not found".
 */
export const setBrandPrimaryColour = (
  sessionToken: string,
  colour: string,
): Promise<void> =>
  commands.setBrandPrimaryColourScoped(sessionToken, colour).then(() => undefined);

/** Set the brand logo file path (SETTINGS_EDIT scoped). */
export const setBrandLogoPath = (
  sessionToken: string,
  path: string,
): Promise<void> =>
  commands.setBrandLogoPathScoped(sessionToken, path).then(() => undefined);

/** Set the store display name for branding (SETTINGS_EDIT scoped). */
export const setBrandStoreName = (
  sessionToken: string,
  name: string,
): Promise<void> =>
  commands.setBrandStoreNameScoped(sessionToken, name).then(() => undefined);

/** Open a file picker dialog to select a logo image. Returns the chosen path or null. */
export const pickLogoFile = (): Promise<string | null> => desktopCommands.pickLogoFile();

/**
 * Pick a logo file resolved from a session token. ADR #7.
 *
 * `pick_logo_file_scoped` in apps/desktop-tauri/src/commands/branding.rs enforces
 * SETTINGS_EDIT before delegating; the unscoped
 * command takes only an AppHandle, so it opens a native file dialog and checks no permission at
 * all. This was the only function in this file with no token-taking twin -- its four siblings all
 * route through _scoped, and the caller (AppearanceSettings.tsx:179) already holds a
 * sessionToken for the very next statement.
 */
export const pickLogoFileScoped = (sessionToken: string): Promise<string | null> =>
  desktopCommands.pickLogoFileScoped(sessionToken);
