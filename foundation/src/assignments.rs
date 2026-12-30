//! Role-assignment scope domain (ADR #35 D5 / spec 0048, ADR #47 ruling 1A):
//! the pure types and scope-evaluation rules behind `db::assignments`.
//!
//! Moved here from `kasirmu-core`'s `db/assignments.rs` on 2026-12-30
//! (core-ceiling / db-bucket extraction, no behaviour change): scope
//! parsing, the fail-closed grant/subset rules and the resource-pair
//! validation are pure computation over plain data — no SQL, no `Store`
//! — so they belong in this tier, and the db module keeps only row
//! loading/writing plus the re-exports that preserve every
//! `kasirmu_core::db::assignments::<Name>` path. The one seam that
//! changed shape: [`AssignmentSpec::validate_resource_pair`] returns
//! [`ValidationError`] instead of kasirmu-core's `CoreError::Validation`
//! (same `field`/`message` pair); its single caller in core maps it back.
//!
//! A user's single effective assignment pairs a role with a `scope_mode`:
//! `global` (org-level roles -- Owner, Admin, Auditor; branch/workspace
//! scope is ignored) or `scoped` (each of the branch and workspace
//! dimensions is an explicit `all` or a `list` -- empty lists never mean
//! "all", per the ADR).
//!
//! The evaluation rule is fail-closed: a scoped assignment grants only
//! when every requested dimension is either explicit `all` or contains
//! the requested id; a missing request context on a `list` dimension
//! denies; an unparsable `scope_mode` row is treated as no assignment
//! at all.

use crate::errors::ValidationError;

/// Assignment scope mode (ADR #35 D5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeMode {
    /// Org-level role — branch and workspace scope are ignored.
    Global,
    /// Branch and workspace dimensions are evaluated.
    Scoped,
}

impl ScopeMode {
    /// The SQL value for this mode.
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeMode::Global => "global",
            ScopeMode::Scoped => "scoped",
        }
    }

    /// Parse the SQL value; `None` for anything else (fail closed).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "global" => Some(ScopeMode::Global),
            "scoped" => Some(ScopeMode::Scoped),
            _ => None,
        }
    }
}

/// A scoped assignment write (ADR #35 D5 / spec 0048): the scope mode plus
/// the per-dimension explicit-all flag and list. Empty lists never mean
/// "all" — the `*_all` flags are the explicit marker, so `list` with no
/// rows is a deny, not an implicit "all".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentSpec {
    /// `global` or `scoped`.
    pub scope_mode: ScopeMode,
    /// Branch dimension is explicit `all`.
    pub branches_all: bool,
    /// Branch ids in scope when `branches_all` is false.
    pub branches: Vec<String>,
    /// Workspace dimension is explicit `all`.
    pub workspaces_all: bool,
    /// Workspace keys in scope when `workspaces_all` is false.
    pub workspaces: Vec<String>,
    /// The ADR #47 resource axis (ruling 1A): which resource kind this
    /// assignment covers. Every writer before the assignment-creation
    /// slice granted only [`ScopeType::Organization`]; narrower kinds are
    /// how a manager gets bound to one location or entity.
    pub scope_type: ScopeType,
    /// The resource id; `None` exactly when `scope_type` is `Organization`
    /// (enforced by [`Self::validate_resource_pair`] and the SQL pair
    /// triggers).
    pub scope_id: Option<String>,
}

impl AssignmentSpec {
    /// The pre-ADR-47 default: org-wide, unrestricted on both 0048
    /// dimensions — the shape every default assignment has always had.
    pub fn org_wide() -> Self {
        Self {
            scope_mode: ScopeMode::Global,
            branches_all: true,
            branches: vec![],
            workspaces_all: true,
            workspaces: vec![],
            scope_type: ScopeType::Organization,
            scope_id: None,
        }
    }

    /// Reject an invalid (scope_type, scope_id) pair with a typed error
    /// before the SQL pair triggers abort the statement: the id is
    /// required for `legal_entity` / `location` and forbidden for
    /// `organization`.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationError`] if the (`scope_type`, `scope_id`)
    /// pair is invalid: `organization` carrying a `scope_id`, or a narrower
    /// scope type with a missing or empty `scope_id`.
    pub fn validate_resource_pair(&self) -> Result<(), ValidationError> {
        match (self.scope_type, self.scope_id.as_deref()) {
            (ScopeType::Organization, None) => Ok(()),
            (ScopeType::Organization, Some(_)) => Err(ValidationError {
                field: "scope_id",
                message: "organization scope must not carry a scope_id".into(),
            }),
            (_, None | Some("")) => Err(ValidationError {
                field: "scope_id",
                message: format!(
                    "{} scope requires a non-empty scope_id",
                    self.scope_type.as_str()
                ),
            }),
            (_, Some(_)) => Ok(()),
        }
    }
}

/// Assignment scope type (ADR #47 ruling 1A): where in the business
/// hierarchy the assignment grants authority. `Organization` is the
/// org-wide row (the only type the backfill migration creates and the
/// only type today's callers write); `LegalEntity` and `Location` are
/// representable from migration `20260916_role_assignment_scopes.sql`
/// onward for the choke-point slice to resolve and later slices to
/// create. Workspaces and terminals are deliberately NOT scope types —
/// they sit below locations and inherit (ruling 1A).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeType {
    /// Org-wide — covers every legal entity, location, workspace, and
    /// terminal. Preserves the pre-ADR-47 behavior bit-for-bit.
    Organization,
    /// Covers only the named legal entity's locations (and, by downward
    /// inheritance, their workspaces and terminals).
    LegalEntity,
    /// Covers only the named location (and, by downward inheritance, its
    /// workspaces and terminals).
    Location,
}

impl ScopeType {
    /// Parse the SQL value; `None` for anything else (fail closed — an
    /// unparsable scope_type row must not silently become org-wide).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "organization" => Some(ScopeType::Organization),
            "legal_entity" => Some(ScopeType::LegalEntity),
            "location" => Some(ScopeType::Location),
            _ => None,
        }
    }

    /// The SQL value for this type.
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeType::Organization => "organization",
            ScopeType::LegalEntity => "legal_entity",
            ScopeType::Location => "location",
        }
    }
}

/// A user's single effective role assignment (ADR #35 D5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    /// The owning user (also the assignments primary key).
    pub user_id: String,
    /// The role this user resolves to.
    pub role_id: String,
    /// `global` or `scoped`.
    pub scope_mode: ScopeMode,
    /// Branch dimension is explicit `all` (ignored for `Global`).
    pub branches_all: bool,
    /// Branch ids in scope when `branches_all` is false.
    pub branches: Vec<String>,
    /// Workspace dimension is explicit `all` (ignored for `Global`).
    pub workspaces_all: bool,
    /// Workspace keys in scope when `workspaces_all` is false.
    pub workspaces: Vec<String>,
    /// Hierarchical scope axis (ADR #47 ruling 1A). The backfill makes
    /// every row `Organization`, so legacy callers see unchanged behavior;
    /// `None` only when the row predates the scope columns AND a load
    /// path could not default it (unreachable via SQL — the column is
    /// NOT NULL DEFAULT — kept for defense-in-depth symmetry with
    /// `scope_mode` parsing).
    pub scope_type: Option<ScopeType>,
    /// The resource `scope_type` names. `None` exactly when the type is
    /// `Organization` (enforced by the migration's pair triggers).
    pub scope_id: Option<String>,
}

impl Assignment {
    /// Whether this assignment grants access to the given `(branch, workspace)`
    /// request context.
    ///
    /// - `Global` mode ignores both dimensions.
    /// - `Scoped` mode requires each dimension to be explicit `all` or contain
    ///   the requested id; `None` context on a `list` dimension denies
    ///   (fail closed), and an empty list never means "all".
    pub fn matches_scope(&self, branch: Option<&str>, workspace: Option<&str>) -> bool {
        match self.scope_mode {
            // Org-level roles ignore both dimensions.
            ScopeMode::Global => true,
            ScopeMode::Scoped => {
                let branch_ok = self.branches_all
                    || branch.is_some_and(|b| self.branches.iter().any(|x| x == b));
                let workspace_ok = self.workspaces_all
                    || workspace.is_some_and(|w| self.workspaces.iter().any(|x| x == w));
                branch_ok && workspace_ok
            }
        }
    }

    /// Whether this assignment's ADR #47 hierarchical scope covers the
    /// named resource (ruling 3, downward-only inheritance).
    ///
    /// - `Organization` covers everything (the backfill's bit-for-bit
    ///   behavior preservation).
    /// - `LegalEntity` covers only its own entity id; the entity→location
    ///   downward walk needs the locations table, so location refs are
    ///   resolved by the choke point (see `covers_location`), not here.
    /// - `Location` covers only its own location id.
    ///
    /// A row whose `scope_type`/`scope_id` pair is unparsable or missing
    /// denies (fail closed) — matching the `scope_mode` precedent.
    pub fn covers_resource(&self, scope_type: ScopeType, scope_id: &str) -> bool {
        match (self.scope_type, self.scope_id.as_deref()) {
            (Some(ScopeType::Organization), _) => true,
            (Some(ScopeType::LegalEntity), Some(id)) => {
                scope_type == ScopeType::LegalEntity && id == scope_id
            }
            (Some(ScopeType::Location), Some(id)) => {
                scope_type == ScopeType::Location && id == scope_id
            }
            _ => false,
        }
    }

    /// The branch/workspace `all` flags this assignment really grants, with
    /// `Global` mode collapsed to "all of everything".
    ///
    /// The collapse is the point: `Global` ignores both dimensions
    /// ([`Self::matches_scope`]), so it IS every branch and every workspace,
    /// while its raw `branches_all` column may still say `list` for a row that
    /// predates the dimensions. A scope comparison that read the raw flags
    /// would call such a row narrower than a `list` row it actually contains.
    #[must_use]
    pub fn dimension_flags(&self) -> (bool, bool) {
        match self.scope_mode {
            ScopeMode::Global => (true, true),
            ScopeMode::Scoped => (self.branches_all, self.workspaces_all),
        }
    }

    /// Whether every branch/workspace `other` grants is also granted by
    /// `self` — the H3 subset rule, dimension by dimension.
    ///
    /// A `Global` `other` grants everything, so it is covered only by a
    /// `Global` (or all/all `Scoped`) `self`, while a caller holding `all`
    /// covers any list. The ADR #47 resource axis is NOT judged here (it needs
    /// the `locations` walk) — `Store::assignment_covers_assignment` in kasirmu-core adds it.
    #[must_use]
    pub fn covers_dimensions(&self, other: &Assignment) -> bool {
        let (my_branches_all, my_workspaces_all) = self.dimension_flags();
        let (their_branches_all, their_workspaces_all) = other.dimension_flags();
        dimension_covers(
            my_branches_all,
            &self.branches,
            their_branches_all,
            &other.branches,
        ) && dimension_covers(
            my_workspaces_all,
            &self.workspaces,
            their_workspaces_all,
            &other.workspaces,
        )
    }

    /// Whether `self` may GRANT `spec` — the requested-side twin of
    /// [`Self::covers_dimensions`].
    ///
    /// A requested `Global` mode is read as all/all, so the schema-default
    /// assignment (`global`, all branches, all workspaces) is grantable only by
    /// a caller who already holds that reach: no restricted caller can hand out
    /// `*_all` or a global row. The resource axis is judged by the caller
    /// through `Store::assignment_covers_resource` in kasirmu-core.
    #[must_use]
    pub fn grants(&self, spec: &AssignmentSpec) -> bool {
        let (my_branches_all, my_workspaces_all) = self.dimension_flags();
        let (want_branches_all, want_workspaces_all) = match spec.scope_mode {
            ScopeMode::Global => (true, true),
            ScopeMode::Scoped => (spec.branches_all, spec.workspaces_all),
        };
        dimension_covers(
            my_branches_all,
            &self.branches,
            want_branches_all,
            &spec.branches,
        ) && dimension_covers(
            my_workspaces_all,
            &self.workspaces,
            want_workspaces_all,
            &spec.workspaces,
        )
    }

    /// Whether this assignment is ORG-WIDE: `global` mode over the whole
    /// organization. That is the schema's widest reach, so it is both the only
    /// reach that covers a user whose own assignment row is missing and the bar
    /// a caller must clear to be exempt from the H3 staff-scope rule.
    #[must_use]
    pub fn is_org_wide(&self) -> bool {
        self.scope_mode == ScopeMode::Global && self.scope_type == Some(ScopeType::Organization)
    }
}

/// Subset test for ONE assignment dimension (H3).
///
/// `request_all` requires `caller_all`: asking for every branch or workspace is
/// covered only by a caller who already holds them all, which is how a
/// restricted caller is refused `branches_all` / `workspaces_all`. Otherwise a
/// caller holding `all` covers every list, and a list request must be a subset.
/// An empty list grants nothing (fail closed, matching `matches_scope`), so it
/// is covered by anything.
fn dimension_covers(
    caller_all: bool,
    caller_ids: &[String],
    request_all: bool,
    request_ids: &[String],
) -> bool {
    if request_all {
        return caller_all;
    }
    caller_all
        || request_ids
            .iter()
            .all(|want| caller_ids.iter().any(|held| held == want))
}

#[cfg(test)]
#[path = "assignments_tests.rs"]
mod tests;
