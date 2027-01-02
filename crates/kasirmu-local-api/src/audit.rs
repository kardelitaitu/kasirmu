//! The local API's write-audit sink: one WAL connection per served store
//! and a single background writer for it (O-M46).
//!
//! Split out of `lib.rs` for SC-3; the behaviour is unchanged.
//!
//! Key items: [`StoreAuditSink`] (the `AuditSink` impl handed to
//! `kasirmu-api`, with `open`/`new`/`start_writer` constructors),
//! [`await_audit_writers`] (the shutdown/test barrier), the private
//! `AuditTarget` seam with its `Unavailable` fallback, and the single
//! `run_audit_writer` task that owns the connection.
//!
//! Invariants: a poisoned lock must never permanently stall the trail
//! (`unpoisoned_lock`); rows are built on the request path so
//! `created_at` is observation time; and each sink's parked queue is
//! its own, so there is exactly one writer per live sink and a parked
//! event can only ever be published into its own store's trail.

use super::*;

// ── O-M46: the audit sink's own connection and single writer ──────────────

/// How many audit events may wait for the writer at once.
const AUDIT_CHANNEL_CAPACITY: usize = 1024;

/// One message for the single audit writer.
pub(crate) enum AuditMsg {
    /// Insert this row.
    Row(AuditRow),
    /// Drain what is already queued, then stop.
    Flush(oneshot::Sender<()>),
}

/// A queued audit event, already reduced to the row it will become.
///
/// The row is built on the REQUEST path, not in the writer. That keeps the
/// facts the event describes — and `created_at` — at observation time
/// instead of at dequeue time, so a queue that is momentarily backed up does
/// not silently re-time the audit trail.
pub(crate) struct AuditRow(kasirmu_core::AuditEntry);

/// Audit writers still alive (incremented before the writer is spawned,
/// decremented when it exits).
static LIVE_AUDIT_WRITERS: AtomicU64 = AtomicU64::new(0);
/// Highest concurrent writer count seen while a sink was RUNNING.
static PEAK_AUDIT_WRITERS: AtomicU64 = AtomicU64::new(0);

/// RAII balance for [`LIVE_AUDIT_WRITERS`]: constructed before the writer
/// is spawned, moved into its future, decremented on drop. The decrement
/// must NOT sit at the end of the writer body — a writer aborted by
/// runtime shutdown (a sink that outlived its test's runtime) never
/// reaches it, the count leaks for the life of the process, and
/// [`await_audit_writers`] then waits forever on a writer that no longer
/// exists. Dropping the future drops the guard, abort or not.
pub(crate) struct LiveWriterGuard;

impl LiveWriterGuard {
    pub(crate) fn new() -> Self {
        LIVE_AUDIT_WRITERS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for LiveWriterGuard {
    fn drop(&mut self) {
        LIVE_AUDIT_WRITERS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Wait until every audit writer has drained and stopped.
///
/// The writer is a SPAWNED task, so nothing tells a caller when the rows it
/// just enqueued were actually committed. This is the test's handle on that:
/// drop every [`StoreAuditSink`] and await this, and every row the sinks
/// accepted is on disk or counted as a failure. The API surface never waits
/// on it.
pub async fn await_audit_writers() {
    while LIVE_AUDIT_WRITERS.load(Ordering::Acquire) > 0 {
        // Park, never yield-spin: sibling writers can legitimately hold
        // the count for seconds, and a spinning barrier burns a core
        // for the whole wait.
        tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
}

/// Events parked by [`StoreAuditSink::await_room`] when no runtime
/// existed to wait on the full queue (a sync caller outside Tokio).
///
/// PER-SINK, deliberately: this was a process-global queue, so whichever
/// sink next hit a full queue on a runtime thread drained EVERY parked
/// event into its own writer — an event produced for one store landed in
/// another store's `audit_log`, or was stranded uncounted when the wrong
/// sink's writer was gone. A sink now parks and publishes only its own.
pub(crate) type ParkedAudit = Arc<std::sync::Mutex<std::collections::VecDeque<AuditMsg>>>;

/// Audit sink writing API mutations into the SERVED store's
/// `audit_log` table, so script writes appear in the merchant's audit
/// review UI next to register actions.
///
/// # O-M46 — why this is not "spawn a task per event"
///
/// The previous shape spawned one task per `record` and let every one of
/// them contend for the HANDLERS' `Arc<Mutex<Connection>>`. Every mutating
/// request therefore queued an extra blocking `INSERT` behind the single
/// connection the handlers use — an audit write could sit in front of the
/// next merchant read — and the number of in-flight tasks was bounded only by
/// the request rate.
///
/// There are now two separate things:
///
/// 1. **A dedicated connection** ([`StoreAuditSink::open`], or derived from
///    the handler connection by [`StoreAuditSink::new`]). It never touches the
///    handlers' mutex, so an audit INSERT can no longer queue a handler behind
///    it or vice versa. It is opened WAL + `busy_timeout(5s)` — the same
///    PRAGMAs [`open_api_store_connection`] puts on the handler connection —
///    because it writes the same file: busy_timeout is what makes a second
///    writer WAIT for the other rather than fail with `SQLITE_BUSY`.
/// 2. **A bounded channel drained by ONE writer task** that does blocking IO on
///    `spawn_blocking`. Serialising the writes is not merely tidy: the audit
///    chain hash reads the previous row's hash, so concurrent writers are not
///    guaranteed to link in commit order. One writer links in the order the
///    events were observed.
///
/// # What happens when the channel is FULL: `record` BLOCKS
///
/// The alternative is to drop and count the drop. For an audit trail a hole is
/// the failure mode that matters — an event that happened and was not recorded
/// cannot be distinguished from an event that never happened — so this sink
/// never discards an event: `record` waits for room and the wait is the
/// back-pressure on the request that produced the event.
///
/// The consequence is stated plainly: **sustained audit throughput above what
/// one SQLite connection can absorb turns into added request latency, not
/// memory growth.** A localised defect (disk full, corrupt file, a database
/// locked by another process) still cannot wedge the surface indefinitely: the
/// INSERT itself is bounded by the connection's 5 s `busy_timeout`, after
/// which it fails and returns the writer to the queue.
///
/// `record` is unusual among [`kasirmu_api::api_audit::AuditSink`]
/// implementations in that it may block briefly when the queue is saturated;
/// that is the deliberate trade recorded above, not an oversight.
///
/// # Failures are COUNTED
///
/// A failed write used to be a `tracing::warn!` and nothing else, so a
/// persistently failing audit trail was invisible outside the log. Every
/// failure now increments the sink's shared counter, which can be read with
/// [`StoreAuditSink::failure_count`] and is emitted on a rate-limited cadence
/// (first failure immediately, then at most once per
/// `AUDIT_FAILURE_REPORT_EVERY` for a persistent fault). Every increment
/// also logs at ERROR with the running total, so "one blip" and "broken for an
/// hour" are distinguishable from the log alone.
///
/// `user_id` carries the token LABEL — API tokens are not bound to register
/// users, and inventing a synthetic user row would pollute the staff table.
pub struct StoreAuditSink {
    /// The queue into the single writer. Visible to the crate's tests,
    /// which drive the sink on a fake target.
    pub(crate) tx: mpsc::Sender<AuditMsg>,
    /// This sink's parked events (see [`ParkedAudit`]).
    pending: ParkedAudit,
    store_id: String,
    failures: Arc<AtomicU64>,
    reports: Arc<AtomicU64>,
    writers_spawned: Arc<AtomicU64>,
    /// Set by the writer just before it exits.
    #[allow(dead_code)]
    shutdown: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// Emit the failure counter at most once per this many failures, so a
/// persistent fault reports but does not flood.
const AUDIT_FAILURE_REPORT_EVERY: u64 = 100;

/// How long [`StoreAuditSink::flush_inner`] waits for the writer before
/// giving up and reporting that it did, before the per-queued-row
/// allowance in [`flush_window`] is added.
const AUDIT_FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Extra flush allowance per row already queued when the flush starts.
///
/// The window used to be a flat 30 s regardless of queue depth, while the
/// channel holds [`AUDIT_CHANNEL_CAPACITY`] rows: a saturated queue whose
/// writer was draining normally — one fsync-committed insert per row on a
/// loaded machine — could not empty inside the window, so flush reported
/// "did not drain" for a trail that was merely slow, and the test that
/// saturates the channel flaked on exactly that report. The allowance is
/// per row because the work the barrier queues behind IS per row; a
/// wedged writer still fails, at a bound that scales with the backlog it
/// was handed rather than one that ignores it.
const AUDIT_FLUSH_PER_ROW: std::time::Duration = std::time::Duration::from_millis(50);

/// The flush deadline window for a queue holding `backlog` rows.
fn flush_window(backlog: usize) -> std::time::Duration {
    AUDIT_FLUSH_TIMEOUT + AUDIT_FLUSH_PER_ROW * backlog.min(AUDIT_CHANNEL_CAPACITY) as u32
}

/// How many queued rows the writer takes in one drain batch.
///
/// The writer used to `spawn_blocking` once per row and the target
/// committed once per row, so draining a saturated channel cost a
/// blocking-pool hop plus an fsync per event — the drain rate that made
/// a full queue outlast the old flat flush window. Batching the rows
/// already queued into one blocking call (and, on a real connection, one
/// transaction) removes both per-row costs while keeping the single
/// writer's enqueue order. The cap bounds how long one batch can hold
/// the connection against a concurrent handler commit.
pub(crate) const AUDIT_WRITER_BATCH: usize = 256;

impl StoreAuditSink {
    /// Sink writing to the given store connection (the API's own
    /// dedicated WAL connection — same file the handlers mutate).
    ///
    /// O-M46: the connection is used ONCE, to seed a dedicated audit
    /// connection on the same file; the sink holds no handle on `store`
    /// afterwards, so audit writes cannot queue behind a handler.
    pub fn new(store: Arc<Mutex<Connection>>, store_id: String) -> Self {
        // ONE non-blocking attempt at the path. It must never WAIT for the
        // handler lock: `new` is called from a runtime thread, and a handler
        // holding the connection across a commit is exactly the state a
        // waiting constructor would deadlock on. A busy lock means a live
        // handler is already using the file, so the shared-connection path
        // below is correct (and safe) for this call.
        let path = store
            .try_lock()
            .ok()
            .and_then(|conn| conn.path().map(PathBuf::from))
            .filter(|p| !p.as_os_str().is_empty());
        match path {
            Some(path) => match Self::open(&path, store_id.clone()) {
                Ok(sink) => sink,
                // The file will not take a second connection: keep the sink
                // (and its counted failures) alive rather than refusing.
                Err(e) => Self::unavailable(&e, store_id),
            },
            // A bare in-memory connection (tests) has no file a second
            // connection could reach. Fall back to the handlers' connection
            // rather than refusing to audit at all.
            None => Self::with_shared_connection(store, store_id),
        }
    }

    /// Sink writing through its OWN connection to `path`.
    ///
    /// This is what [`start`] / [`start_with_audit`] use, and it is how the
    /// app should build the sink: the audit trail then neither waits on, nor
    /// is delayed by, the handler connection. The file must already be
    /// migrated (the caller has opened it through [`open_api_store_connection`]).
    pub fn open(path: &std::path::Path, store_id: String) -> Result<Self, String> {
        let conn = Connection::open(path)
            .map_err(|e| format!("opening audit connection to {}: {e}", path.display()))?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| format!("enabling FK on {}: {e}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("enabling WAL on {}: {e}", path.display()))?;
        // THE setting that makes a second writer safe: without it a
        // concurrent handler commit fails the audit write with SQLITE_BUSY
        // instead of waiting for it.
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| format!("setting busy_timeout on {}: {e}", path.display()))?;
        Ok(Self::start_writer(std::sync::Mutex::new(conn), store_id))
    }

    /// Sink writing through the handlers' connection.
    ///
    /// Still serialises on the channel, and still counts failures, but the
    /// INSERT runs behind the handlers' mutex — keep this for connections
    /// no second handle can reach (a bare `:memory:` database in tests).
    pub fn with_shared_connection(store: Arc<Mutex<Connection>>, store_id: String) -> Self {
        struct Shared(Arc<Mutex<Connection>>);

        impl AuditTarget for Shared {
            /// Blocking, not async: the writer already runs this on a blocking
            /// thread, and tokio's blocking_lock is the wait that is legal
            /// there - it parks that thread, never a reactor worker.
            fn insert_batch(
                &self,
                entries: &[kasirmu_core::AuditEntry],
            ) -> Vec<Result<(), String>> {
                let conn = self.0.blocking_lock();
                insert_batch_on_conn(&conn, entries)
            }
        }

        Self::start_writer(Shared(store), store_id)
    }

    /// How many writer tasks have been spawned for this sink.
    #[must_use]
    pub fn writers_spawned(&self) -> u64 {
        self.writers_spawned.load(Ordering::Acquire)
    }

    /// How many audit writes this sink has failed to persist.
    ///
    /// THE readable signal for a broken audit trail - the counter the old
    /// `tracing::warn!` was the only trace of. Monotonic for the life of the
    /// sink; a row that fails here is a row that is NOT in `audit_log`, so
    /// anything above zero means the trail has a hole.
    #[must_use]
    pub fn failure_count(&self) -> u64 {
        self.failures.load(Ordering::Relaxed)
    }

    /// How many rows are queued behind the writer right now (0 when idle).
    ///
    /// The backlog that `record`'s block-on-full policy lets build. A value
    /// that stays near `AUDIT_CHANNEL_CAPACITY` means requests are waiting
    /// on the audit trail - added latency, no lost rows.
    #[must_use]
    pub fn backlog(&self) -> usize {
        self.tx.max_capacity() - self.tx.capacity()
    }

    /// Wait until this sink's writer has committed every row it accepted.
    ///
    /// The rows are written by a SPAWNED task, so accepting an event does not
    /// mean it is in `audit_log` yet. This waits for the writer to drain and
    /// exit — the readable end of the queue, and what the tests below use to
    /// assert "nothing recorded was lost" rather than "nothing was lost yet".
    /// With no runtime there is nothing to wait on and the call returns
    /// immediately.
    pub async fn flush(&self) {
        if let Err(e) = self.flush_inner().await {
            // Never a warn-and-hope: the caller is told the trail may be
            // short, and failure_count already says how much is missing.
            tracing::error!(error = %e, "local API audit flush did not complete");
        }
    }

    /// [`Self::flush`] with the failure handed back instead of logged.
    ///
    /// Bounded, deliberately. Flushing is a diagnostic/shutdown convenience,
    /// and a flush that waits forever is strictly worse than one that says it
    /// gave up: the writer could be wedged on a locked database, and a caller
    /// - including a test - must be told rather than hang.
    pub async fn flush_inner(&self) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + flush_window(self.backlog());
        // A writer that is GONE without having drained is not an idle sink:
        // dropping the receiver returns the queued rows' permits, so the
        // capacity check below would read "idle" and report success for
        // rows that were accepted and never written. The shutdown flag is
        // what separates that from a writer that drained and exited
        // normally, where a later flush is honestly already durable.
        let drained_and_exited = self
            .shutdown
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire));
        if self.tx.is_closed() {
            // Drained-and-exited is honestly already durable; gone without
            // draining is a short trail and must say so.
            return if drained_and_exited {
                Ok(())
            } else {
                Err("audit writer is gone".to_string())
            };
        }
        // NO idle shortcut: an empty queue is not a durable trail. The
        // writer may have taken the last row off the queue and still be
        // inside its INSERT, and reading that state as idle reported Ok
        // for a row that was not committed yet. The barrier below queues
        // behind any in-flight row, so its reply means every accepted row
        // has been through the writer.
        let (reply_tx, reply_rx) = oneshot::channel();
        tokio::time::timeout_at(deadline, self.tx.send(AuditMsg::Flush(reply_tx)))
            .await
            .map_err(|_| "audit queue stayed full for the whole flush window".to_string())?
            .map_err(|_| "audit writer is gone".to_string())?;
        tokio::time::timeout_at(deadline, reply_rx)
            .await
            .map_err(|_| "audit writer did not drain in time".to_string())?
            .map_err(|_| "audit writer dropped reply".to_string())
    }

    fn unavailable(why: &str, store_id: String) -> Self {
        tracing::error!(
            error = %why,
            store_id = %store_id,
            "local API audit sink could not open its own connection; every audit write will be counted as a failure"
        );
        Self::start_writer(Unavailable, store_id)
    }

    /// Visible to the crate's tests, which build a sink on a fake target.
    pub(crate) fn start_writer(target: impl AuditTarget, store_id: String) -> Self {
        let (tx, rx) = mpsc::channel::<AuditMsg>(AUDIT_CHANNEL_CAPACITY);
        let failures = Arc::new(AtomicU64::new(0));
        let reports = Arc::new(AtomicU64::new(0));
        let writers_spawned = Arc::new(AtomicU64::new(1));
        let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // A WEAK view of our own sender: the writer must not keep the channel
        // alive, or it would be the one sender that never goes away.
        let tx_watch = tx.clone();
        let writer_failures = failures.clone();
        let writer_reports = reports.clone();
        // Constructed before the spawn attempt: if spawning panics, the
        // closure (and the guard inside it) drops and the count balances.
        let live_guard = LiveWriterGuard::new();
        // Honour `record`'s "never panic" contract: if there is no runtime to
        // spawn on, say so through the counter instead of panicking.
        let writer_shutdown = shutdown.clone();
        let spawned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            tokio::spawn(run_audit_writer(
                rx,
                target,
                writer_failures,
                writer_reports,
                writer_shutdown,
                tx_watch.downgrade(),
                live_guard,
            ))
        }));
        if spawned.is_err() {
            writers_spawned.store(0, Ordering::Release);
            count_audit_failure(&failures, &reports, "no runtime for the audit writer");
        }
        Self {
            tx,
            pending: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
            store_id,
            failures,
            reports,
            writers_spawned,
            shutdown: Some(shutdown),
        }
    }
}

impl kasirmu_api::api_audit::AuditSink for StoreAuditSink {
    fn record(&self, event: &kasirmu_api::api_audit::ApiWriteEvent) {
        // /api/v1/<segment>/<rest…> → target_type + target_id.
        let mut segs = event.path.trim_start_matches("/api/v1/").split('/');
        let target_type = segs.next().filter(|s| !s.is_empty()).map(str::to_string);
        // AUDIT-CREATED-TARGET-01: a CREATION names its row in the RESPONSE, so
        // the path has no second segment to read — prefer the id the middleware
        // recovered from the body, fall back to the path for PUT/PATCH/DELETE.
        let target_id = event
            .resource_id
            .clone()
            .or_else(|| segs.next().filter(|s| !s.is_empty()).map(str::to_string));
        let mut details = serde_json::json!({
            "method": event.method,
            "path": event.path,
            "status": event.status,
            // NOT "token" — AUD-06 redacts that key name in details
            // payloads (correctly so, for every other writer).
            "token_label": event.token_label,
            "store_id": self.store_id,
        });
        // ADR-87 D5: a key-authenticated write names the key id, not
        // only the label. Present only when set, so JWT write rows
        // keep their exact previous shape. "key_id" is not an AUD-06
        // redacted name (it identifies a key, it is not one).
        if let Some(key_id) = &event.key_id {
            details["key_id"] = serde_json::json!(key_id);
        }
        // ADR-88 D7: which key, from where, over which surface.
        // Present only when set, like `key_id`, so rows from a
        // mount without peer info keep their previous shape.
        if let Some(peer_ip) = &event.peer_ip {
            details["peer_ip"] = serde_json::json!(peer_ip);
        }
        if let Some(surface) = &event.surface {
            details["surface"] = serde_json::json!(surface);
        }
        let details = details.to_string();
        let entry = kasirmu_core::AuditEntry {
            id: kasirmu_core::new_id(),
            user_id: event
                .token_label
                .clone()
                .unwrap_or_else(|| "api".to_string()),
            action: "api.write".to_string(),
            target_type,
            target_id,
            details,
            outcome: if event.status < 400 {
                "success"
            } else {
                "failure"
            }
            .to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };

        self.enqueue(entry);
    }

    /// ADR-88 D7: LAN lifecycle transitions and aggregated
    /// auth-failure bursts land in the same `audit_log`, through
    /// the same never-drop queue as write rows — a security event
    /// that could be shed under load would vanish exactly when the
    /// segment is hostile. Aggregation (the limiter's job) is what
    /// keeps this from becoming a log-flooding vector; the count
    /// on the row is what keeps aggregation from becoming a silent
    /// gap.
    fn record_security(&self, event: &kasirmu_api::api_audit::LanSecurityEvent) {
        let details = serde_json::json!({
            "event": event.kind,
            "peer_ip": event.peer_ip,
            "surface": event.surface,
            "count": event.count,
            "first_at": event.first_at,
            "last_at": event.last_at,
            "detail": event.detail,
            "store_id": self.store_id,
        })
        .to_string();
        let entry = kasirmu_core::AuditEntry {
            id: kasirmu_core::new_id(),
            // No token label exists for a security event; `api` is
            // the same fallback write rows use without one.
            user_id: "api".to_string(),
            action: foundation::audit_security::SECURITY_ACTION_LOCAL_API_LAN.to_string(),
            target_type: Some("lan".to_string()),
            target_id: None,
            details,
            // Auth failures and failed starts are failures;
            // lifecycle transitions that succeeded are successes.
            outcome: if event.kind.starts_with("auth_failure") || event.kind.ends_with("_failed") {
                "failure"
            } else {
                "success"
            }
            .to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.enqueue(entry);
    }
}

impl StoreAuditSink {
    /// Queue one built row for the single writer, with the
    /// never-drop semantics the type doc promises: room in the
    /// queue is the fast path, a full queue parks the caller
    /// ([`Self::await_room`]), and a gone writer is a counted
    /// failure. Shared by write rows and security rows so neither
    /// can quietly acquire weaker delivery than the other.
    fn enqueue(&self, entry: kasirmu_core::AuditEntry) {
        let msg = AuditMsg::Row(AuditRow(entry));
        match self.tx.try_send(msg) {
            Ok(()) => {}
            // FULL: park the request until the writer frees a slot. This is
            // the back-pressure described on the type — the event is delayed,
            // never dropped. `record` is sync, so "parking" means publishing
            // the pending event to the writer and awaiting it; the handed-off
            // event needs no clone.
            Err(mpsc::error::TrySendError::Full(msg)) => self.await_room(msg),
            Err(mpsc::error::TrySendError::Closed(_)) => {
                count_audit_failure(&self.failures, &self.reports, "audit writer is gone");
            }
        }
    }

    /// Hand `msg` to the writer once the full queue has room for it.
    ///
    /// The blocking path of [`kasirmu_api::api_audit::AuditSink::record`],
    /// and the reason this sink never loses an event. Three cases:
    ///
    /// * there is a runtime to park on — `send().await` waits for a slot and
    ///   the request that produced the event waits with it;
    /// * there is NOT (a sync caller outside any runtime) — the event is
    ///   parked in this sink's own parked queue and the next `record` on a runtime
    ///   thread publishes it, so the event is still not lost, only late;
    /// * the writer is gone — the event is counted as a failure, never
    ///   silently discarded.
    fn await_room(&self, msg: AuditMsg) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let tx = self.tx.clone();
            let pending = Arc::clone(&self.pending);
            let failures = self.failures.clone();
            let reports = self.reports.clone();
            handle.spawn(Self::drain_parked_then_send(
                tx, pending, failures, reports, msg,
            ));
            return;
        }

        // No runtime on this thread. Park the event, but BOUND the parking:
        // "block, never drop" is a promise to never lose an event while the
        // trail is alive, not a licence to grow unboundedly when nobody can
        // ever drain it. An overflow is therefore a COUNTED loss, reported at
        // ERROR, not a silent one.
        // Poison must not become a silent drop: the park queue is the only
        // thing standing between a busy writer and a LOST audit event, so it
        // is taken the way the module doc (and the connection mutex above)
        // take a lock a panic cannot have left in a state worth refusing. A
        // poisoned queue answers "not overflowed" on the swallowing path and
        // the event is never parked and never counted - the one loss with no
        // counter and no log line. Recovering instead keeps the documented
        // outcome: parked, then published by the next runtime caller.
        let overflowed = {
            let mut q = unpoisoned_lock(&self.pending);
            if q.len() >= AUDIT_CHANNEL_CAPACITY {
                true
            } else {
                q.push_back(msg);
                false
            }
        };
        if overflowed {
            count_audit_failure(
                &self.failures,
                &self.reports,
                "audit queue full with no runtime to wait on it",
            );
        }
    }

    /// Publish anything parked by a runtime-less caller, then `msg`, each in
    /// turn (waiting for a slot when the queue is full), then keep draining.
    async fn drain_parked_then_send(
        tx: mpsc::Sender<AuditMsg>,
        pending_queue: ParkedAudit,
        failures: Arc<AtomicU64>,
        reports: Arc<AtomicU64>,
        msg: AuditMsg,
    ) {
        // Publish what an earlier runtime-less caller left behind
        // first, so the queue stays in observation order.
        let parked: Vec<AuditMsg> = unpoisoned_lock(&pending_queue).drain(..).collect();
        let mut pending: std::collections::VecDeque<AuditMsg> = parked.into();
        pending.push_back(msg);

        loop {
            if !Self::send_pending(&tx, &failures, &reports, pending).await {
                // The writer is gone, so nothing parked meanwhile can ever
                // be delivered by this sink either: run those events through
                // the same counted refusal rather than stranding them
                // uncounted in this sink's own parked queue.
                let stranded: Vec<AuditMsg> = unpoisoned_lock(&pending_queue).drain(..).collect();
                if stranded.is_empty() {
                    return;
                }
                pending = stranded.into();
                continue;
            }
            // Anything parked while this task was running. Same hazard as
            // the drain above: `.lock().ok()` turns a poison into "nothing
            // parked", which strands every parked event for the life of the
            // process. Recover the guard instead, so a panic cannot turn
            // into a permanent outage of the trail.
            let next = unpoisoned_lock(&pending_queue).pop_front();
            let Some(next) = next else { return };
            pending = std::collections::VecDeque::from([next]);
        }
    }

    /// Send every queued event in turn, waiting for a slot when the channel
    /// is full. Returns `false` when the writer is gone — in which case
    /// EVERY event that could not be delivered is counted, not just the
    /// first: a counted hole is the contract, a silent one is the defect
    /// this sink exists to prevent.
    async fn send_pending(
        tx: &mpsc::Sender<AuditMsg>,
        failures: &Arc<AtomicU64>,
        reports: &Arc<AtomicU64>,
        mut pending: std::collections::VecDeque<AuditMsg>,
    ) -> bool {
        while let Some(next) = pending.pop_front() {
            // O-M46: `is_closed()` BEFORE `send().await`, and the order is the
            // whole fix. Sending to a CLOSED tokio channel never resolves the
            // future: once the queue is empty and the receiver is gone, the
            // sender is parked and stays parked. `send().await` alone therefore
            // HUNG this task forever whenever the writer had already exited —
            // and because the task was spawned onto the shared runtime, runtime
            // shutdown then blocked waiting for it, so the TEST PROCESS hung with
            // no failing test named. Two tests in this file hung that way.
            //
            // Checking first turns that into a counted failure, which is what the
            // contract says a dead writer is. `is_closed()` can still race a close
            // that happens between the check and the send, so the send arm keeps
            // its error handling too.
            if tx.is_closed() || tx.send(next).await.is_err() {
                // The event in hand plus everything still queued behind it.
                for _ in 0..=pending.len() {
                    count_audit_failure(failures, reports, "audit writer is gone");
                }
                return false;
            }
        }
        true
    }
}

/// Where a queued row is written.
///
/// Implementors override ONE of the two doors: a real connection
/// overrides [`Self::insert_batch`] to commit the batch once (see
/// [`insert_batch_on_conn`]), a fake or unavailable target overrides
/// [`Self::insert`] and inherits the sequential batch loop. The writer
/// only ever calls `insert_batch`; `insert` exists for the simple
/// targets and for single-row callers in tests.
pub(crate) trait AuditTarget: Send + Sync + 'static {
    /// Insert one row. `Err` is the failure the counter records.
    fn insert(&self, entry: &kasirmu_core::AuditEntry) -> Result<(), String> {
        self.insert_batch(std::slice::from_ref(entry))
            .into_iter()
            .next()
            .unwrap_or_else(|| Err("audit batch returned no result".to_string()))
    }

    /// Insert a drain batch, one result per entry, in entry order.
    fn insert_batch(&self, entries: &[kasirmu_core::AuditEntry]) -> Vec<Result<(), String>> {
        entries.iter().map(|entry| self.insert(entry)).collect()
    }
}

impl AuditTarget for std::sync::Mutex<Connection> {
    fn insert_batch(&self, entries: &[kasirmu_core::AuditEntry]) -> Vec<Result<(), String>> {
        insert_batch_on_conn(&unpoisoned_lock(self), entries)
    }
}

/// Insert a batch on one connection in ONE transaction, one savepoint
/// per row.
///
/// One commit for the batch is the point (a saturated queue drains at
/// insert speed, not fsync-per-row speed), and the savepoint per row is
/// what keeps the per-row failure contract inside that transaction: a
/// row that fails rolls back to its own savepoint and is counted, while
/// its neighbours still commit — exactly the outcome the sequential
/// loop produced, without its per-row commit. Rows are inserted in
/// batch order inside the transaction, so the audit chain hash links
/// each row to its predecessor just as the one-at-a-time writer did,
/// and the per-database rate limiter sees its own counter updates.
///
/// Inside a caller-owned transaction there is no commit to share, so
/// the batch joins it row by row through `log_audit`'s own join arm. A
/// commit failure at the end fails every row that had not already
/// failed: none of them is durable, and counting them is the contract.
fn insert_batch_on_conn(
    conn: &Connection,
    entries: &[kasirmu_core::AuditEntry],
) -> Vec<Result<(), String>> {
    if !conn.is_autocommit() {
        return entries
            .iter()
            .map(|entry| {
                kasirmu_core::Store::new(conn)
                    .log_audit(entry)
                    .map_err(|e| e.to_string())
            })
            .collect();
    }
    // IMMEDIATE, not DEFERRED: log_audit_in_tx reads the previous
    // chain hash (and the rate-limit counter) before inserting, and
    // the handler connection commits to this same file between
    // requests. A deferred read-then-write that loses that race
    // fails its upgrade with SQLITE_BUSY instead of waiting out the
    // busy_timeout at BEGIN — a counted hole in the audit trail.
    let tx = match rusqlite::Transaction::new_unchecked(
        conn,
        rusqlite::TransactionBehavior::Immediate,
    ) {
        Ok(tx) => tx,
        Err(e) => return entries.iter().map(|_| Err(e.to_string())).collect(),
    };
    let mut results = Vec::with_capacity(entries.len());
    for entry in entries {
        if let Err(e) = tx.execute_batch("SAVEPOINT kasirmu_audit_row") {
            results.push(Err(e.to_string()));
            continue;
        }
        match kasirmu_core::Store::log_audit_in_tx(&tx, entry) {
            Ok(()) => match tx.execute_batch("RELEASE kasirmu_audit_row") {
                Ok(()) => results.push(Ok(())),
                Err(e) => results.push(Err(e.to_string())),
            },
            Err(e) => {
                // Roll the failed row back to its savepoint, then release
                // the savepoint so the batch transaction stays usable for
                // the rows behind it.
                let _ =
                    tx.execute_batch("ROLLBACK TO kasirmu_audit_row; RELEASE kasirmu_audit_row");
                results.push(Err(e.to_string()));
            }
        }
    }
    match tx.commit() {
        Ok(()) => results,
        Err(e) => results
            .into_iter()
            .map(|result| result.and_then(|()| Err(format!("committing audit batch: {e}"))))
            .collect(),
    }
}

/// The target of a sink that could not open its connection: every row fails,
/// and every failure is counted.
struct Unavailable;

impl AuditTarget for Unavailable {
    fn insert(&self, _entry: &kasirmu_core::AuditEntry) -> Result<(), String> {
        Err("audit connection unavailable".to_string())
    }
}

fn count_audit_failure(failures: &AtomicU64, reports: &AtomicU64, why: &str) {
    let total = failures.fetch_add(1, Ordering::Relaxed) + 1;
    let first = total == 1;
    let due = total.is_multiple_of(AUDIT_FAILURE_REPORT_EVERY);
    if first || due {
        reports.fetch_add(1, Ordering::Relaxed);
        tracing::error!(
            total,
            "local API audit write failed; audit trail is incomplete (see StoreAuditSink::failure_count)"
        );
    } else {
        tracing::debug!(total, error = %why, "local API audit write failed");
    }
}

/// The single writer: one event at a time, in enqueue order.
async fn run_audit_writer(
    mut rx: mpsc::Receiver<AuditMsg>,
    target: impl AuditTarget,
    failures: Arc<AtomicU64>,
    reports: Arc<AtomicU64>,
    shutdown: Arc<std::sync::atomic::AtomicBool>,
    sender: mpsc::WeakSender<AuditMsg>,
    // Held for the writer's whole life; dropping it (normal exit OR
    // abort) is what balances the live-writer counter.
    _live_guard: LiveWriterGuard,
) {
    let target = Arc::new(target);
    let tx_closed = sender.strong_count() == 0;
    drop(sender); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    PEAK_AUDIT_WRITERS.fetch_max(LIVE_AUDIT_WRITERS.load(Ordering::Acquire), Ordering::AcqRel);
    loop {
        let msg = match rx.try_recv() {
            Ok(msg) => msg,
            Err(mpsc::error::TryRecvError::Empty)
                // WRITER LIFETIME. A sink is the only thing that can send;
                // once every sink is dropped, nothing can ever fill the queue
                // again, and a writer that keeps receiving would leave
                // exactly one parked "flush" behind it - the state in which a
                // blocked `record` waits forever for a drainer that no longer
                // exists. So an EMPTY channel with no senders left ends the
                // writer.
                if tx_closed =>
            {
                break;
            }
            Err(mpsc::error::TryRecvError::Empty) => match rx.recv().await {
                Some(msg) => msg,
                // Last sender dropped while we waited: the queue is drained
                // and nothing can refill it.
                None => break,
            },
            Err(mpsc::error::TryRecvError::Disconnected) => break,
        };
        match msg {
            AuditMsg::Flush(reply) => {
                let _ = reply.send(());
                break;
            }
            AuditMsg::Row(row) => {
                // Drain what is already queued behind this row into the
                // same blocking call. A flush barrier met while draining
                // is honoured AFTER the batch it queued behind — order is
                // the contract — and then ends the writer, exactly as a
                // barrier received on its own does.
                let mut batch = vec![row.0];
                let mut flush_reply = None;
                while batch.len() < AUDIT_WRITER_BATCH {
                    match rx.try_recv() {
                        Ok(AuditMsg::Row(next)) => batch.push(next.0),
                        Ok(AuditMsg::Flush(reply)) => {
                            flush_reply = Some(reply);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                let batch_len = batch.len() as u64;
                let target = target.clone();
                let write_failures = failures.clone();
                let write_reports = reports.clone();
                // `log_audit` is blocking IO; keep it off the reactor.
                let done = tokio::task::spawn_blocking(move || {
                    for result in target.insert_batch(&batch) {
                        if let Err(e) = result {
                            count_audit_failure(&write_failures, &write_reports, &e);
                        }
                    }
                })
                .await;
                if done.is_err() {
                    // The whole batch is unaccounted for, not one row of
                    // it: count every row the panicked task was holding.
                    for _ in 0..batch_len {
                        count_audit_failure(&failures, &reports, "audit writer task panicked");
                    }
                }
                if let Some(reply) = flush_reply {
                    let _ = reply.send(());
                    break;
                }
            }
        }
    }
    shutdown.store(true, Ordering::Release);
}

/// Take a lock that a panic cannot have left in a state worth refusing.
///
/// The audit writer must never panic, and a poisoned lock would turn one
/// earlier panic into a permanent audit outage — the one failure mode an
/// audit trail must not have. The guarded value is a `Connection` whose
/// usability is decided by SQLite on the next statement, not by the poison
/// flag, so recovering it here is safe.
fn unpoisoned_lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) struct AlwaysFails;

#[cfg(test)]
impl AuditTarget for AlwaysFails {
    fn insert(&self, _entry: &kasirmu_core::AuditEntry) -> Result<(), String> {
        Err("synthetic audit write failure".to_string())
    }
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
