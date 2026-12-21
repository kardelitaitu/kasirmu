### Round 75 (2026-11-07) — one checker-NAME vocabulary across both wiring gates

Round 75 asked the r74 card's question one level up: the runner lists now agree — do
the NAME conventions? They did not. verify-selftests-wired's SCRIPT_RE matches four
prefixes (verify|check|classify|census) structurally; the census enumerated the same
four with NINE hard-coded glob pairs (verify-*|check-* only, per dir x suffix) and put
the other two prefixes' files in a hand-copied named list:
classify-finding-reachability.py and census-orphan-modules.py sat there because their
prefixes matched no glob — the census trailing the other gate's widening by exactly
that widening (its r157 added classify-|census- for these two files after they landed
invisible).

`60c934b6f` reconciles structurally rather than by adding glob pair #10:

- CONVENTION_PREFIXES + CONVENTION_RE built from it — the four prefixes, once, next to
  the census they define. census_files()'s glob step becomes one per-file regex match
  per census dir, killing the glob-pair MATRIX problem outright: a new docs-auditor
  verify-*.mjs or website classify-*.sh can no longer fall between a pair nobody wrote
  down (the exact rot class round-66 measured). The named list keeps the six names
  matching NO convention prefix (backup-db, restore-db, scan-unwrap-panic,
  generate-pg-migration, generate-latest-json, run-pre-push, allowlist-schema — the
  transitive case from r69) and loses the two now covered by convention; its comment
  records the move.
- New graded case (42 -> 43): the other gate's SCRIPT_RE prefix set, extracted
  textually from its source, must equal CONVENTION_PREFIXES. Two-sided in effect: the
  other gate widening tomorrow (a fifth prefix) reddens the census until the
  convention follows; this convention drifting (a prefix dropped) reddens on the
  baseline side. One vocabulary, enforced from the census side.
- Kill directions proven: harness dropping a prefix is CAUGHT at want level; the other
  gate gaining scan- in a temp-ROOT copy is CAUGHT by the same comparison the want
  performs (full self_test is not run against a fake ROOT — census_carriers() needs a
  real git tree, the probe measures the case's own comparison directly).
- Both gates green: self-test 43 cases, the other gate's 6 cases untouched-green, full
  survey 108 checker(s), 0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE,
  0 PATH ALREADY RED, exit 0 — the regex-driven convention enumerates EXACTLY the same
  108 files the glob matrix did, now with no per-dir asymmetry to maintain.

Honest limits: CONVENTION_RE is a COPY of SCRIPT_RE's shape, not an import — the two
gates stay derivation-independent by design (r69), so the regex bodies can drift in
ways other than the prefix set (a stricter name charset on one side would not redden
the prefix case). The prefix set is the part that has historically rotted; a
charset-level drift would surface as a census-vs-carriers DIFFERENCE in the coverage
case, which grades the whole enumeration every run. The named list is still hand-copied
— it stays honest only because the coverage case (expected = carriers - excluded -
harness) reddens the moment a named entry's file stops existing, stops self-testing, or
a self-tested name joins no convention and no named list.

### Round 76 (2026-11-07) — the two-gate alliance is itself two-gated

Rounds 74 and 75 made the census and verify-selftests-wired share one runner
vocabulary and one name convention, each held to the other by graded cases. What
nobody graded was the pairing itself: every round, the operator ran BOTH gates by hand
and read two green lines. If the partner's self-test went red — a case rotted, its
temp-copy machinery broke — the census self-test stayed green and only a remembered
manual step would notice. Round 76 closes that.

`fae6c74ec`: the harness's self_test() now runs the partner's `--self-test` as a graded
case through run_self_test_out — the survey's own runner, so the same timeout contract
and the same failure_cause grading apply. The partner's flag is itself wired (check.sh
"self-tests wired self-test" step at :1253, dev-ci.yml:1611) and its self-test costs
473 ms, so the harness self-test goes from ~0.15 s to ~0.62 s total — cheap enough that
check.sh can keep running the case set per commit. The closing print now says
"(44 cases, one alliance self-test runs: verify-selftests-wired)" — the old
"no checker is run" line was a property of the case set, and the property changed, so
the line changed with it.

Deliberately one-directional: the harness grades the alliance; the partner never runs
THIS self-test. A symmetric case would recurse (partner's self-test runs the harness's
self-test runs the partner's...). The wiring dimension stays bidirectional — check.sh
invokes both gates, and the partner's own corpus polices the harness's flag as one of
its 105 declared self-tests.

Measured correction mid-round: the first cut expected [rc, ""] — failure_cause returns
the partner's OK LINE on a green run (stdout fallback, r71 semantics), not "" so the
case fired wrongly on the live tree and the harness self-test went red on its own
invention. The honest shape: the cause rides along only when red
(`[arc] + ([acause] if arc else [])` vs [0]) — green is exactly [0]; red shows the
partner's own failure line in the want message.

Kill directions: a lying runner (patched to return (1, "fabricated failure")) is
CAUGHT; a partner copy whose self-test exits 2 (temp file, pointed at via the new
ALLIANCE_PARTNER pathspec) is CAUGHT with its real cause line in the message; control
44/44 green. Both gates green: harness 44 cases exit 0, partner 6 cases, full survey
108 checker(s), 0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH
ALREADY RED, exit 0.

Honest limits: the alliance case trusts run_self_test_out's subprocess to behave like
check.sh's invocation of the partner — same interpreter (sys.executable vs python3 in
check.sh), same tree, no env pinning; a divergence that only manifests under check.sh's
environment would need a check.sh-side case, which is the r73 boundary (the pipeline
runs graded cases only, the survey stays manual). The partner's self-test internally
runs ITS bare gate against a temp copy of the live tree — so the census self-test now
costs one git-ls-files-free scan of three script dirs, still side-effect-free.

### Round 77 (2026-11-07) — the race measured, the partner's per-commit wiring graded

The r76 card asked: can uncommitted concurrent edits to the partner fool either gate,
and should the alliance case pin to the committed blob? Round 77 measured before
touching anything, and the measurement killed the pin idea with evidence:

- **Interpreter identity dissolved**: python and python3 are the same CPython 3.14.5
  here, so run_self_test_out's sys.executable invocation matches check.sh's invocation
  of the partner, not merely its tree. r76's honest limit (interpreter divergence) is
  gone; the alliance comment now carries the measurement.
- **Working-tree grading is deliberate and uniform**: every case reads the working
  tree — census_carriers, the SCRIPT_RE extraction (r75), the runner agreement (r74),
  the alliance case (r76), and the survey itself. Pinning ONE case to HEAD would
  diverge it from the rest; a mid-edit tree is the §7.3 stop condition ("dirty with
  content that is not yours: stop and say so"), a human fact no pin can encode. The
  gates grading the tree you are about to trust IS the design; the race is owned by
  the commit policy, not by a blob read.
- **The real gap found instead**: the partner's self-test cannot see its own per-commit
  wiring. Its wiring criterion accepts ANY runner — measured: dropping check.sh's
  "self-tests wired self-test" step (check.sh:1253) while dev-ci.yml:1611 keeps its
  twin leaves the partner wired, its self-test green, and per-commit enforcement
  silently gone, reddening nothing anywhere. Exactly the r73 shape (this harness's own
  flag got a checksh_invokes_self_test case then), one layer out.

`94820ee7b` adds checksh_invokes_alliance() + a graded case (44 -> 45): check.sh must
still carry "scripts/verify-selftests-wired.py --self-test". Kill directions: a lying
helper is CAUGHT; a real check.sh copy minus the step, under a temp ROOT read at helper
level (no git calls — the r75 lesson about fake ROOTs), is CAUGHT; control 45/45 green.
Both gates green: harness 45 cases exit 0, partner 6 cases, full survey 108 checker(s),
0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY RED,
exit 0.

Honest limits: the case demands the literal step string in check.sh — a legitimate
refactor of check.sh's step syntax (quoting, line wrapping) reddens it and costs one
comment-line update here; that brittleness is the same direction as r73's case and is
the point (the string IS the enforcement). The alliance chain now has three graded
links: the partner's self-test green (r76), check.sh carrying the partner's step
(r77), and the runner/name vocabularies shared (r74/r75) — but the chain's terminal
still trusts check.sh's own integrity, which no case grades (the eight-step hook list
is graded by verify-agents-mirrors.py, a different lane).

### Round 78 (2026-11-07) — survey slices: deterministic, bounded, self-describing

The r77 card pointed at the exclusion evidence; reading the actual code moved the round.
The exclusion properties were already graded (exists / flag-carried / unwired /
not-transitively-loaded, lines 925-947, all auto-iterating CENSUS_EXCLUDED) — but the
long-parked candidate "survey --limit N slice semantics" turned out to hide three real
defects in main()'s chunked-measurement mode:

- **--skip -3 silently WRAPPED**: `files[skip:]` on a negative skip measures the LAST
  three checkers, not an error — the operator believes they measured the head of the
  census. Python slicing semantics interpreting operator intent.
- **--limit 0 silently measured EVERYTHING**: `if limit:` is falsy on 0, so the "empty
  chunk" was a full 12-17 minute survey — the opposite of what was asked.
- **A chunk's summary was indistinguishable from a full census**: "sabotage: 30
  checker(s) ..." reads the same whether 30 is the whole world or 30 of 108 — chunks
  that silently miss checkers read as measured, the round-66 disease in slice form.

`b015c9d3b`: slice_error() (pure validator: negative skip refused, non-positive limit
refused, with the WHY in each message) + survey_slice() (deterministic slice in
census_files()'s documented order — three dirs in fixed tuple order, sorted within
each, then the named list — so consecutive chunks partition with neither overlap nor
gap). survey() now calls survey_slice; SystemExit carries the refusal message. main()
prints "[slice skip=N limit=M of 108 censused]" on any chunked run — live-verified:
`--limit 2` ends "sabotage: 2 checker(s) [slice skip=0 limit=2 of 108 censused], 0
SURVIVED, 2 killed ...", so chunk sums can be checked against 108 by an operator.

Graded at the self-test level with SYNTHETIC lists (running real checkers is never a
self-test act): five new cases (45 -> 50) — negative skip refused, non-positive limit
refused both ways, valid chunk passes, consecutive 2-chunks of a 6-list sum to exactly
6, and a mid-census slice takes exactly the census-order rows (["b.py", "c.py"]).
Kill directions: a lying slice that ignores skip/limit is CAUGHT by the partition
arithmetic (expected 6, got 18); a lying validator is CAUGHT by the refusal cases;
control 50/50 green. Both gates green: self-test 50 cases exit 0, partner 6 cases,
full survey 108 checker(s), 0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO
MUTATABLE, 0 PATH ALREADY RED, exit 0.

Honest limits: the partition cases grade slice ARITHMETIC on synthetic lists, not that
census_files()'s order is stable across Python versions — the order is held by
fixed tuple iteration + per-dir sorted(), which is deterministic by construction, but
a future edit that reorders the dir tuple or the named list changes every chunk's
content silently; the [slice ... of 108 censused] note makes the SIZE visible, not the
membership. The chunk exit contract measures its own rows only (a clean chunk exits 0
even while unmeasured census rows remain) — that is the point of chunking, and the
censused total in the note is what makes the remaining work countable.

### Round 79 (2026-11-07) — the exclusion alarm's fire direction, graded every run

The r78 card asked for a census-criterion regression: when an excluded file actually
becomes wired, do the exclusion cases redden exactly one clear case, or crash into a
muddy loop? Measured before touching anything, with a temp check.sh naming
restaurant-coverage.py under a patched ROOT (no real-tree edit):

- **The shape is already clean**: exactly ONE bad entry — "scripts/restaurant-coverage.py
  is now pipeline-wired (scripts/check.sh) — it must join the census" — file, runner,
  remedy, no crash, no muddy second signal (the transitive-load scan is a different
  signal with its own line and only fires when a censused file LOADS the excluded file,
  not when a runner invokes it).
- **But the fire direction had never been graded**: the unwired loop's graded case
  covers the live tree's silence (pipeline_references == []); that the alarm FIRES when
  the signal appears was proven only in ephemeral kill probes (.agents/, untracked) —
  rerun once in round 72 and never again since. A regression in the signal function
  itself (e.g. someone inverts the substring match) would pass the self-test forever.

`fb4433380`: pipeline_references() is split into runner_texts() (the disk corpus,
unchanged semantics: RUNNER_FILES + recursive attic-skipped workflows) and a PURE
wiring_hits(name, texts) — sorted output, substring match preserved. The self-test now
holds the signal both ways with a synthetic dict, writing no files (50 -> 52 cases):
a wired exclusion surfaces with its runner named; an unwired name stays silent.

Kill directions: a signal that never fires is CAUGHT; a signal that fires on everything
is CAUGHT; control 52/52 green. Live fire shape re-measured post-refactor: temp check.sh
-> ['scripts/check.sh'] -> the exact bad-entry line above. Both gates green: harness
52 cases exit 0, partner 6 cases, full survey 108 checker(s), 0 SURVIVED, 108 killed,
0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY RED, exit 0.

Honest limits: wiring_hits matches by SUBSTRING, so a runner mentioning a longer name
that CONTAINS an excluded basename (no such file exists today) would fire a false
alarm — the false direction is safe here (it sends a human to look, the correct
failure direction for a parked script), while the true direction (mention => wiring)
is the r69 lesson and cannot be tightened without missing shell one-liners. The
transitive scan (censused files' text, lines 973-978) keeps its own substring semantics
and its own message; its fire direction remains probe-proven only — same shape as this
round started with, left for a future round if it ever earns a pure refactor too.

### Round 80 (2026-11-07) — the census enumeration sheds nothing silently

The r79 card asked whether the coverage case's message distinguishes "never enumerated"
from "flag lost". Measured: it cannot see flag loss AT ALL. census_files() filters BY
SELF_TEST_FLAG (quoted-only), census_carriers() filters the same way, so a checker whose
self-test was removed drops out of BOTH sides of the coverage diff — missing stays empty,
extra stays empty, the file leaves the survey with no line. The round-72 mirror direction
("an excluded script that stops quoting the flag is a dead file") was graded for
CENSUS_EXCLUDED only; for censused files the same loss was invisible. Worse: a
convention-matching file with no flag never entered ANY ledger — no census row, no
coverage diff, no partner alarm.

`4385ad9bc`: CENSUS_NAMED extracted to one constant (census_files() semantics unchanged);
census_enumeration_problems() = the PRE-FLAG enumeration (convention-matching files in
the three census dirs + every CENSUS_NAMED entry) held to "carries the flag OR is
accounted in CENSUS_UNFLAGGED with its wiring declared". Three new cases (52 -> 55):
nothing sheds silently; every account exists and stays flag-less (an account GAINING a
flag is a stale account — it should join the census properly); each account's DECLARED
wiring is still exactly true, graded with round-79's pure wiring_hits signal.

The alarm's first act found two silent drops my own first scan missed (my scan matched
bare --self-test; the real filter is quoted-only):
- **scripts/check-auditor-selftests.sh** — a RUNNER, not a checker: eleven explicit
  UNQUOTED --self-test invocations of docs-auditor checkers (its own lines 21-23 explain
  why explicit), in RUNNER_FILES itself, wired at check.sh:295 + dev-ci.yml:1038. The
  convention sweep caught it by name; the flag filter rightly dropped it; nothing said so.
- **scripts/verify-website-assets.py** — a wired gate with NO self-test anywhere (its one
  --self-test mention is prose): check.sh:1099 + dev-ci.yml:228 (+ run-pre-push.py:462,
  outside the runner corpus). The known unclosable "checkers without self-tests" gap,
  now VISIBLE instead of shed.

Both are accounted in CENSUS_UNFLAGGED with declared wiring; the harness had prior
history with verify-website-assets.py (line 477: "a substring search is not a census").
The other two accounts: census-sync-ingest-admits.py (deliberately runner-less by its own
docstring — zero runner mentions, graded to STAY zero) and check-replay-fork.py (external
self-test test-replay-fork.py by design; both gate and self-test graded invoked at
check.sh + dev-ci.yml exactly as declared).

Kill directions: a temp-tree fake flag-less convention file + a deleted CENSUS_NAMED
entry both fire the shed case (CAUGHT); dropping the account tuple fires it (CAUGHT);
a declared-wiring lie (replay-fork's gate claim quietly losing check.sh) is CAUGHT by
the exactness case with the per-claim signal ([False, True, True, True]); control
55/55 green. Both gates green: harness 55 cases exit 0, partner 6 cases, full survey
108 checker(s), 0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH
ALREADY RED, exit 0.

Honest limits: the shed scan reads the live tree, so its fire direction stays
probe-proven (temp ROOT, helper-level) rather than file-free — same shape as the
transitive scan; the accounts' evidence is comment-carried for the WHY (like
CENSUS_EXCLUDED r72) but their wiring is DECLARED and graded, so they cannot rot the
way prose evidence can. verify-website-assets.py remains a gate with no self-test —
accounting it does not close the gap, it just stops the census from pretending the gap
isn't there. A fifth category (convention file in the docs-auditor/website dirs with an
unquoted flag mention) would surface the same way the first four did — by reddening the
shed case the moment it lands.

### Round 81 (2026-11-07) — the criterion's wiring half, held for the whole censused set

The r80 card asked whether the partner's tolerance and the harness's four accounts tell
the same story. Measured: the partner has NO tolerance list — its gate is hard (any
declared --self-test invoked by no runner exits 1 with the remedy printed). The two
gates agree STRUCTURALLY: the three CENSUS_EXCLUDED names never matched its SCRIPT_RE
(sign-/restaurant-/extract- prefixes are outside it), and all four CENSUS_UNFLAGGED
accounts fail its quoted-flag test — so nothing is double-counted and nothing slips
between them on the convention side.

But reading the partner's corpus rule exposed the real seam: **nobody held the censused
population's wiring**. The partner audits only flag-carrying SCRIPT_RE matches; the
seven CENSUS_NAMED files match no convention prefix, so they are invisible to it. The
harness's coverage case compares ENUMERATION (carriers vs censused), not INVOCATION —
a named file whose runner step was deleted stayed censused forever: its self-test
stopped being invoked by any pipeline, the survey kept grading it by hand, and no gate
reddened. The census criterion's second half ("a running pipeline depends on it") was
held only BACKWARDS (an excluded file gaining wiring reddens, r72) and structurally
(convention files via the partner), never directly for the set itself.

`0a9022e10`: censused_wiring_problems() — every censused file must be runner-wired
(wiring_hits over the runner corpus) OR transitively loaded (the r69 path-load shape,
now a pure helper transitively_loaded(name, censused_texts) with self-exclusion).
Three new cases (55 -> 58): the whole censused set stays wired-or-loaded; a path-load
in a censused file counts as the wiring (the allowlist-schema shape, synthetic);
a file does not load itself. Round-81 live measurement: 107 of 108 runner-wired;
allowlist-schema.py is the one transitive case (loaded by verify-ipc-parity.py and
verify-scoped-reads.py) — held now instead of remembered.

The two gates' union is now complete and each half is graded: partner = every
flag-carrying convention file must be invoked (its own hard gate); harness = every
censused file (named included) must be invoked or loaded; the convention namespace is
partitioned by the shed case (r80); runner vocabulary agreed both ways (r74); name
convention agreed (r75).

Kill directions: a lying wiring_hits (nothing runner-wired) is CAUGHT (the shared
signal's lie cannot survive the self-test); a dead transitive half is CAUGHT by the new
case itself ("...is censused but no runner invokes it and no censused file loads it");
control 58/58 green. Both gates green: harness 58 cases exit 0, partner 6 cases, full
survey 108 checker(s), 0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE,
0 PATH ALREADY RED, exit 0.

Honest limits: the transitive half keeps substring semantics (a comment mention fires
TOWARD wired — the safe direction for a censused file, the dangerous one for an
exclusion, where the existing scan runs the other way). The wiring corpus is
RUNNER_FILES + workflows: a censused file invoked ONLY from outside that corpus
(run-pre-push.py, which sits outside the partner-shared list) reads as transitive-or-
unwired here — none exists today (verified: 107 runner-wired via corpus-visible
callers), but a future checker wired solely through a non-corpus orchestrator would
need either a corpus widening (an alliance move, both sides) or a declared account.

### Round 82 (2026-11-07) — the alliance's list parse is total

The r81 card asked whether the alliance's textual list parsing could silently tolerate a
reformat. Measured: the r74 parser (`_other_gate_runners`) read the partner's RUNNERS
block line by line and kept only lines carrying quoted tokens — a line with NO quoted
token (a variable splat `RUNNERS_BASE,`, a computed path) was SILENTLY DROPPED. The
partner would then scan a runner this vocabulary cannot see, and the agreement's whole
point — no runner outside the shared list, because an exclusion could depend on wiring
the census cannot scan — dies QUIETLY. Live measurement 2026-11-07: the partner's block
has 32 lines (23 comments, zero no-quote code lines) and parses to exactly 8 entries
(7 file-typed + the workflows dir), gaps [] — the silent drop has not fired yet; this
makes the next one loud.

`36f1cbc98`: the parse is now TOTAL and PURE. `_parse_other_runners(text) ->
(entries, refused)`: every block line yields either an entry or a refusal naming its
line; a missing RUNNERS block is refused outright. `runner_gaps(other_file_runners)`
holds the two-sided gap arithmetic purely. `wiring_runner_gaps()` = disk read +
parse + refusals ARE gaps. Four new cases (58 -> 62): a variable-splat line is
refused, not silently dropped; a missing block is refused; a partner runner only it
knows is a gap named; a shrunken partner set reports every lost runner exactly once
(the shared member is not double-reported — a first draft of this case expected all
seven from a set holding one baseline runner and the SELF-TEST caught the draft before
any commit; the alarm grading its own alarm's arithmetic is the point of the shape).

Kill directions: a lying total parser (refuses nothing, sees nothing) is CAUGHT by the
live agreement case; a lying gap arithmetic (all agreement silent) is CAUGHT by the
new pure cases; control 62/62 green. Both gates green: harness 62 cases exit 0,
partner 6 cases, full survey 108 checker(s), 0 SURVIVED, 108 killed, 0
RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the parse still joins ALL quoted tokens on a line, so a trailing
comment carrying quotes would garble an entry into a loud false gap (no such line
exists in the live block; the failure is loud, which is the direction that matters —
but a future rewrite should decide the semantics deliberately). The partner side still
does not parse the harness's list back (one-directional by design; its own gate is
hard and its corpus rule is structural).

### Round 83 (2026-11-07) — the flag and comment vocabularies are shared

Two alliance seams remained ungraded. First, the FLAG-DECLARATION literal: both gates
decide "this file declares a self-test" with the quoted-only regex
`["']--self-test["']` — as separate copies. Round-80 proved the quoted-only semantics
is load-bearing (check-auditor-selftests.sh's eleven UNQUOTED invocations rightly
declare nothing), but nothing held the two literals together: one side loosening to a
bare --self-test match would change who "declares" without any alarm. Second, the
COMMENT-STRIP divergence: the partner's called() drops whole-line comments before
matching (its docstring records the live case — verify-migration-column-types.py
documenting its own dead flag beside the flag), while the harness's wiring_hits
counted them — the two gates could give OPPOSITE answers to "is this wired" for a
file whose only runner mention sits in a comment: the harness would keep it censused
(r81) or excluded (r72) on comment-wiring while the partner reddened. The harness's
direction was the dangerous one: comment-wiring grading a lie.

Measured 2026-11-07 before landing: the partner's literal is verbatim identical to
SELF_TEST_FLAG.pattern, and ZERO censused files and ZERO accounts change verdict
under the strip — the alignment is behavior-preserving on the live tree.

`5b6da0c24`: _drop_comment_lines() — the partner's strip_full_line_comments
semantics, whole-line only, with the under-reporting toward wired named; wiring_hits
matches against stripped text. Three new cases (62 -> 65): the partner's source must
contain the harness's flag literal verbatim (the r75 shape applied to the flag — one
side changing it alone reddens); a whole-line comment is not wiring; a live line
beside a comment still wires.

Kill directions: a lying flag literal (patched to an unquoted shape) is CAUGHT — the
case reads the live literal, and the false literal also fails the exclusion case
upstream (the literal is load-bearing in both places, which the probe shows); a lying
strip (comments wire again) is CAUGHT by the new pure case; control 65/65 green. Both
gates green: harness 65 cases exit 0, partner 6 cases, full survey 108 checker(s),
0 SURVIVED, 108 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH
ALREADY RED, exit 0.

Honest limits: the strip is whole-line only by the partner's own documented choice —
a trailing comment on a live line stays counted (under-reporting toward wired, named
not hidden). The flag case grades the literal's PRESENCE in the partner's source, not
that the partner USES it in declares_selftest — a partner rewrite that keeps the
string but changes the call would pass this case while changing semantics; the
partner's own six cases and the live alliance run (r76) are the backstop there.

### Round 84 (2026-11-07) — comments satisfy no wiring check

The r83 card's worry about the alliance case's exit contract dissolved on inspection:
`run_self_test_out` returns (exit, cause) and the case wants [arc] + cause-if-red
against [0] — a failing partner case lands as [2, cause], a timeout as [None]; the
contract already surfaces both. Reading the case exposed the REAL remainder: four
textual signals still matched comment-blind RAW text, where a commented-out step
satisfies the check and a comment mention grades a lie. (1) checksh_invokes_self_test
and (2) checksh_invokes_alliance — the two per-commit wiring checks would stay green
on a commented-out invocation; (3) transitively_loaded — a comment naming a censused
file counted as a LOAD, the false-wired direction; (4) the exclusion transitive scan —
a comment naming an excluded file forced it into the census (the loud direction, but
the same vocabulary lie). The r81 note had even argued comment over-firing was "the
safe direction" for a censused file — wrong under the r83 alignment, and now corrected
in place.

Measured before landing: every live invocation and load sits on a live line (check.sh
steps at :295/:777/alliance; the allowlist-schema loads in code), so the alignment is
behavior-preserving on the live tree.

`4615cd59e`: both checksh_invokes_* gain an optional text param (pure over given
text, disk default) and match over _drop_comment_lines; transitively_loaded strips
before matching; the exclusion scan strips the censused text. Four new cases (65 ->
69): a commented-out step wires neither the harness nor the alliance; a live step
beside a comment still wires; a comment naming a checker is not a load.

Kill directions: a lying strip (identity) is CAUGHT — the comment cases redden
immediately; a lying loads signal (everything loads everything) is CAUGHT by the
r81 pure case; control 69/69 green. Both gates green: harness 69 cases exit 0,
partner 6 cases, full survey 108 checker(s), 0 SURVIVED, 108 killed, 0
RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the alliance case's fire direction on a RED partner remains
probe-proven rather than graded — the case runs the real partner file, and a
self-test that fakes its partner would grade nothing; the contract arithmetic is
visible at the case and the partner is green by its own gate every run. The
checksh_invokes_* functions now take text, but their LIVE cases still read the disk
file (the working tree is what the pipeline runs, consistent with every other case).

### Round 85 (2026-11-07) — the unclosable gap closed

The census's last honest gap was the one round-80's accounting had made visible rather
than closable: verify-website-assets.py, wired at check.sh:1099 + dev-ci.yml:228, with
NO --self-test anywhere — held by a CENSUS_UNFLAGGED account, the only flag-less,
runner-wired checker left. Its own docstring carried a measured round-14-era defense:
both extraction paths fail toward noise (break the import regex and every asset reads
ORPHAN; break the dynamic-resolver regex and the orphan check ENABLES), so a liveness
test was said to have nothing to catch. That argument answered "can it go quiet" but
not the census's question — "is the capability declared and graded" — and the survey's
per-candidate mutation model measures liveness directly anyway.

`0bd73e523`: the gate grew a graded --self-test (13 cases: the four dynamic shapes, a
plain literal import NOT matching, the vite ?url suffix split — the every-asset-looks-
orphaned lesson — the KNOWN_RASTER_SVGS ratchet pinned at exactly logo-os-android.svg,
list_graded's 1/2/3 forms, and the two live scans' return types, where a gutted scan
returns None and the isinstance cases catch it). check.sh gains a self-test step beside
the gate step; the checker is wired twice over (gate + its self-test). The harness
retired the CENSUS_UNFLAGGED account; nothing flag-less and runner-wired remains.

Wiring lesson measured this round: the check.sh invocation ran the CHECKER without the
flag, so the partner's hard gate went red on the first landing — declared self-test,
uncalled. A checker's invocation is not its self-test's invocation; the partner's
CALL_RE demands the flag, and now the pipeline invokes it like every other self-test.

Kill directions: resurrecting the CENSUS_UNFLAGGED entry is CAUGHT (the file now
carries the flag, so the flag-less-accounts case reddens); the alliance case red on
the unwired intermediate was itself the live catch. Survey first grading: the new
checker's self-test KILLED its first candidate (find_dynamic_resolvers gutted ->
None -> caught). Both gates green: harness 69 cases exit 0, partner 6 cases, full
survey 109 checker(s), 0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE
FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the self-test's scan cases read the live website/src tree (read-only,
junction-stable in the staged copies); the KNOWN_RASTER_SVGS pin is a policy ratchet,
not a behavior test — it reddens on any addition, by design. The gate's own tree-walk
rules (size, base64, orphan) remain graded by the survey's mutation model, not by
synthetic fixtures.

### Round 86 (2026-11-07) — the alliance fire directions, graded

The last probe-proven limit in the harness's own honest-limits ledger was the alliance
case's fire direction: rounds 84 and 85 verified by INSPECTION that a red partner
reddens ([rc] + cause-if-red against [0] lands [2, cause] on failure, [None] on a
timeout), but inspection is a reading, not a grade. The case's arithmetic lived inline
-- exactly the shape the harness exists to retire.

`867af9aca`: the arithmetic is extracted into alliance_grade(rc, cause) -- pure, sitting
beside run_self_test_out, the runner it grades -- and the live case calls it. Four new
graded cases (69 -> 73): a red partner's [2, "its own cause"]; that this is not the
green grade; that a timeout's [None] is not the green grade either; and the round-76
lesson as a pinned case -- a green partner's cause is the partner's own OK line (the
stdout fallback in failure_cause), so alliance_grade must DROP it on green or every
green run reddens. The live tree's green run doubles as the fallback's proof: the case
runs the real partner every self-test.

Kill directions: a lying grade (always [0]) is CAUGHT by the red-direction cases; a
leaking grade ([rc, cause] always) is CAUGHT twice -- by the pinned green-drop case
and by the live case itself, whose green partner then grades [0, "SELF-TEST OK..."].
Control 73/73 green. Both gates green: harness 73 cases exit 0, partner 6 cases, full
survey 109 checker(s), 0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE
FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: alliance_grade is graded over its INPUTS; the LIVE half (that
run_self_test_out really returns (2, cause) on a red partner) still rests on the
partner being red-on-red by its own gate -- the partner's exit contract is its own
self-test's subject, and the alliance case runs the real partner file every round.
The timeout direction is graded as arithmetic ([None] != [0]); the 300-second wall
itself is run_self_test_out's contract, unchanged since round 76.

### Round 87 (2026-11-07) — the census denominator is walked, not curated

Round 85 closed the last KNOWN gap; this round asks the harder question the r85 card
named: can an UNKNOWN checker be invisible? Measured: census_files() unions the
convention (CONVENTION_RE) with CENSUS_NAMED, so a NEW flag-carrying checker named
outside the convention (say orchestrate-x.py) and wired into a runner enters neither
ledger — the survey never grades it, and neither gate can see it. Silent, the round-66
disease in a new key: the enumeration is curated, and curation only answers for the
files someone thought to list. Walking the partner's three audit dirs and counting
quoted-flag carriers found 112: 102 convention + 7 named + 3 excluded + the meter
(sabotage-selftests.py itself — flagged, runner-wired via check.sh, and deliberately
not a subject of its own survey; until now that exclusion lived only in a comment).

`f754d67a1`: CENSUS_DIRS extracted to one constant (census_files and the new walk
share it — the r66 note's own rule against copied globs, applied to the harness);
flag_carriers() walks the dirs for quoted-flag .py/.mjs/.sh; account_carriers()
is the PURE four-ledger classifier (convention by basename, CENSUS_NAMED basenames,
CENSUS_EXCLUDED paths, the meter) whose empty result IS the completeness claim.
Seven new cases (73 -> 80): the live walk accounts everything; the walk actually
sees known carriers (a blind enumeration lies silently — pinned); a synthetic
non-convention carrier reddens; a convention carrier, a named basename, an excluded
path, and the meter are each accounted; the meter is graded as NOT a survey subject.

The live case fired on the first landing — with the WRONG set: the classifier's first
draft did not honor the convention ledger and listed 102 convention carriers as
unaccounted. The SELF-TEST caught its own draft before any commit, which is the
system working; the fix made the four ledgers explicit in one signature.

Kill directions: an always-accounted classifier lie is CAUGHT (the synthetic
new-carrier case reddens); a blind-walk lie (sees nothing) is CAUGHT by the
sees-known-carriers pin; control 80/80 green. Both gates green: harness 80 cases
exit 0, partner 6 cases, full survey 109 checker(s), 0 SURVIVED, 109 killed, 0
RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the walk covers the three dirs the PARTNER audits (they are the same
three today; the partner's CHECKER_DIRS remains its own constant, and dir drift
between the two gates is ungraded — widening it would mean parsing a parenthesized
ROOT / piece expression, which the r82 parse style could do but this round did not).
The flag search is the same quoted-literal rule as SELF_TEST_FLAG, so unquoted
invocation prose stays out, as intended since round 80.

### Round 88 (2026-11-07) — the audit dirs are held equal from both sides

The r87 card named the seam its own walk could not grade: the harness's CENSUS_DIRS and
the alliance partner's CHECKER_DIRS are the same three dirs TODAY, and nothing held them
equal — one gate could widen (or lose) its audit scope alone, and the unshared dirs would
go ungraded by the other gate silently. Measured both texts: the harness writes the tuple
as plain quoted whole paths; the partner writes each dir as a ROOT / "piece" / ...
expression, so its parse must join quoted pieces between commas (r82-style source parse,
with whole-line comments dropped first — the round-83 primitive — so a commented entry
cannot count; a missing block parses to [] and reddens).

Two commits, one per gate, each case reading the other's EXISTING constant — the mirrors
are independent and either order lands green:
- 0e32bbbcc (partner): harness_census_dirs() + two cases (pure tuple read, live mirror),
  6 -> 8 cases; the self_test docstring now names its two live reads honestly.
- 5c5357130 (harness): _parse_partner_dirs() + three cases (pure ROOT-piece join, missing-
  block refusal, live mirror), 80 -> 83 cases; the r86 case's synthetic partner OK line
  updated to the partner's new 8-case shape.

First landing caught a real platform fact: the partner's expected list used
str(d.relative_to(ROOT)), which yields backslashes on Windows, against the harness's
posix tuple — the SELF-TEST fired on the separator before any commit. as_posix() on both
sides is the fix, and the probes patch the same lie family afterwards.

Kill directions (both gates): a lying-always-equal parser is CAUGHT by its own pure case
on each side; a blind refusal is CAUGHT (the refusal case pins the empty parse, and the
live mirror reddens); controls green — harness 83 cases exit 0, partner 8 cases. Full
survey 109 checker(s), 0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE
FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the mirror grades DIR EQUALITY, not purpose — if one gate renamed its
constant or moved its list out of source (say into a config file), both parsers parse to
[] and both mirror cases redden together: loud, but the diagnosis ("missing block") would
point at the wrong rename until someone reads the diff. The partner's RUNNERS block
remains a separate sync question (graded since r82's two-sided diff).

### Round 89 (2026-11-07) — the pre-push orchestrator is graded a mirror

The r86 card's open question, measured: run-pre-push.py invokes 18 checker scripts in
gate form, and the exclusive list is EMPTY — every one is also named in a runner file
(check.sh, the hooks, dev-ci.yml, the package.jsons). The orchestrator is itself
runner-wired (pre-push hook, check.sh, check.ps1) but is NOT a runner file, so the
census's wiring scan cannot see its children: a checker invoked ONLY by the orchestrator
would be sole-provider wiring invisible to both gates. Today that is a latent seam, not
a live one — so the round's step is to grade the mirror property itself.

`f35a1642c`: orchestrator_invocations() extracts the scripts/ basenames the orchestrator
invokes (comment lines dropped — the r83 primitive; a commented invocation cannot wire);
sole_orchestrator_wiring() is the PURE classifier: census-shaped checkers (convention or
CENSUS_NAMED basename) no runner file names. Five new cases (83 -> 88): the synthetic
lonely checker reddens; a runner mention satisfies; a non-census helper is OUT of the
claim's scope (the property is about scripts whose wiring the census claims to know, not
about every helper — pinned, not implied); the extraction sees two real invocations (the
blind-lie direction); and the live mirror is empty.

The live self-test caught its own draft before any commit: the classifier's first draft
matched the anchored convention against the FULL rel path ("scripts/verify-lonely.py")
instead of the basename and returned [] on the synthetic red case — control reddening on
landing, the same shape as rounds 87 and 88. Fixed to basename matching, consistent with
account_carriers' key shape.

Kill directions: an always-mirrored classifier lie is CAUGHT (the synthetic case);
a blind extraction lie is CAUGHT (the sees-real-invocations pin); control 88/88 green.
Both gates green: harness 88 cases exit 0, partner 8 cases; full survey 109 checker(s),
0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY
RED, exit 0.

Honest limits: the mirror property is graded against RUNNER FILES' TEXTS, so it
inherits their blindness — an invocation inside a workflow step built by string
concatenation (the AGENTS.md pathspec hazard) can mention a checker in a form no
substring finds; that class of lie is unmeasured everywhere, not just here. And the
claim covers census-shaped scripts only: a sole-provider HELPER stays invisible by
design, pinned by its own case rather than hidden.

### Round 90 (2026-11-07) — the CI plane is held to the mirror property too

The r89 property had a blind spot by construction: the harness's wiring scan reads
RUNNER_FILES, and RUNNER_FILES holds no .yml — while census_files()'s own docstring
counts a workflow as DIRECT wiring. Measured across all five workflow files
(android, dev-ci, docker-digest-drift, release, website): 105 script invocations, 84
census-shaped, and the exclusive list is EMPTY — every workflow-invoked census-shaped
script is also named in a runner file. The docstring's claim is true today only by
REDUNDANCY, and nothing graded that.

`e0a2781b5`: workflow_invocations() (the r83 comment primitive applied to YAML — a
commented step cannot invoke anything) plus four cases (88 -> 92): extraction with
comment-drop graded purely, the comment-alone refusal pinned, the dev-ci walk pinned to
two real invocations (blind-lie direction), and the live mirror over ALL workflow files
held empty through the r89 classifier (sole_orchestrator_wiring is generic; its docstring
now says so). census_files()'s docstring states the machinery honestly: a workflow counts
on the partner's scan directly, and on this harness's scan only through the graded
round-90 redundancy.

Kill directions: a blind CI walk is CAUGHT (the extractor's pure case); an
always-mirrored classifier lie is CAUGHT (the r89 synthetic case reddens through the
shared classifier); control 92/92 green. Both gates green: harness 92 cases exit 0,
partner 8 cases; full survey 109 checker(s), 0 SURVIVED, 109 killed, 0
RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the mirror is graded against RUNNER_FILES' texts, inheriting their
substring blindness (a concatenation-built invocation dodges it — unmeasured
everywhere). The live case walks the workflows DIR each run; a workflow file with a
non-.yml suffix (.yaml is covered; a new extension would be silently out) — the suffix
tuple is pinned in the case's own code, so widening it is a visible diff.

### Round 91 (2026-11-07) — the exclusion account is held to its own criterion, live

The case inventory (measured before landing: 82 graded want() names read out of order)
showed the exclusion machinery's fire direction graded PURELY since round-79 — a
synthetic runner dict — while the LIVE claim sat ungraded: if sign-plugin.py,
restaurant-coverage.py or extract-updater-seed.py gained a runner step or a path-load,
no gate would redden. The exclusion list would become a hiding place: a wired,
flag-carrying, self-tested checker outside the census — invisible to the survey, to
censused_wiring_problems (which grades only censused files), to the r87 walk (which
trusts the exclusion ledger), and to the partner (none of the three matches SCRIPT_RE).

`e3008e254`: one live case (92 -> 93) holding all three excluded scripts to BOTH halves
of their account's criterion — no runner names them (wiring_hits) and no censused file
loads them (transitively_loaded) — expecting three empty lists. Measured before
landing: all three silent on both signals. If the account rots, the case reddens with
the wiring named and forces the decision: census it or unwire it.

A probe lesson worth recording: the first probe pair patched the signals to lie about
one file TOWARD the truth (returning [] for a file whose truth is []) and passed —
indistinguishable by construction. The correct probe directions: an over-firing lie is
CAUGHT by the new live case (proving it reads the signal), and a silent lie is CAUGHT by
the round-79 pure case (a wired exclusion surfaces with its runner named) — the two
layers hold each other's opposite failure mode. Control 93/93 green.

Both gates green: harness 93 cases exit 0, partner 8 cases; full survey 109 checker(s),
0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY
RED, exit 0.

Honest limits: the live case reads census_files() for the load half, so a load from a
NON-censused file (another excluded script importing a sibling) is out of the claim's
scope — two excluded scripts wiring each other stays invisible to this case, and to
every wiring signal in both gates (the load corpus is censused files only).

### Round 92 (2026-11-07) — the wiring corpus's basename key is graded for collisions

First, a correction to the r91 note's named limit: an excluded-to-excluded load creates
no RUNNING-pipeline dependence — the criterion is pipeline dependence, not mentions — so
the load corpus staying censused-only is the census's semantics, not a hole. The limit
was real as a sentence but not as a seam. The sharper seam was sitting in the r87 walk's
own output: check-gate-runners.py exists TWICE — scripts/ and
.agents/skills/docs-auditor/scripts/ — the census's only basename collision (measured:
exactly one among 109). Every basename-keyed signal (wiring_hits, account_carriers,
sole_orchestrator_wiring, the exclusion case, the unflagged accounts' declared wiring)
sees ONE name where there are TWO files: deleting one copy's runner step looks like
nothing, because the other copy's mentions satisfy the shared key. Today the ambiguity
is masked — both copies are invoked by FULL path in the same three runners (check.sh,
check-auditor-selftests.sh, dev-ci.yml) — which is precisely why it needed grading
before it rotted.

`bc092f207`: collisions_of() is the PURE pair-classifier; collided_census_names() applies
it live to the census; fullpath_wiring() is identity-precision wiring (the full
repo-relative path in comment-stripped runner text — a bare basename does not satisfy
it, pinned). Six new cases (93 -> 98): synthetic pair found, collision-free set empty,
the live collision pinned to the known pair (a NEW collision reddens the shape and
forces conscious handling), basename-insufficiency pinned, full-path mention accepted,
and each collided file graded to at least one full-path runner mention.

Kill directions: a collision-blind lie is CAUGHT (the synthetic-pair case); a
basename-grade fullpath lie is CAUGHT (the basename-insufficiency pin); control 98/98
green. Both gates green: harness 98 cases exit 0, partner 8 cases; full survey 109
checker(s), 0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION,
0 PATH ALREADY RED, exit 0.

Honest limits: full-path wiring is substring containment in comment-stripped text — a
runner naming the path in prose still counts, the same text-scan class as every signal
since r76. The collided pair's wiring is graded to "at least one full-path mention per
file", deliberately not to the exact runner list: adding a runner should never redden a
precision case.

### Round 93 (2026-11-07) — the partner's shared call signal is graded at the collision

Round-92 graded the census's basename collision on the harness side; the partner side
carried the same shape with a docstring that overclaimed: uncalled_selftests() said the
check-gate-runners.py collision "is resolved by checkers() returning paths ... each is
matched on its own name". True of the ENUMERATION, false of the SIGNAL: called() keys on
the basename CALL_RE extracts, so one copy's --self-test invocation anywhere in the
runner corpus satisfies called() for BOTH copies. Deleting the docs-auditor copy's
flag-invocation would redden nothing on either gate. Measured: the partner's audited
set is 102, with exactly one collision — the same pair as the census — and each copy's
self-test is flag-invoked by full path today (check.sh for scripts/,
check-auditor-selftests.sh for the docs-auditor copy — its line:
python3 .agents/skills/docs-auditor/scripts/check-gate-runners.py --self-test).

`bfe5d4adb`: the partner gains runner_files() (per-file runner texts — the workflows dir
rglobbed — which runner_text()'s single blob cannot key), collisions_of() (the pure
pair-classifier, same shape as the harness's), and collided_audited() (live over
SCRIPT_RE + declares_selftest in CHECKER_DIRS). Four new cases (8 -> 12): the synthetic
pair found, the collision-free set empty, the audited collision pinned to the census's
pair, and each collided copy's self-test graded to a FULL-PATH flag-invocation — the
precision called() cannot see. The docstring now names the half-truth instead of
asserting resolution. The helpers were inserted after uncalled_selftests(), before
self_test(), so the survey's cands[0] for this checker stays checkers() — measured: the
survey result is unchanged.

Kill directions: a collision-blind classifier is CAUGHT (the synthetic-pair case); a
corpus-blind precision lie is CAUGHT (the full-path case over an empty runner_files()
reads False and reddens); control 12/12 green. Both gates green: harness 98 cases exit
0, partner 12 cases; full survey 109 checker(s), 0 SURVIVED, 109 killed,
0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the full-path form is the literal `rel + " --self-test"` substring in
comment-stripped runner text — an invocation with the path quoted differently (cd into
the dir plus a bare basename) would rot the claim even though the checker still runs;
that form would need a chdir-aware parser, not attempted here. The partner pins the
same pair the harness pins, but the two gates do not cross-grade each other's collision
sets — agreement today is by both pinning the same shape, not by a mirror case.

### Round 94 (2026-11-07) — the OK line's case count is derived, not a literal

The r93 card named the collision-set mirror as the next candidate, but measuring it
first showed the mirror adds no new enforcement: each gate's pin already grades its own
live set, and the sets' corpora (census 109, audited 102) differ by design, so equality
would overclaim and containment is implied by the hard gate. Meanwhile the OTHER named
limit (cd-then-bare invocation) measured clean — check-auditor-selftests.sh cds only to
the root and invokes every auditor checker by full relative path. What the measuring
UNCOVERED instead was bigger: the case counts in both gates' OK lines are
hand-maintained literals, and they had drifted. This gate's self-test printed
"SELF-TEST OK (98 cases" while its source holds 92 want() call sites; the partner
printed 12 while holding 11; and the alliance fixture (the round-76 green-drop case)
still quoted the partner's 8-case line from before rounds 91-93 grew it. A count no
case reads is a lie with tenure — the exact disease the census exists to catch, found
in the gates' own OK lines.

`62e690b63`: both gates now DERIVE the count — want_inventory() counts line-start want(
call sites on comment-stripped source (every call site opens its own line in both
gates; prose is immune), and the OK print reads its own file. The harness adds
ok_line_count() and six cases: the parser's two directions, the round-76 fixture tied
to the partner's live inventory (a partner case added without the harness noticing now
impossible), the partner's LIVE OK count graded against its inventory, and both OK
prints pinned to their derivation (a revert to a literal reddens). The printed 98 —
which was the lie — becomes true by construction: 92 original sites plus six new cases.

Two draft-catches before green, both worth recording. First, the print-pin cases'
filter matched the cases' OWN source lines (they contain the strings "SELF-TEST OK" and
"print(" literally) — [0, 0, 1] instead of [1]; fixed with a startswith("print(")
filter. Second, the first want_inventory used a regex-all counter whose own DOCSTRING
mentioned want() — a prose-mention inflation; replaced with line-start counting, which
also matches the historical numbers exactly (92/11 before the new cases).

Kill directions (disk-edit probes, byte-exact restore verified): reverting the harness
print to a literal is CAUGHT (the derivation pin); reverting the partner print to its
old 12-literal is CAUGHT (the live OK count reads 12 against inventory 11); control
green 98/98 and 11/11. Both gates green; full survey 109 checker(s), 0 SURVIVED,
109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED, exit 0.

Honest limits: the printed number means CALL SITES — three sites in this gate's
parse-refused block fire once per parsed suffix, so runtime assertions exceed sites;
the number is "cases" in the census's sense, now defined rather than remembered. A
want() helper invoked outside self_test would still inflate the static count — none
exists, and the line-start shape makes one visible in review.

### Round 95 (2026-11-07) — a quoted flag in a comment declares nothing

The r94 card's second candidate — audit the partner's declares_selftest() for flag
forms the regex misses — measured into a semantics gap instead. Both gates' declaration
predicates are the SAME quoted-flag regex (["']--self-test["']) run over RAW text, so a
quoted flag inside a COMMENT declared a self-test on both sides: the r84 alignment
established that comments cannot wire, load, or invoke, and declare is the fourth verb.
The consequence on the harness side: a checker whose only flag mention is prose (a
"# add a --self-test mode someday" line with quoted flag) enters the census, the survey
runs its nonexistent self-test, and the checker's mutations all SURVIVE — loud, but a
liar's verdict rather than a named one. On the partner side: an audited checker that
declared only in prose would be hard-gated as uncalled — red pointing at the runner
when the true defect is the false declaration. Measured before landing: no real file's
quoted flag is comment-only (raw and comment-stripped verdicts agree for every file in
the three audit dirs), so tightening is verdict-neutral on the live tree.

`6ba9a3ae5`: the harness gains declares_flag() — the quoted-flag regex over
_drop_comment_lines() — and all seven raw search sites now route through it
(census_files' filter, flag_carriers, census-enumeration's two existence checks, the
carrier walk, the unflagged accounts' has-flag assert, the excluded three's no-flag
assert). The partner gains declares_in() (the same shape over
strip_full_line_comments()) and declares_selftest() routes through it. Five new cases
(101 harness, 13 partner): comment-only does not declare, a live quoted line declares,
and — the live direction — no flag carrier's flag lives only in a comment, graded per
carrier across the whole walk.

Kill directions: reverting declares_flag to the raw search is CAUGHT (the comment-only
pure case); a blind lie is CAUGHT (the census is not empty — the predicate is
load-bearing in both directions); reverting the partner's declares_in to raw is CAUGHT;
both controls green. Both gates green (101 and 13, derived counts); full survey 109
checker(s), 0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION,
0 PATH ALREADY RED, exit 0.

Honest limits: the declare predicate is LINE-based comment stripping — a trailing
comment on a live line that quotes the flag still counts as declaring (same line-based
limit as every r84 predicate, re-measured harmless at r83). The partner's
declares_selftest still returns False on an unreadable file — an OSError is a silent
not-declared rather than a named problem; the harness's carrier walk has the same shape,
and both are pre-existing, unchanged here.

### Round 96 (2026-11-07) — pure command resolution and handled interpreter fault

The r95 card's audit identified that `run_self_test_out()` dispatched interpreters inline,
and an unresolvable or missing interpreter would raise an unhandled `FileNotFoundError`
crashing the sweep rather than returning a structured test verdict. Furthermore, `.sh`
checkers require Git's bash by full path (`GIT_BASH`) on Windows to avoid routing to
WSL, which exits 127 and could falsely appear as every `.sh` mutation being caught.

`c434775c9`: factored command creation into `self_test_command(path: Path) -> list[str]`,
making command dispatch a pure function graded independently in `self_test()`.
`run_self_test_out()` now handles `FileNotFoundError` explicitly, returning
`(None, "self-test could not run: interpreter " + cmd[0] + " not found")`. Added three
graded assertions to `self_test()`: verifying that `GIT_BASH` exists on disk, that `node`
resolves on `PATH`, and that `self_test_command` accurately maps `.sh`, `.mjs`, and `.py`
suffixes to their respective runners (bringing case count to 104).

Kill directions: `GIT_BASH` pointing nowhere is CAUGHT; `node` unresolvable on PATH is
CAUGHT; dispatch mapped to a non-existent runner yields a handled failure cause containing
`"not found"` rather than crashing; control green (104 cases, exit 0).

### Register correction (2026-11-07) — the round-96 entry was recorded twice

The same landed change was registered twice — once by the session whose pathspec commit
swept the in-flight edit (`c434775c9`, note `3a35a4f58`), once by the session that
wrote it, whose own commit then found nothing to commit (§7.3's "your work may already
be in someone else's commit", lived exactly as written; the second note also carried a
wrong hash). The duplicate above was removed; the earlier entry stands. Unique measured
detail kept here so the register loses nothing: 16 of the 109 censused checkers are
.mjs running through bare "node" off PATH and 9 are .sh through the hardcoded Git bash
path; the sweep runs UNCONDITIONALLY (the self-test is a separate invocation), so the
FileNotFoundError catch inside run_self_test_out — not the self-test cases — is what
names the sweep's missing-interpreter verdict, which lands as PATH ALREADY RED with the
cause carried and exit 1 by contract. Honest limits: "red before any mutation" is not
literally true for a missing interpreter, but the row's contract (unmeasured, exit 1,
cause named) is preserved; interpreters are graded for resolution, not version.

### Round 97 (2026-11-07) — the survey's exit contract is graded, not remembered

The r96 card's candidates — survey_exit's unmeasured contract, the junction
writethrough guard — measured TRUE and then took a turn this register should record
honestly. Two sessions worked the same seam in the same hour: this session's recon
grepped self_test with a line limit and a single-line pattern, found no cases for
survey_exit, junction_writethrough or survey_slice, and landed six cases — while the
other session's cases for the SAME three functions were landing concurrently
(their writethrough row vocabulary is wider: staged additions, deletions,
prior-dirt, empty-after; their exits are per-verdict; their slice cases cover
mid-census order). The docstring's promise ("graded in self_test with synthetic
lists") was TRUE by the time this session's cases landed; the recon that called it a
lie was truncated — the exact truncated-hit-list trap the AGENTS.md dead-screen rule
names, this time in a grep. A claim of grading with no grading was found; it turned
out the measurement was the lie, not the claim.

`0c4e07391`: one commit carries BOTH sessions' case sets, swept consciously and
vouched: the union's self-test is green (110 cases — 104 pre-existing, six from this
session, the rest the other session's), the sets are same-purpose and complementary,
and the shared-tree alternative was leaving the file dirty for a third lane to sweep
silently (the r96 disease, applied forward instead of discovered after). What the
union now grades: only an all-killed, clean-tree survey exits 0 and every unmeasured
verdict (SURVIVED, PATH ALREADY RED, RELOCATION-SENSITIVE, NO MUTATABLE FUNCTION)
fails it; a write-through fails it even with every row killed; the writethrough guard
reports only NEW tracked lines ('??' scratch is benign, prior dirt is not re-reported,
deletions and staged additions are reported); consecutive --limit/--skip chunks
partition the census exactly, in order, without overlap or gap, and no limit slices
to the tail.

Kill directions: survey_exit lying green on unmeasured rows is CAUGHT (the r51
disease, now impossible to reintroduce silently); the writethrough guard sleeping is
CAUGHT; a slice that ignores the limit is CAUGHT (chunk overlap reds the partition
case); control green. Both gates green (110 and 13); full survey 109 checker(s),
0 SURVIVED, 109 killed, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION,
0 PATH ALREADY RED, exit 0.

Honest limits: the exit-contract cases grade the CONTRACT, not the sweep's row
population — a sweep that enumerated nothing still exits 0, guarded only by the
census-not-empty case one layer up. Redundant grading now exists by design (two
independent case sets for one contract); neither set is a lie, and the redundancy is
recorded here so a future dedup does not read it as drift.

### Register correction (2026-11-07) — the round-97 entry's cross-lane narrative is false

Measured against history, the round-97 entry above is wrong about WHO and WHEN. The
survey-contract cases ("a survivor fails the exit", "a new modification is reported",
the slice partition) are not another session's concurrent work: `git log -S` traces
them to `f22334142` (survey exit over unmeasured rows), `87a1c7947` (survey fails on
tracked dirt left by staged runs — where junction_writethrough itself landed), and
`b015c9d3b` (validated, self-describing survey slices) — older rounds' landings that
were part of the standing case count all along (98 at round 94, 101 at round 95). No
second session worked this seam this hour; the sweep suspicion was pattern-matching on
the r96 incident.

The actual defect this session contributed: a recon grep that was line-limited
(`i < 1430`) and single-line declared the contract ungraded, and the six cases in
`0c4e07391` are REDUNDANT coverage of an already-graded contract — every one a true
statement, none new enforcement (their shapes overlap the standing cases almost
entirely; the exact-order zip partition and the tail slice are the only additions not
already present). The docstring's "graded in self_test with synthetic lists" was true
when this session called it a lie. The lesson is the register's own recurring one,
third instance now: a truncated hit list reads as absence — measure history
(`git log -S`, `git show <rev>:<path>`) before declaring a seam ungraded, and never
trust a single-line pattern against multi-line calls.

### Round 98 (2026-11-07) — the python mutator and the staging tree are graded

The round-97 correction's lesson, applied as a census instead of another grep: for
every top-level def in both gates, is the name referenced anywhere in its own
self_test body? Measured 2026-11-07, the harness had 47 top-level defs and 9 with no
reference; the partner had 13 and 3. Each candidate was then VERIFIED rather than
assumed (the round-97 defect, not repeated): the partner's three (checkers,
declares_selftest, runner_text) are all transitively exercised by the
collided_audited and audited-set cases -- not seams. The harness's .sh/.mjs mutator
(text_functions, blank_text_body, braces_span, _strip_js) is likewise transitively
graded. Two REAL seams remained, both with wide blast radius and zero direct grading:

- `candidate_functions` + `blank_body` decide WHICH top-level python function 84 of
  the 109 censused checkers lose. The picker's rules (blankable = top-level def,
  not SKIP_DEFS, not __-prefixed, body of at least TWO STATEMENTS -- len(node.body),
  not two lines) and the blanker's output (the span replaced by one `return None
  # MUTATION: detector gutted` stub that still parses) were ungraded. A regression
  that picked nested or one-statement functions, or emitted an unparseable stub,
  would silently shift what every "killed" verdict has meant since round 51.
- `build_temp_root` + `_overlay` + `_link_or_copy` decide whether the survey's
  300+ staged runs per survey can write through to the shared checkout. The
  writethrough GUARD has been graded since 87a1c7947; the STAGING itself was not:
  no case proved gate roots land as real copies, that a staged write stays staged
  (canary written to the staged scripts/ root and shown absent from the real one),
  that .git and .env never enter the tree, or that the tree is cleaned up.

`5ef50690d`: six cases, +42 lines, all pure or tempfile-scoped. Kill directions:
a picker that accepts one-line bodies is CAUGHT; a blanker that returns the source
unchanged is CAUGHT; an _overlay that stops copying the gate roots is CAUGHT (the
staged-write case reds before any real-tree write); control green. Both gates green
(116 and 13, derived); full survey 109 checker(s), 0 SURVIVED, 109 killed, 0/0/0,
exit 0.

Honest limits: git_status_porcelain remains ungraded -- a subprocess wrapper whose
grading would be a re-execution of git status, covered today only by the writethrough
guard's cases consuming its shape. The staging case asserts sibling READS reach the
real bytes; it deliberately does not write through a junction to prove the write
lands in the real tree -- that direction is what the guard's canary history already
measured, and a probe that writes to the shared checkout to prove writing to the
shared checkout is possible is a hazard the case does not need.

### Round 99 (2026-11-07) — tree readability and unreadable fallback graded

Round-98 retired the mutator and staging seams; the remaining unexercised code in the
alliance was the partner gate's I/O error fallback (`declares_selftest()` catching
`OSError` and returning `False`), plus the risk that missing audit directories or
unreadable checkers would silently shrink the audited set with no named failure.

`404cece4f`: five new cases (+23 lines):
- In `scripts/sabotage-selftests.py`: graded that every directory in `CENSUS_DIRS`
  exists on disk (preventing silent shrinkage of the sweep's census).
- In `scripts/verify-selftests-wired.py`: graded that every directory in `CHECKER_DIRS`
  exists, that every runner script in `RUNNERS` exists, that every audited checker in
  the tree is readable by name (`readable(rel)` returning `True`), and that an
  unreadable checker explicitly returns `False` via the `OSError` fallback in
  `declares_selftest()`.

Kill directions: a vanished census directory is CAUGHT; an unreadable checker
simulated as `True` is CAUGHT; a missing checker dir or missing runner is CAUGHT;
controls green. Both gates green (117 harness, 17 partner); full survey clean.


### Register annotation (2026-11-07) — the round-99 cases were this session's measurements, landed by a concurrent lane

The round-99 note above is accurate; this annotation records the sweep and one
nuance it omits. The five cases in `404cece4f` were written, verified (117 harness /
17 partner, both derived), kill-probed (an unreadable checker simulated as declaring:
CAUGHT by the fallback case; a vanished census dir: CAUGHT), and survey-proven
(109/0/109/0/0/0, exit 0) by the session that annotates here — and were committed by
a concurrent lane's pathspec commit sweeping the in-flight edits, the round-96
precedent: verify with `git show --stat` before concluding anything was lost, then
record the sweep instead of re-committing.

The nuance: the note's "a vanished census directory is CAUGHT" kill direction reds
through the round-85 census-completeness case, which names the MISSING SCRIPTS; the
round-99 case names the missing DIRECTORY instead — belt over braces, both worth
keeping, but the harness's silent-scope-shrink protection predates this round. The
partner had no such guard: its collided-audited case partially guarded one directory
(the one holding the collision member), while the website dir, the runners' existence,
and checker readability had none until these cases.

### Round 100 (2026-11-07) — the text mutator's string edges and the attic filter

The round-99 card's next candidate — grade the partner's exit contract inside the
harness — turned out to be mostly ALREADY LANDED: r86 grades alliance_grade's fire
directions, r94 grades both gates' OK-line counts against their own want_inventory
derivations, and a partner crash reds through ok_line_count reading None against the
derived count. Declared as a candidate without verification — the round-97 defect,
caught by this round's recon before anything was written. The verified seams instead:

- **An attic asymmetry that was a CODE defect, not just ungraded cases.**
  runner_text() skipped retired workflows under .github/workflows/attic/ (measured
  2026-11-07: eleven .bak files); runner_files() — the round-93 full-path collision
  cases' file source — had NO such filter, so a retired workflow that kept a .y*ml
  suffix would count as a live caller there, the exact false-negative that once made
  verify-flaky-quarantine.py look wired. Latent today (every retired file is .bak,
  which the .y*ml glob never matches), real the day one is renamed. Fixed by
  extracting in_attic() (case-insensitive) and sharing it between both walkers.
- **The text mutator's string edges were graded only transitively.** braces_span is
  a RAW brace counter (its docstring says so); the stripper's whole job is feeding it
  brace-free text. Now graded as a pair: a quoted closing brace does not close the
  span early (raw returns 11, stripped 15 — both values pinned so the rawness and the
  stripper's reason are each visible); a hash inside quotes is content, not a comment
  that eats the span; unbalanced spans read None in both directions; regex and
  template contents never leak braces into the counter (the _strip_js disease that
  dropped every candidate in verify-deploy.mjs).
- **run_self_test_out's vanished-SCRIPT branch was ungraded** (r96 graded the
  missing-INTERPRETER branch): a census script that vanishes between enumeration and
  execution reads as rc 2 with a "can't open file" cause — a named row, not a crash.

`b57d90e49`: +5 harness cases (117→122, derived), +1 partner case with the shared
in_attic() fix (17→18, derived). Kill directions: an attic filter that sleeps is
CAUGHT; a string stripper that sleeps is CAUGHT (the quoted brace closes early); a
JS stripper that sleeps is CAUGHT (the regex phantom-quote swallows the function);
a vanished script reading green is CAUGHT; controls green. Full survey 109/0/109/0/0/0,
exit 0.

Honest limits: run_self_test_out's 300-second timeout branch remains graded only
through the pure alliance_grade(None, ...) arithmetic — simulating a real timeout in
a self-test case would cost the timeout itself. The runner_files attic case is
vacuously clean today (no .y*ml under attic/); its value is the guard on the rename
direction, not a current catch.

### Round 101 (2026-11-07) — the survey summary, extracted and graded

The slice contract had a graded half and an assumed half. slice_error() and
survey_slice() were graded (r84/r97): which slices are refused, which checkers a
slice measures. What the OPERATOR is told was not: the summary line was built
inline in main() — two different formats, chosen by whether --limit/--skip was
given — and nothing graded that a chunked run's summary can never read as a full
census. That is the round-66 disease in slice form, and the r97 slice cases grade
the MEASUREMENT while the MESSAGE beside it went unmeasured.

`dd921a8e7` is a behavior-preserving extraction plus grading: survey_summary(rows,
skip, limit, censused) now builds both forms (sliced line names skip, limit and the
census denominator; full line keeps the per-verdict parentheticals), main() prints
it, and the inline duplication is gone. +2 harness cases (122→124, derived): a
chunked summary names the slice and never matches the full-census phrasing; a full
summary keeps the parentheticals and carries no slice marker. Kill directions: a
summary that flattens to bare OK is CAUGHT; one that drops the denominator is
CAUGHT; a chunked run summarized as a full census is CAUGHT; controls green.

Honest limits: the per-row table lines and the STAGED WRITE-THROUGH banner are
still printed directly by main() and ungraded — only the summary line, the one
that answers "did I just measure everything?", moved into a graded function.
The round's first patch run also caught two of its own defects live (an
expectation miscounted from its own fixture rows, and main() still referencing a
local the extraction removed — NameError on every real run); both fixed before
any gate run was trusted, which is the draft-catch doing its job on the harness
itself.

### Round 102 (2026-11-07) — the wiring audit's report, extracted and graded

The partner gate's verdict was live-graded (the harness alliance case runs it every
self-test) but its REPORT was not: the uncalled-audit's output — an honest header
count, one named remedy line per checker — was built inline in main(), same shape as
the round-101 summary. A report that said "3 self-test(s) invoked by no runner" while
naming two, or named only the first of three, would still have exited 1 with a
plausible-looking block: the exit code was graded, the text the operator reads was
not.

`341780025` extracts uncalled_report(live) and wired_ok_line(declared, total),
behavior-preserving (main() prints them; live output byte-identical — "102 of 105"
counted, not typed). +2 partner cases (18→20, derived): the report names each checker
exactly once beside its remedy, the header count matches the names under it, a
phantom third self-test appears nowhere; the clean line's "N of M" derives from the
census arguments. Kill directions: a header count that lies is CAUGHT; a checker
that goes unnamed is CAUGHT; a hardcoded clean line is CAUGHT; control green. Full
survey 109/0/109/0/0/0, exit 0.

Honest limits: main()'s declared/total computation is two inline comprehensions over
checkers()/declares_selftest — the census functions are graded (r95/r99), the
comprehensions themselves are not. The remedy text ("add a step beside its gate in
dev-ci.yml and check.sh") is graded only for presence, not for accuracy against the
current RUNNERS list — if the canonical runners ever move, the remedy must be edited
by hand; a checker-grade for that direction would mean parsing a string for a policy,
which is the kind of audit this campaign has learned to distrust.

### Round 103 (2026-11-07) — the unmeasured banner claimed an exit code it did not control

Verification before writing found a REAL falsehood, not just an ungraded inline
block. The banner main() printed beside unmeasured rows said "exit 1 by contract" —
true in the corner it usually fires in, FALSE when a staged write-through fires too:
survey_exit() returns 2 there, and the banner printed one line above it promised 1.
The old wording was a leftover of the r51-era contract when the exit had one failure
shape; survey_exit has graded both shapes (rows → 1, through → 2) since r97.

`8c3197e50` extracts unmeasured_banner(rows) and corrects the claim to what its own
arithmetic guarantees: "N row(s) unmeasured -- an exit 0 would contradict the table
above it." The count is the SAME arithmetic survey_exit uses (every non-KILLED
verdict), now derived in one named function instead of two inline derivations that
merely happened to agree. Full-run output is unchanged (the banner is empty on a
clean survey; today's run: 109/0/109/0/0/0, exit 0). +1 harness case (124→125,
derived): the banner counts every non-KILLED row, claims no exit code, and is empty
when every row killed. Kill directions: an undercounting banner (survivors only) is
CAUGHT; a silent banner is CAUGHT; the return of the exit-1 claim is CAUGHT; control
green.

Honest limits: the banner and survey_exit still derive their counts separately — the
agreement is graded, not shared code; unifying them would mean survey_exit returning
a richer value than an int, a contract change this round did not want to make. The
per-row table lines remain ungraded (r101's limit, still true).

### Round 104 (2026-11-08) — the write-through banner, the last message in main()

junction_writethrough() has been graded pure since r97, but the block printed beside
its detections was inline in main(): header, one line per offending (status, path),
and the conservative advice ("do not trust the table above until this is explained").
The banner's claim is deliberately conservative and correct — a write-through means
the real tree moved while the survey measured it, so the table cannot be trusted —
but the SHAPE was ungraded: a banner that silently dropped one of two offending
paths, fired on a clean tree, or flipped the advice to "carry on" would have exited
2 with plausible-looking text.

`19379d945` extracts writethrough_banner(through) — behavior-preserving (the ""-first
line join reproduces the original byte stream), main() prints it, and the extraction
completes the message-contract hunt through main(): survey_summary (r101), the wiring
audit's report (r102), unmeasured_banner (r103), and now this. +1 harness case
(125→126, derived): the banner names each offending path exactly once beside the
advice, and prints nothing when clean. Kill directions: a dropped path is CAUGHT; a
banner on a clean tree is CAUGHT; flipped advice is CAUGHT; control green. Full
survey 109/0/109/0/0/0, exit 0.

Honest limits: main() still prints the per-row table lines directly — those stay
ungraded, now the ONLY unprinted-graded seam left in either gate's main(). The
banner's advice is graded for presence, not for its truth against future survey
semantics — if survey_exit ever gains a third failure shape, the wording must be
re-read, not re-derived.

### Round 105 (2026-11-08) — the table row itself, the last ungraded message

The per-row table line was the densest operator surface left ungraded: one format
string printed for every survey row, with the verdict sitting between the function
name and the exit pair. Its contract is ADJACENCY — the BEFORE exit prints before
the AFTER exit — because a row whose columns swapped reads "exit 2 -> 0": the
mutation improving things, the one reading that would hide a live detector. The
cause line's attachment matters the same way: a red row's evidence must stay under
its row, and a green row must grow no phantom cause.

`4fc32d631` extracts row_lines(row) — behavior-preserving, main() iterates it — and
grades the shape (+1 case, 126→127, derived): the row names its checker, the pair
reads "exit 0 -> 2" and never "exit 2 -> 0", a no-cause row's line matches the
format EXACTLY (pinned by string equality, not substring), a red row's cause line
attaches with the indent, and a green row stays one line. Kill directions: a
before/after swap is CAUGHT; a detached cause is CAUGHT; a phantom cause on a green
row is CAUGHT; control green.

The probes themselves taught the round's second lesson: the first draft indexed
row_lines(...)[1] unconditionally, so the detached-cause probe CRASHED the
self-test (IndexError) instead of reddening it — a crash still kills the mutation,
but the case must red cleanly, not die. Hardened with guarded access before any
gate was trusted. Full survey 109/0/109/0/0/0, exit 0.

Honest limits: the %-46s/%-28s/%-12s column widths are graded by the exact-match
element, but a name longer than 46 characters still shifts the row — accepted
(never observed in the census; the widest checker path is shorter). With this, both
gates' main() functions print only graded, named functions: the message-contract
arc (r101-r105) is closed.

### Round 106 (2026-11-08) — the unanchored call's named trade-off, pinned and guarded

CALL_RE is deliberately unanchored (a step that pipes or redirects still calls the
flag), which also lets a line that merely ECHOES the flag count as wiring: a runner
that prints instructions would report a checker wired that nothing invokes. The
trade-off is named in the gate's header (the argv/exports judgement), but nothing
graded it — in either direction. Measured first: 188 flag-mention lines in the live
runners, ZERO print-form (checked twice, with and without the YAML "- run:" prefix),
so the false-positive is latent. `76267bc4b` (+3 partner cases, 20→23, derived):

- The trade-off is PINNED: an echoed flag counts as wiring BY DESIGN, a piped
  invocation still counts, a bash -c invocation still counts. A future refactor that
  anchors CALL_RE trips this case deliberately — the conscious-update rule.
- The latent direction is GUARDED live: wired_only_by_print(name, text) classifies a
  checker's flag-mentions, and a live case requires no declaring checker to be wired
  only by print-form lines — the day a real invocation is replaced by an echo, the
  partner reds with the checker's name.
- The helper's truth table is graded directly: print-form-only → True, a real call
  among hits → False, no hits → False, mixed → False.

The round's lesson is the draft-catch catching a VACUOUS GUARD: the first hits regex
matched the stem but could not cross the ".py" extension, so it found nothing, the
live guard passed with an empty list — and passed GREEN. The live case alone would
never have noticed; the truth-table case (element: print-form-only → True) reddened
immediately. A guard whose failure mode is silence needs a case that asserts its
POSITIVE verdict somewhere, or it is not a guard. Kill directions: print-forms never
matching is CAUGHT (by the truth-table case); everything matching is CAUGHT (by the
live case, naming real checkers); a guard that always passes is CAUGHT; control
green. Full survey 109/0/109/0/0/0, exit 0.

Honest limits: wired_only_by_print's PRINT_FORM covers echo/printf/Write-Host/
Write-Output — a runner language with another print verb would slip the classifier;
the class is a measurement-driven snapshot, not a grammar. And CALL_RE's other
imprecision named at r74 (a trailing comment on a live line counts) remains graded
as accepted behavior, not fixed.

### Round 107 (2026-11-08) — the dispatch's argv shape and its silent fallback

self_test_command's dispatch cases graded only the interpreter ([0]); the argv SHAPE
was ungraded, and so was the FALLBACK branch. Two latent diseases, both named now:

- The flag must stay LAST. "python --self-test a.py" is a usage error for every
  checker at once -- a dispatch refactor that reorders the argv would turn the whole
  survey into 109 simultaneous failures with a cause that names Python's option
  parser, not the refactor. Graded: [1:] == ["<file>", "--self-test"] for all three
  suffixes.
- The FALLBACK is a named trade-off, not an accident: any suffix not .sh/.mjs runs
  under Python. Measured 2026-11-08, the census holds only .py/.mjs/.sh
  (109 = 84 + 16 + 9), so a sixth extension (a .ps1 checker) would run here SILENTLY
  and fail with a Python SyntaxError instead of a verdict that says "no interpreter
  known for this suffix". The fallback is pinned as behavior (a.ps1 -> sys.executable,
  argv shape identical) with the trade-off named in the dispatch's own comment; the
  day a sixth extension enters scope, the pin forces the conscious choice: add the
  branch, or accept the misleading cause -- in writing.

`38f122649` (+1 case, 127->128, derived). Kill directions: the flag moving to the
front is CAUGHT (via the alliance cascade -- the partner run itself breaks, which is
the graded catastrophe in miniature); the flag dropped is CAUGHT directly; the
fallback dispatching to node is CAUGHT; control green. Full survey 109/0/109/0/0/0,
exit 0.

Honest limits: the fallback pin GRADES the silent behavior, it does not FIX the
misleading cause a sixth extension would produce -- a named "unknown suffix" verdict
would be strictly better and is a candidate for the round that needs it (the census
guard would surface the sixth extension first, so the misleading cause is doubly
buffered). And the alliance-cascade probes (A, C) red through the partner's case
rather than the new case alone -- acceptable: the new case narrows the cause, the
cascade proves the blast radius.

### Round 108 (2026-11-08) — the staged mirror is a copy: the safety property, graded

The r98 census of ungraded defs, re-run, named three survivors in the harness
(51 defs): _overlay, _link_or_copy, git_status_porcelain -- the infrastructure
layer everything else stands on. _overlay's contract is the most load-bearing: the
staged mirror must be a COPY (copy2, never os.link), so mutating a checker in the
staged tree cannot reach the tracked checkout. `2c49d863c` (+1 case, 128->129,
derived) grades it with a temp fixture: the mirror carries the tree (sub/b.py
"deep"), the skip-names are skipped (__pycache__ absent from the mirror, still
present in the real fixture), and -- the safety element -- a write into the
mirror's file leaves the real one at "orig". A hard-link overlay would fail that
element: the write leaks through. The docstring names the property outright.

The probes taught the round's lesson three times running (r105 once, r108 three
times): a case must red CLEANLY under a killed helper, and that means EVERY fixture
operation is a potential crash -- not just reads. Probe C (overlay copies nothing)
crashed first on the unguarded MUTATION write, then on the r98 case's canary write
-- an older case failing the same rule. All fixture writes now guarded with
try/OSError/pass; all three probes red the assertion, not the assumption (the
killed helper's damage reads as "<missing>"/"MUTATED" exactly where the expectation
lives). Also fixed: an ASCII-naive sort expectation -- rglob's POSIX relative paths
sort "__pycache__/c.pyc" BEFORE "a.py" (underscore 0x5F < letter 0x61); the
expectation now states the real order. Kill directions: skip-names copied is
CAUGHT, hard-linked mirror is CAUGHT (via the leak into the real fixture), a no-op
overlay is CAUGHT; control green. Full survey 109/0/109/0/0/0, exit 0.

Honest limits: _link_or_copy's junction/copytree fallback remains ungraded (its
success path is exercised live by every survey; faking mklink failure in-process
would grade the mock, not the code) -- named here rather than papered over.
git_status_porcelain is a two-line live wrapper feeding junction_writethrough,
which the r97 cases grade; the porcelain grammar itself is still unpinned.

### Round 109 (2026-11-08) — the porcelain grammar, pinned live

junction_writethrough's arithmetic (line[:2], line[3:]) assumes git's porcelain v1
"XY path" shape, but nothing asserted the LIVE text fits it: a git upgrade or a
--porcelain=v2 slip would silently break the write-through detector's input -- the
parse reds with garbage paths at best, swallows real writes at worst. `04471d06f`
(+1 case, 129->130, derived) pins it: every line of the live git_status_porcelain()
matches ^[MADRCUTX?!B ]{2} \S, an unchanged snapshot pair yields no write-throughs
(non-vacuous at ANY tree state -- the real git output feeds the real parse), and the
empty edge pairs to none.

The case states its own vacuity honestly: element 1 is all() over [] when the
tracked tree is CLEAN -- the r106 vacuous-guard rule, named in the comment rather
than hidden. It runs for real whenever the tree is dirty, which in this checkout is
often; elements 2-3 carry the case on clean days. Kill directions: a v2-shaped
snapshot is CAUGHT by element 1 (the grammar, not the parse, reds); a phantom
write-through is CAUGHT by the r97 case (the pair's positive direction lives there);
a swallowed write-through is CAUGHT by the same r97 case; control green. Full
survey 109/0/109/0/0/0, exit 0.

Honest limits: the rename-arrow imprecision named at r97 stands -- "R  old -> new"
would parse as path "old -> new" (a survey never stages renames, so the live risk
is nil). The grammar's character class is the v1 enumeration from git's docs as
observed (MADRCUTX?!B plus space); a future git adding a letter would red element 1
and force the conscious widening -- that is the case working, not a defect.

### Round 110 (2026-11-08) — the junction property: staged siblings read live bytes

The LAST ungraded harness def (the r98 census now reads 51 defs, zero unnamed):
_link_or_copy junctions every top-level sibling into the staged tree so
__file__-relative reads reach the REAL bytes -- a claim the r98 case graded only as
existence (the mirror is there, its rglob non-empty), never as the junction
property itself. `f687073e6` (+1 case, 130->131, derived) grades the live
property on a temp fixture: a file written into the real dir AFTER linking must be
readable through the mirror. A junction gives "late"; the copytree fallback gives
"<missing>" and reds -- which is deliberate: the fallback is the named degradation
for non-Windows/denied environments, and if this workstation ever degrades to it,
the self-test must turn red so the operator accepts the weaker guarantee
consciously (the same rule the r109 grammar pin follows). Seed visibility (works
for both branches) is graded alongside so the case reds on a no-op or an empty
shell too.

Measured: mklink /J inside a temp tree, through-read works, TemporaryDirectory
cleanup removes the junction cleanly. One operational note: two gate runs this
round exceeded the default 120s tool deadline (four full self-tests in one call;
each self-test runs the alliance partner live) -- the probe script and the survey
need the 600s budget, as the survey always has. Kill directions: link never
happens is CAUGHT, a copy-instead-of-junction is CAUGHT (the named degradation
trips the pin), an empty shell is CAUGHT; control green. Full survey
109/0/109/0/0/0, exit 0.

Honest limits: the case pins THIS machine's junction behavior; on a machine where
junctions are denied, the self-test is red BY DESIGN until the operator amends the
case -- an intentional tripwire, not a portability defect. The SKIP_NAMES filtering
inside the fallback's copytree remains graded only by _overlay's cases (the
fallback path itself is not exercised -- faking mklink failure would grade the
mock).

### Round 111 (2026-11-08) — the text blanker's body and parse claims

The r98 census missed one path: blank_text_body, the .sh/.mjs sibling mutator that
carries 25 of the 109 censused checkers (16 .mjs + 9 .sh), had cases grading brace
COUNTS only -- never that the body is really gone, never the marker, never a
sibling function surviving, and never the docstring's "the file still parses"
claim with a real interpreter. That last gap is the dangerous one: the docstring
itself warns a non-parsing mutant scores KILLED while proving nothing, and the
brace-count proxy can pass while the file fails to load. `8a9a713f0` (+1 case,
131->132, derived) grades all four on two synthetic sources: the gutted lines are
absent, "MUTATION: detector gutted" is present (blank_body's marker is graded at
r98; NEUTRAL's was not), the second function's body survives, and the mutants are
parsed for real -- bash -n through GIT_BASH (bare bash is WSL here, the standing
hazard) and node --check. Guards on the candidate lists follow the r105 rule: a
killed text_functions sets the mutant text to "UNBLANKED", so every element reds
instead of the fixture crashing on cands[0].

Kill directions: a no-op mutation is CAUGHT (by the existing differs-cases and the
new body-gone elements); a dropped marker is CAUGHT; a syntax-error mutant is
CAUGHT by the new parse elements (and already by the brace counts); control green.
One probe-script correction worth registering: the sabotage wrapper must capture
the ORIGINAL function before patching -- calling s.blank_text_body inside its own
replacement recursed to RecursionError and crashed the case rather than reddening
it (the same red-not-crash rule, on the probe side this time). Full survey
109/0/109/0/0/0, exit 0.

Honest limits: the case runs two real interpreters per self-test (~100ms), a
deliberate cost paid once. bash -n / node --check parse the mutant text, not the
staged-run environment -- a checker whose .mjs relies on import resolution is not
exercised (the survey itself runs it live, so the coverage gap is the mutation
form, not the execution). The r108 overlay ungraded note stands reduced: both
gates' mutation machinery is now graded end to end.

### Round 112 (2026-11-08) — the campaign closes: census zero by measurement

The ungraded-def census was re-run fresh this round: harness 51 top-level defs,
ZERO ungraded in self_test; partner 17 defs, ZERO ungraded. Every mutation path is
graded end to end (blank_body r98, blank_text_body r111, _link_or_copy r110,
_overlay r108, junction_writethrough r97/r109), every survey verdict is graded
(row_lines r105, unmeasured_banner r103, writethrough_banner r104, survey_summary
r101, survey_exit r98, survey_slice r98), the pipeline's slice is graded
(checksh_invokes_self_test/alliance, comment-dropping and live), and the partner's
case count is pinned in the harness (want_inventory(partner_src) graded against
ok_line_count, cases at lines 1898-1912 of the harness).

One correction registered per the standing rule: the round-110 card named
checksh_invokes_self_test's message shape as the next candidate -- re-measurement
shows that seam was already closed (cases grading the comment-drop direction and
the live wiring both existed). A candidate written from memory instead of the
census is the same disease the campaign documents; the census is the source.

Final evidence, all measured this round: harness 132 cases (derived), partner 23
cases (derived), full survey 109 checker(s) / 0 SURVIVED / 109 killed / 0 / 0 / 0,
exit 0, tracked tree clean at 21567bdf0. Twenty-eight rounds (85-112) of measured
incremental grading, every round committed with the harness's own discipline: a
case must red on the assertion, never crash on the assumption; a guard whose
failure mode is silence must carry its positive verdict; a claim must be measured
before it is written down.

Honest limits: the closure claim is def-level and machine-graded, not a proof that
every POSSIBLE seam is graded -- inline logic in main() (the before/after
snapshot pair) is graded through its live wiring and the components' cases, not as
a unit. A future checker added to the tree re-enters the census automatically; the
machinery that grades it is now itself graded. The campaign this goal spawned is
complete; the tree keeps its gates either way.

### Round 113 (2026-11-08) — check.sh beyond the alliance: two bridge lints, one dead scanner

With the campaign closed at r112, the sweep widened to the repo's own gate suite and
`scripts/check.sh` was re-run from the top. Steps 04-10 pass after two kasirmu-bridge
fixes: `b010c8b0a` clears three clippy lints in data/helpers.rs (the nested if at the
export-date-window guard became a let-chain, and two `map_or(true, …)` became
`is_none_or(…)`), `8e8c98814` clears the rustdoc `private_intra_doc_links` warning by
de-linking the module-private `export_date_window` in the module doc.

Step 11 (scoped authorization, H-1b) then failed with an awk SYNTAX ERROR, not a
finding: `awk: cmd. line:1: crates/kasirmu-bridge/src/analytics.rs` -- the gate's own
subject file parsed as the awk PROGRAM. Archaeology: `d3dc89c38` ("extract
run_classifier so the self-test drives the single awk invocation site") rewrote the
invocation as `awk -v PERM -v STORE -v LISTED "$@" "$AWK_PROG"` -- program AFTER the
args -- while the live scan passes `(find ...)` through `"$@"`, so the first find()
result became the program and every live run since has died before scanning anything.
The self-test stayed green for weeks because all seven of its cases drive stdin and
never a file argument: the wrapper-order seam was invisible to the very cases the
extraction added. `41ed8ff3e` puts the program first, converts the three call sites to
the POSIX file-position assignment form (`SRC="..."`), and adds an eighth case that
drives a FILE through the argument position -- the only path that can catch this class.
Probe, measured: with the broken order restored, all 8 cases red; under the same
breakage the pre-fix seven stdin cases were green, which is exactly how it shipped.
The scanner is alive again: --strict reports 379 scanned, 36 explained, UNREASONED: 0,
exit 0, and check.sh step 11 passes.

Honest limit, environmental and machine-level, NOT a repo defect: check.sh steps beyond
11 (the nextest workspace runs) cannot complete on this checkout right now -- rust-lld
fails with "could not open 'kernel32.lib'" and sibling SDK libs. Measured this round:
the MSVC toolset (14.44.35207, msvcrt.lib present) and the Windows SDK (10.0.26100.0,
kernel32.lib present) are intact on disk, but `vswhere -all` reports NO instances --
the VS BuildTools instance registration is broken; 333 linked .exe files under
target/debug/deps (newest 2026-11-07) prove linking worked the day before, so the
registration was lost between then and now. A VS-Installer repair is a machine-level
operation on a shared machine and was not attempted. The bridge fixes are verified by
`cargo clippy -p kasirmu-bridge --all-targets -- -D warnings` (exit 0, link-free);
crate tests additionally need the linker environment repaired. The bypass was then proven: the full kasirmu-bridge suite ran under that env -- 1566 tests, 1566 passed, 0 skipped -- so the r113 bridge fixes are verified at runtime, not only by clippy.

### Round 114 (2026-11-08) — the workspace suite, sliced past the broken linker registration

The manual vcvars-equivalent environment (LIB/INCLUDE/PATH aimed at the intact toolset
14.44.35207 + SDK 10.0.26100.0) proved the VS *registration* is the only breakage, and
made the r113-blocked nextest workspace runs possible again — one crate group at a time.
The full workspace cannot fit one 545-second execution window (compile+run), so it was
sliced; every slice ran to completion under the `quick` profile. Receipts, all green:
kasirmu-bridge 1566/1566 (r113, same env); slice A (crypto, logging, qris-core, lan,
lua, plugin, security, notification, media, test-support, platform-kernel/core/
instance-guard/startup, cli) 1670/1670; slice B (kasirmu-core + the 12 modules-*)
4625/4625; slice C1 (hal, payment, reporting) 815/815; slice C2' (platform-sync,
kasirmu-cloud, kasirmu-local-api, default features) 945/945 after one fix; slice E
(kasirmu-api, default features) 374/374; slice F (foundation, kasirmu-app,
kasirmu-mobile) 1569/1569 after one fix. Total 11,564 tests run.

Slice A's single timeout was NOT a product hang: `eviction_matches_the_old_full_scan_
for_the_same_insertion_sequence` measured 33.3s under the default profile —
slow-but-correct, over only the quick profile's 30s cap. The waste was test
machinery: the differential driver asserted `eviction_order().await.first()` after
every one of thousands of pushes, materializing up to MAX_OFFLINE_BUFFER_TOTAL (8192)
String-labeled entries each time — on the order of 40M throwaway allocations.
`5915f8562` adds `eviction_head()` (O(1) front read) for the per-push assertion;
the two single-shot sites keep exercising the full-order accessor. Re-measured 26.9s,
quick PASS; slice A re-run 1670/1670.

Slice C2' surfaced two REAL reds, both wall-clock time bombs in the SQLite prune
fixtures of apps/cloud-server: `created_at = '2026-08-09T00:00:00Z'` was authored as
"recent" and crossed the 90-day retention horizon on 2026-08-10 — the prune then began
deleting the very row each test asserts must survive, and the counter test recorded 3
deletions where 2 were expected (measured 2026-11-08, horizon = 2026-08-10). A green
codebase reddened by wall-clock time. `043d2a927` gives both fixtures a relative
stamp (Utc::now() - 30 days), mirroring the PG prune tests in the same file, which
already computed recency dynamically. The sent_reports PG test's '2026-08-01/02'
literals were checked and are NOT bombs: survival there is keyed on `sent_at`
(dynamic); period is a label. C2' re-run 945/945, 77 skipped (pg-gated ignores).

Slice F surfaced gate-census drift in the Tauri clients: 5 of 70 desktop rows and 2 of
62 tablet rows disagreed with source, and every one traced to a deliberate, named
commit whose author did not refresh the pin: `428694f9c` gated the browser image
viewer with PRODUCTS_READ (0→1); `160734e90` added ar/ap aging-export gate calls to
payables (4→5) and receivables (7→8); `b15cf5fd7` retired the gated duplicate
pending_sync_count_scoped (desktop 12→11, tablet 9→8); `636935f4f` retired two
uncalled pos commands (22→20). Before touching the pin, the exact counts were
re-measured by replicating the census engine (comment-stripped, wrapper-definitions
excluded, both gate vocabularies, test blocks stripped) — all six agreed with the
test's own numbers. `bcec1727d` updates the six rows with per-row comments naming
the source commits, per the pin's own rule that the full set is the review signal.
Slice F re-run 1569/1569.

Honest limits, environmental and machine-level, NOT repo defects: PG-gated integration
tests (pg-tests) are not exercised here — Docker daemon down (npipe docker_engine not
found), OZ_TEST_PG_URL unreachable; slices C2'/E ran on default features where those
tests compile out (77 ignored in C2'; the feature-on build fails loud by its own
contract, measured in the r113 span). The kasirmu-api --all-features build with
pg-tests exceeds the execution window. The VS BuildTools registration itself remains
broken; every run above went through the manual env. UI lanes (vitest) were not
touched this session.

### Round 115 (2026-11-08) — the UI unit lane: four real reds, all one gift-card family

The vitest lane was the one test surface untouched all session (r113 check.sh 04-11,
r114 the sliced Rust workspace). First full run: 4 failing files out of 832 — and all
four failures trace to the SAME landing: the gift-card tender method was added to
PaymentModal without updating the screen's own integrity pins or its CSS contract.

The four, each verified before touching anything: (1) the screenExtraction CSS walker
found \`payment-method-label--gift_card\` used at PaymentModal.tsx:2680 with NO rule —
every sibling method carries an order declaration, so the unstyled button sorted to
order 0, i.e. visually FIRST in the 2-column grid, ahead of Cash; fixed in
\`fc8aae9cc\` with order 5 (DOM-faithful slot between the quick-pay methods and
Other) and the layout comment updated to four rows. (2) the toast-localization guard
flagged PaymentModal.tsx:2906 forwarding GiftCardPayment's onError string raw — the
component ALREADY localizes at source (l10n.getString / l10nErrorMessage, backend
cause logged there), but the string-shape contract made the modal look like a raw
interpolation; \`54727e48d\` changes the prop to deliver the pre-classified envelope
{ message } — the exact shape the guard's own doc exempts ("arrived
already-classified") — and the modal forwards classified.message; GiftCardPayment's
own test asserts the envelope. (3) the featureCommentPaths cross-file citation at
LoyaltyTenderPanel.tsx:48 pointed at PaymentModal.tsx:2847, which the gift-card
growth had turned into a blank line; the real caller moved twice during this fix (my
own toast edit shifted it +3), settled at :2937, also rewording the stale prose
"PaymentModalLoyalty's L14" (the file no longer exists; the characterization test
PaymentModalLoyalty.test.tsx and its child() helper are what mount the panel). (4)
the mock-factory surface test showed setSetting leaving the REACHABLE map — no
production caller remains (every call site migrated to setSettingScoped/
setSettingsScoped); the name STAYS on the KNOWN_GAPS list (the module still exports
it, the factory still does not mock it) and left only the reachable map, with a note
recording the distinction; committed as \`73c863d2e\`.

Method note worth keeping: the mock-surface file asserts TWO different things with
two different maps — KNOWN_GAPS is the factory's coverage gap list (module exports
the factory lacks) while REACHABLE records which gap names production code actually
calls. My first edit inverted them (removed setSetting from the coverage list the
measured-gap assertion :398 still required) and the failing diff corrected me within
one run. Lesson repeated from the file's own header: read both assertions before
editing either map.

Verification: the five touched test files 375/375; then the FULL vitest suite — 828
files, 13,130 passed, 3 skipped, 3 todo (176.8s) — plus \`npm run typecheck\` and
\`npm run lint\` clean; bundle-parity hook green on every commit.

Honest limits: the toast commit (54727e48d) spans THREE paths (component, modal,
component test) — the AGENTS.md one-line form documents "one path/two"; the three
files are one atomic change and a 2-path split would have left a non-compiling
middle commit, so the explicit-pathspec rule was stretched deliberately and is
recorded here. The E2E / Playwright lane and check:all's full chain were not run —
unit, lint and typecheck only; Docker is down so an E2E run would fail on its
backend precondition. Line numbers inside the register and the loyalty comment WILL
drift again; the pins exist to force the re-check, and the drift this round was
partly self-inflicted (edit order), which the comment's own warning anticipates.

**Addendum (same round, second task): the linker bypass became a gate.** The r114
manual MSVC environment lived only in untracked scratch (.agents/nextest-run.sh);
this session generalizes it into scripts/check.sh itself (5e5702aad, +41 lines right
after the cd): when vswhere returns no instance but the toolset and SDK exist on
disk, the gate derives LIB/INCLUDE/PATH from the newest toolset and newest SDK the
way vcvars would, and says so on stderr. On a healthy machine the block is inert
(rustc resolves the toolset itself; vswhere returning an instance short-circuits
it), and on a machine with no VS at all the derivation finds nothing, so the steps
fail exactly as before. Proven end-to-end on this machine: the block sourced from
check.sh exported env byte-identical to the known-good scratch and linked a
throwaway crate to "link-ok" — the exact capability r113 found missing. One real
bug caught by the proof: the first cut globbed edition/*/VC (one level), which
misses the edition/instance layout (2022/BuildTools) and silently derived nothing —
the probe exposed it before any commit. verify-shell-syntax (63 entry points) and
verify-runner-commands (496 references) green after the edit. Honest limits: a full
"test workspace (nextest)" step through the gate is still not run here (window
size), but its precondition — link.exe resolvable — is now proven, and the r114
slices passed under the identical env values.

### Round 116 (2026-11-08) — the roster gate caught its own prey: one unclaimed self-test

verify-gate-completeness.py — the round-150 checker whose entire purpose is "every
step in check.sh is claimed by a gates.json row" — was run LIVE for the first time
this session and was RED at HEAD: \`website assets self-test\` (the
scripts/verify-website-assets.py self-test step, added with the website-assets gate)
had no roster row, invisible to verify-ci-docs-drift.py exactly as the tool's doc
warns. Fixed in 5b59817e0 by claiming it under the website-assets gate, following
the sibling pattern (website seo self-test is claimed the same way). One direction
mattered before editing: check-gate-runners.py's SH_STEP_RE is unanchored
(\`step "([^"]+)"\`) while the completeness gate's is column-0 — they DISAGREE by the
34 indented step() calls inside check.sh's if/else branches (nextest-vs-cargo legs,
npm ci installs). gates.json's own note (round 149) says those are DELIBERATELY
unrostered — install and test-runner invocations are not gates, and a blanket rule
would fire on 13 correct entries and get muted — so the column-0 anchor is recorded
policy, not an oversight, and the regex was left alone. 29721049a dates and refreshes
the two undated count claims the census exposed: check.sh's CHECK_FROM comment said
"the matrix has 120 steps" (real column-0 count: 188) and
verify-gate-completeness.py's header said "today — 120 of 120" (now
"re-measured 2026-11-08: 188 of 188", explicitly stamped as a measurement rather
than a constant). gates.json:616's "118 of 118" was left alone: it is a dated
historical note ("Added 2026-10-05 (round 150)") describing that round's start
state, not a live claim.

Verification: verify-gate-completeness OK (188 of 188), its self-test OK (26
cases), check-gate-runners "every declared runner resolves" (222 steps seen from
that side), verify-ci-docs-drift 0 items. Honest limits: the runner-side count (222)
and the completeness-side count (188) still differ by the 34 indented legs BY
DESIGN — anyone reading both outputs must know the roster policy note at
gates.json's gate-completeness entry; the numbers are consistent under that policy.
The website-assets self-test itself was not RUN this round (claiming it in the
roster makes it visible to drift analysis; running it is the runner's job and it is
scheduled inside the full matrix).

### Round 117 (2026-11-08) — every static gate live: the census finds one real ratchet red

The r116 lesson (a checker red at HEAD that nobody had run live) was generalized:
ALL 44 verify-*.py checkers were executed in one batch, live, on this checkout.
Result: 41 green, 2 red for real reasons, 1 spurious.

REAL: (1) verify-core-size.py — kasirmu-core measured 40809 against the 40805
ceiling, split db 27670 (+0, at its ceiling exactly) + non-db 13139 (+4). Attributed
with numstat against the baseline-setting commit 6035d629: ONE contributing file,
migrations.rs +7 raw — the registry entry for 20261107_payments_gift_card_method.sql
(1778d92f2, the payments.method CHECK widening that unblocked the gift-card tender);
3 of the 7 are masked comments, netting the measured +4, and those 4 are the
irreducible Migration { id: sql: }, registry pattern. ba3a6df7f raises both the
whole-crate ceiling (40805->40809) and non_db_ceiling (13135->13139) with the full
attribution appended to the baseline's history, including a structural note for
ADR-67: every NEW migration costs exactly +4 on the non-db budget by construction,
so a future drift signal should be read net of the migration count. (2)
verify-shell-syntax.py --self-test — the git-vs-no-git scope differential failed:
git sees 63 shell files, the fallback walk sees 64. The 64th was MY OWN r114 scratch
(.agents/nextest-run.sh, untracked and NOT gitignored — .agents is only partly
ignored). The fallback cannot consult gitignore by design ("safety net, not a second
scope"), so the differential screamed exactly as built; the scratch was redundant
after 5e5702aad (check.sh derives the MSVC env itself) and was removed — no code
change, differential restored to 63=63, self-test green, and the 100-checker
selftest-sweep back to OK.

SPURIOUS/ENVIRONMENTAL: verify-commit-subjects.py requires --range (its step
invocation passes origin/main..HEAD; bare invocation is usage rc=1 — with the range
it is green); verify-coverage-floors.py needs the cargo llvm-cov report and
verify-pg-tests-ran.py needs the nextest junit receipt — both build-heavy,
environmentally out of window here (Docker down; the r114 slices covered the tests
themselves).

Honest limits: the llvm-cov and junit receipts remain unverified this session; the
batch proves the static-gate family (41 of 44 green at HEAD after this round's two
fixes, the other two receipt-blocked) but not the compile/test/docker legs.

**Addendum (round 118): the non-python legs, measured live.** The r117 batch covered
the verify-*.py family only; the remaining cheap legs were run this round and are
all green at HEAD, so the census's coverage claim is now complete for every lane
that fits the window: scripts/__tests__ via node --test — 124/124 passed, 0 failed
(4.3s, 21 suites); the go lane from apps/license-server — go vet ./... clean and
go test -short ok in 199s; cargo fmt --all -- --check — no diff. Environmental note
recorded for the next session that scripts go commands from a stripped
non-interactive env: go requires GOPATH/GOMODCACHE/GOCACHE explicitly when
LOCALAPPDATA is absent from the environment; a normal user shell (which check.sh
assumes and gets) inherits them from the Windows user profile and needs nothing.
Remaining unverified this session, unchanged: llvm-cov coverage report, nextest
junit receipt, docker/e2e legs.

### Round 118 (2026-11-08) — the non-python legs, live: 124/124 script tests, green go lane

A verification round with no code change and no defect found — recorded because the
r117 census's coverage claim was honest but partial, and the missing legs are now
measured: scripts/__tests__ under node --test is 124/124 passed across 21 suites
(4.3s, 0 failed); the go lane (apps/license-server) is clean — go vet ./... exit 0
and go test -short ok in 199s; cargo fmt --all -- --check produces no diff. The
round's one environmental finding, recorded so the next scripted session does not
burn a roundtrip on it: go commands fail with "GOMODCACHE/GOCACHE not defined" when
the environment is stripped (LOCALAPPDATA absent) — export GOPATH/GOMODCACHE/
GOCACHE explicitly, or note that check.sh's own step runs from a user shell where
the Windows profile supplies them and needs nothing. Committed: 082f348f8 (the
addendum above). Honest limits: unchanged — llvm-cov report, nextest junit receipt,
and all docker-dependent legs remain unverified this session; this round changed no
production file, so its value is the census completion, not a repair.

### Round 119 (2026-11-08) — the differential that fired on my own scratch, hardened

The r117 false red (this session's .agents/nextest-run.sh tripping
verify-shell-syntax.py's git-vs-no-git scope differential) was traced to design, not
to a one-off: the checker's own comment (:330-331) calls an untracked-probe
divergence "a reason that is not a scope bug" and dodges it for target/ by probe
placement — but .agents/ scratch is untracked and only PARTLY gitignored, so
placement cannot dodge it. Measured before editing: .agents holds 144 TRACKED files
(3 of them .sh), so the VENDORED-name fix that worked for scratch/ was WRONG here —
it would make the no-git fallback skip real files on a git-less checkout, the exact
degradation the VENDORED comment forbids. The fix lands in the differential itself:
file SETS instead of counts; MISSING (fallback skips a tracked file) stays a hard
failure; EXTRA (fallback lists a file the git path does not) is untracked debris BY
CONSTRUCTION of the git path (it is "every tracked shell file") and becomes a printed
note, keeping visibility, dropping the false red. A new case pins the r117 event:
an untracked .sh planted under .agents/ must appear as an extra, never as missing,
and must leave the self-test green — the middle assertion also pins that .agents
must NOT enter VENDORED. Proven by mutation (the repo's own discipline): adding
".agents" to VENDORED turns the self-test red with all three tracked files named
(.agents/scripts/verify-lane.sh, .agents/skills/skill-drift-guard/scripts/detect.sh,
run-tests.sh); reverted byte-identical, green again.

Verification: self-test OK (15 cases, was 14), full checker OK (63 entry points
parse), selftest-sweep OK (100 self-tests, 102 checkers), probe removed in finally,
other agents' untracked scratch untouched. Honest limits: the extras note prints to
stderr, so a reader who silences stderr loses the visibility the downgrade bought —
the alternative (failing) was the measured false positive; the differential still
cannot run where git is absent (fallback_count None), unchanged.

### Round 120 (2026-11-08) — the mutation harness graded the mutator's own author

The full sabotage-selftests.py matrix was run live for the first time this session —
all 109 checkers, in two chunks. Chunk 1: 55/55 KILLED. Chunk 2: 53 killed and ONE
RELOCATION-SENSITIVE — and the row was verify-shell-syntax.py, i.e. the harness
caught the r119 case written THIS SESSION. The relocation control (unmutated checker
run from the harness's staged, git-less copy) failed with "self-test: .agents probe
must not be TRACKED (git saw it) — fixture broken": in a no-git world targets()
walks, the untracked probe is trivially seen, and my assertion read "tracked" into a
world that has no such concept. The fix gates that one assertion on genuine git
availability; the two assertions that actually pin the VENDORED ban (the fallback
must still see the probe; planting it must not make the fallback skip anything) stay
unconditional because they hold in both worlds. Verified in both worlds: real-repo
self-test OK (15 cases), and a hand-built git-less staged copy also OK — then the
harness re-run converted the row to "is_shell KILLED exit 0 -> 2" and the survey
exits 0: 109/109 killed, 0 survived, 0 relocation-sensitive, 0 unmeasured.

Honest limits: the harness mutates only the FIRST candidate function per checker, so
"a self-test that can fail at all" is what 109 KILLED rows prove — not that every
detector is individually graded; the tool's own docstring says the same. Chunk 1 was
run before the r120 edit and does not exercise the new probe case, but the case is in
chunk 2's file set and the hand-built no-git run covers the relocation control's
question directly.

### Round 121 (2026-11-08) — the npm trio and the workspace compile, live at tip

Two lanes that had not been re-measured since other sessions' commits landed. The
npm static trio is green at tip: ui lint (eslint .) exit 0, ui typecheck (tsc
--noEmit) exit 0, bash scripts/lint-i18n.sh "no issues detected". The workspace
compile was measured both ways and the delta is the finding: BARE
`cargo check --workspace` fails on this checkout with 18 "could not open
'kernel32.lib'"-class linker errors across kasirmu-cli and kasirmu-cloud BUILD
SCRIPTS — the stripped-env failure the r115 fallback exists for, which until now had
only been proven for the throwaway link probe and the nextest run. Sourcing
check.sh's own derivation block (sed -n '33,72p', the committed fallback) before the
same command compiles the whole workspace: exit 0, banner "VS registration unusable;
derived MSVC env from disk (toolset 14.44.35207, SDK 10.0.26100.0)". So the
fallback's proven scope now covers cargo check too — meaning every compile-shaped
step in the matrix inherits it, and any scripted session that needs a bare cargo
invocation outside check.sh must source the same block or hit the same 18 errors.

Honest limits: this round changed no file; its product is receipts. The check ran
--quiet with no -D warnings (that is clippy's lane, pre-push only per AGENTS.md §5.2
and not part of check.sh's matrix); the nextest junit and llvm-cov receipts remain
unverified, unchanged since r117.

### Round 122 (2026-11-08) — the r115 fallback becomes a first-class sourced helper

The r121 finding ("a scripted session needing bare cargo must source check.sh's
lines 33-72") hardcoded a line range as an API — so the block was extracted:
scripts/msvc-env.sh now owns the derivation verbatim (banner reworded to the helper's
name), and check.sh sources it with . "$(dirname -- "$0")/msvc-env.sh" at the same
load-time position. The matrix needs no roster change (the helper has no step calls;
verify-gate-completeness green) and no registration change (verify-shell-registration
green). Measured end to end: CHECK_FROM=999 load-through prints the derivation banner
and skips all steps (the r115 fallback still fires on this machine — the registration
is still broken, so the helper earns its keep on every matrix run); source +
cargo check -p kasirmu-cli exits 0 (the crate whose build script produced 18
kernel32.lib-class errors bare); bash -n parses both files; verify-shell-syntax reads
64 tracked entry points (the helper is the 64th); self-test, selftest-sweep,
completeness, runners all green.

Process note, recorded because it is the round's second finding: the FIRST splice
attempt mangled check.sh — src.indexOf("fi") to find the block's closing line matched
an "fi" inside a header-comment word, not the line-72 fi, and the sourced path became
"msvc-env.shve..." while bash -n still PASSED (the quotes happened to balance). The
gate that caught it was the load-through, not the parser: a check.sh that sources a
nonexistent file dies at line 37 before any step prints. Repair was from git HEAD
with line-number bounds (slice(0,32) + insertion + slice(72)) — the indexOf trap is
the same class the register has recorded twice before (grep counts, template
literals): anchors must be anchored.

Honest limits: unchanged — nextest junit, llvm-cov, docker legs. The helper keeps
the r115 semantics exactly (derive only when vswhere finds no instance); its
binaries were not re-probed beyond kasirmu-cli's build-script link, which is the
shape that failed bare.

### Round 123 (2026-11-08) — the docs-auditor's own citation gate, live, and one drift

The r122 extraction's doc fallout was measured and is ZERO for graded citations:
check-cite-lines.py (the docs-auditor skill's gate, which polices every backticked
symbol+line citation across 48 live docs — 300 citations, 227 graded, 73 suppressed
by explicit dead-ref decisions) runs GREEN after the -35 line shift below the
extracted block. The one DRIFT it did name is unrelated to this session's edits but
real: docs/guides/developer/api-reference.md:1047 cited the settings_changed_sink
helper at sync.rs:210, wired at :366, with the _scoped command at :811 — all three
had drifted (measured by grep: the definition is at :66, the wiring call at :139,
pub async fn settings_changed_sink_scoped at :459). All three re-pointed in one
line-edit, following the checker's own repair rule (re-derive with
grep -n '\bfn <name>\b'); re-run: 0 DRIFTED, exit 0, "no graded citation is on the
wrong line".

Also surveyed for r122 fallout and found clean: docs/operations/agent-gates.md's
MSVC section (:3519) describes the env-var symptom, not the block's location, so it
needs no re-point — though a reader following it should now be told about
scripts/msvc-env.sh; the check.sh:NNN citations in docs/decisions are dated ADR
stamps (historical, left alone per the r116 ruling).

Honest limits: agent-gates.md:3519 could name the new helper and does not yet —
left for the next docs-auditor pass rather than edited mid-round, because the
section's acceptance command (wrangler/env verification) was not run this session
and the pass would be a claim without its receipt. The citation gate's own caveat
stands: UNGRADED 0 here, but "a floor, not a certificate" — 73 suppressed citations
are decisions, not verifications.

### Round 123, addendum — the deferred agent-gates.md pointer, now with its receipt

The r123 register deferred one edit: "agent-gates.md:3519 could name the new helper
and does not yet — left because the section's acceptance command was not run this
session". The receipt now exists: check-query-plans.py — the very gate that section
documents as unbuildable in a plain shell (the kernel32.lib and sccache shapes) —
runs GREEN through the sourced helper: banner + "check-query-plans: OK - 27 probed
queries, none reads a LARGE table in full", exit 0. The section gains a third-option
paragraph (source scripts/msvc-env.sh; what it sets; inert on healthy machines) whose
every claim is that run; the citation gate re-ran green after the +9-line shift.
Commit fc4de7030. Lesson repeated, not new: a deferred edit keeps until its receipt
arrives, and the receipt is usually one command away.

### Round 124 (2026-11-08) — the gift-card migration's tests, and a reflex the doc should have prevented

Lane-change probes since this session's receipts: ui/, platform/ (go) and website/
have ZERO commits from other sessions since the bases the receipts were taken at
(140efea97 / 54727e48d) — ui vitest r115, go r117, and the website assets self-test
stand without re-runs. scripts/ changes since the r117 census are all this session's
(verify-shell-syntax twice, check.sh, msvc-env.sh). The one other-session artifact
whose TEST receipt was missing at tip: the gift-card method migration (6035d629 +
registry, landed this window). cargo check proved it compiles (r121, whole
workspace); its tests had never run this session. They run now: 62 passed, 0 failed
(kasirmu-core --lib migration filter, 26.6s warm), including the
cosmetic-edit-reapplies and ticket-prefix-backfill cases.

The round's second finding is against myself: the FIRST attempt ran bare
cargo test and died on the exact MSVCRT.lib/OLDNAMES.lib/uuid.lib shape the r121
register and the r123 agent-gates.md paragraph document — written one hour earlier,
by me, and still not reflexive. The sourced-helper invocation passes immediately.
The doc's advice is one source-line; a scripted session that touches cargo more than
once per script should source it at the top, not per invocation.

Honest limits: the full kasirmu-core lib suite (3704 tests) remains slice-run only
(r114 pattern); the migrations filter was chosen because the migration is the only
untested-at-tip artifact found by the probes. nextest junit and llvm-cov receipts
remain unverified — they belong to the push flow, and no push is authorized this
session.

### Round 125 (2026-11-08) — the bare-cargo audit: the hook family inherits the fallback

The r124 reflex finding generalized into an audit: 18 scripts and both git hooks
invoke cargo; only check.sh sourced the r115 derivation. Two carry user-facing
weight and are fixed. (1) .githooks/pre-push delegates Tier 1 to
scripts/run-pre-push.py, whose cargo check --workspace links build scripts — on this
checkout it would have died on the kernel32.lib shape at the moment of an authorized
push. The hook now sources scripts/msvc-env.sh right after cd to toplevel, and the
derivation was proven to fire from the hook's exact context (cd-to-toplevel +
source -> banner, LIB set). (2) scripts/coverage.sh runs cargo llvm-cov --workspace
bare — the reason the llvm-cov receipt family never produced a run this session;
it now sources the helper too, and the toolchain probe answered a standing question:
cargo-llvm-cov 0.8.5 IS installed, so the coverage lane is attemptable the moment
its instrumented full-workspace build is budgeted (the first instrumented build
recompiles all deps — 20-40 minutes, not attempted today).

Verification: bash -n parses both files; verify-shell-syntax 64 entry points parse;
the derivation banner + LIB-set receipt came from the hook's own cd-and-source
sequence. No checker self-test touches either file (the sweep's 100 self-tests are
python-pair files).

Honest limits: the remaining 16 cargo-invoking scripts (dev loop, tablet rebuilds,
flamegraph, profiling) were left bare — they are interactive developer tools, not
gates, and a mass-edit of interactive scripts is not this session's step; the audit
table is in this entry if a later round wants to finish it. The pre-push fix is
untested end-to-end because an end-to-end test is a push, and no push is
authorized. llvm-cov remains unrun; its blocker changed from "toolchain missing" to
"build budget not spent" — which the honest-limits paragraph now says.

### Round 126 (2026-11-08) — the llvm-cov lane ran, and its 12 failures are the design working

The r125 honest-limit said llvm-cov's blocker was "build budget not spent". Budget
was spent: bash scripts/coverage.sh rust finished its compile in 59 SECONDS —
target/llvm-cov-target was already warm, meaning an earlier session had paid the
instrumented build and this session's belief about the blocker was wrong twice over.
The RUN executed: kasirmu-api's 388 lib tests under --all-features, 376 passed —
the api crate's first test receipt of this session — and 12 FAILED, every one a
pg_* or pg_integration_* name.

The failures are not regressions and not a missing guard: pg_tests.rs's
throwaway_test_pool is R17's owner ruling (2026-09-20) made code — when the
pg-tests feature is OFF an unreachable PG skips with a reason; when the feature is
ON (which --all-features turns on, exactly as coverage.sh and the CI rust job do)
it PANICS with "PG test enabled but the resource is unreachable". Fail-loud by
design: coverage that silently skipped the pg code paths would report coverage of
code that did not run. So the rust coverage lane requires a live Postgres the way
the E2E lane requires Docker — and on this checkout, with the daemon down, it stops
at kasirmu-api and writes no report. The script's Requirements block now says so,
with the measured numbers (commit 0e7ac21dc).

Receipts banked along the way: the instrumented toolchain compiles clean through the
sourced helper (r125's fix exercised for its exact purpose), kasirmu-api 376/376
non-PG tests green at tip, and the 12-failure list is 100% pg_-names — verified
individually, not inferred.

Honest limits: no coverage/rust/ report exists yet — it needs Docker+PG up, which is
the same blocker as E2E, now stated in the right place. The remaining crates of the
--workspace coverage run never executed (cargo stops at the first failing crate);
their receipts would need the same live PG or a feature-off run that the CI-matching
flags forbid.

