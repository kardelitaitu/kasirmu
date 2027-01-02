//! First-run provisioning value types (ADR #56 §2.1–§2.4).
//!
//! Lives in `foundation` since 2027-01-01 (core-ceiling extraction): the
//! mode/kind vocabularies, the provisioning record shape, and the derived
//! first-run state are pure domain types with no database access. The
//! transactional provisioning itself stays in `kasirmu-core` (`db::
//! provisioning`), which re-exports these types so
//! `kasirmu_core::db::provisioning::…` paths are unchanged. `parse` returns
//! [`ValidationError`] with the identical field/message the core
//! `CoreError::Validation` carried; the existing `From` impl in core makes
//! `?` call sites unchanged.

use serde::{Deserialize, Serialize};

use crate::errors::ValidationError;

/// Which onboarding tier produced this terminal (ADR #56 §2.4).
///
/// `local` is the DEFAULT, not a fallback: the target deployment includes
/// merchants with unreliable connectivity, and a first run that demands the
/// network fails the merchant who most needs the product. `linked` adds the
/// identity step and is the only route to server-side enforcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ProvisioningMode {
    /// No network: a working OS and a sellable terminal.
    Local,
    /// Identity-linked: adds `tenant_id`, sync and topology.
    Linked,
}

impl ProvisioningMode {
    /// The stored keyword, matching the column CHECK constraint.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Linked => "linked",
        }
    }

    /// Parse a stored keyword; anything else is a validation error rather than
    /// a silently-unknown mode.
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        match raw {
            "local" => Ok(Self::Local),
            "linked" => Ok(Self::Linked),
            other => Err(ValidationError {
                field: "mode",
                message: format!("provisioning mode must be local or linked; got {other:?}"),
            }),
        }
    }
}

/// What kind of business trades at this location (ADR #56 §2.3 step 3).
///
/// Drives which default workspace types provisioning creates, because a
/// restaurant needs a kitchen display and a shop does not. Two variants rather
/// than the UI's six presets: the presets differ in *features* (which the
/// wizard owns) while only these two differ in *workspace topology*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum LocationKind {
    /// A shop: store POS, warehouse, admin.
    Retail,
    /// A restaurant or cafe: adds the kitchen display.
    Restaurant,
}

impl LocationKind {
    /// The workspace `type_key`s this kind creates, in creation order.
    ///
    /// Mirrors the `default-*` rows the migration used to seed
    /// (`20260813_init.sql:1505-1510`), minus the kinds a given location does
    /// not need: a store with no merchant should have no workspaces, and one
    /// with a merchant gets only the ones its trade requires.
    #[must_use]
    pub fn workspace_types(self) -> &'static [&'static str] {
        match self {
            Self::Retail => &["store-pos", "warehouse", "admin"],
            Self::Restaurant => &["restaurant-pos", "warehouse", "admin", "kds"],
        }
    }

    /// The stored keyword.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Restaurant => "restaurant",
        }
    }

    /// Parse a stored keyword; anything else is a validation error.
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        match raw {
            "retail" => Ok(Self::Retail),
            "restaurant" => Ok(Self::Restaurant),
            other => Err(ValidationError {
                field: "location_kind",
                message: format!("location kind must be retail or restaurant; got {other:?}"),
            }),
        }
    }
}

/// One terminal's provisioning record (ADR #56 §2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisioningRecord {
    /// Matches `terminals.device_id`, not the `terminals.id` surrogate: a
    /// replaced tablet keeps its id but changes its device.
    pub terminal_id: String,
    /// The licence server's tenant id. `None` for a `local` install — and
    /// deliberately NOT the local literal `'default'`, a different namespace.
    pub tenant_id: Option<String>,
    /// The `locations` row this terminal belongs to.
    pub location_id: Option<String>,
    /// The bootstrapped owner.
    pub owner_user_id: Option<String>,
    /// The credential this device authenticates to sync with.
    pub device_id: Option<String>,
    /// Which tier of §2.4 was used.
    pub mode: ProvisioningMode,
    /// RESIDENCY mirror — which deployment holds this tenant's data. Never a
    /// market anchor and never a country code; see the module docs.
    pub home_region: String,
    /// Audit timestamp.
    pub provisioned_at: String,
}

/// The derived first-run state (ADR #56 §2.1).
///
/// One value replaces the three booleans. Note what is NOT representable:
/// "setup completed but nothing provisioned" was reachable via the wizard's
/// Skip button and is now unrepresentable rather than merely guarded, because
/// the row cannot exist unless the whole transaction committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstRunState {
    /// No `provisioning` row for this terminal — render the provisioning flow.
    Unprovisioned,
    /// A row exists; the session decides which screen renders.
    Provisioned(ProvisioningRecord),
}

#[cfg(test)]
#[path = "provisioning_tests.rs"]
mod tests;
