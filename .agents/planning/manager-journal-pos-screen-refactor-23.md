# Manager Journal — pos-screen-refactor-23

Task: implement `todo-refactor-pos-screen-agents-2.md` and `todo-refactor-pos-screen-agents-3.md` (repo root, 107 and
120 lines). Standing repo law applies: no branch create/switch, NO PUSH, version locked 0.0.37, only
`git commit -m "<type>(<area>): <subject>" -- path/one path/two` (one line, forward slashes), never add/-a/--amend/stash,
never leave anything staged. A concurrent session holds 43 tracked ` D` deletions (done-todo-*.md / .agents moves) that
must never be swept into my commits - audit every commit with `git show --name-only`.


---

**Index — this file was split into 4 parts on 2026-12-08**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./manager-journal-pos-screen-refactor-23-part-1.md) | 9–1288 | 37 |
| [part-2](./manager-journal-pos-screen-refactor-23-part-2.md) | 1289–3129 | 15 |
| [part-3](./manager-journal-pos-screen-refactor-23-part-3.md) | 3130–5128 | 55 |
| [part-4](./manager-journal-pos-screen-refactor-23-part-4.md) | 5129–6494 | 131 |

Preamble (original lines 1–8) is kept in this index above.

**If this campaign resumes, append new entries to the LAST part** (part-4 today), preserving the
order; when that part would cross 2,000 lines, create part-5 and add its row above — the same
mechanism the engineering journal's index uses. The two external line citations this file carried
(`screenExtraction.test.ts` at original 4276 → part-3:1147, `todo-review-type.md` at original 5797 →
part-4:669) were repointed in the same commit (`34067d393`) and land on the cited content.
