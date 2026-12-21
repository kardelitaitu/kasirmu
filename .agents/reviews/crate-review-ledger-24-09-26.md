# Crate-by-crate review ledger — session 24-09-26

Reviewed against HEAD `0deb978b7` on branch `0.0.40`. Method: full read of every
production and test file in each crate, plus the narrowest executable check per
crate (`cargo test -p <crate>` and `cargo clippy -p <crate> --all-targets -- -D
warnings`). Nothing in this ledger is a static guess unless it says so.

Order is dependency order (leaves first), not alphabetical, so later crates are
judged against an already-verified base.


---

**Index — this file was split into 4 parts on 2026-12-07**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./crate-review-ledger-24-09-26-part-1.md) | 11–1991 | 45 |
| [part-2](./crate-review-ledger-24-09-26-part-2.md) | 1992–3988 | 86 |
| [part-3](./crate-review-ledger-24-09-26-part-3.md) | 3989–5950 | 93 |
| [part-4](./crate-review-ledger-24-09-26-part-4.md) | 5951–7149 | 50 |

Preamble (original lines 1–10) is kept in this index above.
