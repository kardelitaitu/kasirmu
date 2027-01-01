/*
last audited 25-07-26 by RSA-Agent (kasirmu-notification slice A: verified)
crate: kasirmu-notification | status: SAFE | lint: CLEAN
findings: clean — mock unwraps are test-support locks only
next: none | perf: N/A
*/
//! WhatsApp notification event handlers.
//!
//! These handlers subscribe to the kernel event bus and fire-and-forget
//! WhatsApp messages via a [`NotificationClient`] when business events occur.
//!
//! Each handler spawns a `tokio` task for the actual send so that the
//! synchronous event bus is never blocked on network I/O. Failures are
//! logged via `tracing` — they never propagate back to the publisher.
//!
//! # Wiring
//!
//! ```ignore
//! use kasirmu_notification::handlers::*;
//! use kasirmu_notification::mock::MockNotificationClient;
//! use std::sync::Arc;
//!
//! let client = Arc::new(MockNotificationClient::new());
//! bus.subscribe::<SaleCompleted>(
//!     "sale.completed",
//!     Box::new(OrderConfirmationHandler::new(client.clone(), None)),
//! );
//! bus.subscribe::<StockAdjusted>(
//!     "stock.adjusted",
//!     Box::new(StockLowAlertHandler::new(client.clone(), 5, "+6281234567890")),
//! );
//! bus.subscribe::<SaleCompleted>(
//!     "sale.completed",
//!     Box::new(PaymentReceiptHandler::new(client, "+6281234567890")),
//! );
//! ```

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use foundation::contracts::{EventHandler, HandlerType, ModuleResult};
use kasirmu_core::events::{SaleCompleted, StockAdjusted};
use tokio::sync::Semaphore;
use tracing::{error, info, warn};

use crate::{NotificationClient, NotificationError, NotificationStatus, TemplateParameter};

/// Maximum concurrent notification tasks across all event handlers (O-M61).
pub const MAX_CONCURRENT_NOTIFICATIONS: usize = 16;
/// Maximum number of retries when rate-limited.
pub const MAX_RATE_LIMIT_RETRIES: usize = 3;
/// Maximum delay in seconds for rate-limit backoff.
pub const MAX_RETRY_DELAY_SECS: u64 = 60;
/// Minimum delay in seconds for rate-limit backoff: `Retry-After: 0`
/// (or a past HTTP-date) must not become an immediate retry against a
/// provider that just rate-limited us.
pub const MIN_RETRY_DELAY_SECS: u64 = 1;
/// Maximum spawned notification tasks (running + waiting). Overflow
/// is dropped and logged instead of queueing unbounded tasks behind
/// the concurrency semaphore during an event burst.
pub const MAX_QUEUED_NOTIFICATIONS: usize = 64;

/// Concurrency + spawn-queue bounds for notification sends.
///
/// Production handlers all share the one [`NotificationLimiter::global`]
/// limiter, so the caps hold across handlers. Tests construct a fresh
/// limiter per handler instead: the caps used to be process-global
/// statics, so under a plain `cargo test` (one process, parallel
/// threads) the queue-filling and permit-holding tests dropped or
/// starved unrelated handler sends in the same binary — green under
/// nextest's process-per-test, red under cargo/llvm-cov.
#[derive(Debug)]
pub(crate) struct NotificationLimiter {
    semaphore: Semaphore,
    queued: AtomicUsize,
    max_queued: usize,
}

impl NotificationLimiter {
    fn new(max_concurrent: usize, max_queued: usize) -> Arc<Self> {
        Arc::new(Self {
            semaphore: Semaphore::new(max_concurrent),
            queued: AtomicUsize::new(0),
            max_queued,
        })
    }

    /// The one limiter every production handler shares.
    fn global() -> Arc<Self> {
        static GLOBAL: OnceLock<Arc<NotificationLimiter>> = OnceLock::new();
        Arc::clone(GLOBAL.get_or_init(|| {
            NotificationLimiter::new(MAX_CONCURRENT_NOTIFICATIONS, MAX_QUEUED_NOTIFICATIONS)
        }))
    }

    /// Reserve one queue slot; `false` when the queue is full.
    /// Explicit CAS loop: `fetch_update` is deprecated on the CI
    /// toolchain and its replacement `try_update` postdates the
    /// workspace MSRV.
    fn try_reserve(&self) -> bool {
        let mut queued = self.queued.load(Ordering::SeqCst);
        loop {
            if queued >= self.max_queued {
                return false;
            }
            match self.queued.compare_exchange_weak(
                queued,
                queued + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return true,
                Err(actual) => queued = actual,
            }
        }
    }

    #[cfg(test)]
    fn queued_count(&self) -> usize {
        self.queued.load(Ordering::SeqCst)
    }
}

/// How many recent event fingerprints each handler remembers.
pub const DEDUPE_CAPACITY: usize = 256;
/// How long a fingerprint suppresses redelivery. Long enough to absorb
/// at-least-once bus redelivery, short enough that a genuinely repeated
/// identical stock adjustment later in the day still alerts.
pub const DEDUPE_WINDOW: Duration = Duration::from_secs(600);

/// Bounded FIFO fingerprint set: duplicate event delivery must not
/// duplicate the WhatsApp message. Sale events key on `sale_id` plus
/// the rendered content; `StockAdjusted` carries no event id, so it
/// keys on its full content. Per-handler, so the order-confirmation
/// and payment-receipt handlers on the same sale both still send.
#[derive(Debug, Default)]
struct EventDedupe {
    state: Mutex<DedupeState>,
}

#[derive(Debug, Default)]
struct DedupeState {
    seen: VecDeque<(String, Instant, u64)>,
    next_claim: u64,
}

impl EventDedupe {
    /// Claim `key`; `None` means this handler already claimed it
    /// inside the window and the delivery is a duplicate. The
    /// returned token identifies this claim for [`Self::release`].
    fn claim(&self, key: &str) -> Option<u64> {
        self.claim_at(key, Instant::now())
    }

    fn claim_at(&self, key: &str, now: Instant) -> Option<u64> {
        // INVARIANT: lock poison is a bug in this crate, not input.
        let mut state = self.state.lock().unwrap();
        state
            .seen
            .retain(|(_, at, _)| now.duration_since(*at) < DEDUPE_WINDOW);
        if state.seen.iter().any(|(k, _, _)| k == key) {
            return None;
        }
        state.next_claim += 1;
        let claim = state.next_claim;
        state.seen.push_back((key.to_string(), now, claim));
        while state.seen.len() > DEDUPE_CAPACITY {
            state.seen.pop_front();
        }
        Some(claim)
    }

    /// Release the claim identified by `claim` whose send failed or
    /// was not accepted, so a redelivery can retry instead of being
    /// suppressed forever. Token-scoped: a send that outlives its
    /// claim (window expiry or capacity eviction, then a redelivery
    /// re-claims the key) must not delete the newer claim when it
    /// finally fails, or a third delivery would duplicate the
    /// message the redelivery already sent.
    fn release(&self, key: &str, claim: u64) {
        // INVARIANT: lock poison is a bug in this crate, not input.
        self.state
            .lock()
            .unwrap()
            .seen
            .retain(|(k, _, c)| !(k == key && *c == claim));
    }

    /// Restart the suppression window for the claim identified by
    /// `claim` from `now`, when its send is accepted. The claim
    /// timestamp is taken before the send queues and backs off, so
    /// a send accepted after the window elapsed since the claim
    /// would otherwise leave no suppression behind and the next
    /// redelivery would duplicate a message already taken.
    /// Token-scoped like [`Self::release`]: a stale acceptance must
    /// not extend a newer claim for the same key, and a claim that
    /// is already gone (released or evicted) is never resurrected
    /// into the bounded set. The refreshed claim also becomes the
    /// most recent entry: capacity eviction drops from the front,
    /// so leaving a just-accepted claim at its original position
    /// would evict it ahead of older claims and let the next
    /// redelivery duplicate the accepted message.
    fn refresh(&self, key: &str, claim: u64, now: Instant) {
        // INVARIANT: lock poison is a bug in this crate, not input.
        let mut state = self.state.lock().unwrap();
        if let Some(pos) = state
            .seen
            .iter()
            .position(|(k, _, c)| k == key && *c == claim)
            && let Some(mut entry) = state.seen.remove(pos)
        {
            entry.1 = now;
            state.seen.push_back(entry);
        }
    }
}

/// Releases a dedupe claim on drop unless disarmed by an accepted
/// send. The explicit release arms in each handler only run when the
/// send future returns an outcome: a panic inside the client (or the
/// task being cancelled) unwinds past them, leaving the claim held
/// for the whole dedupe window even though nothing was sent, so a
/// redelivery was suppressed as a duplicate. The queue slot already
/// releases via `Drop` for exactly this reason; the claim now does
/// too. Created before spawning and moved into the send future, so
/// a spawn drop (queue full / no runtime) also releases by dropping
/// the unpolled future.
struct ClaimGuard {
    dedupe: Arc<EventDedupe>,
    key: String,
    claim: u64,
    armed: bool,
}

impl ClaimGuard {
    fn new(dedupe: Arc<EventDedupe>, key: String, claim: u64) -> Self {
        Self {
            dedupe,
            key,
            claim,
            armed: true,
        }
    }

    /// The provider accepted the message: keep the claim so a
    /// redelivery inside the window stays suppressed, restarting
    /// the window from acceptance (see [`EventDedupe::refresh`]).
    fn disarm(&mut self) {
        self.disarm_at(Instant::now());
    }

    fn disarm_at(&mut self, now: Instant) {
        if self.armed {
            self.armed = false;
            self.dedupe.refresh(&self.key, self.claim, now);
        }
    }
}

impl Drop for ClaimGuard {
    fn drop(&mut self) {
        if self.armed {
            self.dedupe.release(&self.key, self.claim);
        }
    }
}

/// Releases a queue slot when the spawned task finishes or panics.
struct QueueSlot(Arc<NotificationLimiter>);
impl Drop for QueueSlot {
    fn drop(&mut self) {
        self.0.queued.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Spawn a notification send on `limiter`'s bounded queue.
///
/// Returns `true` when the task was accepted. `false` means the send
/// was dropped — no Tokio runtime on the publisher thread, or the
/// queue is full — and will never run, so the caller must release
/// any dedupe claim it took for the event or redelivery stays
/// suppressed for the whole dedupe window.
pub(crate) fn spawn_notification<F>(limiter: &Arc<NotificationLimiter>, future: F) -> bool
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    // The event bus is synchronous: a publisher on a thread with no
    // Tokio runtime would panic inside tokio::spawn and crash the
    // publisher. Fire-and-forget degrades to a logged drop instead.
    if tokio::runtime::Handle::try_current().is_err() {
        error!("notification dropped: no Tokio runtime on publisher thread");
        return false;
    }
    if !limiter.try_reserve() {
        error!(
            cap = limiter.max_queued,
            "notification dropped: spawn queue full"
        );
        return false;
    }
    let slot = QueueSlot(Arc::clone(limiter));
    tokio::spawn(async move {
        let _slot = slot;
        future.await;
    });
    true
}

pub(crate) async fn send_template_with_retry(
    limiter: &Arc<NotificationLimiter>,
    client: &Arc<dyn NotificationClient>,
    to: &str,
    template_name: &str,
    params: &[TemplateParameter],
    language: Option<&str>,
    description: &str,
) -> Result<NotificationStatus, NotificationError> {
    let mut attempts = 0;
    loop {
        attempts += 1;
        // The concurrency permit covers the send attempt only, never
        // the backoff sleep: holding it while sleeping starved fresh
        // notifications behind rate-limit waits.
        let result = {
            let _permit = match limiter.semaphore.acquire().await {
                Ok(p) => p,
                Err(_) => {
                    return Err(NotificationError::Api(
                        "notification concurrency semaphore closed".into(),
                    ));
                }
            };
            client
                .send_template(to, template_name, params, language)
                .await
        };
        match result {
            Ok(status) => return Ok(status),
            Err(NotificationError::RateLimited {
                retry_after_seconds,
                message,
            }) => {
                if attempts <= MAX_RATE_LIMIT_RETRIES {
                    let delay =
                        retry_after_seconds.clamp(MIN_RETRY_DELAY_SECS, MAX_RETRY_DELAY_SECS);
                    warn!(
                        description,
                        retry_after_seconds,
                        delay,
                        attempt = attempts,
                        "Rate limited by notification provider; backing off before retry: {message}"
                    );
                    tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
                } else {
                    error!(
                        description,
                        attempts, "Exceeded max retries after rate limiting: {message}"
                    );
                    return Err(NotificationError::RateLimited {
                        retry_after_seconds,
                        message,
                    });
                }
            }
            Err(other) => return Err(other),
        }
    }
}

/// Collapse whitespace runs (incl. newlines/tabs) in a template text
/// parameter: Meta refuses those characters in template parameters, so
/// an unsanitized event field (stock reason, SKU) would lose the whole
/// alert at the client validation added for exactly that rule.
fn template_text(value: &str) -> TemplateParameter {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    TemplateParameter::text(if collapsed.is_empty() {
        "-".to_string()
    } else {
        collapsed
    })
}

/// Canonical currency spelling for dedupe keys, matching
/// `TemplateParameter::currency`: the `Currency` parser defines
/// "idr"/"Idr" as IDR, so a respelled redelivery is the same sale
/// and must claim the same key. An unparseable code (padded,
/// wrong length, non-alpha) stays verbatim — never trimmed into
/// acceptance and never collapsed onto another code; the send
/// path refuses it deliberately and releases the claim.
fn dedupe_currency(code: &str) -> String {
    match code.parse::<kasirmu_core::Currency>() {
        Ok(currency) => currency.to_string(),
        Err(_) => code.to_owned(),
    }
}

/// Log a completed send at the right level: an `Ok` status with
/// `accepted == false` (e.g. a template pacing hold) is not a sent
/// message and must not read as one in the logs.
fn log_send_outcome(description: &str, status: &NotificationStatus) {
    if status.accepted {
        info!(
            description,
            message_id = ?status.message_id,
            "notification accepted by WhatsApp"
        );
    } else {
        warn!(
            description,
            message_id = ?status.message_id,
            status = %status.status,
            "notification NOT accepted by WhatsApp"
        );
    }
}

/// Handler that sends an order confirmation via WhatsApp when a sale completes.
///
/// Uses the `order_confirmed` WhatsApp template, sent to `store_phone`.
///
/// NOT-A: the doc used to claim "If the sale has a `customer_id`, the handler
/// looks it up via a phone number resolver. Otherwise it uses the
/// `store_phone` fallback or skips." There is no resolver and `customer_id` is
/// never read — the handler sends to `store_phone` or skips. The wiring
/// confirms the actual behaviour: `platform/startup` passes
/// `WHATSAPP_STORE_PHONE`, so every confirmation goes to the store.
#[derive(Debug)]
pub struct OrderConfirmationHandler {
    /// The notification client (WhatsApp or mock).
    client: Arc<dyn NotificationClient>,
    /// Fallback phone number for the store (used when the customer has no phone).
    store_phone: Option<String>,
    dedupe: Arc<EventDedupe>,
    limiter: Arc<NotificationLimiter>,
}

impl OrderConfirmationHandler {
    /// Create a new handler backed by the given notification client.
    ///
    /// `store_phone` is the store's WhatsApp-enabled phone number used as
    /// a fallback when the customer has no phone on file.
    pub fn new(
        client: Arc<dyn NotificationClient>,
        store_phone: Option<impl Into<String>>,
    ) -> Self {
        Self::with_limiter(client, store_phone, NotificationLimiter::global())
    }

    fn with_limiter(
        client: Arc<dyn NotificationClient>,
        store_phone: Option<impl Into<String>>,
        limiter: Arc<NotificationLimiter>,
    ) -> Self {
        Self {
            client,
            store_phone: store_phone.map(|s| s.into()),
            dedupe: Arc::new(EventDedupe::default()),
            limiter,
        }
    }
}

impl EventHandler<SaleCompleted> for OrderConfirmationHandler {
    fn handler_type(&self) -> HandlerType {
        HandlerType::CommandContributor
    }

    fn handle(&self, event: &SaleCompleted) -> ModuleResult {
        let to = if let Some(phone) = self
            .store_phone
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            phone.to_string()
        } else {
            warn!(
                sale_id = %event.sale_id,
                "order confirmation handler: no store phone configured — skipping"
            );
            return Ok(());
        };

        let key = format!(
            "order\u{1f}{to}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            event.sale_id,
            event.total_minor,
            dedupe_currency(&event.currency),
            event.line_items.len()
        );
        let Some(claim) = self.dedupe.claim(&key) else {
            info!(sale_id = %event.sale_id, "duplicate sale event; order confirmation already sent");
            return Ok(());
        };
        let mut claim_guard = ClaimGuard::new(Arc::clone(&self.dedupe), key, claim);
        let client = Arc::clone(&self.client);
        let total = event.total_minor;
        let currency = event.currency.clone();
        let sale_id = event.sale_id.clone();
        let line_count = event.line_items.len();

        let limiter = Arc::clone(&self.limiter);
        // No spawn-drop release arm needed: if the spawn is dropped
        // (queue full / no runtime) the unpolled future drops the
        // armed claim guard, which releases the claim.
        spawn_notification(&self.limiter, async move {
            let params = vec![
                template_text(&format!("#{sale_id}")),
                TemplateParameter::text(format!("{line_count} item(s)")),
                TemplateParameter::currency(&currency, total),
            ];

            match send_template_with_retry(
                &limiter,
                &client,
                &to,
                "order_confirmed",
                &params,
                Some("id"),
                "order_confirmation",
            )
            .await
            {
                Ok(status) => {
                    if status.accepted {
                        claim_guard.disarm();
                    }
                    log_send_outcome(&format!("order_confirmation sale={sale_id}"), &status)
                }
                Err(e) => {
                    // Armed guard drops at task end, releasing the
                    // claim so redelivery can retry.
                    error!(
                        sale_id = %sale_id,
                        error = %e,
                        "failed to send order confirmation via WhatsApp"
                    );
                }
            }
        });

        Ok(())
    }
}

/// Handler that sends a low-stock alert to the store manager when stock
/// drops below a configured threshold.
///
/// Subscribes to `stock.adjusted` events and fires only when `new_qty`
/// is at or below the `threshold`. Uses the `low_stock_alert` template.
#[derive(Debug)]
pub struct StockLowAlertHandler {
    /// The notification client (WhatsApp or mock).
    client: Arc<dyn NotificationClient>,
    /// Stock quantity at or below which an alert is triggered.
    threshold: i64,
    /// Store manager's WhatsApp phone number.
    manager_phone: String,
    dedupe: Arc<EventDedupe>,
    limiter: Arc<NotificationLimiter>,
}

impl StockLowAlertHandler {
    /// Create a new low-stock alert handler.
    ///
    /// # Arguments
    /// - `client`: Notification client for sending alerts.
    /// - `threshold`: Stock level that triggers an alert (e.g., 5 = alert when ≤5 remaining).
    /// - `manager_phone`: Phone number to receive alerts.
    pub fn new(
        client: Arc<dyn NotificationClient>,
        threshold: i64,
        manager_phone: impl Into<String>,
    ) -> Self {
        Self::with_limiter(
            client,
            threshold,
            manager_phone,
            NotificationLimiter::global(),
        )
    }

    fn with_limiter(
        client: Arc<dyn NotificationClient>,
        threshold: i64,
        manager_phone: impl Into<String>,
        limiter: Arc<NotificationLimiter>,
    ) -> Self {
        Self {
            client,
            threshold,
            manager_phone: manager_phone.into(),
            dedupe: Arc::new(EventDedupe::default()),
            limiter,
        }
    }
}

impl EventHandler<StockAdjusted> for StockLowAlertHandler {
    fn handler_type(&self) -> HandlerType {
        HandlerType::CommandContributor
    }

    fn handle(&self, event: &StockAdjusted) -> ModuleResult {
        if event.new_qty > self.threshold {
            return Ok(()); // stock is above threshold, no alert needed
        }
        if self.manager_phone.trim().is_empty() {
            warn!(
                sku = %event.sku,
                "low-stock handler: no manager phone configured — skipping"
            );
            return Ok(());
        }

        let to = self.manager_phone.trim().to_string();
        let key = format!(
            "stock\u{1f}{to}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            event.sku, event.delta, event.new_qty, event.reason, self.threshold
        );
        let Some(claim) = self.dedupe.claim(&key) else {
            info!(sku = %event.sku, "duplicate stock event; low-stock alert already sent");
            return Ok(());
        };
        let mut claim_guard = ClaimGuard::new(Arc::clone(&self.dedupe), key, claim);
        let client = Arc::clone(&self.client);
        let sku = event.sku.clone();
        let new_qty = event.new_qty;
        let reason = event.reason.clone();
        let threshold = self.threshold;

        let limiter = Arc::clone(&self.limiter);
        // No spawn-drop release arm needed: if the spawn is dropped
        // (queue full / no runtime) the unpolled future drops the
        // armed claim guard, which releases the claim.
        spawn_notification(&self.limiter, async move {
            let urgency = if new_qty <= 0 {
                "OUT OF STOCK"
            } else {
                "Low Stock"
            };
            let params = vec![
                template_text(&sku),
                TemplateParameter::text(format!("{new_qty} remaining (threshold: {threshold})")),
                template_text(&reason),
                TemplateParameter::text(urgency.to_string()),
            ];

            match send_template_with_retry(
                &limiter,
                &client,
                &to,
                "low_stock_alert",
                &params,
                Some("id"),
                "low_stock_alert",
            )
            .await
            {
                Ok(status) => {
                    if status.accepted {
                        claim_guard.disarm();
                    }
                    log_send_outcome(&format!("low_stock_alert sku={sku} qty={new_qty}"), &status)
                }
                Err(e) => {
                    // Armed guard drops at task end, releasing the
                    // claim so redelivery can retry.
                    error!(
                        sku = %sku,
                        error = %e,
                        "failed to send low-stock alert via WhatsApp"
                    );
                }
            }
        });

        Ok(())
    }
}

/// Handler that sends a payment receipt via WhatsApp when a sale completes.
///
/// Subscribes to `sale.completed` and sends the `payment_receipt` template
/// to the configured phone number (typically the customer's phone or the
/// store's customer-facing line).
#[derive(Debug)]
pub struct PaymentReceiptHandler {
    /// The notification client (WhatsApp or mock).
    client: Arc<dyn NotificationClient>,
    /// Recipient phone number for the receipt.
    recipient_phone: String,
    dedupe: Arc<EventDedupe>,
    limiter: Arc<NotificationLimiter>,
}

impl PaymentReceiptHandler {
    /// Create a new payment receipt handler.
    pub fn new(client: Arc<dyn NotificationClient>, recipient_phone: impl Into<String>) -> Self {
        Self::with_limiter(client, recipient_phone, NotificationLimiter::global())
    }

    fn with_limiter(
        client: Arc<dyn NotificationClient>,
        recipient_phone: impl Into<String>,
        limiter: Arc<NotificationLimiter>,
    ) -> Self {
        Self {
            client,
            recipient_phone: recipient_phone.into(),
            dedupe: Arc::new(EventDedupe::default()),
            limiter,
        }
    }
}

impl EventHandler<SaleCompleted> for PaymentReceiptHandler {
    fn handler_type(&self) -> HandlerType {
        HandlerType::CommandContributor
    }

    fn handle(&self, event: &SaleCompleted) -> ModuleResult {
        if self.recipient_phone.trim().is_empty() {
            warn!(
                sale_id = %event.sale_id,
                "payment receipt handler: no recipient phone configured — skipping"
            );
            return Ok(());
        }
        let to = self.recipient_phone.trim().to_string();
        let key = format!(
            "receipt\u{1f}{to}\u{1f}{}\u{1f}{}\u{1f}{}",
            event.sale_id,
            event.total_minor,
            dedupe_currency(&event.currency)
        );
        let Some(claim) = self.dedupe.claim(&key) else {
            info!(sale_id = %event.sale_id, "duplicate sale event; payment receipt already sent");
            return Ok(());
        };
        let mut claim_guard = ClaimGuard::new(Arc::clone(&self.dedupe), key, claim);
        let client = Arc::clone(&self.client);
        let sale_id = event.sale_id.clone();
        let total = event.total_minor;
        let currency = event.currency.clone();

        let limiter = Arc::clone(&self.limiter);
        // No spawn-drop release arm needed: if the spawn is dropped
        // (queue full / no runtime) the unpolled future drops the
        // armed claim guard, which releases the claim.
        spawn_notification(&self.limiter, async move {
            let params = vec![
                template_text(&format!("#{sale_id}")),
                TemplateParameter::currency(&currency, total),
            ];

            match send_template_with_retry(
                &limiter,
                &client,
                &to,
                "payment_receipt",
                &params,
                Some("id"),
                "payment_receipt",
            )
            .await
            {
                Ok(status) => {
                    if status.accepted {
                        claim_guard.disarm();
                    }
                    log_send_outcome(&format!("payment_receipt sale={sale_id}"), &status)
                }
                Err(e) => {
                    // Armed guard drops at task end, releasing the
                    // claim so redelivery can retry.
                    error!(
                        sale_id = %sale_id,
                        error = %e,
                        "failed to send payment receipt via WhatsApp"
                    );
                }
            }
        });

        Ok(())
    }
}

#[cfg(test)]
#[path = "handlers_tests.rs"]
mod tests;
