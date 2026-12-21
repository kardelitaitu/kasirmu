### Dated correction (2026-11-06) — BR-T1's blind spot is closed, and its example was already stale

`orphan_permission()` read each shell's command bodies through `cmd_dir.glob("*.rs")` at
:2597 while the registry scan beside it walked the whole tree with `rglob` (:537). Made
recursive in `061cbae93`. The reach difference, measured by running both globs over both shells:
**desktop 75 → 84 files, tablet 114 → 116** — eleven files no run of this gate had ever opened.
One of them matters: `apps/mobile-tauri/src/commands/pos/checkout.rs` defines **4** gated
scoped commands (`preview_promoted_total_scoped`, `preview_promoted_total_from_lines_scoped`,
`run_complete_sale_scoped`, `complete_sale_scoped`, all `SALES_PROCESS`).

**No verdict moved, and that is the number to keep.** The gate reports the same 24 allowlisted /
24 measured orphans, 14 redundant twins and 10 GATED DEAD SURFACE before and after, and
`--self-test` still passes its 27 cases + 70 extra guards (195 assertions). So the change closes
a hole nothing is standing in today; what it buys is that a future allowlisted orphan defined
under `commands/<feature>/` gets a verdict instead of silence.

**BR-T1's own illustration is stale, and repeating it would spread it.** It names "7
`require_permission` sites" in `apps/desktop-tauri/src/commands/topology/`; measured
2026-11-06 that directory holds **0** (`grep -c require_permission
apps/desktop-tauri/src/commands/topology/*.rs` → 0 in all nine files). The gate text moved to
the bridge, exactly as the neighbouring BR-T4 records — so the file the entry pointed at had
stopped being the risk while the mis-globbed file that *did* hold gates sat on the tablet side,
where the entry never looked. A finding's example and a finding's shape age at different rates.

**Still open, same family, NOT fixed here:** `orphan_permission()` returns from the FIRST shell
whose file defines the command, so a command defined in both shells is judged by one copy only.
Whether any allowlisted orphan is in that shape is unmeasured; the recursive scan is a
precondition for asking that question cleanly, not an answer to it.

### Dated correction (2026-11-06) — BR-T4's forward warning is wrong: the extracted gate IS visible, and the follow is load-bearing

BR-T4 ends `but the check can no longer see an extracted desktop gate`. Measured tonight by
deleting the `DELEGATION_RE` follow in `orphan_permission()` — the lines that look up
`kasirmu_bridge::<mod>::<fn>` and test the bridge body — and re-running the gate:

| mutation | redundant twins | GATED DEAD SURFACE |
|---|---|---|
| baseline | 14 | 10 |
| delegation follow deleted | **22** | **2** |
| restored | 14 | 10 |

**Eight of the ten GATED verdicts exist only because that follow runs** — `PRODUCTS_CREATE`,
`PRODUCTS_DELETE`, `CUSTOMERS_VIEW`, `PRODUCTS_READ`, `PRODUCTS_UPDATE`,
`SECURITY_MANAGE` (both `get_key_rotation_info_scoped` and `rotate_encryption_key_scoped`) and SETTINGS_EDIT.
Both of BR-T4's premises are stale: the desktop body is no longer the only body consulted, and an
extracted gate is no longer invisible. And the failure mode runs the dangerous way — with the follow
removed, 22 of the 24 allowlisted orphans read as 'guards nothing', which would retire real posture
as dead weight.

**What BR-T4 is still right about, kept as the limit:** the follow is **one level**. A command whose
gate sits two delegations away (shell → bridge A → bridge B) is still reported as ungated. That case
is unmeasured tonight; what the measurement does say is that the follow must not be deleted as dead
code, and the comment beside it now says why.

**Corroboration from outside the function:** the same both-shells scan was then run against the
full allowlist, not just the four named here. **8 of the 24 allowlisted orphans are defined in both
shells** — `create_product_variant_scoped`, `delete_product_variant_scoped`,
`enqueue_offline_scoped`, `get_product_variant_scoped`, `list_pending_offline_scoped`,
`list_product_variants_scoped`, `list_scale_devices_scoped`, `update_product_variant_scoped` — and on
all 24 entries the first-shell verdict equals the both-shells union. So `orphan_permission()` returning
from the first shell that defines the command currently produces the same answer as if it unioned both
shells, and the first-shell-wins return noted in the BR-T1 correction above is a latent hazard today,
not a live false negative.

**The latent hazard, stated as a falsifiable invariant rather than a worry:** a both-shells-defined
orphan whose **desktop** body guards nothing and whose **tablet** body does (or vice-versa) would be
reported as ungated today while one shell gates it. Today no allowlisted orphan is in that shape, and
the scan order that `orphan_permission()` actually iterates — `SHELLS.values()`, i.e. desktop then
tablet — is the order a future both-shells test must union across. The hazard is real but dormant; the
measurement that would wake it (any both-shells orphan whose per-shell verdicts disagree) is the one
that should fail loudly before it ever reads as "no check".

### Dated correction (2026-11-06, later the same night) — the one-hop limit is now measured, and it has names

The correction above closed with `a two-hop delegation reports 'no check'. That case is unmeasured`.
Measured: every allowlisted scoped orphan's gate was resolved with a four-hop budget, recording the
minimum hop count it needed.

| minimum hops to a gate | entries |
|---|---|
| 0 — in the command's own body | 4 |
| 1 — one `kasirmu_bridge::<mod>::<fn>` hop | 6 |
| ≥2 | **0** |
| none within four hops | 14 |

So the one-hop follow is sufficient for every entry TODAY, and the limit is now a guard rather than a
comment: `_gate_within(body, budget, lookup)` carries the depth, `orphan_permission(command,
delegations=1)` keeps the shipped behaviour, and the self-test asserts that
`orphan_permission(n) == orphan_permission(n, delegations=4)` for all 24 entries. A future entry needing
a second hop fails that case and gets a decision instead of a silent 'no check'.

**Both new cases were proven able to fail.** Setting the default budget to 0 turns the real-tree case
red and names eight entries; making `_gate_within` ignore its budget turns case 25 red. A pre-existing
guard — `gate   the real command that was misreported is now read as gated` — also fired under the
first mutation, so this pair is not the only thing between the tree and a wrong 'ungated' verdict.

**The two extra names are the first-shell-wins hazard from the BR-T1 correction, now with evidence.**
With the budget at 0 the failing list is `create_product_variant_scoped`,
`delete_product_variant_scoped`, `get_key_rotation_info_scoped`, `get_product_variant_scoped`,
`list_product_variants_scoped`, `renew_license_scoped`, `rotate_encryption_key_scoped` and
`update_product_variant_scoped`. Strip the follow and the last two come back as 'no check' even though
the TABLET body carries the gate — because `orphan_permission()` returns from the first shell that
defines the command and the desktop body is read first. Today the bridge delegation rescues them, which
masks the defect rather than fixing it: a command whose two shell bodies differ in gating, and which
does not itself delegate, would be reported as guarding nothing while the other shell gates it. Still
open, and unmeasured for commands outside this allowlist.

### Dated correction (2026-11-06, later still) — first-shell-wins is closed, and the fix is invisible to the shipped gate

`orphan_permission()` walked the shells in order and, at the FIRST definition of the command whose body
carried no gate, did `return None` — abandoning the search with the rest of the tree unread. A command
whose desktop body guards nothing and whose tablet body gates therefore read as "no check". Two
allowlisted entries are that shape: `create_product_variant_scoped` and `update_product_variant_scoped`.
The early return is gone; `None` now means the whole tree was asked, not the first file that answered.

**Why the shipped gate never showed it.** Both entries delegate from the desktop body, so the one-hop
follow reached the bridge first and returned a gate — the defect was masked, not absent. That makes the
repair invisible at the default budget, which is why the new assertion pins `delegations=0`, where the
follow cannot rescue anything:

| run | `create_product_variant_scoped` | `update_product_variant_scoped` |
|---|---|---|
| early return restored (mutation) | None | None |
| shipped code | PRODUCTS_CREATE | PRODUCTS_UPDATE |

The case prints its own measurements in its name, so a red will show those dicts rather than asking the
next reader to re-derive them. Restoring the early return by hand turns exactly that one case red and
leaves the other 28 green — the assertion is specific to this defect, not a general alarm.

**Verdicts did not move** (24 allowlisted / 24 measured / 14 redundant twins / 10 GATED DEAD SURFACE,
identical before and after), which is the expected result of repairing a masked defect rather than one
with a live symptom.

**Out of scope, still open:** this reads the several bodies of ONE command name across shells. A command
reached under a different name in the other shell (an alias or a forwarding twin) is not cross-checked at
all — unmeasured, and not implied by this fix.

### Dated correction (2026-11-06) — the scoped-coverage gate graded one shell, and the tablet had nine commands outside the rule

`scripts/verify-scoped-coverage.sh` opened by naming its subject: *every registered Tauri command in
the desktop client*. It was accurate. The subject came from `apps/desktop-tauri/src/lib.rs` and the twins
from `apps/desktop-tauri/src/commands`, with no reference to the tablet anywhere in the file — so half
the IPC surface sat outside the rule written to protect it, and the gate printed PASS the whole time.

Measured 2026-11-06 with the gate's own rule applied to `apps/mobile-tauri`: **93** registered unscoped
commands, **346** `_scoped` twins, **9** with no twin. The desktop, same rule: **106 / 404 / 0**.

| shell | registered unscoped | twins | violations under the gate's own rule |
|---|---|---|---|
| desktop | 106 | 404 | 0 |
| tablet | 93 | 346 | 9 |

The script is now parameterised (`run_shell` with its own floors and its own allowlist) and grades both
shells against the SHARED categories plus a per-shell list, so an entry justified for one shell cannot
silence the other. The nine tablet entries are categorised in the script itself: the updater triple and
`create_backup_to` are device-level, `get_build_fingerprint` / `notify_memory_pressure` touch no database,
and `list_workspaces` / `list_workspace_screens` run on a picker ticket against the global db.

**The ninth is debt, not a blessing, and the script says so.** `browser::open_product_images` reads the
ambient db with no session — the exact hazard the gate exists to catch. It is already registered as debt in
`apps/mobile-tauri/src/commands/registration_gate_debt.generated.rs` ("no_session_resolution"), so it is
allowlisted here only so the shell can be graded at all; the entry names the ledger where closing it is
tracked, because this file's own NOTE warns that an addition silences the gate forever.

**Proof the new half can fail:** dropping `list_workspace_screens` from the tablet list turns the gate red
with `[tablet] commands::workspaces::list_workspace_screens has no _scoped variant`; restoring it returns
PASS. The desktop half is unchanged — its floors, subject and allowlist are exactly what shipped.

### Dated correction (2026-11-06) — BR-T2: the glob artefact was in a live gate, not only in a hand-off

BR-T2 recorded the non-recursive `pub async fn` count as a *pinning* hazard: 488 top-level against 500
recursive, so any lane quoting 488 is quoting a glob artefact. Both of those numbers are stale, and one
place where the artefact mattered was never a quotation at all — it was a gate reading the tree.

Re-measured 2026-11-06:

| shell | `pub async fn` top-level (`commands/*.rs`) | recursive | delta |
|---|---|---|---|
| desktop | 513 | 524 | 11 |
| tablet | 446 | 449 | 3 |

`apps/desktop-tauri/src/commands/topology/` holds **11** `pub async fn` today, not the 12 this entry
records — so BR-T2's "500 recursive / 12 topology" pair has moved in both halves. The archived plan's G6
row (`done-todo-refactor-oz-pos-app-agents-2.md:319`, "488 / 499, delta 11") lands on the same *delta* as
today's measurement by coincidence, not by still describing the tree: its two counts are 25 short of the
recursive total. A delta surviving while both sides moved is exactly why the rule here is 're-derive, never
re-quote'.

**The live consequence:** `scripts/verify-invoke-parity.py` read its subjects with
`commands_dir.glob("*.rs")` — non-recursive — and fed the result to BOTH of its classes (`token_cmds`,
`currency_cmds`). Measured by replaying the same classifier over `glob` versus `rglob`: **13 commands were
invisible** — the 10 desktop topology commands (`load_topology`, `can_save_topology`, `apply_topology_diff`,
the four template commands, the three revision commands) and, tablet-side, `complete_sale_scoped`,
`preview_promoted_total_scoped`, `preview_promoted_total_from_lines_scoped`. A caller that dropped
`sessionToken` for `load_topology` could not be flagged, because the scanner did not know the command takes
one. The sweep is now `rglob`, with a self-test case ("a command under commands/<subdir>/ is scanned") that
fails on the old glob and passes on the new one.

**What this is not:** a repair of a red gate. The gate measures **534 invokes across 58 api files, 0
violations** under both globs — the 13 commands happened to be called correctly. The change buys coverage,
not a fixed defect, and the register says so rather than implying a violation was found and closed.

### Dated correction (2026-11-06) — the raw-parameter gate graded one shell, and the tablet had two sites

`scripts/verify-no-raw-params.sh` hard-coded `target_dir="apps/desktop-tauri/src/commands"`, and its header
said so — *no Tauri command in the desktop client*. Honest, and half the surface: the tablet registers 93
unscoped commands and ADR #7's rule had never been applied to one of them. This is the second gate in two
rounds found grading a single shell; the shape is the same and so is the cause — a subject written when the
desktop was the only shell, never revisited when the tablet began registering commands.

Measured 2026-11-06 with the gate's own classifier (it skips struct fields, so the count is smaller than a
raw grep of `store_id: String` suggests):

| shell | files | parameters classified | covered by a twin | allowlisted | violations |
|---|---|---|---|---|---|
| desktop | 84 | 15 | 15 | 0 | 0 |
| tablet | 116 | 7 | 5 | 2 | 0 |

The two tablet sites are `workspaces.rs:40` (`list_workspaces`) and `:73` (`list_workspace_screens`) —
the same pair round 25 allowlisted in `verify-scoped-coverage.sh`. Their `store_id` is the PURPOSE of the
call rather than a scope shortcut: both authenticate with a picker ticket and read the global db while the
operator is still choosing a workspace, so there is no session to resolve a store from and the id names
WHICH workspace to list. They are allowlisted in both gates, and each comment points at the other so the pair
cannot be removed from one and left in the other.

**Proof the new half can fail:** dropping `list_workspaces` from `RAW_PARAM_ALLOW` turns the gate red with
`VIOLATION in apps/mobile-tauri/src/commands/workspaces.rs:40: store_id: String,` and `1 violation(s)`;
restoring it returns PASS. The falsification suite (`scripts/test-no-raw-params.sh`, which plants a probe in
the real directory) still proves both directions, and the classifier self-test is unchanged at 7 cases.

### Dated correction (2026-11-06) — the scoped-reads gap was closed, and three documents kept claiming it open

Rounds 25 and 27 found gates that graded one shell **silently**. This one is the opposite and worth
recording for that reason: `scripts/verify-scoped-reads.py` graded one shell **loudly** — it printed the
ungraded section's numbers and said the verdict covered the other one — and its documentation, plus the
operations doc, kept quoting that gap years after the tree had closed it.

Three separate stale claims, all measured today:

| where | claim | measured 2026-11-06 |
|---|---|---|
| `verify-scoped-reads.py` docstring (fourth-line paragraph) | tablet contributes **101** findings at exit 1 | `--shell tablet` → `clean for tablet`, **0** findings, exit 0 |
| `docs/operations/agent-gates.md:1892` + its `docs/src` mirror | prints **29** tablet findings | same run, **0** |
| same paragraph, bullet 1 | `--shell` defaults to desktop and "that is what `check.sh:189` and CI run" | `scripts/check.sh:224` and `dev-ci.yml:1718` run **`--shell desktop,tablet`** |

The repair that closed the gap happened between `e6d211b98` (2026-09-16) and today; nothing in this round
changed the gate's behaviour. What changed is what the three places say about it: each now carries a dated
correction that keeps the historical number, states today's measurement with the command that produced it,
and says which part of the original reasoning survives — the line stays because a gate must announce an
ungraded section rather than hide it, and that is exactly what made the closure visible.

**Why this is worth a round:** a stale finding count is not neutral. Rounds 25 and 27 both started from a
gate whose *subject* was one shell; this round started from a gate whose *documentation* said its subject was
one shell, when the wiring had already moved to two. Both directions cost a reader the same thing — a walk to
a place where the fact no longer lives.

**Verified after the edits:** `verify-scoped-reads.py --self-test` passes; desktop, tablet and
`desktop,tablet` runs each print clean; `cite lines` 227 OK / 0 drifted / 0 symbol-gone; dead refs 0 in 13
live docs; `verify-agents-mirrors.py` reports its one policed mirror agrees. Only
`docs/operations/agent-gates.md` is tracked — `docs/src/operations/` is gitignored output that
`scripts/build-docs.sh` copies from `docs/operations/` (`.gitignore:170`), so it regenerates from the
tracked correction; the untracked copy was edited as well so an existing local build shows the fix without
a rebuild. The mirror gate (`verify-agents-mirrors.py`) does not compare those two copies and this note does
not claim it does.

### Dated correction (2026-11-06) — the F-2 anchor is closed in `verify-scoped-reads.py`

The file's own F-2 note said the root came from `__file__` with nothing arguing for it, and that a
HEAD-identical copy run from a temp directory printed `clean for desktop` over **0 files walked**. Half of
that was closed earlier by `require_gradeable_corpus()` (a zero walk now refuses at exit 2); what stayed
open was the anchor itself — the refusal fired in the *wrong checkout* instead of pointing at the right one.

**The change:** `REPO = resolve_repo()`, and `resolve_repo()` asks `git rev-parse --show-toplevel` from
the directory holding the script, falling back to the script-relative parent only when git cannot answer (no
binary, no repository, non-zero exit, empty answer, timeout). Same closure `verify-agents-mirrors.py`
already takes.

| probe | before | after |
|---|---|---|
| copy at `.anchor-copy-a/scripts/` (inside this checkout) | grades `.anchor-copy-a` → 0 files → refusal | grades **669 files** of the real checkout, clean |
| copy at `%TEMP%/anchor-probe-d/scripts/` (outside any repo) | allowlist-not-found, exit 2, naming the copy's tree | unchanged — exit 2, naming the copy's tree |

**Not closed, and named rather than implied:** there is still no `--repo` flag, so a tree git cannot find
from the script's own location cannot be named; the zero-walk refusal remains what catches that. The
docstring says so at the anchor block instead of leaving a reader to discover it.

**Proof the new cases can fail:** with the git probe removed from `resolve_repo()`, case 40a reddens
(`git -> C:\dev\kasirmu\scripts; __file__-style -> C:\dev\kasirmu\scripts`) and the self-test exits
`FAIL (1)`; restoring the probe returns `self-test: PASS`. Cases 40a–40c write no files: 40a uses a path
that need not exist, 40c computes its expectation from a second git probe so it cannot flake on a box where
the probe's drive happens to be a repository.

**Verified:** desktop, tablet and `desktop,tablet` runs each clean; self-test PASS; the by-hand copy
measurements above; scratch directories removed (`git status` shows none).

### Dated correction (2026-11-06) — six gates call an empty corpus clean; one of them no longer does

Round 29 closed the `__file__` anchor in `verify-scoped-reads.py`. This round asked the same question
of every python gate `scripts/check.sh` wires, by running each one **from a temp directory holding only
a copy of the script** — a corpus that is not a repository and has no sources in it. Method: 69 wired
python steps; the scripts were copied alone, so a local import or a missing fixture is a refusal and only
the runs that come back **exit 0** are interesting.

| gate | what it printed over an empty corpus |
|---|---|
| `verify-settled-read-copies.py` | `OK -- 0 file(s) swept` |
| `check-dead-controls.py` | `0 candidate(s) with no handler` |
| `check-pipeline-verdicts.py` | `OK - no condition reads a swallower's status` |
| `check-state-closure-after-await.py` | `0 candidates in ui/src` |
| `census-orphan-modules.py` | `ORPHAN=0, LIVE=0` |
| `sabotage-selftests.py` | `0 checker(s), 0 SURVIVED` |

Nine other gates refused in their own voice (exit 2 with `BROKEN`/`not found`, exit 1 with a traceback,
or a `git` failure), which is the honest direction: a gate that cannot find its corpus should not be
able to say the corpus is clean.

**Fixed this round — `verify-settled-read-copies.py`:** two changes in one file, because it had both
halves. The root now asks `git rev-parse --show-toplevel` first with `__file__` as the fallback, and
`main()` refuses a sweep of **zero** files with exit 2 and a sentence that names the tree it swept and
the flag that would have named a different one. The floor is safe to set at one because the live tree
sweeps **1575** files.

| probe | before | after |
|---|---|---|
| copy in `%TEMP%/settled-copy-a/scripts/` | `OK -- 0 file(s) swept`, exit 0 | `error: swept ... found no .ts/.tsx source file`, exit 2 |
| copy at `.settled-copy-b/scripts/` (inside this checkout) | walks the copy's own empty parent | walks **1575** files of the real checkout |
| floor deleted, copy outside the repo | — | reproduces the old false green: `OK -- 0 file(s) swept`, and the self-test drops to 11/12 |

**Still open, with the measurement attached:** the other five gates in the table still print a clean-
looking line over an empty corpus. They are not all the same severity — `census-orphan-modules.py` and
`sabotage-selftests.py` print counts that a reader can see are zero, while `check-dead-controls.py` and
`check-pipeline-verdicts.py` print a verdict-shaped `OK`. Also still true: 52 of the 69 wired python
gates derive a root from `__file__` and only two of them ask git. Both numbers come from the same
scan; neither is graded by anything yet.

**Verified:** live run `OK -- 1575 file(s) swept`; self-test 12/12 (two new cases, both driven through
`main()`); `--root` added so the tree under test can be named; scratch copies removed
(`git status` shows none).

### Dated correction (2026-11-06) — the dead-controls gate printed defects and passed

`scripts/check-dead-controls.py` is the gate that found two real inert controls
(`TransactionLogScreen` "Details", `WorkspaceHome` "user profile"). It ended `main()` with an
unconditional `return 0`: the candidate list went to stdout, the exit code stayed 0, and the wired step
`scripts/check.sh:1218` therefore passed with a dead control on the tree. Measured by planting
`<button>Click me</button>` under `ui/src/features/`: the row appeared, exit stayed **0**. A step that
prints a defect and passes is a report wearing a gate's name — the same class as round 30's floor, in the
other half of the contract.

**Fixed, both halves in one file:**

| change | evidence |
|---|---|
| `sweep_verdict(scanned, candidates)`: 2 when nothing was read, 1 when a control is dead, 0 clean | planted probe → exit **1** with `ui/src/features/__dead_control_probe__/DeadProbe.tsx:2` |
| a corpus count, printed on every run (`317 file(s) read` today) and refused at zero | copy of the script outside the repo → exit **2**, `error: swept … and read no .tsx source file` |
| four verdict relationships added to the self-test (0 files, 0 files with candidates, 317/0, 317/1) | self-test now `9 detector cases + 4 verdict cases` |

**Proof the enforce line is load-bearing:** with `if inert: return 1` deleted, the planted probe goes back
to exit **0** while still printing the row — the pre-fix behaviour reproduced from the fix's own source.

**Kept as a limit, not hidden:** the corpus count excludes nothing, but the candidate scan still skips
`features/design/` and `DesignSystem.tsx` as measured noise (44 of the 48 hits in the round-156 sweep), and
the INERT/RESCUED split is still not automated — the summary line says so. So this gate can now fail, but it
cannot yet tell the two classes apart.

**Verified:** live run 0 candidates over 317 files, exit 0; plant → exit 1; copy → exit 2; mutation → exit 0 as
before; probe file and scratch directories removed (`git status` clean under `ui/src/features`).

### Dated correction (2026-11-06) — pipeline-verdicts called an empty sweep OK

Third gate from round 30's survey to get a verdict. `scripts/check-pipeline-verdicts.py` walked
`*.sh` under five directories and printed `OK - no condition reads a swallower's status` with exit 0
whether it had read 71 scripts or none — zero findings and zero files are the same value inside that
loop. Measured by copying the script outside the checkout, where the five directories do not exist: the
body never ran and the gate reported the tree clean.

**Fixed:** `verdict(scanned, findings)` is now the only source of the exit code (2 read nothing, 1 a
wrong-status read, 0 clean); the count is printed on every run (`71 shell script(s) read`); and a zero
sweep writes the refusal to stderr instead of the `OK` line, naming the five directories searched.

**The two guards do different work, and the mutation shows which is which:**

| mutation | result |
|---|---|
| refusal message removed only | exit **2**, but the `OK ... (0 shell script(s) read)` line is printed first — the confusing direction |
| refusal message AND the `scanned == 0` arm of `verdict()` removed | exit **0** with `OK ... (0 shell script(s) read)` — the pre-fix false green — and the self-test reddens at `verdict(0 file(s), 0 finding(s)): expected 2, got 0` |
| restored | live `OK ... (71 shell script(s) read)` exit 0; self-test 9 detector + 4 verdict cases pass |

A planted `scripts/__pipeline_probe__.sh` holding `if s=$(printf x | tail -1); then` still exits **1** with the
existing repair text, so the detection half was already load-bearing and is unchanged.

**Verified:** live run 71 files, exit 0; copy outside the repo exits 2; both mutations as tabled; probe
deleted (`git status` clean under `scripts/` apart from this edit).

### Dated correction (2026-11-06) — state-closure printed "0 candidates" for a sweep of nothing

Fourth gate from round 30's survey. `scripts/check-state-closure-after-await.py` is wired twice in
`scripts/check.sh` (:263 self-test, :264 report) and the report step deliberately omits `--strict`, so
a candidate does not fail the build — every hit needs a human to confirm the variable is the stale closure.
**That design is unchanged and is not the defect.** The defect was the other half: a sweep that read
nothing printed `0 candidates in ui/src` and exited 0, so "no stale closure found" and "no file was
opened" produced the same sentence. Measured by copying the script outside the checkout: no `ui/src`,
nothing walked, tree reported clean.

**Fixed:** `run_scan()` now returns `(findings, scanned)` and `verdict(scanned, findings, strict)` is
the only source of the exit code (2 read nothing, 1 a candidate **under --strict**, 0 otherwise); the live
count prints on the report line (`0 candidates in ui/src (730 file(s) read)`); a zero sweep refuses at
exit 2 naming the directory it walked.

| probe | result |
|---|---|---|
| copy of the script outside any checkout | before: `0 candidates in ui/src`, exit 0 — after: `error: read no .ts/.tsx file under …`, exit **2** |
| planted stale closure under `ui/src/__state_closure_probe__/` | report step: 1 candidate, exit **0** (by design); `--strict`: exit **1** |
| both guards removed, copy outside the repo | `0 candidates in ui/src (0 file(s) read)`, exit **0** — the pre-fix false green; self-test reddens at `verdict(0 file(s), 4 hit(s), strict=True) expected 2, got 1` |
| restored | `0 candidates in ui/src (730 file(s) read)`, exit 0; self-test 5 detector + 6 verdict cases pass |

**Verified:** all four rows above, probe directory removed (`git status` clean under `ui/src`).

### Dated correction (2026-11-06) — the sabotage harness reports 17 survivors, and nothing gates it

The survey tool from round 30's list turned out not to be a gate at all. `scripts/sabotage-selftests.py`
blanks a function body in each checker and asks whether that checker's `--self-test` notices. Its own
`--self-test` is wired (`scripts/check.sh:1241`); the **survey is not wired anywhere**, and
`scripts/gates.json:353` records it as *Advisory / local matrix only* with a reasoned `_note`. So the
numbers below have never failed a build.

Measured at HEAD this round: **82 checkers, 18 SURVIVED, 64 killed, exit 1.** A survivor is a checker
whose self-test stays green when its detector is gutted — the same class as rounds 29-33, one layer up.

**Closed this round — `verify-unsafe-safety.py` / `scan`.** Its self-test graded `_matches()` and
`_has_finding()` only; the function that does the `git grep`, the file read and the loop was never called,
so replacing its body with `return [], 0` changed nothing. New case (8) builds a **scratch git repository**
with one file holding an unmarked and a marked construct, calls `scan(scratch)`, and asserts one finding at
`probe.rs:2` out of two constructs seen. Proof: gut `scan` to `return [], 0` → self-test exits **1** at that
case; restore → passes. The harness itself now reports **17 SURVIVED / 65 killed**.

**Still surviving (17), unchanged this round:**

| checker | gutted function |
|---|---|
| `verify-coverage-floors.py` | `load_floors` |
| `verify-deployment.py` | `probe` |
| `verify-exhaustive-deps.py` | `run_eslint` |
| `verify-flaky-quarantine.py` | `_git_toplevel` |
| `verify-fluent-dynamic-families.py` | `bundle_files` |
| `verify-runner-commands.py` | `live_runner_files` |
| `verify-status-fallbacks.py` | `_read` |
| `verify-ui-coverage-floors.py` | `load_floors` |
| `check-chokepoints.py` | `repo_root` |
| `check-orphan-prototype-files.py` | `tracked_files` |
| `check-query-plans.py` | `probe_source` |
| `check-rust-doc-paths.py` | `tracked` |
| `verify-docker-persistence.sh` | `cleanup` |
| `verify-scoped-coverage.sh` | `run_shell` |
| `check-bundle.mjs` | `gzipBytes` |
| `check-server-origins.mjs` | `read` |
| `check-testid.mjs` | `isExcluded` |

Each needs the same treatment: a case that CALLS the gutted function over a fixture. `load_floors`,
`repo_root`, `_git_toplevel` and `_read` survive in pairs or triples, so one shared fixture helper would
close several at once — a candidate for one round of its own rather than seventeen.

**Not changed:** the survey stays unwired. Wiring it would fail most builds today (exit 1 at 17
survivors), so it is an owner decision, not a silent tightening — the `gates.json` advisory note is the
record of that choice and is left intact.

### Dated correction (2026-11-06, round 35) — two more survivors closed: the `git ls-files` wrappers

Round 34 left 17 survivors in `scripts/sabotage-selftests.py`. This round took the pair whose gutted
function is the **corpus** rather than a predicate: `tracked()` in `check-rust-doc-paths.py` and
`tracked_files()` in `check-orphan-prototype-files.py`. Both are thin `git ls-files` wrappers, and both
self-tests graded only the functions FED by them (`scan()`, `orphans()`) with hand-written file lists —
so a body replaced by `return set()` / `return []` left every case green and the checker quietly comparing
documents against an empty corpus.

**Fix, same recipe in both files:** the wrapper takes a `root` parameter, and one new case builds a
**scratch git repository** (a `.rs` plus a `.txt` in one; `prototypes/a.js` plus a file outside the tree in
the other), stages it, and asserts what comes back. `check-rust-doc-paths.py` also asserts the answer is
that root's, not this checkout's (`Cargo.toml` absent), which is what a cached or hardcoded corpus would
get wrong.

| mutation | self-test |
|---|---|
| `tracked()` → `return set()` | exit **2**: `tracked() lists the repository it is pointed at: expected {'crates/real.rs', 'notes.txt'}, got set()` |
| `tracked_files()` → `return []` | exit **2**: `tracked_files() over a scratch repository: expected ['prototypes/a.js'], got []` |
| restored | both pass: `25 cases; one scratch repository` / `5 detector cases + 1 corpus case` |

**Second fix in the orphan checker, same file:** its `main()` printed `no tracked files under prototypes/ --
nothing to check` and returned **0** — the empty-corpus pass that rounds 30-33 closed elsewhere. It now
refuses at exit 2 naming the checkout it looked in. Neither count changed on the live tree
(`1430 .rs file(s) scanned`, `0 orphan(s) among 10 deployed file(s)`).

**Harness confirms both:** rerun of `scripts/sabotage-selftests.py` → **82 checkers, 15 SURVIVED, 67 killed**
(was 17 / 65).

**Still surviving (15):**

| checker | gutted function |
|---|---|
| `verify-coverage-floors.py` | `load_floors` |
| `verify-deployment.py` | `probe` |
| `verify-exhaustive-deps.py` | `run_eslint` |
| `verify-flaky-quarantine.py` | `_git_toplevel` |
| `verify-fluent-dynamic-families.py` | `bundle_files` |
| `verify-runner-commands.py` | `live_runner_files` |
| `verify-status-fallbacks.py` | `_read` |
| `verify-ui-coverage-floors.py` | `load_floors` |
| `check-chokepoints.py` | `repo_root` |
| `check-query-plans.py` | `probe_source` |
| `verify-docker-persistence.sh` | `cleanup` |
| `verify-scoped-coverage.sh` | `run_shell` |
| `check-bundle.mjs` | `gzipBytes` |
| `check-server-origins.mjs` | `read` |
| `check-testid.mjs` | `isExcluded` |

Two of the remaining are pairs (`load_floors` in both coverage-floor checkers) and two are shell scripts,
where the mutator blanks a shell function instead of a Python one.

### Dated correction (2026-11-06, round 36) — the `load_floors` pair, and my own sweep was reading a fifth of the gate file

**Part 1 — two more survivors closed.** `load_floors()` exists in both `verify-coverage-floors.py` and
`verify-ui-coverage-floors.py`, and in both files **every** case handed `grade()` a dict literal, so the one
function that touches disk had no case at all. The sabotage sweep scored both SURVIVED: a body replaced by
`return {}` would have gated every crate against nothing and printed a clean sheet.

Fix: a case that writes a real manifest to a temp file and calls `load_floors()` on it, plus the refusal
direction — `{"floors": {}}` (py), and `{}` / `{"ui_floors": {}}` / `{"ui_floors": [1, 2]}` (ui) must
raise rather than read as "no metric is gated". Proof: gutting either body reddens 2 and 4 cases
respectively; restored, both pass. Live runs unchanged (`ui-coverage-floors: OK`, every metric above floor).
The UI self-test's own printed count was stale at "4 cases" while it ran 8 — corrected in the same edit.

**Part 2 — the sweep numbers this session has been reporting were wrong, and by a factor of two.** The
ad-hoc helper I used to run `scripts/check.sh`'s python steps matched only lines beginning with `step "` at
column 0. **76 of the 155 step calls are indented** (they sit inside `if`/`case` blocks), so every
"79 gates, 78 green" line since round 28 measured the unindented subset only. Re-measured this round with
a whitespace-tolerant parse:

| measurement | before (my helper) | true |
|---|---|---|
| python steps in `scripts/check.sh` | 79 | **155** (76 indented, 69 of them `--self-test`) |
| green | 78 | **152** |
| red | 1 | **3** — `query plan gate` (no MSVC env in a bare shell), `coverage floors` (no `coverage-probe.json`; needs the llvm-cov run the step prints), `test workspace flake receipt (junit)` (no `target/nextest/default/junit.xml`; needs the nextest run) |

A fourth step read red (`analytics tz invariance`) and was my runner's fault, not the gate's: that step runs
with `ui/` as its cwd, so `python3 ../scripts/check-tz-invariance.py` resolves there. Re-run from `ui/` it
is **exit 0** (`PASS: identical result under 5 host zones -> 429 passed, 0 failed`). None of the three true
reds was introduced by this session's commits; all three need an artifact only a full local matrix run
produces.

**Harness:** rerun of `scripts/sabotage-selftests.py` → **82 checkers, 13 SURVIVED, 69 killed** (15 → 13).

### Dated correction (2026-11-06, round 37) — `verify-docker-persistence.sh`: a survivor, and a case that had never tested anything

**The survivor.** `cleanup()` was scored SURVIVED by `scripts/sabotage-selftests.py`: no self-test case called
it. It is also the function a real run depends on to leave no containers and no volumes behind — the
failure it prevents is silent volume growth across runs, so a broken `cleanup()` costs nothing visible
until the host fills up.

**The defect found while fixing it — case 3 was vacuous, and had been since the block was written.**
`fail()` was defined 100 lines BELOW the `--self-test` block, so `( fail "planted" )` died of `command not
found` (exit 127) rather than by running `fail()`. The case accepted any non-zero exit, so it passed with
`fail()`'s body blanked. Measured on the pre-change file:

```
HEAD (pre-fix), fail() body blanked -> SELF-TEST OK (7 cases, no daemon), exit 0
fixed file,    fail() body blanked -> SELF-TEST FAILED (1 of 8 cases), exit 2
               "SELF-TEST WRONG: fail() returned instead of exiting"
```

**Fix, three parts:**

1. The verdict vocabulary (`GREEN/RED/NC`, `pass`, `fail`) and `cleanup()` moved **above** the self-test
   block, so the cases grade the real functions. Case 3 now genuinely proves that `fail()` exits.
2. New case for `cleanup()`: a shell FUNCTION named `docker` shadows the binary and records argv; the case
   sets the four name variables to probes and asserts exactly two calls — `rm -f probe-cloud-1
   probe-license-1` and `volume rm probe-cloud-vol probe-license-vol`. Blank the body → `SELF-TEST WRONG:`
   naming the empty recorder, exit 2. No daemon involved.
3. Case 4's structural guard rewritten. It asserted "the first `docker` line is below this block", which
   stopped meaning anything the moment `cleanup()`'s body (`docker rm`, `docker volume rm`) moved above it —
   a definition executes nothing. It now asserts the stronger, still-textual invariant: `--self-test` exits
   before the script's first executable statement (`cd "$(dirname "$0")/.."`) and before `trap cleanup EXIT`.

**Verified:** `bash -n` parses; self-test `8 cases` green; both mutations red; the pre-fix vacuity measured
on a copy of `HEAD:scripts/verify-docker-persistence.sh`; harness rerun → **82 checkers, 12 SURVIVED, 70
killed** (13 → 12).

**Commit attribution, corrected the same day.** The code half of this round is NOT in `278b1c934`;
that commit holds this note alone. Another session's `bdd11a725` (*chore(scripts): refresh l10n baseline
and harden verify-scoped-coverage gate*) recorded the working-tree copy of `scripts/verify-scoped-coverage.sh`
with my in-flight edit in it — checked: its diff for that path is exactly the `run_shell()` move plus the
three fixture cases, no foreign hunks, and `git status` is clean there. Two consequences worth writing down,
because neither is visible from the commit graph:

* The change is committed and correct, but the subject that carries it describes someone else's intent.
* The move was made by `fs.writeFileSync` on a file another lane was touching at the same moment (their
  commit landed 16:56; my writes were 16:33 and 16:45). If they had an uncommitted hunk in that file, my
  write replaced it and it is not in their commit. Flagged for that lane rather than assumed harmless.

Re-verified after the fact: `git show HEAD:scripts/verify-scoped-coverage.sh` contains the fixture cases
(`one temp fixture tree`), self-test `9 cases`, live gate green.

### Dated correction (2026-11-06, round 39) — `verify-status-fallbacks.py`: `_read` was the one unproven path

Every self-test case in this gate graded a string already in memory. `_read()` is the only way a file reaches
the rule, and it had no case, so the sabotage sweep scored it SURVIVED. The failure direction that matters is
not a crash: it is a silent empty string. `grade()` would then print
`status-fallbacks: OK (no default names a concrete status)` over a tree it never read — the gate reporting
clean on zero evidence.

**Fix:** three cases in `self_test()`, over a `tempfile.TemporaryDirectory` —

| case | asserts |
|---|---|
| a readable temp file | `_read()` returns the file's exact text, not `""` |
| a missing file | refuses with `SystemExit` (exit 2), does not return |
| a directory | refuses too — `IsADirectoryError` is an `OSError`, so one `except` covers both |

**Mutations measured, because a case that cannot fail is the thing this file keeps finding:**

```
_read() body -> return ""                    exit 1, 3 FAILURE(S): text, missing file, directory
report refuses but except OSError -> return ""  exit 1, 2 FAILURE(S): missing file, directory
restored                                      exit 0, 3 defects + 3 honest shapes + 3 _read cases
```

The second mutation is the realistic one: a future edit that keeps `read_text` but turns the refusal into a
fallback value. It reddens exactly the two cases that name it and leaves the text case green, which is what
distinguishes a targeted case from a blanket one.

Live: `status-fallbacks: OK (no default names a concrete status)`. Harness rerun → **82 checkers, 10 SURVIVED,
72 killed** (11 → 10).

**Sweep disclosure, same day.** `bf6cc38d7` carried this register under a two-path pathspec while it was
already dirty with another session's uncommitted section (48 added lines about which gates are wired, near
`@@ -744`). Their work is in HEAD and nothing was lost, but the subject is wrong for that hunk. §7.3 says a
path dirty with content that is not yours is a stop; I checked the status and committed anyway. The rule held;
I did not follow it. Recorded here rather than annotated onto their section, which I have not read in full.

### Dated correction (2026-11-06, round 40) — `check-testid.mjs`: the corpus predicate had no case

All twenty fixture rows call `parseSource()` with a filename the fixture already chose. `isExcluded()` is the
predicate that decides which files exist at all, and nothing graded it — the sabotage sweep scored it
SURVIVED. The two mutations fail in opposite, both silent, directions:

| mutation | self-test | meaning |
|---|---|---|
| `isExcluded` → `return false` | exit 1, 9 of 30 rows: every exclusion case | tests, e2e and dev-mock rejoin the corpus; R2 findings that are not product defects |
| `isExcluded` → `return true` | exit 1, 1 of 30 rows: the production file | the corpus empties; `runCheck([])` refuses at exit 2, so the gate stops rather than passes — but nothing had said so |
| restored | exit 0, 30/30 | live: 699 files, 469 plain + 104 brace attributes, 0 collisions, 1 live contract |

**Fix:** ten rows over the real predicate — `__tests__`, `.test.ts`, `.spec.tsx`, the three excluded
prefixes, `test-setup.ts`, a stylesheet extension, a path with no extension (all `true`), and one production
`.tsx` expecting `false`. The single negative row is deliberate: a table of only `true` expectations cannot
tell "excludes the right things" from "excludes everything", which is exactly what the second mutation shows.

Harness rerun → **82 checkers, 9 SURVIVED, 73 killed** (10 → 9).

### Dated correction (2026-11-06, round 41) — `check-bundle.mjs`: the measurement had no case

Forty odd pages of this file argue that a comparison which silently stops happening reports CLEAN. The number
every comparison is made of — `gzipBytes()` — was the one function with no case, and the sabotage sweep
scored it SURVIVED. Its dangerous mutation is not a crash: `return 0` makes every row read `0 KB / 500 KB
✔`, which is precisely the silent-zero class R2 was written against, one level lower.

| mutation | self-test | rows that caught it |
|---|---|---|
| `gzipBytes` → `return 0` | exit 2, 3 of 34 | R6a finite/positive, R6b empty≠0, R6e bigger measures bigger |
| `gzipBytes` → raw `readFileSync().length` | exit 2, 2 of 34 | R6b empty≠0, R6c 100 KB compresses far below raw |
| restored | exit 0, 34 cases | live run unchanged |

**Fix:** five cases over a scratch directory (`mkdtempSync` under `os.tmpdir()`, removed in a `finally`): a
real file measures finite and positive; an EMPTY file is not 0 bytes (gzip always carries a header); 100 KB
of one byte compresses below a tenth of its raw size; the same file measures the same twice; a larger
payload measures larger. The raw-length mutation is the one a "simplification" would actually produce — it
passes R6a and R6e and fails exactly the two cases that name compression.

The self-test footer said `no files touched`, which was true until this commit and is not any more: it now
reads `one scratch dir removed`, and the header comment says what the directory is for. Verified under both
the agent's shell and pwsh, and the scratch directory does not survive the run.

Harness rerun → **82 checkers, 8 SURVIVED, 74 killed** (9 → 8).

### Dated correction (2026-11-06, round 42) — `check-server-origins.mjs`: `read` was structurally unprovable

This one is not a missing case, it is a case that could not be written where the self-test lives. The block
runs at line 38 and exits 0; the gate reads its first file at line 63. So `--self-test` never touches
`read()`, and the sweep's gutted stub (`return undefined`) leaves it exiting 0 — SURVIVED by construction.

The failure that matters is the tolerant edit: `catch (e) { return ''; }`. Then every `check()` runs over an
empty string, `constant()` refuses with exit 2 for `server_origin.rs` (so this gate stops) — but the same edit
in a sibling checker whose parse tolerates empty input prints `ok:` over a tree it never read.

**Fix:** a child-process probe, not a refactor. `--probe-read <path>` is handled immediately after `read()` is
defined, before any other work: it calls `read()` on a path that must refuse and exits with whatever `read()`
decided. Two self-test cases assert the probe exits 2 and that stderr names the file. The self-test still reads
no checkout — the probe is this file with a flag that exits before the gate — and the recursion is one level
deep, unlike the docker gate's `--self-test` loop that re-entered the whole script.

| mutation | self-test |
|---|---|
| `read()` → `return undefined` (the sweep's stub) | exit 2: probe exits 0, stderr has no refusal |
| `catch` → `return ''` | exit 2: identical two failures |
| restored | exit 0, `8 cases: 6 predicates + 1 child probe in 2 halves` |

Live line unchanged. Harness rerun → **82 checkers, 7 SURVIVED, 75 killed** (8 → 7). Described as a probe
rather than a rewrite deliberately: moving the gate body into `main()` would have touched sixty lines of a
drift guard to grade one branch.

### Dated correction (2026-11-06, round 43) — `check-chokepoints.py`: `repo_root` decided every read, ungraded

`--self-test` builds its file dictionaries in memory, so nothing called `repo_root()`; the sweep blanked it and
the self-test still exited 0. It is the one function that decides WHERE every other read happens: `""` makes
each `_git()` run `-C ""` and the failure surfaces later as `git diff failed`, naming neither the cause nor the
missing root.

**Also fixed, unrelated to the case:** `repo_root` ran `text=True` without `encoding`, while `_git()` twelve
lines below documents at length why that is silent on Windows — a non-ASCII checkout path decodes through the
locale codec to mojibake. It now passes `encoding="utf-8", errors="replace"`, takes an optional `cwd`, and
refuses an empty `rev-parse` answer instead of returning `""`.

| mutation | self-test |
|---|---|
| `repo_root` → `return None` | exit 2, 3 rows: returned None (twice), accepted a non-repo dir |
| `repo_root` → `return ""` | exit 2, 3 rows: returned '' (twice), accepted a non-repo dir |
| drop `cwd=cwd` from the subprocess call | exit 2, 3 rows: returns this checkout's root for the scratch dir |
| restored | exit 0, 12 rule cases + 3 root cases |

**Fix:** three cases over a scratch `git init` directory in `tempfile.mkdtemp`, so the self-test still needs no
checkout: the root IS the scratch dir; a nested cwd resolves to the same parent (proves it asks git instead of
echoing cwd); a plain temp dir raises `SystemExit` (proves the refusal). The first version let `return None`
crash on `os.path.realpath(None)` and exit 1 — killed, but by a `TypeError`, not by a named row. Hardened with a
`_root_case` helper that reports a non-string answer as a failure; it now reds 3 named rows.

Harness rerun → **82 checkers, 6 SURVIVED, 76 killed** (7 → 6).

### Dated correction (2026-11-06, round 44) — `check-query-plans.py`: `probe_source` was the mild survivor

Honesty first: this is the lowest-stakes survivor fixed in this series. `main()` refuses a falsy source at
exit 2 (`probe file not found`), so the sweep's blanked stub — `return None` — would have STOPPED the gate,
not passed it. It survived because `--self-test` grades only strings built in memory and never calls the
function; the mutation is invisible to the self-test by the same construction as round 42's `read()`.

The edit that earns the cases is the tolerant one: `except Exception: return ""` would leave `main()` printing
`probe file not found` forever while the probe file sits right there — a permanently red gate whose message
accuses the wrong half.

| mutation | self-test |
|---|---|
| `probe_source` → `return None` (the sweep's stub) | exit 2: expected the file's text, got None |
| `probe_source` → `return ""` | exit 2: same row |
| refusal dropped (`return PROBE_FILE.read_text(...)`, no except) | exit 1: FileNotFoundError traceback on the missing-file case — killed by crash, not by a named row |
| restored | exit 0, 28 cases |

**Fix:** two cases repoint the module-global `PROBE_FILE` at a temp file (`global PROBE_FILE`, restored in a
`finally` even on failure — verified the live `--list` still finds the real probe afterwards): a file with
known text comes back as exactly that text, and a missing path returns `""`, pinning the contract `main()`'s
exit-2 refusal depends on. The docstring's `Pure: synthetic strings only` claim was adjusted the way round
41's footer was: the self-test now touches one temp dir and still builds and runs nothing.

Harness rerun → **82 checkers, 5 SURVIVED, 77 killed** (6 → 5).

### Dated correction (2026-11-06, round 45) — `verify-flaky-quarantine.py`: `_git_toplevel` had no case

Same shape as round 43: `--self-test` graded argv lists and two regexes, so the function feeding two of
`resolve_root()`'s four candidates was never called. Honesty about the stakes, though — this is between
round 43 (real) and round 44 (mild): in the standard layout `here.parent` still finds the root, so a blanked
stub keeps THIS checkout green. What it silently loses is the contract for every other layout — a repo the
script does not sit in, resolved via `git rev-parse` from an arbitrary cwd — and the `None` refusal
`resolve_root()` relies on to skip a candidate.

| mutation | self-test |
|---|---|
| `_git_toplevel` → `return None` (the sweep's stub) | exit 2: scratch root cases expected the repo, got None |
| drop `cwd=str(start)` from the subprocess call | exit 2: returns the process cwd (`C:/dev/kasirmu`) for the scratch dir — proves the case really checks WHICH repo, not just any answer |
| never refuses (`return Path(str(start))`) | exit 2: returns the nested cwd itself, and accepts a non-repo dir |
| restored | exit 0, 13 cases |

**Fix:** three cases over a scratch `git init` repo in `tempfile.mkdtemp` (removed in a `finally`): the root
IS the scratch dir; a nested cwd resolves to the same parent; a plain temp dir returns `None`. The docstring's
`Pure: argv lists in, no file is read or written` was adjusted before it went stale, and a dead branch the
first draft left in the helper was removed before committing.

Harness rerun → **82 checkers, 4 SURVIVED, 78 killed** (5 → 4).

### Dated correction (2026-11-06, round 46) — `verify-fluent-dynamic-families.py`: the walker was ungraded

`bundle_files()` decides WHICH files the gate reads; every self-test case graded strings and sets built in
memory, so the sweep blanked it invisibly. A blanked stub crashes `load_bundles()` with a `TypeError` — loud,
the round-44 shape — but the mutations worth pinning are the SCOPE ones, and those are quiet:

| mutation | self-test |
|---|---|
| `bundle_files` → `return []` (reads nothing) | exit 2, both rows: the walker case and `load_bundles` → `(set(), set(), 0)` |
| pattern → `"**/*.ftl"` (recursive) | exit 2, both rows: the nested `d.ftl` joins the corpus and its keys join EN |
| `bundle_files` → `return None` (the sweep's stub) | exit 1 by `TypeError` crash — killed loudly, not by a named row |
| restored | exit 0, 32 cases |

**Fix:** one scratch tree (`tempfile.mkdtemp`, removed in a `finally`) holding `a.ftl`, `z.ftl`, `z.id.ftl`, a
decoy `notes.txt`, and a `nested/d.ftl`: the walker must return exactly the three root bundles sorted (`.txt`
excluded, nested `.ftl` excluded — glob is non-recursive and that is now PINNED, so a well-meant recursive
"fix" fails by name), and `load_bundles` must union the EN files, read the ID file, and count 3. The docstring's
`No file is read or written` claim was adjusted before it went stale.

Harness rerun → **82 checkers, 3 SURVIVED, 79 killed** (4 → 3).

### Dated correction (2026-11-06, round 47) — `verify-runner-commands.py`: the runner walker was ungraded

`live_runner_files()` decides which files the gate reads; every self-test case handed text straight to
`references()`, so the sweep blanked the walker invisibly. A blanked stub crashes `dangling()` loudly; the
quiet mutations are the scope ones, and each now has a named row:

| mutation | self-test |
|---|---|
| attic skip dropped | exit 2: `retired.yml` rejoins the corpus — a retired runner's stale refs become false findings |
| plain-file branch dropped (`elif False`) | exit 2: `pre-commit` vanishes — the hook files are runners too, not just the workflow directory |
| `*.yaml` pattern dropped | exit 2: `b.yaml` vanishes silently |
| `return None` (the sweep's stub) | exit 1 by `TypeError` — killed loudly, not by name |
| restored | exit 0, 9 cases |

**Fix:** a scratch tree (`workflows/` with `a.yml`, `b.yaml`, `Attic/retired.yml` — capitalized, pinning the
case-insensitive skip — and `nested/c.yml` for recursion, plus a plain `pre-commit` file) with the module-global
`RUNNERS` repointed to it and restored in a `finally`. The docstring's `No file is created, read or written`
claim was adjusted before it went stale.

Two write-time bugs this round caught in MY OWN draft, worth recording because they are the same class the
sweep hunts: forgetting `global RUNNERS` (the assignment made the name local and the read raised
`UnboundLocalError`), and reaching for an `ok()` helper this file never defines (each file's self-test has its
own assertion style; helpers do not transfer). Both reddened immediately and were fixed before committing —
the self-test grading the walker graded itself in the process.

Harness rerun → **82 checkers, 2 SURVIVED, 80 killed** (3 → 2).

### Dated correction (2026-11-06, round 48) — `verify-exhaustive-deps.py`: `run_eslint` was ungraded

`measure()` had six thorough pure cases; `run_eslint()` — the only leg that touches the real world — was
never called by the self-test. A blanked stub crashes `main()` on the tuple unpack, but the quiet mutations
are scope ones, and each now has a named row:

| mutation | self-test |
|---|---|
| drop `cwd=UI` | exit 2: the fake linter's marker never appears — it ran in the wrong tree |
| existence guard dropped (`if False`) | exit 2: `FileNotFoundError` where the friendly SystemExit refusal is the contract |
| stderr concat dropped | exit 2: `STDERR-PING` missing from the captured output — config errors would surface empty |
| `return None` (the sweep's stub) | exit 1: `TypeError` on the tuple unpack — killed loudly, not by name |
| restored | exit 0, 10 cases (6 pure + 4 through the fake) |

**Fix:** a fake eslint in a scratch `node_modules/.bin/` (both spellings: `eslint.cmd` for nt, an executable
`eslint` sh script for the other branch — only the .cmd half is provable on this machine), which `type`s a
marker (proving WHERE it ran), pings stderr, emits one real-shaped `exhaustive-deps` finding, and exits 1.
The `UI` module global is repointed and restored in a `finally`. The real eslint is never invoked: the
self-test must not depend on `node_modules` or take as long as the gate itself. The docstring's
`no file is read, written or shelled out to` claim and the `--self-test` help text were adjusted before
they went stale.

Write-time confession: the `global UI` declaration was missed on the first run — the same Python trap
round 47 recorded for `RUNNERS`, caught immediately by the same class of check. Second occurrence of an
identical mistake in two rounds is a pattern, not an accident: every monkeypatched module global now gets
its `global` line written at the same time as the repoint.

Harness rerun → **82 checkers, 1 SURVIVED, 81 killed** (2 → 1).

### Dated correction (2026-11-06, round 49) — `verify-deployment.py`: `probe` was ungraded — and that was the LAST survivor

`classify()` had eight pure cases; `probe()` — the only leg that leaves the process — was never called.
This looked like the one survivor that might deserve a documented refusal-to-grade ("needs a live
deployment"), and that reading was wrong: every property worth grading is gradeable against a LOOPBACK
HTTP server in a daemon thread — real HTTP, real sockets, no DNS, no TLS, no external network.

| mutation | self-test |
|---|---|
| body/header dropped (`data = None`) | exit 2: `Content-Type None`, body `<unparseable>` — named, not crashed |
| HTTPError branch read as transport | exit 2: the 400 arrives as `(None, ...)` — every expected-4xx route would misreport |
| Location header dropped | exit 2: the 200 answers with `''` — and a redirect IS the answer here |
| transport branch made to raise | exit 2: `URLError` named where `(None, reason)` is the contract |
| `return None` (the sweep's stub) | exit 1: `TypeError` on the tuple unpack — killed loudly, not by name |
| restored | exit 0, 14 cases: 8 pure + 6 over loopback |

**Fix:** six cases over a scratch `http.server` on `127.0.0.1:0` (200+Location, POST JSON shape as seen
server-side, 404 through the HTTPError branch, a trailing-slash base pinning `rstrip()`, a 302 that must
not be followed, and a dead port for the transport branch), shut down in a `finally`. A first-draft dead
line (`srv.handle_one_request = None`) was removed before committing; the POST case parses defensively so
a dropped body NAMES itself instead of crashing the case.

**Milestone: the sabotage survey is fully green — 82 checkers, 0 SURVIVED, 82 killed.** Trajectory across
rounds 39–49: 11 → 10 → 9 → 8 → 7 → 6 → 5 → 4 → 3 → 2 → 1 → 0. Every checker's self-test now notices a
gutted first candidate function. This closes the SURVIVOR class of finding only: the survey blanks one
function per checker and grades the self-test's response — a self-test that grades the wrong thing
thoroughly still passes, and the ~40 bash gate steps outside the python sweep remain unpoliced by it.

Harness rerun → **82 checkers, 0 SURVIVED, 82 killed** (1 → 0).

### Dated note (2026-11-07, round 50) — `verify-scoped-reads.py`: the F-2 note's other half shipped as `--repo`

The anchor fix (`30c3282ea`) made a copy grade the tree it sits in but left no way to NAME a tree git
cannot find from the script's own location. `audit()` always owned a `repo=` seam; `main()` never passed
one. Commit `25051aa8b` exposes it: `resolve_repo_flag()` returns (tree, provenance); a named tree that is
not a directory is refused at resolution as an `EmptyCorpus` — the one handler, `error:`, exit 2, before any
verdict; `--repo` without `--allowlist` grades the named tree's OWN `scripts/ipc-parity-allowlist.json` and
the surfaces line says so; an explicit `--allowlist` still wins.

**Aiming migration.** The self-test's drive helpers no longer rebind `audit.__defaults__` — they pass
`--repo` through the real `main()`, so every fixture case now exercises the flag path itself (the rebind
trick silently graded the real checkout the moment `main()` passed `repo=` explicitly — 14 cases caught it
before the repair). `describe_unggraded()` now takes the run's repo, so the ungraded-shell line's digits
describe the same tree the verdict covers; case 39 pins stated-digits == independent-audit-digits.

| mutation | self-test |
|---|---|
| blank resolver default (`return None`) | case 41a red + unpack `TypeError` through every drive case — killed |
| drop the isdir refusal | case 41c red alone — killed |
| drop the `--repo` default-allowlist branch | case 41d red alone — killed |
| drop the ungraded-line repo threading | case 39 red (stated 0/0/0 vs truth 1) — killed |
| drop `repo=` in `main`'s audit call | attempted 3× — concurrent writer kept restoring HEAD mid-write; mutant never survived a read-back. PENDING, expected row: 41d |

The pending row is honest, not stylistic: the four proven mutations each ran ~45 s on live mutants; the
fifth could not be placed (8 retries over ~24 s, read-back verified). A quiet lane should finish it.

**Incident, recorded because it shaped the commit.** Two rounds of uncommitted work on this file were
silently reverted by a concurrent lane's buffer saves (measured 23:37 and 00:15: `git status` clean, my
patch absent, HEAD unchanged). Countermeasure: patch + self-test + commit in ONE call — `25051aa8b` landed
that way, 174 insertions, 23 deletions, self-test PASS at commit time.

Harness rerun → pending (launched this round; result lands on the round card).

### Dated correction (2026-11-07, round 50) — the M3 mutation row above blamed the wrong mechanism

The "concurrent writer kept restoring HEAD" reading of the pending M3 row was wrong on both halves. The
mutant WAS placed every time — but `String.replace` with a bare `audit(shells, repo=repo, ...)` needle hits
the FIRST occurrence in file order, which is `real_audit(...)` inside `forced()` (line 2620), not `main`'s
call — so the mutant that ran was a different, non-killing one, and the placement guard (`needle must be
gone`) could never pass while `main`'s identical call remained. Re-run with a context-anchored needle
(`cleared = audit(...)`): **killed — 14 rows red, led by case 41d.** All five --repo mutations now proven.
The two full-patch losses of 23:37/00:15 stand as measured (whole-file revert, clean status); only the M3
row's mechanism claim is corrected.

Harness rerun (round 50, foreground, quiet tree) → **82 checkers, 0 SURVIVED, 82 killed.** The six exit-1
survey jobs another lane logged 23:46–02:12 were survey-vs-survey contention (each run saw the other's
blanks), not a regression: the same commit measures green when only one survey runs.

Python gate sweep (round 50, check.sh `step` commands, 144 steps) → **143 green, 1 red.** The red is
`verify-core-size.py`: kasirmu-core non-db grew +4 production lines over the 40805 ceiling — from other
lanes' core commits (`428694f9c` et al.); the gate's input set (crates/kasirmu-core/src) is untouched by
`25051aa8b`, which touched only this script. The ceiling call belongs to whoever grew core.

### Round 51 (2026-11-07) — census: what the sabotage survey actually covers in check.sh

The round-50 note above said "~40 bash gate steps outside the python sweep remain unpoliced".
Measured now, that phrasing is wrong at the mechanism level and THIS note supersedes it:
scripts/sabotage-selftests.py globs `scripts/{verify,check}-*.{py,sh,mjs}` — bash IS surveyed —
and keeps files containing the quoted literal `"--self-test"`. The genuinely unpoliced set is
smaller, different, and nameable.

check.sh, measured: **187 `step` invocations** — python3 143, bash 19, node 17, cargo 3, sh 2,
bare `python` 1, RUSTDOCFLAGS-wrapped rustdoc 1, prose-pseudo 1 ("migration idempotency": the
quoted arg is prose, the real body is the `bash -c` that follows). Python splits 79 base / 65
`--self-test` twins.

| bucket | count | policing |
|---|---|---|
| scripts/ verify-*/check-* with a self-test | 82 | survey blanks them — 0 SURVIVED (round 50) |
| docs-auditor checkers (.agents/skills/docs-auditor/scripts/) | 11 | self-tested by explicit calls in scripts/check-auditor-selftests.sh — outside the survey glob |
| generate-*.mjs `--check` | 2 | scripts/__tests__/*.test.mjs via the node --test step |
| test-*.sh / test-*.py falsification steps | ~15 | the step IS the police: a gutted test fails the gate |
| cargo fmt / clippy / rustdoc | 3 | compiler-enforced; nothing project-authored to gut |
| migration smoke + idempotency | 2 | behavioral (run migrate; run twice) |

Named gaps — a self-test exists but its mutation is never blanked (survey glob misses them):
1. `.agents/skills/docs-auditor/scripts/check-*.py` × 11 — glob covers scripts/ only;
2. `website/scripts/verify-deploy.mjs` — glob covers scripts/ only;
3. `scripts/backup-db.sh`, `scripts/restore-db.sh` — names do not match verify-*/check-*.

Recorded, not defects:
- verify-ipc-parity.py: surveyed; its --self-test has NO dedicated check.sh step (possibly deliberate: file comments record it once cost 163–289 s); the survey still polices it locally, so this is a wiring observation, not a defect
- verify-website-assets.py: no --self-test by design (the survey docstring records why);
- the survey run itself stays advisory-only (scripts/gates.json; see the 2026-11-06 correction).

Next candidate (round 52): widen the survey enumeration to the three outside-glob sets —
expected ~+15 checkers, all must measure 0 SURVIVED; a survivor is a new register row.

### Round 52 (2026-11-07) — survey widened past scripts/; the relocation control re-baselines the whole matrix

`09584a8b3` and `a0ce023ff` land the round-51 census's next candidate, with one addition the
widening forced: a **relocation control**. The harness runs each mutated checker from a temp
copy — but a self-test that resolves paths through `__file__` fails from a copy for reasons
that have nothing to do with the mutation, and that failure scored as a KILL it did not earn.
The control now runs the UNMUTATED file through the same temp treatment first; a self-test
that cannot survive relocation gets its own verdict (RELOCATION-SENSITIVE) instead of a
borrowed one. Measured immediately: check-cite-lines.py is green in place and red from a copy —
the widened sweep would have reported a false kill without the control. `--skip` joins `--limit`
so the doubled matrix fits one tool call (measured in three chunks).

Measured state, all rows through the real code path (96 checkers enumerated, +14 outside scripts/):

| set | killed | SURVIVED | RELOCATION-SENSITIVE | NO MUTATABLE FUNCTION |
|---|---|---|---|---|
| existing 1–41 | 25 | 0 | 16 | 0 |
| existing 42–82 | 26 | 0 | 13 | 2 (docker-digests.sh, scoped-authorization.sh — known limits) |
| new 14 | 6 | 6 | 1 (check-cite-lines.py) | 1 (verify-deploy.mjs — inline body) |
| total | 57 | 6 | 30 | 3 |

**Finding 1 — six new survivors, all docs-auditor checkers.** Gutting the first candidate
function leaves each self-test green: check-api-surface.py (`registered`), check-audit-stamps.py
(`_git_ignored`), check-gate-runners.py (`repo_root`), check-nav-paths.py (`repo_root`),
check-orphans.py (`md_files`), check-site-links.py (`_display`). Same class as rounds 29–33 and
the 18 survivors of 2026-11-06; the fix pattern that worked there applies: main() delegates to
the same function the cases grade, or the cases grow until the gutted detector goes red.
Open until each is fixed and re-measured killed.

**Finding 2 — the relocation control re-baselines history.** The round-50 note above says
"82 checkers, 0 SURVIVED, 82 killed". With the control, 28 of those 82 prove UNMEASURABLE by
the temp-copy mechanism (26 RELOCATION-SENSITIVE + 2 NO MUTATABLE) — the old count scored them
as killed without evidence. This note supersedes that number: the honest state is 57 proven
kills, 30 unmeasured, 6 survivors, 3 structurally unmutatable. Nothing was gated on the old
count (the survey stays advisory per scripts/gates.json), so no gate decision changes — but
every future register row must use the new vocabulary.

**Finding 3 — the exit-0 discipline held.** Every chunk exited 0 despite 36 non-kill rows:
RELOCATION-SENSITIVE and NO MUTATABLE FUNCTION are honest "cannot measure" states, not verdicts,
and only SURVIVED reddens the survey — exactly the semantics the summary line now spells out.

Next candidate (round 53): make the mutation copy a TREE copy (scripts/ + the two outside
directories, relative layout preserved) so `__file__`-relative self-tests run true — the 30
RELOCATION-SENSITIVE rows become measurable, and the six survivors become the only red left.

### Round 53 (2026-11-07) — the staged tree measures true; twelve more false kills surface

`84439b88c` and `a822f6fe0` replace the single-file temp copy with a STAGED TREE:
the harness builds a repo-shaped temp root (every top-level entry of the real repo junctioned
in, the three gate directories — scripts/, .agents, website/ — copied for real), mutates the
checker inside the copy, and runs it there. The tracked checkout is never written; the tree
builds in 1.0 s; a staged run costs the same as an in-place run (verify-agents-mirrors.py:
22.1 s both, exit 0). `--skip`/`--limit` briefly died in the rewrite — a "--limit 32" smoke
measured all 96 — and the truncation is restored and proven (`--skip 95 --limit 1` runs
exactly restore-db.sh).

The staged tree converts 26 of the 30 RELOCATION-SENSITIVE rows into real verdicts. The full
matrix, all 96 checkers, one 500 s run:

| verdict | count |
|---|---|
| killed | 71 |
| SURVIVED | 18 |
| RELOCATION-SENSITIVE (still unmeasurable from any copy) | 4 |
| NO MUTATABLE FUNCTION | 3 |

**Finding — twelve NEW survivors.** These rows were counted as kills by every earlier
mechanism; with the control they proved to be relocation failures, and with the staged tree
they prove to be genuine: gutting the first candidate leaves each self-test green —
verify-ci-docs-drift.py (`load_gates`), verify-commit-subjects.py (`git`),
verify-dockerfile-workspace.py (`workspace_members`), verify-ftl-orphans.py (`_rel`),
verify-ps-syntax.py (`is_powershell`), verify-runner-claims.py (`live_ci_scripts`),
verify-windows-config.py (`check_tauri_configs`), verify-workflow-syntax.py (`live_workflows`),
check-debt-ledger.py (`git`), verify-updater-signature.mjs (`selfTest`), check-ui.mjs
(`dockerAvailable`), check-updater-compat.mjs (`check`). With the six docs-auditor survivors
from the round-52 note, eighteen are open. Two were re-verified through an independent route
(mutant text confirmed different, staged mutant run exit 0):

``
check-ui.mjs mutated_differs= True relo_rc= 0 mutant_rc= 0
verify-ci-docs-drift.py mutated_differs= True relo_rc= 0 mutant_rc= 0
``

The history of this number, honestly: 2026-11-05 "82 killed, 0 SURVIVED" → round 52
"57 proven, 30 unmeasured, 6 survivors" → now "71 proven, 18 survivors, 4 unmeasured".
Eleven checkers moved from killed to survived the moment the mechanism could see them; none of
those kills was ever earned. Nothing was gated on any of it (the survey stays advisory per
scripts/gates.json), but every future claim must come from the staged-tree mechanism.

The four stragglers — verify-migration-column-types.py, verify-release-workflow.py,
verify-scoped-reads.py, check-font-bundle.mjs — still fail from ANY copy; their self-tests
resolve something the staging cannot mirror. Each needs its self-test made location-independent
before the harness can grade it. Noted limit: the staging junctions are read-only by
CONVENTION, not enforcement — a self-test that writes through one writes the real tree; none
is known to.

Next candidate (round 54): start paying down the eighteen survivors with the proven pattern
from the 2026-11-06 round — main() delegates to the same function the cases grade, or the
cases grow until the gutted detector goes red — beginning with the six docs-auditor checkers,
which already have a dedicated runner to verify against.

### Round 54 (2026-11-07) — six survivors paid down; the wired police policed the fixer

`45e9044d9` closes six of the eighteen open survivors — all docs-auditor — with the pattern
the 2026-11-06 round proved: each self-test now depends on the very function the survey
guts first, graded through synthetic tempdir fixtures, never a live path, per each checker's
own design rules. check-api-surface.py grew cases for `registered`/`defined`/`documented`
(handler list, command fn, doc entries — the docstring now says so); check-audit-stamps.py
grades `_git_ignored` against a throwaway `git init` repo plus the non-repo fallback;
check-gate-runners.py and check-nav-paths.py grade their `repo_root` resolvers live;
check-orphans.py grades `md_files` walk and `--file` modes on a throwaway tree;
check-site-links.py pins the house finding format — a finding must START with
`_display(path)`. Function order untouched everywhere, so the survey's first-candidate
choice is unchanged.

**Finding — the wired police caught what the survey cannot.** The first cut of the api-surface
fixture fed `documented()` entry lines without the backticks ENTRY_RE requires; the survey
still said KILLED (it only grades `registered`), but `scripts/check-auditor-selftests.sh` —
the runner wired into the docs-auditor's own policing — went red: SELF-TEST FAILED (1 of 10).
Fixed and re-proven: runner 11/11 exit 0, staged survey over the outside-scripts set
13 killed, 1 NO MUTATABLE FUNCTION (verify-deploy.mjs, known limit), 0 SURVIVED,
0 RELOCATION-SENSITIVE, exit 0. The lesson is the same one the relocation control taught,
pointed the other way: the survey answers "does the FIRST candidate matter"; only the runner
answers "is the self-test right". Both must be green before any survivor is called closed.

Survivors open: 12 (verify-ci-docs-drift, verify-commit-subjects, verify-dockerfile-workspace,
verify-ftl-orphans, verify-ps-syntax, verify-runner-claims, verify-windows-config,
verify-workflow-syntax, check-debt-ledger, verify-updater-signature.mjs, check-ui.mjs,
check-updater-compat.mjs). Unmeasured: 4 stragglers. Next candidate (round 55): the same
fixture pattern on the nine scripts/ survivors — they share one shape (pure-core self-test,
ungraded resolver or parser), so they can go in one batch with the same two-gate proof.

### Round 55 (2026-11-07) — nine scripts/ survivors closed; the ledger reaches 3

`28a06cf04` applies the round-54 pattern to the nine scripts/ survivors, closing twelve of
the eighteen survivors across two rounds. Each self-test now grades the function the survey
guts first: load_gates (four fail-closed manifest cases), the two git() wrappers (throwaway
repos: toplevel resolution, the None-vs-empty refusal contract, failure -> empty stdout),
workspace_members (glob expansion over a throwaway workspace), _rel (both branches),
is_powershell (suffix contract, case folding, .bak exclusion), live_ci_scripts (synthetic
workflow feed via the imported _live_workflow_files), check_tauri_configs (through its own
configs parameter: perMachine flagged, currentUser clean, nsis-less skipped), and
live_workflows (the re-export pinned with a stubbed feed).

**Two binding forms.** Where the self-test never mentions the patched name before the patch
point, a plain `global X` statement works (dockerfile-workspace, debt-ledger). Where it
does — ci-docs-drift reads GATES_MANIFEST, commit-subjects reads ROOT — a trailing global
statement would not compile, so the constant is rebound through globals() and restored in
finally. A pre-edit scan of each self_test body chose the form mechanically; the survey's
relocation run proves the rebound constant does not leak.

**Two fixture lessons the direct gate caught.** verify-dockerfile-workspace: the members
regex reads quoted lines, so an inline `members = ["crates/*"]` matches nothing — the
throwaway manifest must be pretty-printed. check-debt-ledger: git stdout carries a
trailing newline, so toplevel output is stripped before the path comparison.

Two-gate proof: nine direct --self-test runs exit 0, then the full staged survey measures
86 killed, 3 SURVIVED, 4 RELOCATION-SENSITIVE, 3 NO MUTATABLE FUNCTION, exit 1. No new
survivors, no already-red rows.

Survivors open: 3, all .mjs — verify-updater-signature.mjs (selfTest), check-ui.mjs
(dockerAvailable), check-updater-compat.mjs (check). Next candidate (round 56): close the
trio with the same fixture pattern in their JS self-tests, then the 4 RELOCATION-SENSITIVE
stragglers (verify-migration-column-types.py, verify-release-workflow.py,
verify-scoped-reads.py, check-font-bundle.mjs) need location-independent self-tests.

### Round 56 (2026-11-07) — the survivor ledger reaches zero

`fe02d1972` closes the last three survivors. Round 54 took eighteen to
twelve, round 55 twelve to three, and round 56 three to zero — every closure across the
three rounds two-gate proven (direct --self-test green, then the staged survey). The trio
needed three different mechanisms, each worth recording:

1. **check-ui.mjs (dockerAvailable)** — the E2E and perf gates SKIP on their probes'
   falsy return, so a probe that stopped returning a boolean would silently skip its
   gate forever: the exact failure mode this file measured on 2026-10-23. The self-test
   now type-pins both probes (dockerAvailable, playwrightAvailable). Value stays the
   machine's business; the mutant's `return undefined` is what the type pin catches.
2. **check-updater-compat.mjs (check)** — its first function IS its assertion helper.
   Gutting it made every assertion vacuous while the run still exited 0. A census floor
   (`checksRun === 0` fails the run) converts vacuity into exit 1 — the same floor the
   register already demands of gates, applied to a harness.
3. **verify-updater-signature.mjs (selfTest)** — its only function IS its self-test.
   Gutting it cannot be caught by that self-test: the empty stub still exits 0. The
   survey now carries "selfTest" in SKIP_DEFS, so the file reports NO MUTATABLE
   FUNCTION instead of counting as a survivor. A survivor count that includes files
   with no measurable detector overstates the risk.

End state of the full staged survey: 88 killed, 0 SURVIVED, 4 RELOCATION-SENSITIVE
(verify-migration-column-types.py, verify-release-workflow.py, verify-scoped-reads.py,
check-font-bundle.mjs — self-tests that cannot run from a copy; unmeasured, not proven),
4 NO MUTATABLE FUNCTION, exit 0 — the first full-survey exit 0 of the campaign.

What remains is not survivors but blind spots: the 4 RELOCATION-SENSITIVE self-tests
need location-independence (they must run from the staged copy the survey makes) before
their detectors can be measured at all. Next candidate (round 57): the first of the four,
verify-migration-column-types.py — find which live path its self-test hardcodes and
resolve it relative to the module.

### Round 57 (2026-11-07) — the first relocation straggler is measured

`d434e419c` converts verify-migration-column-types.py from RELOCATION-SENSITIVE
(unmeasured, not proven) to KILLED: the survey now guts strip_comments and the self-test
notices from the staged copy (exit 0 -> 2). Survey end state: 89 killed, 0 SURVIVED,
3 RELOCATION-SENSITIVE, 4 NO MUTATABLE, exit 0.

The defect was an environment assumption written into a case, not into the gate. The
harness stages a repo-shaped tree WITHOUT .git by design (history and secrets never
enter the staging tree), and self-test case (8) ran the gate's --staged-only mode, whose
corpus comes from `git diff --cached`. In the copy the index is unreadable, the gate
refused exactly as its own docstring requires — and the case called that refusal a red
run. The self-test had conflated "this environment has no git index" with "the gate
misbehaved": an unknown scope is not an empty one, and the case punished the gate for
saying so.

The fix pins BOTH correct answers, keyed to where the file runs: inside a checkout the
staged count line (exit 0/1); outside one — no .git, or git absent — the exit-2 refusal
naming the unreadable index, with no count and no ok line. Both branches assert the
absence of a hollow verdict. The staged copy now exercises the refusal branch (7 CAUGHT
+ 1 CLEAN there) — more of the contract than the live tree ever exercised, which is the
point of measuring from a copy.

Two-gate proof: live --self-test exit 0; the harness's own build_temp_root staging,
self-test run from the staged path, exit 0; then the full staged survey, 89/0/3/4, exit 0.

Relocation stragglers remaining: 3 — verify-release-workflow.py, verify-scoped-reads.py,
check-font-bundle.mjs. Next candidate (round 58): verify-release-workflow.py, same
diagnosis first (which live path or git assumption reddens its self-test in the copy),
then the same two-gate proof.

### Round 58 (2026-11-07) — the pin cross-reference gets a history-less answer

`05f655759` converts verify-release-workflow.py from RELOCATION-SENSITIVE to
KILLED: the survey guts validate() and the self-test notices from the staged copy
(exit 0 -> 1, every mutation MISSED against a None verdict). Survey end state: 90 killed,
0 SURVIVED, 2 RELOCATION-SENSITIVE, 4 NO MUTATABLE, exit 0.

The relocation artifact this time: validate() cross-verifies every `uses:` pin against
pin pairs harvested from OTHER workflow files AND from git history (`git log --grep=
dependabot` over .github/workflows) — the second source exists because Dependabot bumps
can leave a SHA unique to release.yml. The harness stages a tree without .git by design,
so in the copy seven pins (signpath, artifact upload/download, attest-build-provenance,
and friends) are honestly unverifiable, the baseline reported them as findings, and the
self-test read a correct refusal-shaped baseline as a broken gate. The self-test had
made an environment claim its baseline could not keep outside a checkout.

The fix is the round-57 pattern applied to a baseline instead of a refusal: the baseline
has two correct shapes, keyed to `git rev-parse --is-inside-work-tree` from the file's
own root. In a checkout, clean or FAIL. In a history-less copy, exactly the
unverifiable-pin findings are expected — any problem of ANOTHER kind still fails — and
the mutation loop runs unchanged (all 8 mutations are git-independent and stay caught;
measured: 7 unverifiable-pin findings in the staged copy, 8/8 mutations caught there,
baseline clean with 8/8 in the checkout).

Two-gate proof: live --self-test exit 0; the harness build_temp_root staging with the
self-test run from the staged path, exit 0; then the full staged survey, 90/0/2/4, exit 0.

Relocation stragglers remaining: 2 — verify-scoped-reads.py and check-font-bundle.mjs.
Next candidate (round 59): verify-scoped-reads.py, same diagnosis first, then the same
two-gate proof.

### Round 59 (2026-11-07) — the root anchor answers in a history-less copy

`1bc2ff5ac` converts verify-scoped-reads.py from RELOCATION-SENSITIVE to
KILLED: the survey guts _git_toplevel (the file's first function) and the self-test
notices from the staged copy (exit 0 -> 1). Survey end state: 91 killed, 0 SURVIVED,
1 RELOCATION-SENSITIVE, 4 NO MUTATABLE, exit 0.

The relocation artifact was anchor_self_test case 40a: it asserts that resolve_repo()
lets git's answer beat the old script-relative rule, using a nested probe path. In a
copy with no .git both answers collapse to the same fallback and the module constant
REPO is the copy's own root, so both conjuncts failed — a correct fallback read as a
broken priority. The fix is the round-57/58 pattern applied to a priority claim: 40a
branches on whether git can answer for the probe's directory. Where it can, the original
assertion holds (live: git -> the checkout beats the scripts dir). Where it cannot, the
assertion flips to the contract that IS observable there: the fallback must equal the
script-relative rule exactly for the same nested probe.

The priority claim needed a place where git CAN answer in any world, so a new case 40d
git-inits a throwaway repo in the system tempdir and requires _git_toplevel to return
it (os.path.samefile, case-insensitive). This is also the kill: gutting _git_toplevel
-- the file's first function, measured for the first time today -- makes 40d unrun
instead of vacuously green, and the mutant exits 1 from the staged copy. The docstring's
"none of them writes a file" stays true for 40a-40c; 40d writes only inside its own
TemporaryDirectory, the pattern case 41c/41e already established.

Two-gate proof: live --self-test exit 0; the harness build_temp_root staging with the
self-test run from the staged path, exit 0 (40a fallback branch, 40d git branch, all
PASS); then the full staged survey, 91/0/1/4, exit 0.

Relocation straggler remaining: 1 — check-font-bundle.mjs. Next candidate (round 60):
the same diagnosis on its JS self-test, the last unmeasured detector in the repo.

### Round 60 (2026-11-07) — the last straggler measured; the survey is fully measured

`8d7007482` converts check-font-bundle.mjs from RELOCATION-SENSITIVE to
KILLED. Survey end state: 92 killed, 0 SURVIVED, 0 RELOCATION-SENSITIVE,
4 NO MUTATABLE, exit 0 — every detector the 96-checker survey stages is now
measured. This closes the campaign this register has tracked since round 50.

The defect was not in the checker's cases; it was in the module the checker imports.
font-freshness.mjs computed FONT_SURFACE at MODULE LOAD -- line 61 called
fontSurfaceSheets(repoRoot(HERE)) inside the array initializer -- and that function
throws when git cannot answer, by contract, because returning [] would let a
freshness check report CURRENT by measuring nothing. The contract was right and the
placement was wrong: a throw at import time makes the module unimportable anywhere
git cannot answer -- the harness staging copy, a bundled tool, a test runner cwd'd
elsewhere -- so check-font-bundle's self-test in the copy never ran at all: node
exited 1 with a stack trace from the import, before its first case.

The fix separates the loud answer from the load fact. Load records the failure:
loadDerivedSheets is null when git could not answer, FONT_SURFACE degrades to its
static entries, and surfaceCommitsSince re-derives lazily against the repo its caller
names -- restoring the narrow filter in a checkout, or firing the same loud throw
where git still cannot answer. fontSurfaceSheets itself is untouched, and its throw
contract keeps its independent pin: scripts/__tests__/font-freshness.test.mjs,
assert.throws(/git ls-files failed/), ran green after the fix (node --test, 8/8).

Two-gate proof: live check-font-bundle.mjs --self-test exit 0; the harness
build_temp_root staging running the copy's self-test, exit 0 ("SELF-TEST OK (35 rows,
no build read)"; the stderr git-fatal noise in a copy is cosmetic); then the full
staged survey, 92/0/0/4, exit 0.

Survey fully measured. Remaining honest gaps: the 4 NO MUTATABLE checkers (no
mutable function to gut -- verify-deploy.mjs, verify-docker-digests.sh,
verify-scoped-authorization.sh, verify-updater-signature.mjs) and whatever new
checkers land unmeasured next. Next candidate (round 61+): re-run the survey against
new arrivals, and consider hardening the harness itself (e.g. asserting staged
junction read-only-ness).

### Round 61 (2026-11-07) — the NO MUTATABLE set is now three; a fourth straggler appears

`f53e7f0a8` converts verify-updater-signature.mjs from NO MUTATABLE to
KILLED: the verification decision that lived inline in main() -- parse the base64
minisign pubkey, verify the installer bytes against the manifest signature -- is now
an exported function, verifyUpdaterSignature, that BOTH the live path and the
self-test drive. Gutting it leaves ok !== true, so the live path fails CLOSED
(release blocked) and the self-test fails loudly (exit 1): the survey's mutant
exits 0 -> 1. The self-test also pins the throw contract (an unparseable pubkey
must throw, not return false) and the tamper rejection through the same wrapper.
The live usage/bad-manifest exits (2/1) are unchanged. Survey end state: 92 killed,
0 SURVIVED, 1 RELOCATION-SENSITIVE, 3 NO MUTATABLE, exit 0.

NEW STRAGGLER, found by the survey mid-session: check-updater-compat.mjs flipped to
RELOCATION-SENSITIVE between the round-60 survey (06:08, KILLED) and this round's
(--:--), with NO commit in between and its file unchanged since fe02d1972. Mechanism,
diagnosed: its self-test shells out to `cargo build --release` of a Rust harness
(line 144), the staging strips target/ so every staged run re-links, and rust-lld
could not open kernel32.lib -- the MSVC link environment was present for the first
survey of the morning and absent for the second, an environment claim a staging copy
cannot always keep. The live self-test stayed green throughout. Round 62 candidate:
make the harness-build probe honest under a dead toolchain (printed skip, census
floor still meaningful), the same observable-branch pattern as rounds 57-61.

Honest limits this round: the error message for an unparseable pubkey merged from
"Failed to parse updater pubkey:" into "Failed to verify updater signature:" (the
underlying parse error text still names the cause); the root cause of the mid-session
link-env loss is not pinned -- only its mechanism and reproducibility are recorded.

### Round 62 (2026-11-07) — a relocation verdict that was never the checker's fault; the survey is fully measured again, 93/0/0/3

`d8b5003f` gives check-updater-compat.mjs a real --self-test mode: the phases that
need no Rust (generate-latest-json round-trip, Node-verifier agreement, keyid match,
committed pubkey parse, both child self-tests) are ALWAYS graded — the census floor stays
meaningful — while the Rust-harness phases attempt the build and, when the toolchain
cannot answer, PRINT the skip and name the bare run as their grader (it still refuses
with exit 2). Proven in both shapes: healthy toolchain -> 10 checks, full run incl.
harness; simulated dead linker (bogus RUSTC_WRAPPER) -> 7-check subset, exit 0, skips
printed; bare run under the same simulation -> FATAL exit 2, refusal kept. The staged
control in the genuinely broken-for-fresh-compiles linker environment now exits 0 —
the exact condition that produced exit 2 under the old code.

`184d306f` is the deeper finding: THE SURVEY NEVER RESTORED A CHECKER'S STAGED
BYTES AFTER ITS MUTANT RUN. The relocation verdict on check-updater-compat was produced
by the harness itself: verify-updater-signature.mjs runs earlier (verify-*.mjs before
check-*.mjs), its gutted mutant stayed in the shared staged tree, and check-updater-compat's
control then spawned the still-gutted file and failed with "verifyUpdaterSignature
rejected a valid signature" — cross-checker contamination, not relocation. This also
CORRECTS round 61's finding: the mid-morning "flip" was this poison (present only once
round 61 made verify-updater-signature mutable — in round 60 it was NO MUTATABLE, so no
mutant, no poison), not the cargo link environment; the linker failure is real for fresh
staged compiles (serde_core/libc build scripts) but now degrades to the printed skip.
Fix: the survey restores the original bytes after every mutant run; the harness self-test
stays green; the full survey reads 93 killed, 0 SURVIVED, 0 RELOCATION-SENSITIVE,
3 NO MUTATABLE, exit 0 — every mutable checker measured from a staged copy.

Honest limits: the dead-toolchain shape was proven by simulation (a bogus RUSTC_WRAPPER),
not by waiting for a live dead environment; the linker env's true state machine
(healthy live builds vs failing fresh compiles in the same minutes) is still not
root-caused. Remaining unmeasured: verify-deploy.mjs, verify-docker-digests.sh,
verify-scoped-authorization.sh (NO MUTATABLE).

### Round 63 (2026-11-07) — the mutator was blind, not the checker: a JS-aware stripper makes verify-deploy.mjs measurable, 94/0/0/2

verify-deploy.mjs carried a real --self-test all along (28 fixture cases driving the
exported routePatterns/originsFor/planOrigins/verdict/... and the real main() with fs
and fetch stubbed) — its NO MUTATABLE verdict was the mutator failing to SEE the
functions, the same class as round 56's export-regex miss. Mechanism, diagnosed:
strip_comments_and_strings had no notion of JS regex literals; the route extraction
regex /"([^"]+)"/g in routePatterns was read as a string opening at its first double
quote, and the phantom string then swallowed source until the next double quote
ANYWHERE in the file — balanced function braces included — so braces_span never
balanced and every candidate in the file was dropped.

`810959a8` adds _strip_js (used when text_functions runs with js=True): a mode-stack
stripper for .mjs covering line/block comments, quoted strings, backtick templates
with nested ${...} interpolation, and regex literals with [...] class handling. A
regex may start only after ( = , : [ ! & | ? { ; < or a value-yielding keyword — never
directly after an identifier or a close paren, which is division. The .sh path is
byte-identical (default js=False). The harness self-test earned five new cases — and
they EARNED their keep twice in the writing: a garbled template fixture (a stray
backtick re-opening a template that swallows the function close) failed the self-test
before it could lie, and the fixture rewrite then exposed a real stripper defect: the
interpolation's closing } passed through unblanked in code mode, so braces_span took
it for the function's close (close - open = 1 < 2 -> candidate dropped). Interpolation
braces are template machinery and are now blanked like their ${ opener.

Proof: harness --self-test 15 cases, exit 0; text_functions on the live file finds 8
candidates, routePatterns first; full survey 94 killed, 0 SURVIVED, 0
RELOCATION-SENSITIVE, 2 NO MUTATABLE, exit 0 — verify-deploy.mjs routePatterns KILLED
0 -> 2 (gutting it makes the self-test's very first case throw), and no other .mjs row
changed either its verdict or its mutated function.

Honest limits: the regex-start heuristic is a counter, not a parser — division directly
after ( = , : [ etc. is impossible in JS, but exotic shapes (`a++ / 2` is handled by
excluding +/- from the preceders; others may not be) could still misclassify, and the
fail-safe direction is relied on and recorded: a misclassification can only DROP
candidates (NO MUTATABLE), never produce a false KILLED. The stripper is graded only by
the harness's synthetic fixtures. Remaining unmeasured: verify-docker-digests.sh,
verify-scoped-authorization.sh.

### Round 64 (2026-11-07) — the digest gate's self-test graded a COPY of its decision; pin_verdict() makes it grade the live one, 95/0/0/1

verify-docker-digests.sh was NO MUTATABLE because none of its functions are visible to
the shell extraction: self_test is skip-listed, and n_pins/chk are defined INDENTED
inside it (SH_FUNC anchors on column 0) and n_pins is a one-liner besides. The real
gap the row was pointing at: the live drift decision — pinned vs currently-resolved
digest — lived INLINE in the scan loop (lines 144-150), and the self-test's two
comparison cases graded an inline COPY of it (`[ "$a" = "$b" ] && echo same || echo diff`),
breaking the file's own stated principle (line 50-51: "named once so the self-test
grades the SAME regex the live scan uses").

`3486b4e84` extracts pin_verdict() as a top-level function wired into BOTH
paths: the scan loop now decides with `[ "$(pin_verdict "$pinned" "$current")" = "same" ]` and
the self-test's two comparison cases call pin_verdict directly. Gutting it (staged,
via the survey's own blank_text_body + run_self_test machinery) makes both comparison
cases fail -> exit 2; the bare live run under the same gutting would report drift on
every pin — the fail-closed direction. Pre-gates before the survey: live --self-test
8 cases exit 0; text_functions finds exactly one candidate (pin_verdict, lines 58-65);
staged mutant probe KILLED exit 2.

Two process notes recorded honestly: (1) the first wiring said "drift" where the
gate's case vocabulary says "diff" — the live gate caught it (1 of 8 cases FAIL)
before any survey ran, which is the gate working; (2) a mutant probe written with a
BARE `bash` died at exit 127 — the WSL trap the harness's run_self_test comment already
documents (Git's bash by full path, MSYS path conversion); re-running the probe through
sab.run_self_test itself removed the divergence between probe and survey.

Proof: full survey 95 killed, 0 SURVIVED, 0 RELOCATION-SENSITIVE, 1 NO MUTATABLE,
exit 0 — verify-docker-digests.sh pin_verdict KILLED 0 -> 2, no other row changed.

Honest limits: the unresolvable-pin branch stays in the scan loop (it needs per-file
drift bookkeeping) and is NOT fixture-graded — it is graded only by its fail-closed
exit direction; the script remains a manual gate that nothing schedules (its own
header, measured 2026-09-16, still stands). Remaining unmeasured:
verify-scoped-authorization.sh.

### Round 65 (2026-11-07) — the last NO MUTATABLE row falls: the survey is fully measured, 96/0/0/0

verify-scoped-authorization.sh was NO MUTATABLE for structural reasons: its whole
classifier lives in an awk heredoc ($AWK_PROG), self_test is skip-listed, and run_case
is indented (SH_FUNC anchors on column 0) — so no bash function existed for the mutator
to reach, even though the self-test was already strong (it drives the EXACT $AWK_PROG
text the live scan runs, over synthetic Rust fixtures, both directions, plus a
scanned-floor refusal case).

`d3dc89c38` extracts run_classifier() as the classifier's single invocation site: the live scan
(line 241) and every self-test case now call the same top-level wrapper, which carries
PERM/STORE/LISTED and appends the caller's -v arguments before $AWK_PROG. The kill is
doubled: gutting it makes all seven cases fail (empty output != expected UNREASONED
count) -> exit 2, AND a bare live run of the same mutant refuses at the pre-existing
`self_test || { echo "CLASSIFIER WENT DEAF..."; exit 2; }` guard before ever scanning — the
live path fails closed too, not just the graded one. Two dead vestiges in the exact
edited lines went with it: a no-op `if ... then : ; fi` block that ran the awk twice for
nothing, and `-v FLOOR=0` — a variable the awk program has NEVER read (the floor is
hardcoded at 150), propping up a false comment claiming the SRC label disables the
floor. The truth, now written there: cases parse the UNREASONED line, so the floor
firing under them is harmless, and the floor itself is case 7.

Pre-gates before the survey: live --self-test 7 cases exit 0; text_functions finds
exactly one candidate (run_classifier, lines 144-146); staged gutted mutant via
sab.run_self_test -> exit 2, KILLED. Proof: full survey 96 killed, 0 SURVIVED,
0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, exit 0 — every one of the 96 checkers
in the sabotage survey is now measured from a staged copy, and no row changed this
round except the target.

Milestone context (this register, rounds 50-65): the survey opened with 18 SURVIVED;
round 56 drove survivors to zero but left 18 unmeasured (relocation or NO MUTATABLE);
rounds 57-63 cleared relocation 4 -> 0 (ending in the r62 discovery that the survey
itself poisoned a control by never restoring staged bytes); rounds 63-65 cleared
NO MUTATABLE 3 -> 0 (r63: the mutator's JS stripper was blind to regex/template
literals; r64: the digest gate's self-test graded a COPY of its decision; r65: this
extraction).

Honest limits: the mutator only reaches BASH functions — the awk program inside the
heredoc (classify(), the 150-hardcoded floor) is graded by the self-test's fixtures
but is outside the survey's gutting reach; a change to the PERM regex or the floor
constant would redden the self-test yet would never be probed by the survey. The
--strict mode remains wired nowhere (report mode is the default by design until the
unreasoned count reaches zero — the header's own words). The survey being fully
measured is a state, not a finish line: new checkers must arrive measured, and the
harness's own blind spots (r62 restore, r63 stripper) were found by running it.

### Round 66 (2026-11-07) — the census itself was incomplete: 96 was never the world; rewired to 107/0/0/0

The "fully measured" milestone of round 65 stood on an enumeration nobody measured.
The survey's file list was a hand-copied glob set that had drifted from the repo: five
self-test-carrying, pipeline-wired website/scripts/check-* gates and six named
scripts/ tools were invisible to it. 96 rows read as the whole world while the real
census was 107 — the same failure mode the survey exists to catch, living in the
survey's own head.

`4bc5cfd3d` extracts census_files() as the ONE enumeration site: glob tuple gains
("website/scripts", "check-*.py") and ("website/scripts", "check-*.mjs"); the named
list gains census-orphan-modules.py, classify-finding-reachability.py,
scan-unwrap-panic.py, generate-pg-migration.py, generate-latest-json.mjs,
run-pre-push.py; the docstring states the membership criterion (a quoted --self-test
literal AND a running pipeline depends on the file) and warns that copied glob lists
rot. Deliberate exclusions are named, not silent: allowlist-schema.py, sign-plugin.py,
restaurant-coverage.py, extract-updater-seed.py carry no running pipeline; the harness
itself is not its own subject.

The first survey on the new census came back RED on exit — 3 SURVIVED and 1
RELOCATION-SENSITIVE among the 11 new rows. The gap was real defects, not
bookkeeping, and each was fixed in the round-61 pattern (extract the live decision,
grade the same function from the self-test, staged-probe the gutted cands[0] to
KILLED before spending the survey):

- check-doc-parity.py `3b99f1f1b` — the self-test graded census_problem only; the
  per-page detectors were ungraded. frontmatter_text()/headings_text() extracted;
  the WARN loop's wrappers delegate; six cases pin plain values, quote stripping,
  absent key -> "", line-start anchoring, ##-level counting. Gutted parser -> exit 2.
- check-seo.mjs `8c56845dc` — RELOCATION root cause: the self-test required a BUILT
  site. Three module-level reads of website/dist (page walk, sitemap walk, the
  dist/_headers read in parseHeaders) died with ENOENT from a staged copy, and the
  live verdict then drove process.exitCode over that void. Now the walks and the
  _headers read are guarded under --self-test (the block re-enters only pure
  decisions); parseHeadersText() is extracted and graded both directions; walkAll
  gets a tempdir fixture, so a gutted walker cannot hide behind "the self-test never
  walks"; liveExitCode is still computed — the self-test pins it against the pure
  re-computation — but no longer sets the exit code. Three iteration surprises are
  recorded for the next person touching this file: the first guard missed the SECOND
  walkAll at line 830; parseHeaders was entirely ungraded; and deleting the
  liveExitCode binding broke the self-test's own pin at :1897 (the binding must
  exist; only its exit-driving is conditional).
- run-pre-push.py `d00e9120a` — the self-test asserted nothing about the bash
  resolver. bash_candidates() extracted (pure); cases pin >=1 candidate, all named
  bash.exe, the Program Files pair always absolute, and get_bash() resolving to an
  existing bash.exe on Windows. Honest wrinkle: the first draft asserted EVERY
  candidate absolute, which is FALSE in an environment without LOCALAPPDATA — the
  third candidate is legitimately relative there and get_bash handles it via
  exists(); the assertion was narrowed to the pair that is absolute by construction.
- generate-pg-migration.py `d4acc1ec8` — registry_ids() fed render() but no
  self-test case. _self_test_registry_ids drives the real parser over the real
  migrations.rs (reached through the staged junction): non-empty, all .sql, no
  repeats — 83 migrations in registry order. Gutted parser -> SystemExit 2.

Proof: full survey 107 checker(s), 0 SURVIVED, 107 killed, 0 RELOCATION-SENSITIVE,
0 NO MUTATABLE, exit 0. Live gates: all five self-tests exit 0 (the four checkers
plus the harness's 15 cases).

Honest limits: the census criterion depends on the --self-test literal and pipeline
wiring STAYING true — a checker whose pipeline wiring disappears silently drops out
of the census, so the completeness probe (staged census vs. an independent
replication of the enumeration) is kept in .agents/r66-census.py and should be re-run
whenever checkers are added or wiring changes. The survey still grades only cands[0]
per file; functions below the first are measured exactly as far as each self-test
reaches. The four excluded website scripts remain unmeasured until something runs
them.

### Round 67 (2026-11-07) — the census learns to defend itself: the membership criterion is now a self-test case

Round 66 rewired the census to 107 files but left its truth resting on a hand-maintained
glob list — the same shape of thing that had rotted once already. `4795df675` closes
that: self_test() now holds census_files() to its own membership criterion.

Three pieces land as one mechanism:

- `CENSUS_EXCLUDED` (module constant): the four self-tested scripts deliberately
  outside the census — allowlist-schema.py, sign-plugin.py, restaurant-coverage.py,
  extract-updater-seed.py, all at scripts/ — with the criterion and its 2026-11-07
  wiring measurement in the comment. census_files() references the constant instead of
  naming the files in prose, so there is ONE place a exclusion can be challenged.
- `census_carriers()`: an INDEPENDENT re-derivation — `git ls-files` over the census
  roots, filtered by `SELF_TEST_FLAG` (the quoted "--self-test" literal, extracted to a
  shared constant whose comment carries the verify-website-assets.py prose lesson). It
  deliberately does NOT call census_files(): the whole point is that a rotting glob
  shows up as a DIFFERENCE between two derivations instead of agreement between two
  copies of one assumption.
- `pipeline_references()`: the wiring half — check.sh, .githooks/pre-push, both
  package.json manifests, every GitHub workflow. A reference is necessary-not-sufficient
  evidence of wiring, which is the honest direction for the exclusion list: the moment
  ANY pipeline names an excluded file, the self-test reddens and a human decides.

Five census cases joined the self-test (15 -> 20): coverage both directions (a missing
script and a graded non-carrier are named individually), census non-empty, every
excluded script still exists, every excluded script still unwired, and the harness is
never its own subject. Each failure direction was then PROVEN by monkeypatching one
piece and running self_test(): a dropped glob is CAUGHT naming the lost script; an
emptied derivation is CAUGHT naming all 107 as non-carriers; an excluded file that
becomes pipeline-wired is CAUGHT; an emptied exclusion list is CAUGHT naming the four;
the untouched control stays green at 20/20.

The derivation probe's first run caught a defect before the gate even existed — in the
probe's own assumption: the four excluded scripts live at scripts/, not under
website/scripts/ as the round-66 card loosely said. The real state is exactly
consistent: 112 tracked carriers = 107 censused + 4 excluded + 1 harness, zero extras,
zero wiring on any excluded file. A self-test-carrying script that lands without a
census membership now reddens the harness the moment anyone runs --self-test, instead
of surfacing as a blind spot in the next survey's exit summary.

Proof: harness --self-test exit 0 (20 cases); four-direction kill probes all CAUGHT;
full staged survey unchanged at 107 checker(s), 0 SURVIVED, 107 killed,
0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, exit 0 — the gate touches no censused checker.

Honest limits: the criterion's wiring half is still reference-based — a pipeline that
runs a checker through a variable name or an indirection would not be seen by a
substring search (no such indirection exists today; if one appears, the coverage case's
"extra"/"missing" diff is where it will show). census_carriers() reads every tracked
script under three roots on every harness self-test — a cost of a few hundred
milliseconds, accepted deliberately. The excluded four remain unmeasured until
something runs them.

### Round 68 (2026-11-07) — staged isolation gets a witness: the survey fails on tracked dirt it did not start with

The survey's staged runs rest on junctioned siblings — build_temp_root links every
top-level entry back at the REAL checkout (except .git/.env; website is overlaid). That
is what makes a staged copy repo-shaped, and it is also ~321 processes per survey each
holding a live path into the tracked tree. Nothing proved the flows were one-way.

The hazard was proven before the guard was written: a canary written to the staged
crates/ through build_temp_root's junction appeared BYTE-IDENTICAL in the real crates/
(and was removed again). A checker that writes during a mutant run lands its bytes in
tracked files, silently, from inside the harness that exists to keep the tree safe.

`87a1c7947` adds the witness:

- `junction_writethrough(before, after)` — the graded decision. Two
  git-status --porcelain snapshots around the whole survey; a line in the after-
  snapshot that was not in the before-snapshot and is not untracked scratch ('??' —
  caches and .agents probes are common and benign) is a write-through. Pure, so the
  self-test grades it on synthetic snapshots in six cases: new modification, staged
  addition and deletion reported; pre-existing dirt not re-reported; untracked never
  counts; empty after is clean.
- `git_status_porcelain()` + main() glue: the survey now snapshots the tree around
  itself; any write-through prints a STAGED WRITE-THROUGH section naming the paths,
  tells the operator not to trust the table above it, and fails the exit.
- self_test grows 15 -> 26 cases; the kill directions were proven by monkeypatch: a
  detector returning [] is CAUGHT, a detector misreporting real changes as untracked
  is CAUGHT, the untouched control stays green.

The guard then measured the real thing: a full 107-checker survey ran with the
snapshots in place and reported NO write-through — ~321 staged processes left zero
tracked dirt. That is the isolation claim measured behaviourally for the first time,
not assumed from reading build_temp_root.

Proof: harness --self-test exit 0 (26 cases); kill probes 2/2 CAUGHT + control green;
--limit 1 end-to-end through real main() exit 0; full survey 107 checker(s),
0 SURVIVED, 107 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, exit 0, no
write-through section.

Honest limits: the witness is a DETECTOR, not a prevention — a write-through is caught
after it has happened, and the canary experiment shows it CAN happen; the recovery is
git itself (the dirt is named and uncommitted, so a revert or a hand clean restores).
The '??' carve-out means a mutant that creates an untracked file in the real tree
would not fail the exit — untracked noise is the price of not failing on every
legitimate cache; the tracked half is the half git can restore by name. The
before-snapshot also means the guard says nothing about dirt that existed before the
survey — by design: the survey answers only for its own runs.

### Round 69 (2026-11-07) — the exclusion list loses its first member: the shared schema was wired all along

Round 66 classified four self-tested scripts as "no pipeline runs them" and parked them
in the exclusion comment; round 67 turned that comment into CENSUS_EXCLUDED and held it
with a name search over pipeline files. Round 69 ran the criterion's own logic against
the list and found one member was never truly unwired.

scripts/allowlist-schema.py is a library: "Nothing here opens a file." Its consumers are
the two gates that read the allowlist — verify-ipc-parity.py (ALLOWLIST_SCHEMA_PATH,
:112) and verify-scoped-reads.py (SCHEMA_PATH, :471, loaded with spec_from_file_location
because the hyphen forbids a normal import). Both gates are censused; check.sh runs
them. So the schema is wired TRANSITIVELY, and the r66 "unwired" verdict was an artifact
of asking only pipeline files for the name — wiring by import is invisible to that
search. The other three exclusions (sign-plugin.py, restaurant-coverage.py,
extract-updater-seed.py) genuinely have zero consumers anywhere; they stay excluded as
standalone operator tools.

Wiring it exposed the second defect: a feasibility probe gutted the module's cands[0]
and its own self-test stayed GREEN — SURVIVED. cands[0] was is_comment_key, and git grep
found its only references were its own definition and COMMENT_PREFIX, its only consumer:
dead code, exported for nobody, not even carrying the "for the day a caller wants the
words" caveat its siblings state_empty/defaulted_empty carry. 688e7e7bb deletes both. With it
gone, cands[0] is stated_empty — graded directly at three self-test assertions — and the
re-probe reads KILLED (base exit 0, mutant exit 1).

fc32b6ce1 completes the move:

- census_files() names allowlist-schema.py outright, with the reason in the comment: a
  schema the survey refuses to grade is a schema its two gates can silently disagree
  about — the exact disease the module exists to cure.
- The census docstring's criterion gains the transitive clause: a pipeline depends on a
  script directly or through a censused checker loading it by path.
- self_test() grows a graded case that would have caught this rots-forward: every
  censused file's text is scanned for an excluded basename, and a hit reddens with
  "<excluded> is loaded by censused <file> — it must join the census". Kill probe:
  re-adding the schema to CENSUS_EXCLUDED is CAUGHT twice over (coverage AND the new
  importer scan); the control stays green. Case count 26 -> 27.

The survey now reads 108 checker(s), 0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE,
0 NO MUTATABLE, exit 0 — the shared schema's verdicts are measured like every gate that
consumes them, and the harness self-test proved the new row lands at the right spot in
the census table (allowlist-schema.py / stated_empty / KILLED / exit 0 -> 1).

Honest limits: the importer scan is text-level — a censused file that mentions an
excluded basename in PROSE reddens too (necessary-not-sufficient, same documented
direction as pipeline_references: a human decides). It reads all censused files on every
harness self-test, doubling their reads — a few hundred milliseconds, accepted. The
remaining three exclusions are each one manual-run away from this same treatment if a
pipeline ever grows a step for them; the gate will name the moment.

### Round 70 (2026-11-07) — the survey's exit stops lying: unmeasured rows fail the exit

Reading main() for the r68 integration surfaced an exit contract that contradicted the
table printed above it: only SURVIVED rows (and, since r68, write-throughs) failed the
exit. A survey whose rows read RELOCATION-SENSITIVE ("unmeasured, not proven"), NO
MUTATABLE FUNCTION, or PATH ALREADY RED still exited 0 — the exact shape of the r51
survey, which scored 6 relocation-sensitive rows under a green exit and read as a clean
sheet. Worse, the summary line ARITHMETICALLY counted PATH ALREADY RED rows as killed
(killed = rows - survived - relocated - unmutatable), so a red-at-tip checker inflated
the one number an operator reads as the score.

`f22334142` replaces the inline decision with a graded one:

- `survey_exit(rows, through)` — green ONLY when every row's verdict is KILLED and the
  tree came back clean. All four unmeasured verdicts (SURVIVED, RELOCATION-SENSITIVE,
  NO MUTATABLE FUNCTION, PATH ALREADY RED) and any write-through now fail. The
  docstring carries the r51 precedent: the table already says "unmeasured, not proven";
  an exit 0 over it was the harness contradicting its own table.
- main() counts killed EXPLICITLY (verdict == KILLED), names PATH ALREADY RED in the
  summary (it was previously invisible as a class), and prints
  "survey: N row(s) unmeasured -- exit 1 by contract." whenever the exit is not green.
- self_test grows 27 -> 33 cases: all-killed+clean -> 0; each of the four unmeasured
  verdicts -> 1; a write-through with every row killed -> 1. Kill directions proven by
  monkeypatch: an exit that says 0 over everything is CAUGHT (the survivor case fails),
  an exit that says 1 over everything is CAUGHT (the all-killed case fails); control
  stays 33/33 green.

Scope discipline: check.sh consumes only --self-test (verified: line 1241, the only
pipeline reference to the harness), so the survey path whose exit changed is
manual-only — no pipeline could regress from the tightening. The chunked flags
(--limit/--skip) keep coherent semantics: the exit speaks for the slice measured.

The green path was then measured on the real thing: full survey 108 checker(s),
0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY RED,
exit 0 — same verdicts as r69, now under a contract where any future unmeasured row
turns the exit red instead of riding under it.

Honest limits: "unmeasured fails the exit" makes the survey STRICTER, not more capable —
a relocation-sensitive row now demands the same human attention it always needed, but
the harness still cannot measure WHY a self-test cannot run from a copy (run_self_test
returns an exit code only; the failed base run's stderr is discarded). That diagnosis
gap is the next honest increment if the class ever fires again. PATH ALREADY RED rows
failing the exit also means a single environment-broken checker (say, a missing
interpreter for its subprocess) reddens an otherwise full survey — by design: the
survey's product is a proven-clean sheet, and "clean except one row I could not read"
is not that.

### Round 71 (2026-11-07) — an unmeasured row now names its cause instead of discarding it

Round 70 made every unmeasured verdict fail the exit; its honest limit said the harness
still could not say WHY a self-test failed — run_self_test captured the run's output and
threw it away (subprocess capture_output=True, returncode only). A PATH ALREADY RED row
was a verdict token plus an exit number, and the operator's only move was to re-run the
failure by hand.

`b277bf1dd` closes that loop:

- `failure_cause(stderr, stdout)` — the graded extractor. The LAST non-empty line of
  stderr (self-tests print progress first, verdict last), stdout as fallback, blank
  lines skipped, truncated to one table-width line. Five self-test cases pin each rule
  (33 -> 38 cases).
- `run_self_test_out(path)` — the run itself: (exit code, cause). The timeout branch
  finally distinguishes itself: a TimeoutExpired now returns the cause string
  "self-test timed out after 300s" instead of a bare None that read identically to any
  other red run. `run_self_test` stays as the code-only wrapper every pre-r71 caller
  relied on.
- Survey rows grow a sixth field: PATH ALREADY RED and RELOCATION-SENSITIVE rows carry
  their run's cause; KILLED/SURVIVED/NO MUTATABLE rows carry "" (a SURVIVED row's
  self-test PASSED — there is no failure line to quote). main() prints each cause under
  its row as "      cause: <line>".
- Kill directions proven by monkeypatch: an extractor returning "" always is CAUGHT (the
  four non-empty fixtures fail); an extractor that lies is CAUGHT; the control stays
  38/38 green.
- End-to-end demonstration (probe, not committed): a patched run returning
  (1, "ModuleNotFoundError: No module named 'flask'") drives main() to print
  "cause: ModuleNotFoundError: No module named 'flask'" under the red row, the r70 line
  "survey: 1 row(s) unmeasured -- exit 1 by contract.", and exit 1 — the r70 exit
  contract and the r71 cause line working as one unit.

The green path was measured on the real thing again: full survey 108 checker(s),
0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY RED,
exit 0, ZERO cause lines printed — causes exist only where the survey has something to
say, and at tip it has nothing.

Honest limits: the cause is ONE line by design — a pointer for a human, not the log; a
traceback whose last line is a generic wrapper (e.g. "SystemExit: 2") will point
imprecisely, and the fix is reading the checker, not growing the row. The truncation at
110 characters could clip a long generated sentence; the leading 107 characters have
held every refusal sentence in this repo's checkers so far. The timeout cause names no
checker-specific detail — the harness cannot know what the killed subprocess was doing.

### Round 72 (2026-11-07) — the exclusion list now carries its own evidence, both directions

Round 72's candidate was the audit of the three remaining CENSUS_EXCLUDED entries. The
question for each: is the feature it serves still in the repo, or is the script a parked
relic? All three were read in full (313 + 252 + 310 lines) and traced to their consumers:

- **sign-plugin.py — ALIVE.** It is the signing half of a two-sided protocol: the
  verifying half is `crates/kasirmu-plugin/src/signature.rs` (`plugin_digest`), the
  flow is documented in docs/guides/developer/plugin-guide.md (audited 2026-10-11,
  verification wired at manager.rs:217), and the example plugin it can sign ships in
  scripts/examples/example-discount/. Stays excluded: an operator release step, not a
  pipeline dependency.
- **restaurant-coverage.py — ALIVE.** The surface it audits is live (109 specs under
  ui/e2e/ against the feature files), and it is the instrument five records under
  docs/records/audits/ were written with. Its docstring encodes a lesson this campaign
  re-learned independently (an empty reading is evidence about the INSTRUMENT first) —
  it carries a self-check that withholds numbers when it cannot see a known positive.
- **extract-updater-seed.py — ALIVE.** The updater is a shipped feature: the pubkey is
  pinned at apps/desktop-tauri/tauri.conf.json:73 and the live release.yml signs updater
  manifests with the UPDATER_PRIVATE_KEY secret this tool recovers from the rsign key
  file. A key-recovery utility is exactly the tool you cannot reconstruct after the
  fact.

`9f96307c4` makes that evidence durable at the point of exclusion: CENSUS_EXCLUDED's
comment now names each file's consumer (the re-derivation would cost 875 docstring lines
at every audit), and self_test() grows the mirror-direction gate — 38 -> 39 cases:

- want("every excluded script still quotes the self-test flag", ...) — an exclusion
  that silently stops self-testing is a dead file that should be deleted, not parked
  under an exclusion that reads as "alive, just unwired". Missing files are already
  flagged by the exists-case, so the flag check guards only existing entries.
- Kill direction proven on a REAL non-carrier: scripts/_find_doc_ignore.py (a tracked
  scripts/*.py that exists and does not quote the flag) injected into CENSUS_EXCLUDED is
  CAUGHT by exactly the new case; the control stays 39/39 green.

Both gates green: self-test 39 cases, full survey 108 checker(s), 0 SURVIVED, 108
killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY RED, exit 0 — unchanged
verdicts, as expected, since the exclusion list itself did not change.

Honest limits: the flag gate checks that the file still CARRIES a self-test, not that
the self-test still passes — a broken excluded self-test stays invisible to the census
by design (that is what being excluded means); the remedy is the file joining the
census, which the wiring/coverage cases keep making cheap. The per-file evidence in the
comment is a snapshot (2026-11-07): the docstrings remain the source of truth, and the
comment is a pointer into them, not a replacement.

### Round 73 (2026-11-07) — the pipeline's slice of the harness is now a graded fact

Rounds 70-71 changed the survey's exit contract and gave unmeasured rows a cause; this
round asked the question the r72 card left open: what does the PIPELINE inherit from
that? The answer, verified at scripts/check.sh:1241: it runs the graded CASES only --
`step "sabotage mutator self-test" ... --self-test` -- and never the survey. That
split is correct and is now deliberate rather than implicit, in both directions:

- **The survey stays manual, by design.** 12-17 minutes of staged mutation per commit
  is not a gate, and the round-70 exit contract (every unmeasured verdict fails) would
  redden every unrelated commit the moment any lane's checker sat under active
  development. The rationale now lives at the call site in check.sh, where the next
  auditor looks, not only in this register.
- **The wiring that DOES exist is graded.** The whole two-gate protocol rests on one
  line of check.sh: if it drifts away (renamed flag, dropped step), the harness keeps
  passing for everyone who runs it by hand and silently stops being a pipeline gate
  for everyone else. `checksh_invokes_self_test()` text-scans check.sh for the
  invocation; self_test() grows 39 -> 40 cases with
  want("check.sh still invokes the harness's --self-test", ...).

Kill directions proven: a lying wiring case (returns False) is CAUGHT by the want; the
helper pointed at a stripped check.sh in a temp ROOT returns False (the grade reads the
REAL file, not a fixture, so the case cannot pass by construction); the control stays
40/40 green. bash -n confirms the comment edit left check.sh parseable. Both gates
green: self-test 40 cases, full survey 108 checker(s), 0 SURVIVED, 108 killed,
0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY RED, exit 0.

Honest limits: the grade asserts the invocation LINE exists, not that the pipeline
executes it (check.sh could grow an early exit that skips the step before reaching
line 1241 — the step helper's own wiring is check.sh's business, and
verify-selftests-wired.py watches the other side). The negative half (check.sh must
never run the bare survey) is deliberately a comment, not a want: a legitimate future
`--limit N` slice in the pipeline should not require editing the harness to be
allowed, and a graded negative would have said otherwise.

### Round 74 (2026-11-07) — the two wiring gates now share one runner vocabulary

Round 74 asked the r73 card's question: does verify-selftests-wired.py (the gate that
polices "does a self-test flag have a caller", 311 lines, censused, check.sh:1246)
agree with the sabotage census on what "wired" means? It did not — and the divergence
the harness's new agreement case surfaced on its FIRST live run was better than the one
hunted for:

- **Hunted for**: verify-selftests-wired's RUNNERS list knows two runners
  pipeline_references never scanned — scripts/check.ps1 and
  scripts/check-auditor-selftests.sh (the aggregator that loops eight docs-auditor
  checkers, whose omission once produced six false findings there). An excluded script
  invoked by either would read as unwired in the census's vocabulary while the other
  gate called it wired.
- **Surfaced live**: the two gates watched DIFFERENT GIT HOOKS. The other gate's
  RUNNERS names .githooks/pre-commit; the census had .githooks/pre-push since the r51
  census. Measured: pre-push names ZERO checkers (an inert entry — the campaign's
  criterion cited a hook that carries no checker wiring), while pre-commit carries
  three real gate invocations (verify-bundle-parity.py, verify-migration-column-types.py,
  verify-ftl-orphans.py, all --staged-only, bare — which is why the other gate's
  flag-matching never counted them).

`5f77fa25b` reconciles in both directions:

- The census: RUNNER_FILES extracted as a module constant — now seven runner files
  including both hooks — and workflow scanning is recursive with attic/ skipped
  (pre-checked: no attic workflow names any of the three exclusions, so the widening
  cannot wire a retired thing). pipeline_references consumes the constant.
- The other gate: .githooks/pre-push added to its RUNNERS with the measurement in a
  comment — it names no checker today, but a self-test wired into it tomorrow would
  be reported uncalled if the hook stayed invisible (the false-finding failure mode
  that gets gates muted).
- New graded case, two-sided: wiring_runner_gaps() parses the other gate's RUNNERS
  block and demands every file-typed runner it names is scannable here AND every
  baseline runner here is still named there. Either gate narrowing its runner list
  alone now reddens the census self-test. 40 -> 42 cases (plus a runner-files-exist
  case mirroring the exclusion-exists one).

Kill directions, each precise to one side: dropping check.ps1 from RUNNER_FILES is
CAUGHT with exactly that gap named; a stripped copy of verify-selftests-wired.py under
a temp ROOT is CAUGHT with exactly its gap named; control 42/42 green. The other gate
stays green untouched (6 cases; bare run 101 of 105 checkers, every declared self-test
invoked). Both gates green: self-test 42 cases, full survey 108 checker(s), 0 SURVIVED,
108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY RED, exit 0.

Honest limits: the agreement case parses the other gate's RUNNERS block TEXTUALLY (a
"ROOT / a / b" per line, comments skipped) — a restructure of that file that moves the
block or renames the variable reads as an empty parse, and the baseline-side check
(every RUNNER_FILES entry must still be named there) is what keeps an empty parse from
reading as agreement: dropping the block fails the case from the baseline direction.
The census watching an inert pre-push costs one exists+read per exclusion check and
buys the prospective direction — a hook that gains checker wiring later is already
watched, which is the same trade verify-selftests-wired's own comments defend.

