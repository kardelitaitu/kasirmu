//! Audit IPC wire types and pure audit-input rules: the entry, page,
//! review and export DTOs and argument sets, keyset-cursor and
//! review-mark validation, security-export day bounds and filter
//! normalization, the CSV export builder, and the value-level
//! construction the gated doors share (page/status/export assembly,
//! review-checkpoint stamping, export handoff details and entry, and
//! the Premium-tier denial message).
//!
//! Moved from kasirmu-bridge (`audit.rs`, which keeps the gated
//! command doors, re-exports this surface, and maps
//! [`AuditInputError`] onto the same `BridgeError::Invalid` wire arm)
//! in the bridge-size extraction: everything here is value-level
//! string/serde logic over [`crate::audit`] types, with no database,
//! bridge-context or shell types. Every refusal is a caller-named
//! input fault, so the single `Invalid` arm is the whole error
//! shape; the exact messages are the ones the doors have always
//! returned.

use serde::{Deserialize, Serialize};

use crate::audit::{AuditEntry, AuditReviewCheckpoint};

/// A caller-named audit input refusal: a half cursor, an empty or
/// unparsable review mark, or an out-of-range export day. The bridge
/// maps it onto `BridgeError::Invalid` message-for-message, so the
/// wire shape is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuditInputError {
    /// Invalid request/argument: the named cursor, mark or day is refused.
    #[error("invalid request: {0}")]
    Invalid(String),
}

/// A single audit log entry sent to the front-end.
#[derive(Debug, Serialize, specta::Type)]
pub struct AuditEntryDto {
    /// Unique identifier.
    pub id: String,
    /// ID of the user who performed the action.
    pub user_id: String,
    /// Action.
    pub action: String,
    /// Target Type.
    pub target_type: Option<String>,
    /// ID of the entity acted upon (sale, product, shift, etc.), if any.
    pub target_id: Option<String>,
    /// Free-form context or metadata describing the action (e.g., void
    /// reason, adjustment amount, error summary).
    pub details: String,
    /// Result of the action — typically `"success"` or `"failure"`
    /// followed by an error summary when relevant.
    pub outcome: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

impl From<AuditEntry> for AuditEntryDto {
    /// Converts an [`AuditEntry`] into a front-end [`AuditEntryDto`].
    fn from(e: AuditEntry) -> Self {
        Self {
            id: e.id,
            user_id: e.user_id,
            action: e.action,
            target_type: e.target_type,
            target_id: e.target_id,
            details: e.details,
            outcome: e.outcome,
            created_at: e.created_at,
        }
    }
}

/// Arguments for paginating the audit log query.
#[derive(Debug, Deserialize)]
pub struct ListAuditLogArgs {
    /// Maximum number of entries to return (default: 100).
    #[serde(default = "default_limit")]
    pub limit: i64,
    /// Number of entries to skip for pagination (default: 0).
    #[serde(default)]
    pub offset: i64,
}

/// Default `limit` value for [`ListAuditLogArgs`].
pub fn default_limit() -> i64 {
    100
}

/// Default `limit` for the store-scoped args (unsigned page size).
pub fn default_limit_u64() -> u64 {
    100
}
/// Server-filtered, keyset-paginated page of audit entries (AUD-02/AUD-03).
#[derive(Debug, Serialize, specta::Type)]
pub struct AuditLogPageDto {
    /// Entries on this page (most recent first).
    pub items: Vec<AuditEntryDto>,
    /// Total matching rows across all pages.
    pub total: u64,
    /// Whether another page follows the cursor.
    pub has_more: bool,
}

impl AuditLogPageDto {
    /// Assemble a page from the store read's `(items, total, has_more)`
    /// triple, mapping every entry to its wire DTO. Shared by the
    /// store-scoped log page and the organization security-events page
    /// so the two doors can never project the same read differently.
    pub fn from_entries(items: Vec<AuditEntry>, total: u64, has_more: bool) -> Self {
        Self {
            items: items.into_iter().map(AuditEntryDto::from).collect(),
            total,
            has_more,
        }
    }
}

/// Arguments for the store-scoped audit log query.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ListAuditLogScopedArgs {
    /// Maximum entries per page (clamped to `[1, 200]` server-side).
    #[serde(default = "default_limit_u64")]
    pub limit: u64,
    /// Optional outcome filter (`success` | `failure` | anything).
    pub outcome: Option<String>,
    /// Optional free-text query over action/target/user.
    pub query: Option<String>,
    /// Keyset cursor: fetch entries strictly older than `(created_at, id)`.
    pub before_created_at: Option<String>,
    /// Keyset tie-breaker: `audit_log.id` of the newest entry covered.
    pub before_id: Option<String>,
}
/// Arguments for the organization-level security-events query.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ListSecurityEventsScopedArgs {
    /// Maximum entries per page (clamped to `[1, 200]` server-side).
    #[serde(default = "default_limit_u64")]
    pub limit: u64,
    /// Optional outcome filter (`success` | `failure`).
    pub outcome: Option<String>,
    /// Optional free-text query over action/target/user.
    pub query: Option<String>,
    /// Keyset cursor: fetch entries strictly older than `(created_at, id)`,
    /// matching the general audit page exactly.
    pub before_created_at: Option<String>,
    /// Keyset cursor tie-breaker.
    pub before_id: Option<String>,
}
/// A keyset cursor is a `(created_at, id)` pair. Half a cursor — or an
/// empty half — must refuse rather than silently restart at the first
/// page, which would hand the caller duplicates dressed as progress.
pub fn validate_cursor_pair(
    before_created_at: Option<&str>,
    before_id: Option<&str>,
) -> Result<(), AuditInputError> {
    match (before_created_at, before_id) {
        (None, None) => Ok(()),
        (Some(created_at), Some(id)) if !created_at.is_empty() && !id.is_empty() => Ok(()),
        _ => Err(AuditInputError::Invalid(
            "audit cursor requires both beforeCreatedAt and beforeId".to_string(),
        )),
    }
}
/// A persisted server-side review checkpoint (AUD-04).
#[derive(Debug, Serialize, specta::Type)]
pub struct ReviewCheckpointDto {
    /// UUID v7 identifier.
    pub id: String,
    /// Tenant store the checkpoint belongs to.
    pub store_id: String,
    /// User who performed the review.
    pub reviewer_user_id: String,
    /// ISO-8601 timestamp of the review action.
    pub reviewed_at: String,
    /// High-water mark: newest `audit_log.created_at` covered.
    pub reviewed_through_created_at: String,
    /// Tie-breaker: `audit_log.id` of the newest covered entry.
    pub reviewed_through_id: String,
}

impl From<AuditReviewCheckpoint> for ReviewCheckpointDto {
    fn from(cp: AuditReviewCheckpoint) -> Self {
        Self {
            id: cp.id,
            store_id: cp.store_id,
            reviewer_user_id: cp.reviewer_user_id,
            reviewed_at: cp.reviewed_at,
            reviewed_through_created_at: cp.reviewed_through_created_at,
            reviewed_through_id: cp.reviewed_through_id,
        }
    }
}

/// Arguments for marking the audit log reviewed (AUD-04).
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct MarkAuditReviewedArgs {
    /// High-water mark: newest `audit_log.created_at` the reviewer has seen.
    pub reviewed_through_created_at: String,
    /// Tie-breaker: `audit_log.id` of that newest entry.
    pub reviewed_through_id: String,
}

/// Review status for the audit screen (AUD-04): the latest checkpoint and a
/// server-side unreviewed count computed over the full table — not just the
/// currently loaded page (AUD-02).
#[derive(Debug, Serialize, specta::Type)]
pub struct AuditReviewStatusDto {
    /// Latest checkpoint, or `None` when no review has been marked yet.
    pub checkpoint: Option<ReviewCheckpointDto>,
    /// Count of entries strictly newer than the checkpoint's high-water mark
    /// (all entries when no checkpoint exists).
    pub unreviewed_count: u64,
}

impl AuditReviewStatusDto {
    /// Assemble the review status from the latest checkpoint (if any)
    /// and the unreviewed count read against [`review_cursor`].
    pub fn new(checkpoint: Option<AuditReviewCheckpoint>, unreviewed_count: u64) -> Self {
        Self {
            checkpoint: checkpoint.map(ReviewCheckpointDto::from),
            unreviewed_count,
        }
    }
}

/// The `(created_at, id)` high-water mark the unreviewed count is read
/// strictly after: the checkpoint's mark when one exists — strictly
/// after it, so entries sharing its timestamp but sorting after its id
/// still count, and the `audit.review` event a mark writes never counts
/// against itself — or the epoch with an empty id when no checkpoint
/// exists yet, which counts everything reviewable.
pub fn review_cursor(checkpoint: Option<&AuditReviewCheckpoint>) -> (&str, &str) {
    match checkpoint {
        Some(cp) => (
            cp.reviewed_through_created_at.as_str(),
            cp.reviewed_through_id.as_str(),
        ),
        None => ("1970-01-01T00:00:00.000Z", ""),
    }
}
/// Validate and normalize a review mark before it is persisted.
///
/// The checkpoint is a high-water mark the unreviewed badge trusts, so a
/// garbage timestamp or empty id must refuse rather than suppress or
/// scramble the count. The timestamp is stored in the fixed-width UTC
/// millis form every `audit_log.created_at` carries, because the badge
/// and cursor comparisons are string comparisons — an offset form of the
/// same instant would sort differently. A future mark is allowed: after a
/// clock rollback the newest entry legitimately carries a timestamp ahead
/// of the reviewer's clock, and refusing it would block reviewing it.
pub fn normalize_review_mark(
    args: &MarkAuditReviewedArgs,
) -> Result<(String, String), AuditInputError> {
    if args.reviewed_through_id.trim().is_empty() {
        return Err(AuditInputError::Invalid(
            "reviewedThroughId must not be empty".to_string(),
        ));
    }
    let parsed =
        chrono::DateTime::parse_from_rfc3339(&args.reviewed_through_created_at).map_err(|_| {
            AuditInputError::Invalid(format!(
                "invalid reviewedThroughCreatedAt {:?}: expected an RFC-3339 timestamp",
                args.reviewed_through_created_at
            ))
        })?;
    Ok((
        parsed
            .with_timezone(&chrono::Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        args.reviewed_through_id.clone(),
    ))
}
/// Validate a review mark and stamp the checkpoint row it persists:
/// a fresh UUID v7 id and the review instant in the same fixed-width
/// UTC millis form the mark itself is normalized to. The refusal is
/// [`normalize_review_mark`]'s, unchanged; the bridge door calls this
/// only after its tier and permission gates, then persists the row.
pub fn build_review_checkpoint(
    args: &MarkAuditReviewedArgs,
    store_id: &str,
    reviewer_user_id: &str,
) -> Result<AuditReviewCheckpoint, AuditInputError> {
    let (reviewed_through_created_at, reviewed_through_id) = normalize_review_mark(args)?;
    Ok(AuditReviewCheckpoint {
        id: uuid::Uuid::now_v7().to_string(),
        store_id: store_id.to_string(),
        reviewer_user_id: reviewer_user_id.to_string(),
        reviewed_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        reviewed_through_created_at,
        reviewed_through_id,
    })
}

/// Arguments for the server-side audit export (AUD-09).
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportAuditLogArgs {
    /// Optional outcome filter (`success` | `failure` | anything).
    pub outcome: Option<String>,
    /// Optional free-text query over action/target/user.
    pub query: Option<String>,
}

/// Result of a server-side audit export (AUD-09).
#[derive(Debug, Serialize, specta::Type)]
pub struct AuditExportDto {
    /// RFC-4180 CSV artifact (UTF-8 BOM + header + rows, newest first).
    pub csv: String,
    /// Number of rows exported.
    pub row_count: u64,
    /// ISO-8601 generation timestamp.
    pub generated_at: String,
    /// User who requested the export.
    pub requested_by: String,
}

impl AuditExportDto {
    /// Assemble an export result, stamping the generation instant in
    /// the fixed-width UTC millis form every audit timestamp carries.
    /// The bridge door builds this only after the handoff row is
    /// persisted, so the stamp never predates the auditable write.
    pub fn new(csv: String, row_count: usize, requested_by: String) -> Self {
        Self {
            csv,
            row_count: row_count as u64,
            generated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            requested_by,
        }
    }
}

/// The `details` JSON the full-log export records on its handoff row:
/// the filter scope and row count, so the handoff itself is auditable.
/// Built with `json!` like [`security_export_details`], so the two
/// handoff rows share one construction and neither carries an
/// infallible-serialisation fallback that could silently record a null
/// filter the operator never asked for.
pub fn audit_export_details(
    outcome: &Option<String>,
    query: &Option<String>,
    row_count: usize,
) -> String {
    serde_json::json!({
        "outcome": outcome,
        "query": query,
        "row_count": row_count,
    })
    .to_string()
}

/// The `details` JSON the security-event export records on its
/// handoff row: the security action scope, the exact-actor and
/// day-range filters as requested, and the row count.
pub fn security_export_details(
    actor: &Option<String>,
    date_from: &Option<String>,
    date_to: &Option<String>,
    row_count: usize,
) -> String {
    serde_json::json!({
        "actions": "security",
        "actor": actor,
        "date_from": date_from,
        "date_to": date_to,
        "row_count": row_count,
    })
    .to_string()
}

/// The `system.export` audit entry both export doors persist to the
/// session store's audit log, so the general audit page records who
/// exported what. It is deliberately NOT in
/// [`crate::audit_security::SECURITY_ACTIONS`], so it never re-enters
/// the security export.
pub fn system_export_entry(user_id: String, details: String) -> AuditEntry {
    AuditEntry::new(
        user_id,
        "system.export",
        Some("audit"),
        None::<String>,
        Some(details),
        "success",
    )
}

/// Whether a spreadsheet would evaluate this cell as a formula.
///
/// Spreadsheets trim leading whitespace/control characters before the
/// formula check, so ` =2+5` and a TAB-prefixed `@SUM(A1)` evaluate
/// exactly like `=2+5` — the trigger scan skips that padding. A cell
/// whose first character is itself a control character is also
/// neutralised (the long-standing TAB/CR rule the CLI/export writers
/// apply), so every Rust CSV surface agrees about a cell.
fn csv_cell_is_formula(field: &str) -> bool {
    if field.chars().next().is_some_and(char::is_control) {
        return true;
    }
    matches!(
        field
            .trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
            .chars()
            .next(),
        Some('=' | '+' | '-' | '@' | '|' | '%')
    )
}

/// Build an RFC-4180 CSV row from the given fields (quotes embedded quotes).
///
/// Formula cells (leading `=`, `+`, `-`, `@`, `|` or `%`) get a leading `'` inside
/// the quotes, before any padding, so the spreadsheet treats the cell
/// as text instead of evaluating attacker-controlled audit details.
pub fn csv_row(fields: &[&str]) -> String {
    let escaped: Vec<String> = fields
        .iter()
        .map(|f| {
            let prefix = if csv_cell_is_formula(f) { "'" } else { "" };
            format!("\"{prefix}{}\"", f.replace('"', "\"\""))
        })
        .collect();
    escaped.join(",")
}

/// Build the full AUD-09 export CSV (BOM + header + newest-first rows)
/// from audit entries. Shared by the full-log export and the
/// security-event export so the columns, BOM and RFC-4180 quoting can
/// never drift apart.
pub fn audit_csv(entries: &[AuditEntry]) -> String {
    let mut csv = String::with_capacity(entries.len() * 160 + 256);
    csv.push('\u{FEFF}'); // UTF-8 BOM for spreadsheet compatibility
    csv.push_str("id,created_at,user_id,action,target_type,target_id,outcome,details\n");
    for e in entries {
        csv.push_str(&csv_row(&[
            &e.id,
            &e.created_at,
            &e.user_id,
            &e.action,
            e.target_type.as_deref().unwrap_or(""),
            e.target_id.as_deref().unwrap_or(""),
            &e.outcome,
            &e.details,
        ]));
        csv.push('\n');
    }
    csv
}
/// Arguments for the security-event CSV export (owner ruling D61-7, D84).
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportSecurityEventsArgs {
    /// Optional EXACT actor filter: a staff `user_id`, or `"system"` for
    /// the unknown-account security failures (D84 ruling 2 — no fuzzy
    /// matching; usernames quoted inside `details` are not an actor).
    pub actor: Option<String>,
    /// Inclusive range start, `"YYYY-MM-DD"` — normalized at this layer
    /// into a fixed-width ISO lower bound before the core read.
    pub date_from: Option<String>,
    /// Exclusive range end, `"YYYY-MM-DD"` — normalized to midnight of
    /// the FOLLOWING day so the whole end day is included (D84 ruling 3).
    pub date_to: Option<String>,
}

/// Normalize a `"YYYY-MM-DD"` day into the fixed-width ISO instant the
/// core audit WHERE builder compares against. `end_of_day` produces the
/// EXCLUSIVE upper bound: midnight of the following day. The comparison
/// stays a plain fixed-width string compare inside SQLite (D84 ruling 3).
pub fn normalize_day_bound(day: &str, end_of_day: bool) -> Result<String, AuditInputError> {
    let parsed = chrono::NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d").map_err(|_| {
        AuditInputError::Invalid(format!("invalid date filter {day:?}: expected YYYY-MM-DD"))
    })?;
    normalize_parsed_day_bound(day, parsed, end_of_day)
}

/// [`normalize_day_bound`] over an already-parsed day. Split out
/// because the parser cannot produce every day the guard must
/// refuse: the last representable day has no successor, and no
/// spelling of it survives `%Y-%m-%d`, so without this seam the
/// successor refusal would be dead code wearing a guard's clothes.
pub fn normalize_parsed_day_bound(
    day: &str,
    parsed: chrono::NaiveDate,
    end_of_day: bool,
) -> Result<String, AuditInputError> {
    // The bound is compared as a fixed-width string, so a year outside
    // 0000..=9999 — or an end bound rolling into a five-digit year, which
    // sorts before every four-digit timestamp — must refuse rather than
    // silently invert the range. Chrono only parses such years in signed
    // form ("+10000-01-01", "-0001-01-01"), so the guard is what refuses
    // them, not the parser. The successor is computed before the guard:
    // guarding first made the `succ_opt` refusal unreachable (a parsed
    // year inside the range always has a successor), while the
    // last representable day has none and must refuse here rather
    // than panic or wrap. Both years are then checked
    // together: the parsed day itself (a negative day whose successor
    // rolls into year 0000 is still out of range) and the bound.
    use chrono::Datelike;
    let bound = if end_of_day {
        parsed
            .succ_opt()
            .ok_or_else(|| AuditInputError::Invalid(format!("date out of range: {day:?}")))?
    } else {
        parsed
    };
    if !(0..=9999).contains(&parsed.year()) || bound.year() > 9999 {
        return Err(AuditInputError::Invalid(format!(
            "date out of range: {day:?}"
        )));
    }
    Ok(format!("{}T00:00:00.000Z", bound.format("%Y-%m-%d")))
}

/// The security-export filters after normalization: the exact actor
/// and the fixed-width ISO day bounds the core read compares against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityExportFilters {
    /// Exact `user_id` actor filter, or `None` for every actor.
    pub actor: Option<String>,
    /// Inclusive lower bound (midnight of `date_from`), if requested.
    pub created_after: Option<String>,
    /// Exclusive upper bound (midnight after `date_to`), if requested.
    pub created_before: Option<String>,
}

/// Normalize the security-export arguments into the filters the core
/// read takes (owner ruling D61-7 / D84). Day bounds normalize first,
/// `date_from` before `date_to`, so a doubly-invalid range refuses on
/// the start day exactly as the door always has: `date_from` is the
/// inclusive midnight, `date_to` the EXCLUSIVE midnight of the
/// following day, so the whole end day is included (ruling 3). The
/// actor is EXACT (ruling 2): `"system"` resolves through the
/// [`crate::audit_security::SYSTEM_ACTOR`] constant — currently the
/// same string, but the mapping is the contract, not the coincidence —
/// and any other actor passes through verbatim, never fuzzy-matched.
pub fn normalize_security_export_filters(
    args: &ExportSecurityEventsArgs,
) -> Result<SecurityExportFilters, AuditInputError> {
    let created_after = match args.date_from.as_deref() {
        Some(day) => Some(normalize_day_bound(day, false)?),
        None => None,
    };
    let created_before = match args.date_to.as_deref() {
        Some(day) => Some(normalize_day_bound(day, true)?),
        None => None,
    };
    let actor = match args.actor.as_deref() {
        Some(actor) if actor == crate::audit_security::SYSTEM_ACTOR => {
            Some(crate::audit_security::SYSTEM_ACTOR.to_string())
        }
        other => other.map(str::to_string),
    };
    Ok(SecurityExportFilters {
        actor,
        created_after,
        created_before,
    })
}

/// The Premium+ audit-tier denial message naming the caller's current
/// tier. The bridge door owns the tier decision itself (it reads the
/// entitlement model and maps this onto
/// `BridgeError::PermissionDenied`); only the message construction —
/// the exact wire text — lives here.
pub fn audit_tier_denial(tier_name: &str) -> String {
    format!("audit log requires the Premium plan or above (current tier: {tier_name})")
}

#[cfg(test)]
#[path = "audit_dto_tests.rs"]
mod tests;
