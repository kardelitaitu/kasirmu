// ── Reports: revenue, popularity, heatmap, alerts, breakdowns,
//    menu engineering, margins, custom report builder ──────────────
//
// Specta (2026-12-25): DTO types and command functions are generated
// from Rust (ui/src/api/generated/tablet.ts — both shells register the
// same 25 report commands with identical signatures). Generated calls
// route through loggedInvoke. Do not hand-mirror these DTOs here.
// Response DTOs re-export the generated `_Serialize` shape where specta
// splits it; the custom-report request re-exports `_Deserialize`.
// Float fields generate as `number | null` (JSON has no NaN/Infinity);
// the old hand interfaces claimed plain `number`.
// `MenuQuadrant` stays hand-declared: it is a UI-local classification
// the screen computes from medians, not a wire shape.

import { commands } from './generated/tablet';
import type {
  BasketSizeRow as GeneratedBasketSizeRow,
  BasketTrendRow as GeneratedBasketTrendRow,
  CategoryBreakdownRow_Serialize,
  CategoryForecastRow_Serialize,
  CategoryPopularityRow_Serialize,
  CategoryTopProduct as GeneratedCategoryTopProduct,
  CategoryTrendPoint_Serialize,
  CustomReportRequest_Deserialize,
  CustomReportResponse as GeneratedCustomReportResponse,
  CustomerSplitRow as GeneratedCustomerSplitRow,
  DailyRevenueRow as GeneratedDailyRevenueRow,
  DiscountCodeRow as GeneratedDiscountCodeRow,
  DiscountsSummaryRow as GeneratedDiscountsSummaryRow,
  HourlyHeatmapRow as GeneratedHourlyHeatmapRow,
  HourlyOccupancyRow as GeneratedHourlyOccupancyRow,
  InventoryTrendRow as GeneratedInventoryTrendRow,
  InventoryTurnoverRow as GeneratedInventoryTurnoverRow,
  LowStockAlert as GeneratedLowStockAlert,
  MenuEngineeringResult as GeneratedMenuEngineeringResult,
  MenuEngineeringRow as GeneratedMenuEngineeringRow,
  MonthlyRevenueRow as GeneratedMonthlyRevenueRow,
  PaymentMethodRow as GeneratedPaymentMethodRow,
  PiutangCollectionRow as GeneratedPiutangCollectionRow,
  SaleLineMargin,
  TableTurnoverRow as GeneratedTableTurnoverRow,
  TopProductRow as GeneratedTopProductRow,
  VoidedItemRow as GeneratedVoidedItemRow,
  VoidedSummaryRow as GeneratedVoidedSummaryRow,
  WeeklyRevenueRow as GeneratedWeeklyRevenueRow,
} from './generated/tablet';

/** Daily revenue aggregate for a date range. */
export type DailyRevenueRow = GeneratedDailyRevenueRow;
/** Weekly revenue aggregate for a date range. */
export type WeeklyRevenueRow = GeneratedWeeklyRevenueRow;
/** Monthly revenue aggregate for a date range. */
export type MonthlyRevenueRow = GeneratedMonthlyRevenueRow;
/** Top-selling product within a date range. */
export type TopProductRow = GeneratedTopProductRow;
/** Sales volume by day-of-week and hour for heatmap visualisation. */
export type HourlyHeatmapRow = GeneratedHourlyHeatmapRow;
/** A product whose stock has fallen below the configured threshold. */
export type LowStockAlert = GeneratedLowStockAlert;
/** Sales breakdown by product category. */
export type CategoryBreakdownRow = CategoryBreakdownRow_Serialize;
/** A per-category next-period demand forecast derived from the trend series. */
export type CategoryForecastRow = CategoryForecastRow_Serialize;
/** One (period, category) point of the popularity trend series. */
export type CategoryTrendPoint = CategoryTrendPoint_Serialize;
/** One product inside a category's popularity leaderboard. */
export type CategoryTopProduct = GeneratedCategoryTopProduct;
/** Per-category popularity standings (ADR #37 per-category evolution). */
export type CategoryPopularityRow = CategoryPopularityRow_Serialize;
/** Revenue split by payment method for a date range. */
export type PaymentMethodRow = GeneratedPaymentMethodRow;
/** Receivable repayments collected in a date range, split by tender. */
export type PiutangCollectionRow = GeneratedPiutangCollectionRow;
/** Voided-sale totals for a date range. */
export type VoidedSummaryRow = GeneratedVoidedSummaryRow;
/** One product line found on voided sales. */
export type VoidedItemRow = GeneratedVoidedItemRow;
/** Average basket size for a date range. */
export type BasketSizeRow = GeneratedBasketSizeRow;
/** Basket size (mean line count) for one completed-sales day. */
export type BasketTrendRow = GeneratedBasketTrendRow;
/** New vs returning customer counts for a date range. */
export type CustomerSplitRow = GeneratedCustomerSplitRow;
/** One discount code's redemption count. */
export type DiscountCodeRow = GeneratedDiscountCodeRow;
/** Discount usage summary for a date range. */
export type DiscountsSummaryRow = GeneratedDiscountsSummaryRow;
/** Stock-turnover snapshot for the active store. */
export type InventoryTurnoverRow = GeneratedInventoryTurnoverRow;
/** Units sold per day (inventory trend line). */
export type InventoryTrendRow = GeneratedInventoryTrendRow;
/** Completed table-bound orders per day (restaurant table turnover). */
export type TableTurnoverRow = GeneratedTableTurnoverRow;
/** Completed table-bound orders per hour of day (restaurant occupancy). */
export type HourlyOccupancyRow = GeneratedHourlyOccupancyRow;
/** A single product row in the menu engineering report. */
export type MenuEngineeringRow = GeneratedMenuEngineeringRow;
/** Menu engineering quadrant classification based on volume and margin (UI-local). */
export type MenuQuadrant = 'Star' | 'Plowhorse' | 'Puzzle' | 'Dog';
/** Menu engineering result with rows and median thresholds for quadrant classification. */
export type MenuEngineeringResult = GeneratedMenuEngineeringResult;
/** One enriched sale line with cost and margin figures (HPP). */
export type SaleLineMarginDto = SaleLineMargin;
/** Request payload for the custom report builder. */
export type CustomReportRequest = CustomReportRequest_Deserialize;
/** Response from the custom report builder — generic grid for table/CSV. */
export type CustomReportResponse = GeneratedCustomReportResponse;

/** Get daily revenue aggregates for a date range in the active store. */
export const getDailyRevenue = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<DailyRevenueRow[]> =>
  commands.getDailyRevenueScoped(sessionToken ?? '', startDate, endDate);

/** Get weekly revenue aggregates for a date range in the active store. */
export const getWeeklyRevenue = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<WeeklyRevenueRow[]> =>
  commands.getWeeklyRevenueScoped(sessionToken ?? '', startDate, endDate);

/** Get monthly revenue aggregates for a date range in the active store. */
export const getMonthlyRevenue = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<MonthlyRevenueRow[]> =>
  commands.getMonthlyRevenueScoped(sessionToken ?? '', startDate, endDate);

/** Get top-selling products for a date range in the active store, ranked by
 * `orderBy` — `'revenue'` (default) or `'profit'` (gross profit). */
export const getTopProducts = (
  startDate: string,
  endDate: string,
  limit: number,
  sessionToken: string,
  orderBy: 'revenue' | 'profit' = 'revenue',
): Promise<TopProductRow[]> =>
  commands.getTopProductsScoped(sessionToken ?? '', startDate, endDate, limit, orderBy);

/** Get per-category popularity standings for the active store. */
export const getCategoryPopularity = (
  sessionToken: string,
  topPerCategory = 3,
): Promise<CategoryPopularityRow[]> =>
  commands.getCategoryPopularityScoped(sessionToken ?? '', topPerCategory);

/** Get the next-period demand forecast per top category. */
export const getCategoryForecast = (
  sessionToken: string,
  startDate: string,
  endDate: string,
  granularity: 'daily' | 'weekly' | 'monthly',
  topCategories = 5,
): Promise<CategoryForecastRow[]> =>
  commands.getCategoryForecastScoped(sessionToken ?? '', startDate, endDate, granularity, topCategories);

/** Get the per-period popularity trend for the top categories. */
export const getCategoryPopularityTrend = (
  sessionToken: string,
  startDate: string,
  endDate: string,
  granularity: 'daily' | 'weekly' | 'monthly',
  topCategories = 5,
): Promise<CategoryTrendPoint[]> =>
  commands.getCategoryPopularityTrendScoped(sessionToken ?? '', startDate, endDate, granularity, topCategories);

/** Get hourly sales heatmap data for a date range in the active store. */
export const getHourlyHeatmap = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<HourlyHeatmapRow[]> =>
  commands.getHourlyHeatmapScoped(sessionToken ?? '', startDate, endDate);

/** Get products with stock levels below a given threshold in the active store. */
export const getLowStockAlerts = (
  threshold: number,
  sessionToken: string,
): Promise<LowStockAlert[]> => commands.getLowStockAlertsScoped(sessionToken ?? '', threshold);

/** Get sales breakdown by product category for a date range in the active store. */
export const getCategoryBreakdown = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<CategoryBreakdownRow[]> =>
  commands.getCategoryBreakdownScoped(sessionToken ?? '', startDate, endDate);

/** Revenue split by payment method for a date range in the active store. */
export const getPaymentMethodBreakdown = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<PaymentMethodRow[]> =>
  commands.getPaymentMethodBreakdownScoped(sessionToken ?? '', startDate, endDate);

/**
 * Receivable repayments collected in a date range, split by tender.
 * Deliberately SEPARATE from `getPaymentMethodBreakdown`, which reports
 * what was SOLD and therefore excludes `pay_later`.
 */
export const getPiutangCollections = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<PiutangCollectionRow[]> =>
  commands.getPiutangCollectionsScoped(sessionToken ?? '', startDate, endDate);

/** Voided-sale totals for a date range in the active store. */
export const getVoidedSalesSummary = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<VoidedSummaryRow[]> =>
  commands.getVoidedSalesSummaryScoped(sessionToken ?? '', startDate, endDate);

/** One product line found on voided sales. */
export const getVoidedItems = (
  startDate: string,
  endDate: string,
  sessionToken: string,
  limit = 5,
): Promise<VoidedItemRow[]> =>
  commands.getVoidedItemsScoped(sessionToken ?? '', startDate, endDate, limit);

/** Average basket size for a date range in the active store. */
export const getBasketSize = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<BasketSizeRow> => commands.getBasketSizeScoped(sessionToken ?? '', startDate, endDate);

/** Basket size (mean line count) for one completed-sales day. */
export const getBasketSizeTrend = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<BasketTrendRow[]> =>
  commands.getBasketSizeTrendScoped(sessionToken ?? '', startDate, endDate);

/** New vs returning customer counts for a date range in the active store. */
export const getCustomerSplit = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<CustomerSplitRow> =>
  commands.getCustomerSplitScoped(sessionToken ?? '', startDate, endDate);

/** Discount usage summary for a date range in the active store. */
export const getDiscountsSummary = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<DiscountsSummaryRow> =>
  commands.getDiscountsSummaryScoped(sessionToken ?? '', startDate, endDate);

/**
 * Stock-turnover snapshot for the active store. `locationId` is an
 * `inventory_locations` id (a UUID), never a location-PROFILE id such
 * as `"default"`; pass `""` for the whole store.
 */
export const getInventoryTurnover = (
  startDate: string,
  endDate: string,
  sessionToken: string,
  locationId: string,
): Promise<InventoryTurnoverRow> =>
  commands.getInventoryTurnoverScoped(sessionToken ?? '', startDate, endDate, locationId);

/** Units sold per day (inventory trend line) for the active store. */
export const getInventoryTrend = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<InventoryTrendRow[]> =>
  commands.getInventoryTrendScoped(sessionToken ?? '', startDate, endDate);

/** Completed table-bound orders per day (restaurant table turnover). */
export const getTableTurnover = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<TableTurnoverRow[]> =>
  commands.getTableTurnoverScoped(sessionToken ?? '', startDate, endDate);

/** Completed table-bound orders per hour of day (restaurant occupancy curve). */
export const getHourlyOccupancy = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<HourlyOccupancyRow[]> =>
  commands.getHourlyOccupancyScoped(sessionToken ?? '', startDate, endDate);

/** Get menu engineering data for the active store and date range. */
export const getMenuEngineering = (
  startDate: string,
  endDate: string,
  sessionToken: string,
): Promise<MenuEngineeringResult> =>
  commands.getMenuEngineeringScoped(sessionToken ?? '', startDate, endDate);

/** Get per-line cost and margin for a single sale (ADR #36 HPP exposure). */
export const getSaleLineMarginsScoped = (
  sessionToken: string,
  saleId: string,
): Promise<SaleLineMarginDto[]> => commands.getSaleLineMarginsScoped(sessionToken ?? '', saleId);

/** Build a custom report for the active store. */
export const buildCustomReport = (
  request: CustomReportRequest,
  sessionToken: string,
): Promise<CustomReportResponse> =>
  commands.buildCustomReportScoped(sessionToken ?? '', request);
