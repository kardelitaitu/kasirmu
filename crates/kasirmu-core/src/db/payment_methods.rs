//! Local payment methods (regional slice 6).
//!
//! Owns `local_payment_methods` (`20260924_local_payment_methods.sql`): the
//! market's payment-rail surface — which rails exist, what they are called,
//! whether the site offers them — owned by the legal entity with
//! per-location overrides.
//!
//! Two deliberate separations, both tested:
//!
//! * **Tier separation.** `supports_qris` is a TIER capability (license-
//!   server feature grants / entitlements caps DTO). This module never
//!   imports an entitlement, no entitlement code reads these rows, and the
//!   read model carries no tier field — "the plan includes QRIS" and "this
//!   site offers QRIS" are different facts (.agents/archived/done-todo-global-saas-2.md: the
//!   pre-design state conflated them). Pinned from both directions by
//!   `payment_settings_carry_no_tier_answer` and
//!   `tier_capability_is_not_inferable_from_payment_settings`.
//! * **Credential separation.** The `parameters` JSON bag is per-rail
//!   MARKET metadata (e.g. display hints); it must NEVER carry gateway
//!   credentials — `payment_gateways` owns provider credentials and
//!   integration secrets. A rail can be market-enabled with no gateway
//!   configured. The write path rejects credential-shaped keys outright
//!   (belt-and-suspenders documentation-as-test, per the slice-6 ruling).
//!
//! Inheritance: the legal-entity row is the market default for a rail; a
//! location row overrides that rail — including `is_enabled = false`,
//! because "not offered at this site" is a FACT, not the absence of one
//! (a location disable survives an entity re-enable until the location row
//! itself is cleared, pinned by `location_disable_survives_entity_reenable`).
//!
//! RLS posture: tenant_id stamped from birth, RLS_EXEMPT like slice 5
//! (desktop-local writes; parent legal_entities still exempt).

use crate::{error::CoreError, regional::ConfigScope};
use rusqlite::OptionalExtension;
use rusqlite::params;
use serde::Serialize;

/// Credential-shaped parameter keys the write path rejects outright.
const FORBIDDEN_PARAMETER_FRAGMENTS: &[&str] = &[
    "credential",
    "secret",
    "api_key",
    "apikey",
    "token",
    "password",
    "private_key",
];

/// Validate that a parameters JSON bag carries no credential-shaped keys.
///
/// The bag is per-rail MARKET metadata; gateway credentials belong to
/// `payment_gateways`, never here. Fails closed: unparseable JSON is also
/// rejected (a malformed bag could smuggle a credential past a JSON-aware
/// reviewer).
fn validate_parameters_bag(raw: &str) -> Result<(), CoreError> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|err| CoreError::Validation {
            field: "parameters",
            message: format!("parameters must be a JSON object: {err}"),
        })?;
    let serde_json::Value::Object(map) = &value else {
        return Err(CoreError::Validation {
            field: "parameters",
            message: "parameters must be a JSON object".into(),
        });
    };
    for key in map.keys() {
        let lower = key.to_ascii_lowercase();
        for fragment in FORBIDDEN_PARAMETER_FRAGMENTS {
            if lower.contains(fragment) {
                return Err(CoreError::Validation {
                    field: "parameters",
                    message: format!(
                        "parameter key {key:?} looks like a gateway credential — payment_gateways owns credentials, not the market rail surface"
                    ),
                });
            }
        }
    }
    Ok(())
}

/// One effective payment rail for a location, with its provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EffectivePaymentRail {
    /// Stable rail code (e.g. `qris`, `va-bca`, `ewallet-ovo`).
    pub rail_code: String,
    /// Display label.
    pub label: String,
    /// Whether the site offers the rail.
    pub is_enabled: bool,
    /// Who answered: the market default (legal entity) or the site
    /// (location) override.
    pub scope: ConfigScope,
    /// Per-rail market metadata (JSON object). Never credentials.
    pub parameters: String,
}

impl crate::db::Store<'_> {
    /// Replace the full rail set for one scope (a legal entity's market
    /// default list, or a location's override list) — the card's whole-list
    /// write, transactional.
    ///
    /// Rails absent from `rails` are DELETED for the scope (the card edits
    /// the whole list, so removal is expressed by omission). Every rail is
    /// validated before the transaction opens: rail code and label non-
    /// empty, parameters a credential-free JSON object.
    #[allow(clippy::too_many_arguments)]
    pub fn replace_local_payment_methods(
        &self,
        scope_type: &str,
        scope_id: &str,
        rails: &[NewPaymentRail],
        now: &str,
    ) -> Result<(), CoreError> {
        if scope_type != "legal_entity" && scope_type != "location" {
            return Err(CoreError::Validation {
                field: "scope_type",
                message: format!("scope_type must be legal_entity or location; got {scope_type:?}"),
            });
        }
        for rail in rails {
            if rail.rail_code.trim().is_empty() {
                return Err(CoreError::Validation {
                    field: "rail_code",
                    message: "rail_code must not be blank".into(),
                });
            }
            if rail.label.trim().is_empty() {
                return Err(CoreError::Validation {
                    field: "label",
                    message: "label must not be blank".into(),
                });
            }
            validate_parameters_bag(&rail.parameters)?;
        }
        let mut seen = std::collections::HashSet::new();
        for rail in rails {
            if !seen.insert(rail.rail_code.to_ascii_lowercase()) {
                return Err(CoreError::Validation {
                    field: "rail_code",
                    message: format!(
                        "duplicate rail_code in the submitted set: {:?}",
                        rail.rail_code
                    ),
                });
            }
        }

        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM local_payment_methods WHERE scope_type = ?1 AND scope_id = ?2",
            params![scope_type, scope_id],
        )?;
        for rail in rails {
            tx.execute(
                "INSERT INTO local_payment_methods
                     (id, tenant_id, scope_type, scope_id, rail_code, label,
                      is_enabled, parameters, created_at, updated_at)
                 VALUES (?1, 'default', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![
                    uuid::Uuid::now_v7().to_string(),
                    scope_type,
                    scope_id,
                    rail.rail_code.trim(),
                    rail.label.trim(),
                    rail.is_enabled,
                    rail.parameters,
                    now,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The effective rail surface for one location: start from the linked
    /// legal entity's market rows (the rails the market knows), then let
    /// the location's own rows override per rail — including an explicit
    /// disable, because "not offered at this site" is a fact. Rails the
    /// entity knows nothing about but the location declares are site-local
    /// rails and pass through with location provenance.
    ///
    /// An unlinked or unknown location answers an empty list — no market,
    /// no rails, no invented defaults.
    pub fn local_payment_methods_for_location(
        &self,
        location_id: &str,
    ) -> Result<Vec<EffectivePaymentRail>, CoreError> {
        let entity_id: Option<String> = self
            .conn
            .query_row(
                "SELECT legal_entity_id FROM locations WHERE id = ?1",
                params![location_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()? // no such row → no location at all
            .flatten(); // NULL link → location exists, entity does not
        let Some(entity_id) = entity_id else {
            return Ok(Vec::new());
        };

        let load = |scope_type: &str, scope_id: &str, scope| {
            let mut stmt = self.conn.prepare(
                "SELECT rail_code, label, is_enabled, parameters
                 FROM local_payment_methods
                 WHERE scope_type = ?1 AND scope_id = ?2
                 ORDER BY label, rail_code",
            )?;
            // Exact bool: stored 2/-1 (CHECKed since 20261229, so tampered/restored) must refuse, not enable a hidden rail.
            let rows = stmt
                .query_map(params![scope_type, scope_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)?, row.get(3)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows.into_iter()
                .map(|(rail_code, label, is_enabled, parameters)| {
                    Ok(EffectivePaymentRail {
                        rail_code,
                        label,
                        is_enabled: super::exact_bool("is_enabled", is_enabled)?,
                        scope,
                        parameters,
                    })
                })
                .collect::<Result<Vec<_>, CoreError>>()
        };

        let entity_rows = load("legal_entity", &entity_id, ConfigScope::LegalEntity)?;
        let location_rows = load("location", location_id, ConfigScope::Location)?;

        // Entity rows are the market defaults; location rows win per rail.
        let mut by_rail: std::collections::HashMap<String, EffectivePaymentRail> = entity_rows
            .into_iter()
            .map(|rail| (rail.rail_code.clone(), rail))
            .collect();
        for rail in location_rows {
            by_rail.insert(rail.rail_code.clone(), rail);
        }
        let mut effective: Vec<EffectivePaymentRail> = by_rail.into_values().collect();
        effective.sort_by(|a, b| a.label.cmp(&b.label).then(a.rail_code.cmp(&b.rail_code)));
        Ok(effective)
    }

    /// Whether the site's rail surface REFUSES this tender, and why.
    ///
    /// This is plan `payment-methods-plan.md` safety rule 2 in code: the UI hides
    /// disabled rails, "but the backend checkout command re-validates against the
    /// effective config — never trust the UI". Until this existed,
    /// [`Self::local_payment_methods_for_location`] had no writer-side caller at all,
    /// so a client that posted `payment_method: "qris"` against a site that never
    /// enabled QRIS was stored verbatim.
    ///
    /// Three deliberate narrowings, each of which keeps a real sale working:
    ///
    /// * **No surface means no opinion.** A location with no market link, or a market
    ///   with no rows, answers `Ok(())` — refusing there would break every store that
    ///   has not configured rails yet, and "unconfigured" is not "disabled".
    /// * **Only ENABLED rails admit.** A rail the market knows but the site disabled is
    ///   refused (`Withheld`); a rail the surface does not list at all is refused
    ///   (`NotOffered`). The distinction is for the operator, not the outcome.
    /// * **`rail_code` matches case-insensitively**, the same way `sales_checkout.rs`
    ///   already compares `credit`, so a UI that sends `"QRIS"` is not a different rail
    ///   from the row that says `qris`.
    ///
    /// Returns `Err` only for a database failure; a refusal is `Ok(Some(_))` so the
    /// caller decides the `CoreError` shape and the field name.
    pub fn refuse_unoffered_tender(
        &self,
        location_id: &str,
        rail_code: &str,
    ) -> Result<Option<TenderRefusal>, CoreError> {
        let surface = self.local_payment_methods_for_location(location_id)?;
        if surface.is_empty() {
            // No market surface at all: nothing to enforce. See the doc comment.
            return Ok(None);
        }
        let wanted = rail_code.trim().to_ascii_lowercase();
        for rail in &surface {
            if rail.rail_code.to_ascii_lowercase() != wanted {
                continue;
            }
            return Ok(if rail.is_enabled {
                None
            } else {
                Some(TenderRefusal::Withheld {
                    rail_code: rail.rail_code.clone(),
                })
            });
        }
        Ok(Some(TenderRefusal::NotOffered {
            rail_code: rail_code.trim().to_owned(),
        }))
    }

    /// Validate every tender one sale claims against the rail surface
    /// (ADR-73 D3), the ONE seat both settlement doors call — the main
    /// checkout (`sales_checkout.rs`) and the shortfall retry
    /// (`sales_lifecycle.rs`), which checked no tender at all before.
    ///
    /// The header `split` is a MARKER, not a rail: it is accepted exactly
    /// when `payment_splits` is non-empty, and then every split leg is
    /// validated against the surface instead. A bare marker (no legs) and a
    /// leg itself named `split` are refused even where no surface is
    /// configured — "no surface means no opinion" is about rails, and the
    /// marker is not one; accepting it files the sale under a bucket
    /// nothing can decompose. `credit` stays exempt: a core rail gated by
    /// its own settings, not a `local_payment_methods` row. The tier gate
    /// (safety rule 4) runs before the surface, and only when the caller
    /// knows the tier.
    pub(crate) fn validate_sale_tenders(
        &self,
        location_id: &str,
        header_method: Option<&str>,
        payment_splits: &[crate::PaymentSplitArg],
        effective_tier: Option<&crate::subscription::SubscriptionTier>,
    ) -> Result<(), CoreError> {
        let is_marker = |method: &str| method.trim().eq_ignore_ascii_case("split");
        let refuse_marker = || CoreError::Validation {
            field: "payment_method",
            message: TenderRefusal::NotOffered {
                rail_code: "split".to_owned(),
            }
            .message(),
        };
        let mut tenders: Vec<&str> = Vec::new();
        if let Some(header) = header_method {
            if is_marker(header) {
                if payment_splits.is_empty() {
                    return Err(refuse_marker());
                }
                // Marker with legs: the legs below are the tenders.
            } else {
                tenders.push(header);
            }
        }
        for split in payment_splits {
            if is_marker(&split.method) {
                return Err(refuse_marker());
            }
            tenders.push(split.method.as_str());
        }
        for tender in tenders {
            if tender.trim().eq_ignore_ascii_case("credit") {
                continue;
            }
            if let Some(refusal) =
                effective_tier.and_then(|tier| Self::tier_withholds_tender(tender, tier))
            {
                return Err(CoreError::Validation {
                    field: "payment_method",
                    message: refusal.message(),
                });
            }
            if let Some(refusal) = self.refuse_unoffered_tender(location_id, tender)? {
                return Err(CoreError::Validation {
                    field: "payment_method",
                    message: refusal.message(),
                });
            }
        }
        Ok(())
    }

    /// Whether the TIER withholds this tender, and which rail did it.
    ///
    /// Plan `payment-methods-plan.md` safety rule 4: "dynamic methods additionally
    /// require their signed entitlement (`caps.supportsQris` etc.)". Until this
    /// existed the rule was enforced only by the payment screen deciding whether to
    /// render a button -- the same shape rule 2 had before `refuse_unoffered_tender`,
    /// and the same reason it is not enough: a hidden button is not an enforcement
    /// point.
    ///
    /// Only `qris` (DYNAMIC, Midtrans) is tier-gated, and every tier grants it
    /// (dynamic QRIS is included on Free), so this currently withholds nothing.
    /// The gate stays as the enforcement point if that ruling ever changes.
    /// `qris_manual` is the static printed code a cashier eyeballs, it costs
    /// the tier nothing, and refusing it on Free would break the counter
    /// workflow the plan calls Phase 1 value.
    #[must_use]
    pub fn tier_withholds_tender(
        rail_code: &str,
        tier: &crate::subscription::SubscriptionTier,
    ) -> Option<TenderRefusal> {
        let wanted = rail_code.trim().to_ascii_lowercase();
        for (code, grants) in TIER_GATED_RAILS {
            if wanted == *code && !grants(tier) {
                return Some(TenderRefusal::TierWithheld {
                    rail_code: (*code).to_owned(),
                });
            }
        }
        None
    }
}

/// Why a tender was refused at checkout, when the site's rail surface says it is
/// not offered. Returned by [`crate::db::Store::refuse_unoffered_tender`] and mapped to
/// `CoreError::Validation { field: "payment_method" }` by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TenderRefusal {
    /// The site HAS a rail surface and this code is not an enabled rail in it.
    NotOffered {
        /// The rail code the caller asked for, trimmed.
        rail_code: String,
    },
    /// The subscription tier does not include this rail, whatever the site configured.
    TierWithheld {
        /// The rail code the tier refuses.
        rail_code: String,
    },
    /// The site has a rail surface and this CORE rail is explicitly disabled on it.
    Withheld {
        /// The rail code as stored on the row that disabled it.
        rail_code: String,
    },
}

impl TenderRefusal {
    /// The operator-facing sentence. Names the rail so a client bug is legible
    /// rather than a bare "payment method invalid".
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::NotOffered { rail_code } => {
                format!("payment rail {rail_code:?} is not offered at this location")
            }
            Self::Withheld { rail_code } => {
                format!("payment rail {rail_code:?} is disabled at this location")
            }
            Self::TierWithheld { rail_code } => {
                format!("payment rail {rail_code:?} requires a subscription tier that includes it")
            }
        }
    }
}

/// Rail codes that only exist when the TIER grants them. `qris` is DYNAMIC Midtrans
/// processing (`supports_qris`, included on every tier since the owner's
/// 2026-09-29 ruling); `qris_manual` is the static printed code and needs no
/// entitlement at all -- that is the whole distinction the plan's §1.3 draws,
/// and conflating them is how a Free-tier store would lose its counter QRIS.
/// A tier predicate for one rail: "does this tier include it?". Aliased because the
/// inline fn-pointer type is unreadable in a slice of tuples.
type TierGrantsRail = fn(&crate::subscription::SubscriptionTier) -> bool;

const TIER_GATED_RAILS: &[(&str, TierGrantsRail)] =
    &[("qris", crate::subscription::SubscriptionTier::supports_qris)];

/// One rail in a replace-set submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPaymentRail {
    /// Stable rail code (UNIQUE within the submission and the scope).
    pub rail_code: String,
    /// Display label.
    pub label: String,
    /// Whether the rail is offered at this scope.
    pub is_enabled: bool,
    /// Per-rail market metadata (JSON object). Never credentials.
    pub parameters: String,
}

#[cfg(test)]
#[path = "payment_methods_tests.rs"]
mod tests;
