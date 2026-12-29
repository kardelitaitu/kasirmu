// ── Local REST API server (loopback, Settings → Local API) ─────────
//
// Specta migration: DTOs are generated from Rust
// (generated/desktop.ts; desktop-only doors). LocalApiStatus is
// camelCase on the wire; the minted TokenResponse stays snake_case
// (it mirrors the REST contract).

import { commands } from './generated/desktop';
import { loggedInvoke } from '@/utils/logged-invoke';
import type {
  ApiKeyDto_Serialize,
  CreatedApiKeyDto_Serialize,
  LocalApiRotateResult_Serialize,
  LocalApiStatus_Serialize,
  TokenResponse,
  CreatedWebhookDto_Serialize,
  WebhookEndpointDto_Serialize,
  WebhookPingDto as GeneratedWebhookPingDto,
  LanStatusDto_Serialize,
  LanCertDto as GeneratedLanCertDto,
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

/** A webhook endpoint's metadata — never the secret or ciphertext. */
export type WebhookEndpointDto = WebhookEndpointDto_Serialize;

/** Create/rotate response: metadata plus the secret, shown once. */
export type CreatedWebhookDto = CreatedWebhookDto_Serialize;

/** Real ping outcome: `delivered` plus a stable machine `reason`. */
export type WebhookPingDto = GeneratedWebhookPingDto;

/**
 * Register a webhook endpoint bound to one store (ADR-89 D9,
 * IPC-only). Active on creation under the tier cap (Pro 5 /
 * Premium+ 20 active per store; below Pro refuses).
 * `destinationClass` defaults to 'public_https'; 'private' is the
 * explicit LAN opt-in. The signing secret comes back exactly once.
 */
export const createLocalApiWebhookScoped = (
  sessionToken: string,
  input: {
    storeId: string;
    name: string;
    url: string;
    destinationClass?: string;
    eventTypes: string[];
  },
): Promise<CreatedWebhookDto> =>
  commands.localApiCreateWebhookScoped(
    sessionToken,
    input.storeId,
    input.name,
    input.url,
    input.destinationClass ?? 'public_https',
    input.eventTypes,
  );

/** List webhook endpoints bound to one store (metadata/host only). */
export const listLocalApiWebhooksScoped = (
  sessionToken: string,
  storeId: string,
): Promise<WebhookEndpointDto[]> => commands.localApiListWebhooksScoped(sessionToken, storeId);

/** Edit a webhook endpoint; destination revalidated, secret/active untouched. */
export const updateLocalApiWebhookScoped = (
  sessionToken: string,
  endpointId: string,
  input: { name: string; url: string; destinationClass?: string; eventTypes: string[] },
): Promise<WebhookEndpointDto> =>
  commands.localApiUpdateWebhookScoped(
    sessionToken,
    endpointId,
    input.name,
    input.url,
    input.destinationClass ?? 'public_https',
    input.eventTypes,
  );

/** Enable (tier-capped) or disable (park, optional reason) an endpoint. */
export const setLocalApiWebhookActiveScoped = (
  sessionToken: string,
  endpointId: string,
  active: boolean,
  pauseReason?: string,
): Promise<WebhookEndpointDto> =>
  commands.localApiSetWebhookActiveScoped(sessionToken, endpointId, active, pauseReason ?? null);

/** Rotate an endpoint's signing secret; shown exactly once. */
export const rotateLocalApiWebhookSecretScoped = (
  sessionToken: string,
  endpointId: string,
): Promise<CreatedWebhookDto> =>
  commands.localApiRotateWebhookSecretScoped(sessionToken, endpointId);

/** Delete a webhook endpoint; unknown/other-branch ids reject not-found. */
export const deleteLocalApiWebhookScoped = (
  sessionToken: string,
  endpointId: string,
): Promise<boolean> => commands.localApiDeleteWebhookScoped(sessionToken, endpointId);

/**
 * Send a real signed `ping` delivery to the endpoint now
 * (ADR-89 D2/D7): `delivered` says whether the receiver accepted
 * it, `reason` is the stable machine code either way.
 */
export const pingLocalApiWebhookScoped = (
  sessionToken: string,
  endpointId: string,
): Promise<WebhookPingDto> => commands.localApiPingWebhookScoped(sessionToken, endpointId);

/**
 * One delivery-log row (ADR-89 D7/D8): status is
 * pending/delivering/delivered/dead_letter/cancelled, `lastError`
 * is a stable machine code (never response content), and
 * `nextAttemptAt` is set while a retry is scheduled. Hand-mirrored
 * only until the backend lane's Specta regeneration lands the
 * generated twin — the wire shape is the fixed contract, and the
 * wrappers below swap to `commands.*` at that point.
 */
export interface WebhookDeliveryDto {
  id: string;
  endpointId: string;
  eventId: string;
  eventType: string;
  entityId: string;
  status: string;
  attempts: number;
  nextAttemptAt: string | null;
  lastError: string | null;
  createdAt: string;
  updatedAt: string;
}

/**
 * List recent deliveries for one store, optionally for one
 * endpoint (null = all endpoints in the store). `limit` null lets
 * the door apply its own default cap.
 */
export const listLocalApiWebhookDeliveriesScoped = (
  sessionToken: string,
  storeId: string,
  endpointId: string | null = null,
  limit: number | null = null,
): Promise<WebhookDeliveryDto[]> =>
  loggedInvoke<WebhookDeliveryDto[]>('local_api_list_webhook_deliveries_scoped', {
    sessionToken,
    storeId,
    endpointId,
    limit,
  });

/**
 * Requeue one dead-lettered delivery: attempts reset and a fresh
 * 7-day window opens from the requeue (ADR-89 D7).
 */
export const requeueLocalApiWebhookDeliveryScoped = (
  sessionToken: string,
  deliveryId: string,
): Promise<WebhookDeliveryDto> =>
  loggedInvoke<WebhookDeliveryDto>('local_api_requeue_webhook_delivery_scoped', {
    sessionToken,
    deliveryId,
  });

/** LAN mode status (ADR-88): intent, running, bind/port, suggested
 * bind (never auto-adopted), fingerprint + cert expiry (null/'none'
 * before an identity exists), last error, tier state/refusal. */
export type LocalApiLanStatusDto = LanStatusDto_Serialize;

/** Exported LAN certificate PEM + fingerprint pair (public material). */
export type LocalApiLanCertDto = GeneratedLanCertDto;

/** Report LAN mode status; a read never generates an identity. */
export const getLocalApiLanStatusScoped = (
  sessionToken: string,
): Promise<LocalApiLanStatusDto> => commands.localApiLanStatusScoped(sessionToken);

/**
 * Save LAN config: validated (bind-test when enabling) and
 * tier-gated at enable before anything persists; starts/stops/
 * restarts the LAN listener only, rolling back on restart failure.
 */
export const updateLocalApiLanConfigScoped = (
  sessionToken: string,
  input: { enabled: boolean; bind?: string | null; port: number },
): Promise<LocalApiLanStatusDto> =>
  commands.localApiLanUpdateConfigScoped(
    sessionToken,
    input.enabled,
    input.bind ?? null,
    input.port,
  );

/** Rotate the LAN TLS identity; restarts LAN if running (rollback
 * to the previous certificate/listener on failure). */
export const rotateLocalApiLanIdentityScoped = (
  sessionToken: string,
): Promise<LocalApiLanStatusDto> => commands.localApiLanRotateIdentityScoped(sessionToken);

/** Export the LAN certificate PEM + fingerprint for pairing.
 * Generates the identity only when a valid bind is stored. */
export const exportLocalApiLanCertScoped = (
  sessionToken: string,
): Promise<LocalApiLanCertDto> => commands.localApiLanExportCertScoped(sessionToken);
