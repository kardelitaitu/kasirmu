# Plan - Security remediation for the 2026-12-26 audit

**Status:** IN PROGRESS - rulings accepted (ADR-81, ADR-82, ADR-83); 21 of 23 items landed,
M3 in flight, L5 blocked on a red UI gate.
**Date:** 2026-12-26
**Branch:** 0.0.43
**Scope:** the findings of the 2026-12-26 read-only security audit, in severity and
file-conflict order.
**Baseline:** audit only; no code changed. The working tree carried other sessions' edits in
license-server, website and foundation/sales; every target file below was clean at
2026-12-26 04:42 +07.

The plan- token is intentional. done- is earned only when this file's acceptance commands
have run and passed (AGENTS.md section 7.4).

## 1. Operating rules

- One item, one commit, explicit pathspec (AGENTS.md section 7.3). New sibling test files use
  the chained add-then-commit form.
- Immediately before committing: git --no-optional-locks status --porcelain -- <paths>.
  Anything dirty that the author did not write means STOP and report; never sweep another
  session's work.
- Verify with git show --stat that the commit holds exactly the intended files.
- Never push, never branch, never amend, reset or stash.
- Stop and report instead of committing if a fix needs a migration, changes a public
  signature used by more than about five call sites, or cannot make its narrow test suite
  pass.
- Money is i64 minor units. Database writes live inside a transaction. Tests live in sibling
  *_tests.rs files.

## 2. Ledger

Severity is the audit's. Wave 0 is the pilot; wave 1 runs three agents on disjoint files.
Every "landed" sha below was reviewed by the lead, who re-ran the item's acceptance command
rather than trusting the agent's report.

| ID | Item | Sev | Wave | Status | Evidence / residual |
|----|------|-----|------|--------|---------------------|
| H1 | Master key must fail closed when present but malformed; zeroize; legacy writes retired | High | 0 | landed `3df76834e` | 19 writer call sites use `master_key_from_env_checked`; `MasterKeyBytes` zeroizes on drop (`crypto/src/lib.rs:216-236`). Residual: the health field `portable_derivation_uses_master_key` still reports false for a malformed key; belongs to the ADR-83 boot report. |
| H2 | Gift-card redemption inside settlement, capped by re-derived due, tender row written | High | 1 | landed `2f7857de8` + UI `a4bdc43fd` | Redemption moved inside the caller's transaction; guarded debit `WHERE current_balance_minor >= ?1`; legacy door refuses; the payment modal settles the card as a tender instead of voiding the sale afterwards. |
| H3 | Staff writes scope-checked; caller must cover target and every granted scope | High | 1 | landed `2c5371836` | `enforce_staff_scope_policy` (`bridge/src/staff.rs:477`) on create and update. Residual: a caller with no assignment row is still allowed (`staff.rs:488-489`, spec 0048 ruling 5) - fail-open legacy hole needing a backfill migration and a deny default. |
| H4 | Bounded decompression and JSON parse on .kasirpkg import | High | 1 | landed `adbf7199d` | 64 MiB compressed / 256 MiB decompressed / 1M rows per collection; `Read::take(cap+1)`. Residual: `crates/kasirmu-cli/src/commands/kasirpkg/import.rs:155` still reads the whole file (local CLI only). |
| H5 | Admin key and RLS posture mandatory; OZ_PRODUCTION no longer gates guarantees | High | 2 | landed `6cc81911c` + docs `d17bd9d46` | `validate_posture` runs unconditionally; waivers `OZ_ALLOW_OPEN_MINT` / `OZ_ALLOW_RLS_UNENFORCED` are explicit and loud; `/health` reports `posture_ok`. Deploy consequence: Northflank must set `OZ_ADMIN_KEY` or the service refuses to boot. |
| M1 | Entitlement from verified payload; degrade to free and revalidate (ADR-81) | Medium | 3 | landed `ab18acbfb` | Entitlement now derives from the stored signed payload, unverifiable rows degrade to Free, unsigned expiry rewrites refused; POS doors wired at `bridge/src/pos/checkout.rs:488` and `:852`. Consequence: `LICENSE_PUBLIC_KEY_PEM` rotation is a release event. |
| M2 | Webhook SSRF: no redirects, private-range rejection per hop, IP pinning | Medium | 2 | landed `49b927497` | `validate_destination` + `send_pinned` with `resolve_to_addrs`; every non-public answer fails; 64 KiB unlogged body. Behaviour change: deliveries bypass an egress proxy by design. |
| M3 | Token revocation via terminal token_epoch; cap device-token lifetime | Medium | 3 | in flight | Agent restricted to a no-migration design (settings-held epoch/denylist) because migrations are owner-approval work; if only a global epoch is achievable it lands that and says so. |
| M4 | /metrics authenticated; per-tenant label removed | Medium | 2 | landed `eabf2e6e3` + docs `db3707e18`, OpenAPI `a9997e468`, ops `22669f0a6` | `X-Admin-Key` checked in constant time, 401 with empty body, tenant label replaced by an aggregate gauge. |
| M5 | Role authoring: grants subset of caller, Owner exempt, audit event | Medium | 3 | landed `93f7abbe3` | Every requested key must be one the caller holds; Owner exempt, Admin not; `role.create`/`role.update` audited with the delta. |
| M6 | LAN PSK v2: Argon2id with per-store salt, per-device static key, v1 read-only | Medium | 3 | landed `fe9298a9e` | Argon2id v2 PSK with a per-store salt, per-device X25519 identity sealed under the store key, version bound into the prologue, v1 accepted read-only with a deprecation warning. NOT landed: paired-peer identity pinning/allowlist and any transport for the salt to a tablet - both need the pairing-flow redesign. |
| M7 | Advisory scanning blocking after a two-week report window; dated ignores | Medium | 4 | landed `d58d1d0ac` in altered form | Legs went blocking immediately rather than after a report window, with pre-existing findings dated in an expiring allowlist (2027-01-25) instead of ignore files; gitleaks joined `static-gates`, Trivy/govulncheck/npm-audit/cargo-deny the path-gated `dependency-audit` job. Ruleset promotion still pending its criteria. |
| M8 | Postgres image refs and GC path; per-tenant quota; one-shot orphan sweep | Medium | 3 | landed `3f1408e82` | Image routes dispatch on `state.pg` with a PG spine, quota `OZ_IMAGE_QUOTA_BYTES` default 256 MiB enforced before I/O (413), PG GC loop started from main. Residuals: batch over-quota still reports "rejected"; `image_refs` remains in `RLS_EXEMPT` pending an `init.pg.sql` regen; the PG GC loop is only spine-level tested. |
| M9 | Receivable currency derived from sale or store default | Medium | 3 | landed `53d3ef15d` | `receivable_currency(sale_id)` takes the sale's currency then the store default; a caller-supplied value is only cross-checked. |
| M10 | Narrow the public Caddy admin surface; backups not publicly routable | Medium | 4 | landed `ab3fddd26` | 12 PocketBase admin paths answer 404 before the `/api/*` catch-all; `check-unified-routes.mjs` grew a self-test and a red-proof against HEAD; `caddy validate` and the healthcheck suite pass. Residual: `apps/unified/README.md:25-31` still documents the old surface. |
| M3c | Licence API-key seal under the install key; migrate legacy on write | Medium | 3 | landed `da612b0f2` + `351d15b1e` | API key sealed under a dedicated at-rest family, decrypted through a candidate chain with the machine id last, re-sealed on read; key rotation refuses rather than leaving a row unsealed. |
| M10b | v1 package headers flagged unauthenticated; preview warns | Medium | 3 | landed `7fd3e6a1c` | `header_authenticated` is derived from the version, never read from JSON; both bridge doors warn; v1 tamper is explicitly not detected and that is asserted. Follow-ups: `ui/src/api/data.ts` does not surface the flag; the CLI import printer stays silent. |
| L1 | CSV formula neutralisation shared by audit and export writers | Low | 5 | landed `48fba7e66` | Landed by another lane before this wave; verified against the audit's requirement. |
| L2 | Loopback API Host validation and public-route rate limit | Low | 5 | landed `14bd42665` | Host allowlist (`127.0.0.1`, `localhost`, `[::1]`) with an optional port and one trailing dot; a missing Host is a 400. |
| L3 | Login timing equalisation; server-issued device ids | Low | 5 | landed `fe261a98b` | Real argon2id dummy hash on the unknown and deactivated arms, a `PinVerifier` seam for the tests, device ids issued by the server and registry-capped per user. Residual: `auth.device_ids.<user_id>` is not in platform-core's device keys list (the registry carries no privilege). |
| L4 | Backup requires session + DATA_EXPORT | Info | 5 | landed `d76a8ac39` | The gate itself already existed from `bda0832be`; this adds the `backup_created` audit event (actor, permission, size; no path). |
| L5 | Unscoped opener grant replaced by URL scope | Low | 5 | pending | Blocked: the capability change needs `npm run typecheck` from `ui/`, and the UI tree is red from another lane's in-flight API migration. Will land when that tree compiles. |

## 3. Waves

- **Wave 0 (pilot, one agent):** H1. Validates the commit protocol on a narrow, clean change.
- **Wave 1 (three agents, disjoint files):** H2, H3, H4.
- **Wave 2 (serial, shared boot and router files):** H5, then M2, then M4.
- **Wave 3 (parallel, per-crate):** M1, M3, M5, M6, M8, M9, M3c, M10b.
- **Wave 4 (process and ops):** M7, M10.
- **Wave 5 (low severity bundle):** L1-L5.

No more than three concurrent agents, because every agent runs cargo and the shared target
directory serializes on cargo's lock.

## 4. Acceptance for the plan as a whole

- Every committed item has a test that fails before the fix and passes after it.
- cargo check -p kasirmu-api -p kasirmu-core -p kasirmu-bridge -p kasirmu-cloud -p kasirmu-lan
  passes.
- The audit items not covered by wave 0-5 are listed with a reason in section 2 and were not
  silently dropped.
- No push. No branch. Version stays 0.0.43.

## 5. Non-goals

- No product redesign of the licensing UX beyond the revalidation banner (ADR-81 D3).
- No schema migrations in waves 0-3; an item that needs one stops and returns to the owner.
- No reformatting of untouched lines, no drive-by refactors.

## 6. Residuals to carry past this plan

Each row is a decision the owner still has to make, not an oversight.

1. **H3 row-less caller** - a staff caller with no assignment row is treated as unrestricted
   (`bridge/src/staff.rs:488-489`). Needs a backfill migration plus a deny default; the
   migration is owner-approval work.
2. **M3 per-token vs global revocation** - see the M3 row; if only a global epoch lands, a
   per-device revoke needs a `jti` denylist table, i.e. a migration.
3. **M6 identity pinning** - v2 derives a strong PSK and each device has its own static key,
   but nothing persists an accepted-peer allowlist, so a passphrase holder can still complete
   a handshake with their own device key. Needs the pairing-flow redesign, plus a salt
   transport for tablets (they remain v1-only this release).
4. **M8 PG image path** - the `image_refs` table is still in `RLS_EXEMPT` until
   `init.pg.sql` is regenerated; the PG GC loop has no end-to-end test.
5. **M10b UI** - `ui/src/api/data.ts` does not carry `header_authenticated` into the import
   preview, so the operator sees the CLI's silence rather than the warning.
6. **H1 health flag** - `portable_derivation_uses_master_key` still reports false for a
   malformed key instead of surfacing the boot refusal in `/health`.
7. **Unscoped opener grant (L5)** - pending.
