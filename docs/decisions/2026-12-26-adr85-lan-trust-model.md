---
num: 85
area: security
title: "ADR-85: LAN trust model - the PSK is the shop boundary, identity inside it is asserted"
status: ACCEPTED (2026-12-26) - records the G2 ruling as implemented; per-terminal identity open
---

# ADR-85: LAN trust model

**Status:** ACCEPTED (2026-12-26) - records implemented posture; open questions marked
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

**D1 - One transport.** The only PSK transport is Noise XXpsk3
(Noise_XXpsk3_25519_ChaChaPoly_SHA256), selected by a magic first byte. The legacy
cleartext hello, which sent the PSK itself in JSON, is refused outright; any first
byte other than the selector is refused. Frames are length-prefixed and capped at the
Noise maximum; the plain path, where it remains for non-PSK peers, is line-capped so a
peer cannot force unbounded allocation before authentication.

**D2 - Key derivation.** The 32-byte Noise PSK is SHA-256 of the configured passphrase;
the responder static private key is derived from the same passphrase under a domain
separator. The PSK never crosses the wire and a peer without it cannot complete the
handshake. Consequence, stated plainly: every PSK holder shares one static identity.
The static key proves "holds the shop secret", never "is terminal X".

**D3 - Identity inside the boundary is asserted, then bound.** A peer's device_id is
self-declared at discover. From that moment the connection is bound to it: uplink
events may claim only that identity across terminal_id, requester_terminal_id and
origin_terminal_id, malformed claims are dropped, and a peer that bound no identity
may make no identity claim at all. A PSK holder therefore cannot, mid-connection,
release another terminal's table lease or broadcast deltas under another terminal's
id - but it can connect afresh and assert that id first. Initial impersonation inside
the shop boundary is accepted residual risk, not a solved problem.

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
  not shared beyond the shop and is not guessable; derivation is a single SHA-256, so
  passphrase entropy is the whole defence against offline guessing from a captured
  handshake.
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
- Q2: Passphrase strength policy and a memory-hard derivation for the PSK, weighed
  against handshake cost on tablet hardware.
- Q3: Whether plain (non-PSK) peer sessions should exist at all in release builds,
  or refuse like the simulator doors did.
