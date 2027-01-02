//! System diagnostic log and health export command bodies.
//!
//! Provides one-click diagnostic archive generation for customer support and self-service
//! troubleshooting (Phase 2.2). Collects sanitized system telemetry, sync engine queue
//! statistics, audit checkpoint status, and recent rolling logs into an encrypted/deflated
//! `.zip` package.
//!
//! Key functions:
//! - [`export_diagnostics`](crate::diagnostics::export_diagnostics): Validates permissions,
//!   extracts health/sync info, sanitizes logs, and writes the diagnostic `.zip` archive.
//! - [`sanitize_log_text`](crate::diagnostics::sanitize_log_text): Redacts authorization tokens,
//!   bearer headers, PINs, and passwords.

use std::io::{Seek, Write};
use std::path::Path;

use kasirmu_core::permissions;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

pub use kasirmu_security::mask::sanitize_log_text;

/// Wire payload for diagnostic export result.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticExportResult {
    /// Absolute destination path of the generated `.zip` archive.
    pub path: String,
    /// Total archive size in bytes.
    pub size_bytes: u64,
    /// List of file entries packed into the archive.
    pub files_included: Vec<String>,
}

/// System and platform runtime overview for diagnostics.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SystemInfoDiagnostic {
    pub app_name: String,
    pub app_version: String,
    pub rust_version: String,
    pub target: String,
    pub exported_at: String,
    pub terminal_id: Option<String>,
    pub storage_available_bytes: u64,
    pub storage_total_bytes: u64,
    pub is_low_space: bool,
}

/// Offline queue sync telemetry.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncDiagnosticReport {
    pub pending_count: u64,
    pub synced_count: u64,
    pub failed_count: u64,
    pub recent_failures: Vec<SyncFailureItem>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncFailureItem {
    pub id: String,
    pub action: String,
    pub retry_count: i64,
    pub created_at: String,
}

/// Audit verification high-level checkpoint.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuditDiagnosticReport {
    pub total_events: u64,
    pub last_event_at: Option<String>,
}

/// The archive sink, erased to one concrete type: production passes
/// the created output `File`, tests pass a budget-limited writer that
/// dies at a chosen byte. Erasure keeps one instantiation of the
/// archive writers below instead of one per sink type.
trait ArchiveSink: Write + Seek + Send {}
impl<T: Write + Seek + Send> ArchiveSink for T {}
type ArchiveZip = zip::ZipWriter<Box<dyn ArchiveSink>>;

/// Append an encoded JSON entry, recording the entry name in
/// `files_included`. The encoded result is passed in so the
/// serialize-fault arm is reachable in a test — the report structs
/// cannot fail to serialize, and the arm must stay pinned against a
/// payload that one day can.
fn write_json_entry(
    zip: &mut ArchiveZip,
    options: zip::write::FileOptions<'_, '_, ()>,
    name: &str,
    encoded: Result<Vec<u8>, serde_json::Error>,
    files_included: &mut Vec<String>,
) -> Result<(), BridgeError> {
    let bytes = encoded.map_err(|e| BridgeError::Internal(format!("serializing {name}: {e}")))?;
    zip.start_file::<&str, ()>(name, options)
        .map_err(|e| BridgeError::Internal(format!("writing {name}: {e}")))?;
    zip.write_all(&bytes)
        .map_err(|e| BridgeError::Internal(format!("writing {name} bytes: {e}")))?;
    files_included.push(name.to_string());
    Ok(())
}

/// Build the sync + audit reports from one connection. A failed read
/// fails the export (DIAG-FAILOPEN-01, detailed at the queue read).
/// The `?` arms on `query`/`next` and on the `COUNT(*)` decode are
/// defensive by construction (prepare runs immediately before, and a
/// count always decodes as `i64`); they stay so a future schema or
/// driver change fails closed instead of serialising a clean archive.
fn read_sync_audit_reports(
    db: &rusqlite::Connection,
) -> Result<(SyncDiagnosticReport, AuditDiagnosticReport), BridgeError> {
    let mut pending_count: u64 = 0;
    let mut synced_count: u64 = 0;
    let mut failed_count: u64 = 0;
    let mut recent_failures = Vec::new();

    // **DIAG-FAILOPEN-01.** A prepared read that fails (or a row that
    // fails to decode) must fail the export, not disappear: this archive
    // is the artifact support reads to decide why a terminal is not
    // syncing. A dropped `offline_queue` read would serialise as
    // `pendingCount: 0, failedCount: 0` — a clean-looking archive for the
    // exact fault it is meant to reveal. The earlier `if let Ok(mut stmt)`
    // and `while let Ok(Some(row))` swallowed prepare/step errors, and
    // `row.get(..).unwrap_or_default()` turned a column mismatch into an
    // empty status string (counted in no bucket) or an empty failure id.
    {
        let mut stmt = db.prepare("SELECT status, COUNT(*) FROM offline_queue GROUP BY status")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let status: String = row.get(0)?;
            let count: i64 = row.get(1)?;
            match status.as_str() {
                "pending" => pending_count = count.max(0) as u64,
                "synced" => synced_count = count.max(0) as u64,
                "failed" => failed_count = count.max(0) as u64,
                _ => {}
            }
        }
    }

    {
        let mut stmt = db.prepare(
            "SELECT id, action, retry_count, created_at FROM offline_queue WHERE status = 'failed' ORDER BY created_at DESC LIMIT 20",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            recent_failures.push(SyncFailureItem {
                id: row.get(0)?,
                action: row.get(1)?,
                retry_count: row.get(2)?,
                created_at: row.get(3)?,
            });
        }
    }

    let sync_rep = SyncDiagnosticReport {
        pending_count,
        synced_count,
        failed_count,
        recent_failures,
    };

    // Same rule for the audit checkpoint: a failed read must not serialise
    // as "0 events, no last event" — an archive that says a device has no
    // audit trail when the table is broken is worse than no archive.
    // `.optional()` distinguishes "no rows" from a failed read.
    let total_events: i64 = db.query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))?;
    let total_events = u64::try_from(total_events).unwrap_or(0);
    let last_event_at: Option<String> = db
        .query_row(
            "SELECT created_at FROM audit_log ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let audit_rep = AuditDiagnosticReport {
        total_events,
        last_event_at,
    };
    Ok((sync_rep, audit_rep))
}

/// Package the newest rolling logs (top 3, sanitized) plus the crash
/// telemetry log when present.
fn add_log_entries(
    zip: &mut ArchiveZip,
    options: zip::write::FileOptions<'_, '_, ()>,
    dir: &Path,
    files_included: &mut Vec<String>,
) -> Result<(), BridgeError> {
    if dir.is_dir()
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        let mut log_files: Vec<_> = entries
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.path().is_file() && e.path().extension().and_then(|s| s.to_str()) == Some("log")
            })
            .collect();

        // Sort by modified descending (newest first)
        log_files.sort_by(|a, b| {
            let ma = a.metadata().and_then(|m| m.modified()).ok();
            let mb = b.metadata().and_then(|m| m.modified()).ok();
            mb.cmp(&ma)
        });

        // Package the top 3 newest log files
        for entry in log_files.into_iter().take(3) {
            let file_name = entry.file_name().to_string_lossy().to_string();
            let archive_name = format!("logs/{file_name}");
            if let Ok(raw_content) = std::fs::read_to_string(entry.path()) {
                let sanitized = sanitize_log_text(&raw_content);
                zip.start_file::<&str, ()>(&archive_name, options)
                    .map_err(|e| {
                        BridgeError::Internal(format!("starting zip entry for {archive_name}: {e}"))
                    })?;
                zip.write_all(sanitized.as_bytes())
                    .map_err(|e| BridgeError::Internal(format!("writing log content: {e}")))?;
                files_included.push(archive_name);
            }
        }
    }

    // 5. Always include crash_telemetry.log if present in log_dir
    let crash_log = dir.join("crash_telemetry.log");
    let archive_name = "logs/crash_telemetry.log".to_string();
    if crash_log.is_file()
        && !files_included.contains(&archive_name)
        && let Ok(raw_content) = std::fs::read_to_string(&crash_log)
    {
        let sanitized = sanitize_log_text(&raw_content);
        if zip.start_file::<&str, ()>(&archive_name, options).is_ok() {
            let _ = zip.write_all(sanitized.as_bytes());
            files_included.push(archive_name);
        }
    }
    Ok(())
}

/// Write every archive entry and finalize the zip.
///
/// The sink is erased (see `ArchiveSink`) so a failing writer can be
/// injected in tests: each stage (the three JSON reports, the log
/// sweep, finalizing) must surface its own failure as an `Internal`
/// naming the stage, never as a silently truncated archive reported
/// as success. Production passes the created output `File`; the entry
/// order and names are the wire contract support tooling reads.
fn write_archive_entries(
    mut zip: ArchiveZip,
    options: zip::write::FileOptions<'_, '_, ()>,
    sys_info: &SystemInfoDiagnostic,
    sync_rep: &SyncDiagnosticReport,
    audit_rep: &AuditDiagnosticReport,
    log_dir: Option<&Path>,
) -> Result<Vec<String>, BridgeError> {
    let mut files_included = Vec::new();
    write_json_entry(
        &mut zip,
        options,
        "system_info.json",
        serde_json::to_vec_pretty(sys_info),
        &mut files_included,
    )?;
    write_json_entry(
        &mut zip,
        options,
        "sync_diagnostics.json",
        serde_json::to_vec_pretty(sync_rep),
        &mut files_included,
    )?;
    write_json_entry(
        &mut zip,
        options,
        "audit_summary.json",
        serde_json::to_vec_pretty(audit_rep),
        &mut files_included,
    )?;
    if let Some(dir) = log_dir {
        add_log_entries(&mut zip, options, dir, &mut files_included)?;
    }
    zip.finish()
        .map_err(|e| BridgeError::Internal(format!("finalizing zip archive: {e}")))?;
    Ok(files_included)
}

/// Generate a complete diagnostic `.zip` archive containing system telemetry,
/// sync statistics, and sanitized recent rolling logs.
#[allow(clippy::too_many_arguments)]
pub async fn export_diagnostics(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    output_path: &str,
    db_path: &Path,
    log_dir: Option<&Path>,
    app_name: &str,
    app_version: &str,
    rust_version: &str,
    target: &str,
) -> Result<DiagnosticExportResult, BridgeError> {
    // BR-S1: a diagnostics zip is a caller-named output like the export
    // package — new file only, never a database file or symlink target.
    crate::data::helpers::validate_new_output_path(
        output_path,
        &crate::data::helpers::protected_db_paths(db_path),
    )?;

    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;

    let out_file: &Path = Path::new(output_path);
    if let Some(parent) = out_file.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            BridgeError::Internal(format!("failed to create output parent directory: {e}"))
        })?;
    }

    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out_file)
        .map_err(|e| {
            BridgeError::Internal(format!(
                "failed to create diagnostic zip file at '{output_path}': {e}"
            ))
        })?;

    let zip = zip::ZipWriter::new(Box::new(file) as Box<dyn ArchiveSink>);
    let options = zip::write::FileOptions::<()>::default()
        .compression_method(zip::CompressionMethod::Deflated);

    // 1. system_info.json
    let space = platform_instance_guard::get_disk_space(db_path).unwrap_or(
        platform_instance_guard::DiskSpace {
            available_bytes: 0,
            total_bytes: 0,
        },
    );
    let is_low_space = space.available_bytes < platform_instance_guard::LOW_STORAGE_THRESHOLD_BYTES;
    let terminal_id = ctx.terminal_id.lock().await.clone();

    let sys_info = SystemInfoDiagnostic {
        app_name: app_name.to_string(),
        app_version: app_version.to_string(),
        rust_version: rust_version.to_string(),
        target: target.to_string(),
        exported_at: chrono::Utc::now().to_rfc3339(),
        terminal_id,
        storage_available_bytes: space.available_bytes,
        storage_total_bytes: space.total_bytes,
        is_low_space,
    };
    // 2. sync_diagnostics.json and 3. audit_summary.json.
    //
    // BR-C4: the guard's scope is the database reads and nothing else. Both
    // reports are BUILT inside it, so each is read from one connection, and
    // the serialization plus the archive entries follow the drop. The
    // guard is one mutex around the database connection that every other
    // command waits on, and an archive write goes to an operator-chosen path
    // that can block on a slow or network volume, so serializing the reports
    // and handing the whole archive to the filesystem while holding it stalls
    // every other command for a question about the filesystem. This is the
    // shape `create_backup_direct` records for the desktop backup twin.
    // Reading both reports before writing any entry also means a failed
    // read leaves an empty output file rather than a partial archive that
    // looks like a complete one missing its sync section.
    let (sync_rep, audit_rep) = {
        let db = ctx.lock_global().await;
        read_sync_audit_reports(&db)?
    };

    // 4. app_logs (plus crash telemetry, inside the helper), then finalize.
    let files_included =
        write_archive_entries(zip, options, &sys_info, &sync_rep, &audit_rep, log_dir)?;

    let size_bytes = std::fs::metadata(out_file).map_or(0, |m| m.len());

    Ok(DiagnosticExportResult {
        path: output_path.to_string(),
        size_bytes,
        files_included,
    })
}

/// Wire payload for crash telemetry report.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CrashReport {
    /// UTC timestamp of the crash incident.
    pub timestamp: String,
    /// Origin category: "panic", "unhandled_rejection", "window_error", or "react_error_boundary".
    pub kind: String,
    /// Human-readable panic or error description.
    pub message: String,
    /// Optional stack trace.
    #[serde(default)]
    pub stack: Option<String>,
    /// Optional renderer component hierarchy trace.
    #[serde(default)]
    pub component_stack: Option<String>,
    /// Source file, line, and column coordinates.
    #[serde(default)]
    pub location: Option<String>,
    /// Application semantic version.
    #[serde(default)]
    pub app_version: Option<String>,
    /// Platform shell ("desktop" or "tablet").
    #[serde(default)]
    pub shell: Option<String>,
}

static PANIC_LOG_DIR: std::sync::RwLock<Option<std::path::PathBuf>> = std::sync::RwLock::new(None);
static PANIC_HOOK_INSTALLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Per-field character caps for one crash entry. The door is pre-session
/// by necessity (the reporter installs at startup, before any session can
/// exist), so bounding what one caller can write is its compensating
/// guard: without caps a renderer loop could fill the disk through a
/// door no session gates (gate-debt batch 2).
const CRASH_MESSAGE_MAX_CHARS: usize = 4_096;
const CRASH_STACK_MAX_CHARS: usize = 16_384;
const CRASH_META_MAX_CHARS: usize = 256;
/// Rotate `crash_telemetry.log` to `.1` (one retained generation) once it
/// reaches this size, so the append-only log is bounded at roughly twice
/// the cap plus one entry.
const CRASH_LOG_ROTATE_BYTES: u64 = 1024 * 1024;

/// Sanitize then cap one field on a char boundary, marking truncation so
/// support can tell a cut stack from a short one.
fn bounded_sanitized(value: &str, max_chars: usize) -> String {
    let sanitized = sanitize_log_text(value);
    let trimmed = sanitized.trim_end();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push_str("...[truncated]");
    out
}

/// Record a sanitized crash telemetry entry to the active log directory.
pub fn write_crash_report_entry(
    log_dir: Option<&Path>,
    report: &CrashReport,
) -> Result<(), BridgeError> {
    // Every text field goes through the sanitizer, metadata included: a
    // secret pasted into `location` or `app_version` must not ride past
    // the redaction the message fields get.
    let sanitized_report = CrashReport {
        timestamp: bounded_sanitized(&report.timestamp, CRASH_META_MAX_CHARS),
        kind: bounded_sanitized(&report.kind, CRASH_META_MAX_CHARS),
        message: bounded_sanitized(&report.message, CRASH_MESSAGE_MAX_CHARS),
        stack: report
            .stack
            .as_deref()
            .map(|s| bounded_sanitized(s, CRASH_STACK_MAX_CHARS)),
        component_stack: report
            .component_stack
            .as_deref()
            .map(|s| bounded_sanitized(s, CRASH_STACK_MAX_CHARS)),
        location: report
            .location
            .as_deref()
            .map(|s| bounded_sanitized(s, CRASH_META_MAX_CHARS)),
        app_version: report
            .app_version
            .as_deref()
            .map(|s| bounded_sanitized(s, CRASH_META_MAX_CHARS)),
        shell: report
            .shell
            .as_deref()
            .map(|s| bounded_sanitized(s, CRASH_META_MAX_CHARS)),
    };

    // Serialize once instead of behind a dead `if let Ok(..)` arm in
    // each branch: a CrashReport is strings and options only, so
    // serialization cannot fail; the default is an unreachable guard,
    // not a path that drops a real crash entry.
    let json_line = serde_json::to_string(&sanitized_report).unwrap_or_default();

    if let Some(dir) = log_dir {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("[crash_telemetry] failed to create log directory: {e}");
        }
        let crash_file = dir.join("crash_telemetry.log");
        if std::fs::metadata(&crash_file).is_ok_and(|m| m.len() >= CRASH_LOG_ROTATE_BYTES) {
            // One retained generation; a failed rotation must not lose
            // the new entry, so errors fall through to the append.
            let _ = std::fs::rename(&crash_file, dir.join("crash_telemetry.log.1"));
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&crash_file)
        {
            let _ = writeln!(file, "{json_line}");
        }
    } else {
        // Fallback: log warning to stderr
        eprintln!("[crash_telemetry] {json_line}");
    }

    Ok(())
}

/// Asynchronous wrapper for recording crash reports via Tauri IPC.
pub async fn record_crash_report(
    log_dir: Option<&Path>,
    report: CrashReport,
) -> Result<(), BridgeError> {
    write_crash_report_entry(log_dir, &report)
}

/// Install global unhandled panic hook that logs sanitized panic reports.
pub fn install_panic_hook(log_dir: Option<std::path::PathBuf>) {
    // Recover a poisoned lock instead of silently keeping the old
    // directory: the value is a plain path, so a panic elsewhere
    // cannot have left it inconsistent, and crash logging must not
    // stop retargeting for the rest of the process lifetime.
    let mut guard = PANIC_LOG_DIR
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = log_dir;

    if !PANIC_HOOK_INSTALLED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            let timestamp = chrono::Utc::now().to_rfc3339();
            let payload = if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "Box<dyn Any>".to_string()
            };
            let location = panic_info
                .location()
                .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()));
            let thread_name = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string();
            let backtrace = format!("{:?}", std::backtrace::Backtrace::capture());

            let report = CrashReport {
                timestamp,
                kind: "panic".to_string(),
                message: format!("[thread '{thread_name}'] {payload}"),
                stack: Some(backtrace),
                component_stack: None,
                location,
                app_version: None,
                shell: None,
            };

            // try_read, never read: a panic raised while the write
            // lock is held (retargeting, or a test poisoning the
            // lock) would otherwise deadlock inside the hook itself.
            // A contended lock degrades to no directory for this
            // entry; a poisoned lock still recovers its path.
            let dir = match PANIC_LOG_DIR.try_read() {
                Ok(guard) => guard.clone(),
                Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner().clone(),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            let _ = write_crash_report_entry(dir.as_deref(), &report);

            prev_hook(panic_info);
        }));
    }
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
