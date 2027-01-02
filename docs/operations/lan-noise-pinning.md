# LAN peer pinning (noise-psk-v2)

<!-- Audit stamp: 2026-12-26 · lead · status: NEW (written with the M6 residual fix) -->

The LAN transport authenticates peers with a Noise `XXpsk3` handshake whose pre-shared key
is Argon2id over the store passphrase and a per-store random salt. The salt is **public** —
the responder announces it before message 1 so a device holding only the passphrase can
derive the same key — so the handshake proves a peer knows the passphrase, and it does
**not** prove which device it is, because any holder of the passphrase can complete a
handshake with a keypair of their own. Peer pinning closes that gap: the store keeps a list
of accepted device static keys, and a v2 handshake whose peer key is not on the list is
refused **after** the handshake and **before** any frame is exchanged.

## The setting

| Name | Value | Where |
|---|---|---|
| `lan_server.noise_v2.pinned_peers` | JSON array of lowercase-hex 32-byte X25519 public keys, e.g. `["ab12…"]` | The desktop terminal's `settings` row |

Public keys are not secret, so this value sits **outside** the sealed
`lan_server.noise_v2` blob: an operator can read and edit it without the master key. It is
read once at LAN startup (`apps/desktop-tauri/src/setup_lan_identity.rs`, `apply_pinned_peers`). The whole `lan_client.*` family is manager-owned: generic settings doors, sync/package ingest, and the settings mirror refuse writes to it (case variants included), so the pairing destination cannot be planted behind the pairing controls; `lan_client.noise_static` is also on the credential deny list and never reads back through raw settings IPC, export, or replication, while `lan_client.server_addr` stays readable. The auto-provisioned loopback identity adopts the same pin list, so loopback peers are held to the closed list as well. A persisted all-zero static secret is refused as corrupt; the tablet falls back to an ephemeral identity instead of presenting a shared known key. A blank or whitespace-only sealed identity row is treated as unset, not corrupt, on both shells (desktop `lan_server.loopback_psk`, `lan_server.noise_v2`, `lan_server.loopback_noise_v2`; tablet `lan_client.noise_static`): a fresh identity is generated and persisted — on the desktop at next start, on the tablet only on the first pass that actually dials (see below) — instead of refusing LAN peers (desktop) or demoting the tablet to an ephemeral identity every session. A padded sealed row still opens. Only a non-blank row that cannot be opened fails closed / falls back to ephemeral. First-use minting is atomic on both shells: when the row is absent or blank, the mint runs under `BEGIN IMMEDIATE`, re-reads the row under the write lock, and a concurrent first-use caller adopts the winner's identity instead of overwriting it (desktop `create_sealed_setting`, covering `lan_server.loopback_psk` and both noise-v2 slots; tablet `create_noise_static`); a corrupt winner is adopted as corrupt — refused on desktop, ephemeral on tablet — never overwritten, and failing to take the lock or commit likewise refuses (desktop) / falls back to ephemeral (tablet) rather than presenting an unpersisted identity that would change on the next start. Because regeneration mints a new static key, a tablet whose row was cleared presents a new key and must be re-pinned (it is recorded pending under a closed list) before it can reconnect.

## States

* **List empty (default, enrolment open).** Any peer holding the passphrase and the salt is
  accepted. The server warns once per process that enrolment is open, and each accepted v2
  handshake logs its peer key at INFO:
  `LAN noise-psk-v2 peer enrolled while the pin list is empty — pin this key`
  (`remote_static=<hex>`).
* **List non-empty (closed).** Only listed keys are accepted. A refused peer logs
  `LAN noise-psk-v2 peer static key is not pinned — refusing` at WARN with its key, so a
  legitimate device that was missed is easy to add.

## How to pin

1. Let the device connect once (open enrolment), then read its key from the INFO line above
   (the same key appears on every reconnect — it is the device identity, not a session
   value — unless its stored identity row was cleared, which regenerates a new key;
   see above).
2. Write the trusted keys as one JSON array into `lan_server.noise_v2.pinned_peers`.
3. Restart the desktop terminal. The startup log then says
   `LAN noise-psk-v2 peer pinning enabled: only these device keys are accepted` with the
   count, and the once-per-process empty-list warning stops.

**A malformed or unreadable value fails closed.** The desktop refuses the LAN identity
entirely (`apply_pinned_peers`) and records no pending peer for it
(`record_pending_lan_peer`) — a malformed list is closed enrolment gone wrong, not the
open enrolment an empty list means, and it must not mint an approvable pending entry or a
`lan.peer.first_seen` success event. Fix the JSON (array of 32-byte hex keys) and restart.

The same fail-closed rule covers a `settings` table that cannot be read at all: the
loopback passphrase loader, the sealed-material loader, and the pin-list read each refuse
the LAN identity rather than provisioning a fresh credential or ignoring the pin list over
a store that cannot be inspected. Unlike a blank row, an unreadable table never
regenerates an identity.

## Tablet dial refusal on an unreadable key

If the tablet's stored LAN pre-shared key exists but cannot be decrypted, the tablet refuses to dial a configured server rather than connecting without a key in cleartext (`decide_lan_dial`, MOBILE-LAN-PSK-CLEARTEXT-01); an absent key is the only unauthenticated state. The refusal is error-logged once per unreadable streak — and only once a server is actually configured, so configuring a server after the key went unreadable still produces the loud refusal. Re-enter or clear `lan_server.psk` to recover. The tablet's Noise identity is loaded only on a pass that actually dials: `decide_lan_dial` receives it as a loader (`apps/mobile-tauri/src/lan_dial.rs:57-61`, invoked at `:88`; wired at `apps/mobile-tauri/src/setup_lan.rs:714`), so an unpaired pass (no server configured, or an unreadable or malformed server address sitting the pass out) and an unreadable-key refusal neither mint a sealed identity the tablet never presents nor error-log a corrupt sealed row on every 5-second pass. Loading is not a pure read — an absent or blank row generates, seals and persists a fresh static secret, and an unavailable identity (a corrupt sealed row, unreadable settings, or an unpersistable mint) falls back to ephemeral and error-logs once per unavailable streak, with the reason, not once per pass (`load_or_create_noise_static`, `apps/mobile-tauri/src/lan_identity.rs:63`; logged by the caller in `apps/mobile-tauri/src/setup_lan.rs`). A dialable configuration still loads the identity on each 15-second in-session recheck, so identity changes are detected; a successful load ends the streak and re-arms the log, so a later failure logs loudly again. The same discipline covers the other stored reads: an unreadable `lan_client.server_addr` sits the pass out and error-logs once per streak (a settings/database failure, not an unconfigured pairing). A stored `lan_client.server_addr` that reads back but is not a dialable `host:port` — missing, zero, or overflow port, a scheme/path/userinfo pasted where `host:port` belongs, interior whitespace or control characters, a hostname with an empty DNS label (a leading or doubled dot — a single trailing dot is a legitimate fully-qualified name and still dials, kept verbatim), unbracketed IPv6, bracket misuse, or an all-numeric host that is not a canonical IPv4 quad (octet-overflow `192.168.1.999`, shorthand `192.168.1`, single-integer `3232235777`, leading-zero `010.0.0.1`, or a trailing-dot quad — resolver inet_aton-style parsing would dial a different host than the stored digits name; a canonical quad naming a single host and a hostname with a single trailing dot still dial), or a canonical quad / bracketed IPv6 naming no single host — `0.0.0.0/8`, the limited broadcast, multicast, the reserved `240.0.0.0/4` block, `[::]`, IPv6 multicast, scope-less IPv6 link-local `fe80::/10` (no zone slot in the stored grammar, so it cannot route), IPv6 documentation `2001:db8::/32`, discard-only `100::/64`, deprecated site-local `fec0::/10`, benchmarking `198.18.0.0/15` and `2001:2::/48`, ORCHIDv2 `2001:20::/28` (not routed, never an interface address), the NAT64 translation prefixes `64:ff9b::/96` and `64:ff9b:1::/48` (the desktop never holds the synthetic address; the embedded IPv4 host is stored directly), IPv4 documentation `192.0.2.0/24`/`198.51.100.0/24`/`203.0.113.0/24`, and the IPv4-mapped spellings of each — sits the pass out the same way; loopback, a `.255` host, link-local `169.254.0.0/16` (APIPA after DHCP failure), CGNAT `100.64.0.0/10` (overlay peers), unique-local `fc00::/7`, and global IPv6 (Teredo `2001::/32` and 6to4 `2002::/16` included) still dial (`dialable_server_addr`/`never_a_peer_v4`/`never_a_peer_v6`, `apps/mobile-tauri/src/lan_dial.rs:252,259,273`; classified in `server_addr_from_read`, `:140`) — likewise sits the pass out, ending a live session on the 15-second recheck, instead of retrying a peer that can never answer; it error-logs once per malformed streak on its own flag, separate from the unreadable flag so neither incident spends the other's log line. Re-enter or clear `lan_client.server_addr` to recover; a hostname that merely does not resolve today still dials — only never-dialable grammar and never-a-peer hosts are refused. A live session re-reads its stored configuration every 15 seconds, ending and redialling at base backoff when the address, key, noise identity, or terminal id changes or the configuration disappears — so rotating the PSK or clearing the pairing disconnects a connected tablet within seconds. A CRDT batch is likewise refused whole (nothing applied, nothing announced, warn-logged) when this store's `license.tenant_id` stamp cannot be read, instead of reading the error as unstamped and applying another tenant's batch under the legacy rule; a genuinely unstamped store keeps the legacy apply. The desktop uplink applies the same refusal per open store (`crdt_batch_belongs_or_refuse`, `apps/desktop-tauri/src/setup_lan.rs`): an unreadable stamp refuses that store's batch whole, and a genuinely unstamped store keeps the legacy apply on both shells. Desktop discovery identity likewise survives a contended lock: the kds-sync discovery payload's `restaurant_pos_id` is read with a bounded retry (10 attempts, 10 ms apart) at startup, so a momentary lock holder no longer makes a registered terminal read as unregistered to KDS peers until restart; only sustained contention falls back to empty, warn-logged. The tablet's LAN uplink handle recovers from lock poisoning on install, clear, and send: a panic under the handle guard no longer leaves uplinks aimed at a stopped session (or nowhere) after re-pairing, and clearing the pairing still drops the handle.

## What this does not do yet

* **Pairing UI exists.** First-seen unpinned keys are recorded as pending
  (`lan_server.noise_v2.pending_peers`) and approved or rejected in Settings
  (`LanPeersSection`, `settings:edit`; approval takes effect on next desktop start). A
  refused key under a closed list is still recorded pending — that is how a new terminal
  enrols without reopening enrolment.
* **A compromised passphrase is still a compromise** — pinning turns it into a detectable
  refusal instead of a silent impersonation, but the attacker's first accepted handshake
  before the list is closed is not prevented.
* **Nothing serves v1 any more.** `1bfb66c10` dropped noise-psk-v1 serving and requires a
  PSK on loopback, so every peer (tablet included) is a v2 peer with its own static key and
  pinning applies to all of them. The tablet needs no salt provisioning: the responder
  announces the salt before message 1 and
  `noise_handshake_initiator_v2_passphrase` derives and caches the key from the passphrase.

## Related code

* `crates/kasirmu-lan/src/noise.rs` — `PskV2Config::PINNED_PEERS_SETTING`,
  `parse_pinned_peers`, `peer_key_allowed`, `with_pinned_peers`.
* `crates/kasirmu-lan/src/peer.rs` — enforcement in the v2 accept arm.
* Tests: `the_pin_list_parses_only_a_json_array_of_32_byte_hex_keys`,
  `peer_key_policy_is_open_until_a_pin_exists`,
  `a_closed_pin_list_distinguishes_the_two_real_device_identities`
  (`crates/kasirmu-lan/src/noise_tests.rs`).
