<!-- Audited — full stamp history: docs/records/audits/decisions-README-audit-stamps.md -->

# Architectural Decision Records

Every significant architectural decision in the POS framework is recorded as
an ADR in this directory (`docs/decisions/`). Each ADR follows the
"Context — Decision — Consequences" template and carries a `Status:` line in
its header. Some ADRs have a companion `*.status.md` file with a fuller
implementation-status walkthrough.

- Numbered ADRs run **#1–#89** and are the primary record. Re-derive the ceiling rather than
  trusting it: `ls docs/decisions/*adr*.md | sed 's/.*adr\([0-9]*\).*/\1/' | sort -n | tail -1`
  → `72` (measured 2026-12-15; the pinned figures rotted in turn — 52 when this line was written,
  61 at the 2026-09-28 reading, 65 at the 2026-10-11 one, 68 at 09:25 on 2026-12-08, 70 at 16:52 on
  2026-12-14, 71 at 00:0x on 2026-12-15 — which is
  exactly how a range claim decays: it grows by one per ADR and nothing re-derives it. The last
  entry is the sharpest illustration available: the ceiling was corrected to 68 and ADR-69 landed
  **fourteen hours later** in `26c0fd550`, which added the #69 row to the table below and left this
  line reading 68. A reader that day had a table with #69 in it and a ceiling that denied it.)
- **Seven numbers are unused** — #16 and #24–#29 are claimed by no file. `ADR #16` and
  `ADR #24`–`#29` are cited by nothing anywhere in the repo
  (re-derive: `grep -rn 'ADR #16\|ADR #2[4-9]' --include='*.md' .` — every hit is this bullet
  itself, whatever the count reads. It said "one hit" until 2026-10-11 and reads higher now only
  because the sentence explaining it grew: the cleanest example in this file of why a
  self-referential count is a reading, not a fact. Trust the command.).
  They are skipped numbers, not lost documents; do not go looking for them.
- **The hand table below is NOT the authority.** It used to be incomplete — **#53 had
  no row** while the file existed on disk and in the generated `docs/records/README.md`
  (`docs/decisions/2026-09-15-adr53-ui-vocabulary-boundary.md`) — and the row was added
  2026-09-23; as of 2026-09-24 every numbered ADR file has exactly one row (re-derive:
  match frontmatter `num:` files against the `^| N |` rows below; measured 2026-12-08: 63/63 —
  63 files carry a `num:` key and the table holds 63 numbered rows, and since #43 is claimed by two
  files the 63 files resolve to 62 distinct numbers across 63 rows. It read 57/57 on 2026-10-19).
  Find a missing row the same way. The generated index still wins where they disagree.
  **Re-measured 2026-09-28 and this bullet's stated method does not reproduce its own number:**
  `Select-String -Path 'docs/decisions/*adr*.md' -Pattern '^num:'` returns files against the
  **55** rows the table now holds, while `check-adr-status.py` reports **0 status drift across those
  55 rows** — so every row resolves to a file and every verdict matches, but `num:`-matching is not
  the method that produced "54/54". Recorded rather than swapped: a count whose stated method cannot
  reproduce it is a finding for a docs-auditor pass, not a number to edit. (Re-measured 2026-10-19:
  the same command now matches every one of the 63 files carrying a `num:` key across the 86 record
  files in this directory (87 including this README), and each has exactly one row in the table — so
  the "28" was a reading of an older tree, not a defect in the method. Re-measured 2026-12-08:
  63/63. Run the command and use what it prints.)
- **`#43` is ambiguous and has been since 2026-09-02.** Two files claim it:
  `2026-07-24-react-only-decision.md` (ADR #43 – React-only UI decision) and
  `2026-09-02-adr43-cloud-sync-performance-scaleout-roadmap.md` (ADR #43: Cloud Sync
  Performance & Scale-Out Roadmap). The collision arrived when the newer file took a
  number already in use, and both meanings are cited in the world — `docs/guides/developer/EXTENDING.md`
  means the cloud-sync one when it writes "the transactional outbox (ADR #43 D7)" (D7 is a
  phase of it), while `docs/records/README.md` maps 43 to the React-only decision. **Re-derive rather than quote**: the count read 37 when this
  bullet was written and 26 on 2026-10-11 (eleven files) — run
  `git grep -o 'ADR #43' -- '*.md' | wc -l` and use what it prints. Renaming either file would break those
  citations, so this is recorded rather than fixed: **cite #43 by filename, not number**,
  until someone decides which one moves.
- Research notes and phased implementation docs (topology phases, sync
  phases) are recorded here too, keyed by date rather than number.

## Numbered ADRs

> **[`docs/records/README.md`](../records/README.md) is the generated, authoritative index** — produced by
> `scripts/dev/generate-records-index.mjs` from each record's YAML front matter. The table below is a
> hand-maintained convenience copy: it can lag, and where the two disagree the generated index wins.

| # | Title | Status |
|---|-------|--------|
| 1 | [Module System Design](./2026-01-15-module-system-design.md) | Implemented (2026-07-15) |
| 2 | [Event Bus Design](./2026-02-01-event-bus-design.md) | Implemented (2026-07-15) |
| 3 | [Frontend Restructure](./2026-03-01-frontend-restructure.md) | Implemented (2026-07-15) |
| 4 | [Store-First Tenancy & Workspace Type/Instance Architecture](./2026-07-10-workspace-type-instance-design.md) | Implemented (2026-07-10) |
| 5 | [Subscription Tier & Entitlement Architecture](./archived/2026-07-10-subscription-tier-entitlement.md) | Superseded (2026-07-10) — tier lineup & quotas superseded by `subscription-tiers.md` (FINAL, approved 2026-08-17) |
| 6 | [CRDT Delta Ledger & Offline Sync](./2026-07-10-crdt-delta-ledger-offline-sync.md) | Implemented (2026-07-15) |
| 7 | [Data Scope Guard & Query Enforcement](./2026-07-10-data-scope-guard.md) | Implemented (2026-07-10) |
| 8 | [Scoped Real-Time Event Bus](./2026-07-10-scoped-event-bus.md) | Implemented (2026-07-10) |
| 9 | [License Server Architecture (PocketBase on Northflank)](./2026-07-10-license-server.md) | Implemented (2026-07-15) |
| 10 | [Sync Performance Strategy](./2026-07-13-sync-performance-compression-batching.md) | Implemented (all 3 phases complete as of 2026-07-15) |
| 11 | [Zero-Downtime VPS Migration Strategy](./2026-07-13-zero-downtime-vps-migration.md) | Implemented (2026-07-15) |
| 12 | [Whitelabel Branding System](./2026-07-15-whitelabel-branding-system.md) | Implemented (2026-07-15) |
| 13 | [Desktop App Updater](./2026-07-16-desktop-app-updater.md) | Partially Implemented (2026-07-16) — Settings About page UI is live; see ADR #14 for release automation |
| 14 | [Release Automation](./2026-07-16-release-automation.md) | Implemented (amended 2026-12-08) |
| 15 | [Shadow Banding Mitigation — CSS Noise Dithering](./2026-07-18-shadow-banding-css-dither.md) | Implemented (2026-07-26) |
| 17 | [KDS Multi-Layout System](./2026-07-18-kds-multi-layout-system.md) | Implemented (2026-07-26) — layout half retired 2026-07, successor kds-redesign-ux.md |
| 18 | [Multi-Location Inventory](./2026-07-18-multi-location-inventory.md) | Implemented (2026-07-19) |
| 19 | [Sale-Deduction Flow for Multi-Location Inventory](./2026-07-19-sale-deduction-multi-location.md) | Implemented (see [status](./2026-07-19-sale-deduction-multi-location.status.md)) |
| 20 | [Payment-Capture Ordering — Stock Reservation Before Payment Capture](./2026-07-19-payment-capture-ordering.md) | Implemented (see [status](./2026-07-19-payment-capture-ordering.status.md)) |
| 21 | [Sync Conflict Resolution Strategy](./2026-07-20-sync-conflict-resolution-strategy.md) | Approved — Phase 1 implemented (2026-07-20; re-audited 2026-08-08 by docs-auditor) |
| 22 | [Visual Node-Based Store & Workspace Topology Builder](./2026-07-20-node-based-store-topology-builder.md) | Implemented (2026-07-22) — Amended (2026-07-23) |
| 23 | [Free Trial Lifecycle & License Activation Workflow](./archived/2026-07-20-free-trial-lifecycle-and-license-activation-workflow.md) | Re-scoped — superseded by subscription-tiers.md §4 (FINAL, approved 2026-08-17) |
| 30 | [Domain Module Extraction & oz-core Decomposition](./2026-07-24-domain-module-extraction.md) | Accepted — Phase 4 (Currency) Complete (2026-07-25) |
| 43 | [React-only UI Decision](./2026-07-24-react-only-decision.md) | Accepted (2026-07-24) |
| 31 | [Decentralized UI Feature Module Registration](./2026-07-24-decentralized-ui-module-registration.md) | Accepted (2026-07-24) |
| 32 | [DB Layer Extraction (R2) & Platform File Split (R5)](./2026-07-25-db-extraction-and-platform-split.md) | Implemented (amended 2026-12-08) |
| 33 | [Panic Policy & Production unwrap/expect Enforcement](./2026-08-03-panic-policy.md) | Implemented (2026-08-03) |
| 34 | [Topology Editor as the Business Logic Builder](./2026-08-07-adr34-business-logic-topology-builder.md) | Proposed |
| 44 | [Typed Connection Gating & Live Validation (Implementation)](./2026-08-08-adr44-typed-connection-gating.md) | Implemented (2026-08-08) |
| 35 | [RBAC — Role Assignments with Branch/Workspace Scopes and User Profile Data](./2026-08-11-adr35-rbac-role-assignments-user-profile.md) | Accepted (ratified 2026-08-11) |
| 36 | [Retail POS Product Attributes — Cost, Brand, Rack, Notes + Configurable Columns](./2026-08-11-adr36-retail-product-attributes.md) | Implemented (2026-08-12) |
| 37 | [Product Popularity Index — Weighted Activity Score for Retail Sorting](./2026-08-11-adr37-product-popularity-index.md) | Implemented (2026-08-12) |
| 38 | [Retail POS Row Context Menu — View Product Images in Browser](./2026-08-11-adr38-retail-row-context-menu-browser-images.md) | Implemented (2026-08-12) |
| 39 | [Midtrans QRIS Subscription Payments (Phase 2)](./2026-08-18-adr39-midtrans-subscription-payments.md) | Implemented (2026-08-18) — `docs/plans/_done/done-plan-todo.md` C3.1 |
| 40 | [Multi-Terminal Peer Model](./2026-08-20-adr40-multi-terminal-peer-model.md) | Implemented (2026-08-20) |
| 41 | [App Lifecycle, Device Onboarding, Dynamic Topology Workspaces, and Two-Layer Gated Home (Tier & RBAC)](./2026-08-28-adr41-app-lifecycle-device-onboarding-topology-home-gating.md) | Accepted (2026-08-28) |
| 42 | [Website Admin Dashboard & User Dashboard (Subdomain Architecture)](./2026-08-28-adr42-website-admin-and-user-dashboard.md) | Partially Implemented (2026-08-28) |
| 43 | [Cloud Sync Performance & Scale-Out Roadmap](./2026-09-02-adr43-cloud-sync-performance-scaleout-roadmap.md) | Implemented (D1–D4, D7, D9-ready) |
| 45 | [Topology Semantic Contract v2 — Endpoint Predicates, Kind Registry, Deliberate Cold Start, and Theme Parity](./2026-09-02-adr45-topology-semantic-contract-v2.md) | Accepted — §1–§3, §4.1, §5, §4.2 storage + IPC + migration function, §4.3 ordering rule + backend parity implemented (2026-09-02); §4.2 UI swap and §4.3 checklist UI proposed |
| 46 | [Topology Revision History, Change Notes, and Draft Restore](./2026-09-07-adr46-topology-revision-history-and-restore.md) | Accepted (2026-09-07) — Phase 1 complete (racing-publishes gate met); Phase 2 complete 2026-09-08. Amended 2026-10-07. |
| 47 | [Scoped Authorization — Role Assignments with Explicit Scopes](./2026-09-07-adr47-scoped-authorization-assignments.md) | Accepted (2026-09-07, sole-maintainer ruling — all five recommendations adopted: `role_assignments` table, single scoped choke point, downward-only inheritance, key-set custom roles, org-wide backfill) — assignment model built across slices (scope axis 94e8a100, scoped pairs 8c0ae0b4, staff UI 7f7d4ec4, choke-point gate 453c629f); gates §B entitlements, audit baseline, Phase 3 roles |
| 48 | [Location Timezone Representation & as_of Semantics](./2026-09-09-adr48-timezone-representation.md) | Implemented (accepted 2026-09-09) |
| 49 | [Headless Command Bridge — Moving Command Bodies into crates/kasirmu-bridge](./2026-09-11-adr49-headless-command-bridge.md) | Accepted (2026-09-11) — desktop built; the tablet migration has largely LANDED (53/60 command files delegate). Amended 2026-10-07. |
| 50 | [Sync Authentication Hardening (token refresh, gating, terminal credentials)](./2026-09-11-adr50-sync-auth-hardening.md) | Accepted (2026-09-11) - partially implemented |
| 51 | [Sealed Settings Ingest Policy — One Funnel for Every Untrusted Settings Lane](./2026-09-11-adr51-sealed-settings-ingest-policy.md) | Accepted (2026-09-11) |
| 52 | [Tracked Settings Funnel Refuses Cleartext Credentials](./2026-09-12-adr52-tracked-settings-funnel-refuses-cleartext-credentials.md) | Accepted (2026-09-12) |
| 53 | [The UI Vocabulary Boundary — what the application layer may say about a renderer](./2026-09-15-adr53-ui-vocabulary-boundary.md) | Adopted (2026-09-15) — Option A implemented as rule ui-framework-vocabulary at 0ca2c0f27, landing at zero findings with no baseline; the Option A premise was corrected ~22:55, see Correction. **Row added 2026-09-23 (C30): it was missing from this hand table while existing on disk and in the generated index** |
| 54 | [Google Sign-In — web sign-in/sign-up and desktop setup-wizard account linking](./2026-09-19-adr54-google-sign-in.md) | Proposed (2026-09-19) — PARTLY LANDED: §2.5 desktop loopback+PKCE is implemented; §2.4 web redirect is not. Amended 2026-10-07. |
| 55 | [One Server Origin — the compiled list, the fallback pair and the allowlists that must agree with it](./2026-09-19-adr55-server-origin-model.md) | Implemented (2026-09-19) — resolver, literal collapse, drift gate, attestation (endpoint and client) and the boot-time cascade all shipped |
| 56 | [First-Run Provisioning — identity-first onboarding, one provisioning transaction, and the retirement of the multi-boolean boot gate](./2026-09-21-adr56-first-run-provisioning.md) | Partially implemented (2026-09-21; re-audited 2026-09-22) — §2.1, §2.2, §2.5, §2.6, §5 and the `local` tier of §2.3/§2.4 shipped; §2.3's `identify` leg (linked tier) still pending |
| 57 | [Client Tamper Resistance Without Play Integrity — signature pinning, a bounded grace ceiling, and server-side detection](./2026-09-21-adr57-client-tamper-resistance.md) | Proposed (2026-09-21) — part implemented, part to build |
| 58 | [Pre-Expiry Re-Authentication, Manual Revocation, and the Locked State](./2026-09-21-adr58-online-licence-heartbeat-and-revocation.md) | Implemented, with one residual (2026-09-21; re-audited 2026-09-22, re-verified 2026-10-11) — Revoked state, session lock, export twin command, ride-along, per-device renewal refusal and the Rust-side pre-expiry re-auth shipped; §2.6 is reachable (`RevokedScreen.tsx` calls `exportDataWithoutSession`) |
| 59 | [Regional Topology and Modular Delivery — market scope on the Legal Entity, residency on the Organization, and the built-vs-module seam](./2026-09-21-adr59-regional-topology-and-modular-delivery.md) | Proposed (2026-09-21) — region field, admin route and audit trail shipped; topology and modules not |
| 60 | [Orientation & Adaptive Layout Strategy — the hybrid ladder (shell media queries, container queries, a declared escape hatch, and a walker gate)](./2026-09-21-adr60-orientation-and-adaptive-layout-strategy.md) | Implemented (2026-09-21) — all four tiers landed and gated; 7 sheets migrated |
| 61 | [Architecture Boundary Rule Tiers — a named rule for re-export-only edges and a governed expiry](./2026-09-28-adr61-architecture-boundary-rule-tiers.md) | Implemented (2026-09-28) — the core-type-shim rule, the quarter-renewal invariant, the baseline re-tier, the currency edge closure and all seven type-shim edges closed and the baseline emptied to 0 tracked findings |
| 62 | [Module Seam Taxonomy — command contributors, projection subscribers, and the reporting-facade exception](./2026-09-30-adr62-module-seam-taxonomy.md) | Accepted (2026-09-30) — the taxonomy is written and grounded in the Phase 0 handler census; the enforcing gate IS BUILT (`scripts/verify/verify-namespace-governance.py` Rule 2, registered as `namespace-governance`). Amended 2026-10-07. |
| 63 | [The EventSink Seam — grading R10 #3 with a rule that arrived at zero](./2026-10-01-adr63-event-sink-seam.md) | Implemented (2026-10-04) — rule `event-sink-seam` landed at zero findings with no baseline; the four remaining raw-handle broadcasts were routed through BridgeCtx::emitter; R10's other three invariants disposed of by measurement (D6) |
| 64 | [The Tender Vocabulary and the Offline Tender State — one classification per payment, and no electronic tender settles on trust](./2026-10-02-adr64-tender-vocabulary-and-offline-tender-state.md) | Proposed (2026-10-02) — TO BUILD except D4's vocabulary, which SHIPPED (`20261018_gateway_status_adr64_vocabulary.sql`). Amended 2026-10-07; §1 measurements taken on branch `0.0.41` |
| 65 | [The Compliance Chain — where fiscal integrity attaches, and the three seams a second market will exercise](./2026-10-02-adr65-compliance-chain.md) | Proposed (2026-10-02) — the anchor point is decided and D2 forbids building the chain before a market mandates it; the four acceptance rows in §3 are unproven |
| 66 | [Centralized Topology Authoring — desired-state authority, signed-revision contract, multi-store eligibility](./2026-10-22-adr66-centralized-topology-authoring-authority-model.md) | Ratified (2026-10-22) — D1–D5 ratified; the cloud authors desired state and the terminal's SQLite stays authoritative at runtime (invariant I1). Added to this table 2026-10-24, having been absent since it was ratified |
| 67 | [The core-size ratchet — what it can and cannot measure, and the ruling it needs](./2026-10-24-adr67-core-size-ratchet-measurement.md) | D2 implemented (2026-10-24, `4054871f9`) — the single crate-wide ceiling is now accompanied by a `core::db` budget (67.7% of the measure, immovable) and a modularity budget (32.3%), and **both are graded**; D1 (stop routine raises) and D3 (extract `topology.rs` on its next edit) await a ruling |
| 68 | [Course Firing Architecture — Cart Pre-Checkout Persistence vs KDS Event Pipeline](./2026-11-10-adr68-course-firing-architecture.md) | Accepted (2026-11-13) — Option 1 adopted and implemented; coursing_status added to CartLine in foundation/cart.rs and synced via set_line_course_scoped |
| 69 | [The cloud owns the drain — queued terminal sales materialize at push, not in a later sweep](./2026-12-08-adr69-cloud-owns-the-drain.md) | Accepted (2026-12-08) — D1–D5: the cloud materializes the queue inside the push transaction, idempotent on the terminal's sale id, through the same materializer REST uses. Decides ARCH-01's shape; implementation is post-freeze (§6), so the finding stays open |
| 70 | [PIN length is remembered per device, never asked of the server](./2026-12-14-adr70-pin-length-remembered-per-device.md) | Accepted (2026-12-14) — Option D: the pad auto-submits only at a length this device saw succeed for that username, and an explicit Confirm button covers the unknown case; a rejection clears the hint so a PIN that grew is never trapped |
| 71 | [The merchant's location is the install's primary, and the shell's placeholder defers to it](./2026-12-14-adr71-merchant-location-is-primary.md) | Accepted (2026-12-14) — provisioning demotes the untouched install placeholder and promotes the location it creates; a new migration repairs installs already provisioned, and a missing session token is now stated instead of rendered as an empty list |
| 72 | [A licence verdict names where to act, and the shell opens it in the browser](./2026-12-15-adr72-licence-verdict-opens-the-dashboard.md) | Accepted (2026-12-15) — the boot badge, the workspace notice and the Settings empty state all hand off to `{origin}/{locale}/login?next=/{locale}/account`; the `unknown` verdict stays inert, and the badge keeps its pill shape with a role, a tab stop and both activation keys |
| 73 | [A split sale's `sales.payment_method` is a marker, and each split carries the rail](./2026-12-24-adr73-split-sale-payment-method.md) | Accepted (2026-12-25) — owner ruling for Option A (marker + split decomposition, D1–D4), rejecting the dominant-rail and new-column options; implemented `83ca46db1` (`stamped_method` at all four doors), `MOBILE-SPLIT-TENDER-MARKER-01` CLOSED |
| 74 | [A reprinted receipt prints the tenders it recorded, or says it cannot](./2026-12-24-adr74-reprint-prints-the-tenders-it-recorded.md) | Accepted (2026-12-25) — owner ruling; D2 paper-only interim landed `c0c14c6f8` (REPRINT stamp + honest "tenders unavailable" line, never a fabricated full-total row), D3 read-only `SaleDetail.payments` path scheduled Wave 3 slice 1a; `REPRINT-FABRICATES-TENDER-01` PARTIAL |
| 75 | [A legacy token's full access is a loopback fact, not a cloud one](./2026-12-24-adr75-legacy-token-full-access-is-loopback.md) | Accepted (2026-12-25) — owner ruling; D2 mount-declared tenancy enforced `af73d25e2`: a `permissions: None` token keeps full WRITE on loopback and is refused every non-GET on the multi-tenant cloud mount; the four API-*.NO-PERMISSION/LOCALAPI-TOKEN-NO-SCOPE findings are PARTIAL (mint-scope endgame remains) |
| 76 | [A loyalty point is a store-currency minor unit, and a redemption names its rate](./2026-12-24-adr76-a-loyalty-point-is-store-currency.md) | Accepted (2026-12-25) — owner ruling, Option A with truncate rounding: store-currency denomination with conversion at earn and redeem (fail-closed on a missing rate), an additive `loyalty_accounts.currency` migration backfilled as the store currency, and the pinned sale-currency ledger note kept; implementation scheduled Wave 3 slice 5 (2027-02-01–05) and still needs its own per-migration approval, finding OPEN until D1–D4 land |
| 77 | [A total names one currency — aggregates group, they never add across currencies](./2026-12-24-adr77-a-total-names-one-currency.md) | Accepted (2026-12-25) — owner ruling, Option A: aggregates group by currency (conversion, if ever shown, is a dashboard presentation choice on top) behind `SHIFT-DRAWER-CURRENCY-MIX-01` and `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01` (no migration for the drawer, DTO changes for both), mixed-currency shifts shown rather than filtered, per-currency rows and their sums pinned; implementation scheduled Wave 3 slices 1b (2027-01-04–08) and 2a (2027-01-11–15), both findings OPEN until D2/D3 land |
| 78 | [A merged stock delta is deduped by its payload, not by its winner id](./2026-12-24-adr78-stock-delta-effect-keys.md) | Accepted (2026-12-25) — owner ruling, Option A implemented (`7c5f91f0f`): a merged stock payload is receipt-keyed by its payload hash on the receiving side (no wire or schema change), so a redelivered merge cannot re-add its own deltas; the winner id stays fresh (a pin forbids making it deterministic) and flat deltas keep no key. `SYNC-DELTA-NO-EFFECT-KEY-01` is PARTIAL |
| 79 | [Phase 0 gate rulings G5-G8 and ARCH-01 - formats versioned, pilot platform declared](./2026-12-25-adr79-phase0-gate-rulings-g5-g8-arch01.md) | Accepted (2026-12-25) — owner rulings: envelope v2 with key-id, passphrase recovery bundle, kasirpkg v3 with roles, incremental PG migrations with the pilot cloud schema declared frozen meanwhile, wired updater rollback with drill, iOS out for beta, signing as pilot-entry gate, Android sideload/closed track declared, CLI internal-only for beta, plugin signing required for non-bundled plugins; ARCH-01: enrich the producer, materialize on PG only, refund-before-sale retryable, no pilot backfill, slices 2-4 post-freeze. Implementation slices follow; none claimed done |
| 80 | [Phase 0 G3.6 — platform-sync is canonical; core sync_client and LAN are frozen](./2026-12-25-adr80-phase0-g3-6-sync-canonicality.md) | Accepted (2026-12-25) — owner declaration: new sync behaviour only in `platform/sync`; core `sync_client` frozen (bugfix/compat only, no new callers); `kasirmu-lan` bounded to its KDS forwarder role and frozen; mobile onto the canonical engine is Phase 2; breaking sync wire/format changes keep the previous form readable for at least six months. No code moves under this record |
| 81 | [Entitlement is the verified licence payload, never the row](./2026-12-26-adr81-licence-entitlement-is-the-verified-payload.md) | Accepted (2026-12-26) — owner ruling: derive entitlement from the signed payload at read time; bind tier_key/expires_at to it; on mismatch degrade to free with revalidation, never block selling; refresh may write status only; support writes must re-sign |
| 82 | [Gift-card redemption is a settlement operation, not a standalone debit](./2026-12-26-adr82-gift-card-redemption-is-settlement.md) | Accepted (2026-12-26) — owner ruling: debit, ledger row, tender row and sale finalize in one transaction; cap re-derived from the sale; real open sale required; legacy lane refuses gift cards; refunds credit the card in the refund transaction |
| 83 | [Production posture fails closed](./2026-12-26-adr83-production-posture-fails-closed.md) | Accepted (2026-12-26) — owner ruling: admin key and RLS posture are mandatory regardless of OZ_PRODUCTION; explicit loud escape hatches only; OZ_PRODUCTION keeps environment-shaped behaviour; ops sets the flag and verifies /health |
| 84 | [Unified threat model](./2026-12-26-adr84-unified-threat-model.md) | Accepted (2026-12-26) — records implemented posture: actors, boundaries (IPC, settings ingest, sync, licence, web BFF, CI signing, at rest, audit), residual risks and open questions |
| 85 | [LAN trust model](./2026-12-26-adr85-lan-trust-model.md) | Accepted (2026-12-26) — PSK is the shop boundary, Noise XXpsk3 only, identity asserted then bound, rotation is revocation; per-terminal identity open |
| 86 | [TLS and transport policy](./2026-12-26-adr86-tls-transport-policy.md) | Accepted (2026-12-26) — no silent downgrade: require_tls tri-state fail-closed, migration 421 same-domain https, plain http loopback-only, HSTS both hosts |
| 87 | [The local API becomes a scoped integration surface](./2026-12-29-adr87-local-api-scoped-integration-surface.md) | Accepted (2026-12-29) — owner approved Phase 1 + Phase 2: sales/refunds/stock/daily read endpoints (daily local-only via new SCOPE_LOCAL), named store-bound API keys (IPC-only mint, rotate revokes all), write-scope census with 10 grantable ops and 3 new keys granted to no staff preset, scope replaces the install-secret admin factor, mint allowlist, legacy sunset stages A-C deciding ADR-75 §5; LAN/webhooks Phase 3. Landed 2026-12-29: slices 1–7 — D7 keys, D6 write map (census 22), D8 mint allowlist + integration presets + `images:batch` alias, D1 lists, D2 stock, D3 daily summary / SCOPE_LOCAL, D4/D5 named keys incl. IPC doors and Settings UI, scope replaces the admin factor, unified mint with dashboard default, slice 7 OpenAPI auth extensions + EXTENDING recipes, final verification `bf707be82`; cloud-only auth extensions landed 2026-12-30 (19-op census: tenant-bearer/provider-signature/admin-key/public) |
| 88 | [Local API LAN exposure](./2026-12-29-adr88-local-api-lan-exposure.md) | Accepted (2026-12-29) — owner queued ADR-87 Phase 3 with defaults presented without objection: keys-only TLS listener on separate toggle/port 3100, entered private-IP bind, self-signed rcgen identity with fingerprint pairing (ADR-86 pinning exception), MountSurface enum, admin/mint omitted by construction, peer-IP rate limiting ignoring XFF, opt-in discovery, never merged with the Noise PSK channel; tier default LAN read every paid plan / LAN write Pro+ (commercial, vetoable); implemented 2026-12-29/30 through Slice 6 plus Slice 8 verification (listener, tier gate, desktop doors/boot auto-start, Settings LAN panel, restart on store switch/rotation, anchor/leaf identity with recipe E2E; EXTENDING §7.8), user-reachable, default-off; Slice 7 opt-in mDNS discovery landed 2026-12-30 (default off, independent toggle, `_kasirmu-api._tcp` only while LAN runs, TXT `v=1` + `fp` fingerprint prefix, not authentication); final verification 2026-12-30 recorded in the ADR (scoped suites green, `kasirmu-local-api` coverage below its floor on per-crate measures, canonical workspace pair owed) |
| 89 | [Local API outbound webhooks](./2026-12-29-adr89-local-api-outbound-webhooks.md) | Accepted (2026-12-29) — owner queued Phase 3 with defaults presented without objection: v1 sale.completed/sale.voided/refund.created/ping, transactional store-DB outbox capture with origin suppression, global registry with sealed secret, public-HTTPS vs explicit private destination classes, timestamped HMAC v1 signing, 7-day retry with dead-letter, IPC-only CRUD, pause-not-delete on lapse; tier default Pro+ caps 5/20 (commercial, vetoable); implemented 2026-12-29/30 (registry, sealed secret, destination validation, doors, tier cap, capture schema/seats, sender + delivery engine with leases/backoff/dead-letter, desktop daemon spawn polling every 15 s, real IPC ping, delivery-log/requeue doors, Settings panel) — a stock install delivers captured events while the app runs; final verification 2026-12-30 recorded in the ADR (scoped suites green, residuals and coverage-floor shortfall named there); post-verification closures 2026-12-30: `X-OZ-Store-Id` authoritative binding (§8), disabled-interval no-backfill ledger, 30-day terminal-row pruning, v1.1 stock/product events with landed E2E pair, disabled-interval credential strip |
| — | [BRIDGE-7 — the hardware commands take a session but name no permission](./2026-10-23-bridge7-hardware-permission-gap.md) | Closed (2026-11-10) — Option B adopted and shipped; `print_kasbon_settlement_slip_scoped` gated on `receivables:view` permission |

## Research notes

- [Global Kernel and Region Packs — strategy note](./2026-10-02-global-kernel-and-region-pack-strategy.md) — the demoted ADR-64 draft; decides nothing, defers to ADR-59
- [On-Device ML for Demand Forecasting](./2026-07-20-ai-demand-forecasting-research.md)
- [Cloud Warehouse Analytics Export](./2026-07-20-cloud-warehouse-analytics-research.md)
- [CRDT-Based Conflict-Free Replication](./2026-07-20-crdt-sync-research.md)
- [Voice-Controlled Checkout Research](./2026-07-20-voice-controlled-checkout-research.md)

## Phased implementation docs

- **Sync:** [Phase 1 diagnostics](./2026-08-09-local-sync-phase1-diagnostics.md),
  [Phase 2 startup](./2026-08-09-local-sync-phase2-startup.md),
  [Phase 3 Tauri diagnostics](./2026-08-09-local-sync-phase3-tauri-diagnostics.md),
  [Phase 4 verification](./2026-08-09-local-sync-phase4-verification.md),
  [isolated E2E harness](./2026-08-09-local-sync-isolated-e2e-harness.md),
  [status/retry](./2026-08-09-local-sync-status-retry.md),
  [auth hardening / ADR #50](./2026-09-11-adr50-sync-auth-hardening.md),
  [plan gating](./2026-08-09-sync-plan-gating.md)
- **Topology:** [Phase 1 branch persistence](./2026-08-09-topology-phase1-branch-persistence.md),
  [Phase 2 KDS source parity](./2026-08-09-topology-phase2-kds-source-parity.md),
  [Phase 3 semantic wire parity](./2026-08-09-topology-phase3-semantic-wire-parity.md),
  [Phase 4 runtime compiler](./2026-08-09-topology-phase4-runtime-compiler.md),
  [Phase 5 cycle validation](./2026-08-09-topology-phase5-cycle-validation.md),
  [Phase 6 legacy wire hardening](./2026-08-09-topology-phase6-legacy-wire-hardening.md),
  [Phase 7 KDS runtime consumer](./2026-08-09-topology-phase7-kds-runtime-consumer.md),
  [Phase 8 KDS fan-out](./2026-08-09-topology-phase8-kds-fanout.md),
  [Phase 9 stock routing](./2026-08-09-topology-phase9-stock-routing.md),
  [Phase 10 multi-warehouse allocation](./2026-08-09-topology-phase10-multi-warehouse-allocation.md)

## Trial & Billing Path — Cross-Reference

The trial lifecycle, license activation, and payment webhooks span four ADRs.
This table summarizes each ADR's implementation status and deviations from
the original design, so a reader can trace the shipped behavior back to the
authoritative record.

| ADR | Title | Status | Deviations from Original Design |
|-----|-------|--------|--------------------------------|
| [#5](./archived/2026-07-10-subscription-tier-entitlement.md) | Subscription Tier & Entitlement Architecture | Superseded for tier lineup/quotas by `subscription-tiers.md`; mechanism still valid | Tier lineup updated to Free · Plus · Pro · Premium · Enterprise (ADR #5 had Free / Pro / Premium / Enterprise). Quota values migrated in `subscription.rs` (C0.1). |
| [#9](./2026-07-10-license-server.md) | License Server Architecture (PocketBase on Northflank) | Implemented (2026-07-15) | **Dev 1:** `/status` changed from `GET /{tenant_id}` to `POST` with `Authorization: Bearer` auth (avoids leaking api_key in URLs). **Dev 2:** `trial_registrations` schema updated with `tenant_id` relation and `macos`/`unknown` platform values. |
| [#23](./archived/2026-07-20-free-trial-lifecycle-and-license-activation-workflow.md) | Free Trial Lifecycle & License Activation Workflow | Re-scoped by `subscription-tiers.md` §4 | **Dev 1:** Segmented trials shipped (14-day Plus general / 14-day Pro restaurant-cafe / 30-day Pro enterprise-referral). **Dev 2:** Paddle `custom_data` contract documented (`email` + `bundle` + `phone`; vertical not carried). **Dev 3:** Hardware-fingerprint trial lock shipped end-to-end (`trial_registrations` + `POST /license/trial` + `enforceTrialLock` + client `get_hardware_fingerprint`). |
| [#39](./2026-08-18-adr39-midtrans-subscription-payments.md) | Midtrans QRIS Subscription Payments (Phase 2) | Implemented (2026-08-18) | **Dev 1:** Signature is plain SHA-512 (not HMAC-SHA512). **Dev 2:** Midtrans custom-field contract documented (`custom_field1` tier, `custom_field2` email, `custom_field3` period, `custom_field4` bundle). **Dev 3:** `custom_field3` period cross-checked against price map. **Dev 4:** Amount-authoritative tier resolution (amount → map lookup is primary; custom_field1 cross-checked). **Dev 5:** Failed-payment grace via `calculateGraceUntil`. **Dev 6:** Dedup by `transaction_id` only. **Dev 7:** Subscription-notification canonical string not implemented (falls through default branch). **Dev 8:** Webhook-minted key activation fast-path in `activate.go`. |

> The `subscription-tiers.md` source-of-truth spec (§4 trial strategy, §3
> quota matrix) and `docs/plans/_done/done-plan-todo.md` Phase C track the implementation details.

## Conventions

- Add new ADRs as `docs/decisions/YYYY-MM-DD-adrNN-<slug>.md` with a
  `Status:` line in the header; update this index when a new ADR lands.
- **The Status column's *status word* must match the ADR's own YAML frontmatter
  `status:`** — Proposed / Accepted / Approved / Implemented / Partially Implemented /
  Superseded / Re-scoped. What follows the word may be abbreviated, extended, or replaced
  by a link to a companion `*.status.md` (rows #19 and #20 do exactly that), but a cell may
  not silently change the verdict. Two live divergences were corrected on 08-09-26: #45
  opened its cell with "§1–§3, … Implemented (2026-09-02)" and dropped the "Accepted —"
  that begins its own frontmatter, making an accepted-with-work-remaining decision read as
  finished; and #39 said "Approved" in three places while its body lists D1–D4 all checked
  and `docs/plans/_done/done-plan-todo.md` records "Phase C complete. All items C0–C4.3 shipped". Its
  Go files exist (`apps/license-server/midtrans_checkout.go`, `midtrans_webhook.go`,
  `midtrans_webhook_test.go`, plus a smoke-verification record), so the record was updated
  to Implemented rather than the index being made consistently wrong.
  Until 08-09-26, 26 of the 41 rows
  showed `—`, and this page explained that away as "older ADRs predate the `Status:`
  convention". That explanation was false for all 26: every one of those files *does*
  carry a `status:` key in its frontmatter — #1, #2, #3 and the rest were marked
  `Implemented (2026-07-15)` while the index called them unknown. The cells were empty
  because nobody had filled them in, and the page then supplied a tidy reason for the
  gap. An invented explanation is worse than the gap: it stops anyone looking again.
  Re-derive the column with a script that reads the frontmatter, never by hand — and
  since 2026-09-24 one runs in every full local matrix:
  `.agents/skills/docs-auditor/scripts/check-adr-status.py` compares each row's status
  word against its file's frontmatter (check.sh step `adr status drift`, gates.json
  `adr-status`), so the next drift fails a gate instead of waiting for a re-audit.
  A third sweep on 23-09-26 caught three more cells trailing their frontmatter — #55 read `Accepted` while the decision had shipped as `Implemented`, and #56/#58 read `Proposed` while both frontmatters had been re-audited to `Partially implemented` on 2026-09-22 — and corrected them to match. The duplicate #43 rows were left as they are: the collision is documented at the top of this file and renaming either file would break the citations counted there.
- **On 23-09-26 the five future-dated records were re-dated to their authored dates.**
  ADRs #56–#60 had October-2026 prefixes and in-body dates no commit could produce;
  `git log -S` attribution pinned their authoring and every recorded event to 2026-09-21,
  so the files, status lines, the cells above and the in-body claims were corrected together
  (line counts preserved — cross-file line anchors still hold). The superseded labels live
  in git history; the method and the second, unfixed date cluster are recorded in
  `docs/records/audits/documentation-audit-23-09-26.md`.
- **`TODO.md` (the Phase A–D plan) no longer exists at the repo root.** It was moved to
  `docs/plans/todo.md` by `f3d9cca60` ("tidy up project root files into docs, dev, and
  scripts") — a pure rename, content intact, so every `TODO.md` C-phase citation went dead
  at once. Nine were still live across six docs on 08-09-26 and have been repointed. It now
  lives on as `docs/plans/_done/done-plan-todo.md`, archived after Phase A–D completed.
  **Do not confuse it with lowercase `todo.md`, which IS at the repo root** — tracked, and
  allowlisted there on 2026-11-09 as the owner's working weekly plan (`verify-root-policy.py`
  names it deliberately). An old note that says `TODO.md` means the archived plan; one that
  says `todo.md` means the live weekly plan.

---

> last audited 08-12-26 by docs-auditor
<!-- Audit stamp: 2026-12-08 (evening) · docs-auditor · status: ACCURATE AFTER REPAIR — 1 MAJOR
     (the ADR ceiling), 2 minor stale counts. The 10:58 stamp above was right when it was written;
     the tree moved underneath it the same evening, which is the whole content of this pass.
     MAJOR: the ceiling bullet said "#1–#68" while the table 111 lines below it listed **#69** and
     `docs/decisions/2026-12-08-adr69-cloud-owns-the-drain.md` existed on disk. This was not slow
     rot — the ceiling was corrected to 68 at 09:25 (`4cab3a449`) and ADR-69 landed at 23:40 in
     `26c0fd550`, which edited THIS FILE to add the #69 row and did not touch the ceiling line. So
     for fourteen hours this page contradicted itself, and its own re-derivation command
     (`ls docs/decisions/*adr*.md | sed ... | tail -1`) printed 69 the entire time. Now reads #1–#69
     and the decay list carries all five readings with the fourteen-hour gap named, because that is
     the strongest evidence the bullet will ever have for its own claim.
     MINOR 1: the hand-table bullet's "measured 2026-10-19: 57/57" is now 63/63. Re-derived by
     parsing the table's `^| N |` rows against frontmatter `num:` across every `.md` under
     `docs/decisions/` including `archived/`: 63 files carry a `num:` key, 63 numbered rows, 62
     distinct numbers, #43 the only duplicate. The method the bullet names NOW reproduces the count,
     which is worth saying explicitly because the bullet exists to record that it once did not.
     MINOR 2: the same bullet's "57 of the 79 top-level decision files" — the directory holds 86
     record files plus this README (87 `.md`). Restated as 63/63 against the whole directory.
     VERIFIED AND LEFT ALONE, because it is exact and load-bearing: "Seven numbers are unused —
     #16 and #24–#29". Re-derived by frontmatter `num:` across all 86 records — unused is exactly
     `{16, 24, 25, 26, 27, 28, 29}`, seven, no others. Also confirmed: max `num:` is 69; #43 is
     claimed by exactly `2026-07-24-react-only-decision.md` and
     `2026-09-02-adr43-cloud-sync-performance-scaleout-roadmap.md`; the BRIDGE-7 row is the only
     `—` row; `check-adr-status.py` → "0 status drift finding(s) and 0 unlisted record(s) across 63
     hand-table row(s)"; every row's link target resolves, including the two `archived/` rows.
     NOT MEASURED: whether each ADR's own status line is accurate beyond the automated check (that
     is the per-record question, and six records in this directory now carry their own stamps from
     this campaign), and whether the CODE matches each decision. The `#43` count in its own bullet
     is deliberately left unpinned — the bullet says so and this pass agrees: it moved from 37 to 26
     to 28 (`git grep -o 'ADR #43' -- '*.md' | wc -l`, run AFTER this stamp was written, which is
     itself part of the point — the count moves when the sentence discussing it is edited). -->
