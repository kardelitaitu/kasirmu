# LAN peer pinning (noise-psk-v2)

<!-- Audit stamp: 2026-12-26 · lead · status: NEW (written with the M6 residual fix) -->

The LAN transport authenticates peers with a Noise `XXpsk3` handshake whose pre-shared key
is Argon2id over the store passphrase and a per-store random salt. That proves a peer knows
the passphrase and the salt — it does **not** prove which device it is, because any holder
of both can complete a handshake with a keypair of their own. Peer pinning closes that gap:
the store keeps a list of accepted device static keys, and a v2 handshake whose peer key is
not on the list is refused **after** the handshake and **before** any frame is exchanged.

## The setting

| Name | Value | Where |
|---|---|---|
| `lan_server.noise_v2.pinned_peers` | JSON array of lowercase-hex 32-byte X25519 public keys, e.g. `["ab12…"]` | The desktop terminal's `settings` row |

Public keys are not secret, so this value sits **outside** the sealed
`lan_server.noise_v2` blob: an operator can read and edit it without the master key. It is
read once at LAN startup (`apps/desktop-tauri/src/setup_lan.rs`, `apply_pinned_peers`).

## Two states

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
   value).
2. Write the trusted keys as one JSON array into `lan_server.noise_v2.pinned_peers`.
3. Restart the desktop terminal. The startup log then says
   `LAN noise-psk-v2 peer pinning enabled: only these device keys are accepted` with the
   count, and the once-per-process empty-list warning stops.

**A malformed value is ignored with an error and enrolment stays OPEN.** That is deliberate:
pinning half the list silently would look like a closed store while accepting an unlisted
peer. Fix the JSON rather than leaving it broken.

## What this does not do yet

* **No pairing UI.** Pinning is an operator step over the settings row; the handshake log is
  the enrolment channel.
* **The tablet still speaks v1.** v1 has no per-device static key (its identity is derived
  from the shared passphrase), so pinning applies to v2 peers only. Moving the tablet to v2
  needs the salt provisioned on the device out of band; until then a v1 peer is accepted
  with the deprecation warning described in the code.
* **A compromised passphrase and salt pair is still a compromise** — pinning turns it into a
  detectable refusal instead of a silent impersonation, but the attacker's first accepted
  handshake before the list is closed is not prevented.

## Related code

* `crates/kasirmu-lan/src/noise.rs` — `PskV2Config::PINNED_PEERS_SETTING`,
  `parse_pinned_peers`, `peer_key_allowed`, `with_pinned_peers`.
* `crates/kasirmu-lan/src/peer.rs` — enforcement in the v2 accept arm.
* Tests: `the_pin_list_parses_only_a_json_array_of_32_byte_hex_keys`,
  `peer_key_policy_is_open_until_a_pin_exists`,
  `a_closed_pin_list_distinguishes_the_two_real_device_identities`
  (`crates/kasirmu-lan/src/noise_tests.rs`).
