/*
last audited 31-08-26 by RSA-Agent (user-role campaign, Section G)
crate: kasirmu-cli | status: SAFE | lint: CLEAN
findings: clean local-operator surface — list/get/create only, no delete; CLI-3 PHC envelope validation fails closed before store (a typo'd hash would otherwise yield a 201 + permanently locked-out user); typed CoreError mapping; local trust domain by design (no RBAC gate — the CLI holder already owns the DB file); no quota check consistent with the owner-tool role, unlike the cloud API (see users.rs G-1)
next: none | perf: N/A
*/
//! User commands.
//!
//! `run_user` dispatches the clap user actions onto the `Store` facade.
//! `run_user_create` validates the `--pin-hash` argument as an argon2
//! PHC string before storing (CLI-3), because a typo'd value would
//! otherwise never verify and silently lock the new user out.

use anyhow::{Context, Result};
use rusqlite::Connection;

use kasirmu_core::CoreError;
use kasirmu_core::db::Store;

use crate::cli::{UserAction, UserArgs};
use crate::error::CliError;

/// Dispatch a user subcommand.
pub(crate) fn run_user(conn: &Connection, args: UserArgs) -> Result<()> {
    let store = Store::new(conn);

    match args.action {
        UserAction::List { limit, offset } => run_user_list(&store, limit, offset),
        UserAction::Get { id } => run_user_get(&store, &id),
        UserAction::Create {
            username,
            pin_hash,
            display_name,
            role_id,
        } => run_user_create(&store, &username, &pin_hash, &display_name, &role_id),
        UserAction::Update {
            id,
            username,
            display_name,
            role_id,
            active,
        } => run_user_update(
            &store,
            &id,
            username.as_deref(),
            display_name.as_deref(),
            role_id.as_deref(),
            active,
        ),
        UserAction::SetPin { id, pin } => run_user_set_pin(&store, &id, &pin),
    }
}

/// List users.
pub(crate) fn run_user_list(
    store: &Store<'_>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<()> {
    let (limit, offset) = crate::commands::page_bounds(limit, offset)?;
    // Probe one extra row so a full page can say it was cut, without a
    // second COUNT query. `limit < 0` keeps the unpaged default.
    let probe = if limit < 0 { -1 } else { limit + 1 };
    let mut rows = store
        .list_users_bounded(probe, offset)
        .context("listing users")?;
    let truncated = limit >= 0 && rows.len() as i64 > limit;
    if truncated {
        rows.truncate(limit as usize);
        crate::output::status_line(format_args!(
            "truncated to {limit} row(s); pass --offset {} to continue",
            offset + limit
        ));
    }

    let users = rows;

    if crate::output::is_json() {
        let rows: Vec<UserJson<'_>> = users.iter().map(UserJson::from).collect();
        crate::output::json(&rows)?;
        return Ok(());
    }

    if users.is_empty() {
        println!("No users found.");
        return Ok(());
    }

    println!(
        "{:<40} {:<16} {:<24} {:<12} Active",
        "ID", "Username", "Display Name", "Role"
    );
    println!("{:-<40} {:-<16} {:-<24} {:-<12} {:-}", "", "", "", "", "");

    for u in &users {
        let active = if u.is_active { "yes" } else { "no" };
        println!(
            "{:<40} {:<16} {:<24} {:<12} {}",
            u.id, u.username, u.display_name, u.role_id, active
        );
    }

    Ok(())
}

/// The JSON shape of a user.
///
/// Deliberately NOT `serde_json::to_value(&user)`: `User` derives `Serialize`
/// with `pin_hash` present, and a `--format json` listing must never carry the
/// credential verifier out of the store. This DTO names every safe field and
/// nothing else.
#[derive(serde::Serialize)]
pub(crate) struct UserJson<'a> {
    pub(crate) id: &'a str,
    pub(crate) username: &'a str,
    pub(crate) display_name: &'a str,
    pub(crate) role_id: &'a str,
    pub(crate) is_active: bool,
    pub(crate) created_at: &'a str,
    pub(crate) updated_at: &'a str,
}

impl<'a> From<&'a kasirmu_core::User> for UserJson<'a> {
    fn from(user: &'a kasirmu_core::User) -> Self {
        Self {
            id: &user.id,
            username: &user.username,
            display_name: &user.display_name,
            role_id: &user.role_id,
            is_active: user.is_active,
            created_at: &user.created_at,
            updated_at: &user.updated_at,
        }
    }
}

/// Print one user.
pub(crate) fn run_user_get(store: &Store<'_>, id: &str) -> Result<()> {
    match store.get_user(id).context("looking up user")? {
        Some(u) => {
            if crate::output::is_json() {
                crate::output::json(&UserJson::from(&u))?;
                return Ok(());
            }
            println!("ID:       {}", u.id);
            println!("Username: {}", u.username);
            println!("Name:     {}", u.display_name);
            println!("Role:     {}", u.role_id);
            println!("Active:   {}", if u.is_active { "yes" } else { "no" });
            println!("Created:  {}", u.created_at);
            println!("Updated:  {}", u.updated_at);
        }
        None => {
            return Err(CliError::not_found("user", id).into());
        }
    }
    Ok(())
}

/// Validate that a `--pin-hash` argument is a well-formed argon2 PHC
/// string (CLI-3 fix).
///
/// A typo'd or non-PHC value would otherwise be stored verbatim and can
/// never verify — `verify_pin` treats unparseable hashes as a clean
/// mismatch — silently locking the new user out. Fail closed at the CLI
/// boundary instead.
///
/// CLI-USER-CREATE-BOGUS-ARGON2-VARIANT-01: the check must name the three
/// real Argon2 identifiers (`argon2d`, `argon2i`, `argon2id`), not merely a
/// prefix. `verify_pin` hands the parsed hash to the argon2 crate, whose
/// `Algorithm` parser accepts exactly those three; a `$argon2x$…` hash used
/// to pass the prefix match, store, and lock the user out permanently.
///
/// The same lockout class covers hashes that parse as PHC but that the
/// verifier cannot compute: a hash segment-less string (`…$salt` with no
/// `$<output>`), or a version/params tuple `argon2` refuses (`v=99`, a
/// missing `m`/`t`/`p`). Run the verifier's own parsing over the candidate —
/// `argon2::Params::try_from`, version ∈ {none, 16, 19}, salt + hash both
/// present — so `user create` only stores what `verify_pin` can verify.
pub(crate) fn validate_phc_pin_hash(pin_hash: &str) -> Result<()> {
    use argon2::password_hash::PasswordHash;
    let parsed = PasswordHash::new(pin_hash)
        .map_err(|e| anyhow::anyhow!("--pin-hash is not a valid PHC string: {e}"))?;
    let alg = parsed.algorithm.as_str();
    if !matches!(alg, "argon2d" | "argon2i" | "argon2id") {
        anyhow::bail!(
            "--pin-hash must be an argon2 hash (got algorithm '{alg}'; expected argon2d, argon2i or argon2id)"
        );
    }
    if parsed.salt.is_none() || parsed.hash.is_none() {
        anyhow::bail!(
            "--pin-hash must carry both a salt and a hash output (this PHC string has no {} segment)",
            if parsed.salt.is_none() {
                "salt"
            } else {
                "hash output"
            }
        );
    }
    if let Some(version) = parsed.version
        && !matches!(version, 0x10 | 0x13)
    {
        anyhow::bail!(
            "--pin-hash has unsupported argon2 version {version} (expected v=16 or v=19)"
        );
    }
    argon2::Params::try_from(&parsed).map_err(|e| {
        anyhow::anyhow!("--pin-hash carries argon2 params this build cannot verify: {e}")
    })?;
    Ok(())
}

/// CLI-USER-CREATE-UNSEEDED-ROLES-01: on a migrated-but-never-seeded store
/// (the state `kasir migrate --db <path>` leaves) the `roles` table is empty,
/// so `create_user` refuses every role id with `role '<id>' does not exist`.
/// That message hides the real cause and the remedy, unlike `kasir import`
/// which names `kasir init-db --db <path>` in the same state. When the role
/// table is completely empty and the missing role is the reason creation
/// failed, name the seeding remedy instead; a store that has roles but not
/// the requested one (a typo or a wrong id) keeps the plain refusal.
fn explain_empty_roles_store(store: &Store<'_>, role_id: &str) -> Option<anyhow::Error> {
    let role_count: i64 = store
        .conn()
        .query_row("SELECT COUNT(*) FROM roles", [], |row| row.get(0))
        .ok()?;
    if role_count != 0 {
        return None;
    }
    let path = store
        .conn()
        .path()
        .filter(|p| !p.is_empty())
        .unwrap_or("<unknown path>")
        .to_string();
    Some(anyhow::anyhow!(
        "Validation error: role '{role_id}' does not exist — this store has the migrated schema but its roles table is empty (the built-in role presets were never seeded). Seed them by running `kasir init-db --db {path}` on a fresh store (it applies the migrations and seeds the presets), or open the store once in the app so its first-run provisioning runs, then retry. Nothing was created."
    ))
}

/// Create a user.
pub(crate) fn run_user_create(
    store: &Store<'_>,
    username: &str,
    pin_hash: &str,
    display_name: &str,
    role_id: &str,
) -> Result<()> {
    // CLI-3 fix: a typo'd or non-PHC `--pin-hash` value would be stored
    // verbatim and can never verify (verify_pin treats unparseable hashes
    // as a clean mismatch), silently locking the new user out. Validate the
    // argon2 PHC envelope up front with a fail-closed check.
    validate_phc_pin_hash(pin_hash)?;
    let u = store
        .create_user(username, pin_hash, display_name, role_id)
        .map_err(|e| match e {
            CoreError::Validation { field, message } => {
                if message == format!("role '{role_id}' does not exist")
                    && let Some(refusal) = explain_empty_roles_store(store, role_id)
                {
                    return CliError::Runtime(refusal);
                }
                // CLI-USER-CREATE-VALIDATION-FIELD-01: keep the core field.
                // Rewriting every refusal to `role_id` told JSON consumers a
                // blank username/display name was a role problem.
                CliError::Validation { field, message }
            }
            other => CliError::from_core(&other),
        })?;

    println!("Created user: {} ({})", u.display_name, u.username);
    Ok(())
}

/// Update the fields the operator named, keeping every field they omitted.
///
/// `Store::update_user` takes the complete row, so the current user is read
/// first and only the named fields are replaced. That read-then-write is not
/// atomic; a concurrent edit between the two can lose the other editor's
/// change to a field this command passed through. Acceptable for a
/// single-operator CLI, and stated here so the next reader does not assume
/// compare-and-swap semantics the store does not offer.
pub(crate) fn run_user_update(
    store: &Store<'_>,
    id: &str,
    username: Option<&str>,
    display_name: Option<&str>,
    role_id: Option<&str>,
    active: Option<bool>,
) -> Result<()> {
    let current = store
        .get_user(id)
        .context("looking up user")?
        .ok_or_else(|| CliError::not_found("user", id))?;

    // CLI-USER-UPDATE-BLANK-USERNAME-01: the core update path trims the
    // username but never refuses a blank/overlong one (create refuses
    // both), so `--username "   "` stored an empty login name no lookup
    // can name. Hold named fields to the create bounds before any write.
    if let Some(named) = username {
        let trimmed = named.trim();
        if trimmed.is_empty() {
            return Err(CliError::Validation {
                field: "username",
                message: "username must not be empty".into(),
            }
            .into());
        }
        let chars = trimmed.chars().count();
        if chars > 100 {
            return Err(CliError::Validation {
                field: "username",
                message: format!("username must not exceed 100 characters, got {chars}"),
            }
            .into());
        }
    }
    if let Some(named) = display_name {
        let chars = named.chars().count();
        if chars > 255 {
            return Err(CliError::Validation {
                field: "display_name",
                message: format!("display name must not exceed 255 characters, got {chars}"),
            }
            .into());
        }
    }

    // CLI-USER-UPDATE-DUPLICATE-USERNAME-01: the core update path does not
    // map the username UNIQUE constraint (create does), so renaming onto
    // another user surfaced as a raw database runtime error (exit 1)
    // instead of the conflict (exit 5) the same collision gets on create.
    // Pre-check the normalised name within the current user's tenant —
    // trashed rows included, because the UNIQUE index includes them.
    if let Some(named) = username {
        let normalised = named.trim().to_lowercase();
        if normalised != current.username {
            let taken: bool = store
                .conn()
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM users WHERE username = ?1 AND id <> ?2 \
                     AND tenant_id = (SELECT tenant_id FROM users WHERE id = ?2))",
                    rusqlite::params![normalised, id],
                    |row| row.get(0),
                )
                .context("checking username availability")?;
            if taken {
                return Err(CliError::Conflict {
                    message: "user already exists (username)".into(),
                }
                .into());
            }
        }
    }

    let username = username.unwrap_or(&current.username);
    let display_name = display_name.unwrap_or(&current.display_name);
    let role_id = role_id.unwrap_or(&current.role_id);
    let is_active = active.unwrap_or(current.is_active);

    let user = store
        .update_user(id, username, display_name, role_id, is_active)
        .map_err(|error| match error {
            CoreError::Validation { field, message } => CliError::Validation { field, message },
            other => CliError::from_core(&other),
        })?;

    if crate::output::mutation(serde_json::json!({
        "ok": true,
        "user": UserJson::from(&user),
    }))? {
        return Ok(());
    }
    println!("Updated user: {} ({})", user.display_name, user.username);
    Ok(())
}

/// Replace a user's PIN, hashing it with the same Argon2id parameters the
/// desktop app verifies with (`kasirmu_core::auth::hash_pin`).
///
/// The plaintext never leaves this function: the stored value is the PHC
/// string, the text result prints only the id, and the JSON result uses
/// [`UserJson`], which has no `pin_hash` field.
pub(crate) fn run_user_set_pin(store: &Store<'_>, id: &str, pin: &str) -> Result<()> {
    let pin = pin.trim();
    if !(4..=64).contains(&pin.chars().count()) {
        return Err(CliError::Validation {
            field: "pin",
            message: "PIN must be 4-64 characters".into(),
        }
        .into());
    }
    let hash = kasirmu_core::auth::hash_pin(pin)
        .map_err(|error| CliError::Runtime(anyhow::anyhow!("hashing the PIN: {error}")))?;
    let user = store
        .update_user_pin(id, &hash)
        .map_err(|error| CliError::from_core(&error))?;

    if crate::output::mutation(serde_json::json!({
        "ok": true,
        "user": UserJson::from(&user),
    }))? {
        return Ok(());
    }
    println!("Updated PIN for user: {}", user.id);
    Ok(())
}
