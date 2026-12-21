<!- - Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (3 major, 5 minor) · Version lock 0.0.41; branch `0.0.41`. All prior stamps kept verbatim below. · MAJOR — 10.4.1 read "✅ Implemented" on a control the tree cannot show is enforced. Its evidence was `REVIEW_STORAGE_KEY` and `countUnreviewed()`, and NEITHER exists in `ui/src` (`git grep` → 0 hits); the review checkpoint moved server-side, and `AuditLogScreen.tsx` keeps the unreviewed count in component state (`:135`) and exposes no storage key. Nothing schedules a review, so "at least daily" is an operator duty, not a property. The cited decision record contains no P12-3 material. Re-marked 📋 Planned, with the mechanism that IS real repointed. · MAJOR — the Quick Reference "Dependency scanning" row said no workflow, `scripts/check.sh` or `scripts/release/release.sh` invokes `cargo audit`. Half of that is now false: `scripts/check.sh:891` runs `cargo deny check` — advisory, non-blocking, and by its own comment in no CI workflow (`:597-600`). The verdict "❌ Runs nowhere" still holds (no `cargo audit` invocation anywhere), but the sentence naming check.sh as clean of dependency scanning did not. · MAJOR — the "Precision note" still printed `gift_cards.pin` as a live column, written from `gift_cards.rs:49` and read at three line numbers, while the RESOLVED paragraph 20 lines below records the column's removal. The pin declaration is indeed at `20260813_init.sql:138` but no longer executes (dropped by `20261015_gift_cards_drop_pin.sql`, registered at `migrations.rs:436`), so a reader stops at a table definition a later migration deletes. Retained as history with a coordinate note; this is the trap class the checklist's own text names. · MINOR — 12.1.1 named `docs/guides/product/WHITEPAPER.md` as the security policy; the file resolves but states no policy. Repointed to `AGENTS.md`, `docs/records/sqlite-pg-roles.md` and the security docs. · MINOR — 3.2.1's migration count re-measured at 75 on 2026-10-19 and left unchanged (it had read 75 since 2026-10-12; an earlier draft of this stamp said 76 and was wrong) (`ls crates/kasirmu-core/migrations/*.sql | wc -l`), never removing the older readings, which the row itself keeps as evidence. · MINOR — 6.4.1's "The referenced RELEASE.md does not exist at that path" presupposed a citation the row no longer makes; reworded, and the row's tail now records that neither `release.yml` nor `dev-ci.yml` names the change-control process, which is why it stays Planned. · VERIFIED AND LEFT ALONE: `SENSITIVE_DETAIL_KEYS` at `audit.rs:31-51` (ten keys, verbatim); `mask_pan()` at `mask.rs:50-77` with zero production callers (only doc examples and `mask_tests.rs`); `Keyring` at `lib.rs:130`, `rotate_key()` at `:191`/`:314` with the `{name}-prev` archive at `:205`; `platform/core/src/rbac.rs` `has_permission` at `:121` and `:285`, role constants at `:308-317`; `kasirmu_core::rbac` re-export at `crates/kasirmu-core/src/lib.rs:344`; `StaffRoles` in `features.rs`; `init_json_with_file` at `crates/kasirmu-logging/src/lib.rs:357` with a `retention_days` parameter; `docs/records/releases/first-release-runbook.md` and `scripts/release/release.sh` exist; `.github/workflows/attic/security.yml.bak` and `nightly.yml.bak` exist and `cargo audit` appears in no live workflow; `.github/dependabot.yml` exists; `docs/security/INCIDENT_RESPONSE.md` exists; `kasirmu-crypto` AES-256-GCM at `lib.rs:51,944,964`. · NOT RE-MEASURED: certification status of any row (a compliance verdict is not a documentation fact), the trigger details behind 10.3.1, and the door-by-door write path behind 10.2.1. · Prior evidence retained verbatim below: -->
<!-- Superseded audit marker (2026-09-08, body kept verbatim) · DSH · status: ACCURATE AFTER REPAIR 2026-09-25 (crate names corrected: 8 dead `oz-*` references replaced with the real `kasirmu-*` paths; rows 3.3.0/3.4.0 re-scoped from a bare "Implemented" to N/A-by-design with the zero-caller fact stated; gift-card PIN note extended past "authentication credential" to record that nothing verifies it) · Replaces the 2026-07-22 Hermes-Agent stamp, whose verdict "ACCURATE (1 minor path nit)" cannot be reconciled with what is now in the table: 6.2.2 asserted cargo-audit runs weekly in CI when the only copies live in two .bak workflows that GitHub never executes, and 6.4.1 pointed at a RELEASE.md that does not exist. · What survived verification, because a doc with wrong rows is not a doc with no true rows: the crate is real, `mask_pan()` is real at crates/kasirmu-security/src/mask.rs:50-77, `rotate_key()` is a real trait method inside RotationInfo, and `Keyring` is a real pub trait at lib.rs:80 with InMemoryKeyring plus windows/macos/linux modules — so the four "Protect Cardholder Data" rows credit a crate that exists. **⚠ 2026-09-25: that crate is `kasirmu-security`, not `oz-security`.** The stamp and the four rows above all spelled it `oz-security`/`oz-core`, a pre-rename name; `crates/oz-security` does not exist and `crates/oz-core` does not either. The claims were true and the paths were dead, which is the failure mode a directory rename produces in prose that nothing re-derives. Corrected in place. Note I nearly wrote the Keyring row up as false: my first grep looked for a struct or a mod, and a trait is none of those. A no-match from a pattern you chose is not evidence of absence. · 3.2.1 was narrowed rather than deleted: no PAN/CVV/track column exists in any of the 44 SQLite migrations and audit.rs carries a live redaction blocklist naming pin, cvv, cvc, card_number, pan and private_key — genuinely good evidence — but "never stores PIN" is false as written because gift_cards.pin is stored verbatim; see the precision note under that table. · The file also used to end with a "Last updated: 2026-08-16" line 25 days newer than this stamp's predecessor, which no tool reads: the doc admitted in prose that it had been edited long after it was last verified. Left in place; the footer below now reflects this pass. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 3 minor) · Supersedes the 2026-10-08 marker below, kept verbatim. Repaired this pass: (1) MAJOR — the gift-card PIN the 3.2.1/3.4.0 rows and the precision note had been tracking since 08-09-26 was **removed outright on 2026-09-29** by `crates/kasirmu-core/migrations/20261015_gift_cards_drop_pin.sql` (registered at `migrations.rs:436`), so a tree-wide search now finds no `gift_cards.pin` outside that migration's own comment. Both rows and the note's own history already reached this conclusion — the note's RESOLVED paragraph says so — but the rows above it still described the column as present. 3.2.1's count refreshed 74 → **75** (`ls crates/kasirmu-core/migrations/*.sql | wc -l`) and the SENSITIVE_DETAIL_KEYS line range corrected :18-39 → **:31-51** (the block starts at `audit.rs:31`, verified verbatim). (2) MINOR — row 6.2.2 cited `.github/workflows/security.yml.bak` and `nightly.yml.bak`, but the eleven retired backups were moved into `attic/` by `54f64de83`, so neither path resolved; both now carry the `attic/` segment (CONTRIBUTING.md was repaired for exactly this on 08-10-26 — the same miss survived here). (3) MINOR — row 12.1.1 pointed at `docs/guides/WHITEPAPER.md`, which does not exist; the file is at `docs/guides/product/WHITEPAPER.md`. (4) MINOR — row 10.7.1 named `oz-logging`, a pre-rebrand crate name; the crate is `kasirmu-logging`, and the note now records that rolling file sinks exist (`init_json_with_file`, `lib.rs:357`) with only the 12-month floor still planned. Verified and left alone: the PAN rows (3.3.0/3.4.0) remain N/A-by-design with `mask_pan()` real at `crates/kasirmu-security/src/mask.rs:50-77` and zero production callers; RBAC rows match `platform/core/src/rbac.rs` (`has_permission` at :121/:285, role constants at :308-317) and the `kasirmu_core::rbac` re-export at `crates/kasirmu-core/src/lib.rs:344`; `docs/security/INCIDENT_RESPONSE.md` exists (12.5.1); the 10.2.1/10.3.1 legacy-lane exception is unchanged. · NOT re-measured, and it is the boundary this file's prior stamps already drew: the compliance posture itself. A documentation audit establishes that the components exist and the citations resolve, not that any requirement is satisfied. · Repaired against branch `0.0.41` at `ea89612c3`. -->
<!-- Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · Supersedes the 2026-09-29 marker below, kept verbatim. Repaired: requirement 3.2.1's evidence cited `ls crates/kasirmu-core/migrations/*.sql | wc -l` → 67 "as of 2026-09-23"; measured today → **74**. The count is refreshed with its new date; the guarantee it supports (no PAN/CVV/track columns in any migration) is unchanged and remains the claim, not the number. · Repaired against branch `0.0.41` at `134aaed1b`. -->
<!-- Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 142 lines, with a prior marker re-verified rather than replaced. It is a compliance checklist scoped to a specific standard version, and its status line says Planning / Review — which is the correct label for a document that maps requirements rather than certifies compliance, and the distinction is the first thing a reader needs. · THE PRIOR STAMP RECORDS A REPAIR OF THE KIND THIS CAMPAIGN HAS BEEN MAKING ALL SESSION, and it is worth noting because it was made recently and in bulk: eight dead pre-restructure crate references were corrected, and the repair is dated separately from the original audit. A compliance document naming crates that no longer exist is a document whose citations cannot be followed, and in a checklist that maps each requirement to the component that satisfies it, an unfollowable citation is the whole failure. · THE SCOPE IS THE INTERESTING PART, and it is narrower than a reader might assume. The document draws the boundary around cardholder data specifically — the point where the system handles it — rather than claiming coverage of the standard as a whole. That is the correct scoping for a point-of-sale product whose payment path is a thin slice of a much larger standard, and it is also the scoping that makes the document maintainable: a checklist claiming comprehensive coverage would need re-verification against every requirement, while one scoped to the data it actually touches can be checked honestly by someone who understands that path. · A NOTE ON WHAT AN AUDIT CAN ESTABLISH HERE, which is the limit this stamp exists to record. Conformance to a payment-card standard is not a property a documentation audit can confirm; it is established by assessment, evidence collection and an accredited party. What a documentation audit can confirm is the thing this file actually needs: that the components it maps requirements onto exist, and that its own citations resolve. The prior stamp's bulk repair is evidence that the second was not true and has since been made so. · NOT re-measured: the compliance posture itself, whether any requirement is genuinely satisfied, and whether the standard version named is current. Those are assessment questions, and a stamp implying otherwise on a document whose subject is a compliance claim would be exactly the over-reach this campaign has avoided throughout. · Prior marker retained; footer re-dated to match the new stamp. -->
# PCI-DSS Compliance Checklist

> **Status:** Planning / Review
> This checklist documents kasir.mu's alignment with PCI Data Security Standard v4.0 requirements applicable to a point-of-sale application.

## Scope

kasir.mu processes, transmits, and stores cardholder data when processing credit/debit card payments. This checklist covers the application-level requirements.

---

## Build and Maintain a Secure Network

| Requirement | Status | Notes |
|-------------|--------|-------|
| 1.1.1 Firewall between POS terminals and untrusted networks | N/A | Handled by network infrastructure |
| 1.2.2 No direct public access between cardholder data environment and internet | N/A | Handled by infrastructure |
| 1.3.2 DMZ for public-facing services | N/A | kasir.mu API can be deployed behind reverse proxy |

## Protect Cardholder Data

| Requirement | Status | Notes |
|-------------|--------|-------|
| 3.2.1 Do not store full PAN, CVV, or PIN after authorization | ✅ Application | **True for cardholder data, and the wording was too broad.** No PAN, CVV/CVC or track columns exist in any of the SQLite migrations (`ls crates/kasirmu-core/migrations/*.sql | wc -l` → 85 as of 2026-12-21 — 84 SQLite + 1 generated PG; the row said 44, then 67, then 74, then 84, each true when written and the kind of count nothing re-derives), and `crates/kasirmu-core/src/db/audit.rs` keeps an explicit redaction blocklist containing `pin`, `cvv`, `cvc`, `card_number`, `pan`, `private_key` (`SENSITIVE_DETAIL_KEYS`, :29-50, verbatim — verified 2026-12-21). The one non-cardholder PIN this row once had to except — `gift_cards.pin`, a merchant gift-card code — was **removed outright on 2026-09-29** by `crates/kasirmu-core/migrations/20261015_gift_cards_drop_pin.sql` (see the note under this table). Staff credentials are held separately as `users.pin_hash`. Say *cardholder* PIN. |
| 3.3.0 Mask PAN when displayed (first 6 + last 4) | ✅ N/A by design | The helper is correct and tested — `kasirmu_security::mask::mask_pan()` (`crates/kasirmu-security/src/mask.rs:50-77`) implements first-six/last-four with a ≤10-digit overlap branch. It has **zero production callers**, and correctly so: no PAN is ever displayed, because none is ever stored (see 3.2.1). `mask_token` is the only function in that module with live callers. Verified 2026-09-25. |
| 3.4.0 Render PAN unreadable when stored (encryption, tokenization) | ✅ N/A by design | No PAN is stored, so there is nothing to render unreadable: no `card`/`pan` column exists in any migration, and every in-repo writer sets `gateway_response` to None. What *was* stored plaintext until 2026-09-29 was a merchant's own gift-card code and PIN, which are **not** cardholder data — the PIN column was dropped that day (`20261015_gift_cards_drop_pin.sql`) and only the bearer `card_number` remains; the classification is recorded in the precision note below and in review item C21. |
| 3.5.1 Document key management procedures | ✅ Implemented | Key rotation policy — P12-1: `rotate_key()` implemented in `kasirmu_security::Keyring`. Old key archived as `{name}-prev`. See `docs/decisions/archived/2026-07-10-subscription-tier-entitlement.md`. |
| 3.6.1 Secure cryptographic key storage | ✅ Implemented | OS keyring via `kasirmu_security::Keyring` |

> **Precision note (verified 08-09-26; extended 2026-09-25).** *(Coordinate note, 2026-10-19: the line
> numbers in this paragraph describe the tree as it stood before the 2026-09-29 removal recorded
> below — the `gift_cards.pin` column and the three `SELECT ... pin` statements that read it no
> longer exist.)* `crates/kasirmu-core/migrations/20260813_init.sql:138`
> defined `gift_cards.pin TEXT NOT NULL DEFAULT ''`, written verbatim from
> `input.pin.unwrap_or_default()` at `crates/kasirmu-core/src/db/gift_cards.rs:49` <!-- dead-ref: ok: HISTORICAL line number -- migration 20261015 dropped the pin column, so :49 no longer holds that call and must not be re-pointed --> and inserted at
> line 63 — no hashing anywhere on that path, and `SELECT ... pin` returns it to callers
> (lines 125, 156, 239). That is a *gift-card* PIN, not cardholder data, so it does not
> dead-ref: ok: the `gift_cards.rs` line numbers above (49, 63, 125, 156, 239) are HISTORICAL — they name the file as it stood before `20261015_gift_cards_drop_pin.sql` removed the column. Current line numbers in that file are unrelated to this paragraph and re-pointing them would make the record false.
> violate 3.2.1 as PCI defines it; it is still stored recoverable in the
> same database file as `users.pin_hash`, which is hashed by name and design. Recorded as a
> `CODE FINDING`, not patched here.
>
> **The 2026-09-25 extension matters more than the wording it amends.** This note called the
> gift-card PIN "a plaintext authentication credential" without asking whether anything
> *checks* it — and nothing does. A tree-wide search finds no PIN predicate, no bridge
> verify function, and no UI prompt to enter a gift-card PIN; the only PIN surface is the
> optional field on the issue modal. `card_number` beside it is in the same position for a
> different reason: it is a merchant-issued bearer identifier (`GC-` + 12 alphanumerics,
> printed on the card and read at the till), not a PAN, and it is the column every lookup
> matches on. Neither is cardholder data, so 3.2.1 was never breached here; but the phrase
> "authentication credential" should not be read as describing a working control. The
> product question — is gift-card PIN protection intended at all? — is open and tracked as
> review item C69.
>
> **One correction to the paragraph above, measured 2026-09-26 (review C69 pass).** It says
> nothing checks the PIN, which is TRUE, but it does not say what the code already does with
> it — and it is more than nothing. MSL-10 (`modules/loyalty/src/models.rs:88-125` <!-- dead-ref: ok: the file is now a 13-line re-export stub; the range cannot resolve and must not be re-pointed -->, `:127`)
> makes it a secret at the SERIALIZATION boundary: the field is `skip_serializing` with
> `default` (so older clients still deserialize), and a manual `Debug` impl renders it as
> `<redacted>`. The struct's own doc calls it "PIN for balance checks", i.e. a control that
> was intended. So the accurate statement is not "a credential nothing treats as one" but
> **a credential that is protected in transit and at rest-in-memory, stored recoverably at
> rest-on-disk, and never verified by any code path** — the last of which is why C69 remains
> an open product question rather than a settled defect. Pinned by
> `gift_card_pin_is_never_serialized_or_debugged` in the same file.
> dead-ref: ok: the `models.rs` coordinates above are HISTORICAL — they name the file as it stood before the 2026-09-29 PIN removal. `modules/loyalty/src/models.rs` is now a 13-line re-export stub (the types moved to `foundation/src/loyalty.rs` by ADR-61 / C26), so the cited range cannot resolve and must not be "fixed": re-pointing it would describe code that the paragraph below records as deliberately deleted.
>
> **RESOLVED 2026-09-29 (review C69). The PIN was REMOVED, not hashed or documented away.**
> The three paragraphs above were right at every step and they converge on the answer: a
> value that is protected in transit, stored recoverably on disk, and *never verified by any
> code path* is not a control — it is a liability with a reassuring name. The deciding
> observation came from the MSL-10 note above: because the field was `skip_serializing`, it
> could not even be READ BACK through the API that returns the card, so it was a write-only
> secret with no reader *and* no verifier. The issue modal nonetheless labelled it
> "PIN (optional)" with the placeholder "For balance checks" — promising a capability the
> code never had. Removed by `20261015_gift_cards_drop_pin.sql`, following the KDS
> pairing-token removal of the day before verbatim: *"A displayed-but-unverified secret
> invites the next reader to assume it is verified. Deleting it is the honest state."*
> The field, the modal input, the two locale strings in each language, and the two tests
> that pinned the round-trip are gone; the tests that replaced them assert the absence
> instead. `card_number` is untouched and unaffected — it is a bearer identifier the till
> reads, not a secret.

## Maintain a Vulnerability Management Program

| Requirement | Status | Notes |
|-------------|--------|-------|
| 5.2.1 Deploy anti-malware on POS systems | N/A | OS-level responsibility |
| 6.2.2 Use only secure versions of frameworks and libraries | ❌ Runs nowhere | **Was claimed as enforced; it is not.** `cargo audit` appears in `.github/workflows/attic/security.yml.bak` and `.github/workflows/attic/nightly.yml.bak` only — both renamed away by `23c963303` on 2026-09-02 and later moved into `attic/` by `54f64de83`, and never replaced. Neither live workflow (`dev-ci.yml`, `release.yml`) runs it; the only `audit` strings in `dev-ci.yml` are `npm ci --no-audit`, which disables auditing. Verified 08-09-26. |
| 6.3.1 Security patches applied within 1 month | 🟡 Partial | Dependabot config exists, so dependency PRs are opened; but `cargo audit` behind the claim runs nowhere (see 6.2.2), so nothing measures whether a patch landed within a month. |
| 6.4.1 Change control process for all production systems | 📋 Planned | **The `RELEASE.md` this row once referenced does not exist** (`ls RELEASE.md` → no such file). The live release process is `docs/records/releases/first-release-runbook.md` (moved there from `docs/releases/` by `afca83144`, 2026-10-02) plus `.github/workflows/release.yml` (desktop-only), and `scripts/release/release.sh` cuts the tag locally without pushing it. Neither `release.yml` nor `dev-ci.yml` names the change-control process, so this row stays 📋 Planned. |

## Implement Strong Access Control Measures

| Requirement | Status | Notes |
|-------------|--------|-------|
| 7.1.1 Restrict access to cardholder data by business need-to-know | ✅ Implemented | RBAC via `platform_core::rbac` (the permission model) — see 7.2.1. `StaffRoles` is an *entitlement flag*, not the permission model; the earlier text here named it as the RBAC mechanism, which contradicted the row below. |
| 7.2.1 Role-based access control matrix | ✅ Implemented | `platform_core::rbac` — `has_permission` (`rbac.rs:121`) over role constants `role-owner`/`role-admin` (`rbac.rs:308-317`), re-exported as `kasirmu_core::rbac`. `StaffRoles` is an *entitlement flag* (kasirmu-core/src/features.rs), not the permission model. Verified 2026-09-25. |
| 8.2.1 Unique user IDs for all personnel | ✅ Implemented | Each cashier has unique login |
| 8.3.1 Secure authentication (multi-factor where possible) | 📋 Planned | PIN-based auth → MFA in Phase 3 |
| 8.5.1 Manage user identities and access | ✅ Implemented | User management via Staff Management UI |
| 9.1.1 Physical security of POS terminals | N/A | OS-level responsibility |

## Regularly Monitor and Test Networks

| Requirement | Status | Notes |
|-------------|--------|-------|
| 10.2.1 Audit log captures user ID, event type, date/time, success/failure | ✅ Implemented on the two wired settlement doors — legacy lane excepted, see notes | `AuditLog` feature with immutable append-only log. Scoped 2026-09-12 (`d7bd33ea8`; in-transaction writer `log_audit_in_tx` + existence probe `has_audit_row_for` from `98b7483e9`, at the seat `40984ad90` established for the sync-outbox row): the two wired doors — `complete_sale_deduction_with_locations_and_estimate` (`db/sales_checkout.rs`) and `complete_sale_with_resolved_shortfalls` (`db/sales_lifecycle.rs`) — write the `sale.completed` row INSIDE the sale transaction with the real actor (`sale.user_id`), so a crash between commit and publish can no longer lose it. Exception, named where the tick is: the legacy `complete_sale` lane (`db/sales_crud.rs`) completes across three separate transactions, is deliberately not wired, and its only writer remains the synchronous in-process event handler on a separate connection — the `d7bd33ea8` handler guard skips only when a door-written row already exists. What the exception costs: a crash or failed dispatch between commit and publish loses the `sale.completed` row permanently with nothing reconciling it, and the rows that do land carry an empty user ID because the `SaleCompleted` event carries no actor — the first sub-requirement named in this row. 10.2.1 is therefore not yet true for sales settled through the legacy lane. |
| 10.3.1 Audit logs cannot be modified | ✅ Implemented | Immutable audit log (no UPDATE/DELETE). True for every row once written and unchanged by the `d7bd33ea8` write-path fix — but it presupposes the row exists: on the legacy `complete_sale` lane the `sale.completed` row can be lost between sale commit and event-handler publish (see the 10.2.1 exception above), so sales settled through that lane may leave this guarantee nothing to protect. |
| 10.4.1 Audit log review at least daily | 📋 Planned | P12-3: the mechanism is in place — `AuditLogScreen` (`ui/src/features/audit/AuditLogScreen.tsx`) renders a server-computed unreviewed count and a "Mark Reviewed" button backed by a server-side review checkpoint — the badge is at `:379` and the button at `:397` of that file, and the `getAuditReviewStatusScoped` call that fills the count is at `AuditLogScreen.tsx:228`. There is **no** `REVIEW_STORAGE_KEY` and no `countUnreviewed()` in `ui/src` (both are gone; the checkpoint moved server-side), and nothing schedules a daily review — an operator must open the screen, so the ≥ daily cadence is not enforced. The cited decision record contains no P12-3 or `AuditLogScreen` material. |
| 10.7.1 Log retention for at least 12 months | 📋 Planned | Log rotation + retention in `kasirmu-logging` (rolling file sinks exist — `init_json_with_file(log_dir, file_prefix, retention_days)` at `crates/kasirmu-logging/src/lib.rs:424`; the 12-month floor is the part still planned) |
| 11.3.1 External vulnerability scans quarterly | N/A | Infrastructure-level |
| 11.3.2 Internal vulnerability scans quarterly | N/A | Infrastructure-level |
| 11.5.1 Intrusion detection/deployment | N/A | Infrastructure-level |

## Maintain an Information Security Policy

| Requirement | Status | Notes |
|-------------|--------|-------|
| 12.1.1 Information security policy | ✅ Implemented | See `AGENTS.md` (security rules), `docs/records/sqlite-pg-roles.md` (data-handling rules), this checklist and `docs/security/INCIDENT_RESPONSE.md`. `docs/guides/product/WHITEPAPER.md` states no security policy (verified 2026-10-19). |
| 12.3.1 Usage policies for critical technologies | ✅ Implemented | `AGENTS.md` coding standards |
| 12.5.1 Incident response plan | ✅ Implemented | P12-2: Full incident response plan at `docs/security/INCIDENT_RESPONSE.md` — P1-P4 severity matrix, containment procedures, evidence preservation, escalation matrix, post-mortem template. |
| 12.8.1 Manage service providers with access to CDE | N/A | No third-party service providers |

---

## Quick Reference — kasir.mu PCI-DSS Features

| Feature | Implementation |
|---------|----------------|
| **PAN masking** | `kasirmu_security::mask::mask_pan()` — first 6 + last 4 digits. Implemented and tested, with **no production callers** (no PAN is stored). |
| **Encrypted storage** | AES-256-GCM via **`kasirmu-crypto`** (`crates/kasirmu-crypto/src/lib.rs:51,962,982` — this row named `kasirmu-security` until 2026-10-11, which does not implement the cipher). Scope is **named credential families only** — SMTP password, sync API key, PG sync password, gateway config, LAN PSK — and **not the database**: there is no whole-DB encryption, so read this row as "secrets at rest", never as "the data at rest". (Future: KEK in OS keyring.) |
| **Key management** | OS-level keyring (`kasirmu_security::Keyring`) |
| **RBAC** | `platform_core::rbac` — `has_permission` over `role-owner`/`role-admin`/`role-manager`/`role-staff` constants, re-exported as `kasirmu_core::rbac` |
| **Audit logging** | `AuditLog` feature — immutable, append-only |
| **Dependency scanning** | ❌ **Runs nowhere.** `cargo audit` and `cargo deny` lived in `.github/workflows/security.yml`, retired 2026-09-18 and now `.github/workflows/attic/security.yml.bak`. Nothing replaced them: no live workflow or `scripts/release/release.sh` invokes `cargo audit`, and `scripts/check.sh:980` runs only `cargo deny check` as an explicitly ADVISORY, non-blocking leg that itself is in no CI workflow. Dependabot still opens dependency PRs, so the *input* exists — the scan that would flag an advisory does not. Same finding as 6.2.2, stated once in each place. |
| **Coding standards** | `AGENTS.md` with security rules |

---

*Last verified 2026-09-25 (review item C21): eight dead `oz-security`/`oz-core` paths replaced with the real `kasirmu-security`/`kasirmu-core` ones, the two PAN rows re-scoped to N/A-by-design, and the gift-card PIN note extended to state the finding it had stopped one step short of — the PIN is stored recoverable and nothing in the tree ever verifies it (filed as C69). No claim in this document was found false about cardholder data; every correction was a dead path or an over-broad verdict.*

> **Last updated:** 2026-08-16

> last audited 08-12-26 by docs-auditor
