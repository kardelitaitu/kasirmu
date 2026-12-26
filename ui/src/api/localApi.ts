// ── Local REST API server (loopback, Settings → Local API) ─────────
//
// Specta migration: DTOs are generated from Rust
// (generated/desktop.ts; desktop-only doors). LocalApiStatus is
// camelCase on the wire; the minted TokenResponse stays snake_case
// (it mirrors the REST contract).

import { commands } from './generated/desktop';
import type { LocalApiStatus_Serialize, TokenResponse } from './generated/desktop';

/** Status of the embedded local API server (generated, camelCase wire). */
export type LocalApiStatusDto = LocalApiStatus_Serialize;

/** A minted long-lived API token (generated, snake_case REST shape). */
export type LocalApiTokenDto = TokenResponse;

/** Report whether the local API is enabled/running and on which port. */
export const getLocalApiStatusScoped = (sessionToken: string): Promise<LocalApiStatusDto> =>
  commands.localApiStatusScoped(sessionToken);

/** Enable or disable the local API server (loopback bind happens here). */
export const setLocalApiEnabledScoped = (sessionToken: string, enabled: boolean): Promise<LocalApiStatusDto> =>
  commands.localApiSetEnabledScoped(sessionToken, enabled);

/** Change the listen port (restarts the server when running). */
export const setLocalApiPortScoped = (sessionToken: string, port: number): Promise<LocalApiStatusDto> =>
  commands.localApiSetPortScoped(sessionToken, port);

/**
 * Choose which store the API serves ('' = primary store). Restarts the
 * server against the new target when running.
 */
export const setLocalApiStoreScoped = (sessionToken: string, storeId: string): Promise<LocalApiStatusDto> =>
  commands.localApiSetStoreScoped(sessionToken, storeId);

/**
 * Rotate the per-install signing secret. Every previously minted token
 * stops working immediately and the operator X-Admin-Key changes —
 * confirm with the user before calling.
 */
export const rotateLocalApiSecretScoped = (sessionToken: string): Promise<LocalApiStatusDto> =>
  commands.localApiRotateSecretScoped(sessionToken);

/** Mint a long-lived API token signed with the per-install secret. */
export const mintLocalApiTokenScoped = (
  sessionToken: string,
  label: string,
  expiryHours?: number,
): Promise<LocalApiTokenDto> =>
  commands.localApiMintTokenScoped(sessionToken, label, expiryHours ?? null);
