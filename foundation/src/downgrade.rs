//! Downgrade assessment — which existing resources exceed a (lower)
//!
//! Lives in `foundation` since 2026-12-31 (core-ceiling extraction);
//! pure assessment over a tier and counts. `kasirmu_core::downgrade`
//! re-exports this module.
//! subscription tier's quotas.
//!
//! When a tenant's plan is downgraded, or a paid tier lapses to Free,
//! resources already created above the new tier's quota must be kept
//! readable and surfaced to the owner rather than silently deleted
//! (adopted §J — `todo-global-saas-2.md` §"Downgrade behavior"). The
//! creation-time gates (`Store::enforce_location_quota`,
//! `enforce_terminal_quota`, `enforce_warehouse_quota`,
//! `enforce_staff_quota`, `enforce_product_quota`) already block *new*
//! resources once a cap is reached; POS registers additionally get the
//! suspend/restore path (`Store::suspend_surplus_instances`, ADR #5
//! Phase 3c). What was missing is the complementary, tenant-level
//! question this module answers: given the effective (post-change) tier
//! and the current per-dimension counts, **which dimensions are over
//! quota and by how much** — the detection layer an owner-facing
//! "archive or upgrade" remediation view consumes.
//!
//! # Two thresholds, deliberately distinguished
//!
//! - **Over quota** (`current > limit`) — the tenant is *above* the cap
//!   and holds resources that must be archived or the plan upgraded.
//!   This is the §J "mark resources above the new quota as `over_quota`"
//!   condition and what [`QuotaUsage::is_over_quota`](crate::downgrade::QuotaUsage::is_over_quota) reports.
//! - **At the cap** (`current == limit`) — fully compliant, but the next
//!   creation is blocked. Reported by [`QuotaUsage::blocks_creation`](crate::downgrade::QuotaUsage::blocks_creation) so
//!   a UI can distinguish "remove some" from "you can't add more".
//!
//! An unlimited tier (`limit == None`) is never over quota and never
//! blocks creation.
//!
//! # Scope
//!
//! Only globally-countable dimensions are assessed here. KDS screens are
//! capped per location (`max_kds_screens`, checked against
//! `count_active_kds_instances(store_id)` during topology Apply) and are
//! owned by the workspace/topology path, so they are intentionally not a
//! tenant-global row in this report.

use serde::Serialize;

use crate::subscription_tier::SubscriptionTier;

/// A quota-governed resource category assessable at the tenant (global)
/// level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum QuotaDimension {
    /// Location profiles (`max_locations`).
    Locations,
    /// Registered POS terminals (`max_pos_instances`).
    PosRegisters,
    /// Active warehouse inventory locations (`max_warehouses`).
    Warehouses,
    /// Active staff users, owner excluded (`max_staff_users`).
    Staff,
    /// Products / menu items (`max_products`).
    Products,
    /// KDS screens **in one location** (`max_kds_screens`).
    ///
    /// Deliberately absent from [`DIMENSION_ORDER`], so it never appears in a
    /// tenant-global [`QuotaUsage`] row: KDS screens are capped per location and
    /// there is no honest tenant-global number for them. Summing screens across
    /// stores against a per-store cap would report a tenant as over quota for
    /// something no single store exceeded, which is the reasoning already
    /// recorded at the top of this module for why KDS is excluded from `evaluate`.
    ///
    /// It exists so a per-location marker row can name its own dimension without
    /// pretending to be one of the five global ones. `limit_for` answers the
    /// per-store cap; [`QuotaCounts::get`] has no count for it, because the count
    /// lives in each store's own database.
    KdsScreens,
    /// Topology nodes (workspace instances) aggregated across one store, as
    /// named by that store's over-quota marker row (`topology_nodes`).
    ///
    /// Read-computed marker only — never persisted; persist_over_quota_markers
    /// wipes unknown rows (clear-then-insert) and gate logic refuses this
    /// dimension.
    ///
    /// There is no tier cap for this dimension: [`Self::limit_for`] answers
    /// `None` ALWAYS — the constraint is the SUM of the per-location caps
    /// (`max_pos_instances` + `max_warehouses` + `max_kds_screens`), computed
    /// at read time from each store's own database by the marker fan-out.
    /// Like [`QuotaDimension::KdsScreens`], it is absent from
    /// [`DIMENSION_ORDER`] (there is no honest tenant-global row for it) and
    /// [`QuotaCounts::get`] carries no count for it.
    TopologyNodes,
}

impl QuotaDimension {
    /// Stable machine key for the dimension (matches the serde form).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Locations => "locations",
            Self::PosRegisters => "pos_registers",
            Self::Warehouses => "warehouses",
            Self::Staff => "staff",
            Self::Products => "products",
            // Machine key for per-location KDS marker rows; round-trips with
            // [`QuotaDimension::from_key`], which is what lets the persisted-marker
            // reader tell a known row from an unknown one.
            Self::KdsScreens => "kds_screens",
            // Machine key for the per-store topology-node marker rows; same
            // round-trip contract, so the read fan-out's rows parse back.
            Self::TopologyNodes => "topology_nodes",
        }
    }

    /// The tier's cap for this dimension, or `None` when unlimited.
    ///
    /// Single source of truth pairing [`QuotaCounts`]'s field order with
    /// the `SubscriptionTier::max_*` accessors, so [`evaluate`] and any
    /// future caller agree on which limit governs which count.
    pub fn limit_for(self, tier: &SubscriptionTier) -> Option<i64> {
        match self {
            Self::Locations => tier.max_locations(),
            Self::PosRegisters => tier.max_pos_instances(),
            Self::Warehouses => tier.max_warehouses(),
            Self::Staff => tier.max_staff_users(),
            Self::Products => tier.max_products(),
            // The per-location cap, meaningful only once the caller knows which
            // location it is asking about. Reached by the per-location fan-out,
            // never by `evaluate` — see the variant doc.
            Self::KdsScreens => tier.max_kds_screens(),
            // No tier cap — None ALWAYS (owner ruling: topology nodes are a
            // marker-only dimension riding the existing per-location caps).
            // The constraint is the SUM of per-location caps, computed at
            // read time; `evaluate` can therefore never assess this
            // dimension and no creation gate ever consults a limit for it.
            Self::TopologyNodes => None,
        }
    }

    /// Inverse of [`Self::as_str`]. Needed to read a persisted marker row back,
    /// where the dimension is stored as its machine key.
    ///
    /// `None` for a key this build does not know, rather than a guess: the marker
    /// table has no CHECK constraint on `dimension`, so a row written by a newer
    /// version or by hand must be skipped by the reader instead of coerced into a
    /// dimension whose limits it does not obey. A marker that lies is worse than
    /// no marker.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "locations" => Some(Self::Locations),
            "pos_registers" => Some(Self::PosRegisters),
            "warehouses" => Some(Self::Warehouses),
            "staff" => Some(Self::Staff),
            "products" => Some(Self::Products),
            "kds_screens" => Some(Self::KdsScreens),
            "topology_nodes" => Some(Self::TopologyNodes),
            _ => None,
        }
    }
}

/// The canonical order in which dimensions appear in a report. Stable so
/// the UI can render without re-sorting and tests can index positionally.
pub const DIMENSION_ORDER: [QuotaDimension; 5] = [
    QuotaDimension::Locations,
    QuotaDimension::PosRegisters,
    QuotaDimension::Warehouses,
    QuotaDimension::Staff,
    QuotaDimension::Products,
];

/// Current counts for every assessable dimension, gathered by the caller
/// (see `Store::assess_downgrade` for the live-table gatherer).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuotaCounts {
    /// Active location profiles.
    pub locations: i64,
    /// Registered POS terminals.
    pub pos_registers: i64,
    /// Active warehouse inventory locations.
    pub warehouses: i64,
    /// Active staff users (owner excluded).
    pub staff: i64,
    /// Products in the catalog.
    pub products: i64,
}

impl QuotaCounts {
    /// The count for one dimension.
    pub fn get(&self, dimension: QuotaDimension) -> i64 {
        match dimension {
            QuotaDimension::Locations => self.locations,
            QuotaDimension::PosRegisters => self.pos_registers,
            QuotaDimension::Warehouses => self.warehouses,
            QuotaDimension::Staff => self.staff,
            QuotaDimension::Products => self.products,
            // No field to read. A tenant-global count of KDS screens is not a
            // meaningful quantity (the cap is per location), and the rows live in
            // each store's own database rather than this one, so there is nothing
            // `QuotaCounts` could hold. 0 is the honest empty answer for a
            // structure that never carries this dimension; `evaluate` cannot reach
            // it because `DIMENSION_ORDER` omits it.
            QuotaDimension::KdsScreens => 0,
            // Same reasoning as KdsScreens: there is no tenant-global count
            // field — each store's non-archived instance count lives in that
            // store's own database and is gathered by the read fan-out. 0 is
            // the honest empty answer for a structure that never carries this
            // dimension; `evaluate` cannot reach it because `DIMENSION_ORDER`
            // omits it.
            QuotaDimension::TopologyNodes => 0,
        }
    }
}

/// One dimension's quota status: its cap, current usage, and derived
/// over-quota / at-cap verdicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
pub struct QuotaUsage {
    /// The dimension this row describes.
    pub dimension: QuotaDimension,
    /// The tier's cap for this dimension, or `None` for unlimited.
    pub limit: Option<i64>,
    /// Current usage count.
    pub current: i64,
}

impl QuotaUsage {
    /// True when usage is strictly above a finite cap — the tenant holds
    /// resources that must be archived or the plan upgraded (§J). An
    /// unlimited tier (`limit == None`) is never over quota.
    pub fn is_over_quota(&self) -> bool {
        matches!(self.limit, Some(limit) if self.current > limit)
    }

    /// True when usage is at or above a finite cap — exactly the
    /// condition the matching `enforce_*_quota` gate uses to reject the
    /// next creation. Includes the strictly-over case.
    pub fn blocks_creation(&self) -> bool {
        matches!(self.limit, Some(limit) if self.current >= limit)
    }

    /// True when the tier does not include this dimension **at all**: a zero
    /// cap with nothing in it.
    ///
    /// [`blocks_creation`](Self::blocks_creation) is still true here — the next
    /// creation would be refused, which is exactly right for a creation gate.
    /// It is the wrong answer for the owner-facing remediation markers
    /// (`Store::persist_over_quota_markers`, `per_location_over_quota_rows`):
    /// with nothing to archive there is no "at the cap" state to report, and
    /// emitting one would put a permanent row on every tenant of every tier
    /// that does not include the dimension — the warehouse workspace below
    /// Premium (owner ruling 2026-09-29) and KDS below Pro.
    #[must_use]
    pub fn is_unincluded_dimension(&self) -> bool {
        self.limit == Some(0) && self.current == 0
    }

    /// How far past the cap the tenant already is (`current - limit`),
    /// or 0 when not over quota. This is the number of resources the
    /// owner must archive — or the upgrade delta — to return to within
    /// quota.
    pub fn excess(&self) -> i64 {
        match self.limit {
            Some(limit) if self.current > limit => self.current - limit,
            _ => 0,
        }
    }
}

/// One persisted over-quota marker for a single resource or tenant-global
/// dimension (section J remediation). Store::persist_over_quota_markers is the
/// writer; the owner-facing view reads these instead of recomputing the
/// assessment on every render.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct OverQuotaMarker {
    /// The specific resource in excess, or the tenant id for a tenant-global
    /// dimension marker.
    pub resource_id: String,
    /// The kind of resource (warehouse, pos_register, location, staff,
    /// product, kds_screen, etc). For a tenant-global dimension marker this
    /// equals dimension.
    pub resource_type: String,
    /// The quota dimension this marker belongs to (serde snake_case).
    pub dimension: QuotaDimension,
    /// Whether the resource is strictly over quota or merely at the cap.
    pub severity: OverQuotaSeverity,
    /// The tier cap, or None when unlimited.
    pub limit: Option<i64>,
    /// The current usage count contributing to this marker.
    pub current: i64,
    /// RFC 3339 timestamp the marker was last (re)computed.
    pub marked_at: String,
}

/// How far past (or up against) the cap an OverQuotaMarker resource is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum OverQuotaSeverity {
    /// current > limit - the resource must be archived or the plan upgraded.
    Over,
    /// current == limit - fully compliant, but the next creation is blocked.
    At,
}

/// The full downgrade assessment for one tier: every dimension's usage
/// plus convenience aggregates for the owner-facing view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct OverQuotaReport {
    /// Machine tier key (`free` / `plus` / `pro` / `premium` / `enterprise`).
    pub tier_key: String,
    /// Human-readable tier name.
    pub tier_name: String,
    /// Per-dimension usage, in [`DIMENSION_ORDER`].
    pub usages: Vec<QuotaUsage>,
    /// Persisted over-quota markers (see OverQuotaMarker). Mirrors usages for
    /// the 5 tenant-global dimensions and additionally carries per-resource
    /// markers written by persist_over_quota_markers.
    pub markers: Vec<OverQuotaMarker>,
}

impl OverQuotaReport {
    /// The dimensions strictly over quota (need remediation).
    pub fn over_quota_usages(&self) -> impl Iterator<Item = &QuotaUsage> {
        self.usages.iter().filter(|u| u.is_over_quota())
    }

    /// Whether any dimension is strictly over quota.
    pub fn is_over_quota(&self) -> bool {
        self.usages.iter().any(QuotaUsage::is_over_quota)
    }

    /// Total resources across all dimensions that must be archived (or
    /// the upgrade delta) to return fully within quota.
    pub fn total_excess(&self) -> i64 {
        self.usages.iter().map(QuotaUsage::excess).sum()
    }

    /// Look up one dimension's usage row, if present.
    pub fn usage(&self, dimension: QuotaDimension) -> Option<&QuotaUsage> {
        self.usages.iter().find(|u| u.dimension == dimension)
    }
}

/// Assess the current counts against a tier's quotas.
///
/// Pure and DB-free: the caller gathers [`QuotaCounts`] (see
/// `Store::assess_downgrade`). Dimensions are emitted in
/// [`DIMENSION_ORDER`].
#[must_use]
pub fn evaluate(tier: &SubscriptionTier, counts: &QuotaCounts) -> OverQuotaReport {
    let usages = DIMENSION_ORDER
        .iter()
        .map(|&dimension| QuotaUsage {
            dimension,
            limit: dimension.limit_for(tier),
            current: counts.get(dimension),
        })
        .collect();
    OverQuotaReport {
        tier_key: tier.tier_key().to_string(),
        tier_name: tier.name().to_string(),
        usages,
        markers: Vec::new(),
    }
}

#[cfg(test)]
#[path = "downgrade_tests.rs"]
mod tests;
