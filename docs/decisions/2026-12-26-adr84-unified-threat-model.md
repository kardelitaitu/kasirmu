---
num: 84
area: security
title: "ADR-84: Unified threat model - actors, boundaries, and the controls that hold each one"
status: ACCEPTED (2026-12-26) - records the posture implemented across the 2026-12-26 audit waves; open questions marked
---

# ADR-84: Unified threat model

**Status:** ACCEPTED (2026-12-26) - records implemented posture; open questions marked
**Date:** 2026-12-26
**Owner:** the owner (ruling); security lane owns keeping this record current
**Related:** ADR-51 (sealed settings ingest), ADR-55 (server origin), ADR-57 (client tamper
resistance), ADR-58 (licence heartbeat and revocation), ADR-75 (legacy token loopback),
ADR-81 (entitlement is the verified payload), ADR-83 (production posture fails closed),
ADR-85 (LAN trust model), ADR-86 (TLS and transport policy)
**Tags:** security, threat-model, trust-boundaries, audit

---

## 1. Context

Until this record the repository documented no unified threat model. Controls existed per
subsystem and several were strong - AES-256-GCM envelope encryption with AAD and key-id
fail-closed behaviour, Argon2id PIN and password handling, tenant-from-claims sync,
SHA-pinned CI actions, fail-closed signing gates - but the failures found by the
2026-12-26 full audit clustered at the doors around those foundations: unauthenticated
legacy IPC twins, exclusion-based settings ingest, webhook event semantics, simulator
doors in production, and weak session revocation. A control list without named actors
and boundaries cannot say which door a new feature must not reopen. This record names
them. It records decisions already implemented; it invents no new policy.

## 2. Assets

- Money truth: sales, tenders, stock, gift-card liability, subscription entitlement.
- Customer and staff personal data in the local store database and in sync payloads.
- Credentials at rest: sync key, terminal secret, direct-Postgres password, LAN PSK,
  SMTP and payment-gateway secrets, licence API key.
- Licence and tenant state on the licence server; web and admin sessions.
- Release integrity: signing keys, updater manifest, published installers.
- Audit history: the record that the above were handled honestly.

## 3. Actors

- **Cashier / staff session** - authenticated, least privilege; must not reach price
  override, discount, drawer, role assignment or export beyond granted permissions.
- **Manager** - staff administration without role-management; must not mint Admin or
  Owner, directly or through package import.
- **Owner** - full local authority; still bound by audit and by licence entitlement.
- **Peer terminal** - another install of the same tenant; trusted for store data,
  not for security settings, revocation state or credentials.
- **Compromised or impersonated server** - sync, licence or webhook sender that lies;
  must not be able to repoint the install, downgrade transport, or grant entitlement.
- **LAN attacker** - on the shop network without the PSK; and the stronger variant
  holding the PSK (see ADR-85).
- **Web attacker** - unauthenticated internet caller, credential stuffer, session thief.
- **Supply chain** - a compromised dependency, workflow dispatch, or tag; must not
  reach signing secrets or deploy credentials from unmerged code.
- **Local file holder** - someone with a copy of the database file or a backup; see
  residual risks, this actor is only partly resisted today.

## 4. Boundaries and controls

**D1 - IPC (webview to bridge).** The webview is untrusted: UI absence is not a gate.
Every command resolves a session and a permission in the bridge, or is deleted.
Unauthenticated twins found by the audit (tablet history, set_setting identity spoof,
ungated backup, session-free export, provision minting a second Owner) are removed or
gated on persisted revoked proof / owner session. Role assignment requires grants
within the caller's own; shortfall checkout re-derives catalog price and gates
discount; the cash drawer pulses only under payments:cash. Simulator doors (loopback
EDC, QRIS simulation) refuse in release builds.

**D2 - Settings ingest (peer, package, IPC).** One funnel, exclusion by hazard family:
peer-named keys and prefixes (pg_sync, device, crl, machine, hardware, media, printer,
credit, report delivery) are refused from peers; destination-bearing keys are refused
from packages in both directions; key, value, count and total caps bound amplification.
Secret keys are refused on raw read doors and sealed at rest.

**D3 - Sync (terminal to cloud).** Tenant identity comes from token claims, never from
the payload. Server migration is honoured only on 421 to a same-domain https target
(ADR-86). Webhook senders are verified by signature and bound by event allowlist,
status, amount and currency before money or entitlement moves; replay is deduplicated
persistently where the provider allows mutation of unsigned fields.

**D4 - Licence.** Entitlement is the verified signed payload, never the row (ADR-81).
The PocketBase generic API is locked superuser-only at every boot; password login is
refused before email verification and first inbox proof clears any pre-verification
password; CRL construction fails closed; sessions revoke on password change and reset
and hard-expire at an absolute cap.

**D5 - Web BFF.** The browser holds only an httpOnly cookie; the worker holds the
bearer token and the session probe returns identity without token material and without
sliding the TTL. HSTS and CSP are served on both hosts; CSP hash enforcement is the
remaining step, owned by the website lane.

**D6 - CI and release.** Credentialed workflow jobs are gated to main or v-tags;
signing requires the tagged commit to be an ancestor of main, checked before any
signing secret is spent; scanning legs block on new or expired findings; checkout
credentials do not persist in secret-holding jobs. Environment-scoped secrets and tag
protection are operator settings, still open (see section 6).

**D7 - At rest.** Credentials are envelope-encrypted under an install key; on Android
the wrapping key is non-exportable in AndroidKeyStore, and if the keyring fails at boot
new writes under the legacy public-constant derivation are refused loudly rather than
silently downgraded. Legacy rows rewrap opportunistically. Data directories and
database files are owner-only on Unix; legacy database copies are secure-deleted after
verified migration.

**D8 - Audit.** The audit chain is HMAC-keyed under a per-install key with a signed
head checkpoint outside the audit table, verified at startup; security events are never
rate-limit dropped, overflow leaves an in-chain gap marker, and shipped copies honour
the same retention as the originals.

## 5. Residual risks (accepted, named, not hidden)

- The local database file itself is plaintext SQLite. Per-column encryption covers
  credential rows; a copied database still exposes sales and customer data. File
  permissions and secure deletion narrow, but do not close, this exposure.
- Live PostgreSQL row-level security was measured bypassed by the owner role
  (31 protected tables, 0 forced) at the 2026-12-26 live check. Tenant isolation on
  that path rests on code predicates until the role/force fix lands; ADR-83 makes the
  posture mandatory, the live cutover is an operator action.
- LAN identity is shop-level, not per-terminal (ADR-85).
- Restore authenticity binds prepare to boot by hash; it does not prove origin.
  Signed backups are not built.
- Kotlin/JNI Keystore runtime proof awaits the first Android CI or device build.

## 6. Open questions

- Q1: SQLCipher or equivalent whole-database encryption - revisit cost against the
  per-column status quo, or formally accept plaintext with compensating controls.
- Q2: Per-terminal LAN identity (ADR-85) and whether the PSK model survives
  multi-shop deployments.
- Q3: GitHub tag ruleset, release environment approvers, and environment-scoped
  signing secrets - operator settings no commit can make.
- Q4: CSP hash enforcement flip and BFF client migration completion criteria.
- Q5: Erasure engineering depth (sync database purge, licence tenant deletion
  completeness) against the published retention claims.

## 7. Consequences

- New doors are reviewed against section 4: which actor, which boundary, which
  control already holds it. A door with no answer does not ship.
- This record is amended when a boundary control changes, not when a bug is fixed
  inside an existing control.
