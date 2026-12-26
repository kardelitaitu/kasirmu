import { commands } from './generated/tablet';
import type { GatewayStatusEntry } from './generated/tablet';

/** One payment gateway's configured/online status (generated from
 *  the bridge `GatewayStatusEntry` the settings domain returns). */
export type GatewayStatus = GatewayStatusEntry;

/**
 * Get the configured status of all payment gateways (Stripe, Square,
 * Midtrans).
 *
 * UI-1 fix: the backend computes the configured/online booleans
 * server-side (see `gateway_status` in the desktop/tablet clients) so
 * the raw credential values never reach the renderer. The previous
 * implementation fetched `stripe.api_key`, `square.api_key`, and
 * `midtrans.server_key` via `get_setting`, pulling secrets into the
 * webview just to compute booleans.
 *
 * Propagates any backend error (DB failure, session expiry, missing
 * settings table) to the caller. The previous version caught all
 * errors and returned a synthetic `[{ name: 'Gateway', ... }]`
 * fallback, which masked real outages as "no gateways configured" and
 * returned an inconsistent array length (3 on success, 1 on failure).
 *
 * Specta settings slice (2026-12-26): delegates to the generated
 * command, which routes through loggedInvoke.
 */
export async function getGatewayStatus(): Promise<GatewayStatus[]> {
  return commands.gatewayStatus();
}
