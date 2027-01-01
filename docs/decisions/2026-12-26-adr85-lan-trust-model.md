---
num: 85
area: security
title: "ADR-85: LAN trust model - the PSK is the shop boundary, identity inside it is asserted"
status: ACCEPTED (2026-12-26) - G2 ruling; v1 removed and loopback PSK required by owner ruling 2026-12-26; per-terminal identity open
---

# ADR-85: LAN trust model

**Status:** ACCEPTED (2026-12-26) - records implemented posture; amended same day (D1/D2/Q2/Q3 ruled); open questions marked
**Date:** 2026-12-26
**Owner:** the owner (ruling); LAN lane owns enforcement
**Related:** ADR-40 (multi-terminal peer model), ADR-84 (unified threat model),
crates/kasirmu-lan/src/noise.rs, crates/kasirmu-lan/src/peer.rs,
crates/kasirmu-lan/tests/identity_binding_tests.rs
**Tags:** security, lan, noise, psk, peer-identity

---

## 1. Context

Terminals in one shop talk over the local network for discovery, table leases, KDS and
delta broadcast. The G2 ruling set the trust boundary at the shop: a pre-shared key
separates shop terminals from everyone else on the network. That ruling lived in code
comments and findings-register prose; this record makes it a decision with named
consequences, including the parts that are weaker than they look.

## 2. Decision

**D1 - One transport: noise-psk-v2 only.** The only PSK transport is
Noise XXpsk3 (Noise_XXpsk3_25519_ChaChaPoly_SHA256) with the v2 selector
(0x02). The legacy cleartext hello is refused, and **noise-psk-v1 (0x01)
serving was removed 2026-12-26 by owner ruling**: its SHA-256 PSK
derivation is offline-brute-forceable from one captured handshake. A v1
peer is refused with an upgrade message and must update and re-pair;
there is no fallback in either direction. Frames are length-prefixed and
capped at the Noise maximum. Reads are cancellation-safe: a half-arrived
frame interrupted by the discovery deadline, a broadcast/heartbeat, or an
uplink resumes as the same message on the next read rather than desyncing
framing or truncating to its suffix; errors are terminal and reset the
partial state.

**D2 - Key derivation and identity material.** The 32-byte Noise PSK is
Argon2id (OWASP floor m=19MiB, t=2, p=1) over the passphrase with a
per-store random salt, bound with the version tag into the handshake
prologue. The salt is public material: the responder announces it before
message 1 so a terminal holding only the passphrase (the tablet)
auto-provisions v2 with no pairing step; substituting a salt only breaks
the handshake, since deriving a matching PSK still requires the
passphrase. Each device presents its **own** static keypair (persisted
sealed; the tablet's is generated once and sealed in its settings), so a
peer key can be pinned (`lan_server.noise_v2.pinned_peers`); enrolment is
open until the operator pins. The passphrase itself never crosses the
wire.

**D2a - PSK required on loopback too.** Plain (non-PSK) sessions do not
exist in the shipped desktop shell. With no operator PSK configured, the
desktop auto-provisions a random loopback passphrase sealed in its own
setting (`lan_server.loopback_psk`, separate material slot) — no UX step,
and it never enables an external bind, which still requires an
operator-set PSK. No own terminal dials loopback (the tablet is a LAN
peer), so this breaks only unauthenticated local processes, which was
the point: a plain loopback session gave any local process event/snapshot
read plus uplink under a self-asserted device_id. Material that cannot
be provisioned fails closed (peers refused), never plain. Legacy
installs get the same auto-provisioning on first start after upgrade;
there is no legacy plain mode to opt back into.

**D3 - Identity inside the boundary is asserted, then bound.** A peer's device_id is
self-declared at discover. From that moment the connection is bound to it: uplink
events may claim only that identity across terminal_id, requester_terminal_id and
origin_terminal_id, malformed claims are dropped, and a peer that bound no identity
may make no identity claim at all. A PSK holder therefore cannot, mid-connection,
release another terminal's table lease or broadcast deltas under another terminal's
id - but it can connect afresh and assert that id first. Initial impersonation inside
the shop boundary is accepted residual risk, not a solved problem.

On the desktop, replicated lease transitions are announced to the UI (`tables:lock-acquired` / `tables:lock-released`) only when the lease tracker accepts them: a refused acquire never shows the refused terminal as holder, and a non-holder release never clears the holder's conflict warning on screen. Refused transitions are warn-logged and announce nothing.

The same accepted-only rule governs every other announcement surface. On the desktop, a parseable table-lease uplink frame is re-broadcast to peers only after the tracker accepts it (`uplink_rebroadcast_deferred`, `apps/desktop-tauri/src/setup_lan.rs:681`); refused acquires and foreign releases reach neither the UI nor peers. A lease frame whose stamp is not believable against this clock — unparseable as RFC 3339, before the 2000-01-01 stamp floor, or more than 300 seconds ahead of the receiver, `acquired_at` on an acquire and `released_at` on a release, table-keyed or cart-keyed — is likewise refused whole before the tracker judges it (`stamp_believable`, `apps/desktop-tauri/src/setup_lan.rs:817`; `apply_uplink_table_lease`/`release_tracked_lease`, `apps/desktop-tauri/src/setup_lan.rs:901,1045`): the tracker fails open on an unparseable stamp, so a garbled acquire would install a lease whose epoch both ordering guards fail open against and a garbled release would clear a lease it cannot prove it belongs to, while a far-future acquire would install an epoch the holder's real-stamped renewal and release both lose against, wedging the table to TTL, and a far-future release replayed after a re-claim would clear the newer lease; refusing installs, announces, and re-broadcasts nothing and leaves any live lease and its epoch untouched, and a future-dated holder renewal is refused the same way. An acquire whose present `held_cart_id` is not in producer identity shape (blank, padded, or control-carrying) is likewise refused whole, since the cart key is matched verbatim downstream and a garbled one would squat uncheckably. Other frames — including a table frame this build cannot parse, which a newer peer may still understand — keep the immediate raw re-broadcast. A parseable table-claim request is deferred the same way and announced (`tables:claim-requested`) and re-broadcast only when it is plausible — `table_id` and `requester_terminal_id` in producer identity shape (non-empty, no whitespace or control characters) and a believable `requested_at` under the same floor/+300-second bound (`table_claim_should_announce`, `apps/desktop-tauri/src/setup_lan.rs:804`); an implausible claim is warn-logged and reaches neither the UI nor peers. The tablet mirrors the same plausibility verdict for announcement, including a believable `requested_at` under the same floor/+300-second bound (`table_claim_should_announce`, `apps/mobile-tauri/src/setup_lan.rs:761`): a garbled, pre-floor, or far-future claim announces nothing there either, whatever relayed it. The tablet likewise refuses a replicated table-status frame whose `occurred_at` does not parse whole before apply (warn-logged, moves and announces nothing; `table_status_stamp_may_apply`, `apps/mobile-tauri/src/lan_table_status.rs:30`), so the garbled-stamp wedge the desktop refuses cannot land on the tablet either; parseable stamps keep core's freshness rule, including its five-minute future clamp. The tablet keeps its own lease-tracker replica (`apply_table_lease_event`, `apps/mobile-tauri/src/lan_table_lease.rs:72`) and announces only transitions that replica accepts, and a replicated lease frame whose `acquired_at`/`released_at` stamp is not believable against this clock — unparseable, before the 2000-01-01 floor, or more than 300 seconds ahead of the receiver, the desktop bound — is refused whole before the replica judges it (`stamp_believable`/`apply_table_lease_event`, `apps/mobile-tauri/src/lan_table_lease.rs:62,72`, behind the parse-and-cart judge `apply_judged_table_lease_event`, `apps/mobile-tauri/src/setup_lan.rs:785`), announcing and freeing nothing and leaving any live lease to TTL, so a future-dated release replayed after a re-claim cannot clear the newer lease; a replicated acquire whose present `held_cart_id` is blank, padded, or control-carrying is likewise refused whole (an absent cart stays legitimate), so it cannot squat under a cart key no tab checks and no cart-keyed release can match; the display-only `terminal_label` is the exception - a present-but-blank, padded, or control-carrying label is dropped to absent (the UI falls back to `terminal_id`) on both the live acquire and the discovery snapshot, and the lease still installs and refuses rivals, since refusing a lease over a display field would leave the table reading free while the holder edits (`clean_terminal_label`, `apps/mobile-tauri/src/lan_table_lease.rs:41`; a renewal likewise drops a previously legitimate label rather than retaining it); a live acquire on either shell announces the granted TTL, not the wire value — a zero wire TTL defaults to 300,000 ms and an over-long one clamps to the 600,000 ms ceiling, so the UI never counts a lease the tracker does not hold (`apply_table_lease_event`, `apps/mobile-tauri/src/lan_table_lease.rs:72`; `apply_uplink_table_lease`, `apps/desktop-tauri/src/setup_lan.rs:901`); a same-terminal acquire stamped strictly before the live lease's `acquired_at` — a prior-epoch replay, judged by parsed instant, not text order, so an offset spelling naming an earlier instant is stale however it sorts — is refused by the tracker on either shell and announces and extends nothing, leaving cart and expiry untouched, while an equal-stamp resend is the heartbeat shape and still renews, announces, and extends expiry from the resend instant (`TableLeaseTracker::try_acquire`, `crates/kasirmu-lan/src/table_sync.rs:210`); at (re)connect the discovery snapshot replaces the replica, each lease re-acquired with its remaining TTL only, clamped to the 600,000 ms remote-lease ceiling, and announced with that granted TTL and matching expiry — never the snapshot's original full TTL, which the UI would count from receipt past the tracked lease's lapse; expired, conflicting, garbled, or unbelievable snapshot entries dropped — an entry whose `acquired_at` is unparseable, before the 2000-01-01 floor, or more than 300 seconds ahead of this clock, or whose present `held_cart_id` is blank, padded, or control-carrying, is refused whole (warn-logged, neither installed nor announced), exactly like a live frame (`reconcile_discovered_leases`, `apps/mobile-tauri/src/lan_table_lease.rs:246`). The reconcile also announces releases: a lease active in the replica before the snapshot but absent from the accepted set — released or expired on the desktop while the tablet was disconnected, re-claimed under a different holder or cart, or refused as a snapshot entry — is announced as `tables:lock-released` naming the old holder, emitted before the acquires so a holder change clears the old UI entry first, instead of leaving a phantom holder and its conflict warning until the previously announced TTL runs out; a lease the snapshot still carries (same table, holder and cart) announces no release, only its refreshed acquire, and an already-expired replica lease announces nothing (`DiscoveredLeaseReconciliation`/`reconcile_discovered_leases`, `apps/mobile-tauri/src/lan_table_lease.rs:216,246`; releases-then-acquires emit at `apps/mobile-tauri/src/setup_lan.rs:526-530`). A cart-keyed release resolves to a tracked table only when it names exactly one same-terminal lease and the frame id names no live table lease; an ambiguous match (one cart held against two tables) or an id colliding with a live table lease is refused whole and announces nothing, so a peer cannot free an arbitrary table or clear a victim's conflict warning by naming that table as its held cart — the leases linger until a table-keyed release or TTL expiry (`release_tracked_lease`, `apps/mobile-tauri/src/lan_table_lease.rs:177`). The desktop receive arm resolves a cart-keyed release the same way and, only when that resolution accepts, announces the resolved table — `tables:lock-released` names the table that actually freed, not the cart key the frame carried, so the UI clears its table-to-lease mapping as well as the lease entry — and re-broadcasts the landed transition rather than the raw wire frame, for acquires as well as releases: peers receive the granted (defaulted/clamped) TTL, the cleaned holder label, and the resolved table, never a lease this terminal does not hold or a cart key a peer replica may resolve differently or not at all (`release_tracked_lease`, `apps/desktop-tauri/src/setup_lan.rs:1045`; `apply_uplink_message`, `apps/desktop-tauri/src/setup_lan.rs:350`). The tablet receive arm announces the resolved table the same way (`release_tracked_lease`, `apps/mobile-tauri/src/lan_table_lease.rs:177`). The desktop release door is the producer twin: it resolves the cart/tab id to exactly one lease held by this terminal, and an ambiguous or foreign match clears and publishes nothing (warn-logged, success returned) rather than freeing an arbitrary or foreign table; only when nothing matches at all does it publish the bare cart key, for receivers to resolve against a replica this tracker lost (`release_table_lease_scoped`, `apps/desktop-tauri/src/commands/tables.rs:281`). Likewise the tablet announces `sync:crdt-delta-received` only for a CRDT batch that landed at least one new row — a foreign tenant's batch, a batch refused because the store's tenant stamp could not be read, a batch whose apply failed, and a replayed or empty batch inserting zero rows announce nothing (`run_crdt_delta_counting`, `apps/mobile-tauri/src/setup_lan.rs:735`; `apps/mobile-tauri/src/lan_crdt.rs:26`); the tablet LAN daemon captures its database handle at configure time (`apps/mobile-tauri/src/setup_lan.rs:49`), so there is no per-event missing-state arm — unmanaged state fails at boot instead of silently dropping events. The desktop applies the same rule to its uplink arms: a replicated CRDT batch is announced (`sync:crdt-delta-received`) only when at least one open store applied it — inserted at least one new row (`crdt_delta_should_announce`, `apps/desktop-tauri/src/setup_lan.rs:731`), and a table-status transition is announced (`tables:status-changed` with the applied row, plus `tabs:changed`) only when at least one store applied it (`table_status_should_announce`, `apps/desktop-tauri/src/setup_lan.rs:757`); foreign-tenant, already-held (a replayed or empty CRDT batch inserting zero rows), unknown/stale, failed, no-store, and unparseable frames announce nothing. A replicated table-status frame whose `occurred_at` does not parse as RFC 3339 is refused whole before apply on the desktop (warn-logged, `apply_uplink_message`, `apps/desktop-tauri/src/setup_lan.rs:586`): core's freshness rule falls back to text order for an unparseable stamp, so a garbled stamp sorting after the stored stamp would store itself as `updated_at` and beat every later legitimate transition, wedging the floor plan; refusing moves and announces nothing and a later legitimate transition still lands. Parseability is the whole gate here — a parseable stamp keeps core's rule whole, including its five-minute future clamp, with no floor or +300-second believable bound as on the lease and claim doors — and the raw frame still re-broadcasts to peers, which judge it themselves. A table id held by more than one readable open store is ambiguous because the frame names no store: neither copy moves and nothing is announced (warn-logged, `apps/desktop-tauri/src/setup_lan.rs:624`); a uniquely held id applies to its holder only, and a store that cannot be opened, locked or read withholds only itself (warn-logged), so a single readable holder still applies. The desktop likewise announces a received live KDS event (`kds:orders-changed`) only when at least one open store applied it (`kds_event_should_announce`, `apps/desktop-tauri/src/setup_lan.rs:785`): a refused scope/status arm, a transition the forward-only machine absorbed, a stale or same-status recall, a placed echo the desktop does not ingest, a failed apply, an unparseable frame, and a frame received with no store open announce nothing — stricter than the tablet's placed-only plausibility rule below, because the desktop is the ticket origin and one `Applied` store suffices in a multi-store install. The same ambiguity rule applies before apply: a bump whose (ticket, line) pair, or a ready/recall whose ticket id, is held by more than one readable open store moves neither copy and announces nothing (warn-logged; `kds_event_holders`, `apps/desktop-tauri/src/setup_lan.rs:1099`); a uniquely held identity applies to its holder only, an unreadable store withholds only itself, and a placed echo still applies nowhere. The raw re-broadcast of frames outside the lease/claim gates and the queue-snapshot cache rebuild are not gated by this rule. The tablet likewise announces a received table-status transition only when its store applied it (`apps/mobile-tauri/src/lan_table_status.rs:34`), and a discovery snapshot only when it landed: a KDS queue snapshot announces `kds:orders-changed` only when at least one ticket could land — plausibility judged ticket by ticket against the refusals ingest applies (blank, padded, or control-bearing order, sale, store, target, station, line, and sku identities; a duplicated ticket id or a line id carried by two tickets; impossible quantities, statuses, or positions), with an absent store/target, no stations, and a header-only legacy ticket staying legitimate; a snapshot whose every ticket would be refused, like an empty one, announces nothing, while ingest still runs either way — plausibility gates the announcement, never the ingest, and a ticket refused only inside ingest still announces one refetch (`DiscoveredQueueOutcome::from_snapshot_tickets`, `apps/mobile-tauri/src/lan_discovery.rs:63`; emit gated at `apps/mobile-tauri/src/setup_lan.rs:470`) The tablet table-status uplink likewise normalises the carried row before publishing: `table.id` and a present `active_sale_id` publish trimmed, a blank or control-carrying id or sale link publishes nothing, and an absent sale link stays absent — a present-but-blank link is never published as absent, which would hand peers an occupied row with no sale (`table_status_uplink`, `apps/mobile-tauri/src/lan_uplink.rs:125`). The desktop table producer applies the identical rule to every committed table change it publishes (`table_status_event`, `apps/desktop-tauri/src/commands/tables.rs:77`), and the desktop KDS producer applies it to every carried identity on its ready/recall, placed, and line-bumped frames — ticket, sale, optional store, stations, and line id/parent/SKU — refusing the frame whole on a blank or control-carrying identity or a line naming another ticket, never dropping a malformed station into a broadcast (`apps/desktop-tauri/src/commands/kds.rs:88,115,152,188`); in both cases the local command still succeeds and only the frame is withheld, warn-logged. The tablet lease claim/release builders likewise publish only trimmed tab/table/terminal identities, a present-but-blank table number never falling back to the tab key (`apps/mobile-tauri/src/lan_uplink.rs:159,207`)., and a table snapshot that created or updated at least one row announces `tabs:changed`; empty, zero-row, and failed snapshots announce nothing (`apps/mobile-tauri/src/lan_discovery.rs:36,137`). The tablet likewise announces a received live KDS event (`kds:orders-changed`) only when it applied it, with one exception: a placed event announces only when it is plausible — `kds_order_id` and `sale_id` in producer identity shape, the carried identities ingest exact-matches likewise (the optional `store_id` when present, each station target, and each line's `id` and `sku`, with every line naming this ticket; an absent store and no stations stay legitimate), at least one line, and a parseable `occurred_at` (`KdsEventOutcome::from_placed_plausibility`, `apps/mobile-tauri/src/lan_kds.rs:62`); plausibility gates the announcement, never the ingest, so an implausible ticket is still handed to apply but announces nothing, while a plausible ticket refused inside `kds_ticket` still announces one refetch — attempted, not per-ticket-applied, because the placed ingest reports no verdict, while a bump or recall announces only when the line or ticket header actually moved — a refused, absorbed-replay, stale, same-status, wrong-ticket, or failed bump/recall announces nothing, as does a refused/failed order-ready (`apply_line_bumped`/`apply_recalled`, `apps/mobile-tauri/src/kds_ticket.rs:214,143`; `KdsEventOutcome::should_announce`, `apps/mobile-tauri/src/lan_kds.rs:111`; emit gated at `apps/mobile-tauri/src/setup_lan.rs:351-352`).

**D4 - What a PSK holder can and cannot do.** Can: join the shop channel, receive
broadcasts, push uplink events under its asserted identity, participate in leases and
KDS flow. Cannot: read other tenants' data (the channel is one shop), reach security
settings or revocation state on peers (settings ingest refuses peer-named hazard
families, ADR-84 D2), or complete a handshake on a shop whose PSK it does not hold.
A LAN attacker without the PSK gets a refused handshake and capped buffers.

**D5 - Rotation and revocation.** Rotating the PSK is the revocation mechanism: change
the setting on every terminal, and holders of the old secret are outside the boundary.
There is no per-terminal revocation today because there is no per-terminal credential
to revoke; a departed or stolen terminal is handled by rotation, and the operational
cost of that is the price of the current model. The PSK is a credential at rest and is
sealed like other credentials (ADR-84 D7).

## 3. Consequences

- Shop-network segmentation still matters: the PSK boundary assumes the passphrase is
  not shared beyond the shop and is not guessable; Argon2id makes each offline guess
  from a captured handshake cost 19 MiB and two passes, but a weak passphrase is
  still guessable given time — passphrase entropy remains load-bearing.
- Support procedure for a lost terminal is PSK rotation, documented as such, not
  device revocation theatre.
- Any feature needing per-terminal authority on the LAN (signed leases, terminal
  attestation) must first build per-terminal identity; it cannot be layered on
  asserted device_id.

## 4. Open questions

- Q1: Per-terminal identity - enrolment-issued keypairs with the PSK demoted to a
  pairing secret, or signed device_id claims under the install key. Until then
  LAN-STATIC-KEY-DERIVED-FROM-PSK and LAN-PEER-NOT-AUTHENTICATED remain open
  register items by design, with D3 as the mitigation.
- Q2: Passphrase strength policy (minimum length/entropy at set time). The
  memory-hard derivation half is ruled and implemented (D2).
- Q3: Ruled 2026-12-26 — plain sessions refuse in the shipped shell (D2a).
  The library retains a plain mode for tests only (`require_psk` off).
