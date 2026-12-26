---
num: 83
area: security
title: "ADR-83: Production posture fails closed; OZ_PRODUCTION shapes the environment, not the guarantees"
status: ACCEPTED (2026-12-26) - owner ruling; implementation follows this record
---

# ADR-83: Production posture fails closed

**Status:** ACCEPTED (2026-12-26) - owner ruling
**Date:** 2026-12-26
**Owner:** the owner (ruling); cloud lane owns enforcement, ops owns the service environment
**Related:** ADR-75 (legacy token full access is loopback), apps/cloud-server/src/config.rs,
apps/cloud-server/src/main.rs, crates/kasirmu-api/src/routes/tokens.rs,
docs/operations/rls-cutover.md, docs/operations/runbook.md
**Tags:** security, deployment, fail-closed, rls, admin-key, production

---

## 1. Context

Four hard controls are keyed on one optional environment variable, OZ_PRODUCTION:

- refuse to boot without OZ_API_SECRET (otherwise a compiled-in dev JWT secret is used);
- refuse to boot without OZ_ADMIN_KEY (otherwise token minting, settings with a decrypted
  SMTP password, plan changes and the outbound webhook registry are open);
- refuse to boot unless RLS posture is Enforced on the Postgres branch;
- require TLS for the database connection, and emit HSTS.

OZ_PRODUCTION appears in no compose file, no workflow and no Northflank configuration in the
repository; only the runbook tells the operator to set it. The shipped compose file does make
OZ_ADMIN_KEY mandatory at parse time, so the compose path is safe - but a hand-rolled or
console-configured deployment that forgets the flag boots "healthy" at a weaker posture.

## 2. Decision

**D1 - Admin key is mandatory, always.** The server refuses to boot when admin_key is unset,
regardless of environment. The only escape is OZ_ALLOW_OPEN_MINT=1, which is explicit,
logged at ERROR at every boot, and documented as local-development-only.

**D2 - RLS posture is mandatory on Postgres.** The server refuses to boot unless the posture
is Enforced, regardless of OZ_PRODUCTION. The cutover window gets OZ_ALLOW_RLS_UNENFORCED=1,
also logged at ERROR, removed after the cutover.

**D3 - OZ_PRODUCTION keeps only environment-shaped behaviour.** HSTS, log format and similar
presentation choices may depend on it. Security guarantees may not.

**D4 - One boot report.** Startup logs one line naming every weakened control that an escape
hatch has enabled. Silence means full posture.

**D5 - Ops sets the flag.** The live Northflank service sets OZ_PRODUCTION=1 and the operator
confirms via /health that RLS is enforced and the secrets are configured. This is an ops
action with an owner, not a code change.

## 3. Consequences

- A forgotten variable can no longer silently disable four controls.
- Local development needs one explicit flag when running without an admin key; that is the
  intended cost, and it makes the weakening visible to every reader of the log.
- Tests must pin: boot refuses without admin key; boot refuses with malformed master key;
  boot refuses on Unenforced RLS; each escape hatch boots with an ERROR line.

## 4. Alternatives rejected

- **Default OZ_PRODUCTION to true in code** - breaks every local run and test fixture, and
  teaches teams to set the flag to 0 reflexively.
- **Warn instead of refuse** - the current behaviour, and how the control came to be absent
  from every deployment artifact while the docs said "must".
