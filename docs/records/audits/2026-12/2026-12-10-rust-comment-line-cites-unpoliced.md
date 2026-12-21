# A stale line cite inside a Rust comment has no checker — 2026-12-10

<!-- Audit stamp: 2026-12-10 · autonomous goal round 3 · status: the .rs COMMENT citation class
     swept for the first time; 13 drifted cites repaired in one commit; two false-positive classes
     named; the detector's low recall stated rather than hidden · branch: 0.0.42 · commit: 80279c279 -->

<!-- Scope: one surface, not three. The doc set is graded by check-cite-lines.py; the UI comment
     corpus was swept on 2026-10-19 (223 -> 4, plus a 26-cite sample). A line cite written inside a
     Rust source comment is graded by nothing at all. -->

## Why the class exists

Three citation surfaces exist in this repo and only two are read by tooling. The documentation
sweeps and the 2026-10-19 UI-comment sweeps each built a checker or a sweep for their own corpus;
a `file.rs:N` written in a Rust comment falls between them — no pre-commit step, no docs checker
and no hook greps for that shape. It therefore drifts at the exact speed of the code around it,
and a stale one reads as verified because a comment is where verification is *stated*.

The instance that started this round was found while repairing a docs-side drift: the same
paragraph cited `Store::backup` at `crates/kasirmu-core/src/db/mod.rs:295`, which is a blank line —
the function is at `crates/kasirmu-core/src/db/mod.rs:308`. That one was in a doc comment; the
sweep asked how many others like it were in the source.

## The scan

Regex `([A-Za-z0-9_][A-Za-z0-9_./-]*\.rs):(\d+)(?:-(\d+))?` over every `.rs` file in the tree.
Each cited path is resolved repo-root-relative when it contains a `/`, else same-dir first and then
by unique basename. A cite is flagged ONLY when the target line is out of range or the **whole**
cited span is blank — deliberately high precision, low recall.

Result: **1439 files scanned, 715 line cites, 8 provably stale.**

- The first pass scanned only `apps/`, `crates/`, `platform/` and `modules/` — 1389 files — and missed
  `foundation/`: a TRACKED legacy crate at the repository root, 44 files, last touched by
  `09ab439bf`. Its cites are real, so the tree is the scan unit, not the four code roots.
- Skips: `.git`, `target`, `node_modules`, `coverage`, `var`, `dist`, `.agents`.

## The 13 repairs — commit `80279c279`, six files, +12/-11

| citing file | was | now points at |
|---|---|---|
| `apps/cloud-server/src/outbox.rs` | `outbox.rs` line 98, line 373 | `apps/cloud-server/src/outbox.rs:101` (`enqueue_pg`), `:376` (`start_drainer_pg`) |
| `apps/desktop-tauri/src/commands/topology/topology_command_tests.rs` | `commands.rs` line 502-507, line 516-519 | `crates/kasirmu-bridge/src/topology/commands.rs:573` (the refusal string), `:584-587` (the `Settings::remove`) |
| `crates/kasirmu-api/src/routes/settings.rs` | `email_pg.rs` line 244 | `apps/cloud-server/src/email.rs:39` (`send_email`), reached from `apps/cloud-server/src/email_pg/queue_worker.rs:213` |
| `crates/kasirmu-bridge/src/staff_security_events_tests.rs` | `staff.rs` line 1073 | `crates/kasirmu-bridge/src/staff.rs:656` (the `require_permission_for_user(..., permissions::STAFF_CREATE)` gate) |
| `crates/kasirmu-core/src/export/cloud_destination.rs` | desktop `sync.rs` line 416, tablet `sync.rs` line 555 | `apps/desktop-tauri/src/commands/sync.rs:389`, `:437`; `apps/mobile-tauri/src/commands/sync.rs:600`, `:649` |
| `platform/core/src/settings/tests.rs` | `typed.rs` lines 335, 366, 453, 579, 675 | `platform/core/src/settings/typed.rs:381`, `:412`, `:499`, `:625`, `:721` |

Two of the rows are the same defect twice and worth naming:

1. **A bare filename is ambiguous, and the resolver can pick the wrong namesake.** The topology note
   cites `commands.rs`, meaning `crates/kasirmu-bridge/src/topology/commands.rs` (976 lines, where the
   refusal string and the ledger removal live) — not the same-directory
   `apps/desktop-tauri/src/commands/topology/commands.rs` (262 lines) that shares the name. The
   citing sentence named the bridge path in full on the line above, which is what made the
   resolution checkable at all.
2. **`email_pg.rs` defines no sender.** The API route's note claimed the PG lane reaches the same
   `send_email` "at `email_pg.rs:244`"; that module is 76 lines. The call is
   `crate::email::send_email` from the PG queue worker — `apps/cloud-server/src/email_pg/queue_worker.rs:213`.

## Two false-positive classes (why the number is 8 stale, not 8 repairs)

- **A span must be judged as a span.** `foundation/src/cart.rs:349` was flagged by the first pass
  because the first line of its cited span is blank, but the span itself carries `Cart::total`'s doc
  comment and `pub fn total(&self) -> Option<Money>` at `:349`. Reading the span rather than its first
  line removed the finding. **Not stale.**
- **A bare filename can be correct while the resolver says otherwise.** The note in
  `crates/kasirmu-bridge/src/auth.rs` cites `is_within_grace_period_for_connection` at
  `is_within_grace_period_for_connection` at `crates/kasirmu-core/src/subscription.rs:424`, and
  `effective_tier_for_connection` at `crates/kasirmu-core/src/subscription.rs:715` — both
  **correct**, both in the core crate. The
  resolver picked the same-directory `crates/kasirmu-bridge/src/subscription.rs` because the cite
  carries no directory. **No edit made**; this is the resolver's false positive, recorded so the
  next sweep does not "fix" two correct cites.
  because the cite carries no directory. **No edit made**; this is the resolver's false positive and
  is recorded so the next sweep does not "fix" two correct cites.

## What this scan cannot see (the honest limit)

- A stale cite that lands on a **non-blank** line is invisible to an out-of-range/blank test. The
  topology row is exactly that: its old `502-507` did not point at nothing — it pointed at live
  tracing code in the fingerprint block. A real gate would need the symbol anchor that
  `check-cite-lines.py` uses for docs; whether to add one is an owner decision, not a repair.
- A doc comment's cite to a path the resolver cannot find at all is skipped, not reported.
- **13 repairs therefore are not 13 of 13** — they are every stale cite this detector can prove.

## Evidence

- The 13 edits and their diff: commit `80279c279` (six files, 12 insertions, 11 deletions), proven with
  `git show --stat`. No file was touched that was not clean at 10:02; the register row that should
  record this class is BLOCKED (below).
- Every replacement line was re-derived with a symbol grep before the edit, not from the stale
  number: `enqueue_pg`/`start_drainer_pg`, the refusal literal, the `STAFF_CREATE` gate, the
  `bounded_conflict_client` call sites, and the five `typed.rs` getters.
- The docs-side instance that started the round is committed separately as `f2f8ac1fb`.

## Carried forward

1. **The register row is still open and was NOT written.** `docs/records/findings/audit-open-findings.md`
   is dirty with another lane's 5-line append (a `lock_global` sweep note) — a pathspec commit would
   sweep their work in. The class is recorded here and in agentmemory instead; the register entry
   waits for that file to go clean.
2. **Whether to grade this surface is an owner decision.** The cheapest shape is to extend the
   existing docs checker to resolve `file.rs:N` citations written in `.rs` sources with the symbol
   anchor it already computes for docs.
3. The four citation rows in `docs/operations/runbook.md` remain blocked by that file's other-lane
   edit (unchanged since 09:20).

> last audited 10-12-26 by docs-auditor
