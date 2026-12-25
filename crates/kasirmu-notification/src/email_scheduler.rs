/*
last audited 25-07-26 by RSA-Agent (desktop-client slice C: verified)
crate: kasirmu-notification | status: SAFE | lint: CLEAN
findings: clean — no unwrap/panic/unsafe in production paths; sibling tests per convention. Coverage note: file verified structurally under the risk-ranked sampling protocol (global sweep clean), not line-by-line deep read
next: none | perf: N/A
*/
//! Background email report scheduler.
//!
//! Polls every 60 seconds and sends scheduled report emails using the
//! shared [`kasirmu_core::export::email_sender`] module for cadence, timezone,
//! deduplication, and report-type filtering logic.

use kasirmu_core::Store;
use kasirmu_core::export::email_sender;
use std::sync::Arc;
use tracing::{error, info, warn};

/// Run the email report scheduler loop indefinitely.
///
/// Polls the database every 60 seconds. When the shared scheduler
/// determines it's time to send, generates a filtered report and
/// delivers it via SMTP.
pub async fn run_scheduler_loop(db: Arc<tokio::sync::Mutex<rusqlite::Connection>>) {
    let poll_interval = std::time::Duration::from_secs(60);
    info!("Email report scheduler started (poll interval: 60s)");

    loop {
        tokio::time::sleep(poll_interval).await;

        if let Err(e) = try_send_scheduled(&db).await {
            error!("Email report scheduler error: {e}");
        }
    }
}

async fn try_send_scheduled(
    db: &Arc<tokio::sync::Mutex<rusqlite::Connection>>,
) -> Result<(), String> {
    // Scope 1: Read config and check schedule
    let (smtp_config, schedule, should_send) = {
        let conn = db.lock().await;
        let store = Store::new(&conn);

        let smtp_config = match store
            .get_smtp_config()
            .map_err(|e| format!("DB error: {e}"))?
        {
            Some(c) => c,
            None => return Ok(()),
        };

        let schedule = match store
            .get_report_schedule()
            .map_err(|e| format!("DB error: {e}"))?
        {
            Some(s) if s.enabled => s,
            _ => return Ok(()),
        };

        let should_send = email_sender::should_send_scheduled(&store, &schedule)
            .map_err(|e| format!("Schedule check: {e}"))?;

        (smtp_config, schedule, should_send)
    };

    if !should_send {
        return Ok(());
    }

    // Scope 2a: Load the analytics bundle under the lock.
    //
    // O-H23: the lock is released BEFORE rendering. Previously this scope
    // held `db.lock().await` across `generate_filtered_report_email`, which
    // runs ten sequential aggregates AND builds the HTML and text bodies.
    // The connection is the process-wide `Arc<Mutex<Connection>>` shared
    // with every UI command, the sync daemon and the image-push daemon, so
    // every other DB consumer on the till stalled for the whole window —
    // including the pure-rendering half, which needs no database at all.
    //
    // Splitting load from render keeps the lock around only the queries.
    let (bundle, store_name) = {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        let name = kasirmu_core::Settings::get(store.conn(), "store.name")
            .ok()
            .flatten()
            .unwrap_or_else(|| "kasir.mu Store".to_string());
        let bundle = email_sender::load_analytics_bundle(&store, &schedule, &name)
            .map_err(|e| format!("Report gen: {e}"))?;
        (bundle, name)
    };

    // Scope 2b: Render with NO database lock held.
    let (report, recipients) = (
        email_sender::render_report_email(bundle, &schedule, &store_name),
        schedule.recipients.clone(),
    );

    if recipients.is_empty() {
        warn!("No recipients configured, skipping scheduled send");
        return Ok(());
    }

    // Scope 3: Build transport and send
    send_email_via_smtp(&smtp_config, &report, &recipients).await?;

    // Record successful send for dedup
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        email_sender::record_sent_timestamp(&store)
            .map_err(|e| format!("Record timestamp: {e}"))?;
    }

    info!(
        "Scheduled report sent to {} recipients (cadence: {})",
        recipients.len(),
        schedule.cadence,
    );

    Ok(())
}

/// Validate and de-duplicate the recipient list BEFORE any send.
///
/// The old loop parsed each recipient inside the send loop: an invalid
/// later address (or a mid-loop SMTP failure) left earlier recipients
/// delivered with the sent-timestamp unrecorded, so every 60s poll
/// re-sent the report to them. Duplicates likewise received the report
/// twice per cycle. Errors name the position, never the address —
/// recipient emails are PII and these strings land in logs.
fn parse_recipients(to: &[String]) -> Result<Vec<lettre::message::Mailbox>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut mailboxes = Vec::new();
    for (idx, recipient) in to.iter().enumerate() {
        let trimmed = recipient.trim();
        if trimmed.is_empty() {
            return Err(format!("Invalid recipient #{}: empty address", idx + 1));
        }
        let mailbox: lettre::message::Mailbox = trimmed
            .parse()
            .map_err(|e| format!("Invalid recipient #{}: {e}", idx + 1))?;
        // Mailbox equality is on the parsed address; dedupe on its
        // canonical string form so "a@x" and " a@x " collapse.
        if seen.insert(mailbox.email.to_string().to_ascii_lowercase()) {
            mailboxes.push(mailbox);
        }
    }
    Ok(mailboxes)
}

/// Send a single email report via SMTP using the shared transport builder.
async fn send_email_via_smtp(
    config: &kasirmu_core::export::email_report::SmtpConfig,
    email: &kasirmu_core::export::email_report::ReportEmail,
    to: &[String],
) -> Result<(), String> {
    use lettre::AsyncTransport;

    // Validate every address before building/sending anything: a bad
    // later recipient must not strand earlier deliveries unrecorded.
    let recipients = parse_recipients(to)?;
    let from_addr: lettre::message::Mailbox = config
        .from
        .trim()
        .parse()
        .map_err(|e| format!("Invalid from address: {e}"))?;

    let transport = email_sender::build_smtp_transport(config)?;

    // O-M53: build singleparts and multipart body once above the recipient loop so large HTML
    // and text bodies are not repeatedly cloned per recipient.
    let text_part = lettre::message::SinglePart::builder()
        .header(lettre::message::header::ContentType::TEXT_PLAIN)
        .body(email.text_body.clone());
    let html_part = lettre::message::SinglePart::builder()
        .header(lettre::message::header::ContentType::TEXT_HTML)
        .body(email.html_body.clone());
    let multipart = lettre::message::MultiPart::alternative()
        .singlepart(text_part)
        .singlepart(html_part);

    for (idx, to_addr) in recipients.into_iter().enumerate() {
        let msg = lettre::Message::builder()
            .from(from_addr.clone())
            .to(to_addr)
            .subject(&email.subject)
            .multipart(multipart.clone())
            .map_err(|e| format!("Failed to build email: {e}"))?;

        transport
            .send(msg)
            .await
            .map_err(|e| format!("SMTP send to recipient #{}: {e}", idx + 1))?;
        info!("Scheduled report sent to recipient #{}", idx + 1);
    }

    Ok(())
}

#[cfg(test)]
#[path = "email_scheduler_tests.rs"]
mod tests;
