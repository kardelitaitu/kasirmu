# Plan - Security remediation for the 2026-12-26 audit

**Status:** IN PROGRESS - rulings accepted (ADR-81, ADR-82, ADR-83); no item implemented yet.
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

| ID | Item | Sev | Wave | Primary files | Acceptance |
|----|------|-----|------|---------------|------------|
| H1 | Master key must fail closed when present but malformed; zeroize; legacy writes retired | High | 0 | crates/kasirmu-crypto/src/lib.rs, boot call sites | cargo test -p kasirmu-crypto |
| H2 | Gift-card redemption inside settlement, capped by re-derived due, tender row written | High | 1 | core/db/gift_cards.rs, bridge/gift_cards.rs, sales_checkout.rs | cargo test -p kasirmu-core -p kasirmu-bridge |
| H3 | Staff writes scope-checked; caller must cover target and every granted scope | High | 1 | bridge/staff.rs, core/db/assignments.rs, bridge/ctx.rs | cargo test -p kasirmu-bridge |
| H4 | Bounded decompression and JSON parse on .kasirpkg import | High | 1 | core/kasirpkg.rs, bridge/src/data.rs | cargo test -p kasirmu-core -p kasirmu-bridge |
| H5 | Admin key and RLS posture mandatory; OZ_PRODUCTION no longer gates guarantees | High | 2 | cloud-server/config.rs, cloud-server/main.rs | cargo check -p kasirmu-cloud + targeted tests |
| M1 | Entitlement from verified payload; degrade to free and revalidate (ADR-81) | Medium | 3 | core/subscription.rs, license_cache.rs, entitlements.rs | cargo test -p kasirmu-core |
| M2 | Webhook SSRF: no redirects, private-range rejection per hop, IP pinning | Medium | 2 | cloud-server/outbound_webhooks.rs | cargo test -p kasirmu-cloud |
| M3 | Token revocation via terminal token_epoch; cap device-token lifetime | Medium | 3 | api/auth.rs, api/routes/terminals.rs, api/pg/terminals.rs | cargo test -p kasirmu-api |
| M4 | /metrics authenticated; per-tenant label removed | Medium | 2 | cloud-server/main.rs, metrics.rs | cargo test -p kasirmu-cloud |
| M5 | Role authoring: grants subset of caller, Owner exempt, audit event | Medium | 3 | bridge/staff.rs, core/db/roles.rs | cargo test -p kasirmu-bridge |
| M6 | LAN PSK v2: Argon2id with per-store salt, per-device static key, v1 read-only | Medium | 3 | lan/noise.rs, lan/peer.rs, lan/lib.rs | cargo test -p kasirmu-lan |
| M7 | Advisory scanning blocking after a two-week report window; dated ignores — **landed 2026-12-26 in altered form** (`d58d1d0ac`): legs went blocking immediately rather than after a report window, with pre-existing findings dated in an expiring allowlist (2027-01-25) instead of ignore files; gitleaks joined `static-gates`, Trivy/govulncheck/npm-audit/cargo-deny the path-gated `dependency-audit` job. Ruleset promotion still pending its criteria | Medium | 4 | .github/workflows/dev-ci.yml, deny.toml, .cargo/audit.toml | local cargo deny check + workflow lint |
| M8 | Postgres image refs and GC path; per-tenant quota; one-shot orphan sweep | Medium | 3 | api/routes/images.rs, cloud-server/image_gc.rs | cargo test -p kasirmu-api -p kasirmu-cloud |
| M9 | Receivable currency derived from sale or store default | Medium | 3 | core/db/receivables.rs, bridge/receivables.rs | cargo test -p kasirmu-core -p kasirmu-bridge |
| M10 | Narrow the public Caddy admin surface; backups not publicly routable | Medium | 4 | apps/unified/Caddyfile | manual route review + healthcheck |
| M3c | Licence API-key seal under the install key; migrate legacy on write | Medium | 3 | bridge/license.rs, core/settings.rs | cargo test -p kasirmu-bridge |
| M10b | v1 package headers flagged unauthenticated; preview warns | Medium | 3 | core/kasirpkg.rs, bridge/src/data.rs | cargo test -p kasirmu-core |
| L1 | CSV formula neutralisation shared by audit and export writers | Low | 5 | bridge/audit.rs, export/src/lib.rs | cargo test -p kasirmu-bridge -p kasirmu-export |
| L2 | Loopback API Host validation and public-route rate limit | Low | 5 | local-api/lib.rs, api/lib.rs | cargo test -p kasirmu-local-api |
| L3 | Login timing equalisation; server-issued device ids | Low | 5 | bridge/auth.rs | cargo test -p kasirmu-bridge |
| L4 | Backup requires session + DATA_EXPORT | Info | 5 | bridge/src/data.rs, desktop commands/data.rs | cargo test -p kasirmu-bridge |
| L5 | Unscoped opener grant replaced by URL scope | Low | 5 | capabilities/*.json, ui/src/api/browser.ts | npm run typecheck from ui/ |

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
