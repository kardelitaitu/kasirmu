// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same nine locations commands; the generated object-arg call is
// order-insensitive at the Tauri boundary). Generated calls route
// through loggedInvoke. Do not hand-mirror these DTOs here. Response
// DTOs re-export the generated `_Serialize` shape; argument types the
// `_Deserialize` shape, whose optional create fields admit explicit
// null on the wire (the hand interface admitted omission only).

import { commands } from './generated/tablet';
import type {
  CreateLocationArgs_Deserialize,
  LocationProfileDto_Serialize,
  UpdateLocationArgs as GeneratedUpdateLocationArgs,
} from './generated/tablet';

/** A physical location profile with address and local configuration. */
export type LocationProfile = LocationProfileDto_Serialize;
/** Arguments for creating a new location profile. */
export type CreateLocationArgs = CreateLocationArgs_Deserialize;
/** Arguments for updating an existing location profile. */
export type UpdateLocationArgs = GeneratedUpdateLocationArgs;

/** List all location profiles for the session's tenant (scoped — ADR #7). */
export const listLocationsScoped = (sessionToken: string): Promise<LocationProfile[]> =>
  commands.listLocationsScoped(sessionToken);

/** Get a single location profile by its identifier (scoped — ADR #7). */
export const getLocationProfileScoped = (
  sessionToken: string,
  id: string,
): Promise<LocationProfile | null> => commands.getLocationProfileScoped(id, sessionToken);

/** Get the primary location profile (scoped — ADR #7). */
export const getPrimaryLocationScoped = (
  sessionToken: string,
): Promise<LocationProfile | null> => commands.getPrimaryLocationScoped(sessionToken);

/** Create a new location profile (scoped — ADR #7). */
export const createLocationProfileScoped = (
  sessionToken: string,
  args: CreateLocationArgs,
): Promise<LocationProfile> => commands.createLocationProfileScoped(args, sessionToken);

/** Update an existing location profile (scoped — ADR #7). */
export const updateLocationProfileScoped = (
  sessionToken: string,
  args: UpdateLocationArgs,
): Promise<LocationProfile> => commands.updateLocationProfileScoped(args, sessionToken);

/** Set a location as the primary location (scoped — ADR #7). */
export const setPrimaryLocationScoped = (
  sessionToken: string,
  id: string,
): Promise<LocationProfile> => commands.setPrimaryLocationScoped(id, sessionToken);

/** Delete a location profile by its identifier (scoped — ADR #7). */
export const deleteLocationProfileScoped = (sessionToken: string, id: string): Promise<void> =>
  commands.deleteLocationProfileScoped(id, sessionToken).then(() => undefined);

/** Read a location's ticket prefix (scoped — ADR #7; W7-A UI half).
 *
 *  null = no prefix set — tickets number bare (`#{n}`); a prefix renders
 *  verbatim as `#{prefix}{n}` (render ruling: no invented padding). The
 *  backend normalizes (trim + uppercase) before storing. */
export const getLocationTicketPrefixScoped = (
  sessionToken: string,
  id: string,
): Promise<string | null> => commands.getLocationTicketPrefixScoped(id, sessionToken);

/** Set — or, with an empty string, CLEAR — a location's ticket prefix
 *  (scoped — ADR #7; W7-A UI half).
 *
 *  THE FROZEN-AT-STAMPING RULE (D16): the prefix is copied onto each ticket
 *  when it is stamped, so changing it here affects ONLY future tickets;
 *  existing tickets keep the prefix they were stamped with. The backend
 *  echoes the normalized value (trim + uppercase); empty normalizes to
 *  null (no prefix). */
export const setLocationTicketPrefixScoped = (
  sessionToken: string,
  id: string,
  prefix: string,
): Promise<string | null> => commands.setLocationTicketPrefixScoped(id, prefix, sessionToken);
