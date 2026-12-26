// ── Subscription capabilities (C2.2 in-app upgrade triggers) ─────────
//
// Specta migration: DTOs are generated from Rust (generated/tablet.ts;
// both shells register the same four doors — the tablet's native
// SubscriptionCapabilitiesDto is field-identical to the bridge twin).
// Generated calls route through loggedInvoke. Two UI narrowings ride on
// the generated shapes: `state` is the lifecycle union below (the wire
// type is plain string) and the verdict's `feature` is the known-key
// union. Wire truth the hand mirrors got wrong: the over-quota report
// is snake_case on the wire (`tier_key`, `resource_id`, `marked_at` —
// the Rust structs carry no camelCase rename), so the card and the
// dev-mock now read the fields the backend actually sends; the marker
// `dimension` is the generated QuotaDimension union, not a free string.

import { commands } from './generated/tablet';
import type {
  AvailabilityReason,
  FeatureVerdict_Serialize,
  OverQuotaMarker_Serialize,
  OverQuotaReport_Serialize,
  OverQuotaSeverity as GeneratedOverQuotaSeverity,
  QuotaUsage_Serialize,
  SubscriptionCapabilitiesDto_Serialize,
  VerdictDetail_Serialize,
} from './generated/tablet';

/**
 * Lifecycle state of the tenant subscription (todo-global-saas-1.md §B —
 * the one normalized contract across license server, Rust, and UI).
 * `loading` is the UI's own fetch phase; the backend never reports it.
 * `unavailable` means missing/tampered/unreadable data — entitlements are
 * Free-tier and every tier gate locks.
 */
export type SubscriptionLifecycleState =
  | 'active'
  | 'grace'
  | 'expired'
  | 'canceled'
  | 'paused'
  | 'revoked'
  | 'unavailable';

/**
 * The tenant's tier quotas, feature flags, and current usage (C2.2).
 * Generated from the Rust `SubscriptionCapabilitiesDto`; `state` is
 * narrowed to the lifecycle union the backend contract guarantees.
 * Every key is always emitted (Option fields serialize as explicit
 * `null`, never absent), so no field is optional here.
 */
export type SubscriptionCapabilities = Omit<SubscriptionCapabilitiesDto_Serialize, 'state'> & {
  state: SubscriptionLifecycleState;
};

/** Read the tenant's subscription capabilities (local, no network). */
export const getSubscriptionCapabilities = (): Promise<SubscriptionCapabilities> =>
  commands.getSubscriptionCapabilities() as Promise<SubscriptionCapabilities>;

/** A feature the availability resolver can explain (the wire keys, snake_case). */
export type AvailabilityFeatureKey =
  | 'supports_qris'
  | 'supports_analytics'
  | 'supports_loyalty'
  | 'supports_daily_dashboard'
  | 'supports_cloud_sync'
  | 'sales_history_days'
  | 'locations'
  | 'staff_users'
  | 'pos_instances'
  | 'warehouses';

/**
 * Why a feature is unavailable. `null` exactly when the feature is available.
 * The generated `AvailabilityReason` union (Rust serde snake_case).
 */
export type FeatureVerdictReason = AvailabilityReason | null;

/**
 * Renderable detail fields the UI surfaces directly, so it never re-derives a
 * message from the `reason` code. Every field is advisory — the verdict is
 * `available` plus `reason`, never a re-read of these. (Generated.)
 */
export type VerdictDetail = VerdictDetail_Serialize;

/**
 * The verdict for one feature — whether it is available and, if not, the
 * highest-precedence reason why. Generated from the Rust `FeatureVerdict`;
 * `feature` is narrowed to the known-key union.
 */
export type FeatureVerdict = Omit<FeatureVerdict_Serialize, 'feature' | 'reason' | 'detail'> & {
  feature: AvailabilityFeatureKey;
  reason: FeatureVerdictReason;
  detail: VerdictDetail;
};

/**
 * Explain why a feature is (un)available for the session. Session-gated on
 * `permissions::SETTINGS_READ`; returns an error for an unknown feature key.
 */
export const explainFeatureAvailability = (
  sessionToken: string,
  feature: AvailabilityFeatureKey,
): Promise<FeatureVerdict> =>
  commands.explainFeatureAvailabilityScoped(sessionToken, feature) as Promise<FeatureVerdict>;

// ── Over-quota report (§J downgrade remediation) ──────────────────────

/** One quota dimension's usage row (generated; snake_case wire).
 *  `limit: null` = unlimited; over is strictly current > limit. */
export type QuotaUsageRow = QuotaUsage_Serialize;

/** Severity of an over-quota marker (generated, serde snake_case). `over`
 *  = current strictly exceeds the cap (must remediate); `at` = current
 *  equals the cap (no new resource may be created until something is
 *  freed). */
export type OverQuotaSeverity = GeneratedOverQuotaSeverity;

/** One persisted over-quota marker (generated; snake_case wire).
 *
 *  Two shapes share this row type, told apart by `resource_type`:
 *  - a **tenant-global** marker, where `resource_type` equals `dimension` and
 *    `resource_id` is the tenant id (the five tracked dimensions); and
 *  - a **per-location** marker (section J B3), where `resource_type` is a
 *    resource kind (`kds_screen`, `warehouse`, `topology_node`) and
 *    `resource_id` is the **store id**, so the row carries the target its own
 *    remediation action needs.
 *
 *  Per-location rows are computed at read time by visiting each store
 *  database; only the tenant-global ones are persisted. Use
 *  `isPerLocationMarker` rather than comparing `resource_id` to a tenant id. */
export type OverQuotaMarkerRow = OverQuotaMarker_Serialize;

/** The tenant-level over-quota assessment (generated; snake_case wire).
 *  `markers` stays optional for backward-compatibility with older desktop
 *  builds; the card degrades gracefully when absent. */
export type OverQuotaReport = Omit<OverQuotaReport_Serialize, 'markers'> & {
  markers?: OverQuotaMarkerRow[];
};

/** Resource kinds that are capped per location rather than per tenant (section J
 *  B3). Anything else in `markers` is a tenant-global dimension marker. */
const PER_LOCATION_RESOURCE_TYPES: readonly string[] = [
  'kds_screen',
  'warehouse',
  // The per-store aggregate row (marker S3): non-archived instances against
  // the SUM of the per-location caps, over when ≥1 instance was
  // quota-suspended. Read-computed by the desktop fan-out, never persisted.
  'topology_node',
];

/** Whether a marker row describes one location rather than the whole tenant. */
export function isPerLocationMarker(row: OverQuotaMarkerRow): boolean {
  return PER_LOCATION_RESOURCE_TYPES.includes(row.resource_type);
}

/** The per-location marker rows of a report, in the order the fan-out produced
 *  them (by store, then dimension). Empty when no location is over or at a cap —
 *  which is a real answer, not a failure to measure: the fan-out visits every
 *  store database that exists and skips only those that do not. */
export function perLocationMarkers(report: OverQuotaReport | null): OverQuotaMarkerRow[] {
  if (!report?.markers) return [];
  return report.markers.filter(isPerLocationMarker);
}

/** Whether a usage row is strictly over its cap (needs remediation). */
export const isOverQuota = (row: QuotaUsageRow): boolean =>
  row.limit !== null && row.current > row.limit;

/** Resources to archive (or the upgrade delta) for one dimension. */
export const excessOf = (row: QuotaUsageRow): number =>
  row.limit !== null && row.current > row.limit ? row.current - row.limit : 0;

/**
 * The owner-facing over-quota assessment (§J remediation view): which
 * resources exceed the effective tier's quota and by how much.
 * Read-only; session-gated on `permissions::SETTINGS_READ`.
 *
 * W6-C: calls the SCOPED variant — the same session token resolves the
 * tenant's store server-side and the backend re-checks SETTINGS_READ
 * fail-closed (ADR #7), instead of trusting the client to hit the right
 * tenant on the unscoped path. The unscoped `get_over_quota_report` door
 * is in the specta registry with no UI wrapper.
 */
export const getOverQuotaReport = (sessionToken: string): Promise<OverQuotaReport> =>
  commands.getOverQuotaReportScoped(sessionToken);
