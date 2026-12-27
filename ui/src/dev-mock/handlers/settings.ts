/**
 * Dev-mock handlers — Settings domain.
 *
 * The three settings-family groups that were still literal in `tauri-api.ts`:
 * the store/receipt/hardware/credit settings reads and writes (the SETTINGS
 * banner block), the license/device-id group (the BOOT/SETUP banner), and the
 * trailing settings-WRITE + PG-sync patches. Extracted from `tauri-api.ts` by
 * the agent-3 work order (`todo-refactor-devmock-agents-3.md`, phase 3.2, box
 * :93); the bodies are moved verbatim, comments included — only their location
 * changes. The three exported maps are spread/registered at the EXACT positions
 * the keys occupied before, so neither the registry insertion order nor
 * dispatch precedence moves: `licenseHandlers` and `settingsHandlers` spread
 * back into the entry literal (object spread preserves position), and
 * `settingsWriteHandlers` is registered where the `handlers[...]=` statements
 * ran — registerHandlers is an Object.assign, so the call sits on the same line
 * of the same sequence. That matters because applyScopedAliases() only fills a
 * `_scoped` twin when it is still ABSENT: a moved key that arrived later than
 * the alias pass would answer with another command handler.
 *
 * What is deliberately NOT here: the receipt-FORMAT trio
 * (get_receipt_format_scoped / set_receipt_layout_scoped /
 * set_receipt_content_scoped) — that is the regional receipt axis, registered
 * under its own parity comment; `get/set/clear_device_binding`, a separate
 * command family per handlers/workspaces.ts; `get_sync_settings` /
 * get_sync_settings_scoped / update_sync_settings, which live under the
 * cloud-sync banner mid-literal rather than with the PG-sync patches; and the
 * two `handlers['set_settings*]` neighbours that stayed with their banner.
 */

import type { MockHandler } from '../core/mockDispatcher';
import { getMockTier, getMockTierCaps, MOCK_TIER_NAMES } from '../core/mockTier';

/**
 * True when the page was opened with `?license=inactive`.
 *
 * The boot gate routes to `LicenseActivationScreen` on an inactive/unknown
 * licence, and this mock answered a hardcoded `isActive: true` — so that screen
 * was unreachable in a browser. Same per-navigation seam as `?unprovisioned=1`,
 * `?nousers=1` and `?revoked=1`: changes no default, read at CALL time, guarded
 * because the handler also runs under jsdom where `search` may be empty.
 */
function inactiveLicenceRequested(): boolean {
  try {
    return new URLSearchParams(window.location.search).get('license') === 'inactive';
  } catch {
    return false;
  }
}

// ═══════════════════════════════════════════════════════════════
// BOOT / SETUP — license group (was literal at the BOOT/SETUP banner)
// ═══════════════════════════════════════════════════════════════

export const licenseHandlers: Record<string, MockHandler> = {
  // The tier is read from the one mock tier model, not a literal: this handler
  // used to answer a hardcoded 'pro' while the caps block answered 'premium',
  // so Settings and every gate behind it contradicted each other.
  'get_license_status': () => inactiveLicenceRequested()
    ? { isActive: false, status: 'missing', tier: null, payload: null, message: 'No licence is activated on this device.' }
    : { isActive: true, status: 'valid', tier: getMockTier(), payload: null, message: null },
  // Field-for-field with `ServerLicenseStatus` (api/license.ts): tenantId, status,
  // tier, active, deviceRevoked, hardwareVerified, expiresAt, graceUntil,
  // maxLocations. `deviceRevoked`
  // was absent, so this DTO did not actually match its declared type — nothing reads
  // it yet, but a missing field on a registry typed `(args) => unknown` is exactly
  // the drift that produced the `qr_url` defect (round 26).
  // NOTE the capitalised tier: this DTO reports the SERVER's tier label (the
  // real command echoes SubscriptionTier::name()), unlike get_license_status
  // which reports the lowercase key. maxLocations follows the selected tier so
  // the row cannot claim Pro while the caps block reports Free.
  'check_license_status_scoped': () => ({ tenantId: 'tenant-1', status: 'active', tier: MOCK_TIER_NAMES[getMockTier()], active: true, deviceRevoked: false, hardwareVerified: true, expiresAt: null, graceUntil: null, maxLocations: getMockTierCaps().maxLocations }),
  'get_device_id': () => 'mock-device-id-001',
  'activate_license': () => true,
  'renew_license_scoped': () => true,
};

// ═══════════════════════════════════════════════════════════════
// SETTINGS — store / receipt / hardware / credit (was the SETTINGS banner)
// ═══════════════════════════════════════════════════════════════

// ── Key/value setting store ────────────────────────────────────────────
//
// ⚠️ CORRECTION (2026-10-12): get_setting / get_setting_scoped answered a hard
// null and every set_setting* write was dropped, so no single-key setting could
// survive — and the key/value store backs real restaurant behaviour:
// 'restaurant.auto_print_kitchen' (PosScreen.tsx:1806), 'restaurant.course_firing'
// (:1673), 'restaurant.order_type_prompt' (:1763), the unavailable-items list
// (RestaurantMenu.tsx:301) and RATE_SYNC_ENABLED_KEY (ExchangeRateScreen.tsx:210).
// A switch the cashier flipped refused to stay flipped, and the menu's
// unavailable state reset on every load. Pinned by
// __tests__/dev-mock-setting-persistence.test.ts.
//
// Persisted through localStorage rather than a module-level Map: other mock
// domains here already keep their state across a reload, and these settings are
// exactly the kind a developer reloads to check. The mock is aliased in ONLY for
// the dev server (hasTauriInternals() guards the real webview), so this never
// stands in for a real store database.
const MOCK_SETTINGS_KEY = 'oz-dev-mock:settings';

function loadMockSettings(): Record<string, string> {
  try {
    const raw = localStorage.getItem(MOCK_SETTINGS_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    // A corrupted or foreign payload must not break every settings read.
    return parsed && typeof parsed === 'object' ? (parsed as Record<string, string>) : {};
  } catch {
    return {};
  }
}

const mockSettings: Record<string, string> = loadMockSettings();

function saveMockSettings(): void {
  try {
    localStorage.setItem(MOCK_SETTINGS_KEY, JSON.stringify(mockSettings));
  } catch {
    // Quota/private-mode failures must not break the caller's write path.
  }
}

/** Unwrap the { args } envelope invoke() may or may not have already stripped. */
function unwrapSettings(args: unknown): Record<string, unknown> {
  return (((args as { args?: unknown })?.args ?? args) ?? {}) as Record<string, unknown>;
}

/** Null for a key that was never written — the api contract is string | null. */
function readMockSetting(args: unknown): string | null {
  const raw = unwrapSettings(args);
  const key = String(raw['key'] ?? '');
  if (!key) return null;
  return Object.prototype.hasOwnProperty.call(mockSettings, key) ? mockSettings[key]! : null;
}

function writeMockSetting(args: unknown): boolean {
  const raw = unwrapSettings(args);
  const key = String(raw['key'] ?? '');
  if (!key) return false;
  // The command stores an empty string as a real value (api/settings.ts:321),
  // so the value is coerced rather than dropped when falsy.
  mockSettings[key] = String(raw['value'] ?? '');
  saveMockSettings();
  return true;
}

/**
 * Batch write (set_settings / set_settings_scoped) — one persist, not N.
 *
 * Takes the ENTRIES MAP, already unwrapped by the caller. It must not unwrap
 * again: the call sites pass `unwrapSettings(args)['entries']`, so re-wrapping
 * would hand this an object whose only key is the literal string "entries" and
 * silently store that instead of the caller's keys. (Measured: it returned true
 * while writing one setting named "entries" = "[object Object]", so the batch
 * command answered success and persisted nothing usable.)
 */
function writeMockSettings(entries: unknown): boolean {
  if (!entries || typeof entries !== 'object') return false;
  for (const [key, value] of Object.entries(entries as Record<string, unknown>)) {
    mockSettings[key] = String(value ?? '');
  }
  saveMockSettings();
  return true;
}

export const settingsHandlers: Record<string, MockHandler> = {
  'get_store_settings': () => ({
    name: 'TOKO TEST', address: 'Jl. Contoh No. 123', taxId: 'TAX-001', currency: 'IDR', branch: 'Cabang A', logo: '',
  }),
  'get_store_settings_scoped': () => ({
    name: 'TOKO TEST', address: 'Jl. Contoh No. 123', taxId: 'TAX-001', currency: 'IDR', branch: 'Cabang A', logo: '',
  }),
  'set_store_settings': () => null,
  'set_store_settings_scoped': () => null,

  'get_receipt_settings': () => ({
    showCurrency: true, decimalSeparator: 'dot', showTax: true, footer: 'Terima kasih',
    paperWidth: 'standard', showTableNumber: false,
    marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0,
  }),
  'get_receipt_settings_scoped': () => ({
    showCurrency: true, decimalSeparator: 'dot', showTax: true, footer: 'Terima kasih',
    paperWidth: 'standard', showTableNumber: false,
    marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0,
  }),
  'set_receipt_settings': () => null,

  'set_receipt_settings_scoped': () => null,
  'get_setting': (args) => readMockSetting(args),
  'set_setting_scoped': (args) => writeMockSetting(args),

  'get_hardware_settings': () => ({
    printerConnection: 'usb', printerDevicePath: '', printerPaperSize: '80mm',
    scannerDeviceId: '', scannerInputMode: 'usb',
  }),
  'set_hardware_settings_scoped': () => null,

  'get_credit_settings': () => ({ enabled: false, reminderIntervalHours: 24, maxLimitMinor: 1000000 }),
  'set_credit_settings': () => null,
  'set_credit_settings_scoped': () => null,
};

// ═══════════════════════════════════════════════════════════════
// Settings writes + PG sync (were trailing handlers[...] = ... patches)
// ═══════════════════════════════════════════════════════════════

// PG sync mock state, shared by the unscoped stubs and their explicit scoped
// twins (DEV-MOCK-PG-SYNC-NULL-01). `password` is never returned on the read —
// the Rust UpdatePgSyncSettingsArgs only writes it when provided and the DTO
// deliberately omits it.
const mockPgSyncSettings: {
  enabled: boolean;
  host: string | null;
  port: string | null;
  dbname: string | null;
  user: string | null;
  hasPassword: boolean;
  requireTls: boolean;
} = {
  enabled: false,
  host: null,
  port: null,
  dbname: null,
  user: null,
  hasPassword: false,
  requireTls: false,
};

// Mirrors platform/sync/src/pg_daemon.rs PgDaemonStatus (serde camelCase).
const mockPgStatus = {
  running: false,
  lastSyncAt: null as string | null,
  lastPushed: 0,
  lastPulled: 0,
  lastError: null as string | null,
  idleReason: null as string | null,
  pendingCount: 0,
  deadLetterCount: 0,
};

// One shared update path for both spellings: a missing field keeps its stored
// value and `password` is never persisted on the mock (the read must not echo it).
function applyPgSyncSettingsUpdate(payload: unknown): void {
  const input = unwrapFlat<{
    enabled?: boolean;
    host?: string | null;
    port?: string | null;
    dbname?: string | null;
    user?: string | null;
    password?: string | null;
    requireTls?: boolean | null;
  }>(payload);
  if (typeof input.enabled === 'boolean') mockPgSyncSettings.enabled = input.enabled;
  if (typeof input.host === 'string') mockPgSyncSettings.host = input.host;
  if (typeof input.port === 'string') mockPgSyncSettings.port = input.port;
  if (typeof input.dbname === 'string') mockPgSyncSettings.dbname = input.dbname;
  if (typeof input.user === 'string') mockPgSyncSettings.user = input.user;
  if (typeof input.password === 'string' && input.password) mockPgSyncSettings.hasPassword = true;
  if (typeof input.requireTls === 'boolean') mockPgSyncSettings.requireTls = input.requireTls;
}

// `...mockPgStatusCounts` keeps the two count fields out of the object literal
// spread above the way the Rust serializer always emits them.
function mockPgStatusCounts(): { pendingCount: number; deadLetterCount: number } {
  return { pendingCount: mockPgStatus.pendingCount, deadLetterCount: mockPgStatus.deadLetterCount };
}

export const settingsWriteHandlers: Record<string, MockHandler> = {
  // All three share the one store, so a value written through any spelling is
  // read back by get_setting / get_setting_scoped.
  'set_setting': (args) => writeMockSetting(args),
  'set_settings': (args) => writeMockSettings((unwrapSettings(args))['entries']),
  'set_settings_scoped': (args) => writeMockSettings((unwrapSettings(args))['entries']),

// PG sync
  'get_sync_plan': () => ({ ok: true, plan: 'free', status: 'ok' }),
  'get_pg_sync_settings': () => ({ ...mockPgSyncSettings }),
  'update_pg_sync_settings': (payload) => {
    applyPgSyncSettingsUpdate(payload);
    return true;
  },
  'pg_sync_status': () => ({ ...mockPgStatus, ...mockPgStatusCounts() }),
  'pg_sync_start': () => {
    mockPgStatus.running = true;
    return true;
  },
  'pg_sync_stop': () => {
    mockPgStatus.running = false;
    return true;
  },
  // DEV-MOCK-PG-SYNC-NULL-01 (round 16, 2026-12-24). The five scoped PostgreSQL
  // sync commands (ui/src/api/offline.ts:159-180) had no `_scoped` handler and no
  // unscoped base for applyScopedAliases to mirror, so each warned "Unhandled
  // command" and resolved null. SettingsPage.tsx:196 reads `pg_sync_status_scoped`
  // for the nav's dead-letter badge and the DTO field is camelCase
  // (`deadLetterCount`), which the old snake_case stub never carried. These share
  // mockPgSyncSettings / mockPgStatus with the unscoped siblings.
  'get_pg_sync_settings_scoped': () => ({ ...mockPgSyncSettings }),
  'update_pg_sync_settings_scoped': (payload) => {
    applyPgSyncSettingsUpdate(payload);
    return true;
  },
  'pg_sync_status_scoped': () => ({ ...mockPgStatus, ...mockPgStatusCounts() }),
  'pg_sync_start_scoped': () => {
    mockPgStatus.running = true;
    return true;
  },
  'pg_sync_stop_scoped': () => {
    mockPgStatus.running = false;
    return true;
  },
};

// ═══════════════════════════════════════════════════════════════
// BRANDING — Phase 5.1 conversion (todo-refactor-devmock-router-
// consolidation.md): the two static brand-settings entries the router's
// entryHandlers literal held, moved verbatim under the banner that already
// named them. A named map, not folded into settingsHandlers, so nothing
// else's key set moves with it; this file has carried three domains since
// the enterprise lane's settings move — branding is a settings sibling,
// not a fourth one.
// ═══════════════════════════════════════════════════════════════

// DEV-MOCK-BRAND-SET-SCOPED-NULL-01 (round 15, 2026-12-24). The three
// `set_brand_*_scoped` writes had no handler and no unscoped base for
// applyScopedAliases to mirror: AppearanceSettings.tsx / useSettingsSave.ts
// awaited them, got null, toasted success, and the next read returned the old
// constants — a brand change that never took effect in the preview. The state
// now lives in one module-level row that both reads and the three writes share;
// the shape mirrors `BrandSettings` in api/branding.ts (primary_colour,
// logo_path, store_name) and the Rust door (empty logo path clears to None).
const mockBrandSettings: {
  primary_colour: string;
  logo_path: string | null;
  store_name: string;
} = {
  primary_colour: '#147EFB',
  logo_path: null,
  store_name: 'kasir.mu Demo',
};

function unwrapFlat<T = Record<string, unknown>>(payload: unknown): T {
  const raw = (payload ?? {}) as { args?: T } & Partial<T>;
  return (raw.args ?? raw) as T;
}

export const brandHandlers: Record<string, MockHandler> = {
  'get_brand_settings': () => ({ ...mockBrandSettings }),
  'get_brand_settings_scoped': () => ({ ...mockBrandSettings }),
  // The three writes are flat-payload commands (`colour` / `path` / `name` at the
  // top level, not under `args`) and resolve to null (void) like the Rust door.
  'set_brand_primary_colour_scoped': (payload) => {
    const input = unwrapFlat<{ colour?: string }>(payload);
    if (typeof input.colour === 'string') mockBrandSettings.primary_colour = input.colour;
    return null;
  },
  'set_brand_store_name_scoped': (payload) => {
    const input = unwrapFlat<{ name?: string }>(payload);
    if (typeof input.name === 'string') mockBrandSettings.store_name = input.name;
    return null;
  },
  'set_brand_logo_path_scoped': (payload) => {
    const input = unwrapFlat<{ path?: string }>(payload);
    if (typeof input.path === 'string') {
      // Rust stores the path; the empty string is the clear operation → None.
      mockBrandSettings.logo_path = input.path === '' ? null : input.path;
    }
    return null;
  },
};

