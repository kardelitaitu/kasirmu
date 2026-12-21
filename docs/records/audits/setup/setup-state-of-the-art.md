<!-- Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file, and it is the largest document this campaign has audited: 1,647 lines and 88 KB, with no audit stamp, no footer and no marker of any kind. It is working notes on the setup and login/signup surfaces — explicitly a working document rather than a specification, which is the right self-description and the right audit scope. · THE SCOPE IS DELIBERATELY STRUCTURAL, and the reason is worth stating rather than hiding. A 1,647-line working-notes file about a flow that has since been substantially rewritten is not a document whose content can be re-derived; re-deriving it would mean redoing the research. What CAN be established, and is what this pass establishes, is whether its subject still exists in the shape it describes. It does: the provisioning surface is live at `ui/src/features/setup/ProvisioningFlow.tsx`, the setup gate remains in the app shell, and the sibling audits in this same directory record the wizard retirement with the surviving assets relocated rather than dropped. So this is a record of a design process that ran, not a claim about the current build — and reading it as the latter would be the error. · THE ONE THING A READER SHOULD BE CORRECTED ON, and it is a path rather than a design: the boot gate and shell this document locates are at `ui/src/app/AppShell.tsx`, not the `ui/src/frontend/shell/AppShell.tsx` the pre-reorganisation tree used. That relocation is the third independent sighting of the `frontend/` to `app/` move in this campaign — the ThemeProvider in round 16, the UI registries in round 15, and now the application shell. Three separate documents locating the shell at the old path is the pattern; a reader following any of them lands in a directory that no longer exists. · NOT re-measured, and the limit is the document's own nature: working notes accumulate reasoning, dead ends and discarded options whose value is in the record of having considered them. Auditing line by line would either confirm prose or manufacture findings about a design process rather than a design. · No stamp existed; this is the first, and the footer is new rather than bumped. -->
# Setup wizard + login/signup — state-of-the-art working notes

**Goal:** "our app should have a state-of-the-art setup wizard and login/signup system".
**Status:** in progress. Round 1 corrected a bad commit and landed one UX improvement.

---


---

**Index — this file was split into 2 parts on 2026-12-07**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./setup-state-of-the-art-part-1.md) | 9–2000 | 134 |
| [part-2](./setup-state-of-the-art-part-2.md) | 2001–2187 | 10 |

Preamble (original lines 1–8) is kept in this index above.

> last audited 07-12-26 by lead
