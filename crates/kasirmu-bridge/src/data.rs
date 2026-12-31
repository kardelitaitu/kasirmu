//! Data-management command bodies (Wave F): backup, restore, .kasirpkg export
//! and .kasirpkg import — the tauri-free half of
//! apps/desktop-tauri/src/commands/data.rs.
//!
//! Key items: the wire DTOs, the two quota batch gates
//! (gate_import_product_batch, gate_import_user_batch), the settings redaction
//! rule (exportable_settings_rows), the path-traversal guard
//! (validate_contained_path), the ten command bodies, and the C8 restore
//! surface (list_restore_candidates / restore_prepare / restore_status), which
//! REQUEST a restore by writing `<db>.restore-request.json` for the boot path
//! to consume — it never performs one.
//!
//! Every body is a verbatim port. Filesystem calls stay as written (std::fs on
//! IPC-supplied paths is headless-safe). The only value the shell still supplies
//! is the live database path: default_backup_path derives the backup target from
//! it, so each path-taking command receives `db_path: &Path` from its shim,
//! mirroring the settings-lane precedent. Gate kind and order, the pre-transaction
//! position of both quota gates, the single unchecked_transaction boundary, the
//! settings redaction on both arms and every error string are unchanged.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use kasirmu_core::db::{Store, validate_candidate};
// `data_tests.rs` names `BACKUP_GENERATIONS` through `use super::*`; the
// production reader of it moved to `data/restore.rs`, so an unconditional
// import here would be unused in the lib build.
use kasirmu_core::Settings;
#[cfg(test)]
use kasirmu_core::db::BACKUP_GENERATIONS;
use kasirmu_core::kasirpkg::{KasirpkgHeader, KasirpkgPayload, export_kasirpkg, import_kasirpkg};
use kasirmu_core::permissions;
use kasirmu_core::settings::{IngestPolicy, IngestPolicyKind};
use kasirmu_core::subscription::{SubscriptionLifecycleState, TenantSubscription};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── DTOs ──────────────────────────────────────────────────────────

pub mod dto;
pub use dto::{
    BackupResult, BackupStatus, ExportDataArgs, ExportDataResult, ImportDataArgs, ImportDataResult,
    ImportPreviewArgs, ImportPreviewResult, ListRestoreCandidatesResult, RestoreCandidate,
    RestorePrepareArgs, RestorePrepareResult, RestoreStatus,
};
// `RestoreRequest` is the on-disk boot-path record: private to the data MODULE
// (not part of the IPC surface), so it is imported for the boot reader rather
// than re-exported.
use dto::RestoreRequest;

// ── Helpers ───────────────────────────────────────────────────────

pub mod helpers;
pub use helpers::{exportable_settings_rows, gate_import_product_batch, gate_import_user_batch};
// The three path/size helpers are private to the data MODULE (not IPC surface),
// so the command bodies below import them rather than re-exporting.
use helpers::{
    EXPORT_ARMS, created_at_in_window, default_backup_path, distinct_admitted_settings_keys,
    export_date_window, human_size, protected_db_paths, refuse_duplicate_identities,
    resolve_export_types, validate_contained_path, validate_new_output_path,
    validate_overwrite_output_path, write_new_file,
};

// ── Commands ──────────────────────────────────────────────────────

/// The body of the scoped backup-status read., without the warning.
///
/// Private on purpose: only the DATA_EXPORT-gated scoped twin reaches it
/// (BR-S1 removed the ungated entry point).
async fn backup_status_direct(db_path: &Path) -> Result<BackupStatus, BridgeError> {
    let backup_path = default_backup_path(db_path);
    let (last_backup, last_backup_size) = match std::fs::metadata(&backup_path) {
        Ok(meta) => {
            let modified = meta.modified().ok().map(|t| {
                let dt: chrono::DateTime<chrono::Local> = t.into();
                dt.format("%Y-%m-%d %H:%M:%S").to_string()
            });
            let size = Some(human_size(meta.len()));
            (modified, size)
        }
        Err(_) => (None, None),
    };
    Ok(BackupStatus {
        last_backup,
        last_backup_size,
    })
}

/// The body of the scoped backup create., without the warning. Private for the same reason as
/// backup_status_direct: only the gated twin can reach it without emitting the
/// event.
async fn create_backup_direct(
    ctx: &BridgeCtx<'_>,
    db_path: &Path,
) -> Result<BackupResult, BridgeError> {
    let output = default_backup_path(db_path);
    // Preflight disk space before creating backup snapshot (Phase 3 data layer)
    let output_path = Path::new(&output);
    if let Ok(space) = platform_instance_guard::get_disk_space(output_path) {
        let db_size = std::fs::metadata(db_path).map_or(0, |m| m.len());
        let required_bytes = db_size.saturating_add(50 * 1024 * 1024);
        if space.available_bytes < required_bytes {
            return Err(BridgeError::Invalid(format!(
                "insufficient disk space for backup: {} bytes available, {} bytes required",
                space.available_bytes, required_bytes
            )));
        }
    }
    // BR-C4: the snapshot is the only thing that needs the global connection
    // guard, so the guard's scope ends with it. It used to stay held through the
    // `metadata` stat below — a filesystem call that can block on a slow or
    // network volume while every other command in the app waits on the
    // connection. The size is read AFTER the guard is released because the file
    // is already complete by then; `store.backup` writes it synchronously and
    // nothing else may write it under the same guard.
    {
        let conn = ctx.lock_global().await;
        let store = Store::new(&conn);
        store.backup(&output)?;
    }
    let size_bytes = std::fs::metadata(&output).map_or(0, |m| m.len());
    Ok(BackupResult {
        path: output,
        size_bytes,
    })
}

/// Queue the just-made pre-update backup as a boot restore request (C8 / S6).
///
/// # Why this exists
///
/// The updater takes a backup before it installs (`UpdateBanner` ->`create_backup`)
/// and recorded the path in the `updater.last_backup_path` setting -- which NOTHING
/// reads. So the "safety net" review 14.1 calls decorative was exactly that: a backup
/// on disk that no restore path would ever offer, and a setting no code consults.
/// This writes the SAME request file the boot consumer already understands, so the
/// backup becomes a recovery the operator can actually reach.
///
/// # Why it does not reuse `restore_prepare`
///
/// That function requires a session and `SETTINGS_EDIT`. The
/// difference in authority is deliberate and narrow: `restore_prepare` lets an operator
/// choose ANY candidate, so it demands a typed store-name confirmation; this may only
/// queue the backup the update just wrote, so there is no choice to confirm. It is not
/// exposed over IPC -- nothing in the renderer can reach it.
///
/// # Fails closed on a candidate that is not restorable
///
/// The backup is validated before the request is written. A candidate the boot path
/// would refuse leaves NO request on disk, so a failed update cannot queue a restore
/// that would refuse at the next boot and confuse the operator.
///
/// # Why nothing calls it yet (UPDR-01)
///
/// This function has NO caller in the tree. It is reachable only from its own tests
/// (`data_tests.rs`) and the shell's C8/S6 test (`apps/desktop-tauri/src/recovery_tests.rs`),
/// which prove the two halves fit; the updater itself never queues.
/// The updater banner's install handler calls the ungated `create_backup` and stops there --
/// it persists `updater.previous_version` / `updater.last_backup_path` (the latter into
/// localStorage, so not even into the store the tablet writes) and installs, so the
/// pre-update safety net is still exactly the decorative defect review 14.1 item 4 named.
///
/// The reason it stays unwired is a HAZARD, not an omission. The boot consumer swallows
/// a pending request on the NEXT start whatever caused it: `consume_pending_restore` runs
/// from each shell's setup phase, before `AppState::new` opens anything, and
/// promotes the backup with no idea whether the update it preceded succeeded. So wiring
/// this unconditionally would restore the PRE-update backup on the first successful boot,
/// discarding every write made since the update -- and on the tablet the window is
/// unbounded, because `prepare_and_launch_update` returns to the caller and the APK is
/// launched by hand later (`apps/mobile-tauri/src/commands/updater.rs:474-504`). The
/// completion needs a success discriminator (record that the new build booted, and only
/// then drop the request), which is tracked in `docs/records/findings/audit-open-findings.md`.
#[allow(dead_code)] // no caller yet; the hazard that blocks wiring is recorded under UPDR-01
pub async fn queue_pre_update_restore_candidate(
    db_path: &Path,
) -> Result<QueueRestoreCandidateResult, BridgeError> {
    let candidate_path = default_backup_path(db_path);
    let candidate = Path::new(&candidate_path);
    if !candidate.is_file() {
        return Err(BridgeError::Invalid(format!(
            "no pre-update backup at '{candidate_path}' to queue"
        )));
    }

    // Validate BEFORE writing, exactly as `restore_prepare` does: a request file
    // must not exist for a candidate the boot path would refuse anyway.
    let report = validate_candidate(candidate).into_result(candidate)?;
    let store_name = candidate_store_name(candidate)?.unwrap_or_default();

    let requested_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let request = RestoreRequest {
        candidate_path: candidate_path.clone(),
        requested_at: requested_at.clone(),
        verdict: verdict_name(report.verdict).to_string(),
        candidate_schema: report.candidate_schema.clone(),
        confirmed_store_name: store_name,
        candidate_sha256: kasirmu_core::db::candidate_sha256(candidate)?,
    };
    let request_path = restore_request_path(db_path);
    let bytes = encode_restore_request(&request)?;
    std::fs::write(&request_path, bytes).map_err(|e| {
        BridgeError::Internal(format!(
            "writing the restore request '{}': {e}",
            request_path.display()
        ))
    })?;
    Ok(QueueRestoreCandidateResult {
        candidate_path,
        request_path: request_path.display().to_string(),
        requested_at,
    })
}

/// Result of [`queue_pre_update_restore_candidate`].
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueRestoreCandidateResult {
    /// The backup that was queued.
    pub candidate_path: String,
    /// The request file the boot path will consume.
    pub request_path: String,
    /// ISO-8601 timestamp the request was written at.
    pub requested_at: String,
}

/// Export data, session-gated.
pub async fn export_data(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ExportDataArgs,
) -> Result<ExportDataResult, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    export_data_direct(ctx, args).await
}

/// A read-only, local-only export twin that takes NO session (ADR #58 §4a Q-A option 3),
/// gated on persisted revoked state (BR-S1): without a revoked tenant/device
/// verdict stored locally it refuses, so it is not a general unauthenticated door.
///
/// **Why this exists, and why it cannot be a later follow-up.** ADR #58 §2.5 refuses new
/// sessions on a revoked tenant and invalidates live ones. Every export command resolves a
/// session and requires `SETTINGS_EDIT` — that one included — so once §2.5 holds, no export
/// path is reachable AT ALL, and §2.6's promise that a merchant keeps their data becomes a
/// sentence with no mechanism. The ADR is explicit that this twin is a **prerequisite of
/// §2.5's enforcement, not a follow-up to it**: the data is already on the merchant's disk,
/// so withholding it buys no protection while creating legal exposure.
///
/// **The precedent is `create_backup` above**, and it is followed deliberately rather than
/// re-invented: an unauthenticated twin beside its gated sibling, sharing one body, emitting
/// a warning that the permission was not checked. That command is the reason the
/// registration ledger already has a `no_session_resolution` home for this row.
///
/// **What makes this safe where a general unauthenticated command would not be:** it is
/// READ-ONLY and LOCAL-ONLY. It exports; it cannot import, mutate, or reach the network. The
/// failure mode of a mis-scoped export is a merchant reading their own data — the outcome
/// §2.6 exists to produce — whereas the failure mode of a mis-scoped session mask is granting
/// selling rights to a banned tenant.
///
/// **The event names the permission its GATED twin checks** (`SETTINGS_EDIT`, enforced by
/// `export_data` above), not the one the backup pair happens to use. Both twins gate the
/// same body, so naming DATA_EXPORT here would send an operator to the wrong control while
/// still looking loud; `data_tests.rs` pins the field to the constant the gate reads.
pub async fn export_data_without_session(
    ctx: &BridgeCtx<'_>,
    args: ExportDataArgs,
) -> Result<ExportDataResult, BridgeError> {
    // BR-S1: the twin exists ONLY for the revoked state ADR #58 creates.
    // Before this gate the justification was UI-only: any renderer code on
    // a healthy install could export the full store with no session. The
    // proof is the same persisted state the auth path refuses sessions on
    // (auth.rs): the cached device verdict (section 2.4a.2) or a tenant
    // subscription whose lifecycle is Revoked (section 2.5). No proof, no
    // export; the session-gated `export_data` remains the healthy path.
    let proof = revoked_state_proof(ctx).await?;
    let Some(proof) = proof else {
        return Err(BridgeError::Invalid(
            "session-free export is only available on a revoked tenant or device;              sign in and use the session-gated export"
                .into(),
        ));
    };
    tracing::warn!(
        event = "export_ungated_no_session",
        operation = "export_data_without_session",
        skipped_permission = permissions::SETTINGS_EDIT,
        revoked_proof = proof,
        "ran a data export with no session identity presented on a revoked install: this command takes no token, so the permission was not checked"
    );
    export_data_direct(ctx, args).await
}

/// The persisted revoked-state proof for the session-free export twin:
/// `Some("device")` / `Some("tenant")` when the corresponding ADR #58
/// verdict is stored locally, `None` on a healthy install. A subscription
/// row that fails to load proves nothing and reads as not revoked, so the
/// twin fails closed exactly where sessions would fail open into grace.
async fn revoked_state_proof(ctx: &BridgeCtx<'_>) -> Result<Option<&'static str>, BridgeError> {
    let conn = ctx.lock_global().await;
    let device_revoked = Settings::get(&conn, platform_core::settings::keys::DEVICE_REVOKED)?
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    if device_revoked {
        return Ok(Some("device"));
    }
    if let Ok(Some(sub)) = TenantSubscription::load(&conn, "default")
        && sub.lifecycle_state() == SubscriptionLifecycleState::Revoked
    {
        return Ok(Some("tenant"));
    }
    Ok(None)
}

/// Every protected file of every attached database, from the
/// `PRAGMA database_list` file column.
///
/// A row that faults refuses the whole collection: skipping it (the
/// old `rows.flatten()`) shrinks the protected set silently, and a
/// shrunken set is how an export lands on a database sidecar. An
/// empty file name is an in-memory or temporary database, which has
/// no file to protect.
fn collect_protected_db_paths(
    rows: impl IntoIterator<Item = Result<String, rusqlite::Error>>,
) -> Result<Vec<PathBuf>, BridgeError> {
    let mut protected = Vec::new();
    for file in rows {
        let file = file
            .map_err(|e| BridgeError::Internal(format!("reading attached database list: {e}")))?;
        if !file.is_empty() {
            protected.extend(protected_db_paths(Path::new(&file)));
        }
    }
    Ok(protected)
}

/// Scan the attached databases and collect every protected file.
///
/// Production passes `PRAGMA database_list` (columns: seq, name,
/// file); the SQL is a parameter only so a fixture can schedule
/// the prepare/query/row faults the PRAGMA itself cannot raise on
/// a live connection. Every fault refuses the whole scan: a
/// shrunken protected set is how an export lands on a sidecar.
fn scan_attached_database_files(
    conn: &rusqlite::Connection,
    sql: &str,
) -> Result<Vec<PathBuf>, BridgeError> {
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| BridgeError::Internal(format!("reading attached database list: {e}")))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(2))
        .map_err(|e| BridgeError::Internal(format!("reading attached database list: {e}")))?;
    collect_protected_db_paths(rows)
}

/// The body of `export_data`, without the gate. Private for the same reason as
/// `create_backup_direct`: only the gated twin can reach the ungated path without emitting the
/// warning, so the two cannot drift into two different exports.
async fn export_data_direct(
    ctx: &BridgeCtx<'_>,
    args: ExportDataArgs,
) -> Result<ExportDataResult, BridgeError> {
    use kasirmu_core::kasirpkg::KasirpkgPayload;

    let conn = ctx.lock_global().await;
    // BR-S1: the output must be a new file and never a database file.
    // The live database paths come from SQLite itself (every attached
    // file), so the protected set cannot drift from what is open.
    {
        // Fail closed: the protected set is what stops the export
        // writing over the live database or a sidecar that does not
        // exist yet. A scan fault used to shrink it to whatever rows
        // happened to decode — possibly nothing — and the export
        // proceeded unprotected. An unreadable attached-database
        // list refuses the export instead.
        let protected = scan_attached_database_files(&conn, "PRAGMA database_list")?;
        validate_new_output_path(&args.output_path, &protected)?;
    }
    let store = Store::new(&conn);

    // BRIDGE-EXPORT-TYPES-UNKNOWN-01: `types` used to be matched arm-by-arm with a bare
    // `any(|t| t == name)`, so a token naming no arm matched nothing and the
    // command exported a package WITHOUT the requested collection while still
    // returning success — indistinguishable from an empty one. It is resolved and
    // validated once, here, and a token that names no arm is refused. The CLI twin
    // (`crates/kasirmu-cli/src/commands/kasirpkg.rs`) closed the same class on
    // 2026-12-22; this is the bridge half it recorded as a follow-up.
    let requested = resolve_export_types(&args.types)?;
    // `None` is the wildcard, so an ordinary export takes exactly the path it
    // always did.
    let wants = |name: &str| match requested.as_deref() {
        None => true,
        Some(arms) => arms.iter().any(|arm| arm == name),
    };

    // BR-C3: `date_from` / `date_to` arrive over IPC and used to be read by
    // NOTHING, so an operator asking for "January only" got the whole database
    // in a package that looked filtered. The window is now parsed here and
    // applied to `sales` — the one dated collection this export carries — and a
    // window that cannot be honoured is REFUSED instead of ignored.
    let window = export_date_window(args.date_from.as_deref(), args.date_to.as_deref())?;
    if window.is_some() && !wants("sales") {
        return Err(BridgeError::Invalid(
            "a date window applies to the \"sales\" type, which is not among `types`: the package would be unfiltered while the request asked for a slice"
                .into(),
        ));
    }

    let products = if wants("products") {
        let prods = store.list_products()?;
        serde_json::to_value(&prods)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    } else {
        vec![]
    };

    let categories = if wants("categories") {
        let cats = store.list_categories()?;
        serde_json::to_value(&cats)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    } else {
        vec![]
    };

    let sales = if wants("sales") {
        let mut sales_list = store.list_sales()?;
        if let Some(window) = window.as_ref() {
            sales_list.retain(|sale| created_at_in_window(&sale.created_at, window));
        }
        // BRIDGE-EXPORT-SALES-LINES-01 (round 115): the CLI lane fixed exactly
        // this shape in CLI-EXPORT-SALES-LINES-01 and the desktop lane kept it.
        // `list_sales` returns headers whose `lines` is EMPTY (its row mapper
        // deliberately leaves the child rows out), so serialising the list
        // exported every sale with `lines: []` while `line_count` still claimed
        // N -- a desktop package lost the whole line detail, and a restore wrote
        // header totals with no rows behind them. Load each sale through
        // `get_sale`, which appends the ordered lines; a row that disappears
        // between the two reads is skipped rather than exported empty again.
        let mut full = Vec::with_capacity(sales_list.len());
        for header in &sales_list {
            if let Some(sale) = store.get_sale(&header.id)? {
                full.push(sale);
            }
        }
        Some(
            serde_json::to_value(&full)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default(),
        )
    } else {
        None
    };

    let customers = if wants("customers") {
        let custs = store.list_customers()?;
        Some(
            serde_json::to_value(&custs)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default(),
        )
    } else {
        None
    };

    let users = if wants("users") {
        let mut usrs = store.list_users()?;
        // GUI arm of the same rule the CLI lane applies (see
        // `crates/kasirmu-cli/src/commands/kasirpkg.rs`): `pin_hash` is
        // selected by `Store::list_users` and serialized by `User`, so it would
        // otherwise ride into every portable package. It is blanked rather than
        // omitted because `User::pin_hash` has no `#[serde(default)]`; since
        // IMPORT-04 an import arm that cannot decode a row fails loudly and
        // aborts the import, so omission would refuse a restore of this package.
        for u in &mut usrs {
            u.pin_hash.clear();
        }
        Some(
            serde_json::to_value(&usrs)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default(),
        )
    } else {
        None
    };

    let settings = if wants("settings") {
        // Egress reads through the funnelled accessor, NOT through
        // `Settings::load_all`: `load_all` stays deliberately UNFILTERED
        // because `load_features` / `prune_stale_features` read through it,
        // so an egress that assumes it is portable leaks every guarded row.
        // `load_exportable` is `load_all` filtered by
        // [`IngestPolicy::PortablePackage`]; the mapping below is then
        // idempotent, and it still filters on its own because this helper is
        // public surface driven directly by tests.
        let rows = platform_core::settings::Settings::load_exportable(&conn)?;
        Some(exportable_settings_rows(rows))
    } else {
        None
    };

    // Built from the canonical arm list instead of six hand-written pushes, so the
    // reported order cannot drift from the ordering `resolve_export_types` applies.
    let data_types: Vec<String> = EXPORT_ARMS
        .iter()
        .filter(|arm| wants(arm))
        .map(|arm| (*arm).to_string())
        .collect();

    let payload = KasirpkgPayload {
        products,
        categories,
        sales,
        customers,
        users,
        settings,
    };

    let store_name = store
        .get_store_name()?
        .unwrap_or_else(|| "kasir.mu Store".into());

    // BR-C6: this read used to be `… .unwrap_or_default()`, so a failed feature
    // read exported as "no features" rather than as an error — a package that
    // restores with every flag off while the export looked successful. Every
    // other `load_features` site in this crate propagates (`features.rs:56`,
    // `:150`, `:286`, `:635`); this one now matches them.
    let features: HashMap<String, String> = store
        .load_features()?
        .to_settings_rows()
        .into_iter()
        .collect();

    let data_types_for_result = data_types.clone();
    let kasirpkg_bytes = export_kasirpkg(
        &args.password,
        &store_name,
        // CLI-KASIRPKG-APP-VERSION-01: the GUI export hardcoded the same
        // frozen `0.0.1` literal as the CLI; the header names the build that
        // produced the file.
        env!("CARGO_PKG_VERSION"),
        data_types,
        features,
        &payload,
    )?;

    // Ensure parent directory exists
    if let Some(parent) = std::path::Path::new(&args.output_path).parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| BridgeError::Internal(format!("creating directory: {e}")))?;
    }

    write_new_file(&args.output_path, &kasirpkg_bytes)?;

    let size_bytes = kasirpkg_bytes.len() as u64;
    Ok(ExportDataResult {
        path: args.output_path,
        size_bytes,
        types: data_types_for_result,
    })
}

/// Read a `.kasirpkg` file through a bounded reader, refusing it
/// BEFORE its body is materialised (H4).
///
/// `check_package_size` is the parser's own bound: the parser can
/// only refuse a buffer it has already been given, so the bound has
/// to be enforced here, at the read. The input must be a regular
/// file (a directory, FIFO or device is refused by name), its
/// metadata size is checked first, and the read itself is
/// `take(cap + 1)` on the opened handle — re-statted after opening —
/// so a file swapped or grown between the stat and the read still
/// cannot pull more than one byte past the cap into memory. Both
/// import doors (preview and import) go through this one helper so
/// they cannot drift apart.
fn read_package_file(path: &str) -> Result<Vec<u8>, BridgeError> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| BridgeError::Internal(format!("reading file metadata: {e}")))?;
    if !metadata.is_file() {
        return Err(BridgeError::Internal(format!(
            "reading file: {path} is not a regular file"
        )));
    }
    kasirmu_core::kasirpkg::check_package_size(metadata.len())?;

    let file = open_package_file(path)?;
    read_opened_package_file(path, file)
}

/// Open the package path read-only without ever blocking in `open`.
/// Split out of [`read_package_file`] so the open itself is
/// reachable in a test: the caller stats the path first, but the
/// path may be swapped between that stat and this open, and the
/// handle is what will actually be read — so the regular-file
/// verdict is taken from the opened handle by
/// [`read_opened_package_file`], not the earlier stat. The open is
/// `O_NONBLOCK` on unix (mirroring the CLI kasirpkg import door and
/// the plugin archive door): a plain `File::open` of a FIFO swapped
/// in after the caller's stat blocks forever waiting for a writer,
/// before the handle re-stat could refuse it. With `O_NONBLOCK`
/// that open returns immediately and the re-stat refuses it by
/// name; a directory or device swapped in refuses the same way, and
/// regular files ignore the flag, so the normal read is unchanged.
/// The flag value is spelled per-OS because this crate carries no
/// `libc` dependency; unlisted Unixes fall back to a plain open and
/// rely on the handle re-stat.
fn open_package_file(path: &str) -> Result<std::fs::File, BridgeError> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        const O_NONBLOCK: i32 = 0x0004;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NONBLOCK: i32 = 0o4000;
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly",
            target_os = "linux",
            target_os = "android"
        )))]
        const O_NONBLOCK: i32 = 0;
        options.custom_flags(O_NONBLOCK);
    }
    options
        .open(path)
        .map_err(|e| BridgeError::Internal(format!("reading file: {e}")))
}

/// The opened-handle half of [`read_package_file`]: re-stat the handle
/// itself (a path swapped for a directory between the first stat and
/// the open is refused by name, not read), then the bounded read.
/// Split out so the re-stat refusal is reachable in a test — the swap
/// it guards against is a race no fixture can schedule.
fn read_opened_package_file(path: &str, file: std::fs::File) -> Result<Vec<u8>, BridgeError> {
    let len = opened_package_len(path, file.metadata())?;
    read_package_reader(path, file, len)
}

/// The opened handle's verdict: its length when it is a regular
/// file, a named refusal otherwise. Split from the door above so
/// the metadata fault arm is reachable in a test — `fstat` on a
/// live handle cannot be made to fail by a fixture, but the
/// decision over its result is pure, and swallowing the fault as
/// length 0 would hand the bounded reader a capacity hint that
/// lies about the package it is about to read.
fn opened_package_len(
    path: &str,
    metadata: std::io::Result<std::fs::Metadata>,
) -> Result<u64, BridgeError> {
    let metadata =
        metadata.map_err(|e| BridgeError::Internal(format!("reading file metadata: {e}")))?;
    if !metadata.is_file() {
        return Err(BridgeError::Internal(format!(
            "reading file: {path} is not a regular file"
        )));
    }
    Ok(metadata.len())
}

/// The bounded read itself, over any reader: at most one byte past
/// the cap is materialised, a mid-read fault refuses by name, and
/// the size check runs on the bytes actually read — a file that
/// grows between the stat and the read is refused here, not
/// trusted from its earlier metadata. Split from the opened-file
/// door so both faults are schedulable in a fixture.
fn read_package_reader(
    path: &str,
    reader: impl std::io::Read,
    capacity_hint: u64,
) -> Result<Vec<u8>, BridgeError> {
    use std::io::Read;

    let cap = kasirmu_core::kasirpkg::MAX_COMPRESSED_PACKAGE_BYTES;
    let mut data = Vec::with_capacity(capacity_hint.min(cap) as usize);
    reader
        .take(cap + 1)
        .read_to_end(&mut data)
        .map_err(|e| BridgeError::Internal(format!("reading file '{path}': {e}")))?;
    kasirmu_core::kasirpkg::check_package_size(data.len() as u64)?;
    Ok(data)
}

/// M10b: report a package whose plaintext header is NOT authenticated.
///
/// A v1 `.kasirpkg` binds nothing but the payload into its AES-GCM tag, so
/// the header — store name, app version, creation timestamp, data types — is
/// merely readable, and anyone holding the file could have rewritten it
/// before the import opened it. Decryption succeeding afterwards proves the
/// PAYLOAD is intact; it proves nothing about the header, so this is never
/// upgraded to "trusted" once the package opens. Both import doors call this
/// helper so neither can go quiet about it.
fn warn_if_header_unauthenticated(file_path: &str, header: &KasirpkgHeader) {
    if header.header_authenticated {
        return;
    }
    tracing::warn!(
        file_path = %file_path,
        format_version = header.version,
        "importing a v1 .kasirpkg whose plaintext header is UNAUTHENTICATED: the store \
         name, app version, creation time and data-type list may have been altered, and \
         nothing in the file can tell"
    );
}

/// Import preview.
pub async fn import_preview(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ImportPreviewArgs,
) -> Result<ImportPreviewResult, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    // C-1: Contain input path — reject path traversal.
    validate_contained_path(&args.file_path)?;
    // H4: bounded before the read, not after it — an oversized package is
    // refused on its metadata and never enters memory.
    let data = read_package_file(&args.file_path)?;
    let (header, payload) = import_kasirpkg(&data, &args.password)?;
    // M10b: a v1 header is not authenticated, and the preview is the screen
    // that shows those fields. Warn here, and carry the verdict to the caller.
    warn_if_header_unauthenticated(&args.file_path, &header);

    // Same gates, same order, same messages as `import_data` — the preview's
    // whole job is to predict that call.
    {
        let conn = ctx.lock_global().await;
        let store = Store::new(&conn);
        preflight_import_package(&store, &session.user_id, &payload)?;
    }

    Ok(ImportPreviewResult {
        store_name: header.store_name,
        app_version: header.app_version,
        created_at: header.created_at,
        types: header.data_types,
        product_count: payload.products.len(),
        category_count: payload.categories.len(),
        sale_count: payload.sales.as_ref().map(|s| s.len()),
        customer_count: payload.customers.as_ref().map(|c| c.len()),
        user_count: payload.users.as_ref().map(|u| u.len()),
        setting_count: payload.settings.as_ref().map(|s| s.len()),
        header_authenticated: header.header_authenticated,
    })
}

/// Decode one row of an import arm, naming the arm and the 1-based row
/// position when the JSON does not match the current row shape.
///
/// IMPORT-04: the five import arms used to be `if let Ok(row) =
/// serde_json::from_value::<T>(val)`, which turned a drifted or hand-edited
/// row into a silent skip. The whole type then imported zero rows, the
/// counters said zero, and the command returned `Ok` — indistinguishable
/// from a package that never carried that type. The export side was hardened
/// against this shape by O-M50; the import side now fails the same way: the
/// `?` aborts the import transaction, so nothing from a package that cannot
/// be decoded is committed, and the error names the arm and row.
pub(super) fn decode_import_row<T: serde::de::DeserializeOwned>(
    val: serde_json::Value,
    arm: &'static str,
    row: usize,
) -> Result<T, BridgeError> {
    serde_json::from_value(val).map_err(|e| {
        BridgeError::Invalid(format!(
            "decoding {arm} row {row} of the import package: {e}"
        ))
    })
}

/// IMPORT-MONEY-SIGN-01: a package is a file a human can edit, and the products
/// arm writes `price_minor`/`cost_minor` straight from it. Every other product
/// door refuses a negative price (`products_crud.rs:382-387`) and a negative cost
/// (`COST-SIGN-01`, `:400-405`). The cost is what margin reporting reads when a
/// sale line carries no snapshot, so a package with `cost_minor: -100000` makes
/// every unit sold look fantastically profitable — permanently, because the row
/// is imported. Refuse the row by name instead.
/// IMPORT-CUSTOMER-BALANCE-SIGN-01: refuse a hand-edited negative customer
/// balance (export reads floored, so it is never real), like product money.
fn refuse_negative(k: &str, id: &str, a: (&str, i64), b: (&str, i64)) -> Result<(), BridgeError> {
    if let Some((label, value)) = [a, b].into_iter().find(|(_, v)| *v < 0) {
        let msg = format!("package {k} {id} carries negative {label} ({value})");
        return Err(BridgeError::Invalid(msg));
    }
    Ok(())
}

/// The currency code an imported product carries, as text.
///
/// Package JSON can only decode an ASCII code, so a non-UTF-8
/// value cannot arrive through the import doors today; the check
/// stays because the catalog column is text and writing garbage
/// bytes into it would corrupt every later money read. Naming
/// the conversion is what makes the refusal directly testable.
fn imported_currency_str(currency: &kasirmu_core::Currency) -> Result<&str, BridgeError> {
    std::str::from_utf8(&currency.0)
        .map_err(|e| BridgeError::Internal(format!("invalid currency: {e}")))
}

/// The importing account's role authority, snapshotted before the users
/// arm writes anything (IMPORT-ROLE-ESCALATION-01).
///
/// `import_data` gates on `SETTINGS_EDIT`, which the Manager preset holds,
/// while its users arm rewrote `users.role_id` and the assignment for any
/// existing id to any live role the package named — so a manager could
/// hand-edit a package, assign `role-owner` to their own account, and hold
/// the global wildcard after one import. Changing an existing account's
/// role is a staff-role decision, and the staff surface already prices it:
/// `staff:manage_roles` (which Manager lacks) and, for the Owner role,
/// that same key. The import now applies that authority, plus the bound
/// the staff surface gets from its role picker: no target role stronger
/// than the importer's own grants, so an Admin (who holds
/// `staff:manage_roles` but not `*`) cannot mint an Owner either.
///
/// The snapshot is taken once, before any package row lands, so a package
/// cannot chain rows — first moving the importer, then spending authority
/// the importer did not hold when the import started. Grants resolve the
/// way `authorize_with` resolves them: assignment first, `users.role_id`
/// for a legacy account with no assignment row.
struct ImportRoleAuthority {
    /// Whether the importer is an active Owner (assignment-first).
    is_owner: bool,
    /// Whether the importer held `staff:manage_roles` at snapshot time,
    /// through the same registry-aware gate every command uses — a corrupt
    /// assignment denies here exactly as it denies there.
    can_manage_roles: bool,
    /// The importer's effective role grants, verbatim.
    grants: Vec<String>,
}

fn import_role_authority(
    store: &Store<'_>,
    importer_user_id: &str,
) -> Result<ImportRoleAuthority, BridgeError> {
    let can_manage_roles = store
        .require_permission(importer_user_id, permissions::STAFF_MANAGE_ROLES)
        .is_ok();
    let grants = match store.get_user(importer_user_id)? {
        Some(importer) => {
            let role_id = store
                .assignment_for_user(importer_user_id)?
                .map_or(importer.role_id, |assignment| assignment.role_id);
            // The importer's own grants, read live: a trashed role
            // grants nothing, so it covers no target grant either.
            store
                .get_live_role(&role_id)?
                .map_or_else(Vec::new, |role| role.permission_keys())
        }
        // The session gate already resolved this account, so a miss here is
        // a row deleted under the import; fail closed with no grants.
        None => Vec::new(),
    };
    let is_owner = store.is_active_owner(importer_user_id).unwrap_or(false);
    Ok(ImportRoleAuthority {
        is_owner,
        can_manage_roles,
        grants,
    })
}

/// Whether one importer grant set covers one target-role grant.
///
/// The global wildcard covers everything and is covered only by itself.
/// A domain wildcard (`sales:*`) is covered only by the identical domain
/// wildcard (or `*`, above): holding some `sales:` actions is not holding
/// the family. An exact grant is covered by whatever
/// [`kasirmu_core::has_permission`] would authorize, so the subset test
/// speaks the same wildcard language as the gate it protects.
fn import_grant_covers(importer_grants: &[String], target_grant: &str) -> bool {
    if importer_grants.iter().any(|grant| grant == "*") {
        return true;
    }
    if target_grant == "*" || target_grant.ends_with(":*") {
        return importer_grants.iter().any(|grant| grant == target_grant);
    }
    kasirmu_core::has_permission(importer_grants, target_grant)
}

/// Refuse a package row that would change an EXISTING account's role past
/// the importer's authority (IMPORT-ROLE-ESCALATION-01).
///
/// Rows passing untouched: a new non-owner account (inactive, PIN-less;
/// a new owner-equivalent account needs an Owner importer), and an existing
/// account whose displayed role and assignment already name the resolved
/// role (a routine re-import/restore changes no authority, whoever runs
/// it). Every other existing-account row is a role change and needs both
/// `staff:manage_roles` and a target role whose grants are a subset of
/// the importer's. The whole import refuses — a package that promotes
/// past its importer is not partially applied.
fn check_import_role_change(
    store: &Store<'_>,
    authority: &ImportRoleAuthority,
    user_id: &str,
    resolved_role_id: &str,
) -> Result<(), BridgeError> {
    let Some(existing) = store.get_user(user_id)? else {
        // IMPORT-NEW-OWNER-01: a new account lands inactive and PIN-less,
        // but an Owner-role row is a planted privilege: whoever later
        // activates it and sets a PIN mints a full Owner the importer had
        // no authority to create. Only an Owner importer may create an
        // owner-equivalent (global-wildcard) account, in any state.
        if !authority.is_owner {
            let owner_equivalent = store
                .get_role(resolved_role_id)?
                .is_some_and(|role| role.permission_keys().iter().any(|grant| grant == "*"));
            if owner_equivalent {
                return Err(BridgeError::PermissionDenied(format!(
                    "import would create new user {user_id} with the owner-equivalent role {resolved_role_id}; only an Owner may import a new Owner account"
                )));
            }
        }
        return Ok(());
    };
    let assigned_role = store
        .assignment_for_user(user_id)?
        .map(|assignment| assignment.role_id);
    if existing.role_id == resolved_role_id
        && assigned_role
            .as_deref()
            .is_none_or(|role_id| role_id == resolved_role_id)
    {
        return Ok(());
    }
    if !authority.can_manage_roles {
        return Err(BridgeError::PermissionDenied(format!(
            "import would change the role of existing user {user_id} to {resolved_role_id}; \
             changing an existing user's role requires {}",
            permissions::STAFF_MANAGE_ROLES
        )));
    }
    let target_role = store.get_role(resolved_role_id)?.ok_or_else(|| {
        BridgeError::PermissionDenied(format!(
            "import would change the role of existing user {user_id} to {resolved_role_id}, \
             which this install does not have; refusing the role change"
        ))
    })?;
    if let Some(uncovered) = target_role
        .permission_keys()
        .iter()
        .find(|grant| !import_grant_covers(&authority.grants, grant))
    {
        return Err(BridgeError::PermissionDenied(format!(
            "import would grant existing user {user_id} the role {resolved_role_id} \
             with permission {uncovered}, which the importing account does not hold; \
             an import may not grant a role stronger than the importer's own"
        )));
    }
    Ok(())
}

/// Run every gate the import applies to a package, before anything is written
/// or reported.
///
/// IMPORT-PREVIEW-SKIPS-IMPORT-GATES-01: `import_data` gated the product and
/// staff batches and checked each product row's money, while `import_preview`
/// did none of it — so a package the import refuses previewed as a clean
/// "N products, 0 issues" and the operator only met the refusal on import,
/// with no hint which row caused it. Both doors now run this one function, so
/// the preview reports exactly what the import will do.
///
/// The row decode is part of it on purpose: `import_data` refuses an undecodable
/// row by naming its arm and 1-based position (IMPORT-04), and a preview that
/// counted such a row as fine would be the same lie one step earlier.
fn preflight_import_package(
    store: &Store<'_>,
    importer_user_id: &str,
    payload: &KasirpkgPayload,
) -> Result<(), BridgeError> {
    refuse_duplicate_identities(payload)?;
    gate_import_product_batch(store, &payload.products)?;
    gate_import_user_batch(store, payload.users.as_deref().unwrap_or(&[]))?;
    // Every arm's rows decode here, not only products and users: the
    // categories, sales and customers arms decode inside the import
    // transaction, so a malformed row there previewed as a clean
    // count and only refused on import — the same lie
    // IMPORT-PREVIEW-SKIPS-IMPORT-GATES-01 closed for the gates.
    for (row, val) in payload.categories.iter().enumerate() {
        let _: kasirmu_core::Category = decode_import_row(val.clone(), "categories", row + 1)?;
    }
    if let Some(sales) = payload.sales.as_deref() {
        for (row, val) in sales.iter().enumerate() {
            let _: kasirmu_core::Sale = decode_import_row(val.clone(), "sales", row + 1)?;
        }
    }
    if let Some(customers) = payload.customers.as_deref() {
        for (row, val) in customers.iter().enumerate() {
            let cust: kasirmu_core::Customer =
                decode_import_row(val.clone(), "customers", row + 1)?;
            let (l, t) = (cust.loyalty_points, cust.total_spent_minor);
            refuse_negative(
                "customer",
                &cust.id,
                ("loyalty points", l),
                ("total spent", t),
            )?;
            // CLI-KASIRPKG-CUSTOMER-CURRENCY-01 bridge twin: refuse an
            // unparseable carried code in the shared preflight, so the
            // preview cannot report clean a package the import refuses.
            modules_currency::customer_currency_code(&cust.id, &cust.currency)
                .map_err(BridgeError::Invalid)?;
        }
    }
    for (row, val) in payload.products.iter().enumerate() {
        let product: kasirmu_core::Product = decode_import_row(val.clone(), "products", row + 1)?;
        let (p, c) = (product.price.minor_units, product.cost_minor);
        let sku = product.sku.to_string();
        refuse_negative("product", &sku, ("price", p), ("cost", c))?;
    }
    // IMPORT-ROLE-ESCALATION-01: the role-authority refusal is a gate like
    // the others, so the preview reports it instead of previewing clean a
    // package the import would refuse. The users arm re-checks inside the
    // transaction against the state each row actually lands on; this pass
    // is what makes the preview honest and refuses before anything is
    // written. (A package carrying the same user id twice never reaches
    // either pass: `refuse_duplicate_identities` above refuses it.)
    if let Some(users) = payload.users.as_deref() {
        let authority = import_role_authority(store, importer_user_id)?;
        for (row, val) in users.iter().enumerate() {
            let user: kasirmu_core::User = decode_import_row(val.clone(), "users", row + 1)?;
            let role = store.resolve_import_role(&user.role_id)?;
            check_import_role_change(store, &authority, &user.id, &role.role_id)?;
        }
    }
    Ok(())
}

/// Load the existing keys of one import arm (`SELECT sku FROM
/// products`, `SELECT id FROM categories`, ...) inside the import
/// transaction.
///
/// The seven arms each carried a byte-identical copy of this scan;
/// one helper now serves them all, with the arm's own labels so a
/// fault still names the table it could not read. A row whose key
/// does not decode as text (a blob written by corruption or a hand
/// edit) aborts the import: silently skipping it would read the row
/// as absent and the arm would try to create it again.
fn load_existing_import_keys(
    tx: &rusqlite::Transaction<'_>,
    sql: &str,
    table_label: &str,
    key_label: &str,
) -> Result<std::collections::HashSet<String>, BridgeError> {
    let mut stmt = tx
        .prepare_cached(sql)
        .map_err(|e| BridgeError::Internal(format!("loading {table_label}: {e}")))?;
    let mut rows = stmt
        .query([])
        .map_err(|e| BridgeError::Internal(format!("querying {table_label}: {e}")))?;
    let mut keys = std::collections::HashSet::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| BridgeError::Internal(format!("reading {key_label}: {e}")))?
    {
        keys.insert(row.get::<_, String>(0)?);
    }
    Ok(keys)
}

/// Import data.
pub async fn import_data(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ImportDataArgs,
) -> Result<ImportDataResult, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    // C-1: Contain input path — reject path traversal.
    validate_contained_path(&args.file_path)?;
    // H4: bounded before the read, not after it — the preview door and
    // this one must refuse the same file for the same reason.
    let data = read_package_file(&args.file_path)?;
    let (header, payload) = import_kasirpkg(&data, &args.password)?;
    // M10b: a v1 header is unauthenticated. The import still runs — the ruled
    // scope is flag-and-warn, not a format rewrite — but the caller's log must
    // say the metadata that just landed cannot be trusted.
    warn_if_header_unauthenticated(&args.file_path, &header);

    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);

    // W4-S2: close the batch door — refuse the whole import BEFORE the
    // transaction opens when it would push the catalog past the tier's
    // product cap (a rejected import writes nothing; nothing is
    // partially gated).
    // W6-A / S2.1: the users arm rides the same pre-tx batch gate (the
    // Staff dimension is tenant-global like Products). The customers and
    // sales arms stay un-gated BY RULING: QuotaDimension has no Customers
    // or Sales/Transactions variant, and inventing a cap is a schema +
    // entitlements change reserved for the owner — recorded as the S2.1
    // residue, not papered over here.
    //
    // IMPORT-PREVIEW-SKIPS-IMPORT-GATES-01: the same function the preview runs,
    // so a package cannot be reported clean by one door and refused by the other.
    preflight_import_package(&store, &session.user_id, &payload)?;

    // Use a transaction for atomic import
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| BridgeError::Internal(format!("starting transaction: {e}")))?;

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let mut existing_skus =
        load_existing_import_keys(&tx, "SELECT sku FROM products", "products", "sku")?;

    // Categories are imported BEFORE products because `products.category_id`
    // is a real foreign key and every connection opens with `foreign_keys = ON`
    // (apps/desktop-tauri/src/state/db_open.rs:38): writing a categorized
    // product first aborted the whole import on a fresh store even when the
    // package carried the row it referenced.
    let mut existing_categories = load_existing_import_keys(
        &tx,
        "SELECT id FROM categories",
        "categories",
        "category id",
    )?;

    let mut categories_imported = 0;
    for (row, val) in payload.categories.into_iter().enumerate() {
        let cat: kasirmu_core::Category = decode_import_row(val, "categories", row + 1)?;
        let colour = if cat.colour.is_empty() {
            "#6366f1"
        } else {
            &cat.colour
        };
        let exists = existing_categories.contains(&cat.id);
        if !exists {
            tx.execute(
                "INSERT INTO categories (id, name, colour, icon) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![cat.id, cat.name, colour, ""],
            )?;
            existing_categories.insert(cat.id);
        } else {
            tx.execute(
                "UPDATE categories SET name = ?1, colour = ?2, icon = '' WHERE id = ?3",
                rusqlite::params![cat.name, colour, cat.id],
            )?;
        }
        categories_imported += 1;
    }

    let mut products_imported = 0;
    for (row, val) in payload.products.into_iter().enumerate() {
        let product: kasirmu_core::Product = decode_import_row(val, "products", row + 1)?;
        {
            let sku_str = product.sku.to_string();
            let exists = existing_skus.contains(&sku_str);
            let cur_str = imported_currency_str(&product.price.currency)?;
            // A package exported with only the products arm (or an older or
            // hand-edited package) can reference a category it never carried.
            // The foreign key would abort the WHOLE import; write the product
            // uncategorised instead and say so in the log.
            let category_id = match product.category_id {
                Some(id) if existing_categories.contains(&id) => Some(id),
                Some(id) => {
                    tracing::warn!(
                        sku = %sku_str,
                        category = %id,
                        "importing a product whose category is in neither the package nor the store"
                    );
                    None
                }
                None => None,
            };
            // IMPORT-03: the export serialises the whole Product struct, so the
            // package carries the catalog columns the old import never wrote —
            // writing only the eight legacy columns reset product_type to
            // 'retail', track_serial to 0 and cost_minor to 0, dropped
            // brand/rack_location/notes/unit, and flipped is_active to 1. A
            // restaurant package restored this way made every menu item demand
            // finished-goods stock it never tracks.
            //
            // default_supplier_id stays out of both arms: suppliers are not an
            // export type, so the id names a row that may not exist here and the
            // foreign key would abort the whole import. is_active is written on
            // INSERT (a fresh row takes the package value) but never on UPDATE —
            // whether a retired product stays retired is a local merchandising
            // decision, the same policy IMPORT-01 pins for users.is_active. The
            // row version is restored on INSERT only; a re-import is not a CAS
            // write.
            //
            // An older package (or Product::new) carries an empty
            // price_updated_at; the row is being created now, so stamp it with
            // the import time instead of the empty sentinel.
            let (p, c) = (product.price.minor_units, product.cost_minor);
            refuse_negative("product", &sku_str, ("price", p), ("cost", c))?;
            let price_updated_at = if product.price_updated_at.is_empty() {
                now.clone()
            } else {
                product.price_updated_at.clone()
            };
            if exists {
                tx.execute(
                    "UPDATE products SET
                         name = ?1, price_minor = ?2, currency = ?3, category_id = ?4, barcode = ?5, updated_at = ?6,
                         product_type = ?7, track_serial = ?8, cost_minor = ?9, brand = ?10,
                         rack_location = ?11, notes = ?12, unit = ?13,
                         price_updated_at = CASE WHEN price_minor <> ?2 OR currency <> ?3 THEN ?14 ELSE price_updated_at END
                     WHERE sku = ?15",
                    rusqlite::params![
                        product.name,
                        product.price.minor_units,
                        cur_str,
                        category_id,
                        product.barcode.as_ref().map(|b| b.as_str()),
                        &now,
                        product.product_type.as_str(),
                        product.track_serial,
                        product.cost_minor,
                        product.brand,
                        product.rack_location,
                        product.notes,
                        product.unit,
                        &price_updated_at,
                        &sku_str
                    ],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO products (
                         id, sku, name, price_minor, currency, category_id, barcode,
                         created_at, updated_at, price_updated_at, track_serial, product_type,
                         cost_minor, brand, rack_location, notes, unit, is_active, version
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                    rusqlite::params![
                        product.id,
                        &sku_str,
                        product.name,
                        product.price.minor_units,
                        cur_str,
                        category_id,
                        product.barcode.as_ref().map(|b| b.as_str()),
                        &now,
                        &now,
                        &price_updated_at,
                        product.track_serial,
                        product.product_type.as_str(),
                        product.cost_minor,
                        product.brand,
                        product.rack_location,
                        product.notes,
                        product.unit,
                        product.is_active,
                        product.version
                    ],
                )?;
                existing_skus.insert(sku_str);
            }
            products_imported += 1;
        }
    }

    let mut sales_imported = 0;
    // A sale that is already here is SKIPPED, never updated, so it must not land
    // in `sales_imported` -- that counter is what the Settings screen shows the
    // operator as rows this import wrote. The CLI lane fixed exactly this in
    // CLI-IMPORT-SKIPPED-SALES-COUNT-01 (f2bc4d924) with a separate skip count;
    // this is the desktop twin.
    let mut sales_skipped = 0usize;
    // BRIDGE-IMPORT-SALE-FK-01 (round 116): mirror the CLI lane's two sale-FK
    // reconciliations (CLI-IMPORT-SALE-TAX-RATE-FK-01 / -CUSTOMER-FK-01). Tax
    // rates and customers are real FKs on the child/header rows and neither is a
    // guaranteed arm of a package (a `--types sales` export, an older or
    // hand-edited package, or a target store that never carried the row), so
    // writing them verbatim aborted the WHOLE desktop import on
    // `FOREIGN KEY constraint failed` -- the same failure the CLI lane stopped
    // in 2026-12-22 and recorded the desktop half as a follow-up. An unknown
    // reference is nulled and counted rather than allowed to roll back every
    // unrelated row.
    let mut sales_without_customer = 0usize;
    let mut lines_without_tax_rate = 0usize;
    let existing_tax_rates =
        load_existing_import_keys(&tx, "SELECT id FROM tax_rates", "tax rates", "tax rate id")?;
    // Loaded once for both arms: the sales arm only reads it (FK
    // reconciliation), the customers arm below inserts into it as rows
    // land; no customer row is written between the two.
    let mut existing_customers =
        load_existing_import_keys(&tx, "SELECT id FROM customers", "customers", "customer id")?;
    if let Some(sales) = payload.sales {
        let mut existing_sales =
            load_existing_import_keys(&tx, "SELECT id FROM sales", "sales", "sale id")?;
        for (row, val) in sales.into_iter().enumerate() {
            let mut sale: kasirmu_core::Sale = decode_import_row(val, "sales", row + 1)?;
            if let Some(customer) = sale.customer_id.clone()
                && !existing_customers.contains(&customer)
            {
                sale.customer_id = None;
                sales_without_customer += 1;
            }
            for line in &mut sale.lines {
                if let Some(rate_id) = line.tax_rate_id.take() {
                    if existing_tax_rates.contains(&rate_id) {
                        line.tax_rate_id = Some(rate_id);
                    } else {
                        lines_without_tax_rate += 1;
                    }
                }
            }
            let exists = existing_sales.contains(&sale.id);
            if !exists {
                // RUST-08: use the tx-aware variant — `store.create_sale`
                // would open a nested transaction on the same connection
                // ("cannot start a transaction within a transaction") and
                // roll the whole import back (same fix as CLI-1).
                store.create_sale_in_tx(&tx, &sale)?;
                existing_sales.insert(sale.id);
                sales_imported += 1;
            } else {
                sales_skipped += 1;
            }
        }
    }

    let mut customers_imported = 0;
    if let Some(customers) = payload.customers {
        // CLI-KASIRPKG-CUSTOMER-CURRENCY-01 bridge twin: a blank package
        // currency resolves from THIS store's `currency.default`, not the
        // schema's hardcoded USD. Unset/unparseable default falls back to
        // USD, exactly like the CLI door and core `create_customer`.
        let blank_currency = Settings::get_default_currency(&tx)?
            .and_then(|code| code.trim().parse::<foundation::Currency>().ok())
            .map_or_else(|| "USD".to_owned(), |parsed| parsed.to_string());
        for (row, val) in customers.into_iter().enumerate() {
            let cust: kasirmu_core::Customer = decode_import_row(val, "customers", row + 1)?;
            let exists = existing_customers.contains(&cust.id);
            let email_str = cust.email.map(|e| e.to_string());
            let phone_str = cust.phone.map(|p| p.to_string());
            if exists {
                tx.execute(
                    "UPDATE customers SET name = ?1, email = ?2, phone = ?3, notes = ?4, updated_at = ?5 WHERE id = ?6",
                    rusqlite::params![cust.name, email_str, phone_str, cust.notes, &now, cust.id],
                )?;
            } else {
                // CLI-KASIRPKG-FRESH-CUSTOMER-BALANCE-01 bridge twin: the
                // INSERT arm hardcoded `0, 0, 'USD'` while the CLI's own
                // INSERT arm (fixed in round 33) carries the package's
                // `loyalty_points` / `total_spent_minor` / `currency`. A
                // fresh import through this door therefore wiped every
                // customer's lifetime spend and points and relabelled an IDR
                // balance USD. Mirror the CLI: INSERT carries the package
                // values; the UPDATE arm above still leaves a live customer's
                // balance alone.
                // A carried code lands canonical (trimmed, uppercased)
                // through the typed door; a blank one resolves from the
                // store default above. Invalid codes already refused in
                // the shared preflight; this call keeps the arm honest
                // on its own.
                let currency = modules_currency::customer_currency_code(&cust.id, &cust.currency)
                    .map_err(BridgeError::Invalid)?
                    .unwrap_or_else(|| blank_currency.clone());
                tx.execute(
                    "INSERT INTO customers (id, name, email, phone, notes, loyalty_points, total_spent_minor, currency, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    rusqlite::params![
                        cust.id,
                        cust.name,
                        email_str,
                        phone_str,
                        cust.notes,
                        cust.loyalty_points,
                        cust.total_spent_minor,
                        currency,
                        &now,
                        &now
                    ],
                )?;
                existing_customers.insert(cust.id);
            }
            customers_imported += 1;
        }
    }

    let mut users_imported = 0;
    // IMPORT-05: package roles this install does not have, substituted with
    // the built-in zero-grant `role-custom` preset; reported after commit.
    let mut roles_substituted: Vec<(String, String)> = Vec::new();
    if let Some(users) = payload.users {
        // IMPORT-ROLE-ESCALATION-01: snapshot the importer's authority
        // before the first package row lands, then re-check every row
        // against the transaction state it lands on. The preflight already
        // refused the plain case (and any duplicate user identity); this
        // re-check is defence in depth against state moving between the
        // preflight and the row landing.
        let authority = import_role_authority(&Store::new(&tx), &session.user_id)?;
        let mut existing_users =
            load_existing_import_keys(&tx, "SELECT id FROM users", "users", "user id")?;
        for (row, val) in users.into_iter().enumerate() {
            let user: kasirmu_core::User = decode_import_row(val, "users", row + 1)?;
            // IMPORT-05: roles are not an exported arm, so a package role the
            // target lacks (an install-authored custom role) would otherwise
            // make `users.role_id` / `assignments.role_id` fail the foreign
            // key and abort the WHOLE restore. Resolve against this install's
            // live roles and fall back to the zero-grant built-in `role-custom`.
            let role = Store::new(&tx).resolve_import_role(&user.role_id)?;
            check_import_role_change(&Store::new(&tx), &authority, &user.id, &role.role_id)?;
            if let Some(original) = role.fallback.as_deref() {
                roles_substituted.push((original.to_owned(), role.role_id.clone()));
            }
            {
                let exists = existing_users.contains(&user.id);
                if exists {
                    // IMPORT-01: `is_active` is deliberately NOT updated.
                    // Whether an account may log in is a LOCAL provisioning
                    // decision — an operator deactivates a departing member —
                    // while a package carries whatever flag the exporting
                    // install happened to hold. Writing it here let a routine
                    // import lock a live account out (package said inactive)
                    // or revive one the operator had disabled. The CLI twin
                    // has always left the column alone:
                    // `kasirpkg_reimport_preserves_what_the_old_update_arm_never_touched`
                    // (`crates/kasirmu-cli/src/commands/kasirpkg_tests.rs:1581`)
                    // pins the same policy for this repo.
                    tx.execute(
                        "UPDATE users SET username = ?1, display_name = ?2, role_id = ?3, updated_at = ?4 WHERE id = ?5",
                        rusqlite::params![user.username, user.display_name, role.role_id, &now, user.id],
                    )?;
                } else {
                    // The package DOES carry `pin_hash` (the egress arm above
                    // serializes `Store::list_users()` wholesale), but this path
                    // deliberately does not use it — the column is written
                    // empty and the account lands INACTIVE so the member must
                    // be re-invited. (The previous comment claimed the export
                    // had no PIN hash; it does.)
                    //
                    // Stripping it from the export requires `#[serde(default)]`
                    // on `User::pin_hash` first — see the CLI twin of this arm
                    // (`kasirmu-cli/src/commands/kasirpkg.rs`).
                    tx.execute(
                        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7)",
                        rusqlite::params![user.id, user.username, "", user.display_name, role.role_id, &now, &now],
                    )?;
                    existing_users.insert(user.id.clone());
                }
                // IMPORT-02: `authorize_with` resolves the role through the
                // ASSIGNMENT first and falls back to `users.role_id` only for
                // a legacy account with no row
                // (`crates/kasirmu-core/src/db/staff.rs:484`). Writing
                // `role_id` on `users` alone therefore changed the role the
                // Staff screen SHOWED while leaving the permissions the
                // account actually HELD, so an import could neither demote
                // nor promote. `update_user_in_tx` keeps the pair in sync on
                // every other write (spec 0048: the assignment mirrors the
                // role); this arm must too. ON CONFLICT writes ONLY the role
                // and `updated_at`, so an existing branch/workspace scope
                // survives the import, and the INSERT form seeds the same
                // global/all/all default the staff editor uses.
                tx.execute(
                    "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, updated_at)
                     VALUES (?1, ?2, 'global', 'all', 'all', ?3)
                     ON CONFLICT(user_id) DO UPDATE SET role_id = excluded.role_id, updated_at = excluded.updated_at",
                    rusqlite::params![user.id, role.role_id, &now],
                )?;
                users_imported += 1;
            }
        }
    }

    // Ingress is the mirror of the egress above and goes through the SAME
    // sealed policy via the funnelled accessor, never through a raw
    // `Settings::set`: a package written by an older build, hand-edited, or
    // built by whoever knows the shared password must not be able to plant
    // `machine_id` or a credential in this install.
    //
    // `set_with_policy` answers with THREE distinct outcomes and they are not
    // collapsed here: `Ok(false)` is a REFUSAL (nothing was written, the
    // accessor already warned with key + policy and never the value, the batch
    // continues), `Err` is a real SQL failure and aborts the import, and only
    // `Ok(true)` counts as imported. The funnel also gates the typed VALUE
    // for filtering policies (`Settings::validated_value`, canonicalising
    // what it admits), so this door cannot plant a negative
    // `credit.max_limit` or a garbage `currency.default` the way it could
    // before the gate moved into the funnel (bridge twin of
    // CLI-IMPORT-TYPED-SETTINGS-01).
    let mut settings_imported = 0;
    let mut settings_refused = 0;
    if let Some(ref settings) = payload.settings
        && distinct_admitted_settings_keys(settings) > kasirmu_core::settings::MAX_SETTINGS_KEYS
    {
        // Quadratic-preflight mirror of the CLI lane: past the
        // distinct-key cap the whole arm is skipped aggregated (one refusal)
        // instead of feeding set_with_policy rows its per-row capacity
        // scan would refuse anyway.
        settings_refused += settings.len();
        tracing::warn!(
            rows = settings.len(),
            cap = kasirmu_core::settings::MAX_SETTINGS_KEYS,
            policy = IngestPolicy::PortablePackage.label(),
            "settings arm skipped aggregated: package carries more distinct portable settings keys than the table cap"
        );
    } else if let Some(ref settings) = payload.settings {
        for val in settings {
            if let Some(key) = val.get("key").and_then(|v| v.as_str())
                && let Some(value) = val.get("value").and_then(|v| v.as_str())
            {
                match platform_core::settings::Settings::set_with_policy(
                    &tx,
                    key,
                    value,
                    IngestPolicy::PortablePackage,
                )? {
                    true => settings_imported += 1,
                    false => settings_refused += 1,
                }
            }
        }
    }
    if settings_refused > 0 {
        // Summary only: counts, never a key and never a value.
        tracing::warn!(
            refused = settings_refused,
            policy = IngestPolicy::PortablePackage.label(),
            "import_data skipped settings rows refused by the portable-package policy"
        );
    }

    tx.commit()
        .map_err(|e| BridgeError::Internal(format!("committing import: {e}")))?;

    if sales_without_customer > 0 {
        tracing::warn!(
            count = sales_without_customer,
            "sale(s) imported WITHOUT their customer: the package referenced a customer row this store does not carry; the sale's money is intact, relink the customer in the history view if it matters"
        );
    }
    if lines_without_tax_rate > 0 {
        tracing::warn!(
            count = lines_without_tax_rate,
            "sale line(s) imported WITHOUT their tax_rate_id: the package referenced a tax rate this store does not carry; the line's tax amount is still recorded"
        );
    }
    for (original, fallback) in &roles_substituted {
        tracing::warn!(
            package_role = %original,
            fallback_role = %fallback,
            "importing a user whose role this install does not have; assigned to the zero-grant fallback role"
        );
    }

    Ok(ImportDataResult {
        products_imported,
        categories_imported,
        sales_imported,
        sales_skipped,
        customers_imported,
        users_imported,
        settings_imported,
    })
}

/// Session-scoped variant of `get_backup_status`.
pub async fn get_backup_status_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    db_path: &Path,
) -> Result<BackupStatus, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::DATA_EXPORT)
        .await?;
    // The direct helper, not the public entry: a call that DID present a session
    // must not emit backup_ungated_no_session.
    backup_status_direct(db_path).await
}

/// Session-scoped variant of `create_backup`.
pub async fn create_backup_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    db_path: &Path,
) -> Result<BackupResult, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::DATA_EXPORT)
        .await?;
    let result = create_backup_direct(ctx, db_path).await?;
    // L4: a full plaintext copy of the database is exfiltration-shaped even when
    // it is legitimate, so a successful gated call records WHO took it. The actor
    // is the resolved session's own id - never a caller-supplied name - and the
    // path is deliberately absent so the event stays safe to paste into a ticket
    // (`default_backup_path` already derives that name).
    tracing::info!(
        event = "backup_created",
        actor = %session.user_id,
        permission = permissions::DATA_EXPORT,
        size_bytes = result.size_bytes,
        "a gated backup completed"
    );
    Ok(result)
}

/// Backup to an operator-chosen destination (tablet variant).
///
/// The desktop's `create_backup`/`create_backup_scoped` have no destination:
/// they write wherever `default_backup_path` lands, which on Android is inside
/// the app's private storage where the operator cannot open the file. This
/// variant instead takes `target_path` — on the tablet, the cache path the UI
/// bridged from the `content://` URI the save dialog returned — so the bytes
/// end up somewhere the operator can actually collect. It is the same two-leg
/// cross `export_data` uses, so path traversal is rejected the same way (C-1).
///
/// Gating lives here, not in the shell shim: the session is resolved and
/// `permissions::DATA_EXPORT` enforced, exactly as in `create_backup_scoped`.
pub async fn create_backup_to(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    target_path: &str,
) -> Result<BackupResult, BridgeError> {
    // F-017: enforce per-domain permission on this command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::DATA_EXPORT)
        .await?;
    // C-1 + BR-S1: reject `..` traversal and symlink targets. The bridged
    // cache path is constructed by JS and must not escape the app cache or
    // be redirected through a link onto another file; an existing regular
    // cache file may be replaced (leftover from a failed copy-out).
    validate_overwrite_output_path(target_path)?;
    let target = Path::new(target_path);
    // Preflight disk space before creating backup snapshot (Phase 3 data layer).
    //
    // BR-C4: the size comes from PRAGMAs, so the connection is read in a scope
    // of its own and DROPPED before the probe. The guard is one mutex around
    // the database connection that every other command waits on, and a
    // `statfs` can block on a slow or network volume, so asking for disk
    // space while holding it stalls the whole app for a question about the
    // filesystem. This is the shape `create_backup_direct` above records for
    // the desktop pair; this command was written after that fix and re-introduced
    // the shape it removed.
    let db_size = {
        let conn = ctx.lock_global().await;
        let page_count: i64 = conn
            .query_row("PRAGMA page_count", [], |row| row.get(0))
            .unwrap_or(0);
        let page_size: i64 = conn
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .unwrap_or(4096);
        (page_count.max(0) as u64).saturating_mul(page_size.max(0) as u64)
    };
    if let Ok(space) = platform_instance_guard::get_disk_space(target) {
        let required_bytes = db_size.saturating_add(50 * 1024 * 1024);
        if space.available_bytes < required_bytes {
            return Err(BridgeError::Invalid(format!(
                "insufficient disk space for backup: {} bytes available, {} bytes required",
                space.available_bytes, required_bytes
            )));
        }
    }
    // BR-C4: the guard's scope is the snapshot and nothing else. The size stat
    // and every other filesystem call sit outside it.
    {
        let conn = ctx.lock_global().await;
        let store = Store::new(&conn);
        store.backup(target_path)?;
    }
    let size_bytes = std::fs::metadata(target_path).map_or(0, |m| m.len());
    // L4, tablet twin: the same full-database snapshot, so the same record of
    // WHO took it. See `create_backup_scoped` for why the path is not logged.
    tracing::info!(
        event = "backup_created",
        actor = %session.user_id,
        permission = permissions::DATA_EXPORT,
        size_bytes,
        "a gated backup completed to an operator-chosen destination"
    );
    Ok(BackupResult {
        path: target_path.to_string(),
        size_bytes,
    })
}

pub mod restore;
pub use restore::{list_restore_candidates, restore_prepare, restore_status};
// The path/name helpers are private to the data MODULE (they take paths, not a
// context), so the remaining command bodies import them rather than
// re-exporting — `pub(super)` items cannot be re-exported (`E0364`).
use restore::{candidate_store_name, encode_restore_request, restore_request_path, verdict_name};
// `data_tests.rs` names `RESTORE_REQUEST_SUFFIX` through `use super::*` to check
// the derived file name directly; the production boot reader is in
// `data/restore.rs`, so an unconditional import here would be unused.
#[cfg(test)]
use restore::RESTORE_REQUEST_SUFFIX;

#[cfg(test)]
#[path = "data_tests.rs"]
mod data_tests;
