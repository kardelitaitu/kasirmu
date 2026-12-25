---
num: 75
area: api
title: "ADR-75: A legacy token's full access is a loopback fact, not a cloud one"
status: ACCEPTED (2026-12-25) — owner ruling; D2 enforcement landed (`af73d25e2`), mint-scope endgame still open
---

# ADR-75: A legacy token's full access is a loopback fact, not a cloud one

**Status:** ACCEPTED (2026-12-25) — owner ruling. D2 enforcement landed `af73d25e2`: non-GET requests from a legacy (`permissions: None`) token are refused on multi-tenant mounts, loopback full access unchanged. What remains open is §5's endgame (scoped-by-default minting), which this ADR deliberately did not decide. The sections below are the record as proposed; this line and §6 carry the outcome.
**Date:** 2026-12-24
**Recorded against:** branch `0.0.43` (freeze window to 2026-12-31)
**Owner:** API/cloud lane after the ruling
**Related:** `API-SALE-WRITE-NO-PERMISSION-01`, `API-SALE-VOID-NO-PERMISSION-01`, `API-TOPOLOGY-PUBLISH-NO-PERMISSION-01`, `LOCALAPI-TOKEN-NO-SCOPE-01`, `API-WRITE-READ-TIER-01` (`docs/records/findings/audit-open-findings.md`), `crates/kasirmu-api/src/read_tiers.rs:267-296`, `crates/kasirmu-local-api/src/lib.rs:418-425`, `apps/cloud-server/src/main.rs:966`
**Tags:** api, tokens, tenancy, permissions, cloud, freeze

---

## 1. Context

Two mounts serve the same router: the local API binds loopback
(`crates/kasirmu-local-api`, mint path at `lib.rs:418-425`) and the cloud server mounts
`kasirmu_api::router(api_state)` (`apps/cloud-server/src/main.rs:966`) multi-tenant. A token
minted by the local door carries **no `permissions` claim** — deliberately, because on a
loopback-only bind "the operator is the tenant". The read-tier middleware then treats a token with
`permissions: None` as legacy-full (`read_tiers.rs:267-274`), and its write refusal only fires for
tokens that *carry* a claim list (`:283-296`). So on the loopback mount the model is coherent, and on
the cloud mount the same token books sales at caller-chosen prices
(`create_sale` at `routes/sales.rs:275` never reads the claims), flips sale status
(`update_sale_status`, `:449`), and publishes topology (`routes/topology.rs:598`) with no permission
at all — while the in-app twins require `SALES_PROCESS` + `SALES_OVERRIDE_PRICE`, `SALES_VOID`, and
`TOPOLOGY_WRITE` (`crates/kasirmu-bridge/src/pos/checkout.rs:454`,
`crates/kasirmu-bridge/src/void.rs:56`, `crates/kasirmu-bridge/src/topology/commands.rs:547`).

The four findings that collect here (`API-SALE-WRITE-…`, `API-SALE-VOID-…`,
`API-TOPOLOGY-PUBLISH-…`, `LOCALAPI-TOKEN-NO-SCOPE-01`) are one decision wearing four names: what
does "no permissions claim" mean, and on which mount?

## 2. The decision

**D1 — Full read stays full read.** A legacy token may read on every mount. Reads do not move money
or state, and the loopback premise (the operator IS the tenant) is honest for reads.

**D2 — A legacy token is full-write ONLY on a loopback mount.** The mount declares its tenancy:
`AppState` gains a `multi_tenant` flag (or the router gains a `router_multi_tenant` constructor),
set true by the cloud server and false by the local API. `read_gate_middleware` then refuses every
non-GET from a `permissions: None` token when the mount is multi-tenant — `403 insufficient_scope`,
body naming "this mount needs a scoped token" — keeping the terminal memo channel exception exactly
as `API-WRITE-READ-TIER-01` defined it. No route-by-route checks, no second authority: the mount is
the fact the loopback premise was silently assuming.

**D3 — The scoped path stays the privileged path.** A token that names permissions keeps its current
behaviour (map lookup, 403 on unmapped non-GET), so the ruling takes nothing from scoped clients and
gives them the write routes they already use.

**D4 — Pins are per mount.** Two tests: the multi-tenant mount refuses `POST /api/v1/sales`,
`PATCH /api/v1/sales/{id}/status` and `POST /api/v1/topology/publish` from a legacy token, naming the
scoped-token remedy; the loopback mount still accepts the same three from a legacy token (unchanged
behaviour, pinned so D2 is not "fixed" into breaking the operator tier).

## 3. Options considered

**A — Mount-scoped enforcement (recommended).** D1–D4. Keeps the loopback contract that today's mint
path documents, closes the cloud hole with one flag and one middleware branch, and leaves the four
findings resolvable by one post-freeze change.

**B — Legacy tokens are read-only everywhere.** Simpler to state, but it breaks the local operator
tier (the local API's whole write surface runs on legacy tokens) with no migration story inside the
freeze. Rejected for this window; acceptable later if the mint door starts writing scoped tokens.

**C — Per-route gates only.** Rejected on measurement already in the register: behind the read-tier
middleware a per-route check for a legacy token is unreachable (there is no claim to check), and for
a scoped token it duplicates the map. It treats a mount question as a route question.

## 4. Consequences

- Cloud tokens that were minted by the local door stop writing; they must be re-minted with scopes.
  That is the intended direction, but it is a breaking change for any external integration and the
  ruling must say so out loud.
- `AppState` (or the router signature) grows one field/constructor; both mounts and both shells'
  tests take it.
- The four findings collapse into one implementation commit plus its two pins; the register entries
  should then be closed together, naming this ADR.

## 5. What this ADR does NOT decide

- Whether the local mint door should start writing scoped tokens by default (the real endgame; it
  needs its own decision because it changes every local integration).
- Whether an unscoped token's *tenant* should be derivable at all (the authenticating question is
  the same one `SYNC-APPLY-IGNORES-ITEM-TENANT-01`'s residual records).
- Any rate limiting, expiry policy or audit of mint calls.

## 6. Status of the underlying findings

All four are **PARTIAL** (2026-12-25, `af73d25e2`): D2+D4's mount-scoped refusal landed;
loopback legacy write/read and the mint-scope endgame (§5) remain. This ADR remains the
record of why "add a permission check to the route" is the wrong shape.
