<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · The live owner-decision status surface. VERIFIED: the headline "all 14 decisions are settled, NOTHING IS OPEN — 9 implemented (D1-D5, D7-D9, D11) and 5 answered by ruling (D6, D10, D12-D14)" is consistent with the status table, where every row carries a ✅; all 17 cited paths resolve; `scripts/check-unified-routes.mjs` really exits 0 (7 prefixes), so D8's "gate is red on main right now" correction is right; `scripts/architecture-boundaries-baseline.json` really has `"entries": []` (D3); `oz_app` really appears 18x in `scripts/rls-cutover.sql` (D2); and the D7 claim of a verification-refusing load site holds (`crates/kasirmu-plugin/src/manager.rs` carries 15 signature/refuse references). REPAIRED (1 minor): the D1 row and the D1 answer prose both named the key-rotation command as the pre-rebrand `oz rekey`, where the shipped binary is `kasir`; both now read `kasir rekey` and RECORD that the module's own doc-comment still spells it `oz rekey` while its user-facing strings already say `kasir rekey` — that residue is in `crates/kasirmu-cli/src/commands/rekey.rs` (code, not doc, so flagged not patched). The prior 2026-10-07 audit note is preserved below as plain text, its delimiters stripped. NOT re-measured: the live behaviour of each implemented decision beyond the cited artefacts, and the effort/urgency estimates. This file carries no audit FOOTER by convention; none was added. -->

Prior audit note (2026-10-07, preserved verbatim with delimiters stripped): Audit 2026-10-07 (docs-auditor): claims checked against the tree, and they hold. This file carries no audit stamp, and unlike a pure research note it asserts things about the repository, so the assertions were traced rather than trusted. VERIFIED: the D2 status cell's boot assertion is exactly `report_rls_posture(pg_pool, config.production)` at `apps/cloud-server/src/main.rs:367`; D8's `scripts/check-unified-routes.mjs` exists and exits 0; and D13's citation arithmetic is right — `docs/plans/_active/manager-codebase-review.md` §13 is titled "Declared, documented, and inert" at `:455` with its table header at `:459`, separator at `:460` and ELEVEN data rows at `:461-:471`, so the parenthetical `(13)` is a section pointer and not a count. CORRECTED: D2's closing clause said "FORCE stays the follow-up, as sequenced"; FORCE shipped with `scripts/rls-cutover.sql` (22 tables) and the 7-table completion script. What has NOT happened is the DEPLOYMENT — live `https://license.kasir.mu/health` still answers `"rls_posture":"bypassed_by_owner_role"`. Recorded because the distinction matters: the work is written, the database is unchanged. NOT CHECKED: the D4-D7, D9-D11 cells' individual evidence, and the D12-D14 sections beyond their citations.
# Owner Decisions - D1 to D14

**Date:** 2026-09-24 (rulings); **status surface reconciled against the tree 2026-09-30.** **Version:** 0.0.40.
**Status: all 14 decisions are settled, and NOTHING IS OPEN — 9 implemented and verified in the tree (D1, D2,
D3, D4, D5, D7, D8, D9, D11), and 5 answered by ruling (D10, D12, D13, D14, and D6 on 2026-09-30, whose
recommendation was REVERSED). D6 was the last genuine owner ask; answering it unblocked C29, the final
unchecked item on the checklist.**

**Why this paragraph was rewritten, because the drift ran in BOTH directions and that is the finding.**
The previous version read *"D1-D11 are ruled — none is open … D12, D13 and D14 … ARE open — they are
asks, not rulings"*. Both halves were wrong. All three of D12–D14 were answered on 2026-09-29 and only
the index had not caught up; and going the other way, every status cell for D1–D9 and D11 advertised a
live High-severity risk while the recommendation had **already been carried out and verified**. Two
concrete examples of the cost: **D8's cell said "a required gate is red on main right now"** while
`check-unified-routes.mjs` exits 0 and its recorded blind spot is closed; and **D12's answer closed C35
a day before the checklist noticed**, leaving a phantom P1 in the open count. Each status cell below now
carries either a ✅ with the evidence that settles it, or a ⬜ naming the single blocker.

Companion to docs/plans/_active/manager-codebase-review.md and docs/plans/_active/manager-codebase-review-checklist.md. Each decision was analysed by a worker that traced the code before forming a view; every option below is priced against facts cited as file:line, and the recommendation is the manager's, not the analyst's. Three of these analyses **changed the review's own advice**, and those corrections are recorded at the end.

**How to use this with the checklist.** A decision here unblocks a checklist item; the checklist tells you when it is done. D1 and D2 gate C1 and C7. D3 gates C26. D4 gates C9. D5 gates C8 (and decides whether C8 is a feature or a runbook). D6 gates C29. D7 gates C2. D8 gates C27. **D9 gates the rest of C32** - added during implementation, after three workers refused to stamp a tenant that does not exist on the desktop path. **D10 gates C36** - the locations quota axis (and the tier limit it publishes) is provably unenforceable. **D11 re-scopes C10b** - the briefed `CHECK (qty >= 0)` contradicts a shipped feature, so the item is now the CONDITIONAL guard plus the two dead comments, and the unconditional constraint is the artifact for the other branch.

| # | Decision | Recommendation | Effort | Urgency |
|---|---|---|---|---|
| D1 | At-rest key scheme | Per-install keychain key **with re-encrypt on write**, preconditioned on a branch-tolerant reader | M (blocked on the reader) | ✅ **SETTLED 2026-09-30 — implemented.** `install_key.rs` (generate / park / promote / retire / resume) plus the opt-in key-rotation CLI (`kasir rekey` — the source doc-comment still spells it `oz rekey`); the branch-tolerant reader (`decrypt_or_fail_closed`) landed **first**, so option B's bricking mode never occurred. C1 ticked. |
| D2 | Tenant isolation | Ship the cutover **and** the oz_app role switch together; FORCE as the documented follow-up; add a boot assertion | S-M, ops change | ✅ **SETTLED 2026-09-30 — implemented.** `scripts/rls-cutover.sql` + the `oz_app` role; the boot assertion is live (`main.rs:367` -> `RlsPosture`, logged **and** on `/health`). **Updated 2026-10-07:** this cell said "FORCE stays the follow-up, as sequenced" — FORCE has since shipped. `scripts/rls-cutover.sql` itself now emits `ALTER TABLE %I FORCE ROW LEVEL SECURITY` (`:191`, over its table list), and `scripts/rls-cutover-force-remaining.sql` closes the gap the 20261002 cutover left (it FORCEd 22 of the 29 tables carrying a `tenant_isolation` policy). Live `https://license.kasir.mu/health` still answers `"rls_posture":"bypassed_by_owner_role"`, so the scripts are written and the DEPLOYMENT has not been run — posture is a property of the database, not of the file. Until that changes the boot gate refuses a production start (see `docs/records/audits/`). |
| D3 | Architecture rule vs tier order | Close the currency edge + a named rule for the 7 type shims now; move the types into foundation later | S now, L later | ✅ **SETTLED 2026-09-30 — implemented, PAST the recommendation.** ADR-61 closed **all eight** edges; the baseline is `{"entries": []}` and the checker reports 0 findings — **the 2026-11-07 deadline has nothing left to expire.** |
| D4 | qris-core licence | Make it **proprietary** (publish = false, clarify entry, fix README) | XS | ✅ **SETTLED 2026-09-30 — implemented.** `publish = false` (`ae68e8dde`, workspace-inherited by qris-core) and the README already states Proprietary / not published. |
| D5 | In-app restore | **Safe-mode restore on boot**, gated and integrity-checked; keep the CLI; do not auto-restore | M | ✅ **SETTLED 2026-09-30 — implemented, both shells.** The bridge writes `<db>.restore-request.json`; `recovery.rs` consumes it **before the DB opens** (desktop `:89`, mobile `:94`). Option D was not shipped. |
| D6 | LAN KDS | ~~Retire kasirmu-lan from the shipped path~~ **REVERSED — keep it, and label it honestly** | S (doc only) | ✅ **ANSWERED 2026-09-30 — option B REVERSED; the surface is KEPT under D13's class rule.** The recommendation rested on "no client in either shell", which is true about *clients* and silent about the *server*: desktop spawns `LanEventForwarder` **unconditionally at boot** (`lib.rs:948-979`) and subscribes three handlers, so the crate is neither redundant nor inert — it is *unwired-but-implemented*, the KEEP half of D13's rule. Its proposed mechanism was broken too (the crate inherits `workspace = true`, so a workspace `exclude` fails). C29 unblocked and ticked. |
| D7 | Plugin trust | **Signed/checksummed manifest + operator grant + gated hot-reload**, and delete the dead capability flags | M | ✅ **SETTLED 2026-09-30 — implemented.** `signature.rs` (RSA PKCS#1 v1.5 / SHA-256), `grants.rs` (operator grant store), and `manager.rs:215` **refuses the load** on verification failure. |
| D8 | Deployment shape | **Fix the unified routing** and widen the drift checker; unified is what production runs | S | ✅ **SETTLED 2026-09-30 — implemented.** `check-unified-routes.mjs` exits **0** (7 prefixes), and the blind spot is closed: it now reads `routeConstants` from every non-test `.go`. The "gate is red on main right now" line was stale. |
| D11 | `allow_negative_stock` vs the missing CHECK | **Keep the feature and enforce conditionally (A)** - an unconditional `qty >= 0` silently re-enables the guard the flag exists to opt out of, and ADR #17 plus the UI depend on it | M (migration + a `TRIGGER_MAP` PG port) | ✅ **SETTLED 2026-09-30 — implemented, BOTH backends.** SQLite `20261012_stock_summary_qty_nonnegative.sql` + the PG `stock_summary_qty_nonnegative_fn()` triggers, conditional on `allow_negative_stock` exactly as option A specified. |
| D10 | The locations quota axis | **Pin it now (C), make it real (A) when the sync vocabulary is next touched** - the tier limit is currently unenforceable by construction; choose A or B on whether `max_locations` is a sold term or an aspiration | XS for the pin, M for A | ✅ **ANSWERED 2026-09-29.** C now (the inert-axis pin), A when the sync vocabulary is next touched; **B declined** — `max_locations` stays published, treated as a term owed. |
| D9 | Desktop tenancy | **The desktop store DB is single-tenant by construction; the cloud applies the tenant at ingest** - do not thread a tenant into the terminal writers | S-M at the ingest boundary | ✅ **SETTLED 2026-09-30 — ruling in force, enforcement verified.** `check_tenant_integrity` runs at session boot (`session.rs:418`), so option B would be a boot failure; the ingest-side work is deferred to D10's sync-vocabulary trigger **by design**. |
| **D12** | **C35: build the terminal-tenant parameterization, or drop it?** | **Drop it, or re-scope to D9's ingest boundary** — C35's scheduled shape is the one D9 rules out, and it would make the app refuse to boot | XS to decide; S-M if re-scoped to ingest | ✅ **ANSWERED 2026-09-29** — option A: C35 closed as superseded by D9, with its premise retracted on the record. C35's checkbox stayed stale until 2026-09-30; it is now ticked. |
| **D13** | **Inert-but-intended surface: delete or keep?** | **Per-surface ruling needed** — `register_scale`, the syslog/eventlog/file sinks and `kasirmu-media` reach nothing, but each has a different reason and one is a documented Phase-2 seam | S per surface | ✅ **ANSWERED 2026-09-29** — class rule: *redundant-and-inert is deleted; unwired-but-implemented is kept and labelled*. Deletions landed 2026-09-29; the **labelling** landed 2026-09-30 (`d603af082`). C29 is now blocked on D6 alone. |
| **D14** | **C14(b): split the local-API admin key from the signing secret, and build the surface it needs?** | **A or C, never B** — splitting without the operator surface is inert AND doubles the plaintext copies | M–L if C | ✅ **ANSWERED 2026-09-29** — option A: the conflation is **accepted** with its reachability written down (loopback-only, empty CORS, no IPC surface); option B refused on the record. |

---

## D1 - Should the at-rest key scheme change, and is OZ_MASTER_KEY set anywhere?

**Deciding facts.** Nothing in the repository sets or documents OZ_MASTER_KEY: a tree-wide search finds 27 mentions and **zero** in ops/, scripts/, .github/, any compose or Dockerfile, or .env.example - the only prose is a changelog line and a runbook passage written in the hypothetical. Detection exists only on the cloud server, which warns at boot and publishes portable_derivation_uses_master_key on /health; **neither Tauri shell can report its own state**, because master_key_derivation_active() has no callers outside the server.

There is **no re-encryption path and no rotation mechanism**, and the read path is branch-intolerant by pinned design: a row written under the static derivation is refused by the master branch and vice versa, and the two are indistinguishable objects - same length, same alphabet, no header (crates/kasirmu-core/tests/credential_storage_form.rs:1042-1103). The legacy parameter is not a decrypt fallback; it selects the other KDF at call time. Only the two SMTP decryptors have a fallback, and it is a shape-gated **plaintext passthrough**, not a second key. key_rotation_status reports an age and derives no ciphertext.

**The consequence is the whole decision:** setting the key on a live install silently bricks five credential families and both PII columns, with recovery only by re-entering each credential - and two of the five have no production setter at all (set_rate_sync_api_key, set_lan_server_psk), so they cannot be re-entered through the product.

Blast radius: 7 write sites across 6 storage locations - settings.sync_api_key, sync_terminal_secret, pg_sync.password, rate_sync.api_key, lan_server.psk, the SMTP password inside the smtp_config JSON, and users.national_id plus monthly_take_home_minor - plus copies in the setting_updated delta ledger and in every .db and .backup.db snapshot.

| Option | Pros | Cons |
|---|---|---|
| **A. Leave it unset** | No work; matches every shipped configuration today | Every supposedly encrypted credential and both PII columns stay derivable from the repository. The status quo is the exposure |
| **B. Set it deployment-wide now** | One environment variable; /health proves it took | **Bricks 7 locations**, and two of the five credential families have no product setter to restore them |
| **C. Per-install key + a rewrap migration** | Closes the exposure with no operator action | **Not possible today**: the pinned test proves a rewrap cannot tell which branch wrote a row, so a half-finished rewrap is unrecoverable |
| **D. Per-install generated key in the OS keychain, branch-tolerant reader, re-encrypt on write, key export/import** | Closes the exposure on every install; the five setters already re-encrypt on save; finally makes the keychain entry the key the README claims it is | Breaks whole-file .db credential portability; .ozpkg PII needs an export/import lane or an explicit exclusion |

**What would change the answer:** whether PII must survive a cross-machine .ozpkg import (users is one of the package's table groups); whether whole-file .db credential portability is a requirement or an accident; and what any live cloud instance reports on /health.

**Recommendation: D.** It is the only option that closes the exposure without a credential re-entry campaign. **The precondition is the whole cost:** make the reader branch-tolerant - try the master derivation, then the legacy one - *before* any key is generated, or the first install to receive a key bricks itself exactly as option B does. Per-install keys are safe for the supported sync and export lanes, because all five credential keys sit on SECRET_KEY_DENY_LIST and never cross a machine boundary that way.

**ANSWERED 2026-09-30 — option D is IMPLEMENTED, and the precondition was met BEFORE any key was generated, which the recommendation called the whole cost.** `crates/kasirmu-security/src/install_key.rs` holds the per-install key with the full lifecycle — generate, park, promote, retire — plus `begin_install_key_rotation`, `retire_previous_install_key` and `resume_install_key_rotation` (the resumable half was added 2026-09-30, because refusing to *begin* a rotation while a key was parked left an interrupted operator with no way forward). Re-encrypt-on-write is the opt-in `kasir rekey` sweep (`crates/kasirmu-cli/src/commands/rekey.rs`; the module's own doc-comment still spells the command `oz rekey`, and its user-facing strings already say `kasir rekey`), which walks all eight install-key-derived families across three row shapes inside one transaction and verifies before it retires the parked key. **The branch-tolerant reader landed FIRST**, which is why option B's bricking failure mode never occurred.

**Correction to the D1 prose as written.** The cell above named "the six getters that use it" as "the authoritative fail-closed credential set" and framed the fail-closed story around `decrypt_or_fail_closed` alone. That was incomplete at HEAD. The five portable-family typed getters (`get_sync_api_key`, `get_sync_terminal_secret`, `get_pg_sync_password`, `get_rate_sync_api_key`, `get_lan_server_psk`) DO use `decrypt_or_fail_closed` and ARE the authoritative fail-closed set for those five families — the decisions companion's earlier "five `unwrap_or(v)` fallback sites" wording misnamed them as the open problem when they are the implemented gate. But the fail-closed surface is wider than those five: the `local_api.secret` family uses its own family-specific gate (`decrypt_local_api_secret_or_legacy`) because its legacy plaintext is base64-shaped and would brick every existing install under the shared helper's shape gate; and the two JSON-blob families (`smtp_config.password`, `cloud_export_config`'s two credential fields) use branch-tolerant decryptors with format-gated legacy passthrough (`decrypt_smtp_at_rest`, `decrypt_cloud_export_secret`) for the same reason. All of those are fail-closed on the decrypt side. The one credential read that still does NOT fail closed is the machine-bound `license.api_key` path in `crates/kasirmu-bridge/src/license.rs` (the `sealed_api_key` helper and its three cousins on the renew/status/pause/resume lanes), which uses `decrypt_api_key(...).unwrap_or_else(|e| { warn; value.clone() })` — the pre-upgrade plaintext passthrough — bounded by the fact that a value that is not ciphertext-shaped passes through unchanged, so the hazard is a ciphertext-shaped value the current machine key cannot open (a row written by another install or a rotated key), not a tampered one.

**Setter inventory corrected.** The cell above implied two of the five portable families had "no product setter" (`set_rate_sync_api_key`, `set_lan_server_psk`). At HEAD both typed setters exist (`platform/core/src/settings/typed.rs:592`, `:684`, re-exported through `kasirmu-core/src/settings.rs:570`), and `kasirmu-core/tests/integration/credential_storage_form.rs:268` and `:683` cite them as existing. What is true is narrower and worth stating precisely: `lan_server.psk` has no **UI** setter because the settings UI gate refuses the whole `lan_server.*` namespace (`crates/kasirmu-bridge/src/settings_tests.rs:740-742`), so an operator cannot set it through the product — only a direct database write can. `set_rate_sync_api_key` is likewise absent from the UI settings surfaces I can find (`run_set_setting` rejects the `rate_sync.*` keys it guards), so the operator re-entry path for that family is also indirect. That is the real "two families the operator cannot re-enter through the product" claim, and it is different from "no setter exists." Checklist **C1 is ticked** with all six slices and the follow-up naming their commits. **No new owner input was required — the answer was already carried out.**

---

## D2 - Has any PostgreSQL deployment run the RLS cutover, and what should happen now?

**Deciding facts.** The shipped PostgreSQL profile connects as a **superuser**, which bypasses row-level security even with FORCE enabled - a fact the repository's own test asserts. docker-compose.pg.yml derives DATABASE_URL from the same variable it sets POSTGRES_USER to, and in the official postgres image that user is the superuser and database owner. Northflank's DATABASE_URL is operator-supplied with no default. **So there is no shipped configuration in which running the cutover alone produces enforcement** - against that profile it is theatre.

The script itself is better than the review first described: 206 lines, it creates oz_app, grants on 30 tables (not 19), creates **two** BYPASSRLS roles - one for pre-tenant Stripe/Square webhook resolution, one for the email sender, terminal-credential verification and the hourly prune - forces only the 22-table list, is idempotent, and ships a rollback recipe. Its own comments disagree with each other about the table count (22 in the array, 'all 19 tables', 'expect 21 rows', and 'the 15 tenant tables' in the runbook).

What breaks if FORCE lands while still connecting as owner depends entirely on the role: a **superuser owner** sees nothing change at all; a **non-superuser owner** sees RLS-covered tables return zero rows and reject writes - though settings lookups survive (settings is not in the FORCE list), migrations are DDL and unaffected, the licence server runs its own SQLite, /status reads 0 by design, and the three pre-tenant consumers survive only if the code actually switches role (it does query pg_auth_members for membership, which is consistent with that pattern but is not proof). The operator detail that makes it survivable is documented: point DATABASE_URL at oz_app **and** set OZ_APPLY_SCHEMA=0, or startup re-applies the schema and dies on a permission error.

CI proves the **mechanism** only: a test runs the real script verbatim against a throwaway database and shows FORCE blocking a dedicated non-superuser owner - against roles the test invents, not against any shipped configuration. No test asserts the application role is not the owner at runtime.

| Option | Pros | Cons |
|---|---|---|
| **A. Run the cutover now** | One script; proven by a CI test that runs it verbatim | Does **nothing** if the app is the superuser, which is the compose default. Without the role switch it is theatre |
| **B. Ship cutover + role switch as one release, FORCE as a follow-up** | Matches the runbook's own sequencing; each step verifiable | Two deploys, and the window between them is today's state |
| **C. Leave as-is, compensate with query review** | No deploy risk | 49 tenant tables and 74 desktop / 94 mobile ungated IPC commands - review does not scale to a fail-closed guarantee |
| **D. Add a boot-time assertion** | Cheap; turns silent inertness into a visible fact | Detection only |

**What would change the answer:** the actual live connection role - one query answers it - and whether every pre-tenant path performs its role switch.

**Recommendation: B with D folded in.** Ship the cutover and the oz_app switch together, keep FORCE as the follow-up the runbook already prescribes, and add a boot-time rolsuper / relforcerowsecurity assertion in the same release so the next operator learns the state from the system rather than from a document. Do **not** run A alone.

**ANSWERED 2026-09-30 — B with D folded in is IMPLEMENTED.** The cutover ships as `scripts/rls-cutover.sql`; the app runs as the restricted post-cutover role (`apps/cloud-server/src/config.rs:54` documents `oz_app`, and `db.rs:161`/`:316` explain that the post-cutover role has DML grants only, so re-running the DDL fails — which is the `OZ_APPLY_SCHEMA=0` operator detail this ask flagged). **The boot assertion is live, not merely written:** `apps/cloud-server/src/main.rs:367` calls `report_rls_posture(pg_pool)`, built on `db::RlsPosture::from_facts`, which reads `pg_roles.rolsuper` for the current user and counts protected tables with `relforcerowsecurity` (`db.rs:565-571`). It is logged **and** surfaced on `/health` (`main.rs:565`, `:596`), so the next operator learns the state from the system rather than from a document — the stated purpose of folding D in. `db_rls_tests.rs` exercises the verdict ids against `oz_app`. **What this does not claim:** FORCE remains the documented follow-up, exactly as option B sequenced it; this bullet records that the assertion and the role switch landed, not that FORCE is on.

---

## D3 - Architecture rule versus tier order

**Deciding facts.** The checker's RULES table is a closed dict of six ids with no expiry field, and an unknown rule id is rejected outright - so a new rule is a **code change**, not a data change. Every baseline entry must carry a non-empty expiry; there is no 'permanent' spelling. Cargo-rule findings are **package-granular**, keyed on the manifest path, so the seven type-only pub use shims and the one behavioural edge cannot be separated by a rule - they live in the same Cargo.toml. Expiry is evaluated as today > expiry, so the eight entries fail on **2026-11-07**, and three lanes run the checker: pre-push Tier 0, check.sh, and dev-ci static-gates.

Of the eight grandfathered edges, seven are one-line re-exports and one is real: core's db/settings.rs delegates eleven deprecated methods to the currency module's repository. Production already constructs that repository directly in the bridge, the API and both shells, so the wrappers' live callers are almost entirely one integration test.

| Option | Pros | Cons |
|---|---|---|
| **A. Re-tier: named rule for the 7, dated rule for currency** | Names the pattern honestly; the seven stop pretending to be debt on a deadline | Not data-only (new rule id, a schema change for non-expiring entries), and cannot by itself separate the seven from the currency edge. It also makes the exception permanent, which is what a baseline exists to prevent |
| **B. Move the model types into foundation and delete the shims** | The only option that **removes** the edges, and it is what the rule's own hint prescribes | Workspace-wide compile churn; must not drag behaviour down with the types; hard to reverse |
| **C. Close the currency edge at the call sites** | Cheap, real, and removes the only edge with runtime consequence; production already bypasses the wrappers | Leaves the seven, still expiring |
| **D. Freeze: bump the expiries** | None | Converts a deadline into a ritual, and the incentive is to bump again |

**What would change the answer:** if any of the seven shims carried logic, each would need its own closure; if the checker gained per-file cargo matching, option A would stand alone.

**Recommendation: C plus a named rule for the seven, before 2026-11-07; B after.** Do the cheap real fix now (delete the delegation, repoint the residual callers, drop the dependency line), and add one named non-expiring rule so the remaining edges are an accepted pattern rather than debt that expires again. Then, on your own schedule, move the types into foundation, delete the eleven shims, and delete both the rule and its entries. Do not do D.

**ANSWERED 2026-09-30 — the recommendation is not merely implemented, it is BEATEN, and ADR-61 records how.** The recommendation sequenced C now, a named rule for the seven, and B "on your own schedule". What actually landed is **all three**: the currency edge was closed at the call sites (C, tracked as C26); the named rule exists as **`core-type-shim`** in the checker's `RULES` dict, whose hint reads *"Re-export-only edge (C26/D3): kasirmu-core re-exports modules-*/ types and mentions nothing else. Move the shared types to foundation, then delete the Cargo edge"* (A's first half); and **all seven type shims were removed as well (B)** — `docs/decisions/2026-09-28-adr61-architecture-boundary-rule-tiers.md` states all eight edges are closed and the baseline emptied.

**Re-measured 2026-09-30, and the deadline this decision was racing is moot:** `scripts/architecture-boundaries-baseline.json` is now `{"entries": []}`, and `python scripts/verify-architecture-boundaries.py` reports **0 tracked transitional findings, 0 new/expired blocking findings, 0 stale baseline entries, 0 baseline entries** (population: 40 crates, 585 dependency edges, 1107 files below the application layer, 1070 app-layer `.rs` files). So **the 2026-11-07 expiry has nothing left to expire.** One detail worth keeping, because it is the part a future maintainer would get wrong: the types moved **UP into `platform-core`**, not down into `foundation`, because the foundation route would have produced a dependency cycle — and `kasirmu-core` still names `modules-currency`, but only under `[dev-dependencies]`, which the checker ignores by design.

---

## D4 - Is qris-core meant to be publishable?

**Deciding facts.** qris-core is a genuine, self-contained EMVCo library - TLV parse and render, CRC-16/CCITT, NMID split, a hundred-plus MCC codes, amount and tip maths, static-to-dynamic conversion, optional decode and render, with its own integration test and example. It is the only workspace member with publish enabled, it declares MIT OR Apache-2.0, its repository URL is a placeholder organisation, and the two licence files its README links **do not exist**. It has **zero dependents**, and it is absent from deny.toml's licence clarifications while MIT and Apache-2.0 are already allowlisted - so the one checker that exists passes.

Nothing duplicates it, and nothing needs it: the live QRIS path is entirely Midtrans-mediated (a REST client POSTs a charge and receives a QR string, which the UI renders), **nothing in the repository generates a QRIS payload locally**, the static-QR rail is a stored string never parsed by Rust, and there is no receipt QR. The only plan that wants it is a research doc proposing a notification listener.

| Option | Pros | Cons |
|---|---|---|
| **A. Make it proprietary** | One line plus a clarify entry; removes an irreversible risk; keeps the code for the planned listener | The MIT metadata and README badges stay lies until also fixed |
| **B. Genuinely open-source it** | It is the only genuinely reusable artefact here, and it is complete | CLA, support and trademark burden on a proprietary product; the root LICENSE forbids distribution; the org is a placeholder; nothing has ever needed it |
| **C. Extract to a separate public repo** | Clean separation | No consumer justifies the CI cost; adds a network dependency to a workspace that has none |
| **D. Delete it** | Removes the hazard and 18 files | Destroys a working implementation the QRIS notification-listener plan explicitly wants |

**Recommendation: A.** Zero consumers and zero offline role today means the permissive metadata can only leak proprietary code, while the code itself is worth keeping for the listener plan. Fix the manifest, add the deny.toml clarification, and correct the README badges and licence lines so the repository stops contradicting itself.

**ANSWERED 2026-09-30 — option A is IMPLEMENTED, all three parts.** `publish = false` landed in commit `ae68e8dde` ("chore(cargo): prevent accidental publishing of internal crates") as a **workspace-root default** (`Cargo.toml:42`), which `crates/qris-core/Cargo.toml:7` inherits through `publish.workspace = true` — so the manifest half is closed by inheritance rather than by a per-crate line, which is why a reader grepping the crate's own manifest for `publish = false` would not find it. The README half is closed too: `crates/qris-core/README.md` carries the Proprietary badge (`:3`) and a licence section reading *"Proprietary and Confidential … this crate is not published and is not open source"* (`:89-92`), so the MIT metadata that used to contradict the root LICENSE is gone. **The irreversible risk this decision was about is therefore already removed** — the repository no longer contradicts itself, and the code is kept for the notification-listener plan as option A intended.

---

## D5 - Is in-app restore a product feature, or an ops procedure?

**Deciding facts.** Restore is fundamentally a process-must-be-down operation. The CLI can do it because it owns the process and takes the connection by value; it checkpoints WAL, deletes the sidecars, then copies over the live file. In the running app the connection is an Arc<Mutex<Connection>> cloned into every daemon, and daemons are **detached** - nothing joins them and there is no handle registry, so nothing can stop them individually. close_store and close_all cannot force a close either. There is **no restart primitive** anywhere in either shell; the only exit is a hard process exit, and the ordered shutdown path runs solely at process death.

Meanwhile the tablet is where the operator is: on Android the default backup lives in app-private storage with no way for a non-technical operator to reach it, and the tablet has no shell. check_integrity exists, is tested, and has **zero production callers**. The single backup slot is deleted before it is copied, so a failed restore has already destroyed the snapshot. And the updater writes last_backup_path without ever reading it.

| Option | Pros | Cons |
|---|---|---|
| **A. Gated in-app restore** | Closes the only real support ticket; the shutdown path already orders things correctly | Needs a restart primitive that does not exist; needs an integrity check or it can brick the install; the delete-then-copy slot is unsafe in-process |
| **B. CLI-only plus a runbook** | Zero code risk, already works | Unreachable for the Android tablet - the one device the operator actually holds |
| **C. Safe-mode restore on boot** | Sidesteps every concurrency problem (no daemons, no WAL contention, no UI state) and reuses the CLI sequence verbatim; matches the fact that restore is pre-boot by nature | A new boot path to test; still needs the integrity check and a slot that survives one failed attempt |
| **D. Automatic restore when an update fails** | None today | The code cannot even find its own backup, and auto-replacing a database converts a recoverable bug into data loss |

**Recommendation: C, with A's gating.** A safe-mode boot flag is the only option that respects the real constraint - a shared connection that twelve daemons hold and cannot be joined - while still giving a tablet operator a path. Gate it on DATA_EXPORT, run check_integrity on the candidate **before** any copy, require typed confirmation, and make the new backup write to a temporary name so a failure cannot destroy the previous one. Keep the CLI as the documented fallback and do not ship D.

**ANSWERED 2026-09-30 — option C is IMPLEMENTED, in BOTH shells.** The split is exactly the one the recommendation describes. The bridge **never performs a restore**: `crates/kasirmu-bridge/src/data/restore.rs` writes `<db>.restore-request.json` beside the live database (`RESTORE_REQUEST_SUFFIX`, and its module doc says so in its first line), and the **boot path consumes it before the database opens** — `apps/desktop-tauri/src/recovery.rs:89` and `apps/mobile-tauri/src/recovery.rs:94` are each documented as *"Consume `<db_path>.restore-request.json` if one is pending."* That is the whole point of C: it sidesteps the shared `Arc<Mutex<Connection>>` that twelve detached daemons hold and cannot be joined, by making restore pre-boot by nature. The CLI remains the documented fallback as required, and **option D (automatic restore) was not shipped.** The Android half is the one that mattered — the tablet operator has no shell, which is why B alone was refused.

---

## D6 - Is LAN KDS a product feature or an experiment?

**Deciding facts.** The in-app KDS board is real and reachable: its routes are registered behind the kitchen-display feature on both shells, and it gets its data over ordinary IPC with an event-driven refresh. But a **separate** KDS device gets nothing: there is no cloud-sync arm for KDS and no local-API route, so LAN is the only designed cross-device path - and the LAN crate is a dependency of the **desktop only**, so the tablet can neither serve nor consume it. LAN KDS has no client in either shipped shell.

Worse, the forwarder starts **unconditionally** at boot on every desktop install, binding loopback by default and refusing 0.0.0.0 without a pre-shared key - but the setting that would set that key has **zero production callers** and no UI writes it, so the PSK is settable only by a direct database write. The responder's static key is derived deterministically from the PSK, so it is one key per store with no per-device keys, and the only deactivation is presence marking rather than key revocation: a lost tablet cannot be cut off apart from rotating the key for everyone. Discovery ships an empty device list, and while the schema already carries pairing token columns, no pairing flow exists.

| Option | Pros | Cons |
|---|---|---|
| **A. Finish it** | The only working cross-device path; transport, discovery and the board already exist | Needs a settings UI, PSK generation and provisioning, per-device keys, a pairing flow, and a tablet client that does not exist - four features, not one |
| **B. Retire it from the shipped path** | No shipped path breaks (no KDS sync arm, no client); the in-app board survives on IPC; removes a default-running, unconfigurable listener with a store-wide derived key | Forecloses the offline kitchen scenario that cloud sync cannot serve |
| **C. Keep it undocumented and self-managed** | None | It already runs by default on every install, so 'self-managed' means an unconfigured listener with no operator control |
| **D. Replace with cloud or local API** | Reuses audited auth | Neither has a KDS route today - this is option A with a different transport plus two new arms |

**What would change the answer:** whether a tablet KDS client is genuinely planned, and whether a real multi-tablet restaurant deployment exists.

**Recommendation: B.** Retire the crate from the shipped path with a one-line workspace exclude so the removal is reversible, keep the in-app KDS board (it works today and is the only KDS that has ever had a client), and record the offline-kitchen scenario as an explicit non-goal rather than an unfinished feature.

**ANSWERED 2026-09-30 — the recommendation is REVERSED. The surface is KEPT, not retired: `kasirmu-lan` is ruled a KEEP-and-label surface under D13's class rule, and C29 unblocks on that ruling.**

**Why it is reversed — this corrects the deciding facts rather than changing a mind.** Option B rested on *"LAN KDS has no client in either shell."* That sentence is true about **clients** and silent about the **server**, and the server is running. Measured on the tree: `apps/desktop-tauri/src/lib.rs:948-979` constructs `LanEventForwarder`, calls `platform_startup::spawn_daemon("LAN event forwarder", forwarder.run())` **unconditionally at boot**, and subscribes three event-bus handlers (`sale.completed`, `order.course_fired`, `kds.sync`). So the crate is neither inert nor redundant: nothing else in the tree performs LAN event transport, and this one executes on every desktop install.

**D13's class rule decides it, and D13 is the later ruling.** *"redundant-and-inert is DELETED; unwired-but-implemented is KEPT and labelled honestly."* `kasirmu-lan` is **unwired-but-implemented** — the KEEP half of that rule by definition. D13's own list of KEEP surfaces does not name it, but D13 was answering a different question (the *inert* surfaces); the class rule it established covers this one.

**The asymmetry is what actually settles it.** Keeping costs one doc line and is fully reversible. Retiring destroys 4,115 lines of hardened, audited work — the Noise_XXpsk3 transport, the DC-1 constant-time PSK compare, the DC-2 bounded replay buffers, the device-keyed replay validated against a real tablet — plus the boot wiring, the three handler subscriptions and the live test harness. A decision reversible on one side and destructive on the other belongs on **product** grounds, not on a cleanup list.

**A second, independent defect in the recommendation: its mechanism does not work.** Option B proposed "a one-line workspace exclude so the removal is reversible". `crates/kasirmu-lan/Cargo.toml:3-11` inherits `version`, `edition`, `rust-version`, `license`, `publish` and `[lints]` as `workspace = true`, so excluding the crate while leaving the directory in place fails with an inheriting-from-workspace-root error. This is the same defect already proven for `kasirmu-media` in a scratch workspace and recorded on C29 — the remedy is not a one-liner, and the "reversible" half was never available as described.

**What this ruling does NOT decide.** It does not declare LAN KDS a shipped feature. Nothing consumes it, the PSK has no production writer and no UI, and the discovery payload ships an empty device list — those facts stand. **Retiring remains legitimate if the product direction is dropped**, but that call must be made on product grounds ("we are not doing LAN KDS"), not because an audit list labelled the surface inert. If it is made, the removal is the multi-site job C29 prices, not a workspace exclude.

**Consequence:** C29 is unblocked and ticked, and the crate doc now carries the honest wiring status so the next reader is not misled the way this ledger was.

---

## D7 - How much plugin trust is acceptable?

**Deciding facts.** Plugins load unsigned and unhashed from a user-writable directory, and a file watcher swaps the live manager on any change with no verification, so any process running as the same user gets in-process execution within about a second. Permissions are self-declared by the plugin with no operator grant step; three capability flags are parsed and never read; the driver capability is inert. The IPC surface for plugins is **empty**, so nothing shipped reaches them - but the one runtime use is real: a discount applied inside checkout, on a path that does **not** require the SALES_DISCOUNT permission the manual path requires, alongside an unbounded tax rate that a rule can use to zero or negate tax.

The Lua sandbox itself holds: no escape was demonstrated, globals are nilled, memory is capped, and the host exposes no filesystem, socket or process primitive. The only extension point anyone needs is a pure cart-to-discount function and a bounded tax rate - neither needs network, filesystem or driver access, which is why three of the capability flags are not merely unimplemented but unnecessary.

Note two corrections to the review's framing: **no ADR states a plugin story** (the plugin system is asserted as delivered in the roadmap and as Stable in the extending guide), and the marketplace feature is **tier add-ons bought through the payment provider, not a third-party plugin channel** - so retiring the plugin host would not foreclose it.

| Option | Pros | Cons |
|---|---|---|
| **A. Remove the host; make Lua rules first-party** | Best security: the unsigned drop-in path ceases to exist | Contradicts the roadmap's delivered claim and the guide's Stable surface |
| **B. Keep in-process with a signed/checksummed manifest, an operator grant, and a gated watcher** | Closes the actual defect (unverified load and silent swap) without re-proving a sandbox that already holds; keeps the extension story alive | Needs a manifest hash, a grant store, watcher refusal, and the dead flags deleted |
| **C. Move plugins out of process** | Strongest containment | Inserts a supervised process and an IPC contract into the **synchronous checkout path**; the benefit is marginal because the Lua VM never touches the store |
| **D. Label developer-only and delete the dead flags** | Removes false comfort at near-zero cost | No security gain on its own |

**Recommendation: B, with D folded in.** The sandbox holds and the only real use is a pure function, so the defect is unverified loading and silent hot-swapping, not in-process execution. **Smallest reversible first step:** checksum the plugin directory at load and refuse the hot-swap when verification fails, keeping the previous set running with a visible error. Land the two live money bugs in the same pass - SALES_DISCOUNT on the plugin discount path, and a bounded tax rate - because they cost less than any trust redesign and are wrong today.

**ANSWERED 2026-09-30 — option B is IMPLEMENTED, and the gate is wired rather than merely available.** `crates/kasirmu-plugin/src/` now holds the four pieces the recommendation named: **`signature.rs`** (RSA PKCS#1 v1.5 over SHA-256, exposing `verify_plugin_signature` and `verify_plugin`), **`manifest.rs`**, **`package.rs`**, and **`grants.rs`** — the operator grant store (`GRANTS_FILE_NAME` = `plugin-grants.json`), schema-versioned so that a dropped field cannot be read as "nothing granted", which would be a fail-open.

**The refusal path is real:** `manager.rs:215` verifies each plugin's directory, id, version, declared permissions and scripts before loading, and on any failure returns `PluginError::Signature("plugin signature verification failed — refused. {detail}")` — i.e. the hot-swap is refused rather than the plugin being loaded unverified. **`grants.rs` is honest about its own limit, and that is worth preserving:** it records that `plugin-grants.json` sits inside the plugins directory, so anyone able to add a plugin can add a grant for it — *"what this buys is that a plugin whose grant was never recorded cannot run at all"*, and tamper **resistance** is a separate property needing a store the plugin author cannot write.

---

## D8 - Which deployment shape ships?

**Deciding facts.** Production is **unified and only unified**: the deploy job posts the commit to Northflank, which builds the unified image running Caddy, the licence server and the cloud server in one container. The release workflow is desktop-only and builds no backend image. The two-service compose is the dev and self-managed path, and its documentation never mentions the unified image. The deploy skill states the shape as settled.

The routing gap is therefore live production breakage, and it is now measurable: a route-drift checker exists, is registered as a **required** gate, and **currently exits 1 on this tree**, reporting that the pairing namespace is not carved out to the licence server and that such a route answers 404 in production while its tests pass. The same checker has a structural blind spot - it derives prefixes from string literals in one Go file, so the Midtrans paths, which live in constants elsewhere, cannot ever be detected by it. The container also has two hand-maintained invariants left: the generic /api default owner, and the single shared data volume.

| Option | Pros | Cons |
|---|---|---|
| **A. Fix the routing and widen the checker** | Small; the required gate already exists and is wired; the pairing and Midtrans flows are dead in the only shipped shape today | The /api default and the shared volume remain hand-maintained |
| **B. Retire unified and ship the two-service compose** | Compose already fails closed on secrets and has a hardening override | Throws away the only CI-built, only-deployed artefact; re-plumbing the deploy is larger than the Caddyfile edit |
| **C. Keep both and document which is supported** | Cheapest | The docs already disagree, and that ambiguity is what produced the outage |
| **D. Unified only; delete the two-service path** | One shape, one truth | Deletes the self-managed path the compose and gateway example exist for |

**Recommendation: A.** Add the two missing carve-outs and make the checker read the Go path constants rather than one file's literals - then the required gate that is red today becomes the thing that keeps this fixed. Decide separately (this is a product question, not a code one) whether the self-managed VPS path stays supported; if it does, the docs must say which shape each path gets.

**ANSWERED 2026-09-30 — option A is IMPLEMENTED, and BOTH halves of it.** **Re-measured, not quoted:** `node scripts/check-unified-routes.mjs` now exits **0**, reporting *"unified-routes: OK — 7 licence-server route prefix(es), each resolving to :8080"* (`/api/v1/{admin,desktop,license,midtrans,paddle,pairing,web}/*`). So the pairing carve-out that this ask recorded as missing is in the tree. **The blind spot is closed as well**, which was the harder half: the checker no longer derives prefixes from one file's string literals — it reads **every** non-test `.go` in `apps/license-server`, builds a `routeConstants` map from `fooPath = "/api/…"` declarations wherever they live, and resolves each `se.Router.*` registration argument through it, refusing with exit 2 if any argument stays unresolved. That landed in `65f69112f` ("fix(unified): route licence-server pairing and midtrans endpoints to :8080"), and the file's own header now says *"route constants live in the file that owns the handler"*. **The single stale claim this bullet corrects: the table said a required gate was red on main — it is green.**

---

## D9 - Is the desktop store database single-tenant by construction, or should every terminal stamp a real tenant?

**Why this is here.** The tenant-stamping remediation (checklist C32) began as a mechanical item: eight RLS-covered tables never write `tenant_id`, so stamp a tenant at each insert. Three workers independently refused to do it and produced evidence instead, and the evidence says the item's premise is wrong on the desktop path. What looked like eight missing writes is one design claim plus one cloud-side assumption that does not hold.

**Deciding facts.**

1. **The design claim is written in the schema, in its own words.** `crates/kasirmu-core/migrations/20260907_add_location_tenant_id.sql:10-11` states that the default `'default'` *"preserves single-tenant store-DB semantics: a desktop store database is scoped to one tenant by construction."* This is not a comment about one table; it is the migration that added the column saying why the column's default is the honest value.
2. **The code enforces the same claim.** `crates/kasirmu-core/src/db/mod.rs:508-516` documents the desktop store database as single-tenant by construction, and `check_tenant_integrity` refuses to boot the application when a foreign-tenant row is present. A desktop install that stamped a real tenant on some rows and not others would therefore be a boot failure, not a partial improvement.
3. **The only tenant source in the system is a JWT claim, not a stored value.** `crates/kasirmu-api/src/auth.rs:58-70` (`ApiTokenClaims.tenant_id: Option<String>`) -> `crates/kasirmu-api/src/routes/products.rs:248` (`claims.tenant_id.as_deref().unwrap_or("default")`) -> the later `UPDATE products SET tenant_id = ?1` at `:306-309`. It is minted at `routes/tokens.rs:271` (an admin request body) or `:219` (from the registered `sync_terminals` row). Cost: zero queries. The **desktop** application never holds one - `SessionContext` has no `tenant_id` (`crates/kasirmu-core/src/session.rs:44-75`), `Store` has none (`db/mod.rs:204-252`), and `kasirmu-core` cannot depend on `kasirmu-api` to get one.
4. **Where the desktop path does stamp a real tenant, it works.** `crates/kasirmu-core/src/db/provisioning.rs:469` is fixable today because the same function, in the same transaction, already stamps `args.tenant_id` into the peer `provisioning` row at `:492-501` - a caller-supplied value the code already trusts for this fact. So the split is not "tenant stamping is impossible"; it is "tenant stamping is possible exactly where a value is genuinely supplied, and dishonest everywhere else."
5. **And the compensating evidence - a comment that asserts a mechanism which does not exist.** `crates/kasirmu-bridge/src/locations.rs:277` is documented as resolving *"for the session's tenant (ADR #7)"*, while its actual tenant read at `:230` is the literal `"default"`. That is the defect class this whole review is about: code, comment and tests agreeing with each other while all of them describe something the program does not do.
6. **Meanwhile the cloud reads as if per-tenant rows exist.** `apps/cloud-server/src/quota_detector.rs:336` runs `SELECT COUNT(*) FROM locations WHERE tenant_id = $1` to enforce the per-plan location quota, and `apps/cloud-server/src/email_pg/popularity.rs:230-236` builds the popularity roll-up with the same predicate. Against rows that carry `'default'`, the first scores a paying tenant **zero locations** and the second reports **no data** forever. Both are wrong answers to a paying customer, not merely missing rows.

7. **And the cloud is reading a table that never arrives.** `locations`, `edc_terminals`, `product_activity`, `product_variants`, `bundle_items`, `product_taxes` and `product_bundles` appear in **neither** the sync action vocabulary (`platform/sync/src/queue.rs:450-457` - complete_sale, finalize_sale, void_sale, refund_sale, product.created, settings.update, settings.change) **nor** the PostgreSQL copy surface (`apps/cloud-server/src/bin/migrate_sqlite_to_pg/main.rs:72-89`). The detector also enumerates tenants from SQLite only (`apps/cloud-server/src/quota_detector.rs:234-239`, called at `:259`). So the `COUNT(*)` at `:336` is not counting mis-stamped rows - it is very likely counting a table that is empty in the database it reads, which makes the number structurally zero rather than merely wrong.
8. **The pattern for applying a tenant at ingest already exists - for the tables that do sync.** The PG push path stamps the tenant server-side from the authenticated sync request, not from the row: `apps/cloud-server/src/sync_store/pg.rs:39-45` and `:76-87` set the GUC and bind `&tenant_id` into every `offline_queue` row, and that tenant comes from the JWT claim at `apps/cloud-server/src/sync_api.rs:269` (`claims.tenant_id...unwrap_or("default")`). So option A is not a new mechanism; it is the mechanism already in production, applied to seven tables that were never added to it.

**The fork.** Everything above is consistent with two different worlds, and only you can say which one this product intends:

| Option | What it means | Pros | Cons |
|---|---|---|---|
| **A. Desktop is single-tenant by construction; the cloud applies the tenant at ingest** | The terminal keeps writing `'default'`; the row's owning tenant is attached where it is actually known - the sync registration / the server-side ingest - so PG rows are per-tenant even though the terminal DB is not | Matches the documented design and `check_tenant_integrity`; needs no tenant type threaded through `SessionContext`, `Store` or `LocationProfile`; puts the value where the `sync_terminals.tenant_id` already exists; fixes the quota detector and the roll-up at their source | Requires the ingest path to actually apply a tenant - which is unproven today, and is the open question a researcher is answering now (what `offline_queue.tenant_id` in `crates/kasirmu-core/src/db/offline.rs:278/:330` resolves from, and whether that value is a real tenant or another literal). If the outbox carries no real tenant either, this option needs work at the sync boundary, not a one-line change |
| **B. Every terminal stamps the real tenant** | Thread a tenant into `SessionContext` and the writers, and require the desktop install to know its tenant | One consistent rule everywhere; RLS on the terminal DB becomes real rather than nominal | Contradicts facts 1 and 2: it requires the desktop store DB to hold rows of more than one tenant, which `check_tenant_integrity` refuses to boot on. It also requires a tenant type on `LocationProfile`, `NewEdcTerminal` and the bridge callers, and a value that `kasirmu-core` has no way to obtain. Largest blast radius of the three, and it fixes a condition the design says cannot arise |
| **C. Retire the per-tenant reads instead** | Take `locations` (and the four writerless tables) out of `RLS_TABLES` and stop the cloud counting per tenant | Cheapest; honest about the current state | Gives up the isolation the cloud is already built on, and leaves a paying tenant's quota and popularity permanently uncomputable. This treats the symptom - a wrong number - as the defect |

**Recommendation: A, refined - and do not start B.** Facts 7 and 8 sharpen A into something cheaper than it first looked: the ingest pattern already exists in production (`sync_store/pg.rs` stamps `offline_queue` from the request's JWT claim), so A is not new machinery, it is adding seven tables to machinery that already runs. But facts 7 also says something a decision has to face before any code moves: those tables have **no sync action at all**, so the detector's number is very likely zero because the table is empty in the database it reads, not because the rows are mis-stamped. An investigation is running that answers the two versions of that question ((a) is the cloud's SQLite the operator's own store file or a cloud-local copy that never saw customer rows; (b) is the count therefore correct-by-accident on a self-hosted single-tenant cloud, or permanently zero). **The sequence that follows is: answer (a)/(b); if the cloud is genuinely multi-tenant and needs these numbers, add the sync actions and let the existing ingest stamp the tenant; if it is not, stop counting a table the cloud cannot see and say so in the plan's own terms.** What must NOT happen either way is stamping a tenant on the terminal - facts 1, 2, 3 and 6 rule it out, and `check_tenant_integrity` would refuse the next boot. The schema states the intent, the boot check enforces it, and the value genuinely does not exist on the terminal - so B would mean inventing a tenant on the desktop to satisfy a cloud query, which is the failure mode every worker this round refused to commit. A also has the right shape for the evidence: the tenant is already known at the registration boundary (`sync_terminals.tenant_id`), and it is the cloud that needs the number, not the terminal. **Confirm A against the pending researcher finding on the outbox tenant before scoping it** - if the outbox already carries a real tenant, A is a small ingest change; if it carries another literal, A is a small sync-boundary change. Either way A is smaller than B, and unlike B it does not require contradicting a documented invariant.

**ANSWERED 2026-09-30 — option A is the ruling in force, and its enforcement half is verifiable in the tree.** The design claim is enforced rather than asserted: `check_tenant_integrity` still runs at session boot (`crates/kasirmu-bridge/src/auth/session.rs:418`, documented at `:336` as re-running "on the single already-open tenant DB"), so a desktop install that stamped a real tenant on some rows would be a **boot failure** — which is what makes option B refused rather than merely discouraged. **The follow-on work is deferred BY DESIGN, not dropped:** D10's answer sequences the locations axis as *"A when the sync vocabulary is next touched"*, so the ingest-side change D9 names is waiting on that trigger rather than on an owner. **The gap this bullet closes is bookkeeping only:** D12's own answer already treats D9 as a ruling (*"D9 already rules the FK wall unreachable"*), so D9 was settled in practice while carrying no ANSWERED block — which is precisely how C35 and D8 also sat stale. **What must not happen either way remains exactly what D9 says: no tenant is stamped on the terminal.**

**What this does NOT decide.** `crates/kasirmu-core/src/db/edc_terminals.rs:193` (`create_edc_terminal`) has **zero production callers** - every reference is a test - so a tenant parameter there would be an unexercised shape, not a fix. Leave it, and decide separately whether a create-EDC command should exist at all. And `apps/desktop-tauri/src/state.rs:410` (`seed_primary_store`) seeds the fixed `id = 'default'` row during startup, before any session, licence read or claim is in scope: under option A that is correct as written and needs no change.

---

## D10 - The locations quota axis can never fire. Make it real, or stop advertising it?

**Why this is here.** C36 was dispatched to ask whether the cloud quota detector was counting rows it could not see. The answer is sharper than the question, and it is a product question wearing engineering clothes.

**Deciding facts.**

1. **The detector counts three axes, not seven.** `apps/cloud-server/src/quota_detector.rs` references only `locations`, `products` and `users` (plus `tenant_plans`/`tenant_subscription` for tier resolution). `edc_terminals`, `product_activity`, `product_variants`, `bundle_items`, `product_taxes` and `product_bundles` appear **zero** times - an earlier scoping note in this workstream named them wrongly, and that correction is recorded in the checklist.
2. **In the cloud deployment the SQLite detector is dead code; the `_pg` loop runs.** `db_path` is ignored whenever `DATABASE_URL` points at PostgreSQL (`apps/cloud-server/src/config.rs:32-34`), and the PG branch (`main.rs:350-406`) connects an in-memory SQLite that its own comment says production data never lands in (`:361-367`) and starts `start_quota_detector_loop_pg` (`:406`). `count_tenant_locations_pg` (`:330-341`) is therefore the live query.
3. **Nothing writes `locations` into PostgreSQL, by any route.** No production INSERT/UPDATE of that table exists anywhere - every literal hit is a test fixture (`quota_detector_tests.rs:36`, `sync_api_tests.rs:280`, `sync_store_tests.rs:161`, `kasirmu-api/src/pg_tests.rs:1685,1709`). The device writers all target SQLite (`kasirmu-core/src/db/locations.rs:178`, reached from `apps/desktop-tauri/src/commands/locations.rs:62`). The sync pipeline cannot carry it: the action vocabulary (`platform/sync/src/queue.rs:449-462`) has no location action, `sync_store/pg.rs` writes exactly one table (`offline_queue`), and `PG_INIT` seeds no locations row.
4. **So the axis is inert, permanently - not merely wrong.** `SELECT COUNT(*) FROM locations WHERE tenant_id = $1` returns **0 for every tenant forever**, and `SubscriptionTier::max_locations()` is `Some(1)` for Free/OneTime/Plus, `Some(2)` for Pro, `Some(5)` for Premium (`subscription.rs:151-157`). `0 >= 1` is false, so `CONDITION_LOCATIONS_OVER_QUOTA` **can never fire** - and it would stay inert even for an operator legitimately running forty stores, because the cloud cannot see them.
5. **The contrast that proves it is a finding and not a footnote.** `products` and `users` DO reach PostgreSQL - via the copier's `DEFAULT_TABLES` (`apps/cloud-server/src/bin/migrate_sqlite_to_pg/main.rs:72-89`) and via `kasirmu-api/src/pg.rs:868,1430`. Those two axes are live and meaningful. `locations` is the only counted axis with **no PG writer and no copy entry**.
6. **A correction to this workstream's own earlier words, for the record.** The checklist and journal said a paying tenant could be *denied* location quota. That was an inference, and it was wrong in the direction that matters: the detector is an **alerting** path (`QuotaDimensionKind::Locations`, `CONDITION_LOCATIONS_OVER_QUOTA`), not a blocking one. The real impact is milder and still real - an operator who exceeds their tier's location limit is never told, and the number the alert would report is structurally zero. The corrected wording is in the checklist.

| Option | What it means | Pros | Cons |
|---|---|---|---|
| **A. Make the axis real** | Give locations a route into PostgreSQL - a sync action for locations (or a location row pushed alongside the existing product/user copy) so the count has something to count | The entitlement the tiers already publish becomes true; the alert can fire; the fix is where the tenant is already known (the authenticated sync request), so no terminal-side tenant invention is needed | It is a **feature**, not a remediation: a new sync payload, a new PG write path, and a decision about whether locations sync continuously or on change. Larger than everything else in this workstream's P0 set |
| **B. Stop advertising it** | Remove `Locations` from `QuotaDimensionKind`, drop `CONDITION_LOCATIONS_OVER_QUOTA`, and remove `max_locations` from the published tier table | Cheapest and honest: the product stops promising something it cannot measure | It silently changes what a paid tier means - `max_locations` is published (`subscription_tests.rs:1006` pins it) and presumably appears in customer-facing tier copy. It also deletes the alert rather than the defect, so if locations ever DO sync, nobody re-adds the guard |
| **C. Leave it and document it** | Keep the query and the entitlement, add a comment and a pinning test recording that the axis is inert | Zero risk; the finding is durable and the next reader is warned | Ships a tier limit that is provably unenforceable, which is the same class of defect as the stale doc comments this review is full of |

**Recommendation: C now, A when the sync vocabulary is next touched, B only if the entitlement is being retired anyway.** The pin (option C) costs one comment and one test and is already dispatched - it is strictly better than the status quo and blocks nothing. The real choice between A and B is commercial, not technical: **if `max_locations` is a sold term, A is owed to the customer; if it is aspirational, B is owed to the truth.** What should not persist either way is a published limit whose enforcement number is a constant zero. I am not guessing this one - it touches pricing copy, which I cannot see from the code.

**ANSWERED 2026-09-29: the recommendation is taken, and it settles the A-vs-B half.**
`max_locations` **stays published**, so it is treated as a term the product owes rather
than an aspiration to withdraw: **B is declined.** The sequencing is **C now** (the
inert-axis pin, already dispatched) and **A when the sync vocabulary is next touched** -
locations gains a route into PostgreSQL at that point so the count has something to
count and the over-quota alert can actually fire. Until A lands, the honest statement
remains that the axis is inert by construction and the alert cannot fire; C's comment
and pinning test are what keep that readable. **No further owner input is needed on
D10.**

---

## D11 - Should `allow_negative_stock` survive? The missing CHECK is not the missing backstop.

**Why this is here.** C10b was briefed to add `CHECK (qty >= 0)` to `stock_summary` as the backstop the review said was missing. The worker implemented it EXACTLY as briefed - quarantine, rebuild the table carrying the constraint, recreate the index, register the migration - and two EXISTING, PASSING tests failed:

```
db::products::tests::negative_stock_event_fires_when_allow_negative_enabled (products_tests.rs:2187)
  deduction should succeed with allow_negative_stock=true:
  Err(InsufficientStockAtLocation { sku: "FOOD-001", requested_delta: -15, available_qty: 12 })
db::inventory::tests::deactivate_inventory_location_with_negative_stock_errors (inventory_tests.rs:250)
  SqliteFailure(ConstraintViolation, extended_code: 275, Some("CHECK constraint failed: qty >= 0"))
```

**Deciding facts.** `allow_negative_stock` is a first-class, reachable, documented feature, not dead code:

1. `db/products/adjust.rs:208-225` writes `new_qty` **below zero deliberately** when the binding allows it - the branch exists specifically to store a negative.
2. The CHECK reaches that exact upsert (`adjust.rs:251`), and the surrounding handler (`:258-267`) converts the resulting `ConstraintViolation` into `InsufficientStockAtLocation` - so the constraint **silently re-enables the very guard the flag exists to opt out of**.
3. `db/sales_lifecycle.rs:279-303` and `products_stock_adjust/batch.rs:78-88` both read the same flag to permit the sale.
4. The UI ships it: `LocationPicker.tsx:429` renders a "negative stock allowed" badge, and `StockShortfallDialog.tsx` lets a cashier override per transaction.
5. **ADR #17 specifies it** (`docs/decisions/2026-07-18-multi-location-inventory.md:466-467`): the flag "lets this location go below zero when stock is insufficient... the backend MUST emit a warning event (`stock.negative`). The inventory dashboard MUST show a 'stock below zero' badge... This prevents the flag from silently turning inventory into a suggestion system."

So the review was right about the dead code and **wrong about the fix**. An unconditional `qty >= 0` is not the constraint this codebase was written against. The correct invariant is conditional - *quantity may be negative only for a binding that opted in* - and SQLite cannot express that as a table CHECK, because the flag lives in `workspace_inventory_locations`, a different table keyed by `instance_id` + `location_id`.

**And the backfill half is moot under the stated constraint.** A blanket `qty = 0` would have been wrong anyway (a negative row is often a legitimate oversell, which is the entire point of the flag), and the worker preserved every negative row in a `stock_summary_negative_quarantine` table before zeroing - nothing invented, nothing lost. But quarantining repairs *existing* rows while still refusing all *future* legitimate oversells. The conflict is with the constraint, not with the backfill.

| Option | What it means | Pros | Cons |
|---|---|---|---|
| **A. Keep the feature; enforce conditionally** | A trigger refuses a negative quantity only when the binding has NOT opted in: `WHEN NEW.qty < 0 AND NOT EXISTS (a binding with allow_negative_stock = 1)`. Plus fix the two dead comments at `adjust.rs:31` and `:144` that claim a Layer 2 guard which does not exist | Honours ADR #17 and the shipped UI; puts a real backstop where the review asked for one; makes the schema honest without reversing a product decision; and both directions are testable - the existing two tests must still pass AND a new test must show a non-opted-in binding refused | Needs a `TRIGGER_MAP` entry in `scripts/generate-pg-migration.py` (a hand-written plpgsql port, per its own header at `:28-30` and `:131`), so it is a migration-surface change with a PG twin to maintain; larger than the original C10b |
| **B. Retire the feature** | Then `CHECK (qty >= 0)` is correct as briefed - but retiring means removing `allow_negative_stock` from the UI (badge and override dialog), from the Rust guard, from `sales_lifecycle`, and superseding ADR #17 | The simplest schema, and the strongest invariant: negatives become impossible rather than conditional | It deletes a shipped, documented, cashier-facing capability to satisfy a constraint. **This is a commercial decision, not an engineering one**, and the worker's prepared migration is the right artifact for it if it is ever taken |
| **C. Leave the schema alone and only fix the comments** | Change `adjust.rs:31`/`:144` to stop claiming a Layer 2 that does not exist | Cheapest; removes the actual documentation defect the review found | Ships no backstop at all, so a future writer that bypasses the Rust guard can still write a negative - which is the class of hole this whole workstream has been closing elsewhere |

**Recommendation: A.** The review's finding - dead code claiming a guard exists - is real, but A fixes it without reversing a decision the ADR, the UI and three call sites all depend on. B is a legitimate product answer and I am **not** taking it unilaterally, because deleting a cashier-facing override to satisfy a schema is exactly the kind of call that should be the owner's. C is better than today but weaker than A for no meaningful saving, since A's extra cost is one `TRIGGER_MAP` entry and its PG twin.

**What this does NOT change.** The two failing tests are NOT stale and must not be weakened to make a constraint pass - they are the only tests pinning a shipped feature, and deleting them would have been the 'weaken a test to pass' failure this workstream has otherwise avoided. The C12 variance report (bdaffa47) remains the right way to surface a rollup that disagrees with the ledger; a CHECK on a materialised rollup constrains the rollup, never the ledger.

**ANSWERED 2026-09-30 — option A is IMPLEMENTED on BOTH backends, and the migration the option priced exists.** The conditional guard is in the tree twice, once per engine. **SQLite** ships it as its own migration, `crates/kasirmu-core/migrations/20261012_stock_summary_qty_nonnegative.sql` (`SELECT RAISE(ABORT, 'negative stock requires allow_negative_stock on the location binding')` at `:71` and `:84`). **PostgreSQL** carries the equivalent plpgsql function `stock_summary_qty_nonnegative_fn()` with `BEFORE INSERT` and `BEFORE UPDATE` triggers on `stock_summary` (`20260813_init.pg.sql:3169-3193`).

**The condition is exactly the one the option specified, and it is the non-obvious part:** it raises only when the row is negative **AND** a binding exists for that location **AND** **no** binding for that location has `allow_negative_stock = 1`. So the shipped cashier-facing opt-out keeps working, ADR #17 is honoured, and a writer that bypasses the Rust guard can no longer write a negative for a location that never opted in — which is the backstop the review asked for. **Option B (retire the feature) was not taken, as recommended**, and option C (fix the comments only, ship no backstop) was not settled for.

---

## Corrections to the review that these analyses forced

1. **P0-7 (at-rest key) offered an option that would cause data loss.** The review suggested requiring OZ_MASTER_KEY at boot as an alternative. D1 shows that would brick five credential families and both PII columns with no migration, and that two of the five cannot be re-entered through the product. The review now leads with the precondition - a branch-tolerant reader - and recommends the per-install keychain key.
2. **P0-6 (tenant isolation) understated the blocker.** The review's sequence was right but incomplete: it did not say that the shipped PostgreSQL profile connects as a **superuser**, where FORCE is a no-op, nor that the operator must also disable schema re-application when switching roles. It also described the cutover as covering 19 tables; it covers **29** (34 before the four writerless tables and `user_location_access` were moved to `RLS_EXEMPT` - see C33/C33b) and creates two BYPASSRLS roles.
3. **Section 12.1 said nothing compares the route table to the proxy.** Something does now - a required checker - and it is failing on the current tree, which is a stronger and more actionable fact than the absence of a check. The checker's blind spot (it cannot see path constants) is the new finding.

Everything above was established read-only: no build, no test execution, no deploy, and no code change. Counts cited here are file and grep readings, not executed-case totals.

---

# Open asks - D12 to D14

Added 2026-09-29. **These are asks, not rulings** — each names one decision that is genuinely the owner's to make, and each currently blocks a named checklist item. They are recorded here rather than only in a report so the ask survives the session that raised it.

## D12 - C35: build the terminal-tenant parameterization, or drop it?

**Why this is here.** C35 schedules adding an explicit `tenant_id: &str` parameter to four catalog-child writers so a composite FK wall cannot fire, and its own text says the shape was *"decided by the D9 analysis and NOT to be re-litigated"*. **That citation is wrong, and D9 says the opposite.** D9's recommendation is *"A, refined - and do not start B"*, where option B is *"Thread a tenant into `SessionContext` and the writers"* — which is C35's shape verbatim. D9 then rules what must not happen: *"What must NOT happen either way is stamping a tenant on the terminal - facts 1, 2, 3 and 6 rule it out, and `check_tenant_integrity` would refuse the next boot. ... B would mean inventing a tenant on the desktop to satisfy a cloud query."*

**The price of getting this wrong is a non-booting app, not a style disagreement.** `check_tenant_integrity` (`crates/kasirmu-core/src/db/mod.rs:529-555`) returns `CoreError::Internal("foreign-tenant rows detected in desktop store database — refusing to start: ...")` and is called on the boot path in all three shells (`apps/desktop-tauri/src/state.rs:265`, `apps/mobile-tauri/src/state.rs:211`, `crates/kasirmu-bridge/src/auth/session.rs:418`). A precise caveat: that check scans only `products` and `users`, so stamping the four CHILDREN would not trip it directly — but their composite FKs are against `products(tenant_id, ...)`, so a child stamped while its parent stays `'default'` cannot satisfy its own FK. Either route is unsafe.

**The hazard C35 exists to prevent cannot fire today**, which C35's own evidence establishes: exactly one site changes a `products` row's tenant (`crates/kasirmu-api/src/routes/products.rs:312-315`) and it writes no child, and the four children appear in neither the sync vocabulary nor the PG copy surface.

| Option | What it means | Pros | Cons |
|---|---|---|---|
| **A. Close C35 as superseded** | D9 already rules the FK wall unreachable and names the ingest boundary as the remedy; record it and stop carrying a P1 | Zero risk; removes an item whose premise is satisfied by doing nothing; ends the mis-citation | If a future writer ever stamps a parent, the wall becomes reachable and the item would need re-opening |
| **B. Re-scope C35 to D9's ingest boundary** | Add the four children to the sync vocabulary and let the existing ingest stamp the tenant (`sync_store/pg.rs:39-45`, `:76-87`) | The only reading under which C35 is still real work; **no writer signature changes at all**; matches D9 | Different job from the one written, so the item needs rewriting rather than resuming |
| **C. Build it as written** | Thread a tenant into the terminal writers | None identified | **Refused by D9, and would make the app refuse to boot.** Not recommended under any reading |

**Recommendation: A or B, and not C.** I am not taking this unilaterally because it changes what a P1 item means — A retires it, B rewrites it. **One caveat, stated so this is not over-read:** D9's own text says *"Confirm A against the pending researcher finding on the outbox tenant before scoping it"*, and D9's (a)/(b) investigation was recorded as running. If that finding landed and changed the ruling, this ask should be re-checked against it.

**ANSWERED 2026-09-29: option A — C35 is closed as superseded by D9.** The caveat above
has since been resolved and it does not change the ruling, so it is not an open dependency
any more: the outbox carries the **sale's** tenant (`offline/enqueue.rs:247`, `:311`, `:365`,
`:402` all read `COALESCE(tenant_id, 'default') FROM sales`), and on the desktop the sale row
is `'default'` — i.e. another literal, which is D9's *second* branch, so the remedy is the
ingest boundary and C stays refused. **C35's premise — that D9 had already decided the
parameterization — is retracted**, and the item closes with that retraction on the record
rather than being silently dropped. The FK wall stays unreachable until some writer stamps a
parent row, which D9 forbids; if one ever appears this re-opens on **that code trigger**, not
on an owner answer. D12 needs no further owner input.

## D13 - Inert-but-intended surface: delete it, or keep it?

**Why this is here.** C29's own re-verification moved every candidate from "mechanical deletion" to "needs a decision": one is a documented Phase-2 seam, one is test-pinned, and one is a multi-file removal with a live Dockerfile dependency. **Two of the four candidates have since been deleted** (`44e7be9cd`, 2026-09-29: `register_scale` and the empty `commands/plugins.rs`), so this ask is now smaller than the item records and is stated against what remains.

**What is being asked.** Not "is this dead?" (measured: yes) but "is inert-but-intended surface a thing this codebase keeps?" If the answer is yes, C29 should be closed as by-design with the remaining census recorded; if no, each remaining surface needs its own deletion, and they are not interchangeable:

| Surface | Status | What makes it different |
|---|---|---|
| `register_scale` | **DELETED** (`44e7be9cd`) | Was the Phase-2 wiring point; its read side (`scale()`/`scale_ids()`) stays live in production, verified by `scale_tests.rs` |
| Empty `commands/plugins.rs` | **DELETED** (`44e7be9cd`) | Was the cheapest of the four, as predicted |
| **syslog / eventlog sinks** | **STILL PRESENT — genuinely unpinned** | The FILE-log initialisers are **test-pinned** (`lib_tests.rs:201,229,257,302` call them directly, so deleting breaks that file's COMPILE); only `syslog.rs:81 init_syslog` and `eventlog.rs:55 init_eventlog` are unpinned, and **each module carries a `no_run` doctest** (`syslog.rs:20`, `eventlog.rs:21`) that names it, so removal must take the module, its tests and the doc example together |
| **`kasirmu-media`** | **STILL PRESENT — zero code dependents** | The item's "dummy hole" claim was **FALSE** and is corrected in the checklist: this is debt, not a contradiction. **The workspace-`exclude` remedy is also factually wrong** — the manifest inherits `workspace = true` for six keys, so excluding it without deleting the directory fails outright. The real removal is ~11 edit sites across 7 files (root `Cargo.toml:63`, the crate directory, `deny.toml:142-146`, three Dockerfile lines, `ARCHITECTURE.md:405`) |

**Recommendation: one ruling covers the remaining two only if the answer is "keep inert surface".** If it is "delete", the order is the two logging sinks first (self-contained, but remember the doctest and the test-pinned FILE variants are a different group), then `kasirmu-media` (the multi-file one, and the one where a documented Phase-2 seam means deleting it is a statement that Phase 2 is not happening). **Note also that C29's own "(13)" count matches nothing** — the item names 7 surfaces and `docs/plans/_active/manager-codebase-review.md` §13's table has 10 rows, so any ruling should also settle which list is authoritative.

**ANSWERED 2026-09-29: the codebase does not keep inert surface — but "inert" and "unwired"
are not the same thing, and the two remaining candidates fall on different sides of that line.**

- **syslog / eventlog sinks → DELETE.** Zero callers, and **redundant**: both shells already
  call `try_init()` (stdout), which the container and the system already capture, so nothing
  is lost by removing them. The `no_run` doctest at `syslog.rs:20` / `eventlog.rs:21`
  advertises a usage that does not exist — the defect class this review is about. Removal
  takes the module, its `#[path]` test sibling and the `pub mod` declaration together.
- **`kasirmu-media` → KEEP, reclassified from "Phase-2 seam" to "implemented-but-unwired".**
  This is the deliberate, conservative half. Its transforms are implemented and audited
  (`thumbnail`/`compress`/`crop`, crate status SAFE), it is the **only** image pipeline in the
  tree, and the product needs product photos whether or not a plan schedules it — so deleting
  it discards capability rather than resolving a contradiction. What is *not* defensible is
  its own doc advertising a Phase 2 that no plan contains, so that claim is corrected
  instead. Its removal, if ever wanted, remains the ~11-site/7-file job this ask priced (root
  `Cargo.toml:63`, `deny.toml:142-146`, three lines in **each** of the two Dockerfiles,
  `ARCHITECTURE.md:409`).

**Applied by class, not by list.** `docs/plans/_active/todo-optimize-crates.md:709` measures `kasirmu-reporting`
in the *same* class as `kasirmu-media` ("no production caller — own tests only"), yet C29's
list omits it. So the ruling above is stated as a **rule** — *redundant-and-inert is deleted;
unwired-but-implemented is kept and labelled honestly* — and the next candidate is judged by
that rule rather than by whether a list happened to name it. **Also settled, because this ask
asked for it:** the "(13)" is a **section pointer**, not a count, and §13's table holds **11**
rows (see the verification addendum above), so there is no list-authority question left open.

## D14 - C14(b): split the local-API admin key from the signing secret? And build the surface it needs?

**Why this is here.** C14(b) is one of the two clauses of C14 that are still open, and it is **not** an engineering blocker — it is a product-surface decision. The finding is real and confirmed at source this pass: `crates/kasirmu-local-api/src/lib.rs:431` and `:434` clone **the same string** into two capability tiers (`admin_key: Some(secret.clone())`, `api_secret: secret.clone()`), so possessing either grants the other. `api_secret` is the HS256 signing key that validates every minted token; `admin_key` is the operator header checked across the admin routes. Those are different authorities over one secret.

**The trap, which is why this needs a ruling rather than a patch.** A technically safe migration *is* expressible — keep `api_secret` on the existing `local_api.secret` so already-minted JWTs keep verifying, add `local_api.admin_key`, seed it from the old secret on first run — and **it buys nothing**: every existing install would hold `admin_key == api_secret` forever, so the split is inert until the two can actually diverge. Worse, a half-split puts a **second plaintext copy of the same secret** into `settings.value`, doubling the at-rest and `.backup.db` exposure (verified this pass: no `local_api.admin_key` or `SETTINGS_ADMIN_KEY` exists anywhere in the tree, so there is still exactly one key).

So (b) is only worth doing **together with** the operator surface that lets the keys diverge — a new IPC command, a Settings control, and locale strings. That surface does not exist, which makes this a product decision, not a refactor.

**A second, sharper question the implementer must not answer by accident: what does the existing "Rotate secret" button rotate?** One button (`ui/src/features/settings/sections/LocalApiSection.tsx:298-311`) today rotates both roles, and its warning says it "invalidates every minted token immediately and changes the operator key". With two keys it must either rotate both (buying nothing) or one (a silent behaviour change leaving the other un-rotatable). **And an invariant that must be written down before any code: the SIGNING key keeps the old value and the NEW key is the admin key.** Reversed, every minted token dies on rotation.

| Option | What it means | Pros | Cons |
|---|---|---|---|
| **A. Leave it** | Record the conflation as accepted for a loopback-only, default-off, zero-IPC surface | Zero risk; matches every shipped configuration; the reachability is genuinely near-nil (binds `127.0.0.1`, empty CORS, requires `local_api.enabled == "1"`, and is exposed through no Tauri command) | One secret still grants two authorities, and the whole-file `.backup.db` copy carries it in plaintext |
| **B. Split now, no surface** | Add `local_api.admin_key` and seed it from the old secret | Mechanically safe; already-minted tokens keep verifying | **The split is inert forever** on existing installs, and it adds a second plaintext copy of the same secret — strictly worse until the keys can differ |
| **C. Split WITH the operator surface** | Add the key, the seed migration, an IPC command, a Settings control and strings, and decide the rotation semantics | The only option that makes the split mean anything; closes (b) properly | The largest of the three; needs the two questions above answered first |

**Recommendation: A or C — not B, which is the one option that costs exposure and buys nothing.** I am not choosing between A and C unilaterally, because C commits to building a Settings surface and to a rotation-semantics change, and both are product calls. **Separately: C14(a) is NOT part of this ask** — it is one-way dependent on C1's S2b landing and is tracked there.

**ANSWERED 2026-09-29: option A — the conflation is accepted, and (b) is closed as
deliberately not worth doing.** The reason is that the split buys nothing without the
operator surface, and building that surface (option C) is a product commitment to a new
Settings control plus a rotation-semantics change that no shipped configuration needs: the
local API binds `127.0.0.1`, CORS is empty, it requires `local_api.enabled == "1"`, and it is
exposed through no Tauri command. **Option B is refused on the record** — it is the one
option that adds a *second* plaintext copy of the same secret to `settings.value` and to
every `.backup.db` while the two keys can never diverge. The finding is kept rather than
dropped: the conflation is now an **accepted** risk with its reachability written down, which
is a different thing from an unnoticed one. If a future feature exposes the local API beyond
loopback, this re-opens on that trigger. **C14(a) is separate and is now unblocked** — C1 S2b
landed (S2b-2a `f2932f6f8`, the bridge half of S2b-2b `625c47290`), which was its stated
dependency. D14 needs no further owner input.

---

## Verification addendum to the open asks (2026-09-29)

Read-only, and deliberately **not a ruling** — D12, D13 and D14 remain the owner's to
decide. This pass re-measured two factual claims the asks rest on; one of them is stale.

### D12 — its own caveat is now resolved, and the resolution does not change the ask

D12's caveat is *"Confirm A against the pending researcher finding on the outbox tenant
before scoping it."* That finding is now available from source.

`crates/kasirmu-core/src/db/offline/enqueue.rs` is the only writer of `offline_queue`, and
it has two lanes:

- **The sale lane** — `enqueue_sale_outbox_in_tx:241`, `enqueue_refund_outbox_in_tx:306`,
  `enqueue_void_sale_outbox_in_tx:360`, `enqueue_payment_recorded_outbox_in_tx:393` — reads
  the tenant from the sale row (`SELECT COALESCE(tenant_id, 'default') FROM sales WHERE id = ?1`,
  e.g. `:247`). So the outbox carries **the sale's tenant**, not a hardcoded literal.
- **The scoped lane** — `enqueue_offline_scoped:91` — takes `tenant_id` as a required
  caller argument; the priority helper `enqueue_offline_priority:77` still hardcodes
  `"default"`, which the module documents as a known pre-existing bug.

On the **desktop** the sale row's tenant is `'default'` (D9 facts 1–2: the store DB is
single-tenant by construction), so the desktop outbox carries `'default'` in practice —
i.e. **another literal, not a real per-tenant value.** That is the second branch of D9's
own sequencing: *"if it carries another literal, A is a small sync-boundary change."*

**Consequence:** the caveat resolves in the direction that *strengthens* the
recommendation. The remedy is the ingest boundary — `apps/cloud-server/src/sync_store/pg.rs:39-45`
and `:76-87` already stamp `offline_queue` from the authenticated request's JWT claim via
the `oz.tenant_id` GUC — and option C (stamping a tenant on the terminal) is refuted by the
same measurement. **A or B, not C, unchanged; A is now the better-supported of the two.**

### D13 — the closing claim about C29's "(13)" is stale

D13's last sentence says *"C29's own '(13)' count matches nothing … §13's table has 10
rows."* Both halves were already corrected in the checklist on 2026-09-27
(`docs/plans/_active/manager-codebase-review-checklist.md:445`), and this pass confirms the correction:

- **"(13)" is not a count — it is a SECTION POINTER.** §13 of `docs/plans/_active/manager-codebase-review.md`
  is titled "Declared, documented, and inert" (`:455`), and C29 uses the same parenthetical
  convention throughout (`(6.7)`, `(14.1)`, `(10.2)`). There is nothing to reconcile.
- **§13's table holds 11 data rows, not 10.** Verified by line count: header at `:459`,
  separator at `:460`, data rows at `:461`–`:471`.

So D13's final clause — *"any ruling should also settle which list is authoritative"* — asks
the owner to settle a question that is already settled. The real D13 question (delete vs
keep the two remaining surfaces) stands unchanged, as does the recommendation to rule on
them separately.

### D14 — the source claims re-verified

- `crates/kasirmu-local-api/src/lib.rs:431` (`admin_key: Some(secret.clone())`) and `:434`
  (`api_secret: secret.clone()`) clone one `secret` into two authorities. Confirmed.
- **No `local_api.admin_key` and no `SETTINGS_ADMIN_KEY` exists anywhere in the tree** — the
  only `admin_key` hit in the crate is the clone above, so there is still exactly one key.
  Confirmed.
- The "Rotate secret" control (`ui/src/features/settings/sections/LocalApiSection.tsx:296-311`)
  warns *"Rotating invalidates every minted token immediately and changes the operator key."*
  Confirmed — one button rotates both roles today.

**Note on sequencing, recorded so it is not lost:** D14's text says C14(a) is *"one-way
dependent on C1's S2b landing."* C1 S2b has now landed — S2b-2a in `f2932f6f8` and the
bridge half of S2b-2b in `625c47290` — so C14(a) is no longer waiting on it.



---

## CLOSED RECORDS — D1–D14 closed by owner ruling, 2026-12-25

Renamed in the commit carrying this note. The owner ruled 2026-12-25: close
D1–D14 as closed records and transfer D10-A. Final states, as recorded in the
status table above (not re-measured 2026-12-25): D1, D2, D3, D4, D5, D7, D8,
D11 settled and implemented 2026-09-30; D6 answered 2026-09-30 with the
recommendation reversed (LAN KDS kept and labelled); D9 settled 2026-09-30,
ruling in force (desktop single-tenant, tenant applied at cloud ingest); D10
answered 2026-09-29 (pin now, make the locations axis real when the sync
vocabulary is next touched, B declined); D12 answered 2026-09-29 (C35 dropped
as superseded by D9); D13 answered 2026-09-29 (redundant-and-inert deleted,
unwired-but-implemented kept and labelled); D14 answered 2026-09-29 (option A,
conflation accepted with reachability written down). Nothing in D1–D14 was
open at closure. The one forward obligation, D10-A, was transferred before
closure to `LOCATIONS-QUOTA-AXIS-INERT-01` in
`docs/records/findings/audit-open-findings.md`, carrying its trigger condition
(when the sync vocabulary is next touched). This file is retained as the
historical record of the rulings; new owner decisions belong in ADRs or the
findings register, not appended here.
