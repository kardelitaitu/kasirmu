/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
// ── Dev-mock scoped-name aliasing ─────────────────────────────────
//
// The ADR #7 migration moved the api layer to the `_scoped` spelling of commands
// while the dev-mock kept registering the unscoped names. The mock had a curated
// SCOPED_ALIASES list — 34 pairs, not the 7 visible at the top of it, a count an
// earlier draft of this comment got wrong by reading only the first block — rather
// than a rule, so every scoped command outside that list fell through to
// `return null` with a console.warn. The list is now deleted in favour of the rule.
//
// That is the exact defect invokeCoverage.ts documents for hand-written mock chains
// (R36-02): the component swallows the null, the test still passes, and the
// assertion is quietly about the failure state instead of the data path. Measured on
// the tree, 217 calls across 4 commands were landing there -- including
// get_hardware_settings_scoped, which the terminal-hardware hook began calling in
// 1fbcc8a0, so ~78 test invocations were exercising the catch-and-default branch
// while the tests read as if the DTO had loaded.
//
// These pin the general policy, not just the four names that happened to be caught.

import { readFileSync, readdirSync } from 'node:fs';
import { join, normalize } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { invoke } from '@/dev-mock/tauri-api';
import { handlers } from '@/dev-mock/core/mockDispatcher';
import { resetMockTier, setMockTier } from '@/dev-mock/core/mockTier';

// The four that were observed unhandled on the current tree, split by what their
// BASE handler answers. The rule guarantees only that a handler is found, so names
// whose base legitimately returns null cannot be graded on data.
const OBSERVED_WITH_DATA = [
  'get_hardware_settings_scoped',
  'list_displays_scoped',
  'offline_queue_status_summary_scoped',
];

// Base is `get_setting` (registered nowhere else; the rule mirrors it). The mock now
// answers null for every key, which is what production sends for an unset one —
// crates/kasirmu-bridge/src/settings.rs:438-446, typed `string | null` in the client at
// ui/src/api/settings.ts:208-213 and :263. Asserting data here would grade that
// stub, not the alias rule — same reasoning as UNLISTED_CONTROL and FORMERLY_CURATED.
const OBSERVED_MAY_BE_NULL = ['get_setting_scoped'];

// A pair outside the curated SCOPED_ALIASES list whose base IS registered, so passing
// it proves the fix is a rule rather than more hand-added entries. If a future change
// reverts to a curated list, this is the case that fails. One earlier draft of this
// control was wrong: get_brand_settings_scoped
// is registered directly -- it passed against the broken code and proved nothing.
// 115 such gaps exist on the current tree; this asserts one.
// (Was check_license_status_scoped until gate-debt batch 2 deleted the
// unscoped base and the mock handler took the scoped name directly.)
const UNLISTED_CONTROL = 'get_machine_id_scoped';

// Every pair the curated SCOPED_ALIASES list used to hold, transcribed before it was
// deleted. These are the regression net for that deletion: they passed via the list
// before, and must pass via the general rule after. All are of the form
// (X_scoped, X) with X registered -- verified, not assumed -- which is what lets the
// rule subsume them. Two of them (set_settings_scoped, update_kds_order_items_scoped)
// also carry a direct stub, so they additionally pin that the rule does not clobber an
// explicit handler: the curated loop ran before the stubs and the stub overwrote it,
// while the rule runs last and skips them. Same end state, different path.
// (The seven store-profile pairs were removed with the commands themselves when the
// Store → Location alias family retired — todo-global-saas-1.md slice 1c/1d.)
const FORMERLY_CURATED = [
  'get_daily_revenue_scoped', 'get_weekly_revenue_scoped', 'get_monthly_revenue_scoped',
  'get_top_products_scoped', 'get_category_popularity_scoped', 'get_category_popularity_trend_scoped',
  'get_category_forecast_scoped', 'get_hourly_heatmap_scoped', 'get_category_breakdown_scoped',
  'get_menu_engineering_scoped', 'build_custom_report_scoped', 'get_low_stock_alerts_scoped',
  'create_stock_count_scoped', 'get_stock_count_scoped', 'list_stock_counts_scoped',
  'get_count_lines_scoped', 'add_count_line_scoped', 'update_count_line_scoped',
  'remove_count_line_scoped', 'complete_stock_count_scoped', 'update_stock_count_status_scoped',
  'create_category_scoped', 'update_category_scoped', 'delete_category_scoped',
  'create_customer_scoped', 'update_customer_scoped', 'delete_customer_scoped',
];

// DEV-MOCK-OFFLINE-SCOPED-NULL-01 (round 9, 2026-12-24). The offline queue's
// `_scoped` commands are what the UI calls (api/offline.ts through
// OfflineQueueScreen.tsx and UpdateSettingsCard's offline gate), and the base
// handlers for them live in system.ts/sync.ts — so the alias rule had nothing to
// mirror and the browser dev-mock answered each with a warn plus null. The
// offline queue screen then rendered a null queue and the Settings retry gate
// treated the pending count as 0. Each name now has an explicit `_scoped` handler
// with the same shape as its base; these pins fail (warn + null) against the
// pre-fix tree.
const OFFLINE_SCOPED = [
  'list_all_offline_scoped',
  'pending_offline_count_scoped',
  'delete_offline_item_scoped',
  'offline_queue_status_summary_scoped',
  'retry_offline_sync_scoped',
];

// DEV-MOCK-OFFLINE-REMOTE-SCOPED-NULL-01 (round 10, 2026-12-24). The rest of the
// offline screen's command set: `list_remote_failures_scoped` and
// `requeue_remote_failure_scoped` already lived in handlers/sync.ts, but the
// sync-plan probe (useDataSyncDraft.ts:173) fell through to warn + null. One pin
// now covers it; the other two names stay in the list to document the command set.
const OFFLINE_REMOTE_SCOPED = [
  'list_remote_failures_scoped',
  'requeue_remote_failure_scoped',
  'get_sync_plan_scoped',
];

// DEV-MOCK-GATEWAY-STATUS-NULL-01 (round 11, 2026-12-24). `getGatewayStatus`
// (api/gateway.ts -> loggedInvoke('gateway_status')) feeds `useGatewayStatus`,
// which polls every 60 s and finds the Stripe entry in the returned list to
// light the StatusBar pill (StatusBar.tsx renders the segment only when
// configured). The dev-mock had no handler: the mock warned "Unhandled command"
// and resolved null, `list.find` threw inside the hook's catch, the previous
// reading was kept, and the browser StatusBar pill could never light even with
// a key configured. The Rust door (bridge settings.rs `gateway_status`) returns
// one GatewayStatusEntry per gateway: name/configured/online booleans only.
const GATEWAY_STATUS_CMDS = ['gateway_status'];

// DEV-MOCK-CUSTOMER-SCOPED-NULL-01 (round 12, 2026-12-24). The customer
// management screen (CustomerManagementScreen.tsx:385,391,423 through
// api/customers.ts) calls the `_scoped` customer commands. The dev-mock has
// handlers for the unscoped base names only (crm.ts), and the alias rule mirrors
// only a base handler that exists — so each scoped call warned "Unhandled
// command" and resolved null. The screen then showed success while the mock's
// customer list never changed: the preview promised a create/edit/delete the
// browser would not remember. The scoped handlers must mirror their base
// siblings' semantics (not just "a handler exists"), so these pins assert the
// list changes too.
const CUSTOMER_SCOPED = [
  'create_customer_scoped',
  'update_customer_scoped',
  'delete_customer_scoped',
];

// DEV-MOCK-LOCAL-API-NULL-01 (round 13, 2026-12-24). Settings → Local API
// (LocalApiSection.tsx through api/localApi.ts) calls six `local_api_*_scoped`
// commands, and the dev-mock had no handler for any of them (no unscoped base
// exists either, so the alias rule could not mirror one). Each call warned
// "Unhandled command" and resolved null: the panel rendered the "stopped" state
// forever, every toggle/port/store/rotate/mint landed in its catch and toasted a
// failure, and the screen could never show a running server or a minted token.
// The pins below mirror the Rust door's lifecycle (commands/local_api.rs): status
// shapes use camelCase on the wire (`baseUrl`, `storeId`), the token DTO is
// snake_case (`expires_at`, `token_id`), and only an enabled server is running.
// The Local API family (ui/src/api/localApi.ts, LocalApiSection.tsx). Two of the
// six take a required scalar the Rust command demands (enabled / port / storeId /
// label); `local_api_set_port_scoped` throws on a bare call exactly as the Rust
// door does, so the presence pin hands each command a valid payload.
// Payment gateway configurations (ui/src/api/payment-gateways.ts,
// RestaurantPaymentsScreen.tsx:503-531). Four scoped commands with no base
// names anywhere in the mock — the alias rule could not mirror them, so each
// warned "Unhandled command" and resolved null; the screen's get calls are
// `.catch(() => { setLoadFailed(true); return null; })`, so the preview opened
// in its load-failed state instead of a clean form.
const PAYMENT_GATEWAY_CMDS: Array<[string, Record<string, unknown>]> = [
  ['get_payment_gateway_config_scoped', { gatewayName: 'midtrans' }],
  ['list_payment_gateways_scoped', {}],
  ['set_payment_gateway_config_scoped', { args: { gatewayName: 'midtrans', isActive: false, configJson: '{}' } }],
  ['delete_payment_gateway_scoped', { gatewayName: 'midtrans' }],
];

const LOCAL_API_CMDS: Array<[string, Record<string, unknown>]> = [
  ['local_api_status_scoped', {}],
  ['local_api_set_enabled_scoped', { enabled: false }],
  ['local_api_set_port_scoped', { port: 3099 }],
  ['local_api_set_store_scoped', { storeId: 'store-1' }],
  ['local_api_rotate_secret_scoped', {}],
  ['local_api_mint_token_scoped', { label: 'preview' }],
  ['local_api_create_key_scoped', { name: 'preview', storeId: 'store-1', preset: 'audit', permissions: null, neverExpires: false }],
  ['local_api_list_keys_scoped', { storeId: 'store-1' }],
  ['local_api_revoke_key_scoped', { keyId: 'mock-key-1' }],
  ['local_api_revoke_all_keys_scoped', { storeId: 'store-1' }],
  ['local_api_create_webhook_scoped', { storeId: 'store-1', name: 'preview', url: 'https://example.com/hook', destinationClass: 'public_https', eventTypes: ['ping'] }],
  ['local_api_list_webhooks_scoped', { storeId: 'store-1' }],
  ['local_api_update_webhook_scoped', { endpointId: 'mock-webhook-1', name: 'preview', url: 'https://example.com/hook', destinationClass: 'public_https', eventTypes: ['ping'] }],
  ['local_api_ping_webhook_scoped', { endpointId: 'mock-webhook-1' }],
  ['local_api_rotate_webhook_secret_scoped', { endpointId: 'mock-webhook-1' }],
  ['local_api_set_webhook_active_scoped', { endpointId: 'mock-webhook-1', active: false, pauseReason: null }],
  ['local_api_delete_webhook_scoped', { endpointId: 'mock-webhook-1' }],
  ['local_api_list_webhook_deliveries_scoped', { storeId: 'store-1', endpointId: null, limit: 50 }],
  // requeue is pinned by the lifecycle test below: a bare presence
  // call correctly refuses (only dead letters requeue).
];

// DEV-MOCK-BRAND-SET-SCOPED-NULL-01 (round 15, 2026-12-24). The brand
// write commands (`set_brand_primary_colour_scoped`, `set_brand_logo_path_scoped`,
// `set_brand_store_name_scoped`, called from AppearanceSettings.tsx and
// useSettingsSave.ts through api/branding.ts) had no dev-mock handler and no
// unscoped base for applyScopedAliases to mirror — every call warned "Unhandled
// command" and resolved null. The screen treated the falsy/null return as a
// successful save and toasted success, and the generic `get_brand_settings_scoped`
// stub kept answering the OLD constants on the next load: the preview showed the
// operator a brand change that never took effect.
const BRAND_WRITE_CMDS: Array<[string, Record<string, unknown>]> = [
  ['set_brand_primary_colour_scoped', { colour: '#147EFB' }],
  ['set_brand_logo_path_scoped', { path: '' }],
  ['set_brand_store_name_scoped', { name: 'Toko Aisyah' }],
];

// DEV-MOCK-PG-SYNC-NULL-01 (round 16, 2026-12-24). The five PostgreSQL-sync
// `_scoped` commands (`pg_sync_status_scoped`, `pg_sync_start_scoped`,
// `pg_sync_stop_scoped`, `get_pg_sync_settings_scoped`,
// `update_pg_sync_settings_scoped`; ui/src/api/offline.ts:223-240) had no
// `_scoped` handler and no unscoped base for applyScopedAliases to mirror. Every
// call warned "Unhandled command" and resolved null: SettingsPage.tsx:196 reads
// `pg_sync_status_scoped` for the nav's dead-letter badge and only the unscoped
// `pg_sync_status` stub existed, whose shape also lacks the camelCase
// `deadLetterCount` the client DTO reads. The status DTO below mirrors
// PgDaemonStatus (platform/sync/src/pg_daemon.rs, serde camelCase).
const PG_SYNC_CMDS: Array<[string, Record<string, unknown>]> = [
  ['get_pg_sync_settings_scoped', {}],
  ['update_pg_sync_settings_scoped', { args: { enabled: false } }],
  ['pg_sync_status_scoped', {}],
  ['pg_sync_start_scoped', {}],
  ['pg_sync_stop_scoped', {}],
];

// DEV-MOCK-STOCK-COUNT-NULL-01 (round 18, 2026-12-24). The physical-count workflow
// (ui/src/api/inventoryCounts.ts) is driven entirely by `_scoped` commands that had
// no dev-mock handler. The count commands now share module state and enforce the
// editable-status guards like the Rust store, so the presence pins hand each one a
// count/line that exists (create -> line -> counted -> complete).
const STOCK_COUNT_SCOPED = [
  'create_stock_count_scoped',
  'get_stock_count_scoped',
  'list_stock_counts_scoped',
  'get_count_lines_scoped',
  'add_count_line_scoped',
  'update_count_line_scoped',
  'remove_count_line_scoped',
  'complete_stock_count_scoped',
  'update_stock_count_status_scoped',
];

// DEV-MOCK-REPORTS-SCOPED-NULL-01 (round 19, 2026-12-24). The dashboard and the
// sales report charts (analytics-data.ts:647,821, SalesReportScreen.tsx:185,261,
// DashboardScreen.tsx:219,224 through api/reports.ts:169-193) read revenue through
// `get_daily_revenue_scoped`, `get_weekly_revenue_scoped` and
// `get_monthly_revenue_scoped`. analytics.ts registers the BASE names only
// (`get_daily_revenue` :111, `get_weekly_revenue` :121, `get_monthly_revenue` :143)
// and the alias rule mirrors only a base that exists — the scoped twins were never
// created, so each call warned "Unhandled command" and resolved null: no revenue
// chart could draw in the browser preview. The scoped rows must carry the full
// REP-04 revenue shape (cogs, profit, margin, refund, net), not just the base's
// date/total/sale_count stub.
const REVENUE_REPORT_SCOPED = [
  'get_daily_revenue_scoped',
  'get_weekly_revenue_scoped',
  'get_monthly_revenue_scoped',
];

// DEV-MOCK-PREVIEW-LINES-NULL-01 (round 20, 2026-12-24). The payment modal
// (PaymentModal.tsx:800) previews the promoted payable from raw cart lines through
// `preview_promoted_total_from_lines_scoped` on every cart/promo change. The
// dev-mock has neither a handler nor a base of that name, so the alias rule cannot
// mirror it: the call warns "Unhandled command", resolves null, and the modal's
// `.catch` falls back to the un-promoted total — the promotion preview row and the
// discounted Total Due never appear in the browser preview. The result is camelCase
// (PreviewPromotedTotalResult), unlike the snake_case list rows.
const PREVIEW_LINES_CMD: [string, Record<string, unknown>] = [
  'preview_promoted_total_from_lines_scoped',
  {
    args: {
      lines: [{ sku: 'LATTE', qty: 2, unitPriceMinor: 20000, unitPriceCurrency: 'IDR' }],
      discountPercent: 0,
      promotionIds: ['promo-2'],
      tipMinor: 1000,
      serviceChargeMinor: 0,
    },
  },
];

// The three product-image commands (EditProductModal.tsx:72,114,144 via
// api/products.ts:250-275). No base exists either; in the preview the list call
// warns and resolves null, the modal's `asArray(null)` hides that as "no images",
// and Set/Clear warn and resolve null — a save that never happened.
const PRODUCT_IMAGE_CMDS: Array<[string, Record<string, unknown>]> = [
  ['products_list_images_scoped', { productId: 'P-001' }],
  ['products_set_image_scoped', { productId: 'P-001', slot: 1, sourcePath: '/tmp/logo.png' }],
  ['products_clear_image_scoped', { productId: 'P-001', slot: 1 }],
];

// DEV-MOCK-RESTORE-NULL-01 (round 21, 2026-12-24). Settings → Data Management →
// Restore (useRestore.ts:156-181, DataManagementScreen.tsx:201) reads
// `list_restore_candidates` and `restore_status` through api/data.ts:440-459, and
// submits through `restore_prepare`. None of the three had a dev-mock handler or a
// base, so `Promise.allSettled` recorded two rejections (the mock resolves null,
// not rejects — but useRestore treats a fulfilled null as `value.candidates` →
// TypeError, and the mock's null for restore_status became `status = null`), so
// the Restore tab could never list a generation or show a pending request.
// Verdict wire names (crates/kasirmu-bridge/src/data/restore.rs:81-84):
// Acceptable, OlderButAcceptable, NewerThanThisBuild, Corrupt.
const RESTORE_READ_CMDS = ['list_restore_candidates', 'restore_status'];

// The pins run in file order; the line/status ones need a real count (and for the
// count guard a draft one), so the workflow case below leaves `count-1` and a line.
async function stockCountPinArgs(cmd: string): Promise<Record<string, unknown>> {
  if (cmd === 'create_stock_count_scoped') {
    return { args: { countType: 'full', notes: '' } };
  }
  const needsEditable =
    cmd === 'add_count_line_scoped' ||
    cmd === 'update_count_line_scoped' ||
    cmd === 'remove_count_line_scoped' ||
    cmd === 'complete_stock_count_scoped' ||
    cmd === 'update_stock_count_status_scoped';
  if (needsEditable) {
    // The workflow case earlier completed count-1, so make a fresh draft count and
    // (for the line commands) a line inside it.
    const created = await invoke<{ id: string }>('create_stock_count_scoped', {
      sessionToken: 'tok',
      args: { countType: 'full', notes: '' },
    });
    const line = await invoke<{ id: string }>('add_count_line_scoped', {
      sessionToken: 'tok',
      args: { countId: created.id, sku: 'PIN', productName: 'Pin', expectedQty: 1 },
    });
    if (cmd === 'update_stock_count_status_scoped') {
      return { id: created.id, status: 'in_progress' };
    }
    if (cmd === 'complete_stock_count_scoped') {
      return { args: { countId: created.id } };
    }
    return { args: { lineId: line.id, countId: created.id, sku: 'PIN', productName: 'Pin', expectedQty: 1, countedQty: 1, notes: '' } };
  }
  if (cmd === 'get_stock_count_scoped' || cmd === 'get_count_lines_scoped') {
    return { id: 'count-1', args: { countId: 'count-1' } };
  }
  return {};
}

async function resolvesToData(cmd: string, args: Record<string, unknown> = {}) {
  const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
  const log = vi.spyOn(console, 'log').mockImplementation(() => {});
  try {
    const value = await invoke(cmd, { sessionToken: 'preview-token', ...args });
    const unhandled = warn.mock.calls.some((c) =>
      String(c[0] ?? '').includes('Unhandled command'));
    return { value, unhandled };
  } finally {
    warn.mockRestore();
    log.mockRestore();
  }
}

describe('dev-mock scoped command aliasing', () => {
  it.each(OBSERVED_WITH_DATA)('%s is answered from its unscoped twin, not null', async (cmd) => {
    const { value, unhandled } = await resolvesToData(cmd);
    // The warn is the load-bearing assertion: a handler that legitimately returns null
    // would pass `value !== null` by accident of nothing else.
    expect(unhandled).toBe(false);
    expect(value).not.toBeNull();
  });

  it.each(OBSERVED_MAY_BE_NULL)('%s is answered from its unscoped twin; the value may be null', async (cmd) => {
    // Alias rule only: a handler was found for the scoped name. This base answers null
    // on purpose, so requiring data here would test the stub, not the rule.
    const { unhandled } = await resolvesToData(cmd);
    expect(unhandled).toBe(false);
  });

  it('aliases any scoped name whose base is registered, not just a curated list', async () => {
    // Asserts only that a handler was found: the policy guarantees aliasing, not that
    // every base returns non-null. Requiring data here would test the base's stub, not
    // the rule.
    const { unhandled } = await resolvesToData(UNLISTED_CONTROL);
    expect(unhandled).toBe(false);
  });

  it('still warns for a scoped command with no twin anywhere', async () => {
    // The rule must not become "answer everything": a genuinely unknown command has to
    // stay loud, which is the whole point of the dev-mock's warn.
    const { unhandled } = await resolvesToData('this_command_does_not_exist_scoped');
    expect(unhandled).toBe(true);
  });

  it.each(REVENUE_REPORT_SCOPED)('revenue report %s resolves a full REP-04 revenue row', async (cmd) => {
    const value = await invoke<Record<string, unknown>[]>(cmd, {
      sessionToken: 'tok',
      startDate: '2026-01-01',
      endDate: '2026-01-07',
    });
    expect(Array.isArray(value)).toBe(true);
    expect(value.length).toBeGreaterThan(0);
    for (const row of value) {
      for (const key of [
        'total_minor',
        'currency',
        'sale_count',
        'cogs_minor',
        'gross_profit_minor',
        'gross_margin_percent',
        'refund_minor',
        'net_revenue_minor',
      ]) {
        expect(row[key]).toBeDefined();
      }
    }
  });

  it('promoted-total preview resolves the discounted total and discount lines', async () => {
    const value = await invoke<{
      baseTotalMinor: number;
      totalMinor: number;
      discounts: { promotionId: string; discountMinor: number; description: string }[];
    }>(PREVIEW_LINES_CMD[0], { sessionToken: 'tok', ...PREVIEW_LINES_CMD[1] });
    expect(value).not.toBeNull();
    expect(typeof value.baseTotalMinor).toBe('number');
    expect(typeof value.totalMinor).toBe('number');
    expect(Array.isArray(value.discounts)).toBe(true);
    // 2 × 20,000 = 40,000 base, promo-2 is 15% → 6,000 off, tip 1,000 added.
    expect(value.baseTotalMinor).toBe(40000);
    expect(value.discounts[0]?.discountMinor).toBe(6000);
    expect(value.totalMinor).toBe(40000 - 6000 + 1000);
  });

  it('patch preview with no promotions leaves the total at the base', async () => {
    const value = await invoke<{ totalMinor: number; discounts: unknown[] }>(
      'preview_promoted_total_from_lines_scoped',
      { sessionToken: 'tok', args: { lines: [{ sku: 'LATTE', qty: 1, unitPriceMinor: 20000, unitPriceCurrency: 'IDR' }], discountPercent: 0, promotionIds: [], tipMinor: 0, serviceChargeMinor: 0 } },
    );
    expect(value).not.toBeNull();
    expect(value.totalMinor).toBe(20000);
    expect(value.discounts).toEqual([]);
  });

  it.each(PRODUCT_IMAGE_CMDS)('product image %s has an explicit handler, not a fall-through null', async (cmd, args) => {
    const { unhandled } = await resolvesToData(cmd, args);
    expect(unhandled).toBe(false);
  });

  it('product image set/list/clear round-trips through the slot state', async () => {
    const hash = await invoke<string>('products_set_image_scoped', { sessionToken: 'tok', productId: 'P-IMG', slot: 1, sourcePath: '/tmp/a.png' });
    expect(typeof hash).toBe('string');
    expect(hash.length).toBeGreaterThan(0);
    const listed = await invoke<{ slot: number; hash: string; position: number }[]>('products_list_images_scoped', { sessionToken: 'tok', productId: 'P-IMG' });
    expect(listed).toEqual([{ slot: 1, hash, position: 0 }]);
    await invoke('products_clear_image_scoped', { sessionToken: 'tok', productId: 'P-IMG', slot: 1 });
    const after = await invoke<{ slot: number; hash: string; position: number }[]>('products_list_images_scoped', { sessionToken: 'tok', productId: 'P-IMG' });
    expect(after).toEqual([]);
  });

  it.each(RESTORE_READ_CMDS)('restore read %s answers the declared DTO shape', async (cmd) => {
    const { unhandled } = await resolvesToData(cmd);
    expect(unhandled).toBe(false);
    if (cmd === 'list_restore_candidates') {
      const value = await invoke<{
        candidates: Record<string, unknown>[];
        generations_examined: number;
      }>(cmd, { sessionToken: 'tok' });
      expect(value).not.toBeNull();
      expect(Array.isArray(value.candidates)).toBe(true);
      expect(typeof value.generations_examined).toBe('number');
      for (const c of value.candidates) {
        for (const key of [
          'generation',
          'path',
          'size_bytes',
          'modified',
          'verdict',
          'restorable',
          'reason',
          'candidate_schema',
          'build_schema',
        ]) {
          expect(key in c).toBe(true);
        }
        expect(['Acceptable', 'OlderButAcceptable', 'NewerThanThisBuild', 'Corrupt']).toContain(
          c['verdict'],
        );
      }
    } else {
      const value = await invoke<{
        pending: boolean;
        candidate_path: string | null;
        requested_at: string | null;
        verdict: string | null;
        error: string | null;
      }>(cmd, { sessionToken: 'tok' });
      expect(value).not.toBeNull();
      expect(typeof value.pending).toBe('boolean');
      expect('candidate_path' in value).toBe(true);
      expect('requested_at' in value).toBe(true);
      expect('verdict' in value).toBe(true);
      expect('error' in value).toBe(true);
    }
  });

  it('restore_prepare writes a pending request that restore_status reports', async () => {
    const { unhandled } = await resolvesToData('restore_prepare', {
      args: { candidate_path: '/data/kasirmu.backup.db', confirm_store_name: 'Kasir Demo' },
    });
    expect(unhandled).toBe(false);
    const prepared = await invoke<{
      candidate_path: string;
      request_path: string;
      requested_at: string;
      verdict: string;
      candidate_schema: string | null;
    }>('restore_prepare', {
      sessionToken: 'tok',
      args: { candidate_path: '/data/kasirmu.backup.db', confirm_store_name: 'Kasir Demo' },
    });
    expect(prepared).not.toBeNull();
    expect(prepared.candidate_path).toBe('/data/kasirmu.backup.db');
    expect(typeof prepared.request_path).toBe('string');
    expect(typeof prepared.requested_at).toBe('string');
    expect(prepared.verdict).toBe('Acceptable');
    const status = await invoke<{
      pending: boolean;
      candidate_path: string | null;
      requested_at: string | null;
      verdict: string | null;
      error: string | null;
    }>('restore_status', { sessionToken: 'tok' });
    expect(status.pending).toBe(true);
    expect(status.candidate_path).toBe('/data/kasirmu.backup.db');
    expect(status.verdict).toBe('Acceptable');
  });

  it('restore_prepare refuses an unknown candidate and a wrong store name', async () => {
    await expect(
      invoke('restore_prepare', {
        sessionToken: 'tok',
        args: { candidate_path: '/nope/none.db', confirm_store_name: 'Kasir Demo' },
      }),
    ).rejects.toThrow(/unknown restore candidate/i);
    await expect(
      invoke('restore_prepare', {
        sessionToken: 'tok',
        args: { candidate_path: '/data/kasirmu.backup.db', confirm_store_name: 'Wrong Store' },
      }),
    ).rejects.toThrow(/does not match/i);
  });

  it('create_backup_to (tablet) answers the BackupResult shape', async () => {
    const value = await invoke<{ path: string; size_bytes: number }>('create_backup_to', {
      sessionToken: 'tok',
      targetPath: '/sdcard/Download/kasirmu-backup.db',
    });
    expect(value).not.toBeNull();
    expect(value.path).toBe('/sdcard/Download/kasirmu-backup.db');
    expect(typeof value.size_bytes).toBe('number');
  });

  it.each(FORMERLY_CURATED.filter((c) => !STOCK_COUNT_SCOPED.includes(c as never)))(
    'general rule covers formerly-curated %s',
    async (cmd) => {
      // Only "a handler was found" is asserted. Several of these bases legitimately
      // return null -- 'get_stock_count' and 'delete_category' are literally
      // `() => null` in the mock -- so asserting data would conflate "aliased" with
      // "returns something", and the rule guarantees only the first. That mistake made
      // six of these thirty-four fail on the first run, against unmodified code.
      //
      // STOCK_COUNT_SCOPED is excluded because its stock-count commands now have real
      // handlers that validate (as the Rust store does): a bare `{sessionToken}` call
      // throws `stock count not found` for the line/status commands, which is not an
      // unhandled-command warn. Their presence is pinned by the explicit it.each below.
      const { unhandled } = await resolvesToData(cmd);
      expect(unhandled).toBe(false);
    },
  );

  it.each(OFFLINE_SCOPED)('offline %s has an explicit handler, not a fall-through null', async (cmd) => {
    // Warn is the load-bearing assertion: the pre-fix tree warned "Unhandled command"
    // and returned null, which a `value !== null` assertion alone would also have
    // caught — but the warn pins the mechanism (no handler found) rather than the value.
    const { unhandled } = await resolvesToData(cmd);
    expect(unhandled).toBe(false);
  });

  it.each(OFFLINE_REMOTE_SCOPED)(
    'offline/remote %s has an explicit handler, not a fall-through null',
    async (cmd) => {
      const { unhandled } = await resolvesToData(cmd);
      expect(unhandled).toBe(false);
    },
  );

  it.each(GATEWAY_STATUS_CMDS)('gateway %s resolves to a gateway list the hook can find Stripe in', async (cmd) => {
    const { unhandled, value } = await resolvesToData(cmd);
    expect(unhandled).toBe(false);
    // The hook (useGatewayStatus.ts) does `list.find(g => g.name.toLowerCase().includes('stripe'))`
    // — a null list throws there and leaves the pill unlit. The Rust door returns three
    // entries (Stripe, Square, QRIS (Midtrans)); the mock mirrors the shape with every
    // gateway unconfigured (no credentials in the browser).
    const list = value as Array<{ name: string; configured: boolean; online: boolean }>;
    expect(Array.isArray(list)).toBe(true);
    expect(list.find((g) => g.name.toLowerCase().includes('stripe'))).toEqual({
      name: 'Stripe',
      configured: false,
      online: false,
    });
    expect(list.map((g) => g.name)).toEqual(['Stripe', 'Square', 'QRIS (Midtrans)']);
  });

  it.each(CUSTOMER_SCOPED)('customer %s has an explicit handler, not a fall-through null', async (cmd) => {
    const { unhandled } = await resolvesToData(cmd);
    expect(unhandled).toBe(false);
  });

  it.each(LOCAL_API_CMDS)('local API %s has an explicit handler, not a fall-through null', async (cmd, args) => {
    const { value, unhandled } = await resolvesToData(cmd, args);
    expect(unhandled).toBe(false);
    expect(value).not.toBeNull();
  });

  it('local API status has the camelCase wire shape the panel reads', async () => {
    const status = await invoke<{
      enabled: boolean;
      running: boolean;
      port: number;
      baseUrl: string | null;
      storeId: string;
    }>('local_api_status_scoped', { sessionToken: 'tok' });
    // LocalApiSection reads status.enabled, status.running, status.port, status.storeId
    // and (only while running) status.baseUrl. A null here crashed the panel's
    // status.port compare and left the toggle permanently "off".
    expect(status).not.toBeNull();
    expect(typeof status.enabled).toBe('boolean');
    expect(typeof status.running).toBe('boolean');
    expect(typeof status.port).toBe('number');
    expect(typeof status.storeId).toBe('string');
    expect(status.storeId).toBe('store-1');
    // Off by default, like the Rust setting default.
    expect(status.baseUrl).toBeNull();
  });

  it('local API enable/port/store/rotate/mint follow the Rust lifecycle', async () => {
    const api = <T,>(cmd: string, args: Record<string, unknown> = {}) =>
      invoke<T>(cmd, { sessionToken: 'tok', ...args });

    // Start from a known disabled state.
    const off = await api<{ enabled: boolean; running: boolean; baseUrl: string | null }>(
      'local_api_set_enabled_scoped', { enabled: false });
    expect(off.enabled).toBe(false);
    expect(off.running).toBe(false);
    expect(off.baseUrl).toBeNull();

    // Enable -> listening on the configured port, baseUrl rendered by the panel.
    const on = await api<{ enabled: boolean; running: boolean; port: number; baseUrl: string | null }>(
      'local_api_set_enabled_scoped', { enabled: true });
    expect(on.enabled).toBe(true);
    expect(on.running).toBe(true);
    expect(on.port).toBe(3099);
    expect(on.baseUrl).toBe('http://127.0.0.1:3099/api/v1');

    // Port change while running restarts on the new port.
    const moved = await api<{ running: boolean; port: number; baseUrl: string | null }>(
      'local_api_set_port_scoped', { port: 4123 });
    expect(moved.port).toBe(4123);
    expect(moved.running).toBe(true);
    expect(moved.baseUrl).toBe('http://127.0.0.1:4123/api/v1');

    // Out-of-range port is rejected, and the previous port is kept.
    await expect(api('local_api_set_port_scoped', { port: 80 })).rejects.toThrow();
    const kept = await api<{ port: number }>('local_api_status_scoped');
    expect(kept.port).toBe(4123);

    // Store selection: primary store exists; an unknown store is rejected.
    const stored = await api<{ storeId: string }>('local_api_set_store_scoped', { storeId: 'store-1' });
    expect(stored.storeId).toBe('store-1');
    await expect(api('local_api_set_store_scoped', { storeId: 'store-nope' })).rejects.toThrow();
    const primary = await api<{ storeId: string }>('local_api_set_store_scoped', { storeId: '' });
    expect(primary.storeId).toBe('store-1');

    // Rotating the secret keeps the running server on its port.
    const rotated = await api<{ status: { running: boolean; port: number }; revokedApiKeys: number }>(
      'local_api_rotate_secret_scoped');
    expect(rotated.status.running).toBe(true);
    expect(rotated.status.port).toBe(4123);
    expect(typeof rotated.revokedApiKeys).toBe('number');

    // Minted token has the snake_case shape the panel renders (token.expires_at).
    const token = await api<{ token: string; expires_at: string; token_id: string }>(
      'local_api_mint_token_scoped', { label: 'test' });
    expect(typeof token.token).toBe('string');
    expect(token.token.length).toBeGreaterThan(0);
    expect(typeof token.token_id).toBe('string');
    expect(Number.isNaN(Date.parse(token.expires_at))).toBe(false);

    // Disable stops the server; a minted token no longer implies a running one.
    const stopped = await api<{ enabled: boolean; running: boolean; baseUrl: string | null }>(
      'local_api_set_enabled_scoped', { enabled: false });
    expect(stopped.enabled).toBe(false);
    expect(stopped.running).toBe(false);
    expect(stopped.baseUrl).toBeNull();
  });

  it('LAN discovery mock honours the independent toggle (ADR-88 slice 7)', async () => {
    type Lan = {
      enabled: boolean; running: boolean;
      discoveryEnabled: boolean; discoveryRunning: boolean;
      discoveryError: string | null;
    };
    const api = (args: Record<string, unknown> = {}) =>
      invoke<Lan>('local_api_lan_update_config_scoped', { sessionToken: 'tok', ...args });
    try {
      const off = await api({ enabled: false, bind: null, port: 3100, discoveryEnabled: false });
      expect(off.discoveryEnabled).toBe(false);
      expect(off.discoveryRunning).toBe(false);
      expect(off.discoveryError).toBeNull();

      // Intent only: discovery on never starts the listener.
      const intent = await api({ enabled: false, bind: null, port: 3100, discoveryEnabled: true });
      expect(intent.enabled).toBe(false);
      expect(intent.running).toBe(false);
      expect(intent.discoveryEnabled).toBe(true);
      expect(intent.discoveryRunning).toBe(false);

      // LAN on with null keeps discovery; now it advertises.
      const on = await api({ enabled: true, bind: '192.168.1.50', port: 3100, discoveryEnabled: null });
      expect(on.running).toBe(true);
      expect(on.discoveryEnabled).toBe(true);
      expect(on.discoveryRunning).toBe(true);

      // LAN off (discovery omitted) keeps intent, stops advertising.
      const stopped = await api({ enabled: false, bind: '192.168.1.50', port: 3100 });
      expect(stopped.running).toBe(false);
      expect(stopped.discoveryEnabled).toBe(true);
      expect(stopped.discoveryRunning).toBe(false);

      const status = await invoke<Lan>('local_api_lan_status_scoped', { sessionToken: 'tok' });
      expect(status.discoveryEnabled).toBe(true);
      expect(status.discoveryRunning).toBe(false);
    } finally {
      await api({ enabled: false, bind: null, port: 3100, discoveryEnabled: false });
    }
  });

  // ADR-87 slice 6: the mock's preset table must equal the real
  // read_tiers presets verbatim (crates/kasirmu-api/src/read_tiers.rs),
  // or the browser preview offers scopes the door would not grant —
  // the old table had terminal=[products:read] and a dashboard set
  // carrying sales:view the real dashboard preset deliberately lacks.
  it('local API key presets match the real preset sets verbatim', async () => {
    const expected: Record<string, string[]> = {
      terminal: ['products:read', 'categories:read', 'reference:read', 'plan:read', 'products:upload_images'],
      dashboard: ['products:read', 'inventory:view', 'reports:view', 'analytics:view'],
      audit: ['audit:view', 'reports:view'],
      accounting: ['sales:view', 'inventory:view', 'reports:view'],
      'inventory-sync': ['products:read', 'inventory:view', 'inventory:adjust'],
      'catalog-sync': ['products:read', 'products:create', 'categories:read', 'reference:read', 'products:upload_images'],
      'ecommerce-sync': ['products:read', 'inventory:view', 'inventory:adjust', 'products:create', 'sales:status_update'],
    };
    for (const [preset, permissions] of Object.entries(expected)) {
      const created = await invoke<{ key: { permissions: string[] } }>(
        'local_api_create_key_scoped',
        { sessionToken: 'tok', name: preset, storeId: 'store-1', preset, permissions: null, neverExpires: false, expiresInDays: null },
      );
      expect(created.key.permissions, preset).toEqual(permissions);
    }
  });

  it('local API key expiry choice mirrors the door (90d, never, conflict, bounds)', async () => {
    const create = (args: Record<string, unknown>) =>
      invoke<{ key: { expiresAt: string | null } }>('local_api_create_key_scoped', {
        sessionToken: 'tok', name: 'expiry', storeId: 'store-1',
        preset: 'dashboard', permissions: null, neverExpires: false, expiresInDays: null,
        ...args,
      });
    const before = Date.now();
    const ninety = await create({ expiresInDays: 90 });
    const lifetimeMs = Date.parse(ninety.key.expiresAt ?? '') - before;
    expect(lifetimeMs).toBeGreaterThanOrEqual(90 * 24 * 3600_000);
    expect(lifetimeMs).toBeLessThan(90 * 24 * 3600_000 + 5 * 60_000);

    const never = await create({ neverExpires: true });
    expect(never.key.expiresAt).toBeNull();

    await expect(create({ neverExpires: true, expiresInDays: 90 })).rejects.toThrow();
    await expect(create({ expiresInDays: 0 })).rejects.toThrow();
    await expect(create({ expiresInDays: 3651 })).rejects.toThrow();
    await expect(create({ preset: 'superuser' })).rejects.toThrow(/unknown/);
    await expect(create({ permissions: ['sales:view'] })).rejects.toThrow();
    await expect(create({ preset: null })).rejects.toThrow();
  });

  it('local API mint mirrors the door scope choice and 1..=24h clamp', async () => {
    const mint = (args: Record<string, unknown>) =>
      invoke<{ expires_at: string }>('local_api_mint_token_scoped', {
        sessionToken: 'tok', label: 'preview', expiryHours: null, preset: null, fullAccess: null,
        ...args,
      });
    await expect(mint({ preset: 'accounting' })).resolves.toBeTruthy();
    await expect(mint({ fullAccess: true })).resolves.toBeTruthy();
    await expect(mint({ preset: 'accounting', fullAccess: true })).rejects.toThrow();
    await expect(mint({ preset: 'superuser' })).rejects.toThrow(/unknown/);

    // Real door clamps expiry_hours to 1..=24 (mint_token_scoped);
    // it does not reject or honour a longer ask.
    const before = Date.now();
    const clamped = await mint({ expiryHours: 720 });
    const clampedMs = Date.parse(clamped.expires_at) - before;
    expect(clampedMs).toBeGreaterThanOrEqual(24 * 3600_000);
    expect(clampedMs).toBeLessThan(24 * 3600_000 + 5 * 60_000);

    const floored = await mint({ expiryHours: 0 });
    const flooredMs = Date.parse(floored.expires_at) - before;
    expect(flooredMs).toBeGreaterThanOrEqual(3600_000);
    expect(flooredMs).toBeLessThan(3600_000 + 5 * 60_000);
  });

  // ADR-89 D9: the mock mirrors the webhook doors — shown-once
  // secret, host-only list, cap/tier refusals, unknown store/id,
  // ping really delivers and lands in the delivery log, and
  // rotate-secret must not touch webhooks.
  it('webhook mock lifecycle mirrors the doors', async () => {
    const create = (args: Record<string, unknown> = {}) =>
      invoke<{ endpoint: { id: string; host: string; secretPrefix: string; active: boolean }; secret: string }>(
        'local_api_create_webhook_scoped',
        { sessionToken: 'tok', storeId: 'store-1', name: 'hook', url: 'https://example.com/h?token=q', destinationClass: 'public_https', eventTypes: ['sale.completed'], ...args },
      );
    const created = await create();
    expect(created.secret.startsWith('whsec_')).toBe(true);
    expect(created.endpoint.host).toBe('example.com');
    expect(created.endpoint.secretPrefix).toBe(created.secret.slice(0, 12));
    const id = created.endpoint.id;

    const listed = await invoke<Array<{ id: string }>>('local_api_list_webhooks_scoped', { sessionToken: 'tok', storeId: 'store-1' });
    expect(listed.some((w) => w.id === id)).toBe(true);
    expect(JSON.stringify(listed)).not.toContain(created.secret);
    await expect(invoke('local_api_list_webhooks_scoped', { sessionToken: 'tok', storeId: 'store-nope' })).rejects.toThrow(/unknown store/);
    await expect(create({ storeId: 'store-nope' })).rejects.toThrow(/unknown store/);
    await expect(create({ url: 'http://example.com/h' })).rejects.toThrow();
    // ADR-89 section 9 v1.1 types are subscribable; unknown types still refuse.
    await expect(
      create({ eventTypes: ['stock.changed', 'stock.low', 'product.updated', 'product.deleted'] }),
    ).resolves.toBeTruthy();
    await expect(create({ eventTypes: ['order.created'] })).rejects.toThrow(/webhook vocabulary/);

    const ping = await invoke<{ validated: boolean; delivered: boolean; reason: string }>(
      'local_api_ping_webhook_scoped', { sessionToken: 'tok', endpointId: id });
    expect(ping).toEqual({ endpointId: id, validated: true, delivered: true, reason: 'delivered' });

    // The ping materialised a delivery-log row; the log reads by
    // store, filters by endpoint, and honours the limit.
    const deliveries = await invoke<Array<{ id: string; endpointId: string; eventType: string; status: string }>>(
      'local_api_list_webhook_deliveries_scoped',
      { sessionToken: 'tok', storeId: 'store-1', endpointId: id, limit: 50 });
    expect(deliveries).toHaveLength(1);
    expect(deliveries[0]).toMatchObject({ endpointId: id, eventType: 'ping', status: 'delivered' });
    await expect(invoke('local_api_list_webhook_deliveries_scoped', {
      sessionToken: 'tok', storeId: 'store-nope', endpointId: null, limit: null,
    })).rejects.toThrow(/unknown store/);
    // Only dead letters requeue: a delivered row and an unknown id refuse.
    await expect(invoke('local_api_requeue_webhook_delivery_scoped', {
      sessionToken: 'tok', deliveryId: deliveries[0]?.id,
    })).rejects.toThrow(/not dead-lettered/);
    await expect(invoke('local_api_requeue_webhook_delivery_scoped', {
      sessionToken: 'tok', deliveryId: 'nope',
    })).rejects.toThrow(/not found/);

    // Rotating the local API secret revokes keys, never webhooks.
    await invoke('local_api_rotate_secret_scoped', { sessionToken: 'tok' });
    const afterRotate = await invoke<Array<{ id: string; active: boolean; secretPrefix: string }>>(
      'local_api_list_webhooks_scoped', { sessionToken: 'tok', storeId: 'store-1' });
    const kept = afterRotate.find((w) => w.id === id);
    expect(kept?.active).toBe(true);
    expect(kept?.secretPrefix).toBe(created.endpoint.secretPrefix);

    const rotated = await invoke<{ secret: string }>('local_api_rotate_webhook_secret_scoped', { sessionToken: 'tok', endpointId: id });
    expect(rotated.secret).not.toBe(created.secret);

    await invoke('local_api_set_webhook_active_scoped', { sessionToken: 'tok', endpointId: id, active: false, pauseReason: 'pause' });
    await expect(invoke('local_api_ping_webhook_scoped', { sessionToken: 'tok', endpointId: id })).rejects.toThrow();
    await expect(invoke('local_api_delete_webhook_scoped', { sessionToken: 'tok', endpointId: 'nope' })).rejects.toThrow(/not found/);
    await expect(invoke('local_api_delete_webhook_scoped', { sessionToken: 'tok', endpointId: id })).resolves.toBe(true);
  });

  it('webhook mock cap mirrors the tier table', async () => {
    try {
      setMockTier('free');
      await expect(invoke('local_api_create_webhook_scoped', {
        sessionToken: 'tok', storeId: 'store-1', name: 'hook',
        url: 'https://example.com/h', destinationClass: 'public_https', eventTypes: ['ping'],
      })).rejects.toThrow(/tier/);
    } finally {
      resetMockTier();
    }
  });

  it.each(PAYMENT_GATEWAY_CMDS)('payment gateway %s has an explicit handler, not a fall-through null', async (cmd, args) => {
    const { unhandled } = await resolvesToData(cmd, args);
    expect(unhandled).toBe(false);
  });

  it('payment gateway config follows the Rust row shape and lifecycle', async () => {
    // Seed a row through the save path; the screen's load reads it back in
    // camelCase `{id, tenantId, name, isActive, configJson, createdAt, updatedAt}`
    // because RestaurantPaymentsScreen parses `configJson` and toggles `isActive`.
    const saved = await invoke<{
      id: string;
      tenantId: string;
      name: string;
      isActive: boolean;
      configJson: string;
      createdAt: string;
      updatedAt: string;
    }>('set_payment_gateway_config_scoped', {
      sessionToken: 'tok',
      args: { gatewayName: 'stripe', isActive: true, configJson: '{"mode":"test"}' },
    });
    expect(saved.name).toBe('stripe');
    expect(saved.tenantId).toBe('default');
    expect(saved.isActive).toBe(true);
    expect(saved.configJson).toBe('{"mode":"test"}');
    expect(typeof saved.id).toBe('string');
    expect(saved.id.length).toBeGreaterThan(0);

    const loaded = await invoke<typeof saved | null>('get_payment_gateway_config_scoped', {
      sessionToken: 'tok',
      gatewayName: 'stripe',
    });
    expect(loaded?.isActive).toBe(true);
    expect(loaded?.configJson).toBe('{"mode":"test"}');

    // Upsert keeps the row id and updates the fields.
    const updated = await invoke<typeof saved>('set_payment_gateway_config_scoped', {
      sessionToken: 'tok',
      args: { gatewayName: 'stripe', isActive: false, configJson: '{"mode":"live"}' },
    });
    expect(updated.id).toBe(saved.id);
    expect(updated.isActive).toBe(false);

    const list = await invoke<Array<{ name: string }>>('list_payment_gateways_scoped', {
      sessionToken: 'tok',
    });
    expect(list.some((g) => g.name === 'stripe')).toBe(true);

    // Delete reports true and removes it from both read paths.
    const deleted = await invoke<boolean>('delete_payment_gateway_scoped', {
      sessionToken: 'tok',
      gatewayName: 'stripe',
    });
    expect(deleted).toBe(true);
    expect(
      await invoke('get_payment_gateway_config_scoped', { sessionToken: 'tok', gatewayName: 'stripe' }),
    ).toBeNull();
    // Deleting an unknown gateway is a harmless false, not a throw.
    expect(
      await invoke<boolean>('delete_payment_gateway_scoped', { sessionToken: 'tok', gatewayName: 'nope' }),
    ).toBe(false);
  });

  it.each(PG_SYNC_CMDS)('pg sync %s has an explicit handler, not a fall-through null', async (cmd, args) => {
    const { value, unhandled } = await resolvesToData(cmd, args);
    expect(unhandled).toBe(false);
    expect(value).not.toBeNull();
  });

  it('pg sync status has the camelCase PgDaemonStatus shape the badge reads', async () => {
    const status = await invoke<{
      running: boolean;
      lastSyncAt: string | null;
      lastPushed: number;
      lastPulled: number;
      lastError: string | null;
      pendingCount: number;
      deadLetterCount: number;
    }>('pg_sync_status_scoped', { sessionToken: 'tok' });
    // SettingsPage.tsx:196 reads status.deadLetterCount; the unscoped stub only
    // carried running/last_error/last_sync_at, so a status from there would read
    // undefined > 0 === false and never light the badge.
    expect(typeof status.running).toBe('boolean');
    expect(status.running).toBe(false);
    expect(typeof status.pendingCount).toBe('number');
    expect(typeof status.deadLetterCount).toBe('number');
    expect(status.lastSyncAt).toBeNull();
    expect(status.lastError).toBeNull();
  });

  it('pg sync start/stop flip the running flag and settings round-trip', async () => {
    const api = <T,>(cmd: string, args: Record<string, unknown> = {}) =>
      invoke<T>(cmd, { sessionToken: 'tok', ...args });

    // Settings round-trip: update persists the camelCase args and the read returns
    // them; the password must never come back on the read.
    await api('update_pg_sync_settings_scoped', {
      args: { enabled: true, host: 'db.example', port: '5433', dbname: 'kasirmu', user: 'u', password: 'pw' },
    });
    type PgSettings = {
      enabled: boolean;
      host: string;
      port: string;
      dbname: string;
      user: string;
      password?: string;
    };
    const settings = await api<PgSettings>('get_pg_sync_settings_scoped');
    expect(settings.enabled).toBe(true);
    expect(settings.host).toBe('db.example');
    expect(settings.port).toBe('5433');
    expect(settings.dbname).toBe('kasirmu');
    expect(settings.user).toBe('u');
    expect(settings.password).toBeUndefined();

    await api('pg_sync_start_scoped');
    expect((await api<{ running: boolean }>('pg_sync_status_scoped')).running).toBe(true);
    await api('pg_sync_stop_scoped');
    expect((await api<{ running: boolean }>('pg_sync_status_scoped')).running).toBe(false);

    // Restore the baseline so no later case reads the written config.
    await api('update_pg_sync_settings_scoped', { args: { enabled: false } });
    const restored = await api<PgSettings>('get_pg_sync_settings_scoped');
    expect(restored.enabled).toBe(false);
  });

  it.each(BRAND_WRITE_CMDS)('brand %s has an explicit handler, not a fall-through null', async (cmd, args) => {
    const { value, unhandled } = await resolvesToData(cmd, args);
    expect(unhandled).toBe(false);
    expect(value).toBeNull();
  });

  it('brand writes persist into the brand settings the generic read returns', async () => {
    const api = <T,>(cmd: string, args: Record<string, unknown> = {}) =>
      invoke<T>(cmd, { sessionToken: 'tok', ...args });
    const read = () =>
      api<{ primary_colour: string; logo_path: string | null; store_name: string }>(
        'get_brand_settings_scoped');

    const before = await read();
    const baseline = { ...before };

    // The three writes are flat-payload commands (colour / path / name at top level,
    // not under `args`) and resolve to venue/null like the Rust door.
    const colourRes = await api('set_brand_primary_colour_scoped', { colour: '#ff0000' });
    expect(colourRes).toBeNull();
    expect((await read()).primary_colour).toBe('#ff0000');

    const nameRes = await api('set_brand_store_name_scoped', { name: 'Toko Aisyah' });
    expect(nameRes).toBeNull();
    expect((await read()).store_name).toBe('Toko Aisyah');

    // Logos: a non-empty path is persisted; the empty clear persists as null.
    await api('set_brand_logo_path_scoped', { path: '/data/logos/toko.png' });
    expect((await read()).logo_path).toBe('/data/logos/toko.png');
    await api('set_brand_logo_path_scoped', { path: '' });
    expect((await read()).logo_path).toBeNull();

    // Restore whatever the fixture held before this case, so later cases (the
    // registry presence pins that run beforehand in file order) see a clean slate.
    await api('set_brand_primary_colour_scoped', { colour: baseline.primary_colour });
    await api('set_brand_store_name_scoped', { name: baseline.store_name });
    await api('set_brand_logo_path_scoped', { path: baseline.logo_path ?? '' });
    const restored = await read();
    expect(restored.primary_colour).toBe(baseline.primary_colour);
    expect(restored.store_name).toBe(baseline.store_name);
    expect(restored.logo_path).toBe(baseline.logo_path);
  });

  it('scoped customer commands mutate the customer list the screen reads', async () => {
    // The test file is node-env, and several handlers in this suite are destructive
    // (delete_customer_scoped splices MOCK_CUSTOMERS). Snapshot the fixture list so
    // this case's own mutations cannot leak into the count other cases assert.
    const list = () =>
      invoke<Array<{ id: string; name: string; notes: string }>>('list_customers_scoped', { sessionToken: 'tok' });
    // Snapshot the length NOW: list_customers_scoped returns the live MOCK_CUSTOMERS
    // array, so reading `before.length` after the create would observe the mutation.
    const beforeCount = (await list()).length;

    // create -> the new record is in the list the screen reads.
    const created = await invoke<{ id: string; name: string }>('create_customer_scoped', {
      sessionToken: 'tok',
      args: { name: 'Aisyah Rahman', phone: '08123456789' },
    });
    expect(created.name).toBe('Aisyah Rahman');
    const afterCreate = await list();
    expect(afterCreate.length).toBe(beforeCount + 1);
    expect(afterCreate.some((c) => c.id === created.id && c.name === 'Aisyah Rahman')).toBe(true);

    // update -> the existing record is edited in place and the edit persists.
    const updated = await invoke<{ id: string; name: string; notes: string }>('update_customer_scoped', {
      sessionToken: 'tok',
      args: { id: created.id, name: 'Aisyah Rahman S.', notes: 'VIP' },
    });
    expect(updated.name).toBe('Aisyah Rahman S.');
    const afterUpdate = await list();
    expect(afterUpdate.find((c) => c.id === created.id)?.name).toBe('Aisyah Rahman S.');
    expect(afterUpdate.find((c) => c.id === created.id)?.notes).toBe('VIP');

    // delete -> the record is gone and the list shrinks back.
    await invoke('delete_customer_scoped', { sessionToken: 'tok', id: created.id });
    const afterDelete = await list();
    expect(afterDelete.length).toBe(beforeCount);
    expect(afterDelete.some((c) => c.id === created.id)).toBe(false);
  });
});

  it('stock count workflow: create, add line, count, complete and adjust', async () => {
    const created = await invoke<{ id: string; count_number: string; status: string; count_type: string }>(
      'create_stock_count_scoped',
      { sessionToken: 'tok', args: { countType: 'full', notes: 'year end' } },
    );
    expect(created.count_type).toBe('full');
    expect(created.status).toBe('draft');

    const listed = await invoke<Array<{ id: string }>>('list_stock_counts_scoped', { sessionToken: 'tok' });
    expect(listed.some((c) => c.id === created.id)).toBe(true);

    await invoke('update_stock_count_status_scoped', { sessionToken: 'tok', id: created.id, status: 'in_progress' });

    const line = await invoke<{ id: string; difference: number; counted_qty: number | null }>(
      'add_count_line_scoped',
      { sessionToken: 'tok', args: { countId: created.id, sku: 'SKU-1', productName: 'Product One', expectedQty: 10 } },
    );
    expect(line.counted_qty).toBeNull();
    await invoke('update_count_line_scoped', { sessionToken: 'tok', args: { lineId: line.id, countedQty: 7, notes: '' } });

    const lines = await invoke<Array<{ id: string; difference: number }>>('get_count_lines_scoped', { sessionToken: 'tok', countId: created.id });
    expect(lines.find((l) => l.id === line.id)?.difference).toBe(-3);

    const adjustments = await invoke<Array<{ count_id: string | null; previous_qty: number; adjusted_qty: number }>>(
      'complete_stock_count_scoped',
      { sessionToken: 'tok', args: { countId: created.id } },
    );
    expect(adjustments).toHaveLength(1);
    expect(adjustments[0]?.count_id).toBe(created.id);
    expect(adjustments[0]?.previous_qty).toBe(10);
    expect(adjustments[0]?.adjusted_qty).toBe(7);

    const after = await invoke<{ status: string; completed_at: string | null } | null>(
      'get_stock_count_scoped',
      { sessionToken: 'tok', id: created.id },
    );
    expect(after?.status).toBe('completed');
    expect(after?.completed_at).not.toBeNull();

    // A completed count is no longer editable, as the Rust store refuses.
    await expect(
      invoke('update_stock_count_status_scoped', { sessionToken: 'tok', id: created.id, status: 'cancelled' }),
    ).rejects.toThrow('stock count is no longer editable');
  });

  it('stock count completion: an uncounted line produces no adjustment', async () => {
    const created = await invoke<{ id: string }>('create_stock_count_scoped', {
      sessionToken: 'tok',
      args: { countType: 'spot', notes: '' },
    });
    await invoke('add_count_line_scoped', {
      sessionToken: 'tok',
      args: { countId: created.id, sku: 'SKU-2', productName: 'Product Two', expectedQty: 5 },
    });
    const adjustments = await invoke<unknown[]>('complete_stock_count_scoped', {
      sessionToken: 'tok',
      args: { countId: created.id },
    });
    expect(adjustments).toEqual([]);
  });

  it.each(STOCK_COUNT_SCOPED)('stock count %s has an explicit handler, not a fall-through null', async (cmd) => {
    // Create a fresh editable count for the line/complete pins so the validating
    // handlers resolve instead of throwing on a missing id.
    const { unhandled } = await resolvesToData(cmd, await stockCountPinArgs(cmd));
    expect(unhandled).toBe(false);
  });

// ── Registry integrity over the REAL registry (moved-set review) ───────────
//
// The static review of b27fad9ba said registration order cannot invert today and
// named this the highest value-per-line gap: applyScopedAliases() is the last
// statement in tauri-api.ts, every moved key has one registration site, the pass
// skips any name ending in _scoped (core/mockDispatcher.ts:85) and writes a twin
// only while it is absent (:91). True — and covered by nothing: the cases above
// drive invoke() and assert only "a handler answered", which a SHADOWED twin also
// satisfies. These cases read the registry object itself (the same module instance
// tauri-api.ts populates) and the source it is built from.


const REGISTRY_DIR = normalize(join(__dirname, '..', 'dev-mock'));
const ENTRY_FILE = 'tauri-api.ts';
const registrySources: string[] = [
  ENTRY_FILE,
  ...readdirSync(REGISTRY_DIR + "/handlers").filter((f) => f.endsWith(".ts")).map((f) => "handlers/" + f),
];

interface Site { readonly name: string; readonly file: string; readonly line: number }

const SITES: Site[] = (() => {
  const out: Site[] = [];
  for (const rel of registrySources) {
    const text = readFileSync(REGISTRY_DIR + "/" + rel, "utf8");
    text.split(/\r?\n/).forEach((raw, i) => {
      // Command names are not all bare snake_case: the updater plugin lane
      // registers 'plugin:updater|check', and a narrower class silently loses it.
      const key = /^\s*'([A-Za-z0-9_|:.-]+)'\s*:/.exec(raw);
      const patch = /^\s*handlers\[.([A-Za-z0-9_|:.-]+).\]\s*=/.exec(raw);
      const name = key?.[1] ?? patch?.[1];
      if (name) out.push({ name, file: rel, line: i + 1 });
    });
  }
  return out;
})();

const PASS_LINE = readFileSync(REGISTRY_DIR + "/" + ENTRY_FILE, "utf8")
  .split(/\r?\n/).findIndex((l) => /^applyScopedAliases\(\);/.test(l)) + 1;

// Only names the registry actually carries. The literal scan also trips over seed
// object keys like '12h' and '30d', which are not commands.
const REGISTERED = new Set(Object.keys(handlers));
const COMMAND_SITES = SITES.filter((s) => REGISTERED.has(s.name));

const siteNames = COMMAND_SITES.map((s) => s.name);
const explicitTwins = new Set(siteNames.filter((n) => n.endsWith("_scoped")));
const bases = [...new Set(siteNames.filter((n) => !n.endsWith("_scoped")))];
const synthesized = bases.filter((b) => !explicitTwins.has(b + "_scoped"));

describe("dev-mock registry alias integrity (real registry, not a fixture)", () => {
  it("the source scan is faithful to the runtime registry", () => {
    // If this stops matching, the parser drifted from the registry and every
    // identity case below has quietly become vacuous.
    const expected = [...explicitTwins, ...bases, ...synthesized.map((b) => b + "_scoped")].sort();
    const actual = Object.keys(handlers).sort();
    // Set equality, not an arithmetic count: a parser that stops seeing a
    // registration names it here instead of cancelling out in a total.
    expect(expected).toEqual(actual);
    expect(actual.length).toBeGreaterThan(500);
  });

  it("every command has exactly ONE registration site", () => {
    const seen = new Map<string, string[]>();
    for (const s of SITES) seen.set(s.name, [...(seen.get(s.name) ?? []), s.file + ":" + s.line]);
    const doubled = [...seen.entries()].filter(([, where]) => where.length > 1)
      .map(([n, w]) => n + " @ " + w.join(" + "));
    // A second site for one name is not a compile error and not a warn: the later
    // Object.assign wins and the first handler becomes dead code that still reads
    // as live in the file it lives in.
    expect(doubled).toEqual([]);
  });

  it("applyScopedAliases() runs after every registration in the entry file", () => {
    const entrySites = SITES.filter((s) => s.file === ENTRY_FILE);
    const late = entrySites.filter((s) => s.line > PASS_LINE)
      .map((s) => s.name + " @ :" + s.line + " > pass :" + PASS_LINE);
    // The pass sees only what exists when it runs; a base registered after it gets
    // no twin, and the api layer calls the twin.
    expect(late).toEqual([]);
    expect(PASS_LINE).toBeGreaterThan(Math.max(...entrySites.map((s) => s.line)));
  });

  it("every base has a twin in the registry — no name is left unaliased", () => {
    const missing = bases.filter((b) => handlers[b + "_scoped"] === undefined).map((b) => b + "_scoped");
    expect(missing).toEqual([]);
  });

  it("every twin the rule synthesized IS the base function object", () => {
    // Identity, not "answers something": the rule copies the reference
    // (handlers[scoped] = twin, mockDispatcher.ts:92), so a twin that is a DIFFERENT
    // object came from somewhere other than the rule.
    const divergent = synthesized.filter((b) => handlers[b + "_scoped"] !== handlers[b]).map((b) => b + "_scoped");
    expect(divergent).toEqual([]);
    expect(synthesized.length).toBeGreaterThan(100);
  });

  it("the explicitly registered settings twins were NOT overwritten", () => {
    // Re-measured, not copied: handlers/settings.ts carries 18 explicit _scoped
    // twins (the three brand writes joined in round 15, the five PG sync
    // commands in round 16, and renew_license_scoped alongside the license
    // spread), reaching the registry through the ...settingsHandlers spread, the
    // settingsWriteHandlers registration, and — since the router consolidation's
    // Phase 5.1 conversion (2026-09-16) — the brandHandlers map: get_brand_settings
    // and its explicit _scoped twin moved here from the router's entryHandlers
    // literal verbatim. The license spread carries no _scoped key at all.
    const settingsTwins = SITES.filter((s) => s.file === "handlers/settings.ts" && s.name.endsWith("_scoped"))
      .map((s) => s.name).sort();
    expect(settingsTwins).toEqual([
      "check_license_status_scoped",
      "get_brand_settings_scoped", "get_pg_sync_settings_scoped",
      "get_receipt_settings_scoped", "get_store_settings_scoped", "pg_sync_start_scoped",
      "pg_sync_status_scoped", "pg_sync_stop_scoped", "renew_license_scoped", "set_brand_logo_path_scoped",
      "set_brand_primary_colour_scoped", "set_brand_store_name_scoped",
      "set_credit_settings_scoped",
      "set_hardware_settings_scoped", "set_receipt_settings_scoped", "set_setting_scoped",
      "set_settings_scoped", "set_store_settings_scoped", "update_pg_sync_settings_scoped",
    ]);

    // An overwritten twin would BE the base function object — the exact failure the
    // handlers[scoped] === undefined guard at mockDispatcher.ts:91 prevents.
    const clobbered = settingsTwins.filter((t) => handlers[t] === handlers[t.slice(0, -"_scoped".length)]);
    expect(clobbered).toEqual([]);
  });

  it("a twin kept by the guard is its OWN registration, not the base function", () => {
    // Behavioural face of the case above, with the RETURN VALUE assertion REMOVED.
    //
    // This test used to assert set_setting -> true and set_setting_scoped -> null,
    // treating the disagreement as proof the twin survived. But that disagreement
    // WAS the defect: set_setting_scoped answered null and stored nothing, so no
    // setting could persist (see __tests__/dev-mock-setting-persistence.test.ts).
    // Asserting it here made the bug load-bearing — fixing it turned this test red
    // for the right reason, which is how the coupling was noticed.
    //
    // The invariant the guard actually protects is IDENTITY: applyScopedAliases
    // only fills a twin when the name is still absent (mockDispatcher.ts:91), so a
    // twin that is a DIFFERENT function object is one somebody registered on
    // purpose. That holds regardless of what either function returns, and it does
    // not pin any behaviour that is free to change.
    expect(handlers["set_setting_scoped"]).toBeDefined();
    expect(handlers["set_setting_scoped"]).not.toBe(handlers["set_setting"]);
  });
});

