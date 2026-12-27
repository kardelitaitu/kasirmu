//! Email command bodies (SMTP settings and test-report sending).
//!
//! Wave F: extracted byte-for-byte from
//! `apps/desktop-tauri/src/commands/email.rs`. Only the mechanical
//! `state.*` → `ctx.*` receiver swaps and `AppError::` → `BridgeError::`
//! renames were applied; lock scopes and message building are unchanged.
//! One later deviation: `send_test_report` parses every recipient
//! before the first send and names recipients by position in errors,
//! never by address (recipient PII must not land in logs/errors —
//! the f43aacc9d policy).
//!
//! Gate-hazard note: `get_report_schedule_scoped` gates with
//! REPORTS_SCHEDULE BEFORE delegating to the GATE-FREE unscoped
//! `get_report_schedule`; they stay two distinct entry points so the
//! unscoped command never acquires a gate and the scoped one never loses
//! its own.

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Parse every recipient BEFORE any send, naming failures by
/// position only — recipient addresses are PII and must not land in
/// errors or logs (the f43aacc9d policy, mirroring the cloud
/// `send_email_with_transport` and notification `parse_recipients`).
/// The old loop parsed inside the send loop, so an invalid later
/// address stranded earlier deliveries and echoed the address.
fn parse_recipients(to: &[String]) -> Result<Vec<lettre::message::Mailbox>, BridgeError> {
    let mut mailboxes = Vec::with_capacity(to.len());
    for (idx, recipient) in to.iter().enumerate() {
        let trimmed = recipient.trim();
        if trimmed.is_empty() {
            return Err(BridgeError::Internal(format!(
                "Invalid recipient #{}: empty address",
                idx + 1
            )));
        }
        mailboxes.push(
            trimmed.parse::<lettre::message::Mailbox>().map_err(|e| {
                BridgeError::Internal(format!("Invalid recipient #{}: {e}", idx + 1))
            })?,
        );
    }
    Ok(mailboxes)
}

/// Send a test report email using the currently configured SMTP
/// settings and report schedule.
///
/// Uses [`kasirmu_core::export::email_sender::generate_filtered_report_email`]
/// so that the user's report_type checkbox selections are respected.
///
/// # Returns
///
/// A success message string on completion, or an error on
/// failure (invalid config, SMTP connection refused, etc.).
pub async fn send_test_report(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<String, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let db = ctx.db.clone();

    let (smtp_config, recipients, report_email) = {
        let conn = db.lock().await;
        let store = kasirmu_core::Store::new(&conn);

        let smtp_config = store
            .get_smtp_config()
            .map_err(|e| BridgeError::Internal(format!("Failed to load SMTP config: {e}")))?
            .ok_or_else(|| {
                BridgeError::Internal(
                    "SMTP not configured. Please save SMTP settings first.".into(),
                )
            })?;

        let schedule = store
            .get_report_schedule()
            .map_err(|e| BridgeError::Internal(format!("Failed to load report schedule: {e}")))?
            .unwrap_or_default();

        let recipients = if schedule.recipients.is_empty() {
            vec![smtp_config.from.clone()]
        } else {
            schedule.recipients.clone()
        };

        let store_name = kasirmu_core::Settings::get(store.conn(), "store.name")
            .ok()
            .flatten()
            .unwrap_or_else(|| "kasir.mu Store".to_string());

        // Generate filtered report email (respects report_types checkboxes)
        let report_email = kasirmu_core::export::email_sender::generate_filtered_report_email(
            &store,
            &schedule,
            &store_name,
        )
        .map_err(|e| BridgeError::Internal(format!("Failed to generate report: {e}")))?;

        (smtp_config, recipients, report_email)
    };

    let transport = kasirmu_core::export::email_sender::build_smtp_transport(&smtp_config)
        .map_err(|e| BridgeError::Internal(format!("SMTP transport failed: {e}")))?;

    // Parse the sender and EVERY recipient before the first send, so
    // an invalid later address cannot strand earlier deliveries.
    // Errors name recipients by position, never by address (PII).
    let from: lettre::message::Mailbox = smtp_config
        .from
        .trim()
        .parse()
        .map_err(|e| BridgeError::Internal(format!("Invalid from address: {e}")))?;
    let mailboxes = parse_recipients(&recipients)?;

    // Build the multipart body once above the recipient loop so large
    // HTML/text bodies are not re-cloned per recipient.
    let multipart = lettre::message::MultiPart::alternative()
        .singlepart(
            lettre::message::SinglePart::builder()
                .header(lettre::message::header::ContentType::TEXT_PLAIN)
                .body(report_email.text_body.clone()),
        )
        .singlepart(
            lettre::message::SinglePart::builder()
                .header(lettre::message::header::ContentType::TEXT_HTML)
                .body(report_email.html_body.clone()),
        );

    // Build EVERY message before the first send, mirroring the
    // parse-every-recipient rule above: a build refusal on a later
    // recipient must not strand earlier deliveries.
    let builders: Vec<lettre::message::MessageBuilder> = mailboxes
        .into_iter()
        .map(|mailbox| {
            lettre::Message::builder()
                .from(from.clone())
                .to(mailbox)
                .subject(&report_email.subject)
        })
        .collect();
    let messages = report_messages(builders, multipart)?;

    let total = messages.len();
    for (idx, msg) in messages.into_iter().enumerate() {
        use lettre::AsyncTransport;

        transport.send(msg).await.map_err(|e| {
            BridgeError::Internal(format!("SMTP send to recipient #{}: {e}", idx + 1))
        })?;
    }

    Ok(format!("Test report sent to {total} recipient(s)"))
}

/// Finish a report message from its builder, naming a lettre build
/// refusal as an internal fault. The production builder always sets
/// from/to/subject, so lettre's missing-originator/recipient refusals
/// cannot fire on that path; the seam keeps the error mapping pinned
/// by test instead of dead. Private: header construction stays in
/// [`send_test_report`], no caller can inject headers through here.
fn finish_report_message(
    builder: lettre::message::MessageBuilder,
    multipart: lettre::message::MultiPart,
) -> Result<lettre::Message, BridgeError> {
    builder
        .multipart(multipart)
        .map_err(|e| BridgeError::Internal(format!("Failed to build email: {e}")))
}

/// Finish every report message before any is sent: one incomplete
/// builder refuses the whole batch, so no recipient is delivered
/// to ahead of a later build fault. The production builders always
/// set from/to/subject, so lettre cannot refuse them today; taking
/// the builders as input keeps that refusal — and the
/// all-or-nothing order — pinned by test instead of dead in the
/// send loop. Private, like [`finish_report_message`]: header
/// construction stays in [`send_test_report`].
fn report_messages(
    builders: Vec<lettre::message::MessageBuilder>,
    multipart: lettre::message::MultiPart,
) -> Result<Vec<lettre::Message>, BridgeError> {
    builders
        .into_iter()
        .map(|builder| finish_report_message(builder, multipart.clone()))
        .collect()
}

/// Get the current report schedule configuration.
///
/// Returns the saved [`ReportScheduleConfig`](kasirmu_core::export::ReportScheduleConfig) or a default if none
/// has been persisted yet.
///
/// GATE-FREE by design (see module doc): the unscoped IPC surface performs
/// no session resolution and no permission check — do not add one here.
pub async fn get_report_schedule(
    ctx: &BridgeCtx<'_>,
) -> Result<kasirmu_core::export::ReportScheduleConfig, BridgeError> {
    let conn = ctx.lock_global().await;
    let store = kasirmu_core::Store::new(&conn);
    store
        .get_report_schedule()
        .map_err(|e| BridgeError::Internal(format!("Failed to load report schedule: {e}")))
        .map(|opt| opt.unwrap_or_default())
}

/// Save the report schedule configuration.
pub async fn save_report_schedule(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    config: kasirmu_core::export::ReportScheduleConfig,
) -> Result<(), BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::SETTINGS_EDIT)
        .await?;
    let conn = ctx.lock_global().await;
    let store = kasirmu_core::Store::new(&conn);
    store
        .save_report_schedule(&config)
        .map_err(|e| BridgeError::Internal(format!("Failed to save report schedule: {e}")))
}

/// Session-scoped variant of [`get_report_schedule`].
///
/// Gates with REPORTS_SCHEDULE BEFORE delegating to the gate-free unscoped
/// fn; the delegation order mirrors the original command-calls-command
/// shape exactly.
pub async fn get_report_schedule_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<kasirmu_core::export::ReportScheduleConfig, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, kasirmu_core::permissions::REPORTS_SCHEDULE)
        .await?;
    get_report_schedule(ctx).await
}

#[cfg(test)]
#[path = "email_tests.rs"]
mod email_tests;
