/**
 * Dev-mock handlers — System & Platform domain.
 *
 * Bootstrap, organizations, subscriptions, features, branding, document
 * numbers, fiscal schemes, hardware, backup, audit, offline queue, and
 * deployment. Extracted from  by the agent-4 work order
 * (, phase 4.4).
 *
 * Self-contained:  and  are duplicated here
 * to avoid an import cycle with the router.
 */

import type { MockHandler } from '../core/mockDispatcher';
import { getMockTier, getMockTierCaps } from '../core/mockTier';
import pkg from '../../../package.json';
import { getMockStores } from './locationState';

function unwrapArgs<T extends Record<string, unknown> = Record<string, unknown>>(args: unknown): T {
  return ((args as Record<string, unknown>)?.['args'] ?? args ?? {}) as T;
}

/**
 * True when the page was opened with `?unprovisioned=1`.
 *
 * Read at CALL time rather than captured at module load, so a test can navigate
 * and then assert without importing this module first. Guarded because the
 * handler also runs under jsdom, where `window.location` exists but search may
 * be empty — the absent case is the normal one and must not throw.
 */
function unprovisionedRequested(): boolean {
  try {
    return new URLSearchParams(window.location.search).get('unprovisioned') === '1';
  } catch {
    return false;
  }
}

/**
 * True when the page was opened with `?revoked=1`.
 *
 * `RevokedScreen` renders only when `subscriptionState === 'revoked'`, and this
 * mock answered a hardcoded `state: 'active'` — so the ADR #58 §2.6 data-export
 * screen could not be reached in a browser at all. Same seam and the same
 * reasoning as `unprovisionedRequested` above: an explicit per-navigation
 * opt-in that changes no default, read at CALL time, guarded for jsdom.
 *
 * `unavailable` (a fail-closed transport reading) is deliberately NOT reachable
 * this way — it means "we could not ask", which is a different fact from "the
 * subscription is revoked".
 */
function revokedRequested(): boolean {
  try {
    return new URLSearchParams(window.location.search).get('revoked') === '1';
  } catch {
    return false;
  }
}


const MOCK_ROLE_PERMISSIONS: Record<string, string[]> = {
  // Owner — global wildcard.
  'role-owner': ['*'],
  // Admin — everything except ownership transfer, billing, and irreversible
  // org actions (staff deletion is owner-only).
  'role-admin': [
    'sales:process', 'sales:void', 'sales:refund', 'sales:view', 'sales:discount', 'sales:split', 'sales:override_price',
    'products:create', 'products:read', 'products:update', 'products:delete', 'products:import', 'products:export', 'products:edit_cost',
    'inventory:view', 'inventory:adjust', 'inventory:transfer', 'inventory:count', 'inventory:locations_manage',
    'staff:read', 'staff:create', 'staff:update', 'staff:manage_roles', 'staff:read_identity', 'staff:read_payroll', 'staff:edit_notes',
    'settings:read', 'settings:edit', 'reports:view', 'reports:export', 'reports:schedule', 'analytics:view',
    'shifts:open', 'shifts:close', 'shifts:view_any', 'audit:view', 'audit:export',
    'payments:cash', 'payments:card', 'payments:refund', 'payments:settle',
    'customers:create', 'customers:view', 'customers:edit', 'customers:delete',
    'loyalty:view', 'loyalty:earn', 'loyalty:redeem', 'loyalty:manage',
    'tables:assign', 'tables:merge', 'tables:split', 'tables:close', 'tables:create', 'tables:edit', 'tables:delete',
    'discounts:apply', 'discounts:create', 'discounts:manage',
    'workspaces:switch', 'promotions:create', 'promotions:edit', 'promotions:delete', 'promotions:apply',
    'terminals:register', 'terminals:edit', 'terminals:delete', 'categories:manage', 'plugins:manage',
    'kds:view', 'kds:update',
  ],
  // Manager — products, inventory, sales, staff, and settings.
  'role-manager': [
    'sales:process', 'sales:void', 'sales:refund', 'sales:view', 'sales:discount', 'sales:split', 'sales:override_price',
    'products:create', 'products:read', 'products:update', 'products:delete', 'products:import', 'products:export', 'products:edit_cost',
    'inventory:view', 'inventory:adjust', 'inventory:transfer', 'inventory:count', 'inventory:locations_manage',
    'staff:read', 'staff:create', 'staff:update', 'staff:read_identity', 'staff:read_payroll', 'staff:edit_notes',
    'settings:read', 'settings:edit', 'reports:view', 'reports:export', 'reports:schedule', 'analytics:view',
    'shifts:open', 'shifts:close', 'shifts:view_any', 'audit:view', 'audit:export',
    'payments:cash', 'payments:card', 'payments:refund', 'payments:settle',
    'customers:create', 'customers:view', 'customers:edit', 'customers:delete',
    'loyalty:view', 'loyalty:earn', 'loyalty:redeem', 'loyalty:manage',
    'tables:assign', 'tables:merge', 'tables:split', 'tables:close', 'tables:create', 'tables:edit', 'tables:delete',
    'discounts:apply', 'discounts:create', 'discounts:manage',
    'workspaces:switch', 'promotions:create', 'promotions:edit', 'promotions:delete', 'promotions:apply',
    'terminals:register', 'terminals:edit', 'terminals:delete',
    'kds:view', 'kds:update',
  ],
  // Staff — checkout-operations only (the tightened preset): sales,
  // payments, in-cart discounts, customers/loyalty at the register,
  // product read for barcode/SKU lookup (owner ruling 2026-12-28),
  // shifts, table service, and KDS for assigned workspaces. No management.
  'role-staff': [
    'sales:process', 'sales:view', 'sales:discount', 'sales:split', 'products:read',
    'payments:cash', 'payments:card', 'payments:settle', 'discounts:apply',
    'customers:create', 'customers:view', 'loyalty:view', 'loyalty:earn', 'loyalty:redeem',
    'shifts:open', 'shifts:close',
    'tables:assign', 'tables:merge', 'tables:split', 'tables:close',
    'workspaces:switch', 'kds:view', 'kds:update',
  ],
  // Auditor — global read-only: view operational data and the audit log,
  // never manages and never sees sensitive profile fields.
  'role-auditor': [
    'sales:view', 'products:read', 'inventory:view', 'staff:read', 'settings:read',
    'reports:view', 'audit:view', 'shifts:view_any', 'customers:view', 'loyalty:view', 'kds:view',
  ],
};

// -- Mock statutory number series (W2-B: management half of the landed
//    fiscal core; claim_statutory_number_for_sale stays internal) ------

interface MockDocSequence {
  id: string;
  legalEntityId: string;
  documentKind: string;
  prefix: string;
  currentValue: number;
  resetPeriod: string;
  periodKey: string;
  padding: number;
  created_at: string;
  updatedAt: string;
}

const mockDocSequences = new Map<string, MockDocSequence>();
let mockDocSeq = 0;
const MOCK_RESET_PERIODS = ["never", "daily", "monthly", "yearly"];

function mockDocKey(legalEntityId: string, documentKind: string): string {
  return legalEntityId + "|" + documentKind;
}

/** Read one series (null when the pair is unconfigured — the honest "no
 *  statutory numbering" answer). */
function getMockDocumentNumberSequence(args: unknown): MockDocSequence | null {
  const a = unwrapArgs<{ legalEntityId?: string; documentKind?: string }>(args);
  return mockDocSequences.get(mockDocKey(a.legalEntityId ?? "", a.documentKind ?? "")) ?? null;
}

/** Upsert one series: validates reset period + padding like the core, and
 *  NEVER touches current_value on reconfiguration (a statutory series
 *  must not gap). */
function upsertMockDocumentNumberSequence(args: unknown): null {
  const a = unwrapArgs<{
    legalEntityId?: string;
    documentKind?: string;
    prefix?: string;
    resetPeriod?: string;
    padding?: number;
  }>(args);
  const entity = a.legalEntityId ?? "";
  const kind = a.documentKind ?? "";
  const resetPeriod = a.resetPeriod ?? "";
  if (!MOCK_RESET_PERIODS.includes(resetPeriod)) {
    throw new Error("reset_period must be never, daily, monthly or yearly; got " + resetPeriod);
  }
  if ((a.padding ?? 0) < 0) {
    throw new Error("padding must not be negative, got " + (a.padding ?? 0));
  }
  const key = mockDocKey(entity, kind);
  const existing = mockDocSequences.get(key);
  if (existing != null) {
    existing.prefix = a.prefix ?? "";
    existing.resetPeriod = resetPeriod;
    existing.padding = a.padding ?? 0;
    existing.updatedAt = new Date().toISOString();
    return null;
  }
  mockDocSeq += 1;
  const now = new Date().toISOString();
  mockDocSequences.set(key, {
    id: "doc-seq-" + mockDocSeq,
    legalEntityId: entity,
    documentKind: kind,
    prefix: a.prefix ?? "",
    currentValue: 0,
    resetPeriod,
    periodKey: resetPeriod === "never" ? "" : now.slice(0, 7),
    padding: a.padding ?? 0,
    created_at: now,
    updatedAt: now,
  });
  return null;
}

/** Session-local mock fiscal schemes (camelCase, mirroring the real
 *  client's serde — the 2be251ce2 snake/camel read-bug lesson). */
interface MockFiscalScheme {
  id: string;
  legalEntityId: string;
  schemeCode: string;
  name: string;
  parameters: string;
  isActive: boolean;
  created_at: string;
  updatedAt: string;
}

const mockFiscalSchemes: MockFiscalScheme[] = [
  {
    id: "scheme-1",
    legalEntityId: "default:default-legal-entity",
    schemeCode: "id-faktur-pajak",
    name: "Faktur Pajak",
    parameters: "{}",
    isActive: true,
    created_at: "2026-09-09T00:00:00.000Z",
    updatedAt: "2026-09-09T00:00:00.000Z",
  },
];

/** List all series, ordered (legalEntityId, documentKind) like the core. */
function listMockDocumentNumberSequences(args: unknown): MockDocSequence[] {
  void args;
  return [...mockDocSequences.values()].sort((a, b) =>
    a.legalEntityId === b.legalEntityId
      ? a.documentKind.localeCompare(b.documentKind)
      : a.legalEntityId.localeCompare(b.legalEntityId),
  );
}

/** One entity's series, ordered by document kind. */
function listMockDocumentNumberSequencesForEntity(args: unknown): MockDocSequence[] {
  const a = unwrapArgs<{ legalEntityId?: string }>(args);
  const entity = a.legalEntityId ?? "";
  return listMockDocumentNumberSequences(args).filter(
    (s) => s.legalEntityId === entity,
  );
}

/** All schemes, ordered (legalEntityId, schemeCode); inactive included. */
function listMockFiscalSchemes(args: unknown): MockFiscalScheme[] {
  void args;
  return [...mockFiscalSchemes].sort((a, b) =>
    a.legalEntityId === b.legalEntityId
      ? a.schemeCode.localeCompare(b.schemeCode)
      : a.legalEntityId.localeCompare(b.legalEntityId),
  );
}

// ── Audit mock: shapes the Rust commands actually serialize ───────
//
// These three handlers used to return `''`, `null` and a fixed pair. The first
// two are type mismatches against object DTOs, and the third was shape-correct
// but inert — it could never show the effect of a review. All three ignored the
// args the screen sends, so a filtered export previewed as an unfiltered
// artifact. verify-ipc-parity's dev_mock list cannot see any of that: it asks
// whether a command HAS a handler, not whether the handler answers with the
// right shape. Pinned by ui/src/__tests__/dev-mock-audit-shapes.test.ts.

type MockAuditRow = {
  id: string;
  user_id: string;
  action: string;
  target_type: string;
  target_id: string;
  details: string;
  outcome: string;
  created_at: string;
};

/**
 * Mirrors `AuditExportDto` in both shells' commands/audit.rs: `csv`,
 * `row_count`, `generated_at`, `requested_by` — snake_case, because the struct
 * carries no `rename_all` (only the ARGS structs do). Getting this wrong is
 * invisible to the mock and visible only to a screen reading a field that
 * arrives undefined.
 */
type MockReviewCheckpoint = {
  id: string;
  store_id: string;
  reviewer_user_id: string;
  reviewed_at: string;
  reviewed_through_created_at: string;
  reviewed_through_id: string;
};

// The exact column order and header `export_audit_log_scoped` writes
// (`audit_csv` in crates/kasirmu-bridge/src/audit.rs), BOM included: the artifact is opened in spreadsheets, where
// the BOM is what stops UTF-8 details text from mojibake-ing.
const MOCK_AUDIT_CSV_COLUMNS = [
  'id',
  'created_at',
  'user_id',
  'action',
  'target_type',
  'target_id',
  'outcome',
  'details',
] as const;

function mockCsvField(value: string): string {
  return /[",\n\r]/.test(value) ? '"' + value.replace(/"/g, '""') + '"' : value;
}

/** Newest first, matching the real export's ordering. */
function mockAuditLogRows(): MockAuditRow[] {
  const now = Date.now();
  return [
    { id: 'audit-1', user_id: 'admin-1', action: 'sale.completed', target_type: 'sale', target_id: 'seed-sale-001', details: 'Sale completed', outcome: 'success', created_at: new Date(now - 60000).toISOString() },
    { id: 'audit-2', user_id: 'owner-1', action: 'shift.opened', target_type: 'shift', target_id: 'shift-1', details: 'Shift opened', outcome: 'success', created_at: new Date(now - 120000).toISOString() },
  ];
}

/**
 * Read a handler's payload. invoke() calls handlers as
 * `handler(args?.['args'] ?? args)` — the { args } envelope an api wrapper sends
 * is UNWRAPPED before the handler sees it (see invoke below), so reading the
 * nested object directly is wrong twice over: a flat call leaves it undefined,
 * and an enveloped call receives an object whose own fields are absent. Unwrapping
 * the same way invoke does is the only reason the filter assertions in
 * dev-mock-audit-shapes.test.ts pass for the right reason instead of by returning
 * unfiltered rows that match an unfiltered expectation.
 */
function mockHandlerPayload<T extends object>(args: unknown): T {
  const holder = (args ?? {}) as { args?: T } & T;
  return ((holder.args ?? holder) ?? {}) as T;
}

function mockAuditFilterArgs(args: unknown): { outcome?: string; query?: string } {
  return mockHandlerPayload<{ outcome?: string; query?: string }>(args);
}

function mockAuditMatches(row: MockAuditRow, f: { outcome?: string; query?: string }): boolean {
  if (f.outcome && row.outcome !== f.outcome) return false;
  const q = (f.query ?? '').toLowerCase();
  if (!q) return true;
  return (row.action + ' ' + row.user_id + ' ' + row.target_id + ' ' + row.details)
    .toLowerCase()
    .includes(q);
}

// In-memory on purpose: the review checkpoint is preview state, not something to
// persist to localStorage like the workspace seed. A reload resetting it matches
// a browser preview starting over, and keeps a stale high-water mark from
// claiming a review that never happened on the tenant's real log.
const mockAuditReview: { checkpoint: MockReviewCheckpoint | null } = { checkpoint: null };


/**
 * The store-type presets the first-run flow offers, and the feature keys each enables —
 * a MIRROR of `FeatureRegistry::{simple_retail, restaurant, full_store, cafe, franchise,
 * custom}` in `crates/kasirmu-core/src/features.rs:304-414`, keyed by the slugs
 * `preset_registry` (`:427`) accepts and sorted the way `preset_feature_keys` (`:449`) sorts
 * them.
 *
 * Why a copy exists here at all: the mock runs in a browser and the fact lives in Rust. The
 * product's answer to that is the real command this handler stands in for — the UI calls
 * `get_preset_features` rather than carrying the lists (`ui/src/api/settings.ts:257-267`),
 * which is what keeps the UI honest. ONLY the preview reads this table, and
 * `ui/src/__tests__/dev-mock-preset-features.test.ts` pins it against the real payload shape
 * so a hand-edit that breaks the sort or the slug set is caught rather than silently
 * provisioning a preview terminal with a different feature set than production.
 */
const MOCK_PRESET_FEATURE_KEYS: Record<string, readonly string[]> = {
  'simple-retail': [
    'barcode-scanning',
    'cash-payment',
    'categories-enabled',
    'inventory-tracking',
    'receipt-printing',
    'simple-retail',
    'tax-engine',
  ],
  restaurant: [
    'cash-payment',
    'categories-enabled',
    'discount-engine',
    'inventory-tracking',
    'kitchen-display',
    'receipt-printing',
    'restaurant',
    'staff-login',
    'table-management',
    'tax-engine',
  ],
  'full-store': [
    'analytics',
    'audit-log',
    'barcode-scanning',
    'card-payment',
    'cash-drawer',
    'cash-payment',
    'categories-enabled',
    'customer-display',
    'discount-engine',
    'export-import',
    'gift-cards',
    'inventory-tracking',
    'loyalty-program',
    'multi-currency',
    'nfc-reader',
    'product-bundles',
    'product-variants',
    'promotions-engine',
    'quick-return',
    'receipt-printing',
    'reporting',
    'shift-management',
    'simple-retail',
    'staff-login',
    'staff-roles',
    'tax-engine',
    'usb-scale',
  ],
  cafe: [
    'card-payment',
    'cash-payment',
    'customer-display',
    'discount-engine',
    'kitchen-display',
    'promotions-engine',
    'receipt-printing',
    'restaurant',
    'simple-retail',
    'tax-engine',
  ],
  franchise: [
    'analytics',
    'audit-log',
    'card-payment',
    'cash-payment',
    'categories-enabled',
    'cloud-sync',
    'discount-engine',
    'inventory-tracking',
    'kitchen-display',
    'multi-currency',
    'multi-store',
    'multi-terminal',
    'product-variants',
    'receipt-printing',
    'reporting',
    'restaurant',
    'shift-management',
    'staff-login',
    'staff-roles',
    'table-management',
    'tax-engine',
  ],
  custom: [],
};
// ── Local REST API (loopback) settings controls ───────────────────────────
interface MockLocalApiState {
  enabled: boolean;
  running: boolean;
  port: number;
  baseUrl: string | null;
  storeId: string;
}

const DEFAULT_LOCAL_API_PORT = 3099;

function localApiBaseUrl(port: number): string {
  return `http://127.0.0.1:${port}/api/v1`;
}

function primaryStoreId(): string {
  return getMockStores().find((s) => s.is_primary)?.id ?? getMockStores()[0]?.id ?? 'store-1';
}

const localApiState: MockLocalApiState = {
  enabled: false,
  running: false,
  port: DEFAULT_LOCAL_API_PORT,
  baseUrl: null,
  storeId: 'store-1',
};

function snapshotLocalApi(): MockLocalApiState {
  return {
    enabled: localApiState.enabled,
    running: localApiState.running,
    port: localApiState.port,
    baseUrl: localApiState.running ? localApiBaseUrl(localApiState.port) : null,
    storeId: localApiState.storeId,
  };
}

function startLocalApi(): void {
  localApiState.running = true;
  localApiState.baseUrl = localApiBaseUrl(localApiState.port);
}

function stopLocalApi(): void {
  localApiState.running = false;
  localApiState.baseUrl = null;
}

interface MockKeyInput {
  name?: string;
  storeId?: string;
  preset?: string | null;
  permissions?: string[] | null;
  neverExpires?: boolean;
  expiresInDays?: number | null;
  keyId?: string;
}

// The mint/key-door presets, verbatim from
// `kasirmu_api::read_tiers` (PRESET_NAMES + resolve_preset) — the
// preview must offer exactly the scopes the real door grants
// (ADR-87 slice 6). `accounting` is PII-bearing (sales:view);
// `ecommerce-sync` deliberately has no sales:view.
const LOCAL_API_PRESETS: Record<string, readonly string[]> = {
  terminal: ['products:read', 'categories:read', 'reference:read', 'plan:read', 'products:upload_images'],
  dashboard: ['products:read', 'inventory:view', 'reports:view', 'analytics:view'],
  audit: ['audit:view', 'reports:view'],
  accounting: ['sales:view', 'inventory:view', 'reports:view'],
  'inventory-sync': ['products:read', 'inventory:view', 'inventory:adjust'],
  'catalog-sync': ['products:read', 'products:create', 'categories:read', 'reference:read', 'products:upload_images'],
  'ecommerce-sync': ['products:read', 'inventory:view', 'inventory:adjust', 'products:create', 'sales:status_update'],
};

interface MockApiKey {
  id: string;
  name: string;
  storeId: string;
  keyPrefix: string;
  permissions: string[];
  createdAt: string;
  expiresAt: string | null;
  revokedAt: string | null;
  lastUsedAt: string | null;
  createdBy: string;
}

const localApiKeys: MockApiKey[] = [];

interface MockWebhookInput {
  storeId?: unknown;
  endpointId?: unknown;
  name?: unknown;
  url?: unknown;
  destinationClass?: unknown;
  eventTypes?: unknown;
  active?: unknown;
  pauseReason?: unknown;
  deliveryId?: unknown;
  limit?: unknown;
}

interface MockWebhook {
  id: string;
  storeId: string;
  name: string;
  url: string;
  host: string;
  destinationClass: string;
  eventTypes: string[];
  secretPrefix: string;
  active: boolean;
  pauseReason: string | null;
  createdAt: string;
  updatedAt: string;
  createdBy: string;
  lastSuccessAt: string | null;
  lastFailureAt: string | null;
  consecutiveDeadLetters: number;
}

const localApiWebhooks: MockWebhook[] = [];
let mockWebhookSeq = 0;

interface MockWebhookDelivery {
  storeId: string;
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

const localApiWebhookDeliveries: MockWebhookDelivery[] = [];
let mockWebhookDeliverySeq = 0;

// ADR-89 D9 cap table, mirroring SubscriptionTier::max_webhook_endpoints.
const MOCK_WEBHOOK_CAPS: Record<string, number> = {
  free: 0, plus: 0, pro: 5, premium: 20, enterprise: 20,
};
const MOCK_WEBHOOK_EVENTS = ['sale.completed', 'sale.voided', 'refund.created', 'stock.changed', 'stock.low', 'product.updated', 'product.deleted', 'ping'];

function mockWebhookCap(): number {
  return MOCK_WEBHOOK_CAPS[getMockTier()] ?? 0;
}

function enforceMockWebhookCap(storeId: string): void {
  const cap = mockWebhookCap();
  if (cap <= 0) {
    throw new Error(
      'webhooks are not available on the current subscription tier (active webhook endpoint cap is 0); upgrade to Pro or above to register endpoints',
    );
  }
  const active = localApiWebhooks.filter((w) => w.storeId === storeId && w.active).length;
  if (active + 1 > cap) {
    throw new Error(
      `active webhook endpoint cap reached for this store: ${active} active of ${cap} allowed (projected ${active + 1}); disable or delete an endpoint first`,
    );
  }
}

function parseMockWebhookUrl(url: unknown, destinationClass: string): URL {
  let parsed: URL;
  try {
    parsed = new URL(String(url ?? ''));
  } catch {
    throw new Error('webhook destination refused: unparseable_url');
  }
  const schemeOk = destinationClass === 'public_https'
    ? parsed.protocol === 'https:'
    : parsed.protocol === 'https:' || parsed.protocol === 'http:';
  if (!schemeOk) throw new Error('webhook destination refused: scheme_not_allowed');
  return parsed;
}

function resolveMockWebhookEventTypes(raw: unknown): string[] {
  const eventTypes = Array.isArray(raw) ? [...new Set(raw as string[])] : [];
  if (eventTypes.length === 0) throw new Error('webhook endpoint must subscribe to at least one event type');
  const rejected = eventTypes.filter((t) => !MOCK_WEBHOOK_EVENTS.includes(t));
  if (rejected.length > 0) throw new Error(`event types outside the webhook vocabulary: ${rejected.join(', ')}`);
  return eventTypes;
}

function validateMockWebhookInput(input: {
  name?: unknown; url?: unknown; destinationClass?: unknown; eventTypes?: unknown;
}): { name: string; url: string; host: string; destinationClass: string; eventTypes: string[] } {
  const name = String(input.name ?? '').trim();
  if (!name) throw new Error('invalid webhook endpoint name: must not be empty or contain control characters');
  const destinationClass = String(input.destinationClass ?? 'public_https');
  if (destinationClass !== 'public_https' && destinationClass !== 'private') {
    throw new Error(`unknown destination class: ${destinationClass} (expected public_https or private)`);
  }
  const parsed = parseMockWebhookUrl(input.url, destinationClass);
  const eventTypes = resolveMockWebhookEventTypes(input.eventTypes);
  return { name, url: parsed.toString(), host: parsed.hostname, destinationClass, eventTypes };
}

function findMockWebhook(endpointId: unknown): MockWebhook {
  const webhook = localApiWebhooks.find((w) => w.id === String(endpointId ?? ''));
  if (!webhook) throw new Error('webhook endpoint not found');
  return webhook;
}

function mockWebhookSecret(): string {
  mockWebhookSeq += 1;
  return `whsec_${mockWebhookSeq.toString(16).padStart(64, '0')}`;
}


// ── LAN mode (ADR-88) mock ───────────────────────────────────────────────
// Mirrors lan_doors DTO + door refusals: free cannot enable, bind
// must be a private literal, identity minted on enable/export only
// (status never generates), rotate changes the fingerprint.
interface MockLanState {
  enabled: boolean;
  running: boolean;
  discoveryEnabled: boolean;
  bind: string | null;
  port: number;
  fingerprint: string | null;
  fingerprintSha256: string | null;
  certExpiresAt: string | null;
  lastError: string | null;
}

const localApiLanState: MockLanState = {
  enabled: false,
  running: false,
  discoveryEnabled: false,
  bind: null,
  port: 3100,
  fingerprint: null,
  fingerprintSha256: null,
  certExpiresAt: null,
  lastError: null,
};
let mockLanCertSeq = 0;

function mockLanTierAccess(): 'none' | 'read' | 'read_write' {
  const tier = getMockTier();
  if (tier === 'plus') return 'read';
  if (tier === 'pro' || tier === 'premium' || tier === 'enterprise') return 'read_write';
  return 'none';
}

function snapshotLocalApiLan() {
  const access = mockLanTierAccess();
  return {
    enabled: localApiLanState.enabled,
    running: localApiLanState.running,
    discoveryEnabled: localApiLanState.discoveryEnabled,
    // Intent only while the listener is off (ADR-88 D8); the mock
    // advertiser never fails, so discoveryError stays null.
    discoveryRunning: localApiLanState.discoveryEnabled && localApiLanState.running,
    discoveryError: null,
    bind: localApiLanState.bind,
    port: localApiLanState.port,
    suggestedBind: '192.168.1.50',
    baseUrl: localApiLanState.running
      ? `https://${localApiLanState.bind}:${localApiLanState.port}/api/v1`
      : null,
    storeId: localApiState.storeId,
    fingerprint: localApiLanState.fingerprint,
    fingerprintSha256: localApiLanState.fingerprintSha256,
    certExpiresAt: localApiLanState.certExpiresAt,
    certExpiryState: localApiLanState.fingerprint ? 'ok' : 'none',
    identityError: null,
    lastError: localApiLanState.lastError,
    tier: getMockTier(),
    tierAccess: access,
    tierRefusal:
      access === 'none'
        ? 'LAN mode requires a paid plan; the current plan does not include LAN access — upgrade the plan to enable LAN mode'
        : access === 'read'
          ? 'LAN reads are included in the current plan; LAN writes require the Pro plan or above'
          : null,
  };
}

function mockLanMintIdentity(): void {
  mockLanCertSeq += 1;
  const hex = mockLanCertSeq.toString(16).padStart(64, '0');
  localApiLanState.fingerprintSha256 = hex;
  localApiLanState.fingerprint = (hex.match(/.{2}/g) ?? []).join(':').toUpperCase();
  localApiLanState.certExpiresAt = new Date(
    Date.now() + 5 * 365 * 24 * 3600 * 1000,
  ).toISOString();
}

function isPrivateIpv4(parts: number[]): boolean {
  if (parts.length !== 4) return false;
  if (!parts.every((n) => Number.isInteger(n) && n >= 0 && n <= 255)) return false;
  if (parts[0] === 10) return true;
  if (parts[0] === 172) return (parts[1] ?? -1) >= 16 && (parts[1] ?? -1) <= 31;
  return parts[0] === 192 && parts[1] === 168;
}

function validateMockLanBind(bind: unknown): string {
  const value = typeof bind === 'string' ? bind.trim() : '';
  const parts = value.split('.').map(Number);
  if (!isPrivateIpv4(parts)) {
    throw new Error(
      `LAN bind address ${value || '(empty)'} is not a private IP literal; enter the private IP address of the shop-LAN interface`,
    );
  }
  return value;
}

// Mirror api_key_doors::create_key refusals (ADR-87 slice 6):
// exactly one scope choice, known preset, and an expiry choice
// that is never-expire XOR a 1..=3650-day lifetime (365 default).
function resolveMockKeyPermissions(input: MockKeyInput): string[] {
  const preset = typeof input.preset === 'string' ? input.preset.trim() : null;
  const explicit = Array.isArray(input.permissions) ? (input.permissions as string[]) : null;
  if (preset !== null && explicit !== null) {
    throw new Error('choose a preset or an explicit permission list, not both');
  }
  if (preset === null && explicit === null) {
    throw new Error('choose a preset or an explicit permission list');
  }
  if (preset === null) return explicit as string[];
  const resolved = LOCAL_API_PRESETS[preset];
  if (!resolved) {
    throw new Error(
      `unknown API key preset: ${preset} (expected one of ${Object.keys(LOCAL_API_PRESETS).join(', ')})`,
    );
  }
  return [...resolved];
}

function resolveMockKeyExpiresAt(input: MockKeyInput): string | null {
  const expiresInDays = typeof input.expiresInDays === 'number' ? input.expiresInDays : null;
  if (input.neverExpires && expiresInDays !== null) {
    throw new Error('choose never-expire or an expiry in days, not both');
  }
  if (expiresInDays !== null && (!Number.isInteger(expiresInDays) || expiresInDays < 1 || expiresInDays > 3650)) {
    throw new Error(`expires_in_days must be between 1 and 3650, got ${expiresInDays}`);
  }
  if (input.neverExpires) return null;
  return new Date(Date.now() + (expiresInDays ?? 365) * 24 * 3600_000).toISOString();
}

function validateMockLanPort(port: number): void {
  if (!Number.isInteger(port) || port < 1024 || port > 65535 || port === 3099) {
    throw new Error(`LAN port ${port} is not usable; choose a port between 1024 and 65535 other than the loopback port`);
  }
}

function assertMockLanEnableAllowed(bind: string | null): void {
  if (!bind) throw new Error('LAN mode needs a bind address; enter the private IP address of the shop-LAN interface');
  if (mockLanTierAccess() === 'none') {
    throw new Error(
      'LAN mode requires a paid plan; the current plan does not include LAN access — upgrade the plan to enable LAN mode',
    );
  }
}

const localApiHandlers: Record<string, MockHandler> = {
  'local_api_status_scoped': () => snapshotLocalApi(),
  'local_api_set_enabled_scoped': (payload) => {
    const raw = (payload ?? {}) as { enabled?: boolean; args?: { enabled?: boolean } };
    const enabled = Boolean((raw.args ?? raw).enabled);
    if (enabled) {
      localApiState.enabled = true;
      if (!localApiState.running) startLocalApi();
    } else {
      localApiState.enabled = false;
      stopLocalApi();
    }
    return snapshotLocalApi();
  },
  'local_api_set_port_scoped': (payload) => {
    const raw = (payload ?? {}) as { port?: unknown; args?: { port?: unknown } };
    const port = Number((raw.args ?? raw).port);
    if (!Number.isInteger(port) || port < 1024 || port > 65535) {
      // Same message as commands/local_api.rs run_set_port.
      throw new Error('port must be between 1024 and 65535');
    }
    localApiState.port = port;
    if (localApiState.running) {
      // Restart on the new port when running.
      localApiState.baseUrl = localApiBaseUrl(port);
    }
    return snapshotLocalApi();
  },
  'local_api_set_store_scoped': (payload) => {
    const raw = (payload ?? {}) as { storeId?: unknown; args?: { storeId?: unknown } };
    const storeId = String((raw.args ?? raw).storeId ?? '').trim();
    if (storeId === '') {
      localApiState.storeId = primaryStoreId();
    } else if (!getMockStores().some((s) => s.id === storeId)) {
      throw new Error(`unknown store: ${storeId}`);
    } else {
      localApiState.storeId = storeId;
    }
    return snapshotLocalApi();
  },
  'local_api_rotate_secret_scoped': () => {
    const revokedApiKeys = localApiKeys.filter((k) => k.revokedAt === null).length;
    for (const k of localApiKeys) k.revokedAt ??= new Date().toISOString();
    return { status: snapshotLocalApi(), revokedApiKeys };
  },
  'local_api_create_key_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockKeyInput } & MockKeyInput;
    const input: MockKeyInput = raw.args ?? raw;
    const permissions = resolveMockKeyPermissions(input);
    const expiresAt = resolveMockKeyExpiresAt(input);
    const id = `mock-key-${localApiKeys.length + 1}`;
    const key = {
      id,
      name: String(input.name ?? ''),
      storeId: String(input.storeId ?? localApiState.storeId),
      keyPrefix: 'kasir_mock00',
      permissions,
      createdAt: new Date().toISOString(),
      expiresAt,
      revokedAt: null as string | null,
      lastUsedAt: null,
      createdBy: 'mock-user',
    };
    localApiKeys.push(key);
    return { key, plaintext: `kasir_${'0'.repeat(64)}` };
  },
  'local_api_list_keys_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockKeyInput } & MockKeyInput;
    const input: MockKeyInput = raw.args ?? raw;
    return localApiKeys.filter((k) => k.storeId === String(input.storeId ?? ''));
  },
  'local_api_revoke_key_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockKeyInput } & MockKeyInput;
    const input: MockKeyInput = raw.args ?? raw;
    const key = localApiKeys.find((k) => k.id === String(input.keyId ?? ''));
    if (!key || key.revokedAt !== null) return false;
    key.revokedAt = new Date().toISOString();
    return true;
  },
  'local_api_revoke_all_keys_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockKeyInput } & MockKeyInput;
    const input: MockKeyInput = raw.args ?? raw;
    let count = 0;
    for (const k of localApiKeys) {
      if (k.storeId === String(input.storeId ?? '') && k.revokedAt === null) {
        k.revokedAt = new Date().toISOString();
        count += 1;
      }
    }
    return count;
  },
  'local_api_create_webhook_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const storeId = String(input.storeId ?? '').trim() || primaryStoreId();
    if (!getMockStores().some((st) => st.id === storeId)) {
      throw new Error(`unknown store: ${storeId}`);
    }
    const valid = validateMockWebhookInput(input);
    enforceMockWebhookCap(storeId);
    const secret = mockWebhookSecret();
    const now = new Date().toISOString();
    const endpoint: MockWebhook = {
      id: `mock-webhook-${mockWebhookSeq}`,
      storeId,
      ...valid,
      secretPrefix: secret.slice(0, 12),
      active: true,
      pauseReason: null,
      createdAt: now,
      updatedAt: now,
      createdBy: 'mock-user',
      lastSuccessAt: null,
      lastFailureAt: null,
      consecutiveDeadLetters: 0,
    };
    localApiWebhooks.push(endpoint);
    return { endpoint: { ...endpoint }, secret };
  },
  'local_api_list_webhooks_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const storeId = String(input.storeId ?? '').trim() || primaryStoreId();
    if (!getMockStores().some((st) => st.id === storeId)) {
      throw new Error(`unknown store: ${storeId}`);
    }
    return localApiWebhooks.filter((w) => w.storeId === storeId).map((w) => ({ ...w }));
  },
  'local_api_update_webhook_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const webhook = findMockWebhook(input.endpointId);
    Object.assign(webhook, validateMockWebhookInput(input), { updatedAt: new Date().toISOString() });
    return { ...webhook };
  },
  'local_api_set_webhook_active_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const webhook = findMockWebhook(input.endpointId);
    const active = Boolean(input.active);
    if (active && !webhook.active) enforceMockWebhookCap(webhook.storeId);
    webhook.active = active;
    webhook.pauseReason = active ? null : (typeof input.pauseReason === 'string' ? input.pauseReason : null);
    webhook.updatedAt = new Date().toISOString();
    return { ...webhook };
  },
  'local_api_rotate_webhook_secret_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const webhook = findMockWebhook(input.endpointId);
    const secret = mockWebhookSecret();
    webhook.secretPrefix = secret.slice(0, 12);
    webhook.updatedAt = new Date().toISOString();
    return { endpoint: { ...webhook }, secret };
  },
  'local_api_delete_webhook_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const webhook = findMockWebhook(input.endpointId);
    for (const d of localApiWebhookDeliveries) {
      if (d.endpointId === webhook.id && (d.status === 'pending' || d.status === 'delivering')) {
        d.status = 'cancelled';
        d.nextAttemptAt = null;
        d.updatedAt = new Date().toISOString();
      }
    }
    localApiWebhooks.splice(localApiWebhooks.indexOf(webhook), 1);
    return true;
  },
  'local_api_ping_webhook_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const webhook = findMockWebhook(input.endpointId);
    if (!webhook.active) throw new Error('webhook endpoint is disabled; enable it before pinging');
    validateMockWebhookInput(webhook);
    // Real delivery through the engine (ADR-89 D2/D7): the ping
    // materialises a delivery-log row like a money event. The mock
    // receiver always accepts, so the row lands delivered and the
    // endpoint health stamps move.
    const now = new Date().toISOString();
    mockWebhookDeliverySeq += 1;
    localApiWebhookDeliveries.unshift({
      storeId: webhook.storeId,
      id: `mock-delivery-${mockWebhookDeliverySeq}`,
      endpointId: webhook.id,
      eventId: `evt_mock_${mockWebhookDeliverySeq}`,
      eventType: 'ping',
      entityId: webhook.id,
      status: 'delivered',
      attempts: 1,
      nextAttemptAt: null,
      lastError: null,
      createdAt: now,
      updatedAt: now,
    });
    webhook.lastSuccessAt = now;
    webhook.consecutiveDeadLetters = 0;
    webhook.updatedAt = now;
    return { endpointId: webhook.id, validated: true, delivered: true, reason: 'delivered' };
  },
  'local_api_list_webhook_deliveries_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const storeId = String(input.storeId ?? '').trim() || primaryStoreId();
    if (!getMockStores().some((st) => st.id === storeId)) {
      throw new Error(`unknown store: ${storeId}`);
    }
    const endpointId = input.endpointId == null ? null : String(input.endpointId);
    const rows = localApiWebhookDeliveries.filter(
      (d) => d.storeId === storeId && (endpointId === null || d.endpointId === endpointId),
    );
    const limit = input.limit == null ? rows.length : Number(input.limit);
    return rows.slice(0, Math.max(0, limit)).map(({ storeId: _storeId, ...d }) => d);
  },
  'local_api_requeue_webhook_delivery_scoped': (payload) => {
    const raw = (payload ?? {}) as { args?: MockWebhookInput } & MockWebhookInput;
    const input = raw.args ?? raw;
    const delivery = localApiWebhookDeliveries.find(
      (d) => d.id === String(input.deliveryId ?? ''),
    );
    if (!delivery) throw new Error('webhook delivery not found');
    if (delivery.status !== 'dead_letter') {
      throw new Error(`webhook delivery is not dead-lettered (status: ${delivery.status}); only dead_letter deliveries can be requeued`);
    }
    // Fresh attempt count and retry window from the requeue (D7).
    delivery.status = 'pending';
    delivery.attempts = 0;
    delivery.nextAttemptAt = new Date().toISOString();
    delivery.updatedAt = new Date().toISOString();
    return { ...delivery };
  },
  'local_api_lan_status_scoped': () => snapshotLocalApiLan(),
  'local_api_lan_update_config_scoped': (payload) => {
    const raw = (payload ?? {}) as {
      enabled?: unknown; bind?: unknown; port?: unknown;
      discoveryEnabled?: unknown;
      args?: {
        enabled?: unknown; bind?: unknown; port?: unknown;
        discoveryEnabled?: unknown;
      };
    };
    const input = raw.args ?? raw;
    const enabled = Boolean(input.enabled);
    const port = Number(input.port ?? 3100);
    validateMockLanPort(port);
    const bind = input.bind == null || input.bind === '' ? null : validateMockLanBind(input.bind);
    if (enabled) {
      assertMockLanEnableAllowed(bind);
      if (!localApiLanState.fingerprint) mockLanMintIdentity();
      localApiLanState.enabled = true;
      localApiLanState.running = true;
      localApiLanState.lastError = null;
    } else {
      localApiLanState.enabled = false;
      localApiLanState.running = false;
      localApiLanState.lastError = null;
    }
    localApiLanState.bind = bind;
    localApiLanState.port = port;
    // null/omitted keeps the persisted discovery toggle; only a
    // boolean flips it, and only after the save validated above.
    if (typeof input.discoveryEnabled === 'boolean') {
      localApiLanState.discoveryEnabled = input.discoveryEnabled;
    }
    return snapshotLocalApiLan();
  },
  'local_api_lan_rotate_identity_scoped': () => {
    if (!localApiLanState.bind) {
      throw new Error('no LAN bind address is stored; enter and save the bind address before rotating the certificate');
    }
    mockLanMintIdentity();
    return snapshotLocalApiLan();
  },
  'local_api_lan_export_cert_scoped': () => {
    if (!localApiLanState.fingerprint) {
      if (!localApiLanState.bind) {
        throw new Error('no LAN certificate exists yet and no bind address is stored; enter and save the bind address first');
      }
      mockLanMintIdentity();
    }
    return {
      certPem: '-----BEGIN CERTIFICATE-----\nMOCKLAN\n-----END CERTIFICATE-----\n',
      fingerprint: localApiLanState.fingerprint,
      fingerprintSha256: localApiLanState.fingerprintSha256,
      certExpiresAt: localApiLanState.certExpiresAt,
    };
  },
  'local_api_mint_token_scoped': (payload) => {
    const raw = (payload ?? {}) as {
      label?: string;
      expiryHours?: number | null;
      preset?: string | null;
      fullAccess?: boolean | null;
      args?: { label?: string; expiryHours?: number | null; preset?: string | null; fullAccess?: boolean | null };
    };
    const input = raw.args ?? raw;
    // Mirror resolve_mint_permissions: preset XOR fullAccess, unknown
    // preset refused; neither defaults to dashboard (nothing to echo
    // in the token shape). Expiry clamps to 1..=24h like
    // mint_token_scoped — a longer ask is shortened, not honoured.
    const preset = typeof input.preset === 'string' ? input.preset : null;
    if (preset !== null && input.fullAccess === true) {
      throw new Error('choose a preset or full access, not both');
    }
    if (preset !== null && !LOCAL_API_PRESETS[preset]) {
      throw new Error(
        `unknown preset: ${preset} (expected one of ${Object.keys(LOCAL_API_PRESETS).join(', ')})`,
      );
    }
    const hours =
      typeof input.expiryHours === 'number' && Number.isFinite(input.expiryHours)
        ? Math.min(24, Math.max(1, input.expiryHours))
        : 24;
    return {
      // A browser mock holds no signing secret; the token is an opaque placeholder
      // with the shape the panel renders (token / expires_at / token_id).
      token: `mock-local-api-token-${Date.now()}`,
      expires_at: new Date(Date.now() + hours * 3600_000).toISOString(),
      token_id: `local-token-${Date.now()}`,
      label: input.label ?? '',
    };
  },
};

// ── Payment gateway configurations (Settings → Restaurant payments) ───────
//
// `ui/src/api/payment-gateways.ts` calls four `_scoped` commands whose base
// names never existed in this mock: get/list/set/delete_payment_gateway*.
// `RestaurantPaymentsScreen.tsx:503-531` loads the midtrans + stripe rows with
// `getPaymentGatewayConfigScoped(...).catch(() => { setLoadFailed(true); return null; })`
// — the dev-mock warned "Unhandled command" and resolved null, and the screen
// then flipped `loadFailed`, so the browser preview could never open the
// payments screen cleanly. The Rust door (kasirmu_bridge::local_payment) returns
// a camelCase `PaymentGatewayConfig` row and `bool` from delete; mirror that.
interface MockPaymentGatewayConfig {
  id: string;
  tenantId: string;
  name: string;
  isActive: boolean;
  configJson: string;
  createdAt: string;
  updatedAt: string;
}

const MOCK_TENANT_ID = 'default';
const mockPaymentGateways = new Map<string, MockPaymentGatewayConfig>();

function paymentGatewayArgs<T extends Record<string, unknown>>(args: unknown): T {
  return mockHandlerPayload<T>(args);
}

// ═══════════════════════════════════════════════════════════════
// RESTORE (Settings → Data Management → Restore, round 21)
// ═══════════════════════════════════════════════════════════════

// DEV-MOCK-RESTORE-NULL-01 (round 21). useRestore.ts:156-181 reads
// `list_restore_candidates` and `restore_status`; submit calls `restore_prepare`.
// None had a handler or a base, so every request resolved null and the Restore tab
// could never list a generation or show a pending request. Mirror the bridge
// (crates/kasirmu-bridge/src/data/restore.rs): verdict wire names Acceptable /
// OlderButAcceptable / NewerThanThisBuild / Corrupt, a candidate list newest
// generation first, and a prepare that refuses an unknown candidate or a wrong
// store-name confirmation and otherwise writes a pending request that
// restore_status reports back.
interface MockRestoreCandidate {
  generation: number;
  path: string;
  size_bytes: number;
  modified: string | null;
  verdict: string;
  restorable: boolean;
  reason: string;
  candidate_schema: string | null;
  build_schema: string | null;
}

const MOCK_RESTORE_CANDIDATES: MockRestoreCandidate[] = [
  {
    generation: 1,
    path: '/data/kasirmu.backup.1.db',
    size_bytes: 2_048_000,
    modified: '2026-12-23 18:00:00',
    verdict: 'OlderButAcceptable',
    restorable: true,
    reason: 'Older schema, but all migrations are present',
    candidate_schema: '20261220_add_variants',
    build_schema: '20261224_current',
  },
  {
    generation: 0,
    path: '/data/kasirmu.backup.db',
    size_bytes: 2_113_536,
    modified: '2026-12-24 09:30:00',
    verdict: 'Acceptable',
    restorable: true,
    reason: 'Candidate validates and matches this build',
    candidate_schema: '20261224_current',
    build_schema: '20261224_current',
  },
];

// The store name a candidate carries. Only one candidate is tied to a known
// name; the operator must type it (the typed confirmation is the store name the
// CANDIDATE carries — never the live store's, and never echoed by the backend).
const MOCK_RESTORE_STORE_NAMES: Record<string, string> = {
  '/data/kasirmu.backup.db': 'Kasir Demo',
};

interface MockRestoreRequest {
  candidate_path: string;
  requested_at: string;
  verdict: string;
  candidate_schema: string | null;
}

let mockRestoreRequest: MockRestoreRequest | null = null;

export const restoreHandlers: Record<string, MockHandler> = {
  'list_restore_candidates': () => ({
    candidates: MOCK_RESTORE_CANDIDATES.map((c) => ({ ...c })),
    generations_examined: MOCK_RESTORE_CANDIDATES.length,
  }),
  'restore_status': () =>
    mockRestoreRequest
      ? {
          pending: true,
          candidate_path: mockRestoreRequest.candidate_path,
          requested_at: mockRestoreRequest.requested_at,
          verdict: mockRestoreRequest.verdict,
          error: null,
        }
      : {
          pending: false,
          candidate_path: null,
          requested_at: null,
          verdict: null,
          error: null,
        },
  'restore_prepare': (args) => {
    const { candidate_path, confirm_store_name } = mockHandlerPayload<{
      candidate_path?: string;
      confirm_store_name?: string;
    }>(args);
    const candidate = MOCK_RESTORE_CANDIDATES.find((c) => c.path === candidate_path);
    if (!candidate) {
      throw new Error(`unknown restore candidate: ${candidate_path ?? ''}`);
    }
    if (!candidate.restorable) {
      throw new Error(`candidate is not restorable: ${candidate.reason}`);
    }
    const expected = MOCK_RESTORE_STORE_NAMES[candidate.path];
    if (!expected) {
      throw new Error('the candidate carries no store name to confirm against');
    }
    if ((confirm_store_name ?? '').trim() !== expected) {
      throw new Error("the confirmed store name does not match the candidate's store name");
    }
    const requested_at = new Date().toISOString();
    mockRestoreRequest = {
      candidate_path: candidate.path,
      requested_at,
      verdict: candidate.verdict,
      candidate_schema: candidate.candidate_schema,
    };
    return {
      candidate_path: candidate.path,
      request_path: `${candidate.path}.restore-request.json`,
      requested_at,
      verdict: candidate.verdict,
      candidate_schema: candidate.candidate_schema,
    };
  },
};

export const paymentGatewayHandlers: Record<string, MockHandler> = {
  'get_payment_gateway_config_scoped': (args) => {
    const { gatewayName } = paymentGatewayArgs<{ gatewayName?: string }>(args);
    return gatewayName ? mockPaymentGateways.get(gatewayName) ?? null : null;
  },
  'list_payment_gateways_scoped': () => [...mockPaymentGateways.values()],
  'set_payment_gateway_config_scoped': (args) => {
    const { gatewayName, isActive, configJson } = paymentGatewayArgs<{
      gatewayName?: string;
      isActive?: boolean;
      configJson?: string;
    }>(args);
    const name = gatewayName ?? '';
    const now = new Date().toISOString();
    const existing = mockPaymentGateways.get(name);
    const row: MockPaymentGatewayConfig = {
      id: existing?.id ?? `pgw-${name || 'unnamed'}`,
      tenantId: MOCK_TENANT_ID,
      name,
      isActive: Boolean(isActive),
      configJson: configJson ?? '',
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    };
    mockPaymentGateways.set(name, row);
    return row;
  },
  'delete_payment_gateway_scoped': (args) => {
    const { gatewayName } = paymentGatewayArgs<{ gatewayName?: string }>(args);
    if (!gatewayName) return false;
    return mockPaymentGateways.delete(gatewayName);
  },
};


export const systemHandlers: Record<string, MockHandler> = {

  // Local-IP banner for the boot/setup screen — moved verbatim from
  // `tauri-api.ts`'s entryHandlers literal (Phase 5.5): a pure self-contained
  // string stub, single-defined (git grep; other matches were prose). Home =
  // system, since it is a system/boot read.
  'get_local_ip': () => '192.168.1.100',

  'get_storage_health': () => ({
    availableBytes: 10 * 1024 * 1024 * 1024,
    totalBytes: 64 * 1024 * 1024 * 1024,
    isLowSpace: false,
    thresholdBytes: 500 * 1024 * 1024,
  }),

  'export_diagnostics': (args: unknown) => {
    const a = (args as { outputPath?: string }) ?? {};
    return {
      path: a.outputPath ?? '/exports/kasirmu_diagnostics_mock.zip',
      sizeBytes: 1024 * 1024 * 2,
      filesIncluded: ['system_info.json', 'sync_diagnostics.json', 'audit_summary.json', 'logs/kasirmu.log'],
    };
  },

  'record_crash_report': (_args: unknown) => null,

  'bootstrap_owner': (_args) => {
    return {
      session: {
        user_id: 'owner-1',
        display_name: 'Owner',
        role_name: 'Owner',
        role_id: 'role-owner',
        permissions: MOCK_ROLE_PERMISSIONS['role-owner'] ?? [],
      },
      // audit-open-findings parity: the first-owner flow also mints a picker ticket.
      picker_ticket: `mock-picker-owner-1-${Date.now()}`,
    };
  },

  // L194 (saas-3): multi-org switching (device-local) org enumeration + re-auth.
  // Mirrors staff_login / create_session so the browser dev preview can exercise
  // the org picker and switch flow without a real backend.
  'list_organizations': () => ([
    { id: 'default', name: 'Default Organization' },
  ]),

  'switch_organization': (args) => {
    const a = args as { sessionToken: string; orgId: string; pin: string };
    return {
      session_token: 'mock-session-' + Date.now(),
      context: {
        userId: 'owner-1',
        roleId: 'role-owner',
        storeId: 'store-1',
        instanceId: 'inst-1',
        typeKey: 'organization',
        terminalId: 'term-1',
        orgLabel: a.orgId,
      },
    };
  },

  // ADR #56 §2.1: the mock reports a PROVISIONED terminal by default so the dev
  // shell routes to a session rather than the first-run flow. `provision_device`
  // echoes what it was asked to create, matching the real command's idempotent
  // read-back shape.
  //
  // ?unprovisioned=1 opts into the OTHER answer, which is the only way to reach
  // ProvisioningFlow in a browser: the desktop shell bypasses it entirely under
  // `import.meta.env.DEV` (AppShell.tsx:214-217), and the tablet shell — which
  // has no bypass — reads this same handler. So without this flag the setup flow
  // has NO end-to-end coverage, measured in round 10 of the setup audit.
  //
  // A query param rather than a localStorage key, deliberately: it is an explicit
  // per-navigation opt-in that cannot persist on a developer's machine, and it
  // adds no key for `storageKeyPins.test.ts` to police. The default is unchanged,
  // so every existing preview and E2E run behaves exactly as before.
  'get_first_run_state': () => (
    unprovisionedRequested()
      ? { state: 'unprovisioned' }
      : {
          state: 'provisioned',
          location_id: 'loc-1',
          owner_user_id: 'user-1',
          mode: 'local',
          home_region: 'global',
          tenant_id: null,
        }
  ),
  'plugin:dialog|save': () => '/tmp/oz-mock/kasir_export_mock.kasirpkg',
  'plugin:dialog|open': () => '/tmp/oz-mock/kasir_import_mock.kasirpkg',

  // ── Native dialogs (tauri-plugin-dialog) ─────────────────────────────
  // The real plugin invokes these two IPC commands; with no handler the mock
  // returned `null` for both, which every caller reads as "the user cancelled".
  // Four flows (export, import, backup, image-pick) then returned early in
  // SILENCE — measured 2026-09-23 on the ADR #58 §2.6 screen, where pressing
  // "Export my data" on a revoked account did nothing at all: no error, no
  // toast, no page error, because `pickExportPath()` resolved null before the
  // export command was ever reached. That made the whole export path unreachable
  // in dev and untestable in E2E.
  //
  // These answer a chosen path so the code AFTER the dialog runs. No file is
  // written — the downstream data handlers already fabricate their own results.
  // A mock that returned null would reproduce the early-return this exists to
  // unblock; a caller testing the CANCELLED branch must stub these explicitly.

  'provision_device': (a: unknown) => {
    const args = (a as { args?: Record<string, unknown> })?.args ?? {};
    return {
      terminal_id: (args['terminal_id'] as string) ?? 'term-1',
      location_id: 'loc-1',
      owner_user_id: 'user-1',
      created: true,
      mode: (args['mode'] as string) ?? 'local',
      home_region: 'global',
    };
  },

  'version': () => ({ name: 'kasirmu-app', version: pkg.version, rust_version: '1.80', target: 'x86_64' }),
  'version_scoped': () => ({ name: 'kasirmu-app', version: pkg.version, rust_version: '1.80', target: 'x86_64' }),

  // ═══════════════════════════════════════════════════════════════
  // LICENSE
  // ═══════════════════════════════════════════════════════════════

  'list_all_features': () => ({
    features: [
      { key: 'sales', name: 'Sales', description: 'Point of sale transactions', group: 'Core', enabled: true, dependencies: [] },
      { key: 'inventory', name: 'Inventory', description: 'Stock management', group: 'Core', enabled: true, dependencies: ['sales'] },
      { key: 'reporting', name: 'Reporting', description: 'Sales and inventory reports', group: 'Reporting', enabled: false, dependencies: ['sales'] },
      { key: 'staff', name: 'Staff', description: 'Staff management', group: 'Staff', enabled: true, dependencies: [] },
      { key: 'settings', name: 'Settings', description: 'System settings', group: 'Core', enabled: true, dependencies: [] },
    ],
  }),
  'set_feature': () => ({ success: true, features: [], auto_enabled: [] }),
  'set_features_bulk': () => ({ features: [] }),

  'plugin:updater|check': () => null,
  'get_machine_id': () => 'mock-machine-id-001',
  'get_hardware_fingerprint': () => 'hw_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef',
  // ── Device account linking (ADR #54 §2.5 / §2.6) ─────────────────────
  // These three had NO handler at all, so `invoke` fell through to its
  // unknown-command branch and returned `null` (with a console warning nobody
  // reads). The consequence was that the entire account-linking flow was
  // unusable in dev and E2E: measured 2026-09-23, "Continue with Google"
  // resolved null and silently did nothing, and the tablet email path accepted
  // an address, showed the code field, then rejected EVERY code with "That code
  // did not work" — because `link_device_email_consume` never returned
  // `{ tenantId, email, verified }`. A merchant could not link an account at
  // all on a dev preview, which is the flow this whole objective is about.
  //
  // Shapes mirror the Rust structs (`kasirmu-core/src/desktop_link.rs`),
  // `LinkedAccount` at :123 and `VerifiedAccount` at :137, both camelCase on the
  // wire. `terminal` is Option<TerminalCredential> with no
  // skip_serializing_if, so an absent credential is sent as null
  // (generated LinkedAccount_Serialize pins it required-nullable).
  'link_device_google': () => ({
    tenantId: 'tenant-linked-google',
    provider: 'google',
    email: 'merchant@gmail.com',
    terminal: null,
  }),
  'link_device_email_request': () => undefined,
  'link_device_email_consume': () => ({
    tenantId: 'tenant-linked-email',
    email: 'merchant@example.com',
    verified: true,
    terminal: null,
  }),

  // Field-for-field the Rust `PairingSessionStart`
// (struct `PairingSessionStart` in kasirmu-core/src/desktop_link.rs): code, poll_token, expires_at, qr_url.
  // This answered `base_url` + `qr_payload` instead — neither field exists on the
  // real struct, and the `qr_url` both screens read was therefore UNDEFINED.
  // Measured 2026-09-23: the pairing instructions rendered the raw Fluent pattern
  // "…or visit {$url}" to the merchant, on both the activation screen and the
  // provisioning flow, because Fluent reports an unknown variable by echoing the
  // pattern back. The QR still drew, because QRCodeSVG got undefined and encoded
  // the string "undefined" — so the screen looked plausible while the scan target
  // and the printed URL were both wrong.
  // Email account auth — the wizard's email login. Field-for-field the Rust
  // `WebSession` (kasirmu-core/src/desktop_link.rs): one `token`.
  // The code is fixed at 123456 so an E2E run can drive the flow end to end.
  'request_email_login_code': () => undefined,
  'verify_email_login_code': () => ({ token: 'mock-web-session-token' }),
  'login_with_email_password': () => ({ token: 'mock-web-session-token' }),
  'start_device_pairing': () => ({
    code: 'ABCD-1234',
    poll_token: 'mock-poll-token',
    expires_at: new Date(Date.now() + 600_000).toISOString(),
    qr_url: 'https://kasir.mu/pair?code=ABCD-1234',
  }),
  'poll_device_pairing': () => ({
    status: 'pending',
    tenant_id: null,
    email: null,
    terminal: null,
  }),
  // Pause/resume report the SELECTED tier: a paused subscription keeps its
  // tier rather than dropping to a literal, so pausing while on Enterprise
  // does not silently reprice the preview to Plus.
  'pause_subscription_scoped': () => ({
    status: 'paused',
    tierKey: getMockTier(),
    pausedAt: new Date().toISOString(),
    pausedUntil: new Date(Date.now() + 30 * 24 * 60 * 60 * 1000).toISOString(),
  }),
  'resume_subscription_scoped': () => ({
    status: 'active',
    tierKey: getMockTier(),
    pausedAt: null,
    pausedUntil: null,
  }),
  // Every quota and feature field is DERIVED from the one tier table, so the
  // payload can never describe a tier other than the selected one. This block
  // used to hand-write all fifteen fields as Premium's unlimited/true answer,
  // which made every gate below Premium unreachable in a browser.
  'get_subscription_capabilities': () => {
    const caps = getMockTierCaps();
    return {
      tier: getMockTier(),
      status: revokedRequested() ? 'revoked' : 'active',
      state: revokedRequested() ? 'revoked' : 'active',
      // C+D-RES-1: trial state + feature-grant map ride the caps payload.
      // The mock tenant is a paid subscription with no payload overrides -
      // exactly the null/empty-when-absent shape the
      // api-subscription-contract test pins (no invented defaults).
      isTrial: false,
      trialEndsAt: null,
      features: {},
      maxLocations: caps.maxLocations,
      maxPosInstances: caps.maxPosInstances,
      maxWarehouses: caps.maxWarehouses,
      // Per-location KDS cap; null = unlimited. Free/Plus are 0, not null —
      // they cannot run KDS at all, which is a different fact from unlimited.
      maxKdsScreens: caps.maxKdsScreens,
      maxStaffUsers: caps.maxStaffUsers,
      salesHistoryDays: caps.salesHistoryDays,
      supportsQris: caps.supportsQris,
      supportsAnalytics: caps.supportsAnalytics,
      supportsLoyalty: caps.supportsLoyalty,
      supportsDailyDashboard: caps.supportsDailyDashboard,
      supportsCloudSync: caps.supportsCloudSync,
      offlineGraceDays: caps.offlineGraceDays,
      expiresAt: null,
      graceUntil: null,
      isExpired: false,
      locationCount: 1,
      staffCount: 1,
      terminalCount: 1,
      addons: [],
    };
  },

  // Answers from the SAME tier table the caps block reads, so a verdict can
  // never contradict the payload beside it. This used to answer `available:
  // true` for every key unconditionally, which meant the Free/Plus/Pro locked
  // states had no preview at all. An unknown key is still rejected rather than
  // echoed back as available, mirroring the real command's fail-closed
  // AppError::Invalid.
  'explain_feature_availability_scoped': (raw) => {
    const { feature } = (raw as { feature?: string }) ?? {};
    const caps = getMockTierCaps();
    // Each gate reads its own Rust accessor's answer: a boolean predicate, or
    // a quota limit where the gate is a cap rather than a flag. `null` limit
    // means unlimited. Mirrors AvailabilityFeature in
    // crates/kasirmu-core/src/availability.rs.
    const gates: Record<string, { available: boolean; limit: number | null }> = {
      supports_qris: { available: caps.supportsQris, limit: null },
      supports_analytics: { available: caps.supportsAnalytics, limit: null },
      supports_loyalty: { available: caps.supportsLoyalty, limit: null },
      supports_daily_dashboard: { available: caps.supportsDailyDashboard, limit: null },
      supports_cloud_sync: { available: caps.supportsCloudSync, limit: null },
      sales_history_days: { available: true, limit: caps.salesHistoryDays },
      locations: { available: true, limit: caps.maxLocations },
      staff_users: { available: true, limit: caps.maxStaffUsers },
      pos_instances: { available: true, limit: caps.maxPosInstances },
      warehouses: { available: true, limit: caps.maxWarehouses },
    };
    const gate = feature ? gates[feature] : undefined;
    if (!feature || !gate) {
      throw new Error(`unknown feature key ${JSON.stringify(feature)}`);
    }
    return {
      feature,
      available: gate.available,
      // A false-gate is a TIER refusal, matching AvailabilityReason::Tier.
      reason: gate.available ? null : 'tier',
      detail: {
        tier: getMockTier(),
        state: 'active',
        limit: gate.limit,
        usage: null,
        permission: null,
        scopeGranted: null,
        expiresAt: null,
        graceUntil: null,
      },
    };
  },
  'get_enabled_features': () => ({ features: ['sales', 'inventory', 'reporting', 'staff', 'settings'] }),

  // The preset→features fact has exactly ONE owner in core
  // (`crates/kasirmu-core/src/features.rs`, the `FeatureRegistry` preset constructors,
  // read through `preset_feature_keys`). This table is the mock's copy of it, and it is a
  // copy because the browser preview cannot call Rust — the real `get_preset_features`
  // (`crates/kasirmu-bridge/src/setup.rs`) exists precisely so the UI never carries such a
  // table itself. Keys are the kebab-case
  // `feature_key` suffixes, sorted the way `preset_feature_keys` sorts them, so a preview
  // that provisions a terminal pushes the same feature set the backend would.
  //
  // Unreachable here before 2026-09-22: `scripts/verify/verify-ipc-parity.py` failed the whole gate
  // on `get_preset_features` because the UI invoked it and nothing under `ui/src/dev-mock/`
  // answered, so the browser preview rendered the first-run flow's failure path.
  'get_preset_features': (a: unknown) => {
    const { preset } = (a ?? {}) as { preset?: string };
    const keys = MOCK_PRESET_FEATURE_KEYS[preset ?? ''];
    // An unknown slug is an ERROR here, exactly as `BridgeError::Invalid` answers it
    // (the `ok_or_else` in `get_preset_features`, kasirmu-bridge/src/setup.rs). The first-run
    // FLOW degrades to `[]` and provisions anyway (ProvisioningFlow.tsx:282-284); a mock that
    // returned `[]` for a typo would hide the difference between that degradation and a lost
    // preset.
    if (!keys) throw new Error(`unknown store preset: ${preset ?? ''}`);
    return { features: [...keys] };
  },

  // ═══════════════════════════════════════════════════════════════
  // SECURITY / ENCRYPTION
  // ═══════════════════════════════════════════════════════════════

  'get_key_rotation_info_scoped': () => ({
    has_key: true,
    created_at: new Date().toISOString(),
    age_days: 0,
  }),

  // Key rotation is answerable ONLY under its gated name. The unscoped
  // `rotate_encryption_key` command was deleted (it was an ungated write -- see
  // `ui/src/api/security.ts:31` and the three closed cases at
  // `ui/src/__tests__/api-security-contract.test.ts:38-44`), but this file still
// (its `generate_handler!` entry in apps/desktop-tauri/src/lib.rs). Answering the dead name is what kept
  // `rotate_encryption_key_scoped` -- the name the desktop actually registers
  // (`apps/desktop-tauri/src/app_builder.rs:368`). Answering the dead name is what kept
  // the live one working in dev, so the handler moves here instead of being dropped:
  // a mock that fakes success for a command deleted as a bypass is a resurrection
  // hazard, and a mock that goes silent on the surviving gated command is the T5-5
  // failure all over again. No UI code names either yet ("key rotation has no front
  // door, which is the point"), so nothing regresses either way -- the shape chosen
  // here is the one that is true about which command exists.
  'rotate_encryption_key_scoped': () => ({
    key_name: 'oz-pos/encryption-key',
    created_at: new Date().toISOString(),
    key_bytes: 32,
  }),
  'set_brand_primary_colour': () => null,
  'set_brand_logo_path': () => null,
  'set_brand_store_name': () => null,
  'pick_logo_file_scoped': () => null,
  // Tax rates → `handlers/catalog.ts` (phase 2.1).
  'get_document_number_sequence_scoped': getMockDocumentNumberSequence,
  'upsert_document_number_sequence_scoped': upsertMockDocumentNumberSequence,
  'list_document_number_sequences_scoped': listMockDocumentNumberSequences,
  'list_document_number_sequences_for_entity_scoped': listMockDocumentNumberSequencesForEntity,
  'list_fiscal_schemes_scoped': listMockFiscalSchemes,
  'list_scanners': () => [{ id: 'scanner-1' }],
  'list_displays': () => ['display-1', 'display-2'],
  'display_show': () => null,
  'display_clear': () => null,
  'read_scale_weight': () => ({ weight_grams: 150, stable: true }),
  'read_scale_weight_scoped': () => ({ weight_grams: 150, stable: true }),
  'discover_hardware': () => [],
  'start_scanner': () => null,
  'stop_scanner': () => null,

  // ═══════════════════════════════════════════════════════════════
  // DATA MANAGEMENT
  // ═══════════════════════════════════════════════════════════════

  'get_backup_status_scoped': () => ({ last_backup: null, last_backup_size: null }),
  'create_backup_scoped': () => ({ path: '/backups/backup.db', size_bytes: 1024 }),
  // Tablet-only door (apps/mobile-tauri registers it; desktop uses create_backup*).
  'create_backup_to': (args) => {
    const { targetPath } = mockHandlerPayload<{ targetPath?: string }>(args);
    return { path: targetPath ?? '/backups/backup.db', size_bytes: 1024 };
  },
  'export_data': () => ({ path: '/exports/data.kasirpkg', size_bytes: 512, types: ['products'] }),
  'export_data_without_session': () => ({ path: '/exports/data.kasirpkg', size_bytes: 512, types: ['products'] }),
  'import_preview': () => ({ store_name: 'Test Store', app_version: pkg.version, exportedAt: new Date().toISOString(), types: ['products'], product_count: 10, category_count: 2, sale_count: null, customer_count: null, user_count: null, setting_count: null, header_authenticated: true }),
  'import_data': () => ({ productsImported: 10, categoriesImported: 2, salesImported: 0, customersImported: 0, usersImported: 0, settingsImported: 0 }),

  // ═══════════════════════════════════════════════════════════════
  // AUDIT
  // ═══════════════════════════════════════════════════════════════

  'list_audit_log': () => [],
  // Must return the AuditLogPageDto shape ({ items, total, has_more }) — the
  // screen calls setEntries(page.items), so an array return would make items
  // undefined and crash the render on entries.length (flippy E2E: passes only
  // when the loading skeleton is caught before the crash lands).
  'list_audit_log_scoped': () => {
    const items = mockAuditLogRows();
    return { items, total: items.length, has_more: false };
  },
  // The organization security trail: tenant-global authentications, so these
  // entries name no store. Filtering is honored rather than ignored — the
  // screen's outcome chips and search box are wired to the ARGS, and a mock that
  // returns the same list regardless would preview a filter that does nothing
  // while the real command filters server-side. That is the failure this file's
  // own header warns about: a browser preview that passes while the IPC is wrong.
  //
  // Actions are the seven SECURITY_ACTION_* strings the backend emits, so every
  // row here has a catalog label — including logout and impersonate.*, which are
  // why the action catalog grew three entries alongside this screen.
  'list_security_events_scoped': (args: unknown) => {
    const a = mockAuditFilterArgs(args);
    const securitySeed = [
      { id: 'sec-1', user_id: 'admin-1', action: 'login', target_type: 'session', target_id: 'sess-1', details: 'PIN login', outcome: 'success', created_at: new Date(Date.now() - 90000).toISOString() },
      { id: 'sec-2', user_id: 'cashier-1', action: 'login.failed', target_type: 'session', target_id: 'sess-2', details: 'Wrong PIN', outcome: 'failure', created_at: new Date(Date.now() - 120000).toISOString() },
      { id: 'sec-3', user_id: 'admin-1', action: 'impersonate.start', target_type: 'user', target_id: 'cashier-1', details: 'Support session', outcome: 'success', created_at: new Date(Date.now() - 300000).toISOString() },
      { id: 'sec-4', user_id: 'admin-1', action: 'impersonate.stop', target_type: 'user', target_id: 'cashier-1', details: 'Support session ended', outcome: 'success', created_at: new Date(Date.now() - 400000).toISOString() },
      { id: 'sec-5', user_id: 'admin-1', action: 'user.update', target_type: 'user', target_id: 'cashier-1', details: 'Role changed', outcome: 'success', created_at: new Date(Date.now() - 500000).toISOString() },
      { id: 'sec-6', user_id: 'cashier-1', action: 'logout', target_type: 'session', target_id: 'sess-2', details: 'Lock screen', outcome: 'success', created_at: new Date(Date.now() - 600000).toISOString() },
    ];
    const q = (a.query ?? '').toLowerCase();
    const filtered = securitySeed.filter((e) => {
      if (a.outcome && e.outcome !== a.outcome) return false;
      if (!q) return true;
      return (e.action + ' ' + e.user_id + ' ' + (e.target_id ?? '') + ' ' + e.details).toLowerCase().includes(q);
    });
    return { items: filtered, total: filtered.length, has_more: false };
  },
  // AuditReviewStatusDto is { checkpoint: ReviewCheckpointDto | null, unreviewed_count
  // } — the previous handler had that exact shape, so it was never the type mismatch
  // it was recorded as being. What it could not do is answer a review: the checkpoint
  // was hard-coded null and the count hard-coded 0, so the screen's unreviewed badge
  // and its "Mark reviewed" action could not both be previewed. Now it reads the same
  // in-memory state the mark handler writes.
  'get_audit_review_status_scoped': () => {
    const cp = mockAuditReview.checkpoint;
    return {
      checkpoint: cp,
      unreviewed_count: cp ? 0 : mockAuditLogRows().length,
    };
  },
  // Returns the persisted ReviewCheckpointDto, not null: marking a review always
  // produces one. Args arrive camelCase (MarkAuditReviewedArgs is
  // #[serde(rename_all = "camelCase")]) and the response goes back snake_case — the
  // asymmetry is the real command's, so the mock reproduces it rather than tidying
  // it away, and a screen that reads either side wrongly fails in preview too.
  'mark_audit_reviewed_scoped': (args: unknown) => {
    const a = mockHandlerPayload<{
      reviewedThroughCreatedAt?: string;
      reviewedThroughId?: string;
    }>(args);
    const now = new Date().toISOString();
    const cp: MockReviewCheckpoint = {
      id: 'cp-' + now,
      store_id: 'default',
      reviewer_user_id: 'admin-1',
      reviewed_at: now,
      reviewed_through_created_at: a.reviewedThroughCreatedAt ?? now,
      reviewed_through_id: a.reviewedThroughId ?? '',
    };
    mockAuditReview.checkpoint = cp;
    return cp;
  },
  // AuditExportDto, honoring the filters the screen forwards. The real command also
  // writes an `system.export` audit event into the store log; this mock deliberately
  // does not, so a preview's row_count stays stable across exports rather than
  // growing by one each press.
  'export_audit_log_scoped': (args: unknown) => {
    const f = mockAuditFilterArgs(args);
    const rows = mockAuditLogRows().filter((row) => mockAuditMatches(row, f));
    const header = MOCK_AUDIT_CSV_COLUMNS.join(',');
    const body = rows.map((row) =>
      MOCK_AUDIT_CSV_COLUMNS.map((col) => mockCsvField(String(row[col] ?? ''))).join(','),
    );
    const csv =
      '\uFEFF' + header + '\n' + (body.length > 0 ? body.join('\n') + '\n' : '');
    return {
      csv,
      row_count: rows.length,
      generated_at: new Date().toISOString(),
      requested_by: 'admin-1',
    };
  },

  // Security-event export (ruling D61-7 / design D84): the SAME AuditExportDto
  // shape as export_audit_log_scoped, but restricted to the SECURITY_ACTIONS
  // allowlist (audit_security.rs:82-91) and honoring the exact actor plus
  // inclusive-from/exclusive-to date bounds. Date normalization to fixed-width
  // ISO bounds happens at the real IPC layer; comparing the YYYY-MM-DD prefix
  // of created_at mirrors that normalization's observable effect. No
  // security-action rows are seeded, so a fresh preview exports the header
  // only — the shape, not the row census, is what this handler pins. The
  // system.export self-audit row is deliberately not appended (same rationale
  // as the AUD-09 mock above).
  'export_security_events_scoped': (args: unknown) => {
    const f = mockHandlerPayload<{ actor?: string | null; dateFrom?: string | null; dateTo?: string | null }>(args);
    const securityActions = new Set([
      'login', 'login.failed', 'logout', 'user.create', 'user.update',
      'impersonate.start', 'impersonate.stop', 'org.switch',
    ]);
    const rows = mockAuditLogRows().filter((row) => {
      if (!securityActions.has(row.action)) return false;
      if (f.actor && row.user_id !== f.actor) return false;
      const day = row.created_at.slice(0, 10);
      if (f.dateFrom && day < f.dateFrom) return false;
      if (f.dateTo && day >= f.dateTo) return false;
      return true;
    });
    const header = MOCK_AUDIT_CSV_COLUMNS.join(',');
    const body = rows.map((row) =>
      MOCK_AUDIT_CSV_COLUMNS.map((col) => mockCsvField(String(row[col] ?? ''))).join(','),
    );
    const csv =
      '\uFEFF' + header + '\n' + (body.length > 0 ? body.join('\n') + '\n' : '');
    return {
      csv,
      row_count: rows.length,
      generated_at: new Date().toISOString(),
      requested_by: 'admin-1',
    };
  },

  // ═══════════════════════════════════════════════════════════════
  // OFFLINE / SYNC
  // ═══════════════════════════════════════════════════════════════

  'enqueue_offline': () => null,
  'list_pending_offline': () => [],
  'list_all_offline': () => [],
  'pending_offline_count': () => 0,
  'delete_offline_item': () => null,
  'list_remote_failures': () => [],
  'requeue_remote_failure': () => null,
  'offline_queue_status_summary': () => ({ pendingCount: 0, syncedCount: 0, failedCount: 0, conflictCount: 0 }),
  // The offline queue's scoped spellings. `applyScopedAliases` mirrors only
  // base handlers that exist, and the UI (OfflineQueueScreen.tsx:11-19 through
  // api/offline.ts) calls the `_scoped` names — without these the browser
  // dev-mock warns "Unhandled command" and resolves null, so the screen sees a
  // null queue and the Settings offline-retry gate treats the count as 0.
  // Same shapes as their unscoped siblings above.
  'list_all_offline_scoped': () => [],
  'pending_offline_count_scoped': () => 0,
  'delete_offline_item_scoped': () => null,
  'offline_queue_status_summary_scoped': () => ({ pendingCount: 0, syncedCount: 0, failedCount: 0, conflictCount: 0, lastSyncedAt: null, oldestPendingAt: null }),
  // The sync-plan probe (DEV-MOCK-OFFLINE-REMOTE-SCOPED-NULL-01, round 10).
  // `list_remote_failures_scoped` and
  // `requeue_remote_failure_scoped` already live in handlers/sync.ts next to
  // `list_sync_conflicts_scoped` — registering them here too trips the
  // "exactly ONE registration site" pin. Only `get_sync_plan_scoped` was missing:
  // useDataSyncDraft.ts:173 calls it, so with no handler the mock warned and
  // resolved null and the sync plan screen showed `null` instead of a plan shape.
  'get_sync_plan_scoped': () => ({ ok: true, plan: 'free', status: 'ok' }),
  'get_deployment_info': (_args) => {
    // Mirrors the real command (category 2 unscoped, gated on settings:read):
    // returns the running build version. The mock cannot read CARGO_PKG_VERSION
    // at runtime, so it mirrors ui/package.json (the single source the real
    // build is bumped from, per the `version` command contract in this file's
    // header) to stay in lockstep with the shipped app.
    return { app_version: pkg.version };
  },

  // ═══════════════════════════════════════════════════════════════
  // ANDROID IN-APP UPDATER
  // ═══════════════════════════════════════════════════════════════

  // camelCase, because the Rust command serialises these structs with
  // #[serde(rename_all = "camelCase")] (apps/mobile-tauri/src/commands/updater.rs).
  // The mock answered snake_case, which is much of why the mismatch survived:
  // the dev-mock agreed with the bug instead of with the shell, so nothing in a
  // browser could see that the real tablet card reads undefined for every field
  // and reports "up to date" while an update is published.
  'check_app_update': (_args) => ({
    updateAvailable: false,
    currentVersion: pkg.version,
    latestVersion: pkg.version,
    releaseDate: null,
    releaseNotes: '### Updates\nNo update available in mock mode.',
    downloadUrl: null,
    sha256: null,
    fileSizeBytes: null,
    // The same key detect_device_abi() reports, not 'arm64-v8a': the card
    // interpolates this into the downloaded filename, and the Rust contract
    // test asserts the value comes from that fixed set.
    abiMatched: 'android-arm64-v8a',
    minSupportedVersion: null,
    // Always false here: the mock reports its own version as both current and
    // latest, so a floor it invents would print a forced-update banner over a
    // tablet that is by construction current.
    belowMinSupported: false,
    // The mock is current by construction, so no release is missing a build
    // for it. Pinned in the DTO-conformance test like every other key.
    releaseWithoutAsset: false,
  }),

  'start_apk_download': (_args) => '/mock/cache/updates/kasirmu-mock.apk',

  'prepare_and_launch_update': (_args) => ({
    ready: true,
    backupPath: '/mock/cache/backups/pre_update_mock.db',
    apkPath: '/mock/cache/updates/kasirmu-mock.apk',
    previousVersion: pkg.version,
  }),

  'notify_memory_pressure': (_args) => null,

  // DEV-MOCK-GATEWAY-STATUS-NULL-01 (round 11). `useGatewayStatus` polls
  // `gateway_status` every 60 s and does `list.find(g => g.name.includes('stripe'))`
  // to light the StatusBar pill; with no handler the mock warned and resolved null,
  // `find` threw inside the hook's catch, and the pill could never light in the
  // browser. Mirror the Rust door's shape (bridge settings.rs `gateway_status`:
  // one entry per gateway, booleans only, credentials never cross the wire) with
  // every gateway unconfigured — a browser mock holds no keys.
  'gateway_status': () => [
    { name: 'Stripe', configured: false, online: false },
    { name: 'Square', configured: false, online: false },
    { name: 'QRIS (Midtrans)', configured: false, online: false },
  ],

  // DEV-MOCK-LOCAL-API-NULL-01 (round 13). Settings → Local API calls six
  // `local_api_*_scoped` commands (ui/src/api/localApi.ts). The mock had none of
  // them (no unscoped base exists either, so the alias rule could not mirror
  // one): every call warned "Unhandled command" and resolved null, so the panel
  // rendered "stopped" forever and every toggle/port/store/rotate/mint landed
  // in its catch. Mirror the Rust door's lifecycle (commands/local_api.rs):
  // camelCase status (LocalApiStatus), snake_case token (TokenResponse), default
  // port 3099, port range 1024..=65535, and an unknown store rejected exactly as
  // `store_exists` rejects it. State is module-scoped so the preview survives a
  // remount for the page's lifetime.
  ...localApiHandlers,

  // LAN peer pin enrolment (Settings -> Devices & Connectivity): desktop-only
  // doors; the browser mock holds no listener, so the pending list is empty
  // and approve/reject answer the same empty list the Rust doors return.
  'list_pending_lan_peers_scoped': () => [],
  'approve_lan_peer_scoped': () => [],
  'reject_lan_peer_scoped': () => [],

  // Payment gateway configurations (Settings → Restaurant payments).
  ...paymentGatewayHandlers,

  // Restore tab (Settings → Data Management → Restore).
  ...restoreHandlers,
};

export { MOCK_ROLE_PERMISSIONS, mockHandlerPayload };
