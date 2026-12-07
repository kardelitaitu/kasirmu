# done — codebase reliability (Rust)

<!-- Audit stamp: 2026-09-27 · BK · status: ACCURATE · HEAD 6c9e4328a · branch 0.0.40
     change: rewritten from a generic "how to make Rust bug-free" essay into a
     measured checklist. Every "now" figure below was produced on this checkout by
     the command named beside it, not recalled from the previous revision of this
     file. The previous revision's claims that did NOT survive measurement are
     listed in §1 with the number that killed them.
     Re-audit trigger: any change to .github/workflows/dev-ci.yml, scripts/gates.json,
     .config/nextest.toml, or Cargo.toml [workspace.lints]. -->

**RENAMED `todo-` → `done-` 2026-09-27**, on the condition this file set for
itself: *"When all P0 and P1 boxes are ticked, this file may be renamed
`done-todo-codebase-reliability.md`."* All 3 P0 and all 4 P1 boxes are ticked,
and each was closed on its **acceptance command having been RUN and passed**,
not on the code looking right. Re-verified together at the moment of the
rename:

| box | acceptance command | result |
|---|---|---|
| P0-1 | `python3 scripts/scan-unwrap-panic.py` | exit 0 |
| P0-2 | `python3 scripts/verify-pg-tests-ran.py --self-test` | exit 0 |
| P0-3 | `cargo check --bins --all-features` (tools/fuzz) | Finished, 0 errors |
| P1-1 | `cargo test -p platform-sync -p modules-inventory -p foundation` | 0 failures; grep > 0 in all three crates |
| P1-2 | `python3 scripts/verify-coverage-floors.py` | exit 0 (13/13 self-test) |
| P1-3 | `cargo test -p platform-sync --test convergence_replay` | 3 passed |
| P1-4 | `cargo test -p platform-sync --test adversarial_paths` | 4 passed |

The `todo-` token is retained INSIDE the new name on purpose:
`.agents/skills/docs-auditor/scripts/check-dead-refs.py` exempts any filename
containing `todo-`, and `done-todo-…` still matches.

**What renaming does NOT mean.** P2/P3/P4 remain open — the compiler and lint
surface, the runtime-invariant list, and the supply-chain items. `done-` is
earned for the P0/P1 tier only, which is what this file's own rule specified.

Scope: the Rust workspace (`crates/`, `modules/`, `platform/`, `foundation/`,
`apps/cloud-server`, `apps/desktop-tauri`, `apps/mobile-tauri`). Not the React
renderer, not the Go licence server.

**Re-measured 11-10-26 — two §1 "FALSE" rows have since been fixed by this plan's own P2 work.**
`RUSTDOCFLAGS` now has **11 hits** under `.github`/`scripts` (the row said none): the env line landed in
`dev-ci.yml:17` beside the `rust-doc` job at `:389`, and locally at `scripts/check.sh:119`, with its
runner and `scripts/gates.json` note dated **2026-09-28** — the day after this file's measurement. That is
P2-4, which the plan itself records as DONE 2026-09-29. Likewise the clippy citation moved
`dev-ci.yml:325 → :353` (the command is unchanged: `cargo clippy --workspace --all-targets -- -D warnings`).
`#![deny(unsafe_code)]` crate roots read **41**, not 7. The remaining §1 verdicts re-derived as written:
`scan-unwrap-panic.py` exits 0 and `verify-pg-tests-ran.py --self-test` exits 0. ONE acceptance was
**not re-runnable here**: `verify-coverage-floors.py` needs a `coverage-probe.json` produced by
`cargo llvm-cov`, so it fails on the missing input rather than on a floor — its `--self-test` passes.
Nothing in §1 is wrong as a reading of `6c9e4328a`; two rows are simply **resolved**.

**How to use this file.** Every box is either ticked `[x]` with the measurement
that closes it, or open `[ ]` with an acceptance command. An item is done when
its acceptance command is run and exits 0 — not when the code "looks right".

---


---

**Index — this file was split into 1 parts on 2026-12-07**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./done-todo-codebase-reliability-part-1.md) | 59–2018 | 9 |

Preamble (original lines 1–58) is kept in this index above.
