---
num: 81
area: security
title: "ADR-81: Entitlement is the verified licence payload, never the row"
status: ACCEPTED (2026-12-26) - owner ruling; implementation follows this record
---

# ADR-81: Entitlement is the verified licence payload, never the row

**Status:** ACCEPTED (2026-12-26) - owner ruling
**Date:** 2026-12-26
**Owner:** the owner (ruling); licence lane owns enforcement
**Related:** ADR-72 (the licence verdict opens the dashboard), ADR-5 (subscription signature),
crates/kasirmu-core/src/subscription.rs, crates/kasirmu-core/src/license_cache.rs,
crates/kasirmu-core/src/entitlements.rs, crates/kasirmu-license/src/crl.rs
**Tags:** security, licensing, entitlement, integrity, offline

---

## 1. Context

A licence row carries a signed payload and a signature. The signature is verified, and
then the verification result is not used for the decision that matters: entitlements are
built from the row columns (tier_key, expires_at), which the signature does not cover.
The refresh path can write those same columns from a server response without checking a
signature at all.

Consequence: a single UPDATE in the local SQLite upgrades the installation, and the stored
signature still verifies because it is over the untouched payload. The defect is not the
cryptography - RSA-2048 PKCS1v15 over SHA-256 is correctly implemented and the free-tier
sentinel is gated. The defect is that the verified artefact and the trusted artefact are
different values.

## 2. Decision

**D1 - One source of truth.** Entitlements are derived from the signed payload, after
verification, at read time. A denormalised column may exist for querying, but it may never
be the input to an entitlement decision.

**D2 - Bind the columns to the payload.** On load, recompute the canonical payload from the
row and require equality with the signed payload. Mismatch is a security event, not a
silent grant.

**D3 - Fail closed on entitlement, never on selling.** On mismatch the install degrades to
the free tier with a visible "licence needs revalidation" state, and a server refresh is
attempted. It does not become "blocked", and it does not stop completing sales. The POS must
keep taking money at 18:00 on a Saturday even when its licence row is damaged.

**D4 - Refresh may write status, not tier.** A TLS-authenticated, signature-verified server
response may update status. It may not write tier_key or expires_at unless the response
carries a payload that verifies and binds to those values.

**D5 - Support writes re-sign.** Any support or migration path that changes tier or expiry
must produce a freshly signed payload in the same operation. A bare UPDATE is not a support
procedure after this record. The tooling is part of this ruling's implementation, not a
follow-up.

**D6 - BOOTSTRAP_FREE stays free-tier-only.** The sentinel remains accepted only for
tier_key == "free" in release builds, as it already is.

## 3. Consequences

- A local database edit yields the free tier, not premium. Revenue control is restored.
- A legitimately hand-edited row loses paid features until the next successful refresh.
  Accepted only because D5 gives support a correct path in the same release.
- Tests must pin: tampered tier, tampered expiry, valid row, free sentinel, and a refresh
  that attempts to write tier without a payload.

## 4. Alternatives rejected

- **Hard-fail to blocked** - turns data damage or a support edit into a store outage;
  violates the ruling principle that selling never stops.
- **Refetch-only** - offline devices would keep granting from an unverified row for days.
- **Sign the whole row with the install key** - the install key is per device while licences
  are per tenant and must validate on replacement hardware; it does not remove the need for
  a server-signed payload.
- **A verified boolean column** - an attacker who can write tier can write the boolean.
  Verification must be recomputed, never cached as a flag.
