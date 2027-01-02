<!-- Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (2 minor) · Re-audit of the 2026-10-11 pass, whose evidence is retained verbatim after the FIXED block below. · MINOR 1: §Architecture's tree listed only `queue.rs`, `pg_transport.rs`, `replication.rs`, `conflict.rs` while the closing sentence of the same block said `queue/` and `crdt/` are "the only subdirectories here" — the tree never showed either. Both added (`queue/appliers.rs` is real: `pub mod appliers;` at `platform/sync/src/queue.rs:45`); the flat-file claim itself was true and is unchanged. · MINOR 2: §Usage imports `kasirmu_core::{SyncConfig, db::Store}`; the path resolves only because `crates/kasirmu-core/src/sync_client.rs:58` defines `SyncConfig` (the crate-root re-export this stamp originally cited is gone; see the correction below), and that is now named so the next reader does not have to trust the blanket form. · The 2026-10-11 claim that the crate's own doc example mis-paths the import STILL HOLDS (`platform/sync/src/lib.rs:18`, `# use platform_sync::{SyncEngine, SyncConfig};`) and remains a code-side item, not repaired here. · VERIFIED AND LEFT ALONE at HEAD: all nine cited source files exist; `SyncEngine` (`platform/sync/src/lib.rs:143`) and `run_sync_cycle` (:594) exist; `nudge()` at `daemon.rs:797` and `pg_daemon.rs:770`; `WAKEUP_DEBOUNCE` 1_500 ms (`daemon.rs:46`) and `PG_WAKEUP_DEBOUNCE` (`pg_daemon.rs`); `DEFAULT_PG_SYNC_INTERVAL` 60 s (`pg_daemon.rs:33`); the wiring (`apps/desktop-tauri/src/commands/pos.rs:324-325`, tablet wakeup hook in `apps/mobile-tauri/src/setup_daemons.rs:295`); the crate name `platform-sync` and the `PG_SYNC_TEST_URL` harness (`tests/pg_integration.rs`, two `#[ignore]`d tests). · Correction 2026-12-31: the tablet wakeup is `install_sync_wakeup_hook(sync_daemon.wakeup_handle())` at `apps/mobile-tauri/src/setup_daemons.rs:295`, not an `Arc<Notify>` `sync_wakeup` field at `:296` as the retained prior evidence below states. · Correction 2026-12-31 (merge): `kasirmu_core` no longer re-exports `SyncConfig` at the crate root; it lives at `crates/kasirmu-core/src/sync_client.rs:58`, reached as `kasirmu_core::sync_client::SyncConfig` (see §Usage below), superseding the crate-root re-export cite above. · Prior evidence, verbatim: the 2026-08-29 stamp is retained as original evidence below. · Every anchor re-verified against the tree: all nine cited source files exist (`src/{queue,transport,replication,conflict,daemon,pg_daemon,pg_transport}.rs`, `tests/pg_integration.rs`); the §Usage snippet is correct that `SyncConfig` comes from `kasirmu_core` and is NOT re-exported by `platform_sync` (it is imported `use kasirmu_core::sync_client::SyncConfig;` at `platform/sync/src/lib.rs:59`, and `platform/sync/src/lib.rs:18`'s own crate doc example is the one place that still shows the wrong path — code-side, left for its author); `SyncEngine` (`lib.rs:143`) and `run_sync_cycle` exist; `nudge()` exists on both daemons (`daemon.rs:797`, `pg_daemon.rs:770`); the debounce is 1_500 ms on each (`WAKEUP_DEBOUNCE` daemon.rs:46, `PG_WAKEUP_DEBOUNCE` pg_daemon.rs:46); the intervals are 60–120 s randomized for HTTP (`daemon.rs:624`) and a flat 60 s for PG (`DEFAULT_PG_SYNC_INTERVAL` pg_daemon.rs:33); the wakeup arrives as a third `tokio::sync::Notify` `select!` arm (`daemon.rs:666`, `pg_daemon.rs:232`); and the wiring claim is exact — `apps/desktop-tauri/src/commands/pos.rs:324-325` calls both daemons' `nudge()` guarded by `if result.is_ok()` after `complete_sale_scoped`, while the tablet selects on an `Arc<Notify>` `sync_wakeup` field (`apps/mobile-tauri/src/setup_daemons.rs:296`). · The §Architecture tree remains illustrative (the real layout is flat `src/` files), as the prior stamp already records. · NOT re-measured: the live PostgreSQL retention/recovery contracts, which need the ignored `pg_integration` harness and a database. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:

  [Audit stamp: 2026-08-29 · docs-auditor · status: ACCURATE (1 finding repaired + 1 minor note) · F1: usage snippet used `platform_sync::SyncConfig` but SyncConfig is NOT re-exported from platform_sync — correct path is `kasirmu_core::SyncConfig` (re-exported at kasirmu_core/src/lib.rs:236) · note: the directory tree (queue/, transport/, replication/, conflict/) is illustrative — actual layout is flat src/ files queue.rs, transport.rs, replication.rs, conflict.rs (+ daemon.rs, pg_daemon.rs, pg_transport.rs) · crate is platform-sync (Cargo.toml name); SyncEngine (src/lib.rs:1518) and run_sync_cycle (lib.rs:1784) verified; offline-first + LWW conflict resolution matches implementation]
-->

# platform-sync

Offline-first sync engine for kasir.mu. Provides an offline queue, HTTP transport, push/pull replication, and last-write-wins conflict resolution.

When a retained pull anchor expires, both `SyncEngine` and the SQLite-backed
`SyncDaemon` fetch the authoritative snapshot, import it transactionally, and
reset the durable pull anchor to the server's `oldest_available` boundary — but only when that boundary is a plausible producer stamp (`recovery_anchor`, the same `anchorable_created_at` verdict page stamps get). A garbage or far-future boundary is refused with a warning and the anchor clears instead, exactly like an omitted boundary: the snapshot still imports, the next pull is a full one, and the receipt ledger absorbs replay. A poisoned boundary persisted verbatim would strand every real row behind it forever (or re-trigger expiry every cycle).
This prevents a terminal from re-fetching the same snapshot on every daemon
cycle.

The durable pull anchor only advances over plausible producer stamps. `monotonic_anchor` (the one rule the HTTP daemon, `SyncEngine`, and the PostgreSQL daemon all use) filters each page through `anchorable_created_at` — the same verdict the payload arms quarantine on — so a garbage or far-future envelope `created_at` never becomes the resume point and strands every real row behind it. The page still applies/quarantines per arm; the poison row re-serves and the receipt ledger absorbs the replay, and a poison-only first page leaves a fresh install unanchored. A poisoned anchor already durable is not preserved either: `monotonic_anchor` filters the previous anchor through the same verdict, so a plausible page stamp takes over, or the anchor clears for a full re-pull when the page carries none. Anchors are stored and compared canonicalised to UTC millisecond `Z` (`canonical_anchor_stamp`, `queue.rs:117`): offset and legacy naive spellings advance the anchor by instant, not spelling, a durable offset-spelled previous anchor is canonicalised rather than preserved verbatim or dropped, and `recovery_anchor` (`queue.rs:136`) persists the canonical boundary (garbage/far-future still clears). PostgreSQL anchor-expiry classification (`classify_anchor_expiry`, `pg_transport.rs:311`) likewise compares by instant when both stamps canonicalise, verbatim otherwise. A missing pull cursor lets this classification run, so an expired anchor still triggers snapshot recovery. Known gap: a malformed cursor (not exactly one `|` joining non-empty `created_at` and `id` — an extra separator such as `created_at|id|extra` is malformed) currently skips the classification at the live pull door, which only classifies when no cursor was supplied, so the pull restarts from the supplied anchor and can skip a pruned gap; the classifier itself treats a malformed cursor as no cursor (pinned by `malformed_cursor_still_allows_anchor_expiry_recovery`), but that arm is unreachable from `pull_updates` until the door gates on the decoded cursor. The cursor timestamp is bound as a `timestamptz` value, not text; a shape-valid cursor whose timestamp does not parse fails the pull as `SyncError::Transport` (`invalid pull cursor timestamp`) before any query, rather than resuming from a guessed point. Sub-millisecond digits truncate, so the canonical row re-serves and the receipt ledger absorbs it.

Created-at last-write-wins also compares by instant, not stamp spelling: `resolve_lww` and the no-version fallback of `resolve_version_lww` judge through `local_created_at_wins` (`conflict.rs:84`), accepting RFC 3339 any-offset and legacy naive-as-UTC spellings. A stamp naming no instant never beats a real one; equal instants and two unnameable stamps tie remote-authoritative. Far-future bounding remains the ingest gate's policy. Pinned by `created_at_lww_compares_instants_not_spellings`.

Batch sizing charges every string field, not just the payload: `estimate_item_bytes` bounds an item at `payload.len() * 6` (worst-case JSON escaping) plus the exact escaped size of each other string field (`id`, `action`, `last_error`, `tenant_id`, `created_at`, `synced_at`, `origin_terminal_id`, `sale_id`) plus a fixed 1024-byte envelope for field names, enum spellings, numbers and `null`s, against `MAX_BATCH_BYTES` (64 KiB). The non-payload fields are unbounded — a long rejection reason in `last_error`, a peer-minted id — so no constant may absorb them; an item with long string fields splits its batch earlier, never oversized.

Push-outcome application is per-item independent in `SyncEngine` too: one unwritable conflict/failed-marking row does not abort the batch — Accepted siblings are still marked synced, the tail still processes, each failure is logged, and the first error is returned after the batch so the cycle still reports the broken write while the failed row stays pending for retry. (The HTTP and PostgreSQL daemon appliers already behaved this way; this closes the `SyncEngine` twin.) A stale `Rejected` verdict likewise never flips a row that has since reached `synced`: all three platform-sync appliers (`SyncEngine`, HTTP `SyncDaemon`, PostgreSQL `PgSyncDaemon`) mark failures through `SyncQueue::mark_failed`, whose update only touches `pending`/`failed` rows, so the synced row keeps its status, `last_error`, and `retry_count`. The converse also converges: a server-held verdict — acceptance, duplicate-id replay, or conflict resolution — marks a row `synced` from `pending` **or** `failed` (`SyncQueue::mark_synced`/`mark_synced_batch`, `queue.rs:309,327`; resolution marker `queue.rs:484`), so outcome order across cycles cannot strand a landed mutation as terminally `failed`; already-`synced` is an idempotent no-op, an unknown id is `NotFound`, and a batch naming an unknown id rolls back whole rather than half-applying.

Direct-PostgreSQL push isolates each insert chunk: `push_items` writes accepted items in `PG_INSERT_CHUNK_ROWS` (1,000)-row multi-row inserts inside one tenant transaction, each chunk under its own savepoint. A chunk whose insert fails is rolled back to its savepoint and only its items are `Rejected`; earlier and later chunks still commit and their `Accepted` verdicts are durable — a poison item can no longer abort the shared transaction and silently roll back chunks already reported accepted. If the savepoint itself cannot be created, released, or rolled back to, the whole push errors (`SyncError::Transport`) and no verdicts are reported, so every item stays pending for retry rather than being marked synced over a transaction whose fate is unknown.

`SyncEngine` pull pages rebuild the materialized `stock_summary` before the anchor advances whenever the page carried a `stock.movement` that reached the applier (a tenant-quarantined movement does not count; a dead-lettered or retryable one does, and the rebuild runs even if another item left the page partially failed). The applier writes only the delta-ledger row, so without the rebuild the summary would strand stale behind an advanced anchor. A failed rebuild surfaces as the cycle error and retains the old anchor, so the next cycle re-pulls the page — the idempotency ledger absorbs the replay — and retries the rebuild. The engine also re-reads the durable `(since, cursor)` pull state immediately before advancing it and skips the write, with a warning, when it no longer matches what the page was fetched from: an operator rewind (`requeue_remote_failure` clearing `since` for a full re-pull) landing mid-pull is never clobbered by the in-flight page, pagination may finish in-memory, and the next cycle re-pulls in full. A failed re-read fail-safes the same way, matching only a genuine first-sync `(None, None)` capture. Both behaviours are parity with the HTTP and PostgreSQL daemons.

An empty pull page carrying a `next_cursor` is a garbled page — the producer only emits a cursor when a full page overflowed — and all three pull lanes surface it as a stall instead of following it: `SyncEngine` returns `SyncError::Transport` naming the empty page before applying or advancing anything for that page, the durable `(since, cursor)` anchor is retained, and the garbled cursor is never persisted as the resume point (persisting it could skip rows next cycle, and a server minting a fresh cursor per empty page would loop the cycle forever). Pages already applied and the push phase stand; the next cycle re-pulls from the retained anchor. A genuinely empty page (no cursor) remains a clean cycle. This is distinct from a non-empty page whose `next_cursor` fails to advance: `SyncEngine` and the PostgreSQL daemon remember every cursor stood on in the cycle/tick (seeded with the durable resume point), so a longer A → B → A cycle stops pagination after applying that page exactly as an immediate repeat does, surfacing `SyncError::Transport` / `last_error` instead of completing clean (an earlier anchor/apply error keeps precedence), because reporting clean would hide that every later cycle re-pulls this page while rows beyond it never arrive. All three lanes additionally compare cursor positions against the cursor the page was fetched from (`cursor_stalled`, `platform/sync/src/lib.rs:506`): a `next_cursor` at or behind the cursor sent — an immediate repeat, an A → B → A regression, or a fresh earlier cursor per page that no revisit ever names — surfaces the same non-advancing-cursor error after that page applies (the HTTP daemon, pulling one page per tick, relies on this stateless comparison across ticks and restarts; an earlier anchor error keeps precedence). Positions compare as canonical `(created_at, id)`, so an offset spelling of an earlier instant cannot sort past a later `Z` stamp; a cursor that does not parse as a position stalls only on exact repeat.

The PostgreSQL-backed `PgSyncDaemon` follows the same recovery contract: it
checks the remote retention watermark, fetches reference data directly from
the PostgreSQL tables when the durable anchor has expired, imports it through
the shared typed importer, and resets the anchor only after a successful
import. PostgreSQL deployments use a dedicated sync database rather than the
HTTP snapshot endpoint.

Snapshot user rows never reactivate a locally trashed user. The snapshot carries no `deleted_at`, so both snapshot writers (core `sync_pull` and this crate's `import_snapshot`) force `is_active = 0` when the conflicting local row is tombstoned, while profile fields still sync and the preserved local PIN hash is untouched. A pull is not a restore door; only an explicit restore clears a tombstone.

A snapshot tax rate whose validity window cannot be honoured — a present bound that is not a real `YYYY-MM-DD` business date, or an exclusive end at or before the start — is skipped with a warning by both snapshot appliers (core `sync_pull` and this crate's `import_snapshot`, through the one shared `foundation::tax::snapshot_tax_window_is_applicable` rule); the local copy, if any, keeps its window, since importing an unparseable window would silently disable the rate.

Snapshot identities must be canonical or the whole snapshot refuses before any row lands, in both appliers (core `validate_snapshot` and this crate's `import_snapshot`, through the shared `foundation::first_noncanonical_reference`): product `id`/`sku` and any present `category_id`/`store_id`, tax-rate `id` and any present `legal_entity_id`/`location_id`, and user `id`/`username`/`role_id`. A present-but-blank, whitespace-padded, or control-bearing identity names no stored row — a padded `store_id` is neither NULL-global nor its store, and a padded tax scope exact-match-misses the applicability probe so the rate would silently skip — so it refuses (`snapshot <row> has noncanonical <field> '<value>'`; `SyncError::Replication` here, `CoreError::Internal` in core, `3c9a2b98d`) instead of landing verbatim, failing FK-opaque, or being skipped while the import reports success. Absent optional references stay legitimate (uncategorised product, global-catalog row, unscoped tax rate), and interior whitespace is not refused by this check.

A barcode reassigned between two products in the same snapshot (a swap, or a move whose donor row is also in the snapshot) imports cleanly in this crate's `import_snapshot`: the barcodes of the rows the snapshot rewrites are released inside the import transaction before any upsert runs, so snapshot order cannot collide with the UNIQUE barcode index and poison every retry of the same baseline; a later failure rolls the release back with the rest. The release is scoped to the tenant the upsert targets, so another tenant's row sharing the SKU keeps its barcode. A barcode held by a row outside the snapshot is not touched — that collision still refuses the import rather than stealing the slot.

### Real PostgreSQL integration checks

The crate includes ignored integration tests for the PostgreSQL retention and
snapshot contracts. They use a disposable database and do not run as part of
the normal unit-test suite:

```text
docker run --name kasirmu-pg-sync-tdd --rm -d \
  -e POSTGRES_USER=ozsync -e POSTGRES_PASSWORD=ozsync \
  -e POSTGRES_DB=ozsync -p 127.0.0.1:15432:5432 postgres:16-alpine

PG_SYNC_TEST_URL=postgresql://ozsync:ozsync@127.0.0.1:15432/ozsync \
  cargo test -p platform-sync --test pg_integration -- --ignored --nocapture
```

The harness verifies real PostgreSQL `MIN(created_at)` anchor expiry,
boolean/timestamp decoding in snapshots, and that credential verifier
material is absent from the typed snapshot. The disposable container must be
removed by the caller after the run (`docker stop kasirmu-pg-sync-tdd`).

## Architecture

```
platform/sync/
├── queue.rs          — Local change log (wraps kasirmu-core offline_queue table); queue/ holds its helpers
│   ├── appliers.rs   — Remote-item appliers shim over appliers_{envelope,payloads,refund,sale,stock,validation}.rs
│   └── legacy_apply.rs — deprecated non-atomic apply_remote mirror (split 2026-12-25); production uses apply_remote_atomic_full in queue.rs
├── pg_transport.rs   — HTTP/PG client for communicating with the remote sync server
├── replication.rs    — Push + pull orchestration
├── conflict.rs       — Conflict resolution strategies (LWW initially); crdt/ holds the CRDT types
├── lib.rs            — crate root / SyncEngine
├── daemon.rs         — HTTP sync daemon (wakeup, tick)
├── pg_daemon.rs      — PostgreSQL sync daemon
├── transport.rs      — HTTP push/pull client
├── image_push.rs     — product image push
└── crdt/             — CRDT types (clock_store, delta_mutation, lamport, push_stamp, version_vector)
```

These are flat files, not directories: `transport/` never existed as a path (`transport.rs` is the HTTP client; `pg_transport.rs` is the PG-side transport), and `queue/` and `crdt/` are the only subdirectories here.

Entity families sync through the queue/appliers path, including locations (`location.created`/`location.deleted` are envelope-keyed; `location.updated` is unkeyed like settings and carries a whole-profile payload), so cloud materialization can count locations against the plan quota. A differing `location.created` or `location.updated` delivery — a different incarnation, or the same version stamp with different name/address/tax_id/currency/timezone — conflicts instead of being replay-suppressed, keep-first, or overwritten (both queue and legacy apply paths, and the receipt gate on redelivery); identical, stale same-incarnation, and newer same-incarnation deliveries stay benign, and a receipted `customer.erased` whose scrub is still owed — row present with `erased_at` null or identity fields restored — scrubs despite the receipt; a scrubbed tombstone or absent row stays a benign skip.

## Usage

```rust
use platform_sync::SyncEngine;
use kasirmu_core::{db::Store, sync_client::SyncConfig};

let engine = SyncEngine::new(config);
let result = engine.run_sync_cycle(&store).await?;
```

`SyncConfig` is re-exported by neither `platform_sync` nor the `kasirmu_core`
crate root; it lives in `sync_client`
(`crates/kasirmu-core/src/sync_client.rs:58`), reached as
`kasirmu_core::sync_client::SyncConfig`.

## Event-Triggered Wakeup (SYNC-EW)

Both `SyncDaemon` and `PgSyncDaemon` expose a `nudge()` method that signals the
run loop to wake up immediately and run a sync tick, instead of waiting for the
next periodic interval (60–120 s for HTTP, 60 s for PG).

```rust
// From any Tauri command that has AppState:
state.sync_daemon.nudge();
state.pg_sync_daemon.nudge();
```

The run loop listens on a `tokio::sync::Notify` as a third `select!` arm. After
the notifier fires, the daemon sleeps a 1.5 s debounce window to coalesce rapid
bursts (e.g. barcode-scan batch) before running a single sync cycle.

**Offline resilience:** `nudge()` is fire-and-forget. If the daemon cannot reach
the server the item stays in `offline_queue` and the normal exponential backoff
handles retry — the wakeup path does not change failure handling.

**Wiring:** `apps/desktop-tauri/src/commands/pos.rs` calls `nudge()` after a
successful `complete_sale_scoped`. The tablet sync daemon owns the wakeup handle (`sync_daemon.wakeup_handle()`, installed via `install_sync_wakeup_hook` in `apps/mobile-tauri/src/setup_daemons.rs`); the hook is replaceable, so a second in-process configure retargets Android WorkManager nudges to the new daemon instead of the replaced one, and a nudge arriving before setup installs the hook is a no-op. Commands nudge it via `SyncDaemon::nudge`.

A `payment.recorded` consumed before its sale arrives is receipted without
a payments row; redelivery after the sale lands applies the owed tender
exactly once, and redelivery while the sale is still absent stays
suppressed.

A `refund_sale` consumed before its sale arrives credits stock and is
receipted without a refunds row; redelivery after the sale lands applies the
owed refunds-row, loyalty, spend, and audit half exactly once without
re-crediting stock, and redelivery while the sale is still absent stays
suppressed.

Every pull lane — the HTTP daemon, the PostgreSQL daemon, and SyncEngine — refuses a pulled item claiming a tenant other than the one the pull is scoped to (the trimmed license.tenant_id, else the tenant on this install's own queued work; an install with neither compares against nothing). The item never reaches the applier, which resolves products by bare SKU under the local tenant: it dead-letters on the first attempt with the tenant mismatch named and its payload retained, same-tenant siblings in the page still apply, and the pull anchor advances past it. If recording the quarantine itself fails, the anchor is retained so the page re-pulls instead of advancing past an unrecorded refusal. A push conflict whose server item names a different tenant than the local
item — or a malformed tenant (blank/padded/control) — is never resolved:
the local item stays pending and the server item dead-letters on first
failure with its payload retained, the same preserve-and-quarantine shape
as an unknown action. The conflict resolver likewise refuses a tenant
mismatch on its own, so no strategy can let a foreign item win or merge
its delta into a winner stamped with the local tenant.

The same preserve-and-quarantine shape covers the server item's stamp:
`apply_push_conflict` gates `created_at` before dispatch, whichever
strategy would have decided. A stamp that is not a producer timestamp
(garbage, empty, month-99 spellings) or lies beyond the 24h future bound
(`OZ_SYNC_MAX_FUTURE_SKEW_HOURS`) never resolves — the local item stays
pending and the server item dead-letters on first failure with its payload
retained, recoverable by operator requeue once the producer clock or
tolerance is fixed. A far-future local stamp is deliberately ungated; it
is this terminal's own clock.

Winner identity is the whole item, never the id alone: a remote winner carrying the local row's id (the server echo with a newer payload) still counts as remote-won and applies; a winner identical to both sides is the identical-item replay and counts as local; a winner equal to neither is the merged row and enqueues for the next cycle. A remote-won conflict winner is receipt-checked before it applies, exactly
as on the pull lane: if the winner's item id or effect key is already in
`sync_applied_items` — pulled earlier under another item id, or the same
winner presented to a second resolution — the resolution records only the
delivery and does not re-apply the effect, so a receipted sale never deducts
twice and a flat stock delta never lands twice. Divergent same-identity
content still conflicts, and an effect still owed (an absent-sale payment or
refund whose sale has since landed, a pending finalize, an active void)
still applies despite the receipt. A merged winner presented twice (duplicate push outcome, or engine and daemon both applying the conflict each fetched) enqueues the union once: identity is tenant + action + canonical payload, so a pending or already-synced row carrying the same union suppresses the re-enqueue, while a `failed` row proves nothing landed and never suppresses the recovery enqueue; another tenant's identical union is that tenant's effect and still enqueues. The winner is validated before the check, so an unusable winner refuses exactly as the enqueue door refused it.

A `crdt_delta` envelope side that is itself an envelope (an old row from before the conflict depth guard, or a peer that wrapped a merge twice) flattens recursively on pull, at every slot (`local`, `remote`, each `extra` entry, legacy `local_extra`/`remote_extra`, and the residual side): inner deltas are applied, never silently dropped or quarantined whole with their valid siblings. Null sides are skipped at every level, exact duplicates collapse across levels keeping first occurrence, and a non-array `extra` at any level refuses the whole envelope before any side lands. Flattening also makes the ADR-78 effect key name the same union nested or flattened, so a replay in the other shape dedupes instead of double-applying. Canonical JSON is value-canonical for numbers too (ADR-78 §6): integers verbatim, integral floats folded to the integer they equal, exactness-checked — a float-respelled redelivery hits its receipt, non-`crdt_delta` envelope sides dedupe by canonical form so a respelled duplicate side collapses instead of applying twice, and `resolve_stock_crdt` dedupes its own leaves by the same canonical identity (recursive key sort, integral-float fold, exactness-checked), so a respelled or key-reordered stock-delta replay collapses instead of double-applying as a second leaf. `SyncQueue::enqueue_dedup_for_tenant` identity is the canonical payload, not parsed-JSON equality: a pending row for the same action and tenant whose payload canonicalises to the same bytes — key order, escapes and integral-float spelling (`10.0` vs `10`) all fold — dedups to `Ok(None)`, so a respelled legacy or relayed row never queues the same effect twice. A pending row that fails enqueue validation (unparseable or non-object) is skipped, not matched.

The typed `merge_deltas` contract (`crdt/delta_mutation.rs`) is not the live queue path — `resolve_stock_crdt` still is — but its merge is commutative: copies of one `movement_id` that disagree resolve to the canonical copy under the total content order (`clock`, `sku`, `quantity`, `terminal_id`) on every replica, the id is reported in `MergeOutcome::divergent` (a subset of `duplicates`) instead of being absorbed as a benign replay, and `applied` sorts by `(clock, movement_id, sku, quantity, terminal_id)`. `DeltaMutation` identity is exact at every door: `try_from_json` and direct serde deserialisation refuse a missing field, a blank `movement_id`/`sku`, a `terminal_id` (or `clock.terminal_id`, which deserialises through `LamportClock`) that is empty or carries whitespace/control characters — never trimmed, never kept padded-verbatim — and any `terminal_id` that does not equal `clock.terminal_id`; unknown extra fields are ignored, and a padded non-blank `movement_id`/`sku` is kept verbatim. Pinned by `empty_terminal_id_fails_closed`, `empty_clock_terminal_id_fails_closed`, `delta_wire_rejects_malformed_terminal_id_like_its_clock`, `delta_wire_rejects_terminal_id_mismatch_with_clock`, `direct_serde_rejects_terminal_id_mismatch_with_clock`.

Terminal identities are exact everywhere: empty, whitespace-bearing (padded/interior), or control-bearing ids refuse on the wire (`LamportClock`/`VersionVector` deserialisation, whole value) and **panic** at the in-process doors (`LamportClock::new`/`with_counter`, `VersionVector::tick`/`record`, `DeltaMutation::new` on a malformed or clock-mismatched terminal identity — pinned by `delta_constructor_rejects_terminal_id_mismatch_with_clock` — including `record(malformed, 0)`), since a malformed own identity is a programming error, not peer data. A malformed identity handed to `PgTransport::with_terminal_id` degrades to no self-origin filter (unfiltered pull) rather than filtering on a name no producer mints. Pinned by `constructors_reject_malformed_terminal_identity`, `tick_rejects_malformed_terminal_identity`, `record_rejects_malformed_terminal_identity`, `pg_transport_identity_builder_rejects_malformed_values_like_vector_stamping`.

A `product.created` redelivery is compared against the stored product even when its effect receipt (`product:<sku>:create`) already exists (`refuse_conflicting_redelivery` in `platform/sync/src/queue/appliers_sale.rs`, `3fd2ff8e3`). The receipt proves a create landed, not that this delivery describes the same product: a same-SKU redelivery whose name (trimmed), price, currency (normalised), category, barcode, or carried product type differs from the stored row refuses with `CoreError::Conflict` on `product`/`sku` — permanent, so it dead-letters for operator resolution instead of being receipt-suppressed while terminals keep selling at divergent prices. An identical redelivery stays a benign receipt skip, a redelivery whose product row has since been deleted stays suppressed (it does not recreate the product), and a present-but-malformed optional field (`category_id`/`barcode`/`product_type`) refuses as payload drift rather than being suppressed with the delivery. `initial_stock` is not compared, matching `create_product_if_absent_with_tx`. The queue door also refuses a `product.created` whose `sku` or present optional identity (`category_id`/`barcode`/`product_type`) is blank, whitespace-padded, or control-bearing (`refuse_empty_identity`, the shared pull-arm identity gate, `7fad59508`): an interior control exact-matches nothing a producer minted, and a control-bearing `category_id` would otherwise fail the foreign key as a transient error that burns retries instead of quarantining as permanent payload drift. Interior space remains accepted, as a spaced SKU is mintable at the product door.

A `refund_sale` redelivery under an existing refund id is compared line-by-line in aggregate, not just by header: stored `refund_lines` and payload lines are summed by `(sale_line_id, sku, currency)` over quantity and `line_minor`, so reordered or re-split lines are a benign replay, while lines crediting a different SKU or claiming different line money refuse with `CoreError::Conflict` on `refund`/`lines` — permanent, dead-lettering for operator resolution with the first credit standing (`refund_already_applied` in `platform/sync/src/queue/appliers_refund.rs`, `7e7d914da`). `unit_minor` and `location_id` are not compared; a refund consumed before its sale (no stored row) compares nothing and keeps the absent-sale contract above.

Known hazard, pinned by test (`7c2866b57`): a legacy `complete_sale` payload with no `sale_id` field carries no effect key, so the same payload redelivered under a fresh item id deducts stock again; a present-but-empty `sale_id` already refuses. Until pre-field payloads are extinct this arm cannot dedupe, and the extinction decision is still open.

> last audited 29-12-26 by docs-auditor
