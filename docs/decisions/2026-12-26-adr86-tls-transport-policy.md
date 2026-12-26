---
num: 86
area: security
title: "ADR-86: TLS and transport policy - no silent downgrade, anywhere"
status: ACCEPTED (2026-12-26) - records implemented posture; open questions marked
---

# ADR-86: TLS and transport policy

**Status:** ACCEPTED (2026-12-26) - records implemented posture; open questions marked
**Date:** 2026-12-26
**Owner:** the owner (ruling); sync and website lanes own enforcement
**Related:** ADR-11 (server migration), ADR-55 (server origin model), ADR-83
(production posture fails closed), ADR-84 (unified threat model),
platform/sync/src/transport.rs, platform/sync/src/daemon_tick.rs,
platform/core/src/settings/typed.rs, website/worker.ts, website/public/_headers
**Tags:** security, tls, transport, downgrade, hsts

---

## 1. Context

Transport security failed quietly in four places before the 2026-12-26 audit: a
garbage pg_sync.require_tls value read as false, a partial settings update defaulted
it to false, a server_migrated body on any error response repointed sync to a plain
http host, and neither public host sent HSTS. None of these was a missing cipher;
all were downgrade by default. This record states the policy those fixes implement.

## 2. Decision

**D1 - require_tls is tri-state and fails closed.** Absent means the documented
default; "1" and "0" are explicit operator choices; anything else is an error that
refuses the Postgres sync cycle rather than silently dropping TLS. Partial settings
updates preserve the stored value when the field is absent - an unrelated save can
never write an explicit "0" over a deliberate "1". Peer terminals cannot set the key
at all (ADR-84 D2).

**D2 - Server migration cannot downgrade or wander.** A server_migrated body is
honoured only on HTTP 421, only to the same registrable domain, only over https -
http is accepted solely for a loopback-to-loopback move in local development. An
https-to-http downgrade and a cross-domain move are refused and audit-logged with
both URLs; there is no operator-confirmation mechanism, so repointing to a new domain
is a deliberate manual settings act. Base URLs are validated canonically (absolute
http(s), host present, no embedded credentials, no query or fragment) at every door
that persists or uses one, so the doors cannot drift.

**D3 - Plain http is a loopback exception, not a deployment mode.** Sync, image push
and licence traffic to non-loopback hosts require https. Local development against
127.0.0.1 is the named exception. A configured plain-http non-loopback endpoint is a
misconfiguration to surface, not a posture to honour silently.

**D4 - Certificates are validated, never bypassed.** HTTP clients use platform trust
roots; the direct-Postgres path uses rustls with native roots. No
accept-invalid-certificates switch exists in production code, and adding one is a
decision-record change, not a debugging convenience. Pinning is not currently used;
the server-origin allowlist (ADR-55) is the compensating control for endpoint
identity.

**D5 - Edge transport headers.** Both public hosts serve HSTS
(max-age=31536000, includeSubDomains) from repo-controlled headers and the worker,
verified by the deploy-header gate; the admin host additionally serves a strict CSP
with frame-ancestors none. Edge TLS termination is the platform's; the repo's duty
is that headers and redirects never send a browser back to plain http.

**D6 - Downgrade is a security event.** Every refused downgrade, migration refusal
and invalid TLS setting is logged with enough context to reconstruct who asked.
Silence means the policy held; it never means the check was skipped.

## 3. Consequences

- A misconfigured or hostile server can stop sync; it cannot weaken it. Availability
  loss is visible and recoverable by the operator; silent interception was neither.
- Domain moves for the sync service are planned operations with a manual repoint,
  not something a response body can effect alone.
- Local development keeps working over loopback http, and only there.

## 4. Open questions

- Q1: Certificate pinning for licence and sync origins, weighed against rotation
  cost and the ADR-55 allowlist.
- Q2: HSTS preload submission, and whether includeSubDomains is safe for every
  present and planned subdomain.
- Q3: Mutual TLS or signed requests for direct-Postgres sync, where the tenant is
  currently asserted by the client and live RLS posture is the compensating control
  still being cut over (ADR-84 section 5).
- Q4: A single transport-policy checker in CI, so a new http client or endpoint
  cannot reintroduce a silent-downgrade door unnoticed.
