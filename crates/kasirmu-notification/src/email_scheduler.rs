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
    scheduler_loop(db, |db| async move { poll_once(&db).await }).await;
}

/// The scheduler loop over an injectable poll, so tests can drive a
/// failing poll through the real loop instead of only calling
/// `poll_once` directly. Production passes `poll_once` itself.
async fn scheduler_loop<Poll, Fut>(
    db: Arc<tokio::sync::Mutex<rusqlite::Connection>>,
    mut poll: Poll,
) where
    Poll: FnMut(Arc<tokio::sync::Mutex<rusqlite::Connection>>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let poll_interval = std::time::Duration::from_secs(60);
    info!("Email report scheduler started (poll interval: 60s)");

    loop {
        tokio::time::sleep(poll_interval).await;
        // Isolate each poll in its own task: `poll_once` swallows
        // `Err`, but a panic inside a poll (a render/transport
        // unwrap on poisoned report data) would otherwise unwind
        // out of this loop and kill the scheduler for the rest of
        // the process lifetime — the daemon watchdog reports a dead
        // loop, it does not restart one. The next poll retries, and
        // the per-recipient delivery ledger makes that retry send
        // only to recipients still missing the report.
        if let Err(e) = tokio::spawn(poll(db.clone())).await {
            error!("Email report scheduler poll panicked, continuing: {e}");
        }
    }
}

/// One scheduler poll: attempt the scheduled send, logging and
/// swallowing any error so a failed poll never kills the loop — the
/// next poll retries, and the delivery ledger makes that retry send
/// only to recipients still missing the report.
async fn poll_once(db: &Arc<tokio::sync::Mutex<rusqlite::Connection>>) {
    if let Err(e) = try_send_scheduled(db).await {
        error!("Email report scheduler error: {e}");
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

    // Validate/dedupe recipients and drop those already delivered for
    // this period BEFORE loading or rendering anything. A previous poll
    // may have delivered some recipients and then failed (partial SMTP
    // failure, or the final timestamp record): the sent-timestamp alone
    // cannot express that, so the per-recipient ledger decides who
    // still needs the report.
    let recipients = parse_recipients(&schedule.recipients)?;
    if recipients.is_empty() {
        warn!("No recipients configured, skipping scheduled send");
        return Ok(());
    }
    let period = email_sender::delivery_period(&schedule);
    let undelivered = {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        // Housekeeping only: a prune failure must not block the report.
        if let Err(e) = email_sender::prune_stale_deliveries(&store, &period) {
            warn!("Failed to prune stale delivery ledger rows: {e}");
        }
        filter_undelivered(&store, &period, recipients)?
    };
    if undelivered.is_empty() {
        // Everyone already has this period's report; only the final
        // timestamp record was lost. Close the period without SMTP.
        let conn = db.lock().await;
        let store = Store::new(&conn);
        email_sender::record_sent_timestamp(&store)
            .map_err(|e| format!("Record timestamp: {e}"))?;
        info!(
            "Scheduled report already delivered to all recipients for period {period}; \
             recorded sent-timestamp"
        );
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
    let report = email_sender::render_report_email(bundle, &schedule, &store_name);

    // Scope 3: Send to the undelivered remainder only, recording each
    // delivery in the ledger immediately after its send succeeds and
    // before the next recipient is attempted. A failure part-way
    // returns Err with the delivered recipients already recorded, so
    // the next poll sends only to those still missing the report.
    let db_record = db.clone();
    let period_record = period.clone();
    let sent = send_email_via_smtp(&smtp_config, &report, undelivered, move |email| {
        let db = db_record.clone();
        let period = period_record.clone();
        async move {
            let conn = db.lock().await;
            let store = Store::new(&conn);
            email_sender::record_recipient_delivered(&store, &period, &email)
                .map_err(|e| e.to_string())
        }
    })
    .await?;

    // Every recipient for the period is now delivered (this poll's
    // remainder plus any the ledger already held): close the period.
    // If this record fails, the next poll finds an empty remainder
    // above and records it then, without re-sending to anyone.
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        email_sender::record_sent_timestamp(&store)
            .map_err(|e| format!("Record timestamp: {e}"))?;
    }

    info!(
        "Scheduled report sent to {sent} recipients (cadence: {}, period: {period})",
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

/// Drop recipients the delivery ledger already covers for `period`.
///
/// A ledger lookup failure is an error, never "undelivered": guessing
/// would re-send the report to people who already have it.
fn filter_undelivered(
    store: &Store<'_>,
    period: &str,
    recipients: Vec<lettre::message::Mailbox>,
) -> Result<Vec<lettre::message::Mailbox>, String> {
    let mut undelivered = Vec::new();
    for mailbox in recipients {
        // `Mailbox.email` is a lettre `Address`; the ledger is keyed by its
        // rendered form, so render it once per recipient and borrow that.
        let address = mailbox.email.to_string();
        let delivered = email_sender::recipient_delivered(store, period, &address)
            .map_err(|e| format!("Delivery ledger lookup: {e}"))?;
        if !delivered {
            undelivered.push(mailbox);
        }
    }
    Ok(undelivered)
}

/// Send to each recipient in turn, recording every delivery before the
/// next recipient is attempted.
///
/// This ordering is the dedup guarantee: record-after-send, per
/// recipient, immediately. A send failure does NOT abort the list:
/// it is per-recipient (a dead mailbox, a typo'd domain), and
/// aborting starved every later recipient on every poll, period
/// after period, for as long as the bad address stayed configured.
/// The first send failure is remembered and returned after the list
/// is exhausted, so the period stays open and the next poll retries
/// only the recipients with no ledger row. A record failure DOES
/// abort, because continuing would deliver reports the ledger
/// cannot prove were delivered. (A crash between SMTP accept and
/// the record can still duplicate that one recipient — at-least-once,
/// documented on the ledger in `kasirmu_core::export::email_sender`.)
///
/// Errors name the recipient position, never the address (PII).
async fn deliver_recipients<Send, SendFut, Record, RecordFut>(
    recipients: Vec<lettre::message::Mailbox>,
    mut send_one: Send,
    mut record_one: Record,
) -> Result<usize, String>
where
    Send: FnMut(lettre::message::Mailbox) -> SendFut,
    SendFut: std::future::Future<Output = Result<(), String>>,
    Record: FnMut(String) -> RecordFut,
    RecordFut: std::future::Future<Output = Result<(), String>>,
{
    let mut sent = 0;
    let mut first_send_error: Option<String> = None;
    for (idx, mailbox) in recipients.into_iter().enumerate() {
        let email = mailbox.email.to_string();
        if let Err(e) = send_one(mailbox).await {
            // Per-recipient failure: remember the first and keep going
            // so one permanently rejected address cannot starve the
            // rest of the list (see the doc comment above).
            first_send_error
                .get_or_insert_with(|| format!("SMTP send to recipient #{}: {e}", idx + 1));
            continue;
        }
        record_one(email)
            .await
            .map_err(|e| format!("Record delivery for recipient #{}: {e}", idx + 1))?;
        sent += 1;
        info!("Scheduled report sent to recipient #{}", idx + 1);
    }
    match first_send_error {
        Some(e) => Err(e),
        None => Ok(sent),
    }
}

/// Send a single email report via SMTP using the shared transport builder.
///
/// `recipients` must already be validated ([`parse_recipients`]) and
/// ledger-filtered ([`filter_undelivered`]); `on_delivered` records
/// each delivery and runs before the next recipient is attempted.
async fn send_email_via_smtp<Record, RecordFut>(
    config: &kasirmu_core::export::email_report::SmtpConfig,
    email: &kasirmu_core::export::email_report::ReportEmail,
    recipients: Vec<lettre::message::Mailbox>,
    on_delivered: Record,
) -> Result<usize, String>
where
    Record: FnMut(String) -> RecordFut,
    RecordFut: std::future::Future<Output = Result<(), String>>,
{
    use lettre::AsyncTransport;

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
    let subject = email.subject.clone();

    deliver_recipients(
        recipients,
        move |to_addr| {
            let transport = transport.clone();
            let from_addr = from_addr.clone();
            let multipart = multipart.clone();
            let subject = subject.clone();
            async move {
                let msg = lettre::Message::builder()
                    .from(from_addr)
                    .to(to_addr)
                    .subject(subject)
                    .multipart(multipart)
                    .map_err(|e| format!("Failed to build email: {e}"))?;
                transport.send(msg).await.map_err(|e| e.to_string())?;
                Ok(())
            }
        },
        on_delivered,
    )
    .await
}

#[cfg(test)]
#[path = "email_scheduler_tests.rs"]
mod tests;
