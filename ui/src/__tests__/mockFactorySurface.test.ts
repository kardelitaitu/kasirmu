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
// ── Mock-factory surface conformance ────────────────────────────────
//
// Mocks drift in two directions and only one of them is loud.
//
//   MISSING export  — the code calls something the mock does not define. Vitest
//                     reports this ("No "X" export is defined on the "..." mock"),
//                     and if the caller has a catch the run still goes green.
//   DEAD key        — the mock defines something the real module no longer
//                     exports. Completely silent. A test that arranges a response
//                     on a dead name configures nothing, and the component then
//                     reads a different, live function and gets the factory's
//                     default instead. The test asserts on data it believes it
//                     supplied.
//
// The dead direction is what this file catches, and it is not hypothetical: the
// ADR #7 scoped-command migration replaced `getShiftReport` with
// `getShiftReportScoped` and friends, and the shared factories kept the legacy
// names. ShiftManagementScreen.test.tsx still wires `getShiftReport` and
// `createCashPayout` -- both dead -- while the screen imports
// `createCashPayoutScoped`, which that file's mock does not define at all.
//
// RetailPosScreenInteractions.test.tsx had the same shape one step earlier: its
// factory returned 1 of @/api/kds's 21 exports, and the doc comment asserted the
// opposite of the truth ("RetailPosScreen only calls createKdsOrderFromSale",
// when PaymentModal calls the Scoped variant twice and the unscoped one zero
// times). Fixed in 0c60af50 by spreading the real module.
//
// Coverage is deliberately NOT asserted here. A factory that implements 9 of 24
// report functions is fine as long as nothing under test calls the other 15, and
// running the whole suite (418 files, 7885 tests) produces zero
// "export is defined" errors today. Requiring completeness would fail on
// perfectly working code and teach everyone to widen the assertion instead of
// fixing the mock. Dead keys, by contrast, are always wrong: they can never be
// reached.
//
// Run: cd ui && npx vitest run src/__tests__/mockFactorySurface.test.ts

import { describe, expect, it } from 'vitest';
import { readFileSync, readdirSync } from 'node:fs';
import { resolve, join } from 'node:path';

/**
 * Every identifier CALLED from a non-test file under `ui/src`.
 *
 * Built by scanning rather than by importing: the question is "does any production
 * component name this function", and a name is reachable the moment it appears in a call
 * position — whether or not the call is currently exercised by a test.
 */
const productionCallers: Set<string> = (() => {
  const out = new Set<string>();
  const walk = (dir: string): void => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, e.name);
      if (e.isDirectory()) {
        if (e.name === '__tests__' || e.name === 'node_modules' || e.name === 'dev-mock') continue;
        walk(full);
      } else if (/\.tsx?$/.test(e.name) && !/\.test\./.test(e.name)) {
        const src = readFileSync(full, 'utf8');
        for (const m of src.matchAll(/\b([a-zA-Z_]\w*)\s*\(/g)) out.add(m[1]!);
      }
    }
  };
  walk(resolve(__dirname, '..'));
  return out;
})();

import * as currencyApi from '@/api/currency';
import * as customersApi from '@/api/customers';
import * as giftCardsApi from '@/api/giftCards';
import * as hardwareApi from '@/api/hardware';
import * as kdsApi from '@/api/kds';
import * as loyaltyApi from '@/api/loyalty';
import * as productsApi from '@/api/products';
import * as reportsApi from '@/api/reports';
import * as salesApi from '@/api/sales';
import * as settingsApi from '@/api/settings';
import * as shiftsApi from '@/api/shifts';

import {
  createGiftCardsApiMock,
  createHardwareApiMock,
  createKdsApiMock,
  createLoyaltyApiMock,
  createProductsApiMock,
  createReportsApiMock,
  createSalesApiMock,
  createSettingsApiMock,
  createShiftsApiMock,
} from '@/__tests__/test-utils/mocks/api';
import {
  createRetailCurrencyApiMock,
  createRetailCustomersApiMock,
  createRetailKdsApiMock,
  createRetailProductsApiMock,
} from '@/__tests__/test-utils/mocks/retailPos';

/**
 * `actual` is what each site passes at runtime. The retail KDS factory is
 * complete by construction because its callers spread the real module into it,
 * so the standalone call below has to model that same arrangement -- otherwise
 * this file would report the fix as a 19-key deficit, which is the mistake the
 * first version of the audit script made before it learned to look for spreads.
 */
interface SurfaceCase {
  label: string;
  real: Record<string, unknown>;
  mock: Record<string, unknown>;
}

const CASES: SurfaceCase[] = [
  { label: '@/api/shifts   <- createShiftsApiMock', real: shiftsApi, mock: createShiftsApiMock() },
  { label: '@/api/sales    <- createSalesApiMock', real: salesApi, mock: createSalesApiMock() },
  { label: '@/api/settings <- createSettingsApiMock', real: settingsApi, mock: createSettingsApiMock() },
  { label: '@/api/products <- createProductsApiMock', real: productsApi, mock: createProductsApiMock() },
  { label: '@/api/kds      <- createKdsApiMock', real: kdsApi, mock: createKdsApiMock() },
  { label: '@/api/reports  <- createReportsApiMock', real: reportsApi, mock: createReportsApiMock() },
  { label: '@/api/hardware <- createHardwareApiMock', real: hardwareApi, mock: createHardwareApiMock() },
  { label: '@/api/giftCards <- createGiftCardsApiMock', real: giftCardsApi, mock: createGiftCardsApiMock() },
  { label: '@/api/loyalty  <- createLoyaltyApiMock', real: loyaltyApi, mock: createLoyaltyApiMock() },
  {
    label: '@/api/products <- createRetailProductsApiMock',
    real: productsApi,
    mock: createRetailProductsApiMock(),
  },
  {
    label: '@/api/currency <- createRetailCurrencyApiMock',
    real: currencyApi,
    mock: createRetailCurrencyApiMock(),
  },
  {
    label: '@/api/customers <- createRetailCustomersApiMock',
    real: customersApi,
    mock: createRetailCustomersApiMock(),
  },
  {
    label: '@/api/kds      <- createRetailKdsApiMock (with the real module spread)',
    real: kdsApi,
    mock: createRetailKdsApiMock(kdsApi),
  },
];

/**
 * Frozen baseline of dead keys, captured from the first run of this file.
 *
 * Almost all of these are legacy unscoped names left behind by the ADR #7
 * scoped-command migration (`getShiftReport` -> `getShiftReportScoped` and
 * friends). Two are not: `finalizeSaleScoped` and `voidPendingSaleScoped` are
 * *Scoped* names the sales module does not export either, so they are either a
 * typo or a command that was removed -- worth a look, but not by deleting them
 * blind, since a test that arranges on a dead name is already not arranging.
 *
 * They cause no live defect today -- no component can call a function its api
 * module does not export -- so removing all 42 in one pass is not worth the diff:
 * `mocks/api.ts` is imported by most of the UI suite and several agents commit to
 * this branch concurrently.
 *
 * What this baseline does instead is stop the debt growing. The assertion below
 * requires the dead set to equal this map EXACTLY, so:
 *   * adding a new dead key fails, and
 *   * deleting one also fails, with the message telling you to shrink this map.
 * The second direction is deliberate. A plain allowlist lets the baseline rot
 * unnoticed once the cleanup that shrinks it lands; equality makes every
 * reduction visible and turns cleanup into a tracked, self-documenting edit.
 *
 * Generated from the runtime, not transcribed -- 42 names is exactly the surface
 * on which a hand-typed baseline enforces a set that never existed.
 */
const KNOWN_DEAD: Record<string, string[]> = {
  '@/api/shifts   <- createShiftsApiMock': [
    'closeShift', 'createCashPayout', 'getActiveShift', 'getShift',
    'getShiftReport', 'listShifts', 'openShift',
  ],
  '@/api/sales    <- createSalesApiMock': [
    'addLine', 'completeSale', 'deleteHeldCart', 'finalizeSaleScoped',
    'getHeldCart', 'holdCart', 'listHeldCarts', 'listRefunds',
    'processRefund', 'setCartDiscount', 'startSale', 'voidPendingSaleScoped',
    'voidSale',
    // The five below are the UNSCOPED spellings of exports @/api/sales only has in
    // its '...Scoped' form (listSalesScoped, getSaleScoped, exportDailySummaryScoped,
    // exportSalesByHourScoped, exportEodReportScoped). A test arranging on the bare
    // name configures a function no production code can reach.
    'exportDailySummary', 'exportEodReport', 'exportSalesByHour', 'getSale', 'listSales',
  ],
  '@/api/settings <- createSettingsApiMock': [
    'getCreditSettings', 'getReceiptSettings', 'getStoreSettings', 'getUserPreferences',
    'listCreditSales', 'setCreditSettings', 'setReceiptSettings', 'setStoreSettings',
    'setUserPreferences', 'settleCredit',
    // `getSetupStatus` left this list with the ADR #56 §2.2 retirement: the
    // module no longer exports it, so a mock defining it would be dead, and
    // the factory was cleaned in the same pass.
  ],
  '@/api/products <- createProductsApiMock': [
    // Round 194 deleted the variant wrappers with VariantManagementScreen; round 195
    // removed the five mock definitions that had been answering them. A mock for an
    // export the module no longer has is DEAD, and this registry is where that is
    // declared rather than silently tolerated. Deleting the wrappers and the mocks in
    // different rounds is why there are seven names here rather than eight: this file
    // moved twice in two rounds, and each move is a visible edit on purpose.
    'createCategory',
    'createProductVariant',
    'deleteCategory',
    'deleteProductVariant',
    'getProductVariant',
    'listProductVariants',
    'updateCategory',
    'updateProductVariant',
  ],
  '@/api/hardware <- createHardwareApiMock': [
    'displayClear', 'displayShow', 'listDisplays',
  ],
  '@/api/products <- createRetailProductsApiMock': [
    'createCategory',
    'createProductVariant',
    'deleteCategory',
    'deleteProductVariant',
    'getProductVariant',
    'listProductVariants',
    'updateCategory',
    'updateProductVariant',
  ],
  '@/api/currency <- createRetailCurrencyApiMock': [
    'listCurrencies', 'listExchangeRates',
  ],
};

/**
 * The direction this file never asked, added 2026-09-16 while it was green and the
 * suite was red.
 *
 * KNOWN_DEAD answers "what does the mock define that the module does not export?" --
 * a stale key, which fails SILENTLY because nothing calls it. The defect that day was
 * the mirror image: `PosScreen` started calling `getSettingScoped`, `@/api/settings`
 * has exported it since `6190dda4e` (2026-08-29), and `createSettingsApiMock` never
 * defined it. Every suite routing through that factory threw at render time -- 125
 * tests in four files -- and this file, whose whole subject is mock-vs-module surface,
 * stayed green, because it only ever looked for EXTRA keys in the mock.
 *
 * Note the asymmetry that makes this worth pinning: a mock that is MISSING a key fails
 * LOUDLY at the first call, and a mock carrying a DEAD key fails QUIETLY forever. The
 * existing case listens for the quiet one only.
 *
 * Baseline generated from the runtime rather than transcribed, for the reason at
 * :138, and asserted by EQUALITY for the reason at :130-:136: a plain allowlist rots
 * the moment a gap closes, equality makes every change in either direction an explicit
 * edit. A name belongs OUT of this map when the factory gains it, not when someone
 * remembers to remove it.
 */
const KNOWN_GAPS: Record<string, string[]> = {
  // 2 names.
  // 2026-12-26 (coverage lane, phase A): 'getShiftScoped' LEFT this list the
  // deletion direction the assertion forces -- the close screen's scoped read is a
  // real call, so the factory now resolves null for it, the same answer as getShift.
  '@/api/shifts   <- createShiftsApiMock': [
    'createCashPayoutScoped', 'getShiftReportScoped',
  ],
  // 5 names. `completeSaleWithResolvedShortfalls` is the one the retail cart calls
  // on a shortfall, so a suite routing through this factory cannot exercise it.
  //
  // 2026-09-29: `stampFakturPajakScoped` and `createFakturPenggantiScoped` LEFT
  // this list — they are now defined in createSalesApiMock, which is the deletion
  // direction the mismatch assertion is designed to force. Both are real calls
  // from SalesHistoryScreen.tsx (:567, :591), so the gap was a live throw rather
  // than a cosmetic omission: a suite routing through the factory hit the
  // proxy-less undefined the moment the stamp modal or the pengganti button ran.
  //
  // 2026-10-25 (round 147): 'setLineCourseScoped' never APPEARED here. It was
  // added to @/api/sales by the coursing feature and the factory was left alone,
  // so the gap was live rather than recorded — and this file stayed green because
  // its baseline was transcribed when the map was written, not regenerated. The
  // factory now defines it. The lesson is the one already at :228: the baseline
  // has to be GENERATED, because a hand-kept list only rots where someone looks.
  // 2026-12-26 (coverage lane, phase A): 'previewPromotedTotalScoped' LEFT the same
  // way. CartPanel's promotion chip calls it, so every suite routing through this
  // factory reached the proxy-less undefined at the chip's read and the fallback
  // showed an undiscounted total; the factory now resolves the unarranged preview.
  // 2026-12-26 (coverage lane, round 9): 'lookupSaleByReceiptBarcodeScoped' LEFT the
  // same way, and this one was recorded BOTH as a gap and as reachable in the map
  // below — i.e. the ledger said "the factory does not define it" and "a production
  // path calls it" in the same breath. RetailPosScreen.tsx:240 awaits it on every
  // F11 Quick Return submit, so the first suite that exercised that modal got a
  // proxy-less undefined instead of a sale-or-null. The factory now answers null
  // (no receipt matched), which is what the unarranged case means.
  '@/api/sales    <- createSalesApiMock': [
    'completeSaleWithResolvedShortfalls',
    'overrideCartDeductionLocation', 'overrideLinePriceScoped',
    'previewPromotedTotalFromLinesScoped',
  ],
  // 9 names. This is the family that broke today: the scoped setters/getter exist in
  // the module and not in the factory, so PosScreen's new read threw. `getSettingScoped`
  // itself is now OUT of this list because the factory defines it -- which is the
  // deletion direction this map is designed to force a visible edit for.
  // 9 names. ADR #56 §2.1/§2.2 replaced `getSetupStatus`/`dismissSetupWizard`
  // with `getFirstRunState`/`provisionDevice`, and the factory was brought
  // forward in the same pass, so those two are mocked rather than listed here —
  // the deletion direction this map is designed to force a visible edit for.
  // 7 names. `setSettingScoped` left this list in round 94: the factory now defines it,
  // because a suite that mocked the module without it threw at the CALL SITE and in
  // PosScreenCoreFlow that error was uncaught during a DOM event dispatch, putting the
  // screen into its error boundary. Removing it here is the deletion direction this map
  // forces a visible edit for.
  // `setSetting` STAYS on this gap list (the module still exports it, the factory
  // still does not mock it) but left the REACHABLE map below after the gift-card
  // span: every production call site migrated to setSettingScoped/setSettingsScoped,
  // so the plain name is now an unreachable gap -- coverage debt, not a live call.
  // `seedDefaultRolesScoped` left 2026-12-26: its Specta wrapper
  // (`commands.seedDefaultRolesScoped(...)` in api/settings.ts) reads to the
  // productionCallers scan as a call site, flipping it REACHABLE below; the
  // factory now mocks it (resolving 0 roles created) rather than recording a
  // reachable gap that is a scanner artefact — the getProductTrackSerialScoped
  // precedent under products below.
  '@/api/settings <- createSettingsApiMock': [
    'getDeploymentInfo', 'getHardwareSettingsScoped',
    'onSettingsUpdated', 'setSettingsScoped',
  ],
  // 8 names. `getProductTrackSerialScoped` LEFT this list 2026-12-25: Specta H2
  // rewrote its wrapper as `commands.getProductTrackSerialScoped(...)`, which the
  // productionCallers scan reads as a call site, flipping it to REACHABLE below
  // although no component calls it (RetailPosScreen calls the Batch variant).
  // Rather than record a reachable gap that is a scanner artefact, the factory
  // now mocks it (mirroring createRetailProductsApiMock), closing the gap.
  // `adjustStock` never joined KNOWN_DEAD for the same migration: H2 deleted the
  // unscoped wrapper, so both products factories dropped the dead key instead.
  '@/api/products <- createProductsApiMock': [
    'createCategoryScoped', 'deleteCategoryScoped',
    'listWarehouseProductsAtLocation',
    'productsClearImageScoped', 'productsListImagesScoped', 'productsSetImageScoped',
    'recordProductSearchScoped', 'updateCategoryScoped',
  ],
  // 9 names, including `publishCourseFiredScoped` -- the publish half of today's
  // coursing feature is also unmocked here, so only the read half was caught.
  // Five device/ack/target names left 2026-12-26 the same way
  // `seedDefaultRolesScoped` left settings above: their Specta wrappers in
  // api/kds.ts flipped them REACHABLE, so the factory now mocks them.
  '@/api/kds      <- createKdsApiMock': [
    'getKdsOrderLinesScoped', 'getKdsRoutingRulesScoped', 'listKdsDevicesScoped',
    'printKdsChitScoped', 'publishCourseFiredScoped', 'registerKdsDeviceScoped',
    'saveKdsRoutingRulesScoped', 'updateKdsLineItemStatusScoped',
    'updateKdsOrderItemsScoped',
  ],
  // 15 names. Every report reader in this repo mocks a module whose reports surface
  // is mostly absent -- which is why a report suite can be green while reading
  // nothing but the five shapes the factory happens to define.
  '@/api/reports  <- createReportsApiMock': [
    'getBasketSize', 'getBasketSizeTrend', 'getCategoryForecast',
    'getCategoryPopularity', 'getCategoryPopularityTrend', 'getCustomerSplit',
    'getDiscountsSummary', 'getHourlyOccupancy', 'getInventoryTrend',
    'getInventoryTurnover', 'getPaymentMethodBreakdown', 'getSaleLineMarginsScoped',
    'getTableTurnover', 'getVoidedItems', 'getVoidedSalesSummary',
  ],
  // 14 names. `ScannerError` is a class, and `readScaleWeight` / `getCurrencyInfo`
  // style helpers are value exports; a `typeof x === 'function'` audit would have
  // missed all three, which is why this counts keys, not functions.
  //
  // `printEdcSettlementSlipScoped` joined 2026-10-07 and was recorded rather than
  // mocked because it had ZERO callers under ui/src. That stopped being true on
  // 2026-12-26: receipt reprint and EDC settlement-slip paths now call it (and
  // `printSalesReceiptScoped`) from production code, so both are REACHABLE, not
  // merely absent. They stay unmocked here, which is the hazard this ledger is for:
  // a suite routing through them gets `undefined`. The mock belongs to whoever owns
  // those two screens; until then this map says out loud that the gap is live.
  // `readScaleWeight` left the gap entirely — the factory now mocks it.
  '@/api/hardware <- createHardwareApiMock': [
    'ScannerError', 'discoverHardwareScoped', 'displayClearScoped',
    'displayShowScoped', 'listDisplaysScoped', 'listScannersScoped',
    'openCashDrawerScoped', 'printEdcSettlementSlipScoped', 'printKasbonSettlementSlipScoped', 'printReceiptScoped',
    'printSalesReceiptScoped', 'readScaleWeightScoped',
    'startScannerScoped', 'stopScannerScoped',
  ],
  // 7 names. `createCategoryScoped` was on this list until the retail category-persistence
  // fix (round 52) gave the factory a real mock for it: the gap and the defect were the
  // same omission, which is why nothing ever noticed categories were never written.
  '@/api/products <- createRetailProductsApiMock': [
    'deleteCategoryScoped',
    'listWarehouseProductsAtLocation', 'productsClearImageScoped',
    'productsListImagesScoped', 'productsSetImageScoped', 'updateCategoryScoped',
  ],
  // 8 names, of which four are pure helpers, not IPC calls. `setDefaultCurrencyScoped`
  // left the list on 2026-12-24 when the factory gained a real mock for it; `getCurrencyInfo`
  // is still unmocked and rides along with the resolver helpers on this list.
  '@/api/currency <- createRetailCurrencyApiMock': [
    'convertMinorUnits', 'createExchangeRateScoped', 'deleteExchangeRateScoped',
    'exchangeRateToDecimal', 'formatExchangeRate', 'getCurrencyInfo',
    'getLatestExchangeRateScoped', 'reciprocalMillionths',
  ],
  // 2 names -- both of them the scoped customer lookups the POS cart depends on.
  '@/api/customers <- createRetailCustomersApiMock': [
    'getCustomerHistoryScoped', 'searchCustomersScoped',
  ],
  // No entry for '@/api/giftCards', '@/api/loyalty' or the retail-KDS case: they
  // measured ZERO gaps, which is the empty baseline this map's `?? []` already
  // asserts. retail-KDS is complete by construction (`:70`-`:76`, callers spread
  // the real module), and the other two are simply small.
};

describe('mock factory surface conforms to the module it replaces', () => {
  it.each(CASES)('$label defines no unexpected key the module lacks', ({ label, real, mock }) => {
    // A type-only namespace member is not a runtime key, so `in` is the right
    // test: it sees exactly what a caller could import and call.
    const dead = Object.keys(mock).filter((k) => !(k in real)).sort();
    expect(
      dead,
      `${label}: dead set changed. A new entry means the mock defines something ` +
      `the module does not export (unreachable, and a test arranging on it is ` +
      `configuring nothing). A removed entry means real cleanup -- delete it from ` +
      `KNOWN_DEAD too.`,
    ).toEqual([...(KNOWN_DEAD[label] ?? [])].sort());
  });

  it.each(CASES)('$label mocks every runtime export the module has, or names the gap', ({ label, real, mock }) => {
    // The mirror image of the case above, added 2026-09-16.
    const missing = Object.keys(real).filter((k) => !(k in mock)).sort();
    expect(
      missing,
      `${label}: gap set changed. A NEW entry means the module exports something this ` +
      `factory does not mock, so any suite routing through it throws at call time. A ` +
      `REMOVED entry means the gap closed -- delete it from KNOWN_GAPS too. ` +
      `Measured gap now: ${JSON.stringify(missing)}`,
    ).toEqual([...(KNOWN_GAPS[label] ?? [])].sort());
  });

  it('every case has at least one live key, so an empty mock cannot pass by defining nothing', () => {
    for (const c of CASES) {
      const live = Object.keys(c.mock).filter((k) => k in c.real);
      expect(live.length, `${c.label} defines no live export at all`).toBeGreaterThan(0);
    }
  });

  // ── The gap list is a COVERAGE map, not a parking lot ────────────────────
  //
  // `KNOWN_GAPS` is asserted for equality above, so it is accurate. What it did not say is
  // which of its names are REACHABLE: a gap name with a production caller is a call that a
  // suite routing through this factory would hit as `undefined`.
  //
  // That distinction is not academic. In round 52, `createCategoryScoped` sat on the retail
  // products gap list while `RetailPosScreen` was supposed to call it — and the screen never
  // called it at all, so a new retail category was never persisted. The gap and the defect
  // were the same omission: the factory's silence meant no test could make the call, so
  // nothing noticed the call was missing.
  //
  // This case does NOT fail on a reachable gap — plenty are legitimate and documented
  // per-entry in KNOWN_GAPS. It REQUIRES each one to be recorded here, so the next reader
  // sees "these gaps are live calls" rather than "these gaps are paperwork". Changing either
  // set fails the assertion and demands a visible edit.
  it('records which gap names are reachable from production code', () => {
    const REACHABLE: Record<string, string[]> = {
      '@/api/shifts   <- createShiftsApiMock': [
        'createCashPayoutScoped', 'getShiftReportScoped',
      ],
      '@/api/sales    <- createSalesApiMock': [
        'completeSaleWithResolvedShortfalls',
        'overrideCartDeductionLocation', 'overrideLinePriceScoped',
        'previewPromotedTotalFromLinesScoped',
      ],
      '@/api/settings <- createSettingsApiMock': [
        'getDeploymentInfo', 'getHardwareSettingsScoped',
        'onSettingsUpdated', 'setSettingsScoped',
      ],
      '@/api/products <- createProductsApiMock': [
        'createCategoryScoped', 'deleteCategoryScoped', 'listWarehouseProductsAtLocation',
        'productsClearImageScoped', 'productsListImagesScoped', 'productsSetImageScoped',
        'recordProductSearchScoped', 'updateCategoryScoped',
      ],
      '@/api/kds      <- createKdsApiMock': [
        'getKdsOrderLinesScoped', 'getKdsRoutingRulesScoped', 'listKdsDevicesScoped',
        'printKdsChitScoped', 'publishCourseFiredScoped', 'registerKdsDeviceScoped',
        'saveKdsRoutingRulesScoped', 'updateKdsLineItemStatusScoped', 'updateKdsOrderItemsScoped',
      ],
      '@/api/reports  <- createReportsApiMock': [
        'getBasketSizeTrend', 'getCategoryForecast', 'getCategoryPopularity',
        'getCategoryPopularityTrend', 'getCustomerSplit', 'getDiscountsSummary',
        'getHourlyOccupancy', 'getInventoryTrend', 'getInventoryTurnover',
        'getPaymentMethodBreakdown', 'getSaleLineMarginsScoped', 'getTableTurnover',
        'getVoidedItems', 'getVoidedSalesSummary',
      ],
      '@/api/hardware <- createHardwareApiMock': [
        'discoverHardwareScoped', 'displayClearScoped', 'displayShowScoped',
        'listDisplaysScoped', 'listScannersScoped', 'openCashDrawerScoped',
        'printEdcSettlementSlipScoped', 'printKasbonSettlementSlipScoped',
        'printReceiptScoped', 'printSalesReceiptScoped', 'readScaleWeightScoped',
        'startScannerScoped', 'stopScannerScoped',
      ],
      '@/api/customers <- createRetailCustomersApiMock': [
        'getCustomerHistoryScoped', 'searchCustomersScoped',
      ],
      // The retail currency factory lists pure helpers as gaps too, and production calls
      // them — the exchange-rate screen formats and converts through this module.
      '@/api/currency <- createRetailCurrencyApiMock': [
        'convertMinorUnits', 'createExchangeRateScoped', 'deleteExchangeRateScoped',
        'exchangeRateToDecimal', 'formatExchangeRate', 'getLatestExchangeRateScoped',
        'reciprocalMillionths',
      ],
      // The retail products factory is missing five more names that production DOES call,
      // all of them from EditProductModal and the warehouse console.
      '@/api/products <- createRetailProductsApiMock': [
        'deleteCategoryScoped', 'listWarehouseProductsAtLocation',
        'productsClearImageScoped', 'productsListImagesScoped', 'productsSetImageScoped',
        'updateCategoryScoped',
      ],
    };

    const measured: Record<string, string[]> = {};
    for (const [label, names] of Object.entries(KNOWN_GAPS)) {
      const reachable = names.filter((name) => productionCallers.has(name)).sort();
      if (reachable.length) measured[label] = reachable;
    }
    const expected: Record<string, string[]> = {};
    for (const [label, names] of Object.entries(REACHABLE)) {
      if (names.length) expected[label] = [...names].sort();
    }
    expect(
      measured,
      'the set of REACHABLE gap names changed. A name appearing here means a production ' +
      'component calls something this factory does not mock, so any suite routing through ' +
      'it hits `undefined` at that call — see the round-52 retail category case. A name ' +
      'disappearing means the caller went away or the factory gained the key; update the ' +
      'gap list and this map together.',
    ).toEqual(expected);
  });
});
