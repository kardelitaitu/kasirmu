// ── Local REST API server (loopback, Settings → Local API) ─────────
//
// Specta migration: DTOs are generated from Rust
// (generated/desktop.ts; desktop-only doors). LocalApiStatus is
// camelCase on the wire; the minted TokenResponse stays snake_case
// (it mirrors the REST contract).

import { commands } from './generated/desktop';
import type {
  ApiKeyDto_Serialize,
  CreatedApiKeyDto_Serialize,
  LocalApiRotateResult_Serialize,
  LocalApiStatus_Serialize,
  TokenResponse,
} from './generated/desktop';

/** Status of the embedded local API server (generated, camelCase wire). */
export type LocalApiStatusDto = LocalApiStatus_Serialize;

/** A minted long-lived API token (generated, snake_case REST shape). */
export type LocalApiTokenDto = TokenResponse;

/** Rotation outcome: status plus revoked named-key count (ADR-87 D5). */
export type LocalApiRotateResultDto = LocalApiRotateResult_Serialize;

/** A named API key's metadata — never the plaintext or hash. */
export type ApiKeyDto = ApiKeyDto_Serialize;

/** Create response: metadata plus the plaintext, shown exactly once. */
export type CreatedApiKeyDto = CreatedApiKeyDto_Serialize;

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
export const rotateLocalApiSecretScoped = (
  sessionToken: string,
): Promise<LocalApiRotateResultDto> => commands.localApiRotateSecretScoped(sessionToken);

/**
 * Mint a long-lived API token signed with the per-install secret.
 * Scope (ADR-87 slice 6 picker): `preset` names a PRESET_NAMES
 * entry, `fullAccess: true` alone is the explicit legacy opt-in,
 * and neither defaults to the dashboard read preset (Stage A).
 * `expiryHours` is clamped to 1..=24 by the door.
 */
export const mintLocalApiTokenScoped = (
  sessionToken: string,
  label: string,
  options?: { preset?: string; fullAccess?: boolean; expiryHours?: number },
): Promise<LocalApiTokenDto> =>
  commands.localApiMintTokenScoped(
    sessionToken,
    label,
    options?.expiryHours ?? null,
    options?.preset ?? null,
    options?.fullAccess ?? null,
  );

/**
 * Mint a named API key bound to one store (ADR-87 D4, IPC-only).
 * Exactly one of `preset` (a PRESET_NAMES entry: 'terminal',
 * 'dashboard', 'audit', 'accounting' — PII-bearing —,
 * 'inventory-sync', 'catalog-sync', 'ecommerce-sync') or an
 * explicit `permissions` list; expiry defaults to 365 days,
 * `expiresInDays` (1..=3650) chooses a lifetime, and
 * `neverExpires` is the explicit opt-out — never both. The
 * plaintext comes back exactly once.
 */
export const createLocalApiKeyScoped = (
  sessionToken: string,
  input: {
    name: string;
    storeId: string;
    preset?: string;
    permissions?: string[];
    neverExpires?: boolean;
    expiresInDays?: number;
  },
): Promise<CreatedApiKeyDto> =>
  commands.localApiCreateKeyScoped(
    sessionToken,
    input.name,
    input.storeId,
    input.preset ?? null,
    input.permissions ?? null,
    input.neverExpires ?? false,
    input.expiresInDays ?? null,
  );

/** List named API keys bound to one store (metadata/prefix only). */
export const listLocalApiKeysScoped = (
  sessionToken: string,
  storeId: string,
): Promise<ApiKeyDto[]> => commands.localApiListKeysScoped(sessionToken, storeId);

/** Revoke one named API key; true when this call transitioned it. */
export const revokeLocalApiKeyScoped = (
  sessionToken: string,
  keyId: string,
): Promise<boolean> => commands.localApiRevokeKeyScoped(sessionToken, keyId);

/** Revoke every live named API key bound to one store; returns count. */
export const revokeAllLocalApiKeysScoped = (
  sessionToken: string,
  storeId: string,
): Promise<number> => commands.localApiRevokeAllKeysScoped(sessionToken, storeId);
