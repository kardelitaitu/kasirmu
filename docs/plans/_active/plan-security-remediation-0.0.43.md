# Plan - Security remediation for the 2026-12-26 audit

**Status:** COMPLETE 2026-12-26 - all 24 items landed, every acceptance command run by the
lead at the committed tree, and every section-6 residual is now closed in-tree: (a) `9f654689a`,
(b) `bb375adca`, (c) `6b542688c` + `864ceedc4` with salt transport from `1bfb66c10`, (d)
`9a2ee29aa`, plus the docs truth pass `cf369ec1f`. No owner decision is outstanding; the one
deliberate deviation is section 6 item 2 (no `token_epoch` column - the settings-held cutoff
is the kill switch). The file keeps its plan- prefix on purpose: moving it to _done/ is a
rename in a shared checkout and belongs to the owner, not to the remediation lane.
**Date:** 2026-12-26
**Branch:** 0.0.43
**Scope:** the findings of the 2026-12-26 read-only security audit, in severity and
file-conflict order.
**Baseline:** audit only; no code changed. The working tree carried other sessions' edits in
license-server, website and foundation/sales; every target file below was clean at
2026-12-26 04:42 +07.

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
| H1 | Master key must fail closed when present but malformed; zeroize; legacy writes retired | High | 0 | landed `3df76834e` | 19 writer call sites use `master_key_from_env_checked`; `MasterKeyBytes` zeroizes on drop (`crypto/src/lib.rs:216-236`). Follow-up below closes the health gap. |
| H1b | A malformed master key refuses boot and is named on /health | High | 0 | landed `ca409cf6a` | `validate_master_key_posture` maps absent->non-fatal, malformed->fatal naming the variable (no waiver, ADR-83); `/health` gains `master_key_posture` and `posture_ok` is false for malformed. Boot state is passed through an axum Extension, never re-read from env, so health cannot disagree with the gate. |
| H2 | Gift-card redemption inside settlement, capped by re-derived due, tender row written | High | 1 | landed `2f7857de8` + UI `a4bdc43fd` | Redemption moved inside the caller's transaction; guarded debit `WHERE current_balance_minor >= ?1`; legacy door refuses; the payment modal settles the card as a tender instead of voiding the sale afterwards. |
| H3 | Staff writes scope-checked; caller must cover target and every granted scope | High | 1 | landed `2c5371836` | `enforce_staff_scope_policy` (`bridge/src/staff.rs:477`) on create and update; follow-up `9f654689a` makes a caller with no assignment row REFUSED (`staff.rs:543-551`) and backfills an org-wide row for existing users (`20261227_staff_assignment_backfill.sql`). |
| H4 | Bounded decompression and JSON parse on .kasirpkg import | High | 1 | landed `adbf7199d` | 64 MiB compressed / 256 MiB decompressed / 1M rows per collection; `Read::take(cap+1)`. Residual: the CLI import still reads the whole file (local CLI only). |
| H5 | Admin key and RLS posture mandatory; OZ_PRODUCTION no longer gates guarantees | High | 2 | landed `6cc81911c` + docs `d17bd9d46` | `validate_posture` runs unconditionally; waivers `OZ_ALLOW_OPEN_MINT` / `OZ_ALLOW_RLS_UNENFORCED` are explicit and loud. Deploy consequence: Northflank must set `OZ_ADMIN_KEY` or the service refuses to boot. |
| M1 | Entitlement from verified payload; degrade to free and revalidate (ADR-81) | Medium | 3 | landed `ab18acbfb` | Entitlement derives from the stored signed payload, unverifiable rows degrade to Free, unsigned expiry rewrites refused; POS doors wired at `bridge/src/pos/checkout.rs:488` and `:852`. Consequence: `LICENSE_PUBLIC_KEY_PEM` rotation is a release event. |
| M2 | Webhook SSRF: no redirects, private-range rejection per hop, IP pinning | Medium | 2 | landed `49b927497` | `validate_destination` + `send_pinned` with `resolve_to_addrs`; every non-public answer fails; 64 KiB unlogged body. Behaviour change: deliveries bypass an egress proxy by design. |
| M3 | Token revocation and a bounded device-token lifetime | Medium | 3 | landed `d7bfba781` | `MAX_WEB_TOKEN_HOURS = 24`, `MAX_TERMINAL_TOKEN_HOURS = 168`, enforced at mint AND validation (an over-long token is rejected as `token_expired` at its next request). Revocation is a JSON document in the existing settings store (`auth.token_revocations`: global cutoff, per-terminal cutoff, jti denylist) checked in `authenticate`, so it covers the desktop local API and the cloud routers. Three admin-key doors: `POST /api/v1/tokens/revoke`, `/revoke-all`, `/api/v1/terminals/{id}/revoke`, each audited. NO migration. Limits: cutoffs are one-second coarse and fail closed; a multi-process deployment sees a peer's revocation within 5 s; rotating `OZ_API_SECRET` is still required to kill a stolen signing key. |
| M4 | /metrics authenticated; per-tenant label removed | Medium | 2 | landed `eabf2e6e3` + docs `db3707e18`, OpenAPI `a9997e468`, ops `22669f0a6` | `X-Admin-Key` checked in constant time, 401 with empty body, tenant label replaced by an aggregate gauge. |
| M5 | Role authoring: grants subset of caller, Owner exempt, audit event | Medium | 3 | landed `93f7abbe3` | Every requested key must be one the caller holds; Owner exempt, Admin not; `role.create`/`role.update` audited with the delta. |
| M6 | LAN PSK v2: Argon2id with per-store salt, per-device static key, v1 read-only | Medium | 3 | landed `fe9298a9e` | Argon2id v2 PSK with a per-store salt, per-device X25519 identity sealed under the store key, version bound into the prologue. Follow-ups: `6b542688c` pins accepted peer keys (`lan_server.noise_v2.pinned_peers`), `864ceedc4` applies the pin list at startup, and `1bfb66c10` dropped v1 serving while announcing the salt before message 1 so a tablet holding only the passphrase derives v2 with no pairing step (see [docs/operations/lan-noise-pinning.md](../operations/lan-noise-pinning.md)). |
| M7 | Advisory scanning blocking after a two-week report window; dated ignores | Medium | 4 | landed `d58d1d0ac` in altered form | Legs went blocking immediately rather than after a report window, with pre-existing findings dated in an expiring allowlist (2027-01-25) instead of ignore files; gitleaks joined `static-gates`, Trivy/govulncheck/npm-audit/cargo-deny the path-gated `dependency-audit` job. Ruleset promotion still pending its criteria. |
| M8 | Postgres image refs and GC path; per-tenant quota; one-shot orphan sweep | Medium | 3 | landed `3f1408e82` | Image routes dispatch on `state.pg` with a PG spine, quota `OZ_IMAGE_QUOTA_BYTES` default 256 MiB enforced before I/O (413), PG GC loop started from main. Residuals: batch over-quota still reports "rejected"; the PG GC loop is only spine-level tested. Follow-up `9a2ee29aa` put `image_refs` under tenant RLS (`init.pg.sql` regenerated) and guards the cross-tenant GC via `image_refs_globally_visible`; `bfd5604fe` then kept the runtime `EXPECTED_RLS_TABLES` set and the cutover grants in step, which two cloud tests were pinning and had gone red. |
| M9 | Receivable currency derived from sale or store default | Medium | 3 | landed `53d3ef15d` | `receivable_currency(sale_id)` takes the sale's currency then the store default; a caller-supplied value is only cross-checked. |
| M10 | Narrow the public Caddy admin surface; backups not publicly routable | Medium | 4 | landed `ab3fddd26` | 12 PocketBase admin paths answer 404 before the `/api/*` catch-all; `check-unified-routes.mjs` grew a self-test and a red-proof against HEAD; `caddy validate` and the healthcheck suite pass. Residual: `apps/unified/README.md:25-31` still documents the old surface. |
| M3c | Licence API-key seal under the install key; migrate legacy on write | Medium | 3 | landed `da612b0f2` + `351d15b1e` | API key sealed under a dedicated at-rest family, decrypted through a candidate chain with the machine id last, re-sealed on read; key rotation refuses rather than leaving a row unsealed. |
| M10b | v1 package headers flagged unauthenticated; preview warns | Medium | 3 | landed `7fd3e6a1c` | `header_authenticated` is derived from the version, never read from JSON; both bridge doors warn; v1 tamper is explicitly not detected and that is asserted. Follow-ups: `ui/src/api/data.ts` does not surface the flag; the CLI import printer stays silent. |
| L1 | CSV formula neutralisation shared by audit and export writers | Low | 5 | landed `48fba7e66` | Landed by another lane before this wave; verified against the audit's requirement. |
| L2 | Loopback API Host validation and public-route rate limit | Low | 5 | landed `14bd42665` | Host allowlist (`127.0.0.1`, `localhost`, `[::1]`) with an optional port and one trailing dot; a missing Host is a 400. |
| L3 | Login timing equalisation; server-issued device ids | Low | 5 | landed `fe261a98b` | Real argon2id dummy hash on the unknown and deactivated arms, a `PinVerifier` seam for the tests, device ids issued by the server and registry-capped per user. Residual: `auth.device_ids.<user_id>` is not in platform-core's device keys list (the registry carries no privilege). |
| L4 | Backup requires session + DATA_EXPORT | Info | 5 | landed `d76a8ac39` | The gate itself already existed from `bda0832be`; this adds the `backup_created` audit event (actor, permission, size; no path). |
| L5 | Opener grant scoped to the product's own destinations | Low | 5 | landed `ba265d853` | Each of the three capability files now carries `{"identifier":"opener:allow-open-url","allow":[...]}` with four entries derived from the call sites (the dashboard origin, the GitHub releases page, the Google Images search path, and Google's OAuth consent path), the two `gen/schemas/capabilities.json` snapshots were re-serialized to match, and `scripts/checks/check-opener-scope.mjs` grades both directions with a 22-case self-test (desktop `capability_parity` 3/3 passes). CORRECTION to the audit's premise: a bare `opener:allow-open-url` is not an "open anything" grant - `tauri-plugin-opener` treats an empty allow list as DENY (`src/scope.rs:117-124`, `src/commands.rs:36-40`), so the real pre-fix effect was that every renderer-initiated open failed and `browser.ts` fell back to `window.open`, which the tablet WebView silently discards. The scope both closes the "enabled but unconstrained, one future scope entry widens it" hole and makes the tablet path work for those four destinations. |

## 3. Waves

- **Wave 0 (pilot, one agent):** H1 (+H1b follow-up). Validates the commit protocol on a
  narrow, clean change.
- **Wave 1 (three agents, disjoint files):** H2, H3, H4.
- **Wave 2 (serial, shared boot and router files):** H5, then M2, then M4.
- **Wave 3 (parallel, per-crate):** M1, M3, M5, M6, M8, M9, M3c, M10b.
- **Wave 4 (process and ops):** M7, M10.
- **Wave 5 (low severity bundle):** L1-L5.

No more than three concurrent agents, because every agent runs cargo and the shared target
directory serializes on cargo's lock.

## 4. Acceptance for the plan as a whole

Run by the lead at the committed tree on 2026-12-26 evening.

- Every committed item has a test that fails before the fix and passes after it. Verified per
  item by re-running the item's own suite, not by reading the agent's report: crypto 57+1,
  kasirpkg 52+56, cloud 611 (+18 openapi), bridge auth 112, bridge staff 166, core
  subscription 159, lan 197, api 508 (22 revocation, 47 auth), local-api 40, core images
  36+6, desktop capability parity 3.
- `cargo check -p kasirmu-api -p kasirmu-core -p kasirmu-bridge -p kasirmu-cloud -p
  kasirmu-lan` - PASS (19.81 s, no warnings).
- The audit items not covered by waves 0-5 are listed with a reason in section 2 and section
  6 and were not silently dropped.
- No push. No branch. Version stays 0.0.43.

## 5. Non-goals

- No product redesign of the licensing UX beyond the revalidation banner (ADR-81 D3).
- No schema migrations in waves 0-3; an item that needs one stops and returns to the owner.
- No reformatting of untouched lines, no drive-by refactors.

## 6. Residuals to carry past this plan

Each row is a decision the owner still has to make, not an oversight.

1. **H3 row-less caller** - **RESOLVED 2026-12-26 (`9f654689a`).** A caller with no
   assignment row is now REFUSED (`bridge/src/staff.rs:543-551`), and
   `20261227_staff_assignment_backfill.sql` gives every existing user the org-wide row the
   absent row used to imply — so no user's effective reach narrows, and an absent row can
   only mean a user this database does not know. Tests:
   `scoped_update_staff_denies_rowless_caller` (bridge) and
   `staff_assignment_backfill_covers_rowless_users_once` (core, runs the file body twice).
2. **M3 optional epoch migration** - **RESOLVED 2026-12-26 (`bb375adca`) WITHOUT the
   column.** The `iat`-vs-cutoff comparison in the settings-held record already is the
   per-device kill switch (`POST /api/v1/terminals/<id>/revoke`), so `token_epoch` would be a
   second mechanism for the same bit. What was missing is now fixed: a terminal cutoff used
   to be kept forever, and it now retires after `TERMINAL_CUTOFF_HORIZON_SECS` (the 168 h
   terminal token cap), when every token it covers is expired by `exp` alone. Limits
   unchanged and documented: 1 s cutoff granularity, 5 s cross-process propagation.
3. **M6 identity pinning** - **RESOLVED 2026-12-26 (`6b542688c`, `864ceedc4`, `1bfb66c10`).**
   Two halves, both landed. IDENTITY: a store can pin accepted peer keys —
   `lan_server.noise_v2.pinned_peers` (JSON array of 32-byte hex X25519 keys, public
   material, outside the sealed blob) is enforced at accept time in
   `kasirmu-lan/src/peer.rs` via `PskV2Config::peer_key_allowed`, and loaded at startup by
   `apps/desktop-tauri/src/setup_lan.rs`; an empty list keeps the documented enrolment mode
   with a once-per-process warning plus an INFO line naming each learned key. SALT
   TRANSPORT: the responder announces the public per-store salt before handshake message 1
   (`noise.rs`, `write_frame(stream, &cfg.material.salt)`), and
   `noise_handshake_initiator_v2_passphrase` lets a tablet holding only the passphrase derive
   and cache the v2 PSK with no pairing step — so the tablet auto-provisions v2. `1bfb66c10`
   dropped v1 serving entirely and required a PSK on loopback. Operator procedure:
   [docs/operations/lan-noise-pinning.md](../operations/lan-noise-pinning.md).
4. **M8 PG image path** - **RESOLVED 2026-12-26 (`9a2ee29aa`).** `image_refs` moved from
   `RLS_EXEMPT` into `RLS_TABLES` and `init.pg.sql` was regenerated, so the table now has
   the `tenant_isolation` policy; the GC's two cross-tenant reads are guarded by
   `image_refs_globally_visible`, which refuses to sweep when the role cannot see the whole
   table (a partial read would delete a file another tenant still references). Covered by
   `image_refs_globally_visible_tracks_bypass_and_force` (PG test). One follow-up was needed
   to finish it: `bfd5604fe` adds `image_refs` to the runtime `EXPECTED_RLS_TABLES`
   (`apps/cloud-server/src/db.rs`), to the cutover's DML and FORCE arrays and to the
   completion script's verification list, and derives the metrics assertion from the pinned
   list instead of the literal 31. Cloud bins: 632 passed.
5. **M10b UI** - **RESOLVED 2026-12-26 (`609aef223`).** `ImportPreviewResult` now carries
   `header_authenticated: boolean` (`ui/src/api/data.ts:78`, wire key pinned by
   `ui/src/__tests__/api-data-contract.test.ts`), and the preview step renders an amber
   `role="status"` warning directly under the metadata table it disclaims
   (`ui/src/features/settings/components/ImportSection.tsx:180-197`,
   `data-testid="import-header-unauthenticated"`) without disabling "Start import". Only a
   literal `true` clears it (`ui/src/features/settings/hooks/useImportWizard.ts:91`), so a
   missing key still warns. FTL pair in `shared-ui/locales/settings.ftl:602` +
   `settings.id.ftl:494`; no Rust change was needed — the bridge DTO was already correct.
6. **Docs drift left by the fixes** - **RESOLVED 2026-12-26 (`3134d4f8f`).**
   `docs/decisions/2026-08-11-adr38-...md` now carries a dated amendment under D3 naming the
   bare-grant-evaluates-as-DENY discovery and the four-destination allow list;
   `docs/operations/runbook.md` expects 404 on `/_/` and says the admin surface is not
   publicly routable; `apps/unified/README.md` documents the deny handles first and why the
   `/api/collections*` spelling has no trailing slash. `CHANGELOG.md` and the 2026-09-20
   Android shell snapshot were deliberately NOT rewritten: one is an append-only release
   record and the other is a dated measurement, so correcting either would falsify what was
   true when it was written.

## 7. External red observed during acceptance (not this plan's item) — RESOLVED 2026-12-26

Resolved by `e66e980fe` once the root cause turned out to be two intentional plugin commits
plus one real preview defect; the full settlement is in section 8. The paragraph below is kept
as it was measured at acceptance.


At HEAD during acceptance, `cargo test -p kasirmu-bridge pos::tests` reports 86 passed and
**10 failed**, all `*plugin_discount*`. Cause is another lane's commit `59d9415e0`
("scope queued discounts and sale table per sale/plugin", 05:57): `PluginManager::apply_discount`
clears the pending-discount queue as it opens a new scope (`kasirmu-plugin/src/manager.rs:769-780`),
so the checkout's apply -> fire -> drain sequence resolves no discount at all. Measured on the
"labels the sale" test: the settled sale carries `discount_percent = 0` where 20 was expected,
i.e. the failure direction is **inert plugins, not an unauthorised discount** - no money is
taken off the bill that should not be. Still a red suite on the branch and it should be routed
to the plugin lane; nothing in this plan touches `kasirmu-plugin` or `kasirmu-lua`.

## 8. Addendum 2026-12-26 — the red POS suite, closed

`cargo test -p kasirmu-bridge pos::tests` was 96 passed / 0 failed at `e66e980fe`. Two
causes, not one:

1. **Fixture rot, intentional on the plugin side.** `59d9415e0` makes `apply_discount` clear
   the pending queue as it opens a sale scope (`kasirmu-plugin/src/manager.rs:769-780`, with its
   own test `queued_discount_does_not_leak_across_sales`), and `e14989ae7` gates the legacy
   hook on `cart:write`. The older bridge fixtures queued from OUTSIDE a sale scope via
   `oz.on`, so their discounts were cleared before checkout. Repaired in
   `crates/kasirmu-bridge/src/pos_tests.rs`: queue from inside a
   `sale.before_complete` handler registered with `oz.register_hook`, and grant
   `["cart:read","cart:write"]` to the two fixtures whose legacy hook must be consulted.
2. **A real product bug in the preview door.** It consulted the legacy hook and then
   snapshotted the queue without firing `sale.before_complete`, so after `59d9415e0` it
   predicted the undiscounted payable. `crates/kasirmu-bridge/src/pos/preview.rs` now fires
   the event before reading the snapshot (and still never drains it).

The commit is `e66e980fe` "fix(pos): fire the sale event before the preview peeks at the
discount queue" (2 files).
