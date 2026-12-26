---
num: 66
area: topology
title: "ADR-66: Centralized Topology Authoring — Desired-State Authority Model, Signed-Revision Contract, and Multi-Store Eligibility"
status: Ratified (2026-10-22) — ratifies D1–D5 and establishes the architectural contract for docs/plans/_done/done-plan-topology-web-authoring.md
---

# ADR-66: Centralized Topology Authoring

**Status:** Ratified (2026-10-22).
**Date:** 2026-10-22
**Recorded against:** branch `0.0.41`
**Related:** ADR-22 (topology builder), ADR-45 (semantic contract v2), ADR-46 (topology revision history and restore), ADR-47 (scoped authorization), `docs/plans/_done/done-plan-topology-web-authoring.md`
**Tags:** topology, sync, security, multi-store, authority, signing

> Cite this record by filename: `docs/decisions/2026-10-22-adr66-centralized-topology-authoring-authority-model.md`.

---

## 1. Context

In `kasir.mu`, store topology models cashier terminals, kitchen display systems (KDS), printers, barcode scanners, cash drawers, and warehouse allocation rules within a branch.

Previously (under ADR-22 and ADR-46), topology was authored exclusively on a single desktop or tablet terminal within the physical store (`ui/src/features/locations/TopologyScreen.tsx`), persisted into local SQLite (`topology_revisions` table, migration `20260915_topology_revisions.sql`). For a multi-store merchant (2 to 50+ branches), configuring devices and routing rules required physical presence at each store terminal.

[`docs/plans/_done/done-plan-topology-web-authoring.md`](../plans/_done/done-plan-topology-web-authoring.md) proposes centralizing authoring to the cloud dashboard (`dashboard.kasir.mu`). This raises fundamental architecture and security questions:
1. Does the cloud become the source of truth, or does the local terminal retain authority?
2. How are offline-first guarantees preserved when a branch loses internet connectivity?
3. Who is eligible to author topology on the web?
4. How are concurrent edits between cloud and terminal prevented?
5. How is cryptographic authenticity and non-repudiation guaranteed for published topologies?

---

## 2. Decisions (Ratified D1–D5 & Verified D6)

### D1 — Desired-State Authority Model (Model B)
* **Decision:** The cloud authors **desired state**; the physical terminal's embedded SQLite database remains **authoritative at runtime**.
* **Mechanism:**
  1. Web authoring produces a desired-state topology document.
  2. The cloud server validates the document against topology schema, invariants, and node quotas (`QuotaDimension::TopologyNodes`).
  3. The server signs the document with a dedicated topology private key and publishes a signed immutable revision (`revision = N + 1`, referencing `base_revision = N`).
  4. Terminals pull published revisions asynchronously, verify the signature against their trusted public key set, validate semantic sanity, and apply the revision atomically inside a single SQLite transaction.
  5. If validation fails or a signature is invalid, the terminal rejects the revision, logs the event, and continues operating with its last known good revision.
* **Invariant I1:** The till opens, transacts, prints receipts, and dispatches to KDS with zero network connectivity. Boot never waits on cloud availability.
* **Rejected:** Cloud as live runtime source of truth (Model A). Rejected because it violates local-first offline availability and expands the blast radius of a network disruption or bad cloud deploy to all tills simultaneously.

### D2 — Multi-Store Eligibility Gate
* **Decision:** Centralized web authoring is restricted to **multi-store tenants only** (Subscription tier **Pro and above**).
* **Ground Truth:** `SubscriptionTier` defines location allowances: Free: 1, Plus: 1, Pro: 2, Premium: 5, Enterprise: unlimited (`crates/kasirmu-core/src/subscription/tier.rs:20-39`).
* **Rationale:** The administrative benefit of centralized management scales with branch count. A single-store merchant carries 100% of the operational risk of remote topology publishing for zero organizational benefit.
* **Enforcement:** Tenants with max locations = 1 author topology locally; web authoring endpoints return `403 PlanGateExceeded`.

### D3 — Single-Writer Policy (Read-Only Terminal Editor)
* **Decision:** When centralized web authoring is active for a branch, the terminal-local editor becomes **read-only**.
* **Rationale:** Eliminates the two-writer problem, silent last-writer-wins clobbering, and the need for complex multi-way CRDT rebase engines on physical receipt/KDS routing topologies.
* **Mechanism:** The terminal UI displays the current topology graph, node status, and active revision number, but editing tools (add node, connect edge, delete, change settings) are disabled with a visual badge indicating *"Managed via Web Dashboard"*.

### D4 — Dedicated Signing Key & Cryptographic Rotation
* **Decision:** Revisions are signed with an Ed25519 private key dedicated solely to topology (`OZ_TOPOLOGY_PRIVATE_KEY` / `KASIRMU_TOPOLOGY_PRIVATE_KEY`), held outside the database in secure deployment environment variables.
* **Envelope Metadata:** Every revision carries:
  * `tenant_id`: Scoped tenant identifier.
  * `branch_id`: Targeted branch profile ID.
  * `revision`: Monotonically increasing revision integer.
  * `base_revision`: Predecessor revision for optimistic concurrency.
  * `key_id`: Identifier of the signing key (e.g., `key-2026-10-v1`).
  * `signature`: Base64-encoded Ed25519 signature over `(tenant_id, branch_id, revision, base_revision, payload_hash)`.
* **Key Rotation:** Key rotation is additive. Terminals carry a trusted key registry (`key_id` $\to$ public key). Publishing with a new `key_id` requires no emergency terminal updates or flag-day migrations.
* **Rejected:** Reusing the software license key (`OZ_LICENSE_PRIVATE_KEY`) or at-rest database master key. Coupling signing keys creates cross-domain blast radius.

### D5 — Step-Up Authentication & Blast-Radius Preview
* **Decision:** Publishing a topology revision from the web dashboard requires **PIN step-up authentication** by an authorized tenant manager or administrator.
* **Deviation (recorded 2026-12-26, TOP-PIN-01):** not yet enforced — the publish route checks the step-up PIN for non-blankness only and verifies it against no credential. Owner ruling 2026-12-22: keep D5, carry the real `users.id` on the dashboard session and verify against `users.pin_hash`; implementation is post-freeze. Until then D5 is a stated requirement, not a control.
* **Requirements:**
  1. **Blast-Radius Preview:** Before confirmation, the UI displays the diff: added/removed terminals, re-routed printers, and affected active terminals.
  2. **Audit Logging:** Every published revision records an immutable audit trail entry (`audit_log` table) capturing `actor_id`, `tenant_id`, `branch_id`, `from_revision`, `to_revision`, and `client_ip`.

### D6 — Branch ↔ Location Equivalence
* **Verified:** `semantic_branch_profile_id` binds `branch_id` directly to `store_profile_id` (location) across `foundation/src/topology.rs:138` (the definition), `crates/kasirmu-core/src/topology_tests.rs:439` (the unit case), and `crates/kasirmu-bridge/src/topology/persistence.rs:705` — the call, whose rejection message at `:723` is what refuses an unknown `store_profile_id`. *(Corrected 2026-12-08: the original cited a bare `persistence.rs:708`, which names two files, one of them 338 lines long.)* 1 Branch == 1 Store Location holds repo-wide.

---

## 3. Core Architectural Invariants

| ID | Invariant | Enforcement Mechanism |
|---|---|---|
| **I1** | **Offline Autonomy** | Local SQLite is system of record; terminal never blocks startup on cloud sync. |
| **I2** | **Atomic Application** | Revision apply executes inside a `rusqlite` transaction; statement failure triggers full rollback. |
| **I3** | **Monotonic Ordering** | Terminal verifies `revision > current_revision`; stale or replayed revisions are rejected. |
| **I4** | **Optimistic Concurrency** | Server checks `base_revision == current_db_revision`; conflicts return `topology-revision-conflict`. |
| **I5** | **Cryptographic Scoping** | Signature verifies `(tenant_id, branch_id)` binding; cross-tenant revision replay is impossible. |

---

## 4. Implementation Phasing

1. **Phase 0 (Complete with this ADR):** Architectural decisions ratified, D6 verified from codebase.
2. **Phase 1:** Extend `topology_revisions` table (`tenant_id`, `org_id`, `actor`, `key_id`, `signature`) and synchronize PostgreSQL schema twin in `init.pg.sql`.
3. **Phase 2:** Implement cloud server validation, signing, and revision plan generation (`kasirmu-cloud`).
4. **Phase 3:** Terminal replication client: pull, verify Ed25519 signature, atomic apply in `kasirmu-bridge`.
5. **Phase 4:** Web authoring UI in cloud dashboard with diff preview and PIN step-up modal.
6. **Phase 5:** Staged tenant rollout behind subscription plan gate (`Pro+`).

## 5. Implementation reality at 2026-12-08 — and the one place the code does not do what D4 says

The plan this ADR ratifies is `docs/plans/_done/done-plan-topology-web-authoring.md`, and that
plan's header reads **"COMPLETED & ACCEPTED. Phases 0-6 implemented and verified."** So this ADR
is no longer describing an intention; it is describing shipped code, and §4's phasing table
below is history rather than a roadmap. Phase 1 landed as
`crates/kasirmu-core/migrations/20261026_topology_revisions_metadata.sql`, whose own header names
this ADR and that plan.

**D4 is the exception, and it is the one decision whose deviation changes a security property.**

D4 (ratified) says revisions are signed with an **Ed25519** private key, that terminals "verify
the signature against their trusted public key set", that the key is named
`OZ_TOPOLOGY_PRIVATE_KEY` / `KASIRMU_TOPOLOGY_PRIVATE_KEY`, and that rotation is additive over a
`key_id` → **public key** registry. What shipped is **HMAC-SHA256** — a symmetric MAC:

- `sign_topology_revision_payload` and `verify_topology_revision_signature` in
  `crates/kasirmu-bridge/src/topology/revisions.rs` are `<Hmac<Sha256> as Mac>` implementations,
  and their doc comments say "(ADR-66 D4)".
- The API route's own module documentation says "HMAC-SHA256 signing (D4)"
  (`crates/kasirmu-api/src/routes/topology.rs`).
- `TrustedKeyRegistry` exists and is consulted per revision
  (`crates/kasirmu-bridge/src/topology/replication.rs:224`), but it holds **shared secrets**, not
  public keys.
- **The string `ed25519` does not occur anywhere in this repository** — not in Rust, not in a
  manifest, not in CI.

**Why that is a downgrade and not an implementation detail.** With HMAC, the verifier must hold
the same secret as the signer. Every terminal that can verify a revision can also mint one, for
any branch, and the server cannot distinguish its own signature from a terminal's. Context
question 5 asks how "cryptographic authenticity and non-repudiation" are guaranteed; a symmetric
MAC answers authenticity *between parties that already trust each other* and answers
non-repudiation not at all. I5's `(tenant_id, branch_id)` binding still holds — the canonical
payload at `canonical_topology_revision_payload` includes both — so the replay property survives;
what does not survive is the claim that a terminal's acceptance of a revision proves the server
produced it.

**The env names in D4 have no reader.** `OZ_TOPOLOGY_PRIVATE_KEY` and
`KASIRMU_TOPOLOGY_PRIVATE_KEY` return zero hits across the tree. The names the code actually
reads are `OZ_TOPOLOGY_KEY_ID` and `OZ_TOPOLOGY_SIGNING_KEY` (with `KASIRMU_TOPOLOGY_SIGNING_KEY`
as an alias) at `crates/kasirmu-api/src/routes/topology.rs:247` and `:251`. This is the
AGENTS.md §4 failure mode in a new place — a document naming the variable it proposed rather than
the one the tooling reads — and it matters here because the real key is **derived from
`OZ_API_SECRET`**, with a hardcoded fallback (`"dev-topology-signing-secret-key-32b"`, `:257`)
when that secret is empty. Two consequences worth stating plainly: there is no topology key
distinct from the JWT signing secret, so rotating the API secret silently invalidates every stored
signature; and a deployment that leaves `OZ_API_SECRET` unset signs with a key that is in this
file. (Production is protected by a different gate — `validate_production` fails closed on a
missing `OZ_API_SECRET` under `OZ_PRODUCTION=1`, AGENTS.md §4 — but nothing else is.)

**This ADR is not the place to fix that.** D4 as ratified is the correct design and the shipped
code is the deviation; recording it here so the next reader is not misled is the audit's job, and
choosing between "implement Ed25519" and "amend D4 to describe HMAC honestly" is an owner
decision. **Nothing in this section changes a rule, and no code was touched.**

**Smaller corrections made in the same pass:** the plan link in §1 was an absolute
`file:///c:/dev/kasirmu/...` URL — a Windows path that resolves nowhere on the current host and
also predates the plan corpus moving under `docs/plans/`; and D6's third coordinate cited a bare
`persistence.rs:708`, which names two files (one of them 338 lines long) and points three lines
past the binding it describes.

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: CORRECTED AND CONTRADICTED — 3 repairs,
     1 divergence recorded that the audit did NOT repair because repairing it means either writing
     Ed25519 or amending a ratified decision, and both are owner calls.
     THE DIVERGENCE: D4 (ratified) specifies Ed25519 with a dedicated private key and a
     `key_id` -> public key registry, for "cryptographic authenticity and non-repudiation". The
     shipped code is HMAC-SHA256 — `sign_topology_revision_payload` and
     `verify_topology_revision_signature` in `crates/kasirmu-bridge/src/topology/revisions.rs`, with
     `TrustedKeyRegistry` (`crates/kasirmu-bridge/src/topology/replication.rs:224`) holding shared
     secrets rather than public keys. `ed25519` occurs ZERO times in the repository. A symmetric MAC
     means every verifying terminal can forge any branch's revision, so the non-repudiation property
     Context question 5 asks about does not exist. I5's cross-tenant replay property does survive,
     because the canonical payload binds `(tenant_id, branch_id)`. §5 records this; nothing was
     changed in code.
     THE ENV NAMES: D4's `OZ_TOPOLOGY_PRIVATE_KEY` / `KASIRMU_TOPOLOGY_PRIVATE_KEY` have ZERO
     readers. The readers are `OZ_TOPOLOGY_KEY_ID` and `OZ_TOPOLOGY_SIGNING_KEY` (alias
     `KASIRMU_TOPOLOGY_SIGNING_KEY`) at `crates/kasirmu-api/src/routes/topology.rs:247` and `:251`,
     and the key is derived from `OZ_API_SECRET` with a hardcoded fallback at `:257`.
     REPAIRED: (1) the §1 plan link was an absolute `file:///c:/dev/kasirmu/...` Windows URL that
     resolves nowhere and predated the plan corpus move — now a relative link to
     `docs/plans/_done/done-plan-topology-web-authoring.md`; (2) D6's third coordinate named a
     bare file that resolves to two, and pointed three lines past the binding — it is now
     `semantic_branch_profile_id` at
     `crates/kasirmu-bridge/src/topology/persistence.rs:705`, with the rejection at `:723`;
     (3) §4's phasing was presented as pending work while Phase 1 had already shipped
     (`20261026_topology_revisions_metadata.sql`, whose header names this ADR) — §5 states it.
     RE-VERIFIED AND KEPT: D2's ground truth — the `SubscriptionTier` enum at
     `crates/kasirmu-core/src/subscription/tier.rs:20-39` really does document Free 1 / Plus 1 /
     Pro 2 / Premium 5 / Enterprise unlimited, matching the ADR exactly; `QuotaDimension::TopologyNodes`;
     `ui/src/features/locations/TopologyScreen.tsx`; `20260915_topology_revisions.sql` and the
     `tenant_id` column at `:75`; `semantic_branch_profile_id` at `foundation/src/topology.rs:138`
     and its unit case at `crates/kasirmu-core/src/topology_tests.rs:439`.
     NOT MEASURED: runtime behaviour of the replication path, and the plan's §8 acceptance commands.
     The plan's own claim of "COMPLETED & ACCEPTED" was read, not re-run. -->
> last audited 08-12-26 by docs-auditor
