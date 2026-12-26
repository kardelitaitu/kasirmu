// ── Regional configuration ─────────────────────────────────────────
//
// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (generated/tablet.ts — both shells register the same three
// doors with identical signatures). Generated calls route through
// loggedInvoke. Do not hand-mirror these DTOs here. Response DTOs
// re-export the generated `_Serialize` shape; the write payload the
// `_Deserialize` shape, whose fields are all optional on the wire
// (serde-defaulted in Rust: absent means "clear, inherit", exactly
// like the empty string the card sends). Generated function parameter
// order follows the Rust signatures — (locationId, sessionToken) and
// (locationId, config, sessionToken) — while the wrapper signatures
// below keep their historical (sessionToken, locationId[, config])
// order.

import { commands } from './generated/tablet';
import type {
  ActiveMarketProfile as GeneratedActiveMarketProfile,
  ConfigScope,
  RegionalConfig_Serialize,
  RegionalValue as GeneratedRegionalValue,
  SetRegionalConfig_Deserialize,
} from './generated/tablet';

/**
 * The hierarchy level that supplied a resolved regional value
 * (generated from `kasirmu_core::regional::ConfigScope`; serde names
 * are snake_case verbatim).
 */
export type RegionalScope = ConfigScope;

/** One resolved regional axis: the effective value and who answered for it. */
export type RegionalValue = GeneratedRegionalValue;

/**
 * The effective regional configuration for one location (regional slice 2,
 * saas-2 design slice queue #2).
 *
 * ADR #48 (87114abf6): `timezone.value` is the **stored** IANA zone name —
 * offsets are derived at display/report time via
 * `kasirmu_core::timezone::business_date_in_zone`, never re-derived client-side.
 * `legal_entity_id` / `country_code` are always present as `string | null`
 * on the wire.
 */
export type RegionalConfig = RegionalConfig_Serialize;

/** Get the effective regional configuration for one location (ADR #7 scoped,
 *  gated `settings:read` server-side). */
export const getRegionalConfigScoped = (
  sessionToken: string,
  locationId: string,
): Promise<RegionalConfig> => commands.getRegionalConfigScoped(locationId, sessionToken);

/**
 * The regional write payload (slice 3). Field names match the axis columns in
 * `locations`/`legal_entities` (snake_case on the wire, like the read
 * model); `""` (or an absent field) means "clear, inherit from the scope
 * above".
 */
export type SetRegionalConfigArgs = SetRegionalConfig_Deserialize;

/**
 * Write the regional configuration for one location (ADR #7 scoped, gated
 * `settings:edit` server-side).
 *
 * All validation happens in core — the ADR #48 timezone contract, ISO-4217 /
 * BCP-47 / ISO-3166 shapes — inside the transaction that writes the row; the
 * front-end never re-implements those rules. Returns the freshly resolved
 * config (read-after-write) so the caller can re-render provenance.
 */
export const setRegionalConfigScoped = (
  sessionToken: string,
  locationId: string,
  config: SetRegionalConfigArgs,
): Promise<RegionalConfig> => commands.setRegionalConfigScoped(locationId, config, sessionToken);

/**
 * The ADR #48 write contract for `timezone`, mirrored for the regional
 * card's select: exactly the three Indonesian IANA presets, or the legacy
 * `UTC` sentinel for un-migrated rows. The backend rejects anything else
 * (typed `Validation`); this list is presentation, not validation.
 */
export const REGIONAL_TIMEZONE_PRESETS: readonly string[] = [
  'Asia/Jakarta',
  'Asia/Makassar',
  'Asia/Jayapura',
] as const;

/**
 * The compiled, locked market profile governing local checkout.
 *
 * Initialized once from SQLite on cold boot; zero runtime database reads
 * during the sale lifecycle. Carried in Tauri application state and re-loaded
 * only when the shift-immunity lock permits. No `statutory_rounding`
 * declaration (Phase 0 7B): no receipt total is rounded by a statutory
 * mode; legacy payloads may still carry the key, ignored.
 */
export type ActiveMarketProfile = GeneratedActiveMarketProfile;

/**
 * Load the compiled, locked market profile for one location (ADR #7 scoped,
 * gated `settings:read` server-side).
 */
export const getActiveMarketProfileScoped = (
  sessionToken: string,
  locationId: string,
): Promise<ActiveMarketProfile> =>
  commands.getActiveMarketProfileScoped(locationId, sessionToken);
