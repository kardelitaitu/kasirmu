# kasirmu-lan

Headless LAN event transport. It broadcasts domain events to KDS tablet peers
over TCP and carries the multi-terminal KDS state sync.

- **Package:** `kasirmu-lan` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Wiring status: implemented and wired** — the desktop serves it, the tablet dials it

## Purpose

Tablets and the register must see the same kitchen state without a cloud round
trip. This crate owns the TCP listener, the per-peer offline buffers and the
noise-psk-v2 transport. It has no Tauri, windowing or GUI dependency, so a headless binary
can drive it.

**Who starts it:** the desktop shell starts it on every launch
(`apps/desktop-tauri/src/lib.rs`), through
`platform_startup::spawn_daemon("LAN event forwarder", forwarder.run())`, and
subscribes three event-bus handlers: `sale.completed`, `order.course_fired` and
`kds.sync`.

**Who consumes it:** the tablet. `apps/mobile-tauri/src/lib.rs` builds a
`LanClientConfig` and calls `start_lan_client`, parking the returned
`LanClientHandle`.

## Public surface

| Item | What it is |
|---|---|
| `LanEventForwarder` | Construct with a bind address and an optional PSK. `handle()` yields a cloneable `LanForwarderHandle`; `run()` spawns the accept loop. |
| `start_lan_client` / `LanClientConfig` / `LanClientHandle` | The tablet side. |
| `SaleCompletedHandler`, `CourseFiredHandler`, `KdsSyncHandler` | Event-bus bridges. |
| `KdsDiscoverResponse` | KDS discovery payload. |
| `kds_sync` module (re-exported) | Typed events, station-scoped delivery, reconnect snapshots. |
| `replay` module | The per-peer offline buffer. |

## Invariants

- KDS `device_id` and each `station_id` must be exact minted identities. Blank, padded, interior-whitespace, or control-character values are dropped, never trimmed into a binding or station scope; a dropped device id binds nothing and shares no replay queue. CRDT tenant comparison treats blank stamps as unstamped and trims surrounding whitespace before comparing. Size is capped the same way on both sides: the peer binds a `device_id` of at most 128 bytes and the first 64 station ids of at most 128 bytes each (empty/oversized entries dropped before the 64 cap, never truncated), and the client normalises its discover to exactly that shape before sending (`build_discover_str`, warn-logged when it drops a non-empty id or any station entry; an empty `device_id` is dropped silently) so an oversized config can no longer produce an undeliverable discover that wedges every reconnect; padded/control spellings within the caps are still dropped by the peer, not the client.

- **Station-scoped KDS delivery does not fail open on padding.** A station-scoped peer receives a scoped `kds.*` event only when its station id or device id matches the event's `stations`; an empty `stations` list is broadcast-intent, and legacy/unparsable lines still fail open to every peer. Surrounding whitespace on the wire line does not lose the scope: `event_station_scope` trims the line before the tag-prefix check, mirroring `LanEvent::parse`, so a whitespace-padded grill ticket is never delivered to the fry station.
- **Raw LAN lines are classified by tag or payload shape, never by substring.** The desktop forwarder serialises `CourseFired` / `SaleCompleted` verbatim, so neither genuine payload carries its event name. On the tablet, `classify_raw_lan_event` (`apps/mobile-tauri/src/lan_raw_event.rs`) accepts an exact `type` tag (`order.course_fired` / `sale.completed`), consulting `event` only when `type` is absent; an unrecognised tag falls through to shape. Untagged, a course frame needs a non-blank `sale_id` and `course_id` plus an `items` array, and its optional fields, when present, must be producer-shaped — `store_id` absent, null, or a clean identity, and `display_number` absent, null, or an integer ≥ 1; a malformed optional makes the frame not a course frame — and a sale frame needs a non-blank `sale_id`, a `line_items` array, a numeric `total_minor` and a non-blank `currency` (course shape wins if both match; arrays may be empty). A course frame emits the full payload as `kds:course-fired` and then `kds:orders-changed`; a sale frame emits only `kds:orders-changed`. Anything else — malformed or non-object JSON, an incomplete shape, or a payload merely mentioning an event name in a note or product name — emits nothing.
- **KDS ingress is vetted whole-ticket.** The tablet refuses a placed
  ticket with no items, any line `qty < 1`, quantities overflowing i64, a
  line whose `kds_order_id` names another ticket, two lines sharing
  one id, or a line id already resident on the board under a different
  ticket (a residency lookup that fails also refuses; carrying its own
  resident lines is the normal re-place refresh and applies). A
  discovery-snapshot ticket is refused on the same line rules, including
  the resident-line rule whether or not the resident ticket is in the
  batch, a header `item_count < 1`, or a trim-blank header `items_summary` (header-only legacy tickets with a
  positive count pass; the header need not equal the line sum); a ticket
  id appearing twice in one discovery snapshot, or one line id carried
  by two different tickets in one snapshot, refuses both copies/tickets,
  while unambiguous tickets in the batch still apply. On desktop and
  tablet, a line-scoped `kds.order_recalled` (`line_item_id: Some(..)`,
  blank included) is refused with a warning rather than escalated to a
  whole-ticket recall — there is no line-recall writer yet;
  `line_item_id: None` recalls the whole ticket. A `kds.line_item_bumped`
  on either shell (desktop uplink, per open store; tablet) whose line
  does not belong to the named ticket (blank or unknown included) is
  likewise refused, never applied wherever the line id lives.
- **KDS queue snapshots are replaced only whole.** On the desktop, both the
  uplink snapshot rebuild and the queue-cache refresh keep the previous
  snapshot on any partial read (unreadable store, failed line or station
  query, no open store); a ticket is never published line-less or
  broadcast-routed because a read failed, and a genuinely empty queue from
  fully-read stores still clears the cache. The uplink rebuild is also
  refused whole, keeping the previous snapshot, when a ticket id appears
  twice, one ticket carries a line id twice, or any ticket, line, or
  station id is malformed (empty, whitespace-bearing, or
  control-character). The queue-cache refresh is likewise refused whole,
  keeping the previous snapshot, when any ticket, line, or station id in
  the refreshed set is malformed. In the queue-cache refresh, an
  ambiguous cached entry — a ticket id cached twice, a cached ticket
  carrying a line id twice, a cached line whose `kds_order_id` names
  another ticket, or one line id resident on two cached tickets (both
  carriers) — is a cache miss, never a reuse: it is dropped and re-read
  from the current store. Every committed desktop kitchen transition
  refreshes that cache — status change, create-from-sale, line-item bump,
  and item replacement (`update_kds_order_items_scoped`, which re-reads the
  replaced order dirty so a reconnecting peer is served the new summary,
  item count, and line rows, not the pre-replacement ticket). The refresh
  is best-effort: if it fails, the previous snapshot stays and the command
  still reports the committed transition, so the snapshot can lag until
  the next transition refreshes it.
- **Loopback by default.** `lan_server.bind` defaults to `127.0.0.1`.
  `0.0.0.0` is refused unless a non-empty `lan_server.psk` is also set.
  An absent `lan_server.bind` and an unreadable one both fail closed to
  loopback, but they are not the same operator state: absent is a deliberate
  loopback-only install, while a failed settings read is error-logged
  (`lan_server.bind could not be read; treating it as unset and refusing any
  external bind`),
  `resolve_lan_bind_read` (`apps/desktop-tauri/src/setup_lan.rs:398`),
  because a configured external bind may exist and LAN peers just lost
  their listener.
- **Only noise-psk-v2 serves.** The v1 selector (`0x01`) and the legacy JSON
  hello (`{`) are refused with upgrade warnings; nothing serves them any more.
  V2 derives its key via Argon2id over the passphrase and the announced salt
  (`PskV2Config`). The announced salt is unauthenticated, so derivation is
  trust-on-first-use only until a session proves possession of the derived
  PSK (a decrypted first frame): then the salt is pinned for the
  life of the client process, a different announced salt is refused before
  any Argon2id derivation, and a legitimately re-provisioned store is picked
  up on client restart. Argon2id therefore runs once per announced salt
  before proof, and once per store salt thereafter — never per reconnect,
  and never for fake-server salt churn once a salt is proven.
- **An undecryptable first Noise frame drops the peer.** In the discovery
  phase, a first frame that fails to decrypt or is not UTF-8 ends the
  connection before any broadcast or replay streaming; a silent peer
  (timeout) and a decryptable non-discover frame still proceed to streaming.
  A peer that did ask for discovery but whose discovery response cannot be
  sent (encryption/framing refusal, e.g. a snapshot past the Noise frame
  cap, or a failed/timed-out write) is likewise dropped rather than
  streamed replay/broadcasts while it waits for an answer that will never
  come.
- **First frame is classified, not assumed.** On both transports the
  first frame/line after discover is delivered as what it is —
  discovery response, event, or skipped empty/ping — so a replayed or
  live event racing the discovery response is never eaten.
- **Replay is device-keyed, bounded, and merged in insertion order.** A reconnecting tablet dials from a new
  ephemeral port, so the queue is keyed by `device_id` when the peer presents
  one; the exact-address queue is claimed alongside it. Both queues drain in
  one merged pass in global insertion order (`drain_merged`), never
  address-queue-first, and each line keeps its origin key so a failed replay
  re-buffers under its own queue. Retention is capped twice: 1,024 events per queue and 8,192 total,
  drop-oldest, with a `tracing::warn!`. The newest live session owns buffering
  for its claim keys (`claim_session`): a superseded same-device session's
  failed live write is dropped rather than double-buffering an event the
  fresh session received live, while re-buffering lines it exclusively
  drained for replay is not gated.
- **Oversized events are dropped, never buffered.** An event past the
  transport cap can never be delivered to that peer — Noise plaintext
  over 65,519 bytes (the 65,535-byte frame cap minus the 16-byte tag),
  or a plain line of 65,535 bytes or more (the newline counts, so
  65,534 bytes is the largest carryable plain payload). Such an event is
  dropped with a `tracing::warn!` naming the peer and byte count, at
  replay flush, in the live broadcast loops, and on the client uplink
  alike (an oversized uplink is dropped, never a disconnect; the
  session and queued lines survive); the queue behind
  it still flushes and the connection stays up. Buffering it instead
  would park an undeliverable line at the head of the replay queue and
  wedge every reconnect behind it. Carryable lines that fail
  transiently still buffer for replay as before.
- **The handshake runs inside the spawned task**, so the accept loop cannot be
  blocked by a slow peer.
- **Table leases refuse stale replays.** A same-terminal claim stamped
  strictly before the live lease's `acquired_at` (a queued frame from a
  prior epoch landing after re-claim) is refused, leaving holder, cart,
  and expiry untouched; an equal stamp renews and a newer stamp
  replaces. A release is refused only when its `released_at` predates
  `acquired_at` by more than 2 seconds — within that tolerance the
  release clears the lease, absorbing stamp truncation and modest clock
  jitter. An unparseable stamp proves no ordering and blocks neither *at the tracker*; both shells' receive arms refuse such frames whole before the tracker sees them (ADR-85).
- **Dropping the last `LanClientHandle` clone ends the client.** Handle
  drop without `stop()` is a shutdown, not a leak: the client task exits
  whether it is connected or sleeping in reconnect backoff, instead of
  redialling with no backoff or spinning its read loop
  (`crates/kasirmu-lan/src/client.rs:278,413,503`). `stop()` remains the
  explicit form.
- `#![deny(unsafe_code)]` at the crate root.

## How to test

```bash
cargo test -p kasirmu-lan
cargo test -p kasirmu-lan --test crdt_replication_tests
cargo test -p kasirmu-lan --test reconnect_snapshot_tests
```

## Related

- [`apps/mobile-tauri/README.md`](../../apps/mobile-tauri/README.md) — the tablet client.
- [`crates/kasirmu-core/README.md`](../kasirmu-core/README.md) — the event types it broadcasts.
- Decision **D6** (2026-09-30) kept this crate: *unwired-but-implemented is kept and labelled honestly.* It is wired now, so the label stays for the audit trail.
