//! Role assignments with explicit-all scopes (ADR #35 D5 / spec 0048).
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 6)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: fail-closed scope evaluation (empty list never means all, unparsable mode = no assignment) — matches ADR #35 D5 exactly; multi-row writes in tx
next: none | perf: N/A
*/
//!
//! A user's single effective assignment pairs a role with a `scope_mode`:
//! `global` (org-level roles — Owner, Admin, Auditor; branch/workspace scope
//! is ignored) or `scoped` (each of the branch and workspace dimensions is an
//! explicit `all` or a `list` — empty lists never mean "all", per the ADR).
//!
//! The evaluation rule is fail-closed: a scoped assignment grants only when
//! every requested dimension is either explicit `all` or contains the
//! requested id; a missing request context on a `list` dimension denies; an
//! unparsable `scope_mode` row is treated as no assignment at all.

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::CoreError;

use super::Store;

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
    /// Returns [`CoreError::Validation`] if the (`scope_type`, `scope_id`)
    /// pair is invalid: `organization` carrying a `scope_id`, or a narrower
    /// scope type with a missing or empty `scope_id`.
    pub fn validate_resource_pair(&self) -> Result<(), CoreError> {
        match (self.scope_type, self.scope_id.as_deref()) {
            (ScopeType::Organization, None) => Ok(()),
            (ScopeType::Organization, Some(_)) => Err(CoreError::Validation {
                field: "scope_id",
                message: "organization scope must not carry a scope_id".into(),
            }),
            (_, None | Some("")) => Err(CoreError::Validation {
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
    /// the `locations` walk) — [`Store::assignment_covers_assignment`] adds it.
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
    /// through [`Store::assignment_covers_resource`].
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

/// Parse a scope column strictly: only `all` and `list` are meaningful, and everything
/// else is `None` ("this row cannot be read") rather than silently `all`.
fn strict_scope_all(value: &str) -> Option<bool> {
    match value {
        "all" => Some(true),
        "list" => Some(false),
        _ => None,
    }
}

/// What a `users` row's assignment actually loaded as.
///
/// The distinction that matters: [`AssignmentState::None`] means there IS no row (a
/// legacy user, deliberately not scope-restricted per spec 0048 ruling 5), while
/// [`AssignmentState::Corrupt`] means there IS a row that could not be read. Treating the
/// two the same is what `ASSIGNMENT-CORRUPT-SCOPE-WIDENS-01` was: a corrupt `scope_mode`
/// silently released the resource scope, leaving only the role's permission set between
/// the user and every location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AssignmentState {
    /// No assignment row for this user (legacy / pre-0048 user).
    None,
    /// A row exists but cannot be interpreted; carries why.
    Corrupt(String),
    /// A fully parsed assignment.
    Loaded(Assignment),
}

impl Store<'_> {
    /// Load a user's single effective assignment, or `None` when the user has
    /// none — legacy rows created before 0048, or a corrupt `scope_mode`
    /// (fail closed: no assignment means no grant).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn assignment_for_user(&self, user_id: &str) -> Result<Option<Assignment>, CoreError> {
        Ok(match self.assignment_state_for_user(user_id)? {
            AssignmentState::Loaded(a) => Some(a),
            // Diagnostics callers (`assignment_covers_resource`, the availability
            // resolver) keep the historical `None`, including for corrupt rows — their
            // `None` means "no verdict". The AUTHORIZATION gates use
            // `assignment_for_authorization`, which refuses `Corrupt` instead.
            AssignmentState::None | AssignmentState::Corrupt(_) => None,
        })
    }

    /// Load the assignment with the corrupt-vs-missing distinction preserved.
    ///
    /// `Err` is never returned for a missing row; unparsable rows come back as
    /// [`AssignmentState::Corrupt`] so callers that make ACCESS decisions can refuse
    /// instead of falling through to "not scope-restricted".
    pub(crate) fn assignment_state_for_user(
        &self,
        user_id: &str,
    ) -> Result<AssignmentState, CoreError> {
        let Some((role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)) = self
            .conn
            .query_row(
                "SELECT role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id
                 FROM assignments WHERE user_id = ?1",
                params![user_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()?
        else {
            return Ok(AssignmentState::None);
        };

        // The schema CHECK makes these unreachable via SQL, but defense-in-depth keeps
        // the rule in the model — and the rule has TWO shapes, so the corrupt case is
        // reported rather than collapsed into "no assignment".
        let Some(scope_mode) = ScopeMode::parse(&scope_mode) else {
            return Ok(AssignmentState::Corrupt(format!(
                "unparsable scope_mode {scope_mode:?}"
            )));
        };

        // Same fail-closed rule for the ADR #47 scope axis: an unparsable
        // scope_type denies (the choke point's covers_resource would too,
        // but a non-Organization row without a parsable type must not be
        // silently re-interpreted as org-wide). The column is NOT NULL
        // DEFAULT 'organization', so None here can only mean a hand-edited
        // DB — exactly the case the fail-closed rule exists for.
        let Some(scope_type) = scope_type.as_deref().and_then(ScopeType::parse) else {
            return Ok(AssignmentState::Corrupt(format!(
                "unparsable scope_type {scope_type:?}"
            )));
        };

        // ASSIGNMENT-CORRUPT-BRANCH-SCOPE-WIDENS-01: these were `!= "list"`, so any value
        // that was not the literal `list` — including a corrupt one — meant "all". Only
        // the literal `all` may be read as all; anything else that is not `list` is a row
        // this code cannot interpret, and the caller decides what that means.
        let Some(branches_all) = strict_scope_all(&branch_scope) else {
            return Ok(AssignmentState::Corrupt(format!(
                "unparsable branch_scope {branch_scope:?}"
            )));
        };
        let Some(workspaces_all) = strict_scope_all(&workspace_scope) else {
            return Ok(AssignmentState::Corrupt(format!(
                "unparsable workspace_scope {workspace_scope:?}"
            )));
        };

        let branches = self.branch_ids_for(user_id)?;
        let workspaces = self.workspace_keys_for(user_id)?;

        Ok(AssignmentState::Loaded(Assignment {
            user_id: user_id.to_string(),
            role_id,
            scope_mode,
            branches_all,
            branches,
            workspaces_all,
            workspaces,
            scope_type: Some(scope_type),
            scope_id,
        }))
    }

    /// The assignment as AUTHORIZATION must see it.
    ///
    /// Missing row → `None` (spec 0048 ruling 5's not-scope-restricted legacy user).
    /// Corrupt row → `PermissionDenied`, because `None` would skip the scope check
    /// entirely and leave the role's permissions as the only limit
    /// (`ASSIGNMENT-CORRUPT-SCOPE-WIDENS-01`).
    pub(crate) fn assignment_for_authorization(
        &self,
        user_id: &str,
    ) -> Result<Option<Assignment>, CoreError> {
        match self.assignment_state_for_user(user_id)? {
            AssignmentState::Loaded(a) => Ok(Some(a)),
            AssignmentState::None => Ok(None),
            AssignmentState::Corrupt(reason) => Err(CoreError::PermissionDenied(format!(
                "assignment for user {user_id} is unreadable ({reason}); refusing to treat it as unrestricted"
            ))),
        }
    }

    /// Load all assignments indexed by user_id in three queries (assignments, branches, workspaces).
    ///
    /// Rows whose scope columns cannot be read are OMITTED — see
    /// [`Self::list_assignments_map_with_corrupt`] for the variant that also reports them,
    /// which is what a caller must use if it would otherwise render a missing entry as the
    /// widest possible scope.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_assignments_map(
        &self,
    ) -> Result<std::collections::HashMap<String, Assignment>, CoreError> {
        Ok(self.list_assignments_map_with_corrupt()?.0)
    }

    /// [`Self::list_assignments_map`], plus the ids whose row was unreadable.
    ///
    /// A missing entry and an unreadable entry mean opposite things: the first is a
    /// legacy user, the second is a row the gates will DENY. A display surface that
    /// collapses both to "no assignment" shows a corrupt row as global all/all, which is
    /// the widest scope there is (`ASSIGNMENT-CORRUPT-RENDERS-AS-GLOBAL-01`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_assignments_map_with_corrupt(
        &self,
    ) -> Result<(std::collections::HashMap<String, Assignment>, Vec<String>), CoreError> {
        let mut branches_map: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT assignment_user_id, branch_id FROM assignment_branches ORDER BY branch_id",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for r in rows {
                let (user_id, branch_id) = r?;
                branches_map.entry(user_id).or_default().push(branch_id);
            }
        }

        let mut workspaces_map: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT assignment_user_id, workspace_key FROM assignment_workspaces ORDER BY workspace_key",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for r in rows {
                let (user_id, workspace_key) = r?;
                workspaces_map
                    .entry(user_id)
                    .or_default()
                    .push(workspace_key);
            }
        }

        let mut stmt = self.conn.prepare(
            "SELECT user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id
             FROM assignments",
        )?;
        let rows = stmt.query_map([], |row| {
            let user_id: String = row.get(0)?;
            let role_id: String = row.get(1)?;
            let scope_mode_str: String = row.get(2)?;
            let branch_scope: String = row.get(3)?;
            let workspace_scope: String = row.get(4)?;
            let scope_type: Option<String> = row.get(5)?;
            let scope_id: Option<String> = row.get(6)?;
            Ok((
                user_id,
                role_id,
                scope_mode_str,
                branch_scope,
                workspace_scope,
                scope_type,
                scope_id,
            ))
        })?;

        let mut map = std::collections::HashMap::new();
        let mut corrupt = Vec::new();
        for r in rows {
            let (
                user_id,
                role_id,
                scope_mode_str,
                branch_scope,
                workspace_scope,
                scope_type,
                scope_id,
            ) = r?;
            let Some(scope_mode) = ScopeMode::parse(&scope_mode_str) else {
                corrupt.push(user_id);
                continue;
            };
            let Some(scope_type) = scope_type.as_deref().and_then(ScopeType::parse) else {
                corrupt.push(user_id);
                continue;
            };
            // Same strictness as `assignment_state_for_user`: only the literal `all` means
            // all, so a corrupt scope column drops out of this display projection rather
            // than being rendered as the widest possible scope.
            let (Some(branches_all), Some(workspaces_all)) = (
                strict_scope_all(&branch_scope),
                strict_scope_all(&workspace_scope),
            ) else {
                corrupt.push(user_id);
                continue;
            };
            let branches = branches_map.remove(&user_id).unwrap_or_default();
            let workspaces = workspaces_map.remove(&user_id).unwrap_or_default();
            map.insert(
                user_id.clone(),
                Assignment {
                    user_id,
                    role_id,
                    scope_mode,
                    branches_all,
                    branches,
                    workspaces_all,
                    workspaces,
                    scope_type: Some(scope_type),
                    scope_id,
                },
            );
        }
        Ok((map, corrupt))
    }

    /// The ADR #47 coverage decision for one already-loaded assignment,
    /// including the `legal_entity` → `location` downward walk that the
    /// model-layer [`Assignment::covers_resource`] cannot do alone.
    ///
    /// This is the single implementation of ruling 3's inheritance rule.
    /// [`Store::require_permission_for_resource`] enforces it and
    /// [`Store::assignment_covers_resource`] only diagnoses it, so the two
    /// can never disagree — the same "a verdict cannot drift from
    /// enforcement" invariant the availability resolver documents.
    ///
    /// Every case except the entity→location pair delegates to
    /// [`Assignment::covers_resource`]; that arm is the only one needing the
    /// `locations` table. An unknown location, or one with no entity, denies
    /// (fail closed).
    pub(crate) fn resource_covered_by(
        &self,
        assignment: &Assignment,
        scope_type: ScopeType,
        scope_id: &str,
    ) -> Result<bool, CoreError> {
        let entity_walk = scope_type == ScopeType::Location
            && assignment.scope_type == Some(ScopeType::LegalEntity);
        if entity_walk {
            let entity = self.location_legal_entity_id(scope_id)?;
            return Ok(entity.is_some() && entity.as_deref() == assignment.scope_id.as_deref());
        }
        Ok(assignment.covers_resource(scope_type, scope_id))
    }

    /// Whether `user_id`'s assignment covers the named resource, or `None`
    /// when the user has no assignment row at all.
    ///
    /// `None` is not a denial: ruling 5 preserves spec 0048's "a legacy user
    /// without an assignment is not scope-restricted", so a caller must not
    /// report a scope answer for someone who has no scope to report on. The
    /// availability resolver takes exactly this `Option<bool>` and leaves
    /// `scope` out of the precedence contest when it is `None`.
    ///
    /// ⚠️ TWO CALLERS TREAT `None` AS A DENIAL, and that is a KNOWN DIVERGENCE
    /// rather than an oversight to repair here. Both are the same org gate
    /// on the session-creation / org-switch path, written as
    /// `if !covered.unwrap_or(false)` — `crates/kasirmu-bridge/src/auth.rs:791`
    /// and `crates/kasirmu-bridge/src/auth/session.rs:425` (the shell command
    /// files are generated shims over the bridge now, so the tablet/desktop
    /// copies this note once cited no longer exist) — each with a
    /// `// (fail-closed)` comment. For a row-less user the ENFORCEMENT path
    /// behaves differently: `require_permission_for_resource` (`db/staff.rs:559`)
    /// skips the scope check entirely when there is no assignment and still runs
    /// `authorize_with`, so such a user is permitted by SCOPE and decided by
    /// ROLE (`users.role_id` fallback, `db/staff.rs:608`).
    ///
    /// So the divergence is between a coverage verdict and an authorization one,
    /// which the tests name explicitly: "Some(true) is a coverage verdict, never
    /// an authorization one" (`db/assignments_tests.rs:1181`). It is NOT pinned
    /// either way — `l194_create_session_org_denied_without_assignment_coverage`
    /// (`crates/kasirmu-bridge/src/auth_tests.rs:1929`) exercises `Some(false)` (a user whose
    /// assignment covers a different org), never `None`. Listed rather than
    /// changed because resolving it is a product ruling: the two gates are
    /// STRICTER than the enforcement path, so 'fixing' them would LOOSEN access
    /// for row-less users, and tightening the enforcement path instead is the
    /// change the `db/staff.rs:543` note deliberately defers.
    ///
    /// Read-only and non-authoritative — it never consults the permission
    /// registry. Enforcement stays in
    /// [`Store::require_permission_for_resource`], which layers
    /// `authorize_with` on top of the same coverage decision.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn assignment_covers_resource(
        &self,
        user_id: &str,
        scope_type: ScopeType,
        scope_id: &str,
    ) -> Result<Option<bool>, CoreError> {
        let Some(assignment) = self.assignment_for_user(user_id)? else {
            return Ok(None);
        };
        self.resource_covered_by(&assignment, scope_type, scope_id)
            .map(Some)
    }

    /// Load a user's assignment for a GRANT decision, refusing an unreadable
    /// row instead of reporting it as "no assignment".
    ///
    /// [`Self::assignment_for_user`] collapses both a missing and an unreadable
    /// row to `None`. That is right for diagnostics and wrong for a policy whose
    /// "no assignment" arm is permissive (spec 0048 ruling 5): a corrupt row
    /// would read as unrestricted — exactly the widening
    /// `ASSIGNMENT-CORRUPT-SCOPE-WIDENS-01` removed from the gates.
    ///
    /// # Errors
    ///
    /// [`CoreError::PermissionDenied`] when the row exists but cannot be read.
    pub fn assignment_for_scope_verdict(
        &self,
        user_id: &str,
    ) -> Result<Option<Assignment>, CoreError> {
        self.assignment_for_authorization(user_id)
    }

    /// Whether `caller`'s own assignment COVERS `target_id`'s assignment — the
    /// H3 reach check, with the missing/read and missing/absent arms made
    /// explicit.
    ///
    /// - target row ABSENT → `caller.is_org_wide()`: a user with no assignment
    ///   row is the widest reach the schema can express (spec 0048 ruling 5),
    ///   so only an org-wide caller covers it.
    /// - target row CORRUPT → `false`: an unreadable row cannot be proven to be
    ///   within anyone's reach.
    /// - otherwise the branch/workspace dimensions must be a subset
    ///   ([`Assignment::covers_dimensions`]) AND the ADR #47 resource axis must
    ///   cover the target's own `(scope_type, scope_id)`, so a caller bound to
    ///   one location cannot reach a target bound to another.
    ///
    /// The CALLER side is passed in already loaded, because the caller decides
    /// which "no assignment" arm to take (permissive for a legacy user) before
    /// reaching here.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn assignment_covers_assignment(
        &self,
        caller: &Assignment,
        target_id: &str,
    ) -> Result<bool, CoreError> {
        let target = match self.assignment_state_for_user(target_id)? {
            AssignmentState::Loaded(target) => target,
            AssignmentState::Corrupt(_) => return Ok(false),
            AssignmentState::None => return Ok(caller.is_org_wide()),
        };
        if !caller.covers_dimensions(&target) {
            return Ok(false);
        }
        match (target.scope_type, target.scope_id.as_deref()) {
            // An organization-scoped target has no resource narrowing, so the
            // caller only has to sit on the organization axis too — a branch-
            // or store-limited caller still covers it, a legal-entity or
            // location caller does not ([`Assignment::covers_resource`]).
            (Some(ScopeType::Organization), _) => {
                Ok(caller.covers_resource(ScopeType::Organization, ""))
            }
            (Some(scope_type), Some(scope_id)) => {
                self.resource_covered_by(caller, scope_type, scope_id)
            }
            _ => Ok(false),
        }
    }

    /// The scope answer for a caller standing in a specific session context,
    /// across both axes the scoped gates enforce, or `None` when the user has
    /// no assignment row at all.
    ///
    /// This is the non-throwing mirror of what the session gates end up
    /// enforcing: spec 0048's branch/workspace dimension
    /// ([`Assignment::matches_scope`], run by
    /// [`crate::db::Store::require_permission_scoped`]) AND the ADR #47
    /// resource axis (`Store::resource_covered_by`, downward walk
    /// included). Keeping the composite in one place is the point — the
    /// desktop and tablet verdict commands each carried a byte-identical
    /// copy of it, which is three implementations of one rule free to drift.
    ///
    /// For a current-location verdict the resource asked about is the
    /// session's own location, which is also the branch dimension, so
    /// callers pass that id twice.
    ///
    /// `None` is not a denial — ruling 5 leaves a row-less legacy user outside
    /// the scope contest entirely.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn assignment_covers_session(
        &self,
        user_id: &str,
        resource_type: ScopeType,
        resource_id: &str,
        branch: &str,
        workspace: &str,
    ) -> Result<Option<bool>, CoreError> {
        let Some(assignment) = self.assignment_for_user(user_id)? else {
            return Ok(None);
        };
        if !assignment.matches_scope(Some(branch), Some(workspace)) {
            return Ok(Some(false));
        }
        self.resource_covered_by(&assignment, resource_type, resource_id)
            .map(Some)
    }

    /// Write a user's assignment scope (ADR #35 D5 / spec 0048) inside an
    /// open transaction: upserts the `assignments` row and replaces the
    /// dimension rows. Safe to call inside an existing transaction — the
    /// statements join it (no nested BEGIN). Standalone callers should use
    /// [`Store::set_assignment`], which wraps this in one transaction.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the spec's (`scope_type`,
    /// `scope_id`) pair is invalid, and [`CoreError::Db`] if a database
    /// statement or the transaction fails.
    pub fn write_assignment_scope(
        &self,
        user_id: &str,
        role_id: &str,
        spec: &AssignmentSpec,
    ) -> Result<(), CoreError> {
        // C18 P3: the upsert plus the two DELETE-then-INSERT dimension
        // replacements are ONE unit of work, and this entry point used to
        // write them all on `self.conn` in autocommit. The invariant is the
        // REPLACEMENT: a `list` dimension means exactly the ids given, so a
        // mid-sequence failure (the loop's FK, a locked table) left the
        // assignment row claiming `branch_scope = 'list'` with its dimension
        // rows already DELETED and not yet re-inserted — a silently narrowed
        // scope that denies access the operator just granted. Own-or-join, the
        // `stock_counts.rs` idiom; the `_on` helper stays the conn-bound body.
        if self.conn.is_autocommit() {
            let tx = self.conn.unchecked_transaction()?;
            Self::write_assignment_scope_on(&tx, user_id, role_id, spec)?;
            tx.commit()?;
            Ok(())
        } else {
            Self::write_assignment_scope_on(self.conn, user_id, role_id, spec)
        }
    }

    /// Write a user's single effective assignment (ADR #35 D5 / spec 0048),
    /// atomic in its own transaction.
    ///
    /// Upserts the `assignments` row and replaces the scoped dimension rows
    /// to match: `branches_all` / `workspaces_all` set that dimension's `all`
    /// flag and clear its rows, so toggling `list` → `all` never leaves stale
    /// grants (and a `list` dimension re-inserts exactly the given ids — an
    /// empty list is a deny, never an implicit "all"). The `role_id` is kept
    /// in sync with `users.role_id` by `update_user` / `create_user`; this
    /// write preserves it and only replaces the scope.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the spec's (`scope_type`,
    /// `scope_id`) pair is invalid, and [`CoreError::Db`] if a database
    /// statement or the transaction fails.
    pub fn set_assignment(
        &self,
        user_id: &str,
        role_id: &str,
        spec: &AssignmentSpec,
    ) -> Result<(), CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        Self::write_assignment_scope_on(&tx, user_id, role_id, spec)?;
        tx.commit()?;
        Ok(())
    }

    /// The upsert + dimension-replacement statements, runnable on any
    /// connection (joins an open transaction when one exists).
    ///
    /// Writes the ADR #47 scope axis from the spec: `organization` with a
    /// NULL id for org-wide grants, `legal_entity` / `location` with their
    /// resource id for narrowed ones (ruling 1A — the assignment-creation
    /// slice's IPC layer is the only intended producer of narrow rows, but
    /// the writer itself validates the pair so no caller can silently
    /// write an invalid one). The pair triggers remain the SQL backstop.
    fn write_assignment_scope_on(
        conn: &Connection,
        user_id: &str,
        role_id: &str,
        spec: &AssignmentSpec,
    ) -> Result<(), CoreError> {
        spec.validate_resource_pair()?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let branch_scope = if spec.branches_all { "all" } else { "list" };
        let workspace_scope = if spec.workspaces_all { "all" } else { "list" };

        conn.execute(
            "INSERT INTO assignments
                 (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
             ON CONFLICT(user_id) DO UPDATE SET
                 role_id = excluded.role_id,
                 scope_mode = excluded.scope_mode,
                 branch_scope = excluded.branch_scope,
                 workspace_scope = excluded.workspace_scope,
                 scope_type = excluded.scope_type,
                 scope_id = excluded.scope_id,
                 updated_at = excluded.updated_at",
            params![
                user_id,
                role_id,
                spec.scope_mode.as_str(),
                branch_scope,
                workspace_scope,
                spec.scope_type.as_str(),
                spec.scope_id.as_deref(),
                now
            ],
        )?;

        // Replace the branch dimension rows: a stale row must never survive a
        // scope change, and `all` always means every branch (ADR #35 D5).
        conn.execute(
            "DELETE FROM assignment_branches WHERE assignment_user_id = ?1",
            params![user_id],
        )?;
        for branch in &spec.branches {
            conn.execute(
                "INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES (?1, ?2)",
                params![user_id, branch],
            )?;
        }

        // Same replacement semantics for the workspace dimension.
        conn.execute(
            "DELETE FROM assignment_workspaces WHERE assignment_user_id = ?1",
            params![user_id],
        )?;
        for workspace in &spec.workspaces {
            conn.execute(
                "INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES (?1, ?2)",
                params![user_id, workspace],
            )?;
        }

        Ok(())
    }

    /// Branch ids in scope for a user's assignment (empty when `all`).
    fn branch_ids_for(&self, user_id: &str) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT branch_id FROM assignment_branches
             WHERE assignment_user_id = ?1 ORDER BY branch_id",
        )?;
        let rows = stmt.query_map(params![user_id], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Workspace keys in scope for a user's assignment (empty when `all`).
    fn workspace_keys_for(&self, user_id: &str) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT workspace_key FROM assignment_workspaces
             WHERE assignment_user_id = ?1 ORDER BY workspace_key",
        )?;
        let rows = stmt.query_map(params![user_id], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "assignments_tests.rs"]
mod tests;
