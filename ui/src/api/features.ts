// ── Feature flags ──────────────────────────────────────────────────
//
// Specta (2026-12-26): DTO types and command functions are generated
// from Rust (generated/tablet.ts — both shells register the same four
// doors with identical signatures). Generated calls route through
// loggedInvoke. Do not hand-mirror these DTOs here.

import { commands } from './generated/tablet';
import type {
  FeatureDto,
  ListAllFeaturesResult as GeneratedListAllFeaturesResult,
  SetFeatureResult as GeneratedSetFeatureResult,
} from './generated/tablet';

/** A feature flag definition (generated from `FeatureDto`). */
export type FeatureInfo = FeatureDto;

/** Response from listing all feature flags. */
export type ListAllFeaturesResult = GeneratedListAllFeaturesResult;

/** Response from toggling a single feature. */
export type SetFeatureResult = GeneratedSetFeatureResult;

/** List all feature flags with their current state. */
export const listAllFeatures = (): Promise<ListAllFeaturesResult> => commands.listAllFeatures();

/**
 * ADR #7: list feature flags for the store resolved from a session token.
 *
 * `set_feature` and `set_features_bulk` below already take a sessionToken, so the write side of this
 * screen has always resolved through the session while the read did not -- the same asymmetry item 65
 * and item 66 track. Registered by both shells as of this writing (desktop since the ADR #7 sweep,
 * tablet alongside this wrapper).
 */
export const listAllFeaturesScoped = (sessionToken: string): Promise<ListAllFeaturesResult> =>
  commands.listAllFeaturesScoped(sessionToken);

/** Toggle a single feature flag on or off. Requires SETTINGS_EDIT permission. */
export const setFeature = (sessionToken: string, key: string, enabled: boolean): Promise<SetFeatureResult> =>
  commands.setFeature(sessionToken, { key, enabled });

/** Bulk-toggle multiple feature flags. Requires SETTINGS_EDIT permission. */
export const setFeaturesBulk = (sessionToken: string, keys: string[], enabled: boolean): Promise<ListAllFeaturesResult> =>
  commands.setFeaturesBulk(sessionToken, { keys, enabled });
