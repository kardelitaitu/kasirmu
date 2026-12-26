// ── Settings: Store, Receipt, Setup Wizard, Feature Flags ──────────
//
// Specta settings slice (2026-12-26): the settings commands and DTOs
// are generated from Rust (generated/tablet.ts; both shells register
// the same doors except get_hardware_settings and the deprecated
// set_setting, which are tablet-only — the desktop shell deleted its
// set_setting door and never registered get_hardware_settings, so
// those two wrappers still reject on desktop exactly as before).
// Generated calls route through loggedInvoke. Bidirectional DTOs
// re-export the generated `_Deserialize` shape (the shape callers
// construct; the serialize shape always carries every key, with
// Option fields as explicit null). The setup/feature-flag commands
// below joined the registry with the setup domain (same generated
// tablet bindings; both shells register the same five doors).

import type { UnlistenFn } from '@tauri-apps/api/event';
import { commands } from './generated/tablet';
import type {
  CreditSaleDto_Serialize,
  EnabledFeaturesResult as GeneratedEnabledFeaturesResult,
  LocationKind as GeneratedLocationKind,
  ProvisionDeviceArgs_Deserialize,
  ProvisionDeviceResultDto,
  ProvisioningMode as GeneratedProvisioningMode,
  CreditSettingsDto as GeneratedCreditSettingsDto,
  DeploymentInfo as GeneratedDeploymentInfo,
  HardwareSettingsDto_Deserialize,
  ReceiptSettingsDto_Deserialize,
  StoreSettingsDto_Deserialize,
  UserPrefEntry as GeneratedUserPrefEntry,
} from './generated/tablet';

// ── Receipt Settings ─────────────────────────────────────────────

/** Receipt print layout and formatting settings (generated). */
export type ReceiptSettingsDto = ReceiptSettingsDto_Deserialize;

/** Get receipt settings resolved from a session token. ADR #7. */
export const getReceiptSettingsScoped = (sessionToken: string): Promise<ReceiptSettingsDto> =>
  commands.getReceiptSettingsScoped(sessionToken);

/** Set receipt settings (scoped — ADR #7). */
export const setReceiptSettingsScoped = async (sessionToken: string, args: ReceiptSettingsDto): Promise<void> => {
  await commands.setReceiptSettingsScoped(sessionToken, args);
};

// ── Store Settings ───────────────────────────────────────────────

/** Store-level settings (name, address, currency, etc; generated).
 *  `logo` is a required string on the wire — the old hand interface
 *  marked it optional, which let drafts omit a key the backend
 *  deserialize would reject. */
export type StoreSettingsDto = StoreSettingsDto_Deserialize;

/** Get store settings resolved from a session token. ADR #7. */
export const getStoreSettingsScoped = (sessionToken: string): Promise<StoreSettingsDto> =>
  commands.getStoreSettingsScoped(sessionToken);

/** Set store settings (scoped — ADR #7). */
export const setStoreSettingsScoped = async (sessionToken: string, args: StoreSettingsDto): Promise<void> => {
  await commands.setStoreSettingsScoped(sessionToken, args);
};

// ── Deployment / version read (operator tooling, saas-3 L162) ───────────

/** Running deployment metadata (build version) for the Diagnostics "About" surface. */
export type DeploymentInfo = GeneratedDeploymentInfo;

/** Read the running app version (gated on `settings:read`). */
export const getDeploymentInfo = (sessionToken: string): Promise<DeploymentInfo> =>
  commands.getDeploymentInfo(sessionToken);

// ── Credit Settings ───────────────────────────────────────────

/** Credit / tab sale settings for the store (generated). */
export type CreditSettingsDto = GeneratedCreditSettingsDto;

/** A credit (tab) sale awaiting settlement (generated). */
export type CreditSaleDto = CreditSaleDto_Serialize;

/** Get credit settings (scoped — ADR #7). */
export const getCreditSettingsScoped = (sessionToken: string): Promise<CreditSettingsDto> =>
  commands.getCreditSettingsScoped(sessionToken);

/** Set credit settings (scoped — ADR #7). */
export const setCreditSettingsScoped = async (sessionToken: string, args: CreditSettingsDto): Promise<void> => {
  await commands.setCreditSettingsScoped(sessionToken, args);
};

/** List all credit sales for the store resolved from a session token. ADR #7. */
export const listCreditSalesScoped = (sessionToken: string): Promise<CreditSaleDto[]> =>
  commands.listCreditSalesScoped(sessionToken);

/** Settle a credit sale (scoped — ADR #7). */
export const settleCreditScoped = async (sessionToken: string, saleId: string): Promise<void> => {
  await commands.settleCreditScoped(sessionToken, saleId);
};

// ── Hardware Settings (printer + scanner + scale + localPrefs) ──

/** Full terminal hardware and local-preference configuration (generated). */
export type HardwareSettingsDto = HardwareSettingsDto_Deserialize;

/** Get the hardware settings (printer, scanner, scale, localPrefs).
 *  Tablet-only door: desktop never registered get_hardware_settings
 *  (allowlisted parity gap), so this rejects there as before. */
export const getHardwareSettings = (): Promise<HardwareSettingsDto> =>
  commands.getHardwareSettings();

/**
 * Get the hardware settings resolved from a session token. ADR #7.
 *
 * This is the only variant that works on desktop: get_hardware_settings is not registered in
 * the desktop shell (it sits in the desktop section of
 * scripts/ipc-parity-allowlist.json as a known F-008/F-050 gap), so the unscoped call rejects there
 * and callers fall back to defaults. get_hardware_settings_scoped is registered on
 * both shells and enforces permissions::SETTINGS_READ (its own guard in
 * crates/kasirmu-bridge/src/settings.rs).
 */
export const getHardwareSettingsScoped = (sessionToken: string): Promise<HardwareSettingsDto> =>
  commands.getHardwareSettingsScoped(sessionToken);

/**
 * Update the hardware settings (scoped — ADR #7).
 *
 * The unscoped `set_hardware_settings` wrapper that used to sit beside this is retired with T11:
 * it took `userId` from the renderer, which is exactly the actor the permission check asks about,
 * and desktop never registered the command at all -- so the fallback arm was a forgeable write on
 * one shell and a guaranteed rejection on the other. `useTerminalHardware.save()` now has one arm.
 */
export const setHardwareSettingsScoped = async (sessionToken: string, args: HardwareSettingsDto): Promise<void> => {
  await commands.setHardwareSettingsScoped(sessionToken, args);
};

// ── First-run provisioning ───────────────────────────────────────

/** Which onboarding tier produced this terminal (ADR #56 §2.4, generated). */
export type ProvisioningMode = GeneratedProvisioningMode;

/** Whether a location trades as a shop or a restaurant (ADR #56 §2.3, generated). */
export type LocationKind = GeneratedLocationKind;

/**
 * A store-type preset the first-run flow can ask for (ADR #56 §2.3).
 *
 * Moved here from `features/setup/SetupWizard.tsx` when that component was retired:
 * `ProvisioningFlow` is the live owner of this union, and the six slugs are the
 * ones `kasirmu_core::features::preset_registry` resolves. Keeping the type beside
 * the request shape it travels with means a slug the backend does not know is a
 * change in one file rather than two.
 */
export type Preset =
  | 'simple-retail'
  | 'restaurant'
  | 'full-store'
  | 'cafe'
  | 'franchise'
  | 'custom';

/**
 * The first-run state of one terminal (ADR #56 §2.1).
 *
 * A tagged union rather than a boolean: the two states are mutually exclusive at the type level, so
 * a component cannot render both, and there is no third value a partial read could invent. This
 * replaces `SetupStatus`/`getSetupStatus` — a boolean a failed read could forge, which is why the
 * shells carried a boot-retry workaround for a lost IPC response.
 */
export type FirstRunState =
  | { state: 'unprovisioned' }
  | {
      state: 'provisioned';
      location_id: string | null;
      owner_user_id: string | null;
      mode: ProvisioningMode;
      home_region: string;
      tenant_id: string | null;
    };

/** Arguments for provisioning this terminal (ADR #56 §2.1/§2.2, generated
 *  `_Deserialize` shape: `features` and the linked-mode fields are optional
 *  on the wire — serde defaults fill them server-side). */
export type ProvisionDeviceArgs = ProvisionDeviceArgs_Deserialize;

/** What provisioning created, so the shell can route with it (generated;
 *  `mode` narrowed to the ProvisioningMode union the wire guarantees —
 *  the generated shape carries it as plain string). */
export type ProvisionDeviceResult = Omit<ProvisionDeviceResultDto, 'mode'> & {
  mode: ProvisioningMode;
};

// `completeSetup` / `CompleteSetupArgs` were REMOVED with the command itself
// (ADR #56 §2.2/§2.3): it wrote the two booleans §2.1 retires, and nothing
// called it once both shells' first-run path became `provisionDevice`.

/**
 * Read this terminal's first-run state (ADR #56 §2.1).
 *
 * Replaces `getSetupStatus`. The shell renders the provisioning flow on `unprovisioned` and routes
 * to a session (or the login screen) on `provisioned`.
 */
export const getFirstRunState = (terminalId: string): Promise<FirstRunState> =>
  commands.getFirstRunState(terminalId) as Promise<FirstRunState>;

/**
 * Provision this terminal in one idempotent transaction (ADR #56 §2.2).
 *
 * Creates the location, the workspaces that point at it, the owner, the features and the marker
 * together, or none of them. A retry returns the existing row and creates nothing.
 *
 * `sessionToken` is null on first run (no users exist yet). Provisioning
 * another terminal against an install that already has users requires an
 * Owner session; the backend refuses without one.
 */
export const provisionDevice = (
  args: ProvisionDeviceArgs,
  sessionToken: string | null = null,
): Promise<ProvisionDeviceResult> =>
  commands.provisionDevice(sessionToken, args) as Promise<ProvisionDeviceResult>;

/** Seed default roles for the store resolved from a session token. Returns the number of roles created. ADR #7. */
export const seedDefaultRolesScoped = (sessionToken: string): Promise<number> =>
  commands.seedDefaultRolesScoped(sessionToken);

// ── Feature Flags ────────────────────────────────────────────────

/** The set of feature flags that are currently enabled (generated). */
export type EnabledFeaturesResult = GeneratedEnabledFeaturesResult;

/** Get the list of enabled feature flags. */
export const getEnabledFeatures = (): Promise<EnabledFeaturesResult> =>
  commands.getEnabledFeatures();

/**
 * Get the feature keys a store-type preset enables.
 *
 * The preset→features fact has exactly one owner
 * (`kasirmu_core::features::preset_feature_keys`); this reads it rather than
 * letting the UI keep a second copy of the lists, which is the drift
 * `ProvisionDeviceArgs.preset`'s own doc warns against. Called by the first-run
 * flow BEFORE a session exists, so it resolves no session.
 */
export const getPresetFeatures = (preset: string): Promise<EnabledFeaturesResult> =>
  commands.getPresetFeatures(preset);

// ── User Preferences ─────────────────────────────────────────

/** A single user preference key-value pair (generated). */
export type UserPrefEntry = GeneratedUserPrefEntry;

/**
 * Get user preferences (scoped — ADR #7). Uses session.user_id for lookup.
 */
export const getUserPreferencesScoped = (sessionToken: string): Promise<Record<string, string>> =>
  commands.getUserPreferencesScoped(sessionToken);

/** Set user preferences (scoped — ADR #7). Uses session.user_id for write. */
export const setUserPreferencesScoped = async (sessionToken: string, prefs: UserPrefEntry[]): Promise<void> => {
  await commands.setUserPreferencesScoped(sessionToken, prefs);
};

// ── Generic key/value settings ───────────────────────────────────

/**
 * Read a single raw setting value by key. Returns `null` when the key
 * has never been written. Callers are responsible for parsing (e.g.
 * JSON.parse) the returned string.
 */
export const getSetting = (key: string): Promise<string | null> =>
  commands.getSetting(key);

/**
 * Write (or overwrite) a single raw setting value using the scoped variant (ADR #7).
 *
 * Requires a valid `sessionToken` from `useWorkspace()`. When the token is null
 * the call is rejected — callers should guard or catch accordingly.
 * Pass an empty string to store an empty value.
 */
export const setSettingScoped = async (
  sessionToken: string | null,
  key: string,
  value: string,
): Promise<void> => {
  if (!sessionToken) {
    throw new Error('No session token');
  }
  await commands.setSettingScoped(sessionToken, key, value);
};

/**
 * Read a single raw setting value using the scoped variant (ADR #7).
 *
 * Requires a valid `sessionToken` from `useWorkspace()`. When the token
 * is null the call is rejected — callers should guard or catch accordingly.
 * The desktop command declares (key, session_token) where the tablet
 * declares (session_token, key); the invoke payload keys are identical,
 * so the tablet-generated wrapper serves both shells.
 */
export const getSettingScoped = async (
  sessionToken: string | null,
  key: string,
): Promise<string | null> => {
  if (!sessionToken) {
    throw new Error('No session token');
  }
  return commands.getSettingScoped(sessionToken, key);
};

/**
 * Write multiple settings atomically using the scoped variant (ADR #7).
 *
 * Requires a valid `sessionToken` from `useWorkspace()`. When the token
 * is null the call is rejected — callers should guard or catch accordingly.
 */
export const setSettingsScoped = async (
  sessionToken: string | null,
  entries: Record<string, string>,
): Promise<void> => {
  if (!sessionToken) {
    throw new Error('No session token');
  }
  await commands.setSettingsScoped(sessionToken, entries);
};

// ── Settings events ──────────────────────────────────────────────

/** Payload broadcast on the `settings_updated` event when settings change. */
export interface SettingsUpdatedPayload {
  changed_keys: string[];
  terminal_id: string;
}

/**
 * Subscribe to `settings_updated` broadcasts (fired when any terminal
 * changes settings). Returns an unsubscribe function.
 *
 * Golden rule 5: the event wiring lives here, not in components/contexts.
 * `@tauri-apps/api/event` is loaded via dynamic import to preserve the
 * browser-dev fallback exactly as the previous in-component wiring did:
 * outside a Tauri webview the import fails and this resolves to a no-op
 * unlisten (silent). A `listen()` rejection is returned unawaited, so it
 * still surfaces to callers for logging.
 */
export const onSettingsUpdated = async (
  handler: (payload: SettingsUpdatedPayload) => void,
): Promise<UnlistenFn> => {
  try {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<SettingsUpdatedPayload>('settings_updated', (event) => handler(event.payload));
  } catch {
    // @tauri-apps/api/event not available — running outside Tauri (e.g. browser dev).
    return async () => {};
  }
};
