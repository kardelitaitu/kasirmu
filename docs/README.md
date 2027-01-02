<!-- Audited — full stamp history: docs/records/audits/README-audit-stamps.md -->

# kasir.mu Documentation

> Created by the 2026-08-31 docs reorganization (`13b81cfa5`, reorg phase C — the
> "docs-auditor workflow" this line used to credit is not a GitHub workflow and never
> was; the name belongs to the audit skill). Directories are
> organized by function, not author. The [records index](./records/README.md)
> is the single entry point for ADRs, audits, and system analyses.

> **The documentation system — added 2026-12-07** ([plan and rationale](./plans/_active/plan-docs-system-and-budget.md)).
> Every `.md` under `docs/` (1,007 indexed of 1,269 tracked markdown repo-wide, re-derived 2026-12-25) is exactly one of four classes, and the class decides who
> may edit it and how:
>
> | Class | Home | Contract |
> |---|---|---|
> | **CLAIMS** — must be true | `architecture/` `guides/` `operations/` `security/` `legal/` `decisions/` | every count derived by command, never hand-restated |
>
> `decisions/` is the one hybrid home, by its own README's taxonomy: 45 `adrNN` decisions (72 numbered ADRs, 98 files incl. archived) that are
> eternal claims, beside 4 research notes and 19 phased-implementation docs that are dated
> investigations — their strength is their date, so read them as records wearing a claim's address.
> Verified coherent 2026-12-08: the research → ADR → implementation chain holds (`crdt-sync-research`
> → `adr for CRDT delta sync` → `platform/sync/src/{conflict.rs,crdt/,daemon.rs}`), and an exploration
> that never shipped (`voice-controlled-checkout`) is correctly still a research note, not a claim.
> | **IN FLIGHT** — owned work | `plans/{_active,_backlog,_done}/`, `specs/` | carries a lifecycle token; `done-` only when its acceptance ran and passed |
> | **RECORDS** — dated evidence | `records/{audits,findings,snapshots,benchmarks,releases,journal,campaigns,superseded}/` | append-mostly; never edited for accuracy |
> | **GENERATED** — never hand-edited | `records/README.md`, `src/`, [`architecture/codebase-map.md`](./architecture/codebase-map.md) | regenerate, don't edit; freshness is a check, not a promise (see the row below) |
>
> **Budgets — enforced by `scripts/checks/check-docs-budget.py` and `scripts/verify/verify-root-policy.py`** (steps
> `docs budget` and `root policy` in `scripts/check.sh`, and the `static-gates` job in CI). No
> tracked `.md` over 2,000 lines without a dated allowlist entry (AGENTS.md E4) — four are
> allowlisted as of 2026-12-25, each with its reason and its promise: the open-findings
> register, `operations/agent-gates.md` (line-pinned by five documents), the Manager-2
> campaign ledger, and `plans/_active/todo-bug-hunting-procedure.md`. (Journal parts 8/9
> left the list 2026-12-25 when the frozen parts were split under the cap.) The repo root holds only allowlisted tool contracts, the human entry
> points and the owner's `todo.md`; every other root-plan name was **removed** from the
> root-policy allowlist on purpose, so a plan file dropped back at the root fails the gate
> — which is exactly how `todo-pricing-model.md` was caught on 2026-12-08 and moved to
> `plans/_active/`. A closed, stamped record older than 90 days moves to
> `records/superseded/` with a date-prefixed 100% rename.
>
> **Where new docs go:** a claim → its subject directory · a plan → `plans/` with a token · dated
> evidence → the matching `records/` subfolder — then run
> `node scripts/dev/generate-records-index.mjs` and `node scripts/dev/generate-docs-index.mjs` (records first) and keep both `--check`s green. Both generators refuse unknown arguments (exit 2, nothing written) — a typo'd `--chek` fails instead of silently regenerating.

## Directory overview

| Directory | Purpose | Key files |
|-----------|---------|-----------|
| [`decisions/`](./decisions/) | Architectural Decision Records (ADRs) — numbered ADRs, research notes, phased implementation docs, and the implementation-status table | [`README.md`](./decisions/README.md) — status table with deviations |
| [`records/`](./records/) | **Records** — anything that was true on a date and is not a live claim. Holds the generated index plus lifecycle subfolders: `audits/` (audit reports), `superseded/` (retired docs, old plans, obsolete guides), `journal/`, `campaigns/`, `findings/`, `snapshots/`, `benchmarks/`, `releases/` | [`README.md`](./records/README.md) — generated, never hand-edited; [`audit-open-findings.md`](./records/findings/audit-open-findings.md) |
| [`specs/`](./specs/) | Design specs — what should exist. Three numbering schemes coexist here and two IDs are duplicated across `_active/` and `_done/`; the README explains all of it | [`README.md`](./specs/README.md) — layout, the `0043-`/`c1-`/`p1-` prefixes, and the known 0047/0049 collision |
| [`operations/`](./operations/) | Production runbook, deployment guides, platform build/test guides, and the agent operations handbook | [`runbook.md`](./operations/runbook.md) — unified Northflank deployment runbook; [`agent-gates.md`](./operations/agent-gates.md) — the ten pre-commit gates and their CI backstops, which AGENTS.md §2 cites by path but nothing linked to |
| [`security/`](./security/) | **Policy only** since 2026-10-02 — incident response, PCI-DSS, data residency. The 9 dated audits moved to [`records/audits/security/`](./records/audits/security/) | [`INCIDENT_RESPONSE.md`](./security/INCIDENT_RESPONSE.md), [`PCI-DSS_CHECKLIST.md`](./security/PCI-DSS_CHECKLIST.md), [`data-residency-and-retention.md`](./security/data-residency-and-retention.md) — all three named, because a runbook nothing links to is a runbook nobody finds |
| [`legal/`](./legal/) | Corporate and compliance documents, scoped by jurisdiction | [`README.md`](./legal/README.md) — jurisdiction index; [`id/`](./legal/id/) — PT Perorangan (Indonesia) |
| [`guides/`](./guides/) | Reference documentation — architecture, user/admin guides, whitepapers, roadmaps | [`developer/`](./guides/developer/) · [`platform/`](./guides/platform/) · [`product/`](./guides/product/) · [`user/`](./guides/user/) — 21 guides in four groups, the four subdirectories linked rather than the files individually; [`ARCHITECTURE.md`](../ARCHITECTURE.md) — at repo root, canonical since 2026-09-23 |
| [`architecture/`](./architecture/) | **Live design truth only** since 2026-10-02 — the canonical architecture document, the derived component map, the critical-path invariants and their enforcing tests, UX guidelines, module boot order and the namespace firewall/governance rules. The 11 dated plans, phase tickets, drafts and inventories moved to [`records/superseded/`](./records/superseded/) | [`ARCHITECTURE.md`](./architecture/ARCHITECTURE.md), [`codebase-map.md`](./architecture/codebase-map.md) — **GENERATED**, every workspace member with its purpose and dependency edges; regenerate with `python3 scripts/verify/verify-component-docs.py --write`, and `--check` fails when the file on disk stops matching the generator (run by `check.sh` and CI), [`CRITICAL_PATH_INVARIANTS.md`](./architecture/CRITICAL_PATH_INVARIANTS.md) — stock ≥ 0, sale total, refund ≤ settled, sync convergence, [`UX_GUIDELINES.md`](./architecture/UX_GUIDELINES.md), [`module-boot-sequence.md`](./architecture/module-boot-sequence.md), [`module-namespace-firewall.md`](./architecture/module-namespace-firewall.md), [`module-namespace-governance.md`](./architecture/module-namespace-governance.md) — all seven named so each is reachable from here |
| [`archived/`](./archived/) | A one-file **tombstone** — retired 2026-10-02. Its documents moved into `records/` (see the note below); the stub remains so older references still resolve | [`README.md`](./archived/README.md) |
| [`plans/`](./plans/) | Task lists with an acceptance command — how to build it and how to know it is done | [`README.md`](./plans/README.md) — the `_active` → `_done` lifecycle, and why the `done-`/`todo-` token is a tool contract checked by `check-dead-refs.py` |

> **Restructured 2026-10-02** (`docs/plans/_done/done-todo-docs-restructure.md` §5). This table is a **navigation
> surface**, so it now lists **only directories that exist**. Five struck-through `Removed
> 2026-10-02` rows had accumulated in it — `releases/`, `observability/`, `benchmarks/`,
> `audits/`, `archived/` — and were taken out: an index that grows a dead row per move stops
> being an index. The migration, once:
>
> | Retired | Now |
> |---|---|
> | `releases/` (10 files) | [`records/releases/`](./records/releases/) |
> | `observability/` (2) | [`records/audits/observability/`](./records/audits/observability/) |
> | `benchmarks/` (4) | [`records/benchmarks/`](./records/benchmarks/) |
> | `audits/` (14) | [`records/audits/`](./records/audits/) |
> | `archived/` (26 + 2 journals) | [`records/audits/`](./records/audits/), [`records/superseded/`](./records/superseded/), [`records/campaigns/`](./records/campaigns/) |
> | `coverage/` (1) | [`records/benchmarks/coverage-report-2026-07-20.md`](./records/benchmarks/coverage-report-2026-07-20.md) |
>
> `docs/archived/` survives as a **one-file tombstone** and is listed above for that reason.
> **The counts in the dated audit notes further down are historical and deliberately left
> unedited** — they record what those audits measured on their dates; do not read them as
> current.

## Quick links

- [ADR Index](./decisions/README.md) — all ADRs with statuses and deviations
- [Runbook (Northflank deployment)](./operations/runbook.md) — live config, env table, deploy
- [CI Pipeline](./operations/ci-pipeline.md) — job matrix, gate policy, local verification
- [PCI-DSS Checklist](./security/PCI-DSS_CHECKLIST.md) — compliance status
- [Data Residency & Retention](./security/data-residency-and-retention.md) — where data lives, retention schedule, deletion/export handling
- [Security Audit Completion](./records/audits/security/security-audit-completion.md) — final report
- [Architecture](../ARCHITECTURE.md) — system overview (canonical; the former `guides/` copy was merged into it 2026-09-23 and is now a pointer stub)
- [Extending kasir.mu](./guides/developer/EXTENDING.md) — scripting & integration surfaces (REST API, Lua plugins; CLI is internal-only for beta, ADR-79)
- [Quickstart](./guides/developer/QUICKSTART.md) — getting started

## Conventions

- **ADR naming (new records):** `YYYY-MM-DD-adrNN-<slug>.md` in `decisions/` — the
  `adrNN` segment is required for anything added from here on. Most files in `decisions/`
  predate the convention and are **not drift to be renamed**. **Every number in this bullet is
  derived, not quoted**, because a quoted one has rotted three times now:
  - total files — `ls docs/decisions/*.md | wc -l`
  - files carrying the `adrNN` segment — `ls docs/decisions/ | grep -c 'adr[0-9]'`
  - highest number in use — `ls docs/decisions/ | grep -oE 'adr[0-9]+' | sed 's/adr//' | sort -n | tail -1`

  (History, kept deliberately: this bullet read *"Only 13 of the 66 files … the other 53 …
  Highest number in use: adr47"* and was **already wrong when written** — the 09-09-26 correction
  below recorded that `git ls-tree 04407b60e -- docs/decisions` counted 66 tracked `.md` files,
  13 with the segment. By 2026-10-02 it had drifted again to 81 files, 30 with the segment,
  highest `adr63`. Fixing the number would have been the third restatement of a value that goes
  stale on every ADR; the derivation commands above are the fix.)
- **Spec phases:** `workspace-settings-phase-<N>-<slug>.md` in `specs/`
- **Audit findings:** tracked in [`records/findings/audit-open-findings.md`](./records/findings/audit-open-findings.md)

### The records index is generated, and freshness is enforced

This section used to make one claim. It now has to hold three, and they no longer share a
state: read them apart, because collapsing them into a sentence is how the stale version got
believed for a month. `docs/records/README.md` opens with "Generated by
`scripts/dev/generate-records-index.mjs` — do not edit by hand." That is still accurate about the
*editing*.

- **Coverage — fixed.** The generator enumerates `docs/records/` as an input since
  `e3e5fcf54`; before that it wrote into the directory without ever reading it, so every
  record filed beside the index was missing from the one page that calls itself the entry
  point — six of them, not one (`git show --numstat e3e5fcf54` prints `docs/records/README.md`
  +16/−1; the file is 124 lines at `e3e5fcf54^` and 139 at `e3e5fcf54`). Prefer the line the
  tool prints about itself to arithmetic that ages: `ok: docs/records/README.md matches the
  generator (54 ADRs, 4 research, 17 phased, 11 audits, 14 scattered, 2 observability,
  13 records)` (measured 2026-09-23 — run the command for today's numbers, do not quote
  this sentence's); the record rows are the first table under `## Engineering Records
  (docs/records//)`. The older finding
  stands as the reason this matters: verified 08-09-26 that a hand-run refresh added
  **ADR #43 (cloud sync), #45, #46 and #47**, four decisions merged without appearing in the
  registry.
- **Freshness tooling — exists.** `node scripts/dev/generate-records-index.mjs --check`, added
  by `d711fad4d`, renders twice, refuses to assert if the two renders differ, compares the
  result against the committed file, exits 1 naming each differing line on drift and 0 with
  one `ok:` line when fresh, and writes nothing either way. The sentence this bullet replaces
  read, in full: "The script has no `--check`/`--dry-run` mode, so a CI freshness gate needs
  one added first (run it to a temp copy and diff) — that is a code change and has not been
  made." True when written, and afterwards an instruction to write code that already exists.
- **Freshness enforcement — built 2026-09-23.** The bullet this replaces recorded the
  absence faithfully: `git grep -n generate-records-index -- .githooks .github
  scripts/check.sh` returned nothing (exit 1), because the wire was deliberately not
  pulled while two records were dirty in other sessions' working trees — a freshness
  gate that fires on content someone is mid-way through writing is an event that cries
  wolf — and it promised to land "in the same change as the first record that trips it,
  in a quiet tree." The 2026-09-23 documentation audit tripped it: `--check` was RED
  (148 generated vs 158 committed lines, ADR #60 missing) *and* the generator had a
  defect behind seven dead `snapshots/` rows, so the gate went in the same change as the
  repair: `check.sh` step `records index freshness`, `dev-ci.yml#ci-docs-drift` step
  `Records index freshness check`, gates.json `records-index` — all blocking from day
  one because the drift was fixed before the step landed (the inverse of the
  ci-docs-drift advisory→required arc, same reason: a known-red baseline gets disabled).
  Re-derive with `git grep -n generate-records-index -- scripts/check.sh
  .github/workflows/dev-ci.yml scripts/gates.json`.

Refresh with `node scripts/dev/generate-records-index.mjs` after adding or amending a record.
Two things the generator faithfully reproduces rather than fixes: the duplicate `#43`
emits two rows, and the audits section stays empty because the script scans a root `audit/`
directory that `0689d5652` deleted in the same commit that wrote the script — an inert
branch, kept on purpose and recorded as such in the script rather than quietly removed.
- **Status vocabulary:** `Proposed / Accepted / Implemented / Partially Implemented / Superseded / Archived`


> Audit note (08-09-26): all 16 linked targets resolve, including the three Quick links
> that are not in the table (`operations/ci-pipeline.md`, `security/security-audit-completion.md`,
> `guides/EXTENDING.md`). The archived count was **stale**: this page said 27 in two places
> and `docs/archived/` holds 26 `.md` files — a count that was true when written and false
> ever since, which is exactly the failure mode a curated index invites. Fixed in both
> places. The 3 unlisted dirs (`coverage/` generated report, `src/`+`theme/` mdBook portal
> sources) remain excluded from this curated index. Directory set unchanged: 11 curated,
> 3 excluded, 14 present.
>
> **Correction (09-09-26):** the same note asserted the mdbook was retired and
> "`book.toml` now in `archived/`". Both were false when written. `d0fe74814` did archive
> it, but `d0607e023` (01-09-26) restored the config to `docs/book.toml`, `ec12b81d1`
> (04-09-26) edited it again, `docs/archived/` has never held it since, and
> `scripts/dev/build-docs.sh`/`.ps1` still build the portal from `src/` + `theme/`. The dirs
> stay unlisted as a curation choice, not because they are dead.
>
> **Correction (09-13-26):** this page's records-index section said *nothing regenerates
> it* and *a CI freshness gate needs a `--check` mode added first*. Both halves went stale in
> one hour of tooling: `e3e5fcf54` made `docs/records/` a scanned input and `d711fad4d` added
> `--check` with the exit contract described above. What neither commit changed, and what the
> rewritten section now separates out, is enforcement: `git grep -n generate-records-index
> -- .githooks .github scripts/check.sh` still returns nothing, so the gate is unbuilt by
> decision and not by oversight. `docs/README.md` is not an input to the generator, which is
> why editing this passage leaves `node scripts/dev/generate-records-index.mjs --check` at exit 0
> — re-measure that, do not assume it, if a future scan ever adds this directory.
>
> **Correction (23-09-26):** the 09-13-26 statement above — that the enforcement grep
> "still returns nothing, so the gate is unbuilt by decision and not by oversight" — is
> now false: the grep matches `scripts/check.sh`, `.github/workflows/dev-ci.yml` and
> `scripts/gates.json` as of today (see the *Freshness enforcement* bullet). The same
> pass repointed this page's five dead links (`guides/ARCHITECTURE.md`,
> `guides/EXTENDING.md`, `guides/QUICKSTART.md`, `plans/northflank-p1-p7-plan.md` →
> their post-reorg locations) and superseded the 08-09-26 "all 16 linked targets
> resolve" note, which had been false since the guides reorg moved its three named
> files. Full findings: `docs/audits/documentation-audit-23-09-26.md`. <!-- dead-ref: ok: the four backticked paths above cite the links AS THEY WERE before repointing -->
>
> **Addition (26-09-26):** `legal/` joined the curated set — the row this page was missing
> for a directory that had been sitting outside it. It is now **12 curated, 3 excluded,
> 15 present**, superseding the 08-09-26 counts of 11/3/14 in both places they appear in
> that note. Not an audit: the directory is new and its contents are founder-side working
> drafts, not documentation of shipped behaviour. Content carries its own status markers
> (`[UNVERIFIED]`/`[PENDING]`/`[DECIDED]`) — see [`legal/README.md`](./legal/README.md).
>
> **Correction (02-10-26, docs/plans/_done/done-todo-docs-restructure.md §4 A5.1–A5.2):** the note above lists `coverage/`
> among "3 unlisted dirs" still excluded from this index. **`docs/coverage/` no longer exists** —
> its single generated report moved to [`records/benchmarks/coverage-report-2026-07-20.md`](./records/benchmarks/coverage-report-2026-07-20.md)
> and the folder was removed. The two genuinely-excluded dirs are now `src/` + `theme/` (the mdBook
> portal, D1). The note itself is left unedited because it is a dated record of what that audit
> measured. A second loose end closed in the same pass: `docs/audit-receipt-settings.md` — a real
> audit report sitting at the `docs/` root with **zero** inbound references — moved to
> [`records/audits/audit-receipt-settings.md`](./records/audits/audit-receipt-settings.md).
>
> **Correction (02-10-26, docs/plans/_done/done-todo-docs-restructure.md §4 A5):** the `archived/` row claimed **26 files**
> against an actual **28**, and the ADR-naming bullet claimed **"13 of the 66 files … highest adr47"**
> against an actual **30 of 81, highest `adr63`**. This is the *third* time a hand-quoted count in
> this file was found stale — the 08-09-26 note below records the second. Both were therefore
> **replaced with derivation commands rather than restated**, on the same principle this file
> already uses elsewhere ("Re-derive both numbers rather than quoting these", README tech table).
> No other live number in this file was changed; the counts inside the dated audit notes are
> records of what past audits measured and are deliberately left alone.


## Operations & guides hub

- [Pilot merchant onboarding](./operations/pilot-merchant-onboarding.md)
- [Upgrade and rollback procedure](./operations/upgrade-and-rollback-procedure.md)
- [RLS cutover](./operations/rls-cutover.md)
- [Freeze declaration 0.0.42](./operations/freeze-declaration-0.0.42.md)
- [How to tell a gate can fail](./operations/how-to-tell-a-gate-can-fail.md)
- [IPC failure diagnostics](./operations/ipc-failure-diagnostics.md)
- [Matrix timing](./operations/matrix-timing.md)
- [Website auth/nav deploy](./operations/website-auth-nav-deploy.md)
- [Dev checklist](./guides/developer/dev-checklist.md)
- [Server performance analysis](./guides/developer/server_performance_analysis.md)
- [Admin guide](./guides/developer/admin-guide.md)
- [App store registration guide](./guides/product/APP_STORE_REGISTRATION_GUIDE.md)
- [iOS build guide (revival)](./guides/platform/ios-build-guide.md)
- [User guide](./guides/user/user-guide.md)

> last audited 21-12-26 by docs-auditor
