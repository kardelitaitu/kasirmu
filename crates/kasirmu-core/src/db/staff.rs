//! Staff identity — user CRUD, the login gate, and preset role seeding.
//!
//! Key items: [`Store::create_user`], [`Store::update_user`],
//! [`Store::require_permission`] and its scoped siblings, and
//! [`Store::seed_default_roles`]. `Store::authorize_with` is the
//! deny-by-default resolver every gate funnels through.
//!
//! Role AUTHORING is not here: `create_role`, `update_role`, `soft_delete_role` and
//! `role_reference_counts` live in [`super::roles`](crate::db::roles) behind that module's single
//! grant validator and preset-id guard. This module keeps the preset side only
//! — [`Store::seed_default_roles`] upserts every `RolePreset` row and overwrites
//! its grants, which is the very fact that guard refuses on — plus the two role
//! reads (`list_roles`, `get_role`) that both sides share.
//!
//! Writes run in a `rusqlite` transaction, and a `role_id` referencing no row is
//! refused before any write.
/*
last audited 31-08-26 by RSA-Agent (user-role campaign, FINAL verification pass)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: exemplary core, F-1 and G-2 CLOSED — create_user/update_user now wrap the users + assignments writes in unchecked_transaction (established idiom) and validate role_id existence with a typed Validation error before any write (all five callers inherit: desktop/tablet staff.rs, cloud users.rs, CLI user.rs, profile helper; unseeded paths fail closed instead of stranding a zombie); parameterized SQL throughout; authorize_with is registry-aware deny-by-default and still enforces registered-grants + sensitive-keys-never-family-wildcard + Owner-only global * (db/staff.rs:122-125); STAFF-07 rate limiter intact; assignments FK CASCADE armed at migrations.rs:139; role seeding precedes user creation on interactive paths (setup.rs:102, desktop/tablet staff.rs seed call); evidence: 74 staff tests green incl. the two G-2 guards
next: none — campaign closed for this file | perf: indexed lookups, fine
currency 09-09-26: the counts and line pointers above are AS OF 31-08-26 and no
longer hold — staff_tests.rs is 60 tests and roles_tests.rs 35, and role
authoring (create_role) moved to db/roles.rs in 9c582a069. Body kept as written:
an audit stamp records what was true when it ran, so it is annotated, not edited.
*/

use foundation::validate_identity_exact;
use rusqlite::params;

use crate::db::receipt_code::{EntityIndexKind, format_base62_index};
use crate::downgrade::QuotaDimension;
use crate::error::CoreError;
use crate::subscription::SubscriptionTier;
use crate::{Role, User};
use platform_core::rbac::ROLE_PRESETS;

use super::Store;

/// Tuning knobs for the STAFF-07 login rate limiter.
///
/// Kept as a single value object so the limiter signature stays small
/// (clippy `too_many_arguments` clean) while callers can express per
/// account, per device, and global abuse policies independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginLimits {
    /// Max failed attempts per account within `window_secs`.
    pub max_attempts: usize,
    /// Sliding window length in seconds.
    pub window_secs: u64,
    /// Max failed attempts per device (across all usernames).
    pub device_max_attempts: usize,
    /// Max failed attempts globally (across all accounts/devices).
    pub global_max_attempts: usize,
    /// Upper bound for the exponential backoff, in seconds.
    pub max_backoff_secs: u64,
}

/// Map one `roles` row to [`Role`] for every role read.
fn role_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Role> {
    Ok(Role {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        permissions: row.get("permissions")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

// ── Preset role seeding + role reads (role AUTHORING: super::roles) ──────

pub mod login;

/// One stored user row plus its raw `is_active`, so projection doors
/// can refuse a non-boolean value instead of reading it as active.
fn user_from_row(row: &rusqlite::Row) -> rusqlite::Result<(User, i64)> {
    let is_active: i64 = row.get("is_active")?;
    let user = User {
        id: row.get("id")?,
        username: row.get("username")?,
        pin_hash: row.get("pin_hash")?,
        display_name: row.get("display_name")?,
        role_id: row.get("role_id")?,
        is_active: is_active == 1,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    };
    Ok((user, is_active))
}

/// Stored rows project exact booleans only: writers land a bool and
/// the 20261229 CHECK refuses such a row at write, so an `is_active`
/// outside {0, 1} is tampered/restored material whose projection (`pin_hash` included,
/// and the login door behind `get_user_by_username`) must refuse —
/// the `is_active = 1` liveness/quota gates treat it as inactive.
fn exact_stored_user((user, is_active): (User, i64)) -> Result<User, CoreError> {
    let message = format!("user is_active must be 0 or 1, got {is_active}");
    matches!(is_active, 0 | 1)
        .then_some(user)
        .ok_or_else(|| CoreError::Validation {
            field: "is_active",
            message,
        })
}

impl Store<'_> {
    /// Seed built-in roles from their presets.
    ///
    /// Idempotent and safe to call on every startup or during the setup
    /// wizard. Uses an upsert on the fixed preset id, so roles that already
    /// exist are re-synced to the preset (name, description, permissions) —
    /// existing databases converge on the current preset model instead of
    /// keeping stale grants. The upsert also clears `deleted_at`: a preset
    /// cannot be trashed through the authoring door, so a trashed preset
    /// row is crafted or sync-applied, and since a trashed role grants
    /// nothing ([`Self::role_is_live`]) leaving it trashed would brick
    /// every holder with no in-app recovery — the restore door sits
    /// behind a permission the trashed role no longer grants. The seeder
    /// owns preset rows outright, so it un-trashes what it owns.
    ///
    /// Returns the number of roles that were created or re-synced.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn seed_default_roles(&self) -> Result<usize, CoreError> {
        let mut count = 0usize;
        for preset in ROLE_PRESETS {
            let role = preset.into_role();
            let result = self.conn.execute(
                "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                     name = excluded.name,
                     description = excluded.description,
                     permissions = excluded.permissions,
                     deleted_at = NULL",
                params![
                    role.id,
                    role.name,
                    role.description,
                    role.permissions,
                    role.created_at,
                    role.updated_at
                ],
            );
            count += result?;
        }
        Ok(count)
    }

    /// List all LIVE roles, ordered by name.
    ///
    /// A trashed role is excluded here, which is what takes it out of every
    /// picker, the drawer's taxonomy and the roster's badge lookup at once. The
    /// trash has its own read, `list_trashed_roles`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_roles(&self) -> Result<Vec<Role>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, permissions, created_at, updated_at FROM roles\n             WHERE deleted_at IS NULL ORDER BY name",
        )?;
        let rows = stmt.query_map([], role_from_row)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// The G-2 zombie-account guard, extended to the trash: `role_id` must name a
    /// role that exists AND is not soft-deleted.
    ///
    /// Why the live half is a separate question from `get_role`: that read
    /// deliberately does NOT filter `deleted_at`, because the role trash renders
    /// trashed rows through `role_dto` -> `role_holder_count` -> `get_role`. So the
    /// assignment path asks here instead of filtering there.
    ///
    /// Why it matters: a role kept assignable after being trashed can never be
    /// purged (`purge_expired_roles` refuses a row anything references), so the
    /// window would never close; and the role keeps granting while `list_roles`
    /// hides it from every picker, which is an author-visible grant with no row
    /// to revoke.
    fn require_assignable_role(&self, role_id: &str) -> Result<(), CoreError> {
        if self.get_role(role_id)?.is_none() {
            return Err(CoreError::Validation {
                field: "role_id",
                message: format!("role '{role_id}' does not exist"),
            });
        }
        let trashed: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM roles WHERE id = ?1 AND deleted_at IS NOT NULL)",
            params![role_id],
            |row| row.get(0),
        )?;
        if trashed {
            return Err(CoreError::Validation {
                field: "role_id",
                message: format!(
                    "role '{role_id}' is in the trash; restore it before assigning it"
                ),
            });
        }
        Ok(())
    }

    /// Look up a single role by id.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_role(&self, id: &str) -> Result<Option<Role>, CoreError> {
        self.role_by_id(id, false)
    }

    /// Whether this role is a LIVE role: the row exists and is not in
    /// the trash (`deleted_at IS NULL`).
    ///
    /// The role half of the holder-liveness seam ([`Self::user_is_live`]
    /// is the account half), and the ruling it encodes: **a trashed role
    /// grants nothing**. `soft_delete_role` refuses a referenced or
    /// preset role, so a trashed-but-held role arrives only via a
    /// crafted write or a sync-applied tombstone — but `get_role`
    /// deliberately does not filter `deleted_at` (the trash renders
    /// through it), so without this check such a role kept granting
    /// every permission while `list_roles` hid it from every picker:
    /// an author-visible grant with no row to revoke. Every
    /// grant-deciding read asks here instead of trusting `get_role`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails. An unknown
    /// or trashed role is `Ok(false)`, not an error.
    pub fn role_is_live(&self, role_id: &str) -> Result<bool, CoreError> {
        Ok(self.get_live_role(role_id)?.is_some())
    }

    /// Whether this role row exists AND is in the trash.
    ///
    /// Distinct from `!role_is_live`: an ABSENT row is neither live nor
    /// trashed. The workspace listing resolves role grants against a
    /// store database that may carry no role rows at all (identity
    /// lives in the global DB), so it must refuse only the row it can
    /// prove is trashed and keep its id-based resolution for the rest;
    /// the global-DB gates use [`Self::role_is_live`] and fail closed
    /// on absence too.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn role_is_trashed(&self, role_id: &str) -> Result<bool, CoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM roles WHERE id = ?1 AND deleted_at IS NOT NULL)",
            params![role_id],
            |row| row.get(0),
        )?)
    }

    /// Look up a single LIVE role by id: `None` for a missing OR
    /// trashed row.
    ///
    /// The grant-deciding sibling of [`Self::get_role`], which stays
    /// unfiltered for the trash and roster rendering. A caller that
    /// turns a role into grants reads here, so a trashed role is
    /// indistinguishable from a missing one and grants nothing.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_live_role(&self, id: &str) -> Result<Option<Role>, CoreError> {
        self.role_by_id(id, true)
    }

    fn role_by_id(&self, id: &str, live_only: bool) -> Result<Option<Role>, CoreError> {
        let sql = if live_only {
            "SELECT id, name, description, permissions, created_at, updated_at FROM roles WHERE id = ?1 AND deleted_at IS NULL"
        } else {
            "SELECT id, name, description, permissions, created_at, updated_at FROM roles WHERE id = ?1"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let result = stmt.query_row(params![id], role_from_row);
        match result {
            Ok(r) => Ok(Some(r)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

/// How long anything in the trash is kept before the 90-day sweep runs.
///
/// ONE window for both kinds of entry — staff (`purge_expired_users`) and custom
/// roles (`purge_expired_roles`). A second constant is how the two halves drift
/// apart, and "the trash holds things for 90 days" would stop being one promise.
///
/// The clock starts at `deleted_at`. The shells' retention daemon runs
/// [`Store::purge_expired_trash`] on startup and then hourly, and each trash
/// list door re-runs its own half before listing, so the window closes on
/// schedule and a stale row is never read back as restorable.
pub const TRASH_RETENTION_DAYS: i64 = 90;

/// A member sitting in the trash, with the moment they entered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedUser {
    /// The user row. Still carries its profile data until the purge anonymises
    /// it — the trash is where a wrongly-deleted member can be read back and
    /// restored before that happens.
    pub user: User,
    /// When the member entered the trash; the retention clock reads this.
    pub deleted_at: String,
}

/// A custom role sitting in the trash, with the moment it entered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedRole {
    /// The role row. Unlike a trashed member this is erased wholesale at the end
    /// of the window rather than anonymised — a role carries no personal data,
    /// and the delete guard has already proved nothing references it.
    pub role: Role,
    /// When the role entered the trash; the retention clock reads this.
    pub deleted_at: String,
}

/// What one [`Store::purge_expired_trash`] sweep erased, per trash half.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrashPurgeCounts {
    /// Staff members anonymised past the window.
    pub users: usize,
    /// Custom roles deleted past the window.
    pub roles: usize,
}

// ── User CRUD ───────────────────────────────────────────────────

impl Store<'_> {
    /// List all LIVE users, ordered by display_name.
    ///
    /// Trashed members are excluded here and nowhere else has to ask: this one
    /// read is the roster, the staff picker and the assignment editor's source,
    /// so a soft-deleted member leaves all of them at once. The trash has its
    /// own read, `list_trashed_users`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_users(&self) -> Result<Vec<User>, CoreError> {
        self.list_users_page(-1, 0)
    }

    /// List one page of users, ordered by display name.
    ///
    /// `limit` is a SQL `LIMIT` (a negative value means "no limit") and
    /// `offset` skips that many rows. Bounds are validated at the CLI
    /// boundary.
    pub fn list_users_bounded(&self, limit: i64, offset: i64) -> Result<Vec<User>, CoreError> {
        self.list_users_page(limit, offset)
    }

    /// Shared user page query; `limit < 0` means every row.
    fn list_users_page(&self, limit: i64, offset: i64) -> Result<Vec<User>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at
             FROM users WHERE deleted_at IS NULL ORDER BY display_name
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit, offset], user_from_row)?;
        rows.map(|r| exact_stored_user(r?)).collect()
    }

    /// Count live staff users (non-owner) for C1.1 quota enforcement.
    ///
    /// The owner license-holder is not "staff" — the limit applies to team
    /// members (subscription-tiers.md §3). Inactive or trashed users don't
    /// consume quota — the census reads the same liveness predicate as
    /// [`Self::user_is_live`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn count_staff_users(&self) -> Result<i64, CoreError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM users WHERE is_active = 1 AND deleted_at IS NULL AND role_id != ?1",
            params![crate::builtin_roles::OWNER],
            |row| row.get(0),
        )?)
    }

    /// Count live owner users for last-owner protection.
    ///
    /// A trashed-but-active owner row must not keep this count up: it
    /// would let the last live owner be removed behind a holder no
    /// roster shows and no gate admits.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn count_active_owners(&self) -> Result<i64, CoreError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM users WHERE is_active = 1 AND deleted_at IS NULL AND role_id = ?1",
            params![crate::builtin_roles::OWNER],
            |row| row.get(0),
        )?)
    }

    /// Whether this user is a LIVE holder: the row exists, is active,
    /// and is not in the trash (`deleted_at IS NULL`).
    ///
    /// The single holder-liveness seam every core gate asks instead of
    /// reading `is_active` alone. The trash normally requires
    /// deactivation first (`soft_delete_user` refuses an active
    /// account), so a trashed-but-active row arrives only via a crafted
    /// write or a sync-applied tombstone — but `get_user` deliberately
    /// does not filter `deleted_at` (the trash renders through it), so
    /// without this check such a row kept passing every `is_active`-only
    /// gate while login and the roster already treated it as gone.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails. An unknown,
    /// inactive or trashed user is `Ok(false)`, not an error.
    pub fn user_is_live(&self, user_id: &str) -> Result<bool, CoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1 AND is_active = 1 AND deleted_at IS NULL)",
            params![user_id],
            |row| row.get(0),
        )?)
    }

    /// Whether this user is a live Owner under the same
    /// assignment-first role resolution every permission gate uses
    /// (`Self::authorize_with`): an assignment naming another role
    /// demotes an owner row, and a corrupt assignment fails closed.
    /// For doors that are owner-only by ruling rather than by a
    /// grantable permission (transacted-customer erasure).
    ///
    /// # Errors
    ///
    /// [`CoreError::PermissionDenied`] on a corrupt assignment;
    /// [`CoreError::Db`] on a failed statement. An unknown, inactive
    /// or trashed user is `Ok(false)`, not an error.
    pub fn is_active_owner(&self, user_id: &str) -> Result<bool, CoreError> {
        let Some(user) = self.get_user(user_id)? else {
            return Ok(false);
        };
        if !self.user_is_live(user_id)? {
            return Ok(false);
        }
        let assignment = self.assignment_for_authorization(user_id)?;
        let role_id = assignment
            .as_ref()
            .map_or(user.role_id.as_str(), |a| a.role_id.as_str());
        // A trashed role grants nothing, the owner door included.
        Ok(role_id == crate::builtin_roles::OWNER && self.role_is_live(role_id)?)
    }

    /// Enforce the subscription tier's staff-user limit before creating a
    /// new staff member (C1.1 — §9 pre-launch item 1: prevents revenue
    /// leakage from unlimited Free/Plus team accounts).
    ///
    /// When the tier's `max_staff_users()` cap is reached, returns
    /// [`QuotaError::StaffLimit`](crate::subscription::QuotaError::StaffLimit) (surfaced as `SubscriptionLimitExceeded`,
    /// which the UI maps to an upgrade CTA). Unlimited tiers (`None`) pass.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SubscriptionLimitExceeded`] when the tier's
    /// staff-user cap would be exceeded, and [`CoreError::Db`] if a database
    /// query fails.
    pub fn enforce_staff_quota(&self, tier: &SubscriptionTier) -> Result<(), CoreError> {
        // W4-S1: decision centralized in `quota_gate`; same limit source
        // (`max_staff_users`), same is_active/owner-excluded count, same
        // `StaffLimit` error.
        self.enforce_creation_quota(QuotaDimension::Staff, tier)
    }

    /// Look up a single user by id.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_user(&self, id: &str) -> Result<Option<User>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at
             FROM users WHERE id = ?1",
        )?;
        let result = stmt.query_row(params![id], user_from_row);
        match result {
            Ok(u) => Ok(Some(exact_stored_user(u)?)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Look up display names for a batch of user IDs in the global database (O-M19).
    ///
    /// Avoids loading the full user table and decrypting/deserializing unrelated columns.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_user_display_names_batch(
        &self,
        user_ids: &[&str],
    ) -> Result<std::collections::HashMap<String, String>, CoreError> {
        if user_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let mut result = std::collections::HashMap::with_capacity(user_ids.len());
        for chunk in user_ids.chunks(200) {
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!("SELECT id, display_name FROM users WHERE id IN ({placeholders})");
            let mut stmt = self.conn.prepare(&sql)?;
            let params = rusqlite::params_from_iter(chunk.iter().copied());
            let mut rows = stmt.query(params)?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let name: String = row.get(1)?;
                result.insert(id, name);
            }
        }
        Ok(result)
    }

    /// Read a user's index id (1..=14,776,335).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_user_index_id(&self, user_id: &str) -> Result<Option<i64>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT index_id FROM users WHERE id = ?1")?;
        let result = stmt.query_row(params![user_id], |row| row.get(0));
        match result {
            Ok(idx) => Ok(idx),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Read a staff member's Base62 badge code (e.g. "01", "02", "100").
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_staff_code(&self, user_id: &str) -> Result<Option<String>, CoreError> {
        Ok(self.get_user_index_id(user_id)?.map(format_base62_index))
    }

    /// Read all staff codes indexed by user_id in a single query.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_staff_codes_map(
        &self,
    ) -> Result<std::collections::HashMap<String, String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, index_id FROM users WHERE deleted_at IS NULL AND index_id IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let index_id: i64 = row.get(1)?;
            Ok((id, format_base62_index(index_id)))
        })?;
        let mut map = std::collections::HashMap::new();
        for r in rows {
            let (id, code) = r?;
            map.insert(id, code);
        }
        Ok(map)
    }

    /// The centralized fail-closed authorization gate (ADR #35 D3 / spec
    /// 0047): resolve `user_id` to their role and verify the role grants
    /// `required`.
    ///
    /// Denies by default: an unregistered permission key is rejected even
    /// for the `"*"` Owner grant, and an unresolvable user or role denies
    /// rather than erroring internally. The role resolves through the
    /// user's assignment when one exists (0048); legacy users without an
    /// assignment fall back to `users.role_id`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::PermissionDenied`] when the permission is not
    /// granted (unknown permission key, unknown, inactive or trashed user,
    /// unresolvable role, or an unreadable assignment row), and
    /// [`CoreError::Db`] if a database query fails.
    pub fn require_permission(&self, user_id: &str, required: &str) -> Result<(), CoreError> {
        let assignment = self.assignment_for_authorization(user_id)?;
        self.authorize_with(user_id, required, assignment.as_ref())
    }

    /// The scope-aware gate (ADR #35 D5 / spec 0048): same as
    /// [`Self::require_permission`], plus the assignment's branch/workspace scope
    /// is evaluated for scoped assignments. Global assignments and legacy
    /// users without an assignment are not scope-restricted.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::PermissionDenied`] when the permission is not
    /// granted or the requested branch/workspace is out of the assignment's
    /// scope (also for an unknown permission key, unknown, inactive or trashed user,
    /// unresolvable role, or an unreadable assignment row), and
    /// [`CoreError::Db`] if a database query fails.
    pub fn require_permission_scoped(
        &self,
        user_id: &str,
        required: &str,
        branch: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<(), CoreError> {
        let assignment = self.assignment_for_authorization(user_id)?;
        // Scoped assignments deny when the requested branch/workspace is out
        // of scope; global assignments and legacy users (no assignment) are
        // not scope-restricted (ADR #35 D5).
        if assignment
            .as_ref()
            .is_some_and(|a| !a.matches_scope(branch, workspace))
        {
            return Err(CoreError::PermissionDenied(format!(
                "branch/workspace out of scope for user {user_id}"
            )));
        }
        self.authorize_with(user_id, required, assignment.as_ref())
    }

    /// The ADR #47 hierarchical-resource gate (ruling 2: the single scoped
    /// choke point): same as [`Self::require_permission`], plus the caller's
    /// assignment must COVER the named resource.
    ///
    /// Coverage follows ruling 3's downward-only inheritance:
    /// - an `organization` assignment covers every resource kind;
    /// - a `location` assignment covers only its own location id;
    /// - a `legal_entity` assignment covers its own entity id AND any
    ///   location belonging to it (resolved via the `locations` table's
    ///   `legal_entity_id` — the downward walk);
    /// - upward access (location → entity/org) and sibling access deny.
    ///
    /// Legacy users WITHOUT an assignment row keep spec 0048's
    /// "not scope-restricted" semantics (ruling 5's bit-for-bit behavior
    /// preservation): the permission itself is still enforced below, and
    /// tightening no-row users is deliberately deferred to the
    /// assignment-creation slice, not silently dropped.
    ///
    /// Must be called on the GLOBAL identity `Store` (users, roles, and
    /// assignments live there; store DBs carry empty `users` tables by
    /// design). The entity→location walk reads the same connection's
    /// `locations` table — on the desktop that is the global DB's copy,
    /// which is what boot resolution and the local API already consult.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::PermissionDenied`] when the permission is not
    /// granted or the assignment does not cover the named resource (also
    /// for an unknown permission key, unknown, inactive or trashed user,
    /// unresolvable role, or an unreadable assignment row), and
    /// [`CoreError::Db`] if a database query fails.
    pub fn require_permission_for_resource(
        &self,
        user_id: &str,
        required: &str,
        scope_type: crate::db::assignments::ScopeType,
        scope_id: &str,
    ) -> Result<(), CoreError> {
        let assignment = self.assignment_for_authorization(user_id)?;
        if let Some(a) = &assignment {
            // One implementation of ruling 3's inheritance, shared with the
            // diagnostics surface (`assignment_covers_resource`) and with the
            // model-layer pair rule (`Assignment::covers_resource`). An
            // unparsable scope_type row failed the load and already resolved
            // to `None` for the whole assignment, which the pair rule reads
            // as a deny — fail closed on every unreachable arm too.
            if !self.resource_covered_by(a, scope_type, scope_id)? {
                return Err(CoreError::PermissionDenied(format!(
                    "resource {scope_id} out of scope for user {user_id}"
                )));
            }
        }
        self.authorize_with(user_id, required, assignment.as_ref())
    }

    /// Shared gate body: registry deny-by-default, user resolution +
    /// liveness check ([`Self::user_is_live`]), role resolution
    /// (assignment first, `users.role_id` fallback), then
    /// `role.authorize`.
    fn authorize_with(
        &self,
        user_id: &str,
        required: &str,
        assignment: Option<&crate::db::assignments::Assignment>,
    ) -> Result<(), CoreError> {
        // Deny by default: an unregistered permission key is rejected even
        // for the global `"*"` Owner grant — the registry is the only
        // vocabulary authorization speaks (ADR #35 D3 / spec 0046 + 0047).
        if !platform_core::permission_registry::is_registered(required) {
            return Err(CoreError::PermissionDenied(format!(
                "unknown permission: {required}"
            )));
        }
        let user = self
            .get_user(user_id)?
            .ok_or_else(|| CoreError::PermissionDenied("user not found".into()))?;
        // Liveness, not `is_active` alone: a trashed-but-active holder
        // (crafted write, sync tombstone) denies here exactly as an
        // inactive one does — same uniform message, so the denial does
        // not reveal which state the row is in.
        if !self.user_is_live(user_id)? {
            return Err(CoreError::PermissionDenied("user is inactive".into()));
        }
        // The role resolves through the assignment when one exists; legacy
        // users without an assignment fall back to `users.role_id`.
        let role_id = assignment.map_or(user.role_id.as_str(), |a| a.role_id.as_str());
        // Fail closed: an unresolvable role is a denial, never an internal
        // error (a role row deleted out from under a user must not surface
        // as a crash-adjacent 500 to the frontend). The read is the LIVE
        // one: a trashed role grants nothing and denies with the same
        // not-found message, so the denial does not reveal which state
        // the row is in — and there is no fallback to the other spelling
        // (assignment vs row): resolution picked this role, and while it
        // is trashed it grants nothing.
        let role = self
            .get_live_role(role_id)?
            .ok_or_else(|| CoreError::PermissionDenied(format!("role {role_id} not found")))?;
        role.authorize(required)
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))
    }

    /// Look up a LIVE user by username.
    ///
    /// A trashed member is invisible to this lookup on purpose: it backs the
    /// login path, and a deleted account must not authenticate. The deleted_at
    /// filter is the load-bearing half — the row SURVIVES the trash (that is
    /// the design), so nothing else here would stop it resolving.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_user_by_username(&self, username: &str) -> Result<Option<User>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at
             FROM users WHERE username = ?1 AND deleted_at IS NULL",
        )?;
        let result = stmt.query_row(params![username], user_from_row);
        match result {
            Ok(u) => Ok(Some(exact_stored_user(u)?)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Insert a new user.
    ///
    /// Username is normalized to lowercase trimmed.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the username or display name is
    /// empty or overlong, or `role_id` names a missing or trashed role;
    /// [`CoreError::Conflict`] if the username is already taken;
    /// [`CoreError::SubscriptionLimitExceeded`] if an armed staff quota
    /// cap is exceeded; and [`CoreError::Db`] on database failure.
    pub fn create_user(
        &self,
        username: &str,
        pin_hash: &str,
        display_name: &str,
        role_id: &str,
    ) -> Result<User, CoreError> {
        // F-1: the user row and its default assignment are one logical
        // write — a failure between the two statements must not strand a
        // user without its assignment (repo rule: writes run in
        // transactions).
        let tx = self.conn.unchecked_transaction()?;
        let user = Store::new(&tx).create_user_in_tx(username, pin_hash, display_name, role_id)?;
        // W7-B: mirror of the locations/products veto (9264b8f67). The pre-tx
        // enforce_staff_quota armed this tier on this Store; re-check the count
        // AFTER the insert, inside the same transaction, so the verdict and the
        // write commit or roll back together. Post-insert because a pre-insert
        // count under WAL would read only its own snapshot. Same counting
        // predicate as count_staff_users (live, owner excluded) — the veto
        // must not disagree with the gate that armed it.
        let tier = self.take_armed_quota(QuotaDimension::Staff);
        if let Some(limit) = tier
            .as_ref()
            .and_then(|t| QuotaDimension::Staff.limit_for(t))
        {
            let current: i64 = tx.query_row(
                "SELECT COUNT(*) FROM users WHERE is_active = 1 AND deleted_at IS NULL AND role_id != ?1",
                params![crate::builtin_roles::OWNER],
                |r| r.get(0),
            )?;
            if current > limit {
                tx.rollback()?;
                return Err(crate::subscription::QuotaError::StaffLimit {
                    tier: tier.as_ref().map(|t| t.name().into()).unwrap_or_default(),
                    limit,
                    current: current - 1,
                }
                .into());
            }
        }
        tx.commit()?;
        Ok(user)
    }

    /// The body of [`Self::create_user`], writing on `self.conn` WITHOUT
    /// opening a transaction — the caller must already hold one on this
    /// connection. `create_user_with_profile` needs this: calling the
    /// standalone method inside its profile tx issued a nested BEGIN
    /// ("cannot start a transaction within a transaction"), silently
    /// breaking every staff creation with a profile on both clients
    /// (found 2026-08-31; same shape as the `finalize_sale_in_tx`
    /// precedent from the webhook round).
    pub(crate) fn create_user_in_tx(
        &self,
        username: &str,
        pin_hash: &str,
        display_name: &str,
        role_id: &str,
    ) -> Result<User, CoreError> {
        let username = username.trim().to_lowercase();
        // Classify the stored spelling: blank names nobody, and a control
        // character mints an account the login door refuses to sign in.
        validate_identity_exact("username", &username)?;
        // CHARACTERS, not bytes -- measured once so the check and the reported number
        // cannot disagree. The message has always said "100 characters" while
        // `username.len()` counted UTF-8 bytes, so a 100-character accented username was
        // refused with the self-contradicting "must not exceed 100 characters, got 200".
        let username_chars = username.chars().count();
        if username_chars > 100 {
            return Err(CoreError::Validation {
                field: "username",
                message: format!("username must not exceed 100 characters, got {username_chars}"),
            });
        }
        if display_name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "display_name",
                message: "display name must not be empty".into(),
            });
        }
        // Same unit correction as the username above: a display name is text, and the
        // message counts characters.
        let display_name_chars = display_name.chars().count();
        if display_name_chars > 255 {
            return Err(CoreError::Validation {
                field: "display_name",
                message: format!(
                    "display name must not exceed 255 characters, got {display_name_chars}"
                ),
            });
        }
        self.require_assignable_role(role_id)?;

        let id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let index_id =
            self.allocate_entity_index_on_conn(self.conn, "default", EntityIndexKind::User, &now)?;

        self.conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at, index_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, username, pin_hash, display_name.trim(), role_id, now, now, index_id],
        )
        .map_err(|e| match e {
            // SQLITE_CONSTRAINT_UNIQUE only: a CHECK/FK/trigger failure
            // is Db, not a username conflict (the inventory mapping
            // applies the same rule to its own UNIQUE column).
            rusqlite::Error::SqliteFailure(ref err, _) if err.extended_code.get() == 2067 => {
                CoreError::Conflict {
                    entity: "user",
                    field: "username",
                }
            }
            other => other.into(),
        })?;

        // Every user gets their single effective assignment (ADR #35 D5 /
        // spec 0048): a default global-mode assignment mirroring the role.
        self.conn.execute(
            "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
             VALUES (?1, ?2, 'global', 'all', 'all')",
            params![id, role_id],
        )?;

        Ok(User {
            id,
            username,
            pin_hash: pin_hash.to_owned(),
            display_name: display_name.trim().to_owned(),
            role_id: role_id.to_owned(),
            is_active: true,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Update an existing user.
    ///
    /// Username is normalized to lowercase trimmed.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the display name is empty or
    /// overlong, or `role_id` names a missing or trashed role;
    /// [`CoreError::NotFound`] if no live user has `id`;
    /// [`CoreError::SubscriptionLimitExceeded`] if an armed staff quota
    /// cap is exceeded by a reactivation; and [`CoreError::Db`] on
    /// database failure.
    pub fn update_user(
        &self,
        id: &str,
        username: &str,
        display_name: &str,
        role_id: &str,
        is_active: bool,
    ) -> Result<User, CoreError> {
        // F-1: the user row and its assignment role sync are one logical
        // write.  Callers that already hold a transaction (e.g.
        // `update_staff_scoped` in the desktop client) MUST use
        // `update_user_in_tx` instead to avoid a nested BEGIN.
        let tx = self.conn.unchecked_transaction()?;
        let user =
            Store::new(&tx).update_user_in_tx(id, username, display_name, role_id, is_active)?;
        tx.commit()?;
        Ok(user)
    }

    /// The body of [`Self::update_user`], writing on `self.conn` WITHOUT
    /// opening a transaction — the caller must already hold one on this
    /// connection.  `update_staff_scoped` in the desktop client needs this
    /// because it wraps the whole profile+PIN+assignment update in one
    /// outer transaction (same shape as the `create_user_in_tx` precedent
    /// from `3cb756db`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the display name is empty or
    /// overlong, or `role_id` names a missing or trashed role;
    /// [`CoreError::NotFound`] if no live user has `id`;
    /// [`CoreError::SubscriptionLimitExceeded`] if an armed staff quota
    /// cap is exceeded by a reactivation; and [`CoreError::Db`] on
    /// database failure.
    pub fn update_user_in_tx(
        &self,
        id: &str,
        username: &str,
        display_name: &str,
        role_id: &str,
        is_active: bool,
    ) -> Result<User, CoreError> {
        let username = username.trim().to_lowercase();
        // Same classification as create: the update door refused neither
        // blank nor control nor overlong, stranding the renamed account.
        validate_identity_exact("username", &username)?;
        if username.chars().count() > 100 {
            return Err(CoreError::Validation {
                field: "username",
                message: format!(
                    "username must not exceed 100 characters, got {}",
                    username.chars().count()
                ),
            });
        }
        if display_name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "display_name",
                message: "display name must not be empty".into(),
            });
        }
        // G-2: same zombie-account guard as create_user — a role change to
        // a nonexistent role must fail with a typed error before any write.
        self.require_assignable_role(role_id)?;

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // `deleted_at IS NULL` is a guard, not a filter on the WHERE: a trashed
        // member is not editable, and without it a crafted call could set
        // is_active = 1 on a row that BOTH the login path and the roster filter
        // out — an active account nobody can see. Restoring is the door back.
        let rows = self.conn.execute(
            "UPDATE users SET username = ?1, display_name = ?2, role_id = ?3, is_active = ?4, updated_at = ?5 \
             WHERE id = ?6 AND deleted_at IS NULL",
            params![username, display_name.trim(), role_id, is_active, now, id],
        )?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "user",
                id: id.to_owned(),
            });
        }
        // C1.1 / W7-B, the INACTIVE -> ACTIVE door. `create_user` vetoes a
        // staff insert that pushed the tier's count over its cap; a
        // reactivation adds exactly the same active row to exactly the same
        // count, so it walks the same veto — otherwise deactivate -> create ->
        // reactivate exceeds the cap while every individual step is allowed.
        // The caller arms this dimension on THIS Store only when the update is
        // a reactivation (an already-active edit or a deactivation must never
        // be refused because the plan is full), so an un-armed Store — every
        // other caller, including the standalone `update_user` — is the legacy
        // un-gated path. Post-update and inside the caller's transaction, for
        // the same WAL reason `create_user` counts after its insert: two
        // concurrent reactivations cannot both pass a pre-tx gate at
        // `current == limit - 1`. Same literal predicate as
        // `count_staff_users` (live, owner excluded).
        if let Some(tier) = self.take_armed_quota(QuotaDimension::Staff)
            && let Some(limit) = QuotaDimension::Staff.limit_for(&tier)
        {
            let current: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM users WHERE is_active = 1 AND deleted_at IS NULL AND role_id != ?1",
                params![crate::builtin_roles::OWNER],
                |r| r.get(0),
            )?;
            if current > limit {
                // The caller owns the transaction; returning here makes its
                // `?` unwind and the transaction guard roll the UPDATE back.
                return Err(crate::subscription::QuotaError::StaffLimit {
                    tier: tier.name().into(),
                    limit,
                    current: current - 1,
                }
                .into());
            }
        }
        // Keep the assignment role in sync — the scope columns and scope rows
        // of an existing assignment are preserved (only the role follows).
        self.conn.execute(
            "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, updated_at)
             VALUES (?1, ?2, 'global', 'all', 'all', ?3)
             ON CONFLICT(user_id) DO UPDATE SET role_id = excluded.role_id, updated_at = excluded.updated_at",
            params![id, role_id, now],
        )?;
        self.get_user(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "user",
            id: id.to_owned(),
        })
    }

    /// Update only the `pin_hash` for a user (STAFF-03 PIN rotation).
    ///
    /// Used by the staff-management PIN-reset path. The caller must already
    /// have validated and hashed the new PIN; this method never accepts a
    /// plaintext PIN.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no user has `id`, and
    /// [`CoreError::Db`] on database failure.
    pub fn update_user_pin(&self, id: &str, pin_hash: &str) -> Result<User, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = self.conn.execute(
            "UPDATE users SET pin_hash = ?1, updated_at = ?2 WHERE id = ?3",
            params![pin_hash, now, id],
        )?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "user",
                id: id.to_owned(),
            });
        }
        self.get_user(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "user",
            id: id.to_owned(),
        })
    }

    /// Move a member to the trash (the soft delete).
    ///
    /// REFUSES AN ACTIVE ACCOUNT, here and not only in the UI: deactivating
    /// first is the policy, and the command layer is not the only caller. A
    /// second delete on the same member is refused too, so a double-click
    /// cannot silently restart the retention clock.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no user has `id`;
    /// [`CoreError::Validation`] if the user is still active or is already
    /// in the trash; and [`CoreError::Db`] on database failure.
    pub fn soft_delete_user(&self, id: &str) -> Result<User, CoreError> {
        let user = self.get_user(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "user",
            id: id.to_owned(),
        })?;
        if user.is_active {
            return Err(CoreError::Validation {
                field: "is_active",
                message: "deactivate this member before deleting them".into(),
            });
        }
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // C18 P3: the trash UPDATE and the quota-marker refresh are one unit of
        // work. The markers are a MATERIALISED read of the live counts (the
        // refresh clears and re-inserts), so a failure after the UPDATE would
        // leave the trash row committed while `over_quota_markers` still
        // describes the pre-delete population — a report that disagrees with
        // the rows it summarises until the next unrelated write refreshes it.
        // `persist_over_quota_markers` uses a SAVEPOINT, so it nests inside the
        // transaction opened here.
        let tx = if self.conn.is_autocommit() {
            Some(self.conn.unchecked_transaction()?)
        } else {
            None
        };
        let rows = self.conn.execute(
            "UPDATE users SET deleted_at = ?1, updated_at = ?1, index_id = NULL \
             WHERE id = ?2 AND deleted_at IS NULL",
            params![now, id],
        )?;
        if rows == 0 {
            return Err(CoreError::Validation {
                field: "deleted_at",
                message: "this member is already in the trash".into(),
            });
        }
        self.persist_over_quota_markers()?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(user)
    }

    /// Take a member back out of the trash.
    ///
    /// They return INACTIVE, exactly as the delete found them: deletion
    /// requires an inactive account, so restoring must not become a back door
    /// to re-granting access — the operator reactivates deliberately through
    /// `update_user`, and that is the audited step. A purged tombstone is not
    /// restorable: its personal data is erased, and bringing the row back
    /// would claim otherwise.
    ///
    /// A row PAST its retention window is not restorable either, and that is a
    /// predicate here rather than a consequence of the purge having run:
    /// between the last daemon sweep (or a list taken at day 89) and a
    /// restore clicked after the deadline nothing has purged anything, and the
    /// window would otherwise be enforced only for a caller that happened to
    /// list first. The cutoff mirrors `purge_expired_users` exactly — the same
    /// `TRASH_RETENTION_DAYS`, the same strict-before comparison — so a row is
    /// restorable precisely when it is still purgeable-eligible, and the two
    /// clocks cannot drift into a state where a row is neither swept nor
    /// restorable.
    ///
    /// The badge code is the one thing the delete genuinely took away, and the
    /// restore issues a fresh one: [`Self::soft_delete_user`] releases the number
    /// for recycling, so a code the shop handed to a new member in the meantime
    /// cannot be pulled back. `index_id` is allocated lowest-free, so a member
    /// restored before their number was reused gets the same badge back.
    ///
    /// The refusal is `NotFound`, the answer an absent or purged row already
    /// gets: the trash is not a way to prove a row exists.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if the user is absent, already
    /// purged, or past its trash-retention window, and [`CoreError::Db`]
    /// on database failure.
    pub fn restore_user(&self, id: &str) -> Result<User, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(TRASH_RETENTION_DAYS))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // The UPDATE and the badge re-issue are one unit of work: a restore that
        // un-trashed the row but failed to hand back a code would leave the member
        // live and unbadged, which is the state this fix exists to end.
        let tx = if self.conn.is_autocommit() {
            Some(self.conn.unchecked_transaction()?)
        } else {
            None
        };
        let rows = self.conn.execute(
            "UPDATE users SET deleted_at = NULL, updated_at = ?1 \
             WHERE id = ?2 AND deleted_at IS NOT NULL AND purged_at IS NULL AND deleted_at >= ?3",
            params![now, id, cutoff],
        )?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "user",
                id: id.to_owned(),
            });
        }
        // The badge code comes back with the member. `soft_delete_user` RELEASED it
        // on purpose (the allocator recycles the lowest free number and the unique
        // index would refuse a new member a number a trashed row still holds), and
        // nothing else reallocates for an existing user — so without this line the
        // returning member kept a NULL index_id for good: no `#code` badge in the
        // roster, invisible to the roster code search, while every live peer had one.
        // Lowest-free means a code nobody recycled comes back unchanged.
        let index_id =
            self.allocate_entity_index_on_conn(self.conn, "default", EntityIndexKind::User, &now)?;
        self.conn.execute(
            "UPDATE users SET index_id = ?1 WHERE id = ?2",
            params![index_id, id],
        )?;
        self.persist_over_quota_markers()?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        self.get_user(id)?.ok_or_else(|| CoreError::NotFound {
            entity: "user",
            id: id.to_owned(),
        })
    }

    /// Everything in the trash, newest first. Purged tombstones are not listed:
    /// there is nothing left to read back or restore.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_trashed_users(&self) -> Result<Vec<TrashedUser>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at, deleted_at \
             FROM users WHERE deleted_at IS NOT NULL AND purged_at IS NULL \
             ORDER BY deleted_at DESC",
        )?;
        let rows = stmt.query_map([], |row| Ok((user_from_row(row)?, row.get("deleted_at")?)))?;
        rows.map(|r| {
            let (user, deleted_at) = r?;
            Ok(TrashedUser {
                user: exact_stored_user(user)?,
                deleted_at,
            })
        })
        .collect()
    }

    /// Erase the personal data of every member whose retention window has
    /// closed, returning how many were erased.
    ///
    /// ANONYMISE, NEVER DELETE. `inventory_shifts.user_id` and
    /// `inventory_transactions.staff_id` are ON DELETE RESTRICT, and
    /// `audit_log.user_id` is NOT NULL with no cascade, so a row delete fails
    /// for anyone with history — and deleting the history instead would take
    /// the books with it. The row stays on as a tombstone the historical rows
    /// still resolve to; what goes is the person: name, contact details,
    /// identity, pay, avatar, notes, and the username itself (rewritten to
    /// `deleted-<id>`, which also frees the handle for a new member).
    ///
    /// `pin_hash` is blanked as well, so the account could not authenticate
    /// even without the `deleted_at` filter on the login lookup — verify_pin
    /// fails closed on a malformed hash.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn purge_expired_users(&self) -> Result<usize, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // Timestamps are fixed-width RFC 3339 millis, so comparing the strings
        // compares the instants.
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(TRASH_RETENTION_DAYS))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = self.conn.execute(
            "UPDATE users SET \
                 username = 'deleted-' || id, display_name = 'Deleted staff', pin_hash = '', \
                 date_of_birth = NULL, phone = NULL, national_id_type = NULL, national_id = NULL, \
                 email = NULL, monthly_take_home_minor = NULL, emergency_contact_name = NULL, \
                 emergency_contact_phone = NULL, emergency_contact_relationship = NULL, \
                 job_title = '', notes = '', address = NULL, language = NULL, avatar = NULL, \
                 tax_id = NULL, national_id_expires_at = NULL, hire_date = NULL, \
                 national_id_hash = NULL, purged_at = ?1, updated_at = ?1 \
             WHERE deleted_at IS NOT NULL AND purged_at IS NULL AND deleted_at < ?2",
            params![now, cutoff],
        )?;
        Ok(rows)
    }

    /// Sweep BOTH trash halves past the retention window in one call:
    /// expired staff anonymised ([`Self::purge_expired_users`]), expired
    /// custom roles deleted ([`Self::purge_expired_roles`]).
    ///
    /// This is the entry point the shells' retention daemon runs on
    /// startup and then hourly, so the 90-day promise closes on schedule
    /// whether or not anyone ever opens a trash list. The trash list
    /// doors keep running their own half before listing — every sweep
    /// here is idempotent, so the overlap costs one empty query and a
    /// stale row is still never listed as restorable after its deadline.
    ///
    /// Both halves are attempted even when one fails: a permanently
    /// failing staff sweep must not block role erasure for ever, or the
    /// reverse. The first error is returned for the caller to log; the
    /// half that succeeded stays done and the next tick retries the rest.
    ///
    /// # Errors
    ///
    /// Returns the first [`CoreError::Db`] either half produced.
    pub fn purge_expired_trash(&self) -> Result<TrashPurgeCounts, CoreError> {
        let users = self.purge_expired_users();
        let roles = self.purge_expired_roles();
        match (users, roles) {
            (Ok(users), Ok(roles)) => Ok(TrashPurgeCounts { users, roles }),
            (Err(e), _) => Err(e),
            (_, Err(e)) => Err(e),
        }
    }
}

// ── Login attempt rate limiting (persistent) ──────────────────────────
//
// STAFF-07 (audit-open-findings): per-account throttling is combined with
// per-device and global abuse controls and exponential backoff instead of a
// fixed short lock. The implementation lives in the [`login`] submodule: all
// rows are persisted in `login_attempts`, so lockouts survive app restarts.

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "staff_tests.rs"]
mod tests;
