// ── LAN peer pin enrolment (Settings → Devices & Connectivity) ─────
//
// Desktop-only operator doors over the pending-peer list the LAN
// listener records on first sighting of an unpinned device key.
// All three are gated on settings:edit in kasirmu-bridge::lan_peers;
// approve/reject return the refreshed pending list.

import { commands } from './generated/desktop';
import type { PendingLanPeerDto } from './generated/desktop';

export type { PendingLanPeerDto };

/** Pending LAN terminals awaiting an operator approve/reject decision. */
export const listPendingLanPeersScoped = (
  sessionToken: string,
): Promise<PendingLanPeerDto[]> => commands.listPendingLanPeersScoped(sessionToken);

/**
 * Pin a pending terminal key. The pin takes effect at the next
 * desktop start; the first pin closes enrolment for other terminals
 * at that restart. Returns the refreshed pending list.
 */
export const approveLanPeerScoped = (
  sessionToken: string,
  key: string,
): Promise<PendingLanPeerDto[]> => commands.approveLanPeerScoped(sessionToken, { key });

/** Drop a pending terminal without pinning it. Returns the refreshed list. */
export const rejectLanPeerScoped = (
  sessionToken: string,
  key: string,
): Promise<PendingLanPeerDto[]> => commands.rejectLanPeerScoped(sessionToken, { key });
