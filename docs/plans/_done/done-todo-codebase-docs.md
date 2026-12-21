# docs/plans/_done/done-todo-codebase-docs.md — document the components, not just the process

**Token:** `done-todo-` — earned 2026-12-21 when the §6 acceptance chain was re-run and
passed (`verify-component-docs.py --strict`, default, `--self-test`, `check-dead-refs.py`,
`check-docs-budget.py`, clean index; AGENTS.md §7.4).

**Status (2026-12-21):** archived to `_done/` after re-running §6. P0–P4 executed
2026-12-08: every one of the 43 components carries a README, the allowlist is empty, the
map is linked from the three entry points, and the one stale claim the truth pass found is
repaired. The two unchecked boxes in P0/P2 ("keep the map current", "remove each allowlist
entry in the same commit") are ongoing CI-enforced invariants (`--check` and stale-allowlist
checks), not unfinished tasks.

---

## 0. Scope card

| | |
|---|---|
| **Goal** | A new developer can find out what each component does, what it depends on, and how to test it, without reading its source. |
| **Not the goal** | A reorganisation of `docs/`. That is `plan-docs-system-and-budget.md`'s job and it is still active. This plan adds **component-level** docs and one gate for them. |
| **Measured 2026-12-08** | 43 workspace members (root `Cargo.toml` `members`: `crates/*`, `modules/*`, `platform/*`, `foundation`, three `apps/`). **17 component directories have no `README.md`**, including `crates/kasirmu-bridge` (174 `.rs` files). |
| **What is already good** | `README-technical.md` (350 lines, every figure with its derivation command), root `ARCHITECTURE.md` (777), `CONTRIBUTING.md`, `AGENTS.md`, and `docs/`'s four-class contract + budget gates. |
| **Blast radius** | New files only, plus one line in `docs/README.md`, one step in `scripts/check.sh`, one row in `scripts/gates.json`, two steps in `dev-ci.yml`. No existing doc's claims are rewritten. |

---

## 1. What is actually wrong (measured 2026-12-08)

**1.1 — The components are undocumented at their own path.** A reader who lands in
`crates/kasirmu-bridge/` has 174 Rust files and no page that says what the crate is for.
The same is true for 16 other directories. The first count in this plan said 15: it was a
hand-probed list and it missed `foundation` and `crates/kasirmu-crypto`, which the
derivation command below found on its first run. That is the argument for C4.

```bash
# re-derive the gap:
python3 scripts/verify-component-docs.py
```

| Tier | Missing README | Rust files |
|---|---|---:|
| `foundation/` | `foundation` | — |
| `crates/` | `kasirmu-bridge`, `-crypto`, `-lan`, `-local-api`, `-media`, `-notification`, `-plugin`, `-test-support` | 174 in bridge alone |
| `platform/` | `core`, `kernel`, `startup`, `instance-guard` | 77 |
| `apps/` | `cloud-server`, `mobile-tauri`, `license-server` (Go), `unified` | 195 |

**1.2 — Nothing describes the tier order.** `README-technical.md` has a directory tree.
No single page says which tier may depend on which, and the dependency edges are only in
the manifests. A new crate can therefore be placed in the wrong tier without any doc
contradicting it.

**1.3 — The gap regrows.** A crate is created with two edits (root
`[workspace.dependencies]` + `scripts/new-module.sh`), and neither creates a `README.md`.
Nothing fails when the README is absent, so the next crate repeats the gap.

---

## 2. Target contract

One new **GENERATED** document — `docs/architecture/codebase-map.md` — plus one
**README per component**. The map is the only generated doc outside `records/` and
`src/`, so `docs/README.md`'s contract table names it in the GENERATED class. Its
content is a byte-for-byte render of this repository's manifests, which is why it is
generated rather than written: a hand-edited copy would be a set of claims nobody
re-derives. The READMEs follow one template, so a reader learns the shape once:

| Section | Content |
|---|---|
| Purpose | One paragraph: what this component is responsible for, and what it is not. |
| Public surface | The types, traits and entry points other crates use. |
| Invariants | Rules a change must not break (money as `i64`, transactions, `unsafe` policy). |
| How to test | The narrowest command that proves the component still works. |
| Related | The doc that owns the surrounding subject. |

**Budget rules:**

- **C1** — Every workspace member carries a `README.md`. Enforced by
  `scripts/verify-component-docs.py`; a member without one fails the gate unless a dated
  allowlist entry names it *and* the promise that removes it.
- **C2** — A stale allowlist entry is a finding too: once a component gets its README, its
  allowlist entry must go in the same commit. This is what stops the allowlist from
  becoming a permanent exemption list.
- **C3** — Each component README stays under 150 lines. The map stays under 400.
- **C4** — The map is GENERATED and never hand-edited. Regenerate with `--write`; the
  prose header lives in the generator's `MAP_HEADER`. **Freshness is checked**: `--check`
  renders the document and compares it byte-for-byte against the file on disk, exiting 1
  naming the fix. It runs in `scripts/check.sh` and in `dev-ci.yml#static-gates`, and the
  checker's own ladder proves both directions (a fresh render passes, a hand edit fails).

---

## 3. Invariants

- **I1** No existing doc's claim changes. New docs only, plus additive links.
- **I2** `python3.12 .agents/skills/docs-auditor/scripts/check-dead-refs.py` exits 0 after each phase.
- **I3** `python3 scripts/check-docs-budget.py` stays green (the ≤2,000-line rule).
- **I4** Nothing is left staged (AGENTS.md §7.3).
- **I5** Every new doc is registered in `docs/README.md` (its rule B5).

---

## 4. DO NOT TOUCH

- **D1** `docs/src/` + `docs/book.toml` (generated mdBook source).
- **D2** `docs/records/**` — dated evidence, never edited for accuracy.
- **D3** `.agents/skills/**` — owned by `skill-drift-guard`'s scope.
- **D4** Any audit stamp. Corrections append dated blocks.

---

## 5. Phases

### P0 — the map (started 2026-12-08)

- [x] `scripts/verify-component-docs.py` — derives the member list from the root
      `Cargo.toml` globs, reads each manifest's `description`, and prints the map with
      `--map`.
- [x] `docs/architecture/codebase-map.md` — the five tiers, the 43 members, the dependency
      direction, and where to start reading.
- [ ] Keep the map current as tiers change (the `--map` output is the source).

### P1 — the 17 missing READMEs (**EXECUTED 2026-12-08**)

All 17 written from each component's own manifest, `lib.rs` module doc and source
layout. The allowlist is now empty, so `--strict` is green too. Template from §2. Order:

1. `foundation` + `crates/` — `kasirmu-bridge` first (largest, least documented), then
   `kasirmu-crypto`, `-plugin`, `-lan`, `-local-api`, `-media`, `-notification`,
   `-test-support`.
2. `platform/` — `core`, `kernel`, `startup`, `instance-guard`.
3. `apps/` — `cloud-server`, `mobile-tauri`, `license-server`, `unified`.

A component's README is written from its manifest, its `lib.rs` module doc, and its
public surface — not from memory. If a component has no clear purpose, that is a finding
to record in this plan, not a paragraph to invent.

### P2 — the gate (started 2026-12-08)

- [x] `scripts/verify-component-docs.py`: missing README → exit 1; stale allowlist entry →
      exit 1; `--strict` grades the allowlisted gaps too; `--self-test`; fixture ladder.
- [x] Wire into `scripts/check.sh` and `scripts/gates.json`.
- [x] Wire into `dev-ci.yml#static-gates` next to the root-policy pair.
- [x] `--check`: the map is GENERATED, so freshness is a byte comparison against a fresh
      render (not a review). Wired as its own step in `check.sh` and CI, and proved both
      ways in the ladder.
- [ ] Remove each allowlist entry in the same commit that adds its README (C2).

### P3 — onboarding path (**EXECUTED 2026-12-08**)

- [x] Linked from `README-technical.md` (Repository Structure), `QUICKSTART.md` (first
      paragraph) and `CONTRIBUTING.md` (quick links). `docs/README.md`'s `architecture/`
      row was updated in P0.
- [x] One hop from QUICKSTART to the map, and from the map to each component README.

### P4 — truth pass (**EXECUTED 2026-12-08**)

- [x] Spot-checked `ARCHITECTURE.md` against the tree: the module list (14) and the
      workspace count (41 packages) are correct; the `platform/` tree and its crate
      list named **four** crates against five on disk. Repaired with a dated
      correction block, not a rewrite (D4).
- [x] `README-technical.md`'s `platform/` note already carried the fifth crate; no change.

---

## 6. Acceptance

`done-` is earned only when this chain runs AND passes on the final commit:

```bash
python3 scripts/verify-component-docs.py --strict   # every component documented, no dated waiver left
python3 scripts/verify-component-docs.py            # the gate as check.sh runs it: green, 0 stale entries
python3 scripts/verify-component-docs.py --self-test
python3.12 .agents/skills/docs-auditor/scripts/check-dead-refs.py   # 0 unresolved references
python3 scripts/check-docs-budget.py                # green, or every red is a dated allowlist entry
git diff --cached --name-only                       # empty
```

The `--strict` rung cannot pass while P1 is open: it names the 17 allowlisted components.
That is the point — the plan is done when `ALLOWLIST` in the checker is empty. The default
rung stays green in `check.sh` because a gate that starts red gets disabled, and the stale
-entry rule (C2) keeps the waiver list shrinking rather than settling.

---

## 7. Risks

- **7.1 — Invented purpose.** A README written from a crate's name rather than its code
  states a claim no one verified. Mitigation: every README names the file it was derived
  from (`lib.rs` module doc / manifest), and P4 spot-checks a sample.
- **7.2 — Shared branch.** Another session may be writing in the same tier. Check
  `git log --oneline -3 -- <dir>` before writing into a directory someone else touched
  today.
- **7.3 — The gate's own maintenance.** A new checker must satisfy
  `census-checker-contracts.py`'s four parts (self-test, ladder, root parameter, wired) or
  it becomes an un-contracted row. This one has all four from the start.

---

## 8. Log

**2026-12-08 (later) — the full matrix, end to end: 222 steps, 0 FAIL, EXIT=0.**

`bash scripts/check.sh` ran continuously to completion on a clean worktree of the commit
this entry is committed on, with the documented host toolchain:

- **3.12 first on `PATH`.** `check.sh` calls bare `python3` in most steps; this host's is
  3.9.6, and `check-dead-refs.py` needs ≥3.11.
- **PyYAML present** (installed into a throwaway venv, not the host): step 129
  `verify-workflow-syntax.py` exits with "PyYAML is unavailable" without it.
- **Homebrew bash 5.3 on `PATH`.** `verify-quota-coverage.sh --self-test` uses an empty
  array under `set -u`; bash 3.2 reports "unbound variable" (exit 1), bash 5.3 passes.
  Not changed: it is a shell-version condition in another lane's script.
- **`npm ci` and `npm run build` in `ui/`.** A fresh worktree has neither, and steps 35
  (`exhaustive-deps`, needs `.bin/eslint`) and 59 (app-shell tests, need `ui/dist`) fail
  without them, each with a message that says so.

One flake was seen and is NOT this plan's: `kasirmu-lan::crdt_replication_tests::
crdt_delta_broadcast_replicates_to_peer_terminals` failed once and was rescued by a
retry (step 57 reports that correctly). Re-run three times on its own: 2 pass, 1 flaky,
so it is a genuine race in that test (`crates/kasirmu-lan/tests/crdt_replication_tests.rs:99`),
not a docs defect. The final run did not hit it.

**2026-12-08 — the first full `scripts/check.sh` pass, and what it found.**

Run on this host with the documented toolchain: 3.12 first on PATH (AGENTS.md §5),
PyYAML present, and Homebrew bash 5.3 for the steps that are not 3.2-safe. The run was
resumed with `CHECK_FROM` between fixes; every step below passed outside the one noted.

- **Fixed — step 41 (`env docs`): the only bare `python` call in `check.sh`.** This host
  has no `python`, so the step died with "python: command not found". Changed to
  `python3`; every other python step in the file already named it.
- **Fixed — step 47 (`docker persistence self-test`): the same defect in
  `scripts/verify-docker-persistence.sh`,** at 8 call sites. The script now resolves
  `PYTHON` (python3, then python, honouring a caller's value) and refuses loudly if
  neither exists. Without the fix its own self-test reported 2 of 8 cases wrong for a
  reason that had nothing to do with persistence.
- **Fixed — two citations my earlier edits drifted,** caught by `check-cite-lines`:
  `docs/architecture/module-boot-sequence.md:8` (`check.sh:845` → `:872`, `:868` → `:895`,
  because three docs steps were added above them) and
  `docs/operations/agent-gates.md:1908` (`dev-ci.yml:1735-1736` → `:1745-1746`).
- **Out of scope, reported not changed — steps 194 and 198 (`cite lines`) fail on
  `crates/kasirmu-cli/README.md:63` and `:70`,** which cite `rekey.rs:590` (actually
  `:690`) and `cli.rs:33` (actually `:74`). That file is another session's uncommitted
  work: `git show HEAD:crates/kasirmu-cli/README.md` contains neither citation, so the
  drift was introduced in the worktree, not at HEAD. AGENTS.md §7.3 forbids editing
  another session's uncommitted file. The same run on a clean worktree at HEAD passes
  both steps — that is the evidence this plan records.
- **Host conditions, not repo defects:** `python3` is 3.9.6 (root-policy's self-test uses
  `TemporaryDirectory(ignore_cleanup_errors=…)`, which needs 3.10); PyYAML is absent from
  both interpreters; and `verify-quota-coverage.sh --self-test` uses an empty bash array
  under `set -u`, which bash 3.2 reports as "unbound variable" (exit 1) while bash 5.3
  passes. None was changed: each is a toolchain condition with a documented remedy.

**2026-12-08 — the map's class settled: GENERATED.**

- The file's header said CLAIMS while `docs/README.md` said GENERATED. The disagreement
  was real and the question behind it was "how do we know it is still right?". Answer:
  make it generated and check freshness, rather than claiming a review.
- **Header, `docs/README.md`, and this plan now all say GENERATED.** `docs/README.md`'s
  contract table names the file in the GENERATED row, beside `records/README.md` and
  `src/`, because those are the only homes a generated doc may have.
- **Freshness is checked, not promised:** `--check` renders the document and compares it
  byte-for-byte to the file on disk. Steps in `check.sh` and CI; two new ladder rungs
  prove a fresh render passes and a one-line hand edit fails.

**2026-12-08 — P3 and P4.**

- **P3:** linked from `README-technical.md`, `QUICKSTART.md` and `CONTRIBUTING.md`.
- **P4:** the spot-check found one stale claim — `ARCHITECTURE.md`'s `platform/` tree and
  crate list named four crates against five on disk. Repaired as a dated correction
  block. The module list (14) and the 41-package count were re-derived and are correct.
- Acceptance chain (§6) run on the final commit: all five rungs green.

**2026-12-08 — plan written; P0 and P2 started.**

- **P1 executed.** 17 READMEs written: `foundation`, 8 `crates/` (`kasirmu-bridge`,
  `-crypto`, `-lan`, `-local-api`, `-media`, `-notification`, `-plugin`,
  `-test-support`), 4 `platform/` (`core`, `kernel`, `startup`, `instance-guard`),
  4 `apps/` (`cloud-server`, `mobile-tauri`, `license-server`, `unified`).
  `ALLOWLIST` in the checker is now empty and `--strict` exits 0.
- Two facts the sources corrected rather than the names: `kasirmu-media` and
  `kasirmu-lan` carry a wiring status in their own module docs (media is inert,
  lan is wired by both shells), and `kasirmu-notification` is inert behind a
  feature no shell enables. Each README states its status from that doc, not from
  the crate name.
- Measured the gap: 17 of 43 components have no README. Largest undocumented crate is
  `kasirmu-bridge` at 174 `.rs` files. The first hand-probed count said 15; the
  derivation command found `foundation` and `kasirmu-crypto`, which the probe missed.
- Chose to make the gate part of the checker (C1/C2). The day-0 run is GREEN (round 109's
  rule: a new gate that starts red gets disabled) and prints the deferred count; the
  plan's acceptance uses `--strict`, which grades the allowlisted gaps and exits 1 until
  P1 closes them.
- Wired: `scripts/check.sh` (two steps after root policy), `scripts/gates.json`
  (`component-docs`), `dev-ci.yml#static-gates` (two steps). Registered the generated
  map in `docs/README.md`'s `architecture/` row.
- The map is GENERATED (`--write`) rather than hand-pasted, so its 43 rows cannot drift
  from the manifests. Its prose lives in the script's `MAP_HEADER`.
- `python3` on this host is 3.9.6, so the checker avoids `tomllib` and the 3.10-only
  `TemporaryDirectory(ignore_cleanup_errors=…)`: the manifests are read line-shaped and
  fixtures use `mkdtemp`. Without that the `check.sh` step would die on the step's own
  interpreter.
