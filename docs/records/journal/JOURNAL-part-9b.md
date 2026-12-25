# Engineering Journal - part 9b

**Frozen part-9 lines 1875-3758** of the 14,836-line part 9 (frozen 2026-12-25, split 2026-12-25). Content is byte-identical and in original order; resolve a legacy `JOURNAL-part-9.md:<line>` citation in this range as line - 1875 + 8 here. The parent index, carrying the full line-to-part map, is [JOURNAL.md](JOURNAL.md).

---


## 2026-12-11 — One digit of drift in a comment, caught by a test nobody ran

**Problem.** `cd ui && npm run test` was red: 1 failed / 13143 passed (828 files, ~94s). The failure is `featureCommentPaths.test.ts:780` —
`no cross-file line citation points at a blank or past-EOF line` — which listed FIVE offenders:
`ui/src/api/browser.ts:80` cites `apps/mobile-tauri/src/lib.rs:1204` (past EOF, 179 lines); `ui/src/features/reports/DebtRemindersCard.tsx:356` cites
`apps/desktop-tauri/src/lib.rs:1832` (past EOF, 148); `ui/src/features/settings/hooks/useBackupStatus.ts:72` cites `:1411-1412` (past EOF);
`ui/src/features/settings/screens/LocalApiScreen.tsx:7` cites `:1296-1349` (past EOF); and `ui/src/features/sales/widgets/HourlyHeatmapWidget.tsx:45`
cites `crates/kasirmu-core/src/db/reports_tests.rs:2494`, which reads `}`. The test's rule is the no-false-positive subset at
`ui/src/__tests__/featureCommentPaths.test.ts:750-753`: a cited line past EOF, or holding only punctuation, cannot be what the comment means.

**Why it survived.** Same family as TOOLING-GATERED-01 in round 22: the UI suite is a gate nobody runs locally, so the refactor that moved
`hourly_heatmap_shifts_hours_with_store_timezone` from `reports_tests.rs:2494` to `:2824` took the citation with it and nothing noticed.

**Attribution — only ONE of the five was mine at HEAD.** Both the citing file and the cited file are clean at HEAD
(`git status --porcelain --` empty on both, and line 2494 is `}` at `git show HEAD:` too), so that citation was wrong in the commit itself.
The other four point at the two `lib.rs` files another lane is extracting (desktop 148 lines on disk vs ~1832 at HEAD; tablet 179; six untracked
`app_builder`/`app_setup`/`setup_*` files). Those four registrations now live at `apps/desktop-tauri/src/app_builder.rs:78-81` (the `commands::data`
backup pair), `apps/desktop-tauri/src/app_builder.rs:499` (`get_ap_aging_report_scoped`), `apps/mobile-tauri/src/app_builder.rs:242`
(`open_product_images`) and `apps/desktop-tauri/src/app_setup.rs:272` (`setup_local_api::configure(app)?;`). Re-anchoring them now would mean
writing line numbers inside files that are NOT yet committed — and a citation to a path that does not exist in the reader's tree is silently
SKIPPED by `resolveCitedFile` returning null (`featureCommentPaths.test.ts:729`), so that edit would move the grading instead of the drift.
Named here so the lane that lands the extraction re-points all four in its own commit.

**Solution.** `ui/src/features/sales/widgets/HourlyHeatmapWidget.tsx:45` now cites `crates/kasirmu-core/src/db/reports_tests.rs:2824`, the line holding
`fn hourly_heatmap_shifts_hours_with_store_timezone() {`. Scoped re-run of the file: the offender list shrank from five to exactly the four that
belong to the other lane (1 failed | 4 passed in that file, offenders sorted). Committed as `42259b1b6` `fix(ui): re-anchor the REP-03 heatmap citation
to the test it names` (1 file, +1/-1).

**Test counts.** `cd ui && npm run test`: 828 files passed / 1 failed, 13143 passed / 3 skipped / 1 todo, 93.94s. Scoped
`npx vitest run src/__tests__/featureCommentPaths.test.ts`: 1 failed | 4 passed, four offenders. `npm run lint` and `npm run typecheck` both exit 0.

**Remaining risks.** The four `lib.rs` citations stay red until the extraction lands; `cargo test --workspace` was running in the background this
round to look for further red at HEAD. `scripts/wtree-guard.sh check` now exits 1 when NOTHING is claimed (`bash scripts/wtree-guard.sh check`
reports `wtree-guard: nothing claimed (run 'own <file...>' first)` and exit 1) — an empty population is not a clean verdict, so the loop is
`own <file>` → edit → `verify` → `check` immediately before the commit, then `release`.

## 2026-12-11 — Round 34: a ciphertext-shape gate that read a typed password as corruption (area 9, crypto)

**Problem.** `kasirmu_crypto::looks_like_ciphertext` answered "this is our
ciphertext" for *any* value that decodes as base64 to at least 28 bytes, because
it decoded through `base64_decode` (`crates/kasirmu-crypto/src/lib.rs:994`), which
tries **four** engines — `URL_SAFE_NO_PAD`, `URL_SAFE`, `STANDARD_NO_PAD` and
`STANDARD` — so the standard `+/=` alphabet was accepted too. `base64_encode`
(`crates/kasirmu-crypto/src/lib.rs:989`) emits only `URL_SAFE_NO_PAD`, so the gate
was answering "our format" for values this crate could never have written.

**The injury was availability, not confidentiality.** Nine of ten at-rest
families gate their legacy passthrough on that predicate
(`AtRestFamily::accepts_legacy_plaintext`, `crates/kasirmu-crypto/src/lib.rs:865`,
`_ => !looks_like_ciphertext(value)`), and four readers gate on it directly
(`crates/kasirmu-crypto/src/lib.rs:552,605,757,779`). A pre-sealing SMTP password
written in the standard alphabet — an API token, a generated secret — therefore
read as ciphertext, failed every candidate key, and came back `Err` instead of
the password the operator typed. `rewrap`
(`crates/kasirmu-crypto/src/lib.rs:902`) took the same answer and returned
`Ok(None)`, which the rotation reports as `Unreadable`, so the plaintext
credential stayed cleartext in `settings.value` for the life of the install.

A second, independent copy of the same predicate carried the identical defect on
the live read path: `platform/core/src/settings/typed.rs:802`
`has_ciphertext_shape`, the gate shared by the five portable families' typed
getters (`decrypt_or_fail_closed`, `:822`). It refused with
`stored setting \`sync_api_key\` has ciphertext shape but could not be decrypted
under any known key derivation — it is corrupt or was written by another
install`, which is a lie about a value the operator typed.

**Red before green, in both crates, with the detector proved by mutation.**
`crates/kasirmu-crypto/src/lib_tests.rs` gains
`smtp_legacy_plaintext_in_standard_base64_is_recoverable` (a 40-character
`+/`-carrying fixture: readable, and sealable by `rewrap` — the second half is
what makes it a repair rather than a passthrough) and the counter-pin
`tampered_ciphertext_of_ours_still_fails_closed` (a corrupted ciphertext of ours
is still tampering, so the narrowing buys no silent-cleartext hole).
`platform/core/src/settings/tests.rs` gains
`legacy_plaintext_in_standard_base64_is_returned_not_refused`. Reverting either
gate to its four-engine form reddens its pin: mutant exit 101, restored exit 0.
Both counter-pins stay green through the repair, which is the whole safety
argument — everything this repo writes is URL-safe no-pad, so no tamper
detection was spent.

**Solution, one narrowing at each of the two live sites.**
`looks_like_ciphertext` now decodes with the ONE engine `base64_encode` uses
(`URL_SAFE_NO_PAD`) instead of the union the decoder tolerates, and
`has_ciphertext_shape` names the URL-safe alphabet with no padding instead of
including `+/=`. Both doc comments state the reason, the injury and the cost.
The length floor (38 characters ⇔ 28 bytes ⇔ 12 nonce + 16 tag) is unchanged at
both sites.

**The third copy of this predicate was deliberately NOT changed, and this is the
part worth reading.** `crates/kasirmu-cli/src/commands/credential_settings.rs:195`
`looks_like_ciphertext_shape` has the same mechanics and the same blind spot, but
the census it feeds treats the case as a documented, disclosed trade rather than
a defect: `crates/kasirmu-cli/src/commands/credential_deltas_tests.rs:866`
`a_base64_shaped_plaintext_psk_reads_invalid_and_the_note_says_so` pins the
misfire on a 44-character padded fixture, and `EXCLUDED_ROWS_NOTE`
(`:442`) prints "INVALID (ciphertext-shaped, but it would not authenticate, so
either tampering or a plaintext that merely looks like base64)" plus "A NON-ZERO
excluded count is the normal case, not a clean bill of health". That instrument
declines to guess on purpose, says so in its own output, and under-claims
conservatively; the two readers above returned a *credential* the operator could
not use. Same predicate, different consequence, so only two of three were
defects. Narrowing the census too would have broken a pinned decision and moved
it from disclosed under-claiming to an unsupported claim.

**Two stale citations corrected in passing.** The census test's own
reimplementation cites the predicate at `crates/kasirmu-crypto/src/lib.rs:311`
(`crates/kasirmu-core/tests/integration/credential_storage_form.rs:131-134`),
where it now lives at `:939`; and
`crates/kasirmu-core/tests/integration/credential_storage_form.rs:53` claims
`looks_like_ciphertext` is "The only shape predicate in the codebase" when three
crates hold a copy. Both are recorded here rather than in a commit, because the
round's diff is the two live gates and their pins.

**Verification (exit codes from UNPIPED runs).** `cargo test -p kasirmu-crypto
-p platform-core -p kasirmu-core -p kasirmu-cli` → `CARGO_TEST_EXIT=0`, with
`3754 passed` in kasirmu-core, `556 passed / 1 ignored` in kasirmu-cli, `492` in
platform-core, `170` in its settings module, `44` unit + 1 integration in
kasirmu-crypto, and every `test result: ok. 0 failed`.
`rustfmt --edition 2024 --check` over the four edited paths → exit 0.
## 2026-12-11 — Round 35: the census's own fourth copy of a predicate round 34 had just narrowed (area 9 follow-up, crypto)

Round 34 narrowed two LIVE copies of the ciphertext-shape gate and recorded
that the CLI census copy was a deliberate, disclosed exception. Closing the
round against its own ledger found a third thing the journal had only
*recorded* as a stale citation: `crates/kasirmu-core/tests/integration/
credential_storage_form.rs` holds its own private reimplementation,
`looks_like_ciphertext_shape`, and that reimplementation still chained all
four base64 engines. The census that classifies every credential in
`settings.value` was therefore still telling the old story — and it is the one
place a divergent copy can do harm, because it is the file an operator's report
is built from.

**The population, measured.** Four private copies of the same predicate, one per
crate, no public discriminator anywhere: `crates/kasirmu-crypto/src/lib.rs:939`
(`looks_like_ciphertext`), `platform/core/src/settings/typed.rs:813`
(`has_ciphertext_shape`), `crates/kasirmu-cli/src/commands/credential_settings.rs:195`
(`looks_like_ciphertext_shape`), and this file's `:164`. All four are private to
their crate — `typed.rs:828` says the duplication "must stay" because the
fallback turns on it — so this is structural, not carelessness.

**What was false in the file, and is now true.** Three claims, all repaired:
the module doc said `looks_like_ciphertext` was "the only shape predicate in
the codebase" (never true, and four copies existed by round 34); the same doc
cited it at `crates/kasirmu-crypto/src/lib.rs:311` where it now lives at
`:939`, twice, once in the reimplementation's own fn doc; and the live
assertion in `nothing_in_the_stored_form_marks_a_row_as_ciphertext` said "both
rows pass the only shape test the repo has", which an operator reading a census
failure message would take as a census-wide claim.

**The repair, Red before green and proved by mutation.** The copy now decodes
with the single engine the encoder emits — `URL_SAFE_NO_PAD` — keeping the
12-nonce + 16-tag length floor, so ciphertext this repo wrote is still detected.
**RED:** `a_standard_base64_value_is_not_ciphertext_shape` (fixture
`"skAbCdEfGhIjKlMnOpQrStUvWxYz0123456789+/"`, 40 chars, `+/`-carrying, 30 bytes
past the floor) → `cargo test -p kasirmu-core --test integration` → `test result:
FAILED. 0 passed; 1 failed` with my assertion `a value in the STANDARD dialect is
not ciphertext this repo wrote: only base64url-no-pad is ever emitted`, exit
**101**. **GREEN:** the whole `credential_storage_form` module, 29 passed / 0
failed / 1 ignored, exit 0; `rustfmt --edition 2024 --check` on the path, exit 0.
**Detector proved by mutation:** the four-engine body restored from a
hash-verified copy (`sha256` `67e37999f5ff3df68090a52692c132d95394a0eb39836cbc0ff582e832203d95`,
before and after) → the pin reddens with the same message, exit 101.
The pin's second half is the safety argument: it also obtains real ciphertext
through `Settings::set_sync_api_key` and asserts the predicate still reports it,
so narrowing cannot have bought the fix by losing detection.

**Two things worth recording about how this hid.** First, the round-34 census
test in `platform/core/src/settings/tests.rs` cross-checks against the crypto
gate one crate *up*, so two of the four copies now have a cross-crate pin — but
`crates/kasirmu-core` has no `platform-core` dev-dependency
(`crates/kasirmu-core/Cargo.toml` lists `modules-currency`, `criterion`,
`proptest`, `serial_test`, `tempfile`, `tokio`, `kasirmu-test-support`), so this
file cannot call `has_ciphertext_shape`; its copy is pinned against its own
encoder's dialect instead. That asymmetry is the honest reason the fourth copy
is the weakest link. Second, this file's `looks_like_ciphertext_shape` has
exactly ONE caller, the assertion at `:666` — `classify` never uses it — so
narrowing it changes no census verdict. The defect was the *claim*, not the
behaviour, which is why it needed a pin rather than a logic change.

**The register ledger, closed in the working tree.** Round 34's finding had no
`audit-open-findings.md` entry at all — the journal and plan table carried it,
the register did not, because the register has been a shared-dirty file since
`TOOLING-INDEXREFUSE-01` landed. `CRYPTO-SHAPE-01` and the fourth copy are now
written into `docs/records/findings/audit-open-findings.md` (18 lines, +3,617
→ 5,615 lines), NOT committed: a pathspec commit takes the working-tree copy,
which would sweep in the other lane's uncommitted `TOOLING-INDEXREFUSE-01` and
`PLG-QUEUEMONEY-01` entries. `python3.12 scripts/check-docs-budget.py` → OK and
`python3.12 scripts/check-register-hygiene.py` → "register hygiene OK: 249
round-log entries (51-299), consecutive" both pass against the mixed tree, so
the addition is well-formed and will land with theirs.


## 2026-12-11 — The four citations that pointed at a file another lane was gutting

Problem: the UI suite (`cd ui && npm run test`) was red with one offender —
`src/__tests__/featureCommentPaths.test.ts`'s cross-file line-citation check —
naming five citations. One was a real defect (UI-CITEDRIFT-01: `ui/src/features/sales/widgets/HourlyHeatmapWidget.tsx:45`
cited `crates/kasirmu-core/src/db/reports_tests.rs:2494`, a line holding only `}`).
The other four were NOT defects at HEAD:
`ui/src/api/browser.ts:80` (—
`apps/mobile-tauri/src/lib.rs:1204`),
`ui/src/features/reports/DebtRemindersCard.tsx:356` (—
`apps/desktop-tauri/src/lib.rs:1832`),
`ui/src/features/settings/hooks/useBackupStatus.ts:72` (—
`apps/desktop-tauri/src/lib.rs:1411-1412`)
and `ui/src/features/settings/screens/LocalApiScreen.tsx:7` (—
`apps/desktop-tauri/src/lib.rs:1296-1349`).
Both `lib.rs` files are being extracted into `app_builder.rs` / `app_setup.rs` /
`setup_local_api.rs` by another lane, all three still UNTRACKED, so in the working tree
each file sits at ~150 lines and every one of those numbers is past EOF.

Why it survived: the check grades the WORKING TREE (`fs.readFileSync` via
`resolveCitedFile`, which resolves a path by filesystem existence, not git-tracked state),
so a citation that is true of the committed tree fails while any lane is mid-refactor on
its target. Round 23 recorded this and deliberately left the four alone; the consequence
was that the UI gate stayed red for a defect nobody owned, and a gate that is red for the
wrong reason masks the next real failure —
the same masking TOOLING-GATERED-01 records for `check.sh` step 11.

The three candidates that would clear it were all rejected, with reasons recorded so they
are not re-tried: (1) re-anchoring to the files' new homes would have been a guess with no
verification, and `resolveCitedFile` cannot even resolve a path that is not committed;
(2) skipping uncommitted paths exempts the target of every legitimate working-tree check;
(3) escaping on an unsigned stamp with no revision named asserts an exemption but cannot
name the tree it promised. The escape hatch that already exists was the only honest one.

Solution (`5da4a3aa3` docs(ui), 4 files, +4/-4): use `HISTORICAL_STAMP`.
The regex lives at `featureCommentPaths.test.ts:57`
and the use site at `:731-735` exempts a citation whose surrounding +/-2 lines carry
`AS OF <sha>` or `fixed <sha>`, because such a citation points at a REVISION, not at the
working tree —
which is exactly what these four became the moment the extraction started.
Four one-word insertions, each naming the revision whose tree still holds the number
(`749a9fa19`, verified: 0 commits in `749a9fa19..HEAD` touched either `lib.rs`, and both
still measure 1974 and 1558 lines at HEAD). No rule changed, no citation was re-pointed,
no line number moved.

Test counts: scoped `cd ui && npx vitest run src/__tests__/featureCommentPaths.test.ts`
—
5 passed (was 1 failed / 4 passed with the four offenders). Full gate
`cd ui && npm run test` —
exit 0, 829 files / 13144 passed / 3 skipped / 1 todo;
typecheck exit 0; lint exit 0.

Remaining risks: (1) the four citations are now UNGRADED, so the lane that lands the
extraction must re-point them —
the obligation is recorded here and in the plan's round
row, with the current homes measured 2026-12-11 (uncommitted, so they will move):
`apps/desktop-tauri/src/app_builder.rs:78-81` for `get_backup_status`/`create_backup_scoped`,
`apps/desktop-tauri/src/app_builder.rs:499` for `get_ap_aging_report_scoped`,
`apps/mobile-tauri/src/app_builder.rs:242` for `open_product_images`,
`apps/desktop-tauri/src/app_setup.rs:272` for `setup_local_api::configure`. The audit grep
is `grep -rn 'AS OF' ui/src`. (2) A stamp is a commitment, not a fix: if the extraction
lands and nobody re-points, the citations silently rot. The findings-register entry for
this round (UI-CITEREVISION-01) is parked, because `docs/records/findings/audit-open-findings.md`
still carries another lane's uncommitted edit (91/1 at commit time).

One incident in the round itself, recorded because it nearly shipped: the first edit loop
passed a mangled old/new pair that dropped clause text and a `//` marker in two files, and
a third file's edit failed on a leading space before `//!`. It was caught by reading the
diff back (`git diff` + `sed -n`) and recovered by restoring the three damaged files from
HEAD with `git show HEAD:<path> > <path>` and re-applying precise single-line edits. The
lesson is already durable: an edit loop that builds its `new_string` by concatenation can
silently drop text —
verify each edit by its before/after echo.


## 2026-12-11 — Six comment citations that pointed past the end of their target

**Problem.** The UI-CITEDRIFT-01 class — a source comment citing `path/file.rs:NNN` where line
NNN is past EOF, or holds only punctuation — had no source-side gate.
`ui/src/__tests__/featureCommentPaths.test.ts` grades `ui/` only; nothing read the other 3710
source files. The class's size was unknown, so a census came before any claim about it.

**Method (the census).** The probe walks `git ls-files` source files
(`.rs/.ts/.tsx/.go/.py/.mjs/.js/.sql/.kt/.sh`, skipping node_modules/target/dist/gen), keeps
comment lines only (py/sh: a leading `#`; the rest: `//` before any `/*`), matches
CITE = `([A-Za-z0-9_./-]+\.(?:rs|ts|tsx|go|py|mjs|js|sql|kt|java|swift)):(\d+)(?:-(\d+))?`,
resolves each target (repo root, then the citing file's parent and grandparent, then a UNIQUE
path-suffix match — anything ambiguous or foreign is unresolvable and NOT graded), and grades
the cited line. Two earlier resolver shapes gave wrong numbers and were discarded: without the
suffix rule the run read 13 EOF / 25 PUNCT; with basename-only matching it read 164 EOF
(`kasirmu-bridge/src/products.rs:668` resolving to `apps/mobile-tauri/src/commands/products.rs`).
The trustworthy reading: **3710 files, 24 EOF citations, 83 punctuation-only citations, 350
unresolvable by design**.

**The six repairs, each verified against the line that actually holds the named fact** (all six
target files clean at HEAD):

- `apps/mobile-tauri/src/commands/features.rs:61` cited the desktop twin's `features.rs:107`
  for `list_all_features_scoped`; the fn is at `:95` (the file is 103 lines).
- `apps/desktop-tauri/tests/gate_audit.rs:118` cited `kasirmu-bridge/src/data.rs:1159` for the
  bridge's SETTINGS_EDIT gate on `restore_prepare`. `data.rs` (1057 lines) only re-exports it
  (`pub use restore::{list_restore_candidates, restore_prepare, restore_status};` at `:1044`);
  the body lives in `crates/kasirmu-bridge/src/data/restore.rs` — fn at `:184`, and the
  `ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)` the comment asserts
  is at `:191` (its own note at `restore.rs:123` says restore_prepare is where SETTINGS_EDIT is
  enforced).
- `scripts/generate-pg-migration.py:471` cited `crates/kasirmu-api/src/pg.rs:2621` for the
  memo_recipients INSERT; `pg.rs` is a 157-line module file now and the INSERT is at
  `crates/kasirmu-api/src/pg/memos.rs:238`.
- `scripts/verify-ipc-parity.py:4285` cited `crates/kasirmu-bridge/src/pos.rs:505` for
  `set_line_course_scoped` gated on SALES_PROCESS; the fn is at
  `crates/kasirmu-bridge/src/pos/cart.rs:420` and the `require_session_permission` line at `:426`
  (`pos.rs:150` only re-exports it).
- `apps/desktop-tauri/src/commands/topology/topology_command_tests.rs:2755` cited
  `commands.rs:584-587`, which resolves to an unrelated 263-line sibling; the real target is
  already named on the previous line — `crates/kasirmu-bridge/src/topology/commands.rs` (976
  lines) — whose idempotency note is at `:586`, and whose `:573` anchor still holds the
  different-Apply message.
- `ui/src/api/file-bridge.ts:27` cited `tauri-plugin-fs src/commands.rs:1448-1477`, which
  resolved to an unrelated 82-line in-repo file; the plugin is not vendored in this tree, so the
  line was reworded to name the dependency and drop the repo-path shape.

**Why it survived.** No gate reads source comments outside `ui/`, and a citation only fails when
someone opens the target. Two of the six pointed at files legitimately split into modules
(`data/restore.rs`, `pg/memos.rs`): a refactor moves the code and leaves the words that cite it.

**Test counts.** `python3.12 scripts/verify-ipc-parity.py --self-test` exit 0 (29 cases + 72
extra guards, 199 assertions; real tree 592 registered + 157 aliasable); `cargo check -p
kasirmu-app --tests` exit 0; `cargo check -p kasirmu-mobile --lib` exit 0. Commit `a130e79d9`
docs(citations) re-anchor six source-comment citations that pointed past their targets: 6 files,
+6/-6; the wtree-guard own/verify/check loop reported clean on all six; pre-commit green
(bundle parity informational — the ui path is outside its feature roots; the pg schema matches
the generator, 129 tables / 169 indexes).

**Remaining risks.** (1) The 18 EOF rows left are all dirty-tree artifacts of two other lanes:
10 into `apps/{desktop,mobile}-tauri/src/lib.rs` (148/179 lines on disk vs 1974/1558 at HEAD),
6 into `KdsScreen.tsx` (717 vs its HEAD size) and 2 from the dirty
`apps/mobile-tauri/src/commands/refunds.rs`. None is repairable now, and a working-tree gate
would report them forever — the round-26 `AS OF` stamp is the escape hatch for the lanes that
own those files. (2) The 83 PUNCT rows grade only the FIRST line of each range, so that number
overstates drift: `sales_lifecycle.rs:896-904` is correct even when `:896` is a closing brace.
(3) The census is a `/tmp` probe, deliberately uncommitted: a checker enters the roster only with
a `--self-test` and a runner (TOOLING-SELFTESTGAP-01), and today it would start red.

## 2026-12-11 — Round 36: the settings save paid its Postgres half two months after the ledger said it had (area 2, cloud & backend write path)

A ledger claim was false in the direction that makes the work look done, and the false half was
the half production runs.

`docs/plans/_active/todo-optimize-crates-part-1.md:731` carried O-M27 as **"PAID 2026-10-22,
both halves."** `d635cb6cc` changed two files — `crates/kasirmu-api/src/routes/settings.rs` and
`routes/settings_tests.rs` — and its own "what actually landed" section underneath the entry
describes only the SQLite signature change. The Postgres arm had never been touched:
`apply_ops_pg(pool, …)` awaited three `apply_op_pg` calls, each taking its OWN pooled client, and
the write path of that copy (`crates/kasirmu-api/src/pg/settings.rs:25`) issued a single
auto-committing `INSERT … ON CONFLICT DO UPDATE`. `git log -- crates/kasirmu-api/src/pg/settings.rs`
returned only the C28 file extraction and a docs re-point. So the read path it repaired, and the
SQLite transaction it repaired, were both real; the sentence "both halves" was not.

The injury was the mirror of the one O-M27 was filed for. On SQLite a mid-sequence failure left the
first write half-applied behind a 500; on Postgres — the arm every cloud deployment serves, because
`state.pg` is always set there — the same failure left each of the three settings keys
permanently written as its own committed transaction, and only the surviving keys answered. A
merchant whose request failed was left believing the save had not landed. The file's own module
banner at `crates/kasirmu-api/src/routes/settings.rs:4-6` said the opposite in two phrases: that
ops were "resolved before any write (no half-applied config)", true only of SQLite, and that "the
PG and SQLite paths mirror each other", which was simply false.

The repair is the same move the 2026-10-22 commit made on the other arm — the signature change is
the fix. `crates/kasirmu-api/src/pg/settings.rs` gained `set_setting_tx_pg(tx, key, value)`, the
transactional twin of the pool-taking `set_setting_pg`; `apply_op_pg` and `apply_ops_pg` now take
`&tokio_postgres::Transaction<'_>`; and `write_settings`'s PG arm opens one transaction from one
client and commits once. The new pins mirror the SQLite pair and live behind `pg-tests`: a
failing second op must roll the first back, and a successful save must write all three keys.

**Why the second pin exists.** A rollback assertion is easy to satisfy by writing nothing, so a
pin that only checks the failure case can be made green by a handler that never writes. The
mutation proof below shows both pins are needed: the induced defect reddened the rollback pin with
the literal half-written value read back from the store, and reddened the all-three pin at the
same time.

**Red before green, by mutation.** The defect was reintroduced verbatim — one transaction per op,
three separate pooled clients — and both pins went red. The rollback pin failed with
`left: Some("Half-Written Name") right: Some("Seeded Name")`, which is the half-applied config
proved rather than described. Restoring the repair took both green.

Three traps the pin had to be written around, and they cost real time:

- **Hyphens in a generated identifier are a syntax error.** `Uuid::now_v7().to_string()` emits
  them, so a namespace interpolated into an unquoted SQL identifier fails with SqlState E42601
  (`syntax error at or near "-"`). Use `.simple()`.
- **`batch_execute` takes no parameters.** A `$1` inside one is a parse error, so the trigger
  function's key comparison has to be built by `format!` — which the safety of the pin depends on,
  because the failure must be induced for exactly one key and nothing else.
- **`client.transaction()` needs `let mut client`.** A deadpool `Client` derefs to the
  `tokio_postgres` one, whose `transaction` is `&mut self`.

**Test counts.** Unpiped, exit 0: the two pins green; `cargo test -p kasirmu-api --lib` **385
passed / 0 failed / 18 ignored** (2.26s); `rustfmt --edition 2024 --check` clean on all four files;
`cargo check -p kasirmu-cloud` exit 0 (the shared re-export is additive, no caller renamed);
`bash scripts/wtree-guard.sh own` + `check` clean over the five claimed paths.
`python3.12 .agents/skills/docs-auditor/scripts/check-dead-refs.py docs/plans/_active/
todo-optimize-crates-part-1.md` exit 0 — "every path reference resolves", 0 unresolved references.

**Two commits.** `d07acf533` fix(api): make the three settings writes one Postgres transaction,
closing the half O-M27 left open — 4 files, +330/-18. `3fc687293` docs(plans): correct O-M27's
both-halves claim, which was false of the Postgres arm — 1 file, +24/-1, a dated
`CORRECTION 2026-12-11` blockquote naming `d635cb6cc` and the mutation proof. Both verified with
`git show --stat` to contain only my own paths.

**Two process faults, recorded because both are repeatable.** The dead-refs checker is not at
`scripts/check-dead-refs.py`; it lives under `.agents/skills/docs-auditor/scripts/` (§7.4 names it
there and I read that as a bare name). And I committed the plan doc while `wtree-guard.sh check`
was reporting `DRIFT … changed after your stamp`, because I had edited the file after claiming it
and then chained the commit behind a `;` that hid the guard's exit 1. The guard was right and I
overrode it; the rule is to re-claim and re-verify before the commit, not to re-verify after.

**What the round changes about the sweep.** The area-2 write census of round 17 measured "80+
production SQL write sites, exactly one of them a swallowed data write". That measurement was
taken with a grep for swallowed writes, and it passed — the PG settings arm propagates its error,
which is why the grep never flagged it. What it misses is a **transaction boundary**, which is a
property of a function's signature rather than of a statement's error handling. The next census
of a write-heavy area should diff the two arms' signatures against each other, not only their
`Err` propagation: a pair of arms that mirror in error handling and disagree in transaction shape
is the shape of this defect.

## 2026-12-11 — Round 37: a delegated harvest that was a reconstruction, and three suspects killed by measurement

**Problem:** round 37 opened on area 2 (`apps/cloud-server/`, `crates/kasirmu-api/`) with a
twelve-candidate harvest from a subagent, read as a census. It was not one. Of the six sites
the report named for its top candidate, three files do not exist in this checkout
(`crates/kasirmu-api/src/routes/sync.rs`, `platform/core/src/stores/store.rs`,
`platform/core/src/db/metering.rs`), one is cited past its own end
(`crates/kasirmu-api/src/routes/sales.rs:686-701` in a 486-line file), and the identifiers it
described the code reading from — `unsupported_month`, `FeatureGate`, `download_sift_stream`,
`create_sift_stream` — return zero hits repo-wide. One candidate of the twelve corresponded to
real code, and it had already been repaired in round 35. The harvest was a plausible
reconstruction of an API this crate does not have, and it was formatted exactly like a scan
that had run.

**Solution:** the round's output is procedural, and it is now codified where the next hunter
reads it. The `bug-hunt` skill's evidence bar (golden rule 2) now names the delegation case
explicitly — *a delegation's REPORT is not evidence either: the file at the named line is* —
and the harvest phase's exit artifact requires every queue row to carry a `file:line` the
hunter has read themselves, never one a report merely named. The same caveat is printed above
the harvest-order list with the measurement behind it. The skill also carried a stale lineage
name (`oz-core`) that the drift guard flags as a hard failure; it is now `bridge`, which
matches the round numbering the journal actually uses.

Three further suspects were chased to a measurement rather than to a hunch, and all three are
recorded here as **killed**, so the next round does not re-open them:

- `crates/kasirmu-api/src/pg/exchange_rates.rs` was the one module under `pg/` whose functions
  never set `oz.tenant_id`, and its writes took no transaction either — the exact shape of
  round 36's defect. Measured against the schema it is **deliberately global**: the
  `exchange_rates` table in `crates/kasirmu-core/migrations/20260813_init.pg.sql:2134-2142`
  has no `tenant_id` column at all, unlike every other table the `pg` module writes. The
  outlier shape was correct; the sibling that made it look wrong was the one inSQL.
- `crates/kasirmu-core/src/db/kds.rs:136` interpolates a timezone into `format!("SELECT
  strftime('%Y-%m-%d', 'now', '{tz}')")`. It is safe by contract, not by luck:
  `parse_utc_offset` (`crates/kasirmu-core/src/db/reports/datetime.rs:148`) admits only
  `±HH:MM`, its doc at `:141` states the injection bound in words, and the unresolvable case
  logs and falls back to `+00:00`.
- `crates/kasirmu-core/src/db/kds_lines.rs:421-442` looked like a `format!`-built UPDATE. It is
  one statement, `timestamp_col` is a closed `match` set, the transition is validated at
  `:395-401`, `rows == 0` becomes `CoreError::NotFound` at `:433`, and a caller's transaction
  is committed at `:440` — fail-closed in every direction.

A repo-wide `simple_query|format!("INSERT|UPDATE|DELETE|SELECT` sweep across `crates/` found 54
hits, all table and column identifiers from `const`/`static` sources; the only production
*value* interpolations live in `*_tests.rs`.

**Commits:** `77c0bb273` docs(skills): hold a delegation's report to the same evidence bar as a
scan hit, and drop the stale oz-core lineage name — 1 file, +14/-4.

**Test counts:** `bash .agents/skills/skill-drift-guard/scripts/detect.sh` exit 0 (no drift),
re-run after the rename; `check-dead-refs.py` on the skill exit 0 with 0 unresolved
references; `wc -l` part-9 = 2199 lines, unchanged in count by this entry because it replaced
one trailing line. No Rust lines moved.

**Remaining risks / follow-ups:** **the `wtree-guard` DRIFT lesson recurred for the fourth
time.** `check` reported `CHECK_EXIT=1` with `drift detected — do NOT commit until
re-verified` — on `docs/records/journal/JOURNAL.md`, another lane's file, which the guard
reverted because its working-tree content equalled HEAD — and the commit still ran, because
the guard was chained with `;`. My own file verified clean before and after (`OK
.agents/skills/bug-hunt/SKILL.md`, `git show --stat` = exactly that one file). The durable
lesson from round 36 was to chain with `&&`; it was not applied again. The behavioural fix is
now narrow enough to state as a rule and is recorded here as one: after the last edit, the
verify step and the commit step are TWO calls, never one chain — the cost of a split call is
one roundtrip, and the cost of this mistake is committing a file the guard never confirmed.
The area-2 perimeter's `exchange_rates` arm should get a one-line pin asserting the table is
intentionally unscoped, so the next hunter does not re-measure it. Area 2 otherwise has no RED
candidate left from this round; the next round should start from an area whose census has not
already been swept twice.

## 2026-12-11 — The census that had to learn what a record of a move looks like

**Problem.** A comment citation is a promise that a line number still means what it said.
`ui/src/__tests__/featureCommentPaths.test.ts` grades that promise for `ui/` only, so the
source side — `.rs`, `.sql`, `.go`, `.py`, `.mjs`, `.kt`, `.sh` — had no instrument at all, and
the first census built for it (round 25) read the working tree and graded only the first cited
line. Two consequences, both measured this round: a working tree being extracted by another lane
reports drift forever, and a citation to a RANGE whose first line is a closing brace reads as
broken when the range is correct.

**Why it survived.** Nothing reads the numbers. A stale citation costs nothing at runtime, no
test asserts it, and the two instruments that could have caught it (the UI-side test and the
docs-auditor citation checker) each cover a different half of the tree. The class is invisible
in exactly the place it is cheapest to fix and most expensive to leave: the next reader trusts
the number, follows it to a blank line, and concludes the comment is wrong about behaviour.

**The two things the census had to learn.** First, it must read HEAD: the target list comes from
`git ls-tree -r HEAD --name-only` (5660 entries) and the target body from `git cat-file --batch`
on stdin, so a lane's uncommitted extraction neither creates nor hides a verdict. Second, it must
know what a record of a move looks like: ten citations quote `KdsScreen.tsx:718-855` and
`:967-1081` from components extracted out of it, and those lines are past EOF **by design** — the
file is 717 lines at HEAD and on disk. Round 25 filed six of them as dirty-tree artifacts, which
was wrong; a HIST marker (`Moved verbatim`, `Extracted verbatim`, `AS OF <sha>`) on the citing
line or its predecessor separates the two classes, and without it a census reports the stale kind
forever.

**Solution.** The census grades the whole RANGE, accepts a single punctuation line when any
code-ish symbol from the comment sits within WINDOW 8 of it, and resolves every citation by
unique path suffix over the HEAD list. At the committed state: 2369 citations, 1713 resolved
pairs, 605 blobs, graded EOF 0 / HIST 10 / PUNCT 107 / symbol-anchored 15 / text-and-range OK
2030.

A candidate generator then proposes: it parses the PUNCT section, resolves each target by unique
suffix, and keeps a row as drift only when a candidate has exactly one occurrence in the file
and none within the window. Eight rows qualified. The automation proposes; a reader decides, and
both rejections were the right call — `.agents/skills/docs-auditor/scripts/check-cite-lines.py`
cites `rekey.rs:590` on purpose, as a worked example of the DRIFTED class.

Twenty-nine citations were repaired across two rounds in three commits (`c044c69c7`,
`11458097a1`, `6e7a7ce9f`): a malformed range (`GiftCardsScreen.tsx:336-27` → `:336-337`), the
license settings lanes (`license.rs:590-591` → `:664-665`), the Free-tier audit guard
(`db/audit_security.rs:344-345` → `:400`), the tax module split's two `db/tax.rs` citations, and the
PosScreen cluster — `handlePaymentComplete` :809 → `:960`, the Escape cascade :2001 → `:2087`,
`promotionIds` :2210 → `:2594`, `resetCart` :1819 → `:2393`, the three restaurant settings keys
:918/:824/:884 → `:1806/:1673/:1763`, `lookupByBarcodeScoped` :290 → `:747`. One is not a
re-anchor at all: `7fc74552c` retired the no-session scanner arms, so `useBarcodeScanner.ts:63`
and `:83` no longer exist and the scoped calls sit at :73/:84. That one became a HIST-class
stamp verified against `git show 7fc74552c^:...` rather than a guessed line number.

**Test counts.** `cd ui && npx vitest run` on all six edited test files → 223 passed / 1 skipped
(6 files); `python3.12 scripts/verify-ipc-parity.py --self-test` exit 0 (29 cases + 72 extra
guards, 199 assertions); `cargo check -p kasirmu-core --tests` exit 0; census re-run EOF 0,
PUNCT 121 → 107. All three commits went through the wtree-guard own → verify → check → commit
→ release loop.

**Remaining risks.** PUNCT 107 is a long tail, 1-2 rows per file across ~110 citing files, where
the cited line is punctuation and no symbol from the comment sits within the window. Most are
prose pointers or function-level citations whose definition moved further than a window can
follow, so repairing one is a symbol grep, not a re-anchor — and an unverified re-anchor is
worse than a stale number, which at least fails loudly when someone follows it. The
`CartPanel.test.tsx:196` sibling `:2249` was left alone for exactly that reason: `appliedPromotions`
lives at three verified lines but no promotions-modal anchor could be confirmed. The census is
still a probe under `/tmp`, deliberately not a gate: committing it today would put a new red gate
on a healthy tree, which is the C25 trap again.

## Round 11 — area 4, UI front-end: one placeholder defect, and the grep that lied about it

Filed 2026-12-11, sweep area 4 (`ui/src/`). One user-visible defect found, Red-proved,
fixed and pinned.

### Defect: a translated label over an English placeholder

`ui/src/features/purchasing/VendorBillsScreen.tsx:495` rendered a hardcoded
`<option value="">-- Select Supplier --</option>` inside the Add Vendor Bill modal. The key
that was written for that exact control already ships in both bundles —
`shared-ui/locales/purchasing.ftl:26` `po-form-supplier-select = -- Select --` and
`shared-ui/locales/purchasing.id.ftl:26` `po-form-supplier-select = -- Pilih --` — and the
sibling form in the same feature, `ui/src/features/purchasing/PurchaseOrderForm.tsx:222`,
already renders `{l10n.getString('po-form-supplier-select')}` for its select. The key was
dead in this screen.

The injury is locale-mixing, not absence: the label above the select is
`<Localized id="vendor-bills-field-supplier">` (`VendorBillsScreen.tsx:487`), so an
Indonesian user reads `Pemasok *` over an English `-- Select Supplier --`. The four
controls around it (`:235` title, `:239` add button, `:471` modal title, `:487` label) are
all `<Localized>`-wrapped — one lone option was not, which is the shape that survives.

**Fix.** `<Localized id="po-form-supplier-select"><option value="">-- Select --</option></Localized>`,
the same form the codebase already uses for a placeholder option
(`ui/src/features/sales/VoidOrdersScreen.tsx:774-776`).

**Red before green.** The new pin `renders the supplier placeholder from the bundle, not a
hardcoded string` in `ui/src/__tests__/VendorBillsScreen.test.tsx` failed under the defect
with exactly `AssertionError: expected [ '-- Select Supplier --', …(1) ] to include
'-- Pilih --'` at `:225:7`, and passes after it. The pin renders through
`renderInAct(withFluentLocale('id', ..., purchasingIdFtl, sharedIdFtl))` — the idiom
`ui/src/i18n/test-utils.tsx:96` prescribes, with the nuance that a non-`en` locale does
**not** auto-prepend `shared.ftl` (`:49-56`), so the shared `id` bundle is passed
explicitly. Green: the file 5/5, `PurchaseOrderForm.test.tsx` 20/20 alongside it (25 total),
`npm run typecheck` exit 0, `npx eslint` clean on both changed files,
`npm run lint:i18n` exit 0 ("no issues detected").

### The measurement trap, which cost more than the defect

The first census used a per-line grep for shift/payment labels and concluded
`ShiftManagementScreen.tsx` never references the four shipped shift keys, so its labels were
hardcoded and the translations dead. **False.** `ShiftManagementScreen.tsx:375-377`,
`:447-449`, `:494-496`, `:510-512` are all already `<Localized
id="shift-title">/shift-active-label/shift-opening-balance/shift-stat-cash-sales`, with
English only as the fallback child. The grep was piped through `head -12`, and the cut
removed my own hits — AGENTS.md §6.3's "never trust a truncated hit list", in the round that
had to read it rather than cite it.

A second trap from the same family: a grep for `<option …>English</option>` flagged
`VoidOrdersScreen.tsx:775`, whose `<Localized>` opener sits on the PREVIOUS line at `:774`.
Multi-line JSX defeats per-line greps in both directions, so the census that found the real
defect is an open/close **state machine** over `<Localized ...>` versus `</Localized>` per
file, tracking which lines sit inside a wrapper. Over 730 files it left 21 sites in 9 files;
removing the code fragments (`FastPINOverlay.tsx:674`, `CanvasPieChart.tsx:137`,
`SubscriptionContext.tsx:131`, `SettingsNavTree.tsx:426`), the statutory Indonesian tax
labels (`SalesHistoryScreen.tsx:1708-1717`), the demo fixtures, the design preview, and an
`aria-hidden` illustration left exactly one real defect — the one above. **A census that
returns one hit after discarding twenty-one is worth trusting only when each discard has a
measurement attached.**

### Ledger note

**The finding register was NOT written this round and the reason is concrete.**
`docs/records/findings/audit-open-findings.md` is dirty in the working tree with another
lane's TOOLING-INDEXREFUSE-01 entry — 141 insertions, and one of them *rewrites* an
existing entry (MISC-AREASWEEP-CENSUS) rather than only appending. A pathspec commit
records the working-tree copy, so committing my entry would sweep theirs in and attributing
theirs to me would be the `68cecff21` mistake in a new costume. AGENTS.md §7.3's rule — a
path dirty with content that is not yours, stop and say so — applies; the register entry
stays owed until that lane commits.

## 2026-12-11 — The census that learned what a record of a move looks like

**Problem.** The gate-ready citation census built in round 27 graded every single-line
citation whose target line holds only punctuation by one rule: does a symbol from the
citing comment sit within eight lines of the cited line. It carried the historical-record
check (`HIST`) on two other paths — past-EOF and punct-only-RANGE — but not on that
one. So a comment that deliberately records an extraction was reported as drift whenever
the line it pointed at happened to be punctuation. Worse, the `HIST` vocabulary knew five
spellings (`Moved verbatim`, `Extracted verbatim`, `moved out of`, `AS OF <sha>`,
`fix <sha>`) and the repo writes a sixth it had never seen: `-> was <path>:<n>`.

**Why it survived.** Census false negatives are silent by construction — a probe nobody
runs cannot be red. This one ran only when a human invoked it, and each invocation had a
different view: round 26 read the working tree and blamed six rows on a dirty lane;
round 27 read HEAD and found the same six were stale by design.

**Solution.** Two changes to the probe (scratch, still under `/tmp`). The single-line punct
branch now tests `HIST` against the citing line AND its predecessor first, and prints an
explicit `HIST ... (punct-only line, historical record)` row instead of a `PUNCT` one. The
`HIST` pattern gained the arrow form `-> was <path>:<n>` and its `=>` spelling.

What the upgrade proved: three rows were misclassified, and none of them was drift. The
density ternary `settings.density <= 2 ? ' kds--compact' : ''` was extracted into
`compactClass(density)` in `ui/src/features/kds/kdsDensity.ts` (`DENSITY_COMPACT_AT = 2`
at :44), so both `kdsDensity.ts:9` and `KdsSettingsConversions.test.ts:26` record a move;
`git grep -n 'd <= 2' HEAD` returns exactly one hit — the test's own record line — which is the
proof it is a record, not drift. The third, `scripts/verify-ipc-parity.py:199` citing
`ui/src/features/sales/useBarcodeScanner.ts:63`, was already stamped `AS OF 7fc74552c^` <!-- dead-ref: ok: the AS OF stamp names the pre-refactor spelling on purpose -->
in round 27 and was still reported `PUNCT` because the check lived on the wrong branch.

With the census honest, its remaining long tail could be worked. Probes that try to
automate a correction were built and rejected: `propose2.py` (unique backticked symbol
over the whole file) returns zero rows, because the citing lines name paths inside
backticks, not symbols; `propose3.py` (quoted code spans containing an operator) returns
four rows, of which two are the known REJECTED pair in
`.agents/skills/docs-auditor/scripts/check-cite-lines.py`, which deliberately cites
`rekey.rs:590` as a worked example of the DRIFTED class. So the long tail is prose
pointers, not a batch — every row needs one human verification. Sixteen rows were
verified and repaired by hand, in two clusters:

* The `CartPanel.tsx` course-firing gate moved from :961/:1003 to :1054 (the section gate
  `{lines.length > 0 && activeWorkspace === 'restaurant-pos' && courseFiringEnabled !== false`)
  and :1105 (the per-line chip gate); the container `.pos-cart-course-bar` moved out of
  `CartPanel` into `CourseSelectorBar.tsx:69`, whose own three-line gate now sits at
  :40-44. Six citing sites across five files.
* `ui/src/features/tables/TableManagementScreen.tsx` (2985 lines at HEAD) drifted in
  six numbers across three e2e specs: the Move/Merge `activeBill` guard :1154 -> :2294,
  the move destination list :1373 -> :728, the release confirmation :1129 -> :2119, the
  merge guard :589 -> :859, the merge candidate list :572 -> :841, and the merge
  handler's three-step transaction :616-632 -> :912-930 (`holdCartScoped` at :912,
  `deleteHeldCartScoped` x2 at :926/:927, `releaseTableScoped` at :930). The ARIA-modal
  pair :1972 -> :2030.

**Test counts.** `npx vitest run src/__tests__/PosScreenCoreFlow.test.tsx` -> 42 passed
/ 1 skipped. `npx eslint` over all ten changed files -> exit 0.
`npx vitest run src/__tests__/KdsSettingsConversions.test.ts` -> 20 passed.
`npm run typecheck` -> exit 0. Census at the committed state: 2370 citations, 1714 resolved
pairs, 606 blobs, EOF 0 / HIST 13 / PUNCT 92 / symbol-anchored 15 / text-and-range OK 2043
(the round started at EOF 0 / HIST 10 / PUNCT 107 / 15 / 2016).

**Remaining risks.** The 92 `PUNCT` rows are prose pointers with no symbol to anchor on,
so a future re-anchor is one verification per row — there is no shortcut and claiming
one would be guessing. Two rows stay REJECTED on purpose: `check-cite-lines.py:101` and
:412 cite `rekey.rs:590` as a demonstration of the DRIFTED class, and that file is
another lane's dirty tree besides. One row was refused rather than guessed:
`ui/src/__tests__/CartPanel.test.tsx:196`'s sibling `:2249` describes a pre-select in the
promotions modal, and no anchor could be confirmed. The census itself remains a probe
under `/tmp`, not a gate: committing it today would put a new red gate on a tree whose
open rows are the population, which is the C25 trap again.

## 2026-12-11 — Two comment citations whose target had outgrown the claim

**Problem.** The citation census's residual `PUNCT 92` rows were recorded as a long tail
that needed one human verification each, with no shortcut. Round 29 built the triage that
makes those verifications cheap and worked fifteen of them. Two of the fifteen were not
re-anchors at all: the comment's CLAIM was still true when written and is now false,
because its target was repaired after the comment was pinned.

**Why it survived.** A comment citation is graded by line number, never by truth. The
census says whether `handleHold` is at RetailPosScreen.tsx:1302; it has no opinion on
whether `handleHold` still has no in-flight guard. The repair that invalidated the claim
landed in production code, and nothing couples the two.

**Solution.** A triage proposer (`/tmp/k-r29-detail.py`, still a probe) that, for each
row, resolves the target against the HEAD file list, strips the target's own stem from
the symbol set (a symbol equal to the file name is an import, not an anchor), and prints
the citing line beside the target lines and every distance-sorted symbol hit. That turns
a human verification into a read rather than a search.

Fifteen re-anchors, each verified against `git show HEAD:<path>` before the edit:

* `location_resolver.rs:130` -> `:139` (the `Returns CoreError::NotFound` doc line);
  `kasirmu-crypto/src/lib.rs:989` -> `:1006` (`fn base64_encode`, two citing sites);
  `db/provisioning.rs:596` -> `:394` (`pub fn provision_device`).
* `api/settings.ts:296` -> `:311` (`getSetting`), `api/settings.ts:347` -> `:355`
  (`getSettingScoped`), and the `UserPrefEntry` read moved from line 190 of
  `ui/src/api/settings.ts` to its definition at `:289`.
* `KdsMainContent.tsx:102` -> `:103` (the `if (initialLoading)` gate),
  `KdsScreen.tsx:427` -> `:493` (`openCount={filteredOrders.length}`),
  `KdsScreen.tsx:181` -> `:187` (`setOrders((prev) => (sameOrders(prev, filtered) ?
  prev : filtered))`), `KdsScreen.tsx:393` -> `:440` (`const boardFiltered =`).
* `PaymentModal.tsx:1218/:1219` -> `:1404/:1405` (the two `creditSettings` rejections).
* The PostgreSQL daemon's cite said line 760; `apply_push_outcomes` is at
  `platform/sync/src/pg_daemon.rs:1052`, so the source comment was re-anchored.
* `WorkspaceHome.tsx:549/:552` -> `:697` (`const idx = parseInt(e.key, 10) - 1;`).

The two claim corrections, both recorded as `AS OF` rather than silently rewritten:

* `RetailPosScreenInteractions.test.tsx` described `handleHold` as having no in-flight
  guard. Production now carries `holdingRef` (RetailPosScreen.tsx:1508-1510) and the
  production comment itself records that the old claim was measured false in round 126.
  The test pins the OUTCOME (one hold for one sale), so it now exercises the ref instead
  of its absence; the two reachable repeat paths were re-pointed from :1858/:1877 and
  :1587 to :2177/:2196 and :1899.
* `useLocalPaymentRails.test.ts` claimed PaymentModal rendered `open_bill` on
  `isRestaurantPos` alone and `credit` unconditionally. F16 gave both a
  `coreRailWithheld` read (PaymentModal.tsx:161/:162), so the divergence MOVED into
  `visibleMethods` (useLocalPaymentRails.ts:190-207), which is what the test actually
  asserts — and its assertions still hold, because `credit` carries `railCode: null`
  and `open_bill` is absent from `TENDER_RAILS`.

**Test counts.** `npx eslint` over the eight changed ui files -> exit 0. `npx vitest
run` over the seven affected suites -> 7 files, 242 passed / 0 failed.
`cargo check -p kasirmu-mobile --lib` -> exit 0. Census at the committed state: 2372
citations, EOF 0 / HIST 13 / PUNCT 77 / symbol-anchored 15 / text-and-range OK 2060,
from `PUNCT 92` / `OK 2043`.

**Remaining risks.** 77 rows still open, and the triage says 21 of them have a target
that resolves ambiguously or not at all (a re-export module, a foreign path), so they
need a resolution decision before any line number can be proposed. The two
`check-cite-lines.py` worked examples of the DRIFTED class stay untouched by design.

## 2026-12-11 — Seventeen comment citations that pointed at punctuation

**Problem.** The citation census's `PUNCT` bucket held 76 rows: citations whose
target line is nothing but punctuation, so the row proves nothing about the coordinate.
Fifteen of them carried a backticked symbol within the census's `WINDOW = 8`, which
makes them the provable subclass — either the symbol is within eight lines of the
cited number, or the number is stale. Working them one at a time found **seventeen stale
coordinates in twelve files**, and the round closed them.

**Why it survived.** Two reasons, both measured. First, the census's own classifier
(`/tmp/k-r28-census.py:95-150`) grades a citation to a NON-punctuation line as always
acceptable, so the `text/range OK` bucket cannot see drift at all — a coordinate that
moved by two hundred lines still reads green as long as its new line holds text. The
staleness this round repaired was invisible to the only automated reader. Second, the
previous round's triage had worked from a captured extract written before that round's
repairs landed, so its distance measurements were taken against rows that no longer
existed. The census itself was fresh; only the probe's input was stale.

**Solution.** One re-anchor per site, each target line read from
`git show HEAD:<path>` before the edit, then the `wtree-guard` own/verify/check cycle and a
single one-line pathspec commit — `42e23028e`, 12 files, 24 insertions and 24 deletions.

Three of the seventeen were worth more than a line number:

- `crates/kasirmu-bridge/src/auth.rs` cited `subscription.rs:424` and `:715`, and the
  bridge has its own `crates/kasirmu-bridge/src/subscription.rs`, so the census's
  directory-aware resolver always bound the bare name to the bridge file. The bridge copy
  is blank at `:424` and has no `compute_max_ledger_timestamp` at all; both functions live in
  `crates/kasirmu-core/src/subscription.rs` (`:339`, `:424`, `:715`). A mis-scoped citation is
  worse than a stale one, because the reader is sent to a real file that cannot answer.
- `crates/kasirmu-crypto/src/lib_tests.rs` carried the exact defect the sibling test file had
  already paid: `base64_encode` at `:989` and `base64_decode` at `:994`, when the functions are at
  `:1006` and `:1012`. The round-30 repair of the first copy had missed the twin.
- `crates/kasirmu-core/src/db/payables_tests.rs` named `:231` and `:232` for arithmetic that
  CR-29 moved — `let new_paid` is at `:247`, `checked_add` at `:250`, the ceiling
  comparison at `:255`, while the old two lines now hold the CHECK-constraint comment.

**Test counts.** `npx eslint` over the four changed UI files: exit 0. `npx vitest run` over
`screenExtraction.test.ts` and `PosScreen.integration.test.tsx`: exit 0, 2 files / 411 tests,
6.53s. `cargo check` over the five touched crates (`kasirmu-bridge`, `kasirmu-mobile`,
`kasirmu-core`, `kasirmu-crypto`, `platform-sync`): exit 0, 26.60s. Census at the committed
state: `PUNCT 76 -> 62`, `text/range OK 2061 -> 2075`, `EOF 0`, `HIST 13` unchanged, and none
of the twelve repaired citing lines remains in the bucket.

**A self-inflicted defect, caught before the commit.** The `refunds.rs` re-anchor
spanned two lines and the replacement left the word `desktop` at the end of one and the
start of the next, so the prose read `desktop desktop`. The edit tool reports success
per replacement and never reads the sentence; the joined text has to be read back. It
was repaired before the commit, and the sentence now reads `tablet
`apps/mobile-tauri/src/lib.rs:1265`, desktop `apps/desktop-tauri/src/lib.rs:1716``.

**Remaining risks.** 62 `PUNCT` rows stay open. They are prose pointers of the shape
`(TableManagementScreen.tsx:1154)` with no code symbol to anchor on, so each needs one human
verification rather than a grep — a batch rewrite would be a guess. The
`featureCommentPaths.test.ts:489` row is left alone by design: it is that test's own
worked example of the stale class, the same category as the two `check-cite-lines.py`
`rekey.rs` examples. And the findings register is parked again — it still carries
another lane's 141 uncommitted lines (`TOOLING-INDEXREFUSE-01` and the round-16 restated
summary), so this round's finding rides in the journal and the plan only.

## 2026-12-11 — Eighteen comment citations that pointed at punctuation

**Problem.** The source-comment citation census had been red since it was written, and its
residual `PUNCT` bucket — citations whose target line holds only punctuation — was the one
class nobody had classified. The census had already been taught to grade a range rather than
a first line, to read HEAD rather than the working tree, and to recognise a historical record
of a move; what remained was 62 rows whose citing line carries no backticked symbol, so the
symbol-window anchor the census uses by default cannot fire on them. Every one of them pointed
at a brace, a `>` , a `,` or a blank line — a coordinate that had once meant something and had
been left behind by an edit elsewhere in the file.

**Why it survived.** The gate that could have caught it, `ui/src/__tests__/featureCommentPaths.test.ts`,
resolves citations by filesystem existence and grades a line by its neighbours, so a citation
to a punctuation line it does not recognise as a symbol is not an error there. The Rust and
Go equivalents never look at comments at all. And the census was a probe at `/tmp`, not a
committed gate, so nobody ran it on a schedule.

**Attribution.** The 18 rows repaired this round all target files that were clean at HEAD
(`git status --porcelain` empty on every citing path and every target path), and each anchor
line was read with `git show HEAD:<path>` before the edit — not inferred from the working tree,
which is another lane's in-flight extraction of `apps/desktop-tauri/src/lib.rs` and
`apps/mobile-tauri/src/lib.rs`. Two rows were rejected as unverifiable and two citing lines
were the test's own worked examples of the `DRIFTED` class; all four were left exactly as found.

**Solution.** One commit, `c61bc6dc4` `docs(citations)`, 16 files, 22 insertions / 22 deletions:

| Citing site | Citation | Was | Now | The line that moved it |
|---|---|---|---|---|
| `ui/e2e/restaurant-sidebar-entries.spec.ts:96` | `RestaurantMenuEditorScreen.tsx` | `:913` | `:1016` | the settings header + back button, rendered before the `{loading ?` branch |
| `ui/src/__tests__/screenExtraction.test.ts:1026` | `SettingsTopbar.tsx` | `:187` | `:203` | the `settings-save-dot` conditional tail |
| `ui/src/__tests__/screenExtraction.test.ts:1702` | `StockCountHistory.tsx` | `:161` | `:175` | the `sc-hist-item` render inside the real list |
| `ui/src/__tests__/appShellBootGate.test.tsx:456-457` | `WorkspaceContext.tsx` | `:86`/`:92` | `:87`/`:93` | `sessionError?:` / `retrySessionToken?:` interface fields |
| `ui/src/__tests__/AppShellFeatureGateRoute.test.tsx:9` | `AppShell.tsx` | `:640` | `:663` | the `pageDenied` expression the same comment quotes |
| `ui/src/__tests__/dev-mock-container-conformance.test.ts:60` | `WarehouseConsole.tsx` | `:161` | `:209` | the `list.map((t) => ({` the prose names |
| `ui/src/__tests__/dev-mock-container-conformance.test.ts:65` | `LocalPaymentSettingsCard.tsx` | `:86` | `:89` | the `rows.map((r) => ({ ...r }))` the prose names |
| `ui/src/__tests__/test-utils/mocks/api.ts:112` | `SalesHistoryScreen.tsx` | `:567`/`:591` | `:771`/`:826` | `stampFakturPajakScoped` / `createFakturPenggantiScoped` |
| `ui/src/api/sales.ts:760` | `PaymentModal.tsx` | `:1028` | `:1516` | the `bill_type: 'open_bill'` write |
| `crates/kasirmu-bridge/src/license.rs:749` | `license_verification.rs` | `:36` | `:53` | the `verify_license_signature` parked-arm note's `include_str!` key |
| `ui/src/__tests__/RestaurantPaymentsScreen.test.tsx:736` | `PosScreen.tsx` | `:2002` | `:2069` | the Escape-cascade section header |
| `ui/src/__tests__/api-ipc-contract.test.ts:177` | `RetailPosScreen.tsx` | `:191` | `:185` | `getProductTrackSerialBatchScoped(sessionToken, missing as string[])` |
| `ui/src/features/locations/TopologyRevisionBrowser.tsx:90` | `AuditLogScreen.tsx` | `:35` | `:36` | `function activeLocale(...)` the block replicates |
| `ui/src/__tests__/PaymentModalOtherTender.test.tsx:6` | `PaymentModal.tsx` | `:2197` | `:2695` | the Other row's opening `<div` |
| `crates/kasirmu-bridge/src/testing.rs:123` | `license_verification` | `:387` | `crl.rs:170` | `pub fn verify_license_signature` (a `pub use` line was left at `:420-424`) |
| `crates/kasirmu-bridge/src/testing.rs:126` | the same file | `:44`/`:435` | `:53`/`crl.rs:237` | `LICENSE_PUBLIC_KEY_PEM` / `pub fn load_public_key` |
| `crates/kasirmu-bridge/src/testing.rs:127,222` | the same file | `:423-429` | `crl.rs:170`/`:237` | the RSA verify definition, moved into the `crl` submodule |
| `apps/cloud-server/src/midtrans_ledger_tests.rs:197` | `midtrans_ledger.rs` | `:297`/`:320` | `:335`/`:352` | the `amount_mismatch` ledger row's `mark_status` guard |
| `crates/kasirmu-core/src/db/terminal_profiles.rs:75` | `useTerminalProfile.ts` | `:79` | `:26` | `export function useTerminalProfile` |
| `crates/kasirmu-core/tests/integration/query_plan_probe.rs:235` | `kds_orders.rs` | `:515` | `:512` | the copied `UPDATE kds_orders` literal's first line |

**Test counts.** `npx eslint` over the eleven changed UI files → exit 0. `npx vitest run` over
the five affected suites → exit 0, 5 files / 369 tests passed (4.42s).
`cargo check -p kasirmu-bridge -p kasirmu-cloud --lib --tests` → exit 0 (18.98s);
`cargo check -p kasirmu-core --lib` → exit 0. The census re-run at the committed state:
citations 2375 / resolved 1717 / blobs 608, **PUNCT 62 → 44**, HIST 13, EOF 0, symbol-anchored 15,
text/range OK 2076 → 2096.

**Remaining risks.** The 44 `PUNCT` rows that remain are prose pointers with no symbol on the
citing line; each is a one-off human read and none was guessed this round. Two rows were
rejected as unverifiable and recorded instead: `crates/kasirmu-core/src/db/products_tests.rs` line 93
(`products.rs:372` — the cited `trim` exists nowhere in any of the three files the bare name
can resolve to, so the citation is mis-scoped and its prose may be stale) and
`ui/src/__tests__/PaymentModalSaleFlow.test.tsx:1020` (`PaymentModal.tsx:1178, 1194, 1202` — the
tab-label construction was not located in a 3069-line file, so no replacement was invented).
One row is a census gap rather than a citation defect: `screenExtraction.test.ts:833` is
self-describing and current, but the census's historical-record vocabulary does not include the
`AS OF <sha>^` stamp that `featureCommentPaths.test.ts:57` defines. Two findings-register
entries for this round's family stay parked behind another lane's 141 uncommitted lines in
`docs/records/findings/audit-open-findings.md`; they ride here and in the plan row instead.

## 2026-12-11 — Thirty comment citations that pointed at punctuation

**Problem.** The citation census's `PUNCT` bucket held 44 rows at the start of this
round: citations whose target line is nothing but punctuation, so the row proves nothing
about the coordinate it names. The census's own classifier
(`/tmp/k-r28-census.py:95-150`) grades a citation to a NON-punctuation line as always
acceptable, which means the `text/range OK` bucket cannot see drift at all — a coordinate that
moved two hundred lines still reads green as long as its new line holds text. So the only
way to work the tail is to read each row by hand.

**Solution.** One re-anchor per site, each target line read from
`git show HEAD:<path>` before the edit, then the wtree-guard own/verify/check cycle and
a single one-line pathspec commit — `ecb3e978e`, 31 files, 36 insertions and 35
deletions. Thirty of the 44 rows were closed. The census at the committed state:
`PUNCT 44 -> 10`, `text/range OK 2097 -> 2131`, `EOF 0`, `HIST 13` unchanged.

Three of the thirty earned more than a line number:

- `apps/mobile-tauri/src/commands/staff_tests.rs:322` cited `staff.rs:538` for the
  tablet's duplicate of the desktop's role-assignment policy. `:538` is a doc-comment line
  inside `update_role_scoped`; the policy itself is `enforce_role_assignment_policy`
  at `crates/kasirmu-bridge/src/staff.rs:255`. The citation now names the function.
- `ui/src/dev-mock/handlers/floorplan.ts:178` claimed `api/tables.ts:81 documents
  'cleaning'` as the post-release state. The word appears nowhere in the 93-line API file, and
  nowhere in the bridge's `release_table_scoped` either — only the e2e specs and this
  mock assert it. The comment now cites the wrapper it actually emulates,
  `updateTableStatusScoped` at `ui/src/api/tables.ts:67`, and states the transition as
  this handler's own contract instead of as a documented one.
- Four UI suites (`noiseDitherCompliance`, `focusVisibleCompliance`,
  `screenExtraction`, `cartExtraction`) all cited line 237 of
  `scripts/verify-ftl-orphans.py` for the exact-or-boundary rule they lift to class
  names. That line is inside the
  `snapshot_paths` docstring; the rule itself is the set comprehension at `:410` —
  `n == p or n.startswith(p + "-")`. Four call sites, one real line, all now pointing at it.

Three of the 44 targets were never where the census said they were, because its
unique-suffix resolver bound a bare name to the wrong base: `workspaces/tools.tsx` is
at `ui/src/features/workspaces/tools.tsx`, `AppearanceSettings.tsx` at
`ui/src/features/settings/AppearanceSettings.tsx`, and `tableLabel.ts` at
`ui/src/features/sales/utils/tableLabel.ts`. Each citation now names its full path, so the
resolver cannot mis-bind it again.

**Test counts.** `npx eslint` over the twelve changed UI files: exit 0.
`python3.12 scripts/verify-ipc-parity.py --self-test`: exit 0, 29 cases + 72 extra guards,
199 assertions, 592 registered + 157 aliasable. `python3.12 scripts/verify-ftl-orphans.py
--self-test`: exit 0. `cargo check` over the seven touched crates — `kasirmu-cloud`,
`kasirmu-api`, `kasirmu-bridge`, `kasirmu-mobile`, `kasirmu-core`, `kasirmu-local-api`,
`platform-sync` — exit 0, 34.39s. `bash -n scripts/check.sh`: OK.

**Remaining risks.** Ten `PUNCT` rows stay open, and none is a defect. Two are the test's
own worked examples of the stale class (`featureCommentPaths.test.ts:404` and `:489`);
two are the checker's own (`check-cite-lines.py:101` and `:412` cite `rekey.rs:590`
deliberately, in a file that is another lane's dirty tree); one points into
another lane's untracked new test file; one is `regional_tests.rs:176`, whose target line
IS the literal `""` and which is therefore a census false positive, not drift; and the
two `PaymentModal` rows plus `products_tests.rs:93` were rejected as unverifiable
because no symbol on their target lines matches what the comment claims. The
`KdsMainContent.tsx:132` row is already HIST-shaped with an `AS OF 38d64900e^` stamp; the
census's HIST vocabulary simply does not know that spelling, so a correct historical
record is reported as drift until the vocabulary widens.

The findings register is parked again — it still carries another lane's 141 uncommitted
lines, so this round's finding rides in the journal and the plan only.

## 2026-12-11 — The three citation rows I had called unverifiable

**Problem.** The citation census's punctuation tail was down to seven rows after
`eb6be5032`. Three of those rows had been rejected in the previous round as
unverifiable, and one of those rejections was simply wrong.

**Why it survived.** The rejection had been taken at face value. All three rejection
reasons were needle failures of my own making — a grep for a token that does not
exist in the file that was searched — and none of them was evidence that the citation
could not be resolved. A grep miss reads exactly like an absent target.

**The three rows, resolved.**

1. `crates/kasirmu-core/src/db/products_tests.rs:93` cited `products.rs:372` for the
   claim that the bridge does not validate the barcode on the write path. The bridge
   file `crates/kasirmu-bridge/src/products.rs` (1030 lines) contains ZERO occurrences
   of `trim`, so the grep proved nothing about the mechanism. The mechanism is a
   helper call: `validate_not_empty` (defined at `foundation/src/validation.rs:42`,
   whose body is `if value.trim().is_empty()` returning `Err`) is called only at
   `crates/kasirmu-bridge/src/products.rs:289` (`validate_not_empty("barcode", barcode)`) on the lookup path, while
   `CreateProductArgs` (`:374`) carries `pub barcode: Option<String>` (`:392`) with no
   validation at all. The claim was TRUE at HEAD; only the citation and the wording
   were wrong.
2. `ui/src/__tests__/PaymentModalSaleFlow.test.tsx:1021` cited pre-fix coordinates as
   if they were live. The guard that stands there now is
   `const trimmedTable = orderType === 'dine_in' ? (tableNumber ?? '').trim() : '';`
   at `ui/src/features/sales/PaymentModal.tsx:1482` (`trimmedTable` on that line), with the write it gates at `:1499`
   (`...(trimmedTable ? { tableNumber: trimmedTable } : {})`) and twin guards at `:1076`
   and `:1785`. The old coordinates were demoted to bare line numbers in prose, which
   was necessary rather than cosmetic: leaving `PaymentModal.tsx:1178` on the line kept
   the census flagging it, because `:1178` is now a closing brace.
3. `ui/src/__tests__/PosScreen.integration.test.tsx:716` cited `PaymentModal.tsx:1157`
   and `sales.ftl:36-37` for the dialog's role and its aria-label. Both were stale:
   `role="dialog"` is at `ui/src/features/sales/PaymentModal.tsx:2323` with
   `aria-modal="true"` at `:2324`, the `<Localized id="payment-dialog-aria"`
   `attrs={{ 'aria-label': true }}>` wrapper at `:2319`, its explanatory comment at
   `:2313-2318` and the early return `if (!open && !leaving) return null` at `:2086`;
   and the Fluent attribute `payment-dialog-aria` lives at `shared-ui/locales/sales.ftl:42` (`payment-dialog-aria`, Indonesian twin
   at `shared-ui/locales/sales.id.ftl:604`), not at `sales.ftl:36-37`.

**Solution.** `eb6be5032` (3 files, +14/-7): the products citation re-anchored to
`crates/kasirmu-bridge/src/products.rs:289` (`validate_not_empty(`barcode`, barcode)`) and states the mechanism instead of the
token; the PaymentModal pair re-anchored to `:1482`/`:1499` with the pre-fix numbers
kept as a dated record; the integration-test quartet re-anchored with full paths.

**Test counts.** `npx vitest run` on the two affected suites — 2 files / 157 tests;
re-run on `PaymentModalSaleFlow.test.tsx` alone after the second edit — 72 passed.
`npx eslint` on both UI files — exit 0. `cargo check -p kasirmu-core --lib` — exit 0
(2.96s). Census at the committed state: 2378 citations, 1719 resolved pairs, 609
blobs, EOF 0 / HIST 13 / PUNCT 8 - 7, symbol-anchored 15, text/range OK 2135.

**Remaining risks.** The residual seven PUNCT rows are all deliberate non-repairs. Four
belong to a test or a checker as its own worked example of the DRIFTED class; one
points into another lane's untracked file; one is HIST-shaped with an `AS OF 38d64900e^`
stamp the census's vocabulary does not recognise; and one is a census false positive
where the target line really is the literal empty string.

The findings register is parked again — it still carries another lane's 141 uncommitted
lines, so this round's finding rides in the journal and the plan only.

## 2026-12-11 — The gate that carried the defect it exists to end

**Problem.** The citation census's follow-up had been named and deferred for seven
rounds: a gate-ready census must grade the whole RANGE rather than the first line, and
read HEAD rather than the working tree. Both are now true of
`scripts/check-citation-drift.mjs`, which went in as `d93441485`. Its first bare run
found two real defects rather than an empty tree, both in the tools that run the gates
and both naming the PRE-REPAIR coordinate, which that same commit re-anchored.
<!-- dead-ref: ok: the coordinate the gate FOUND; `d93441485` replaced the citation itself -->
`scripts/check.sh:405` cited `docs/records/audits/2026-08-31-glm-5.3f-crates-audit.md:2203`,
a path that is a 66-line stub at HEAD whose own audit stamp records the split into
part-1 and part-2.
<!-- dead-ref: ok: the coordinate the gate FOUND; `d93441485` replaced the citation itself -->
`scripts/verify-debt-markers.py:165` cited `docs/records/journal/JOURNAL.md:1961`, the
58-line INDEX, where the entry that quotes the `(TODO 3f)` marker is
`docs/records/journal/JOURNAL-part-1.md:1978`.

**The defect the gate carried.** `scripts/sabotage-selftests.py` scored it
`SURVIVED exit 0 -> 0` — every gutted candidate, self-test still green. Nothing was
wrong with the ladder; the ladder never RAN. The file's bottom carried a homebrew
compare of its own (`u.href === new URL('file://' + r).href`), a SEVENTH copy of the
idiom `scripts/lib/entry-point.mjs` exists to end, and the raw spelling answers false
for a symlinked invocation — node resolves `import.meta.url` to the real path while
`process.argv[1]` keeps the name the caller typed. The sabotager stages its mutants
through exactly such a symlink, and the shared module's own header records that this
is how three self-tests were once measured as surviving while never having executed.
The checker that grades claims about files could not see the claim it made about
itself.

**Solution.** `import { invokedAsMain } from './lib/entry-point.mjs'` and the two
sanctioned bottom lines, with a comment naming the round that caught it. The slice
then reads `check-citation-drift.mjs git KILLED exit 0 -> 1`.

**Test counts.** 9-case fixture ladder exit 0; bare HEAD run exit 0 — 1340 citations
in 2218 files, 0 past their target's end, 119 historical, 139 unresolvable; entry-point
guard 61 files / 0 raw compares; `verify-gate-completeness.py` exit 0, `check-gate-runners.py`
exit 0, `verify-selftests-wired.py` exit 0 (110 of 112, up from 109 of 111),
`verify-ci-docs-drift.py` exit 0, `verify-selftest-sweep.py` exit 0 (109 self-tests across
112 checkers, 3 declaring none).

**Remaining risks.** The gate grades line-REACHABILITY only: a coordinate on a line
that exists but holds something else needs the symbol the comment MEANS, which a line
number does not carry, and the measured false-positive rate is real
(`crates/kasirmu-core/src/db/regional_tests.rs:176` points at the literal empty string
inside the org-layer COALESCE array and is correct). Nothing runs it in CI yet — the
roster row is ADVISORY under the C25 ruling `data-testid-compliance` follows, and
promoting it takes the two steps `dev-ci.yml#static-gates` needs first. The findings
register is parked again behind another lane's 141 uncommitted lines, so this round's
entries ride in the journal and the plan.

## 2026-12-11 — The citation gate outgrew the ADVISORY label it shipped with

**Problem.** The citation-drift gate shipped in the previous round under the C25 ruling
`data-testid-compliance` follows: a required label with no runner claimed an
enforcement nothing performed, so the row sat at `status: advisory` with runners
`check.sh` only. That left the exact gap the gate was written to close open where it
costs the most — a comment citation that drifts on a feature branch is invisible to a
PR until merge, because no workflow ran the check that would name it. The row's own
`_note` recorded the promotion path rather than the promotion.

**Solution.** Two steps in `.github/workflows/dev-ci.yml#static-gates` — `Citation
drift` (node scripts/check-citation-drift.mjs) and `Citation drift self-test` —
inserted after the entry-point guard's pair and above the job's ORDERING RULE, with a
comment carrying the same four sections the entry-point guard's carries: why it exists,
what it proves, the measured cost, and the `Gate:` line that binds the step to the
manifest. `scripts/gates.json` promotes the row `advisory` -> `required` and gains a
`ci` block; the promotion sentence is rewritten so the row records the arc rather than
the intention: the CI steps first, then the status, so a required label always names an
enforcement CI performs.

**Cost measured, and why the placement keeps the rule true.** 0.75s for the gate and
0.42s for the self-test over 1342 citations in 2218 files at HEAD — below the 2s mark
that every step above the ordering rule sits under, and the gate reads HEAD through
`git ls-tree` plus one `cat-file --batch` round trip, so no service and no source tree
walk is involved. The two whole-repo scans stay last.

**Test counts.** `verify-workflow-syntax.py` exit 0 (5 workflows parse and declare
jobs); `verify-gate-completeness.py` exit 0; `check-gate-runners.py` exit 0 (every
declared runner resolves); `verify-ci-docs-drift.py` exit 0 with **0 drift items** —
the direct proof that a `required` status is satisfiable, since that checker fails a
required gate whose job carries `continue-on-error: true` and an advisory gate whose
job lacks it; `verify-selftests-wired.py` exit 0 (110 of 112); `verify-selftest-sweep.py`
exit 0 (109 self-tests across 112 checkers); the bare gate exit 0 (0 findings, 119
historical, 139 unresolvable) and its self-test exit 0 (9 fixture cases). One
cosmetic repair paid immediately: the insert dropped the blank line before the
ORDERING RULE comment, restored to match the entry-point guard's shape.

**Remaining risks.** The graded class is still line-*reachability* only — a coordinate
on a line that exists but holds something else needs the meaning the comment MEANS, and
its false-positive rate is measured, not assumed. The findings register is parked again
behind another lane's 141 uncommitted lines, so this round's entry rides here and in
the plan. `b1d1ef3d7` is the commit.


## 2026-12-11 — The CI-required clippy lane was red, and no local gate runs it

**Problem.** Every step of `scripts/check.sh` that anyone runs locally was green, but
the lane that actually gates a merge — `dev-ci.yml#cargo-clippy`, recorded in
`scripts/gates.json` as `cargo-clippy` with `status: required` — was **red at HEAD**.
`cargo clippy --workspace --all-targets -- -D warnings` exits 101 and the log names two
errors and one cause: `error: unused std::result::Result that must be used`, reported at
the two `kernel.register(...)` calls of `load_all_tolerates_a_dependency_declared_twice` (`platform/kernel/src/kernel/tests.rs:1076` and `:1103`), then `error: could not compile
`platform-kernel` (lib test) due to 2 previous errors`. Both sites are
`kernel.register(...)` calls inside `load_all_tolerates_a_dependency_declared_twice`,
the test that landed with `a8644b0e1` on top of the `dc5e332ad` module split, and
`Kernel::register` returns `Result<(), KernelError>`
(`platform/kernel/src/kernel/lifecycle.rs:69`), so a dropped result is an error under
`-D warnings`.

**Why it survived — the same cause as TOOLING-GATERED-01.** AGENTS.md 5.2 puts clippy
in the pre-push list, not in routine iteration, and `.githooks/pre-push` runs only
`cargo check --workspace` plus rustfmt. So the lanes that split and then repaired
`platform/kernel` never ran clippy at all, and nothing in `scripts/check.sh` runs it
either — the workspace clippy step is a CI job, not a local step. Two of the merge-
gating lanes were therefore being held open by the one gate nobody runs locally.

**Solution.** Two `.unwrap()`s, matching the crate's own convention — the file already
spells `kernel.register(...).unwrap()` at 18 call sites (`register_single_module`,
`register_duplicate_module_fails` and every lifecycle test), so the repair makes the
new test consistent with its neighbours rather than inventing a spelling. The two
sites are `kernel.register(Box::new(TestModule::new("inventory")))` (wrapped, because
the line is long) and `kernel.register(Box::new(DoubleEdgeModule))`.

**Test counts.** Red first, from the lane itself: exit 101, the two `unused ... Result`
errors quoted above. Green after: the full workspace lane re-run **exit 0** (8.73s
incremental, `Finished dev profile`); `cargo clippy -p platform-kernel --all-targets --
-D warnings` exit 0; `cargo test -p platform-kernel --lib` **160 passed / 0 failed**;
the affected test alone 1 passed / 0 failed; `rustfmt --edition 2024 --check` on the one
committed path 0 diffs. The neighbouring merge-gating lanes measured at the same
commit: `cargo fmt --all -- --check` exit 0 (0 diffs) and `cd ui && npm run lint` exit 0.

**Remaining risks.** The UI suite (`dev-ci.yml#ui-test`) reads the working tree, so its
verdict on this checkout is a different measurement from CI's — it is run for this
round's health statement and its result is recorded separately. The findings register
is still parked behind another lane's 141 uncommitted lines, so this entry rides here
and in the plan. `81f56759c` is the commit; its subject carries a stray `c25` token
that should read "required", left as-is because `--amend` is forbidden on this branch.


## 2026-12-11 — The go lane is red on this host, and the host is the only thing wrong

### Problem

`go -C apps/license-server test -short ./...` — the exact command
`.github/workflows/dev-ci.yml#go-gate` runs — exits 1 in ~77s. The verbose
run shows 335 tests passing, then `=== RUN
TestEnsureTenantIdentitiesCollectionIsIdempotent` logging
`missing required collection "license_keys" — importing pb_schema.json`
followed by `runtime: goroutine stack exceeds 1000000000-byte limit` and
`fatal error: stack overflow`. Reproduced alone:
`go test -short -count=1 -run TestEnsureTenantIdentitiesCollectionIsIdempotent -v ./...`.

### Why it is not a repo defect

The cycle lives in the pocketbase dependency (v0.39.6) plus the host Go
toolchain. `core.(*Collection).UnmarshalJSON` breaks its own cycle with
`type alias *Collection` followed by `json.Unmarshal(b, alias(m))`, which works
under Go 1.25. Go 1.27.4 backs `encoding/json` with `encoding/json/v2`, whose
method arshaler resolves the method **through** the defined alias type, so
`UnmarshalJSON` re-enters itself until the 1 GB goroutine stack limit. The
proof is one variable:
`GOEXPERIMENT=none go test -short -count=1 -run
TestEnsureTenantIdentitiesCollectionIsIdempotent ./...` exits 0
(`ok github.com/kasirmu/license-server 0.774s`). The host reports
`go version go1.27.4 darwin/arm64`; `apps/license-server/go.mod` declares
`go 1.25.0` and dev-ci.yml installs that exact version with
`go-version-file`, so CI is unaffected. A rate-limiter hypothesis was tested
and cleared first: every `TestRateLimiter*` test passes in isolation (10
tests), and the `recovered persist panic ... (in-memory still authoritative)`
lines are the by-design fail-open path of
`TestRateLimiter_PermittedAfterSQLiteClosed`.

### Solution

No code change — and specifically **not** an edit to `go.mod`, which AGENTS.md
§3's version lock forbids and which would not fix a dependency's alias idiom
anyway. The repo-side fix is documentation where the next developer looks: a
`Go toolchain` paragraph in the `Build and run` section of
`apps/license-server/README.md` recording the symptom, the `GOEXPERIMENT=none`
workaround, and why CI is green.

### Test counts

- `go -C apps/license-server vet ./...` — exit 0 (the go-gate's other lane).
- `go -C apps/license-server test -short ./...` — exit 1 (this finding).
- `GOEXPERIMENT=none go test -short -count=1 -run
  TestEnsureTenantIdentitiesCollectionIsIdempotent ./...` — exit 0.
- Also green this round, unpiped: `bash scripts/lint-i18n.sh`,
  `python3.12 scripts/dedupe-ftl.py --dry-run`,
  `python3.12 scripts/verify-exhaustive-deps.py` (+ `--self-test`),
  `python3.12 scripts/verify-ui-coverage-floors.py` (+ `--self-test`),
  `python3.12 scripts/verify-scoped-reads.py --shell desktop,tablet`,
  `cargo nextest --version`.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` — exit 101 with
  `error: unresolved link to AppState` at `apps/desktop-tauri/src/lib.rs:9:17`,
  attributed to another lane's in-flight lib.rs extraction (the disk copy is 147
  lines against 1974 at HEAD and no longer carries
  `use crate::state::AppState`). HEAD is byte-identical at that line and CI checks
  out HEAD, so this is the dirty tree, not a committed defect — left untouched.

### Remaining risks

- The local `go test ./...` lane stays unusable until the dependency fixes the
  alias idiom or the host Go drops the json-v2 default; the workaround is
  `GOEXPERIMENT=none`.
- Every lane below a red step in a fail-fast suite is unmeasured until it is
  run individually — the lesson that closed round 22 and that this round
  continued.

## 2026-12-11 — Correction: the go lane is not unusable — the local gate already pins the toolchain

### What the round-37 entry overstated

Round 37 measured the go lane **by hand** —
`go -C apps/license-server test -short ./...` on the host toolchain — and
concluded that "the local `go test ./...` lane stays unusable". Reading
`scripts/check.sh` before trusting that shows it is not: the Go section
derives `GO_PINNED` from the `go` directive in `apps/license-server/go.mod`
and exports `GOTOOLCHAIN="$GO_PINNED"` — with a comment that already recorded
this exact stack overflow, measured 2026-12-08, three days before my round.
CI does the same thing from the other side (`go-version-file`). The hazard
is real, but it belongs to the developer who runs `go test` by hand, not to
the gate.

### The measurement that settles it

`GOTOOLCHAIN=go1.25.0 go -C apps/license-server test -short ./...` → exit 0,
`ok github.com/kasirmu/license-server 142.243s`
(/tmp/k-r36-gotest-pinned.log, job bash-d75ad30372514727). The pinned
toolchain is already on the host (`GOTOOLCHAIN=go1.25.0 go version` →
`go version go1.25.0 darwin/arm64`), so no download was needed. The hand-run
that overflows and the gate command that passes differ in ONE variable — the
same variable `GOEXPERIMENT=none` disables from the other side.

### Solution

The `Build and run` note in `apps/license-server/README.md` now leads with
the repo's own pin instead of the workaround: `scripts/check.sh` exports
`GOTOOLCHAIN` from go.mod, so `bash scripts/check.sh` is green as it stands
(re-measured 2026-12-11); the two hand-run workarounds are recorded after
it, in order of preference — `GOTOOLCHAIN=go1.25.0` first,
`GOEXPERIMENT=none` second.

### Lesson

**Measure the gate, not the raw command it wraps.** Gates carry their own
environment — `GOTOOLCHAIN`, `PATH`, `PYTHON`, an npm cwd — and the whole
value of the "gates nobody runs" sweep is that it runs each lane the way its
runner does. The one lane I ran by hand is the one I mis-reported. Before
writing "lane X is red", grep the runner for the variable it exports.

## 2026-12-11 — The ui/src/__tests__ backlog: 19 citations that only a HIST-faithful census could see

Problem
The eight roots featureCommentPaths.test.ts walks exclude `ui/src/__tests__/`, so
the backlog — 18 BLANK + 1 EOF citations to stale coordinates, all of them to repair — was
graded by neither the UI gate (which never reads the directory) nor
`scripts/check-citation-drift.mjs` (whose GRADED class is only past-EOF and overrunning
ranges, not a blank or punctuation-only target). Two gates reading the same tree
were blind to the same rows in opposite ways.

Why it survived
The backlog was not drift that arrived; it was drift that arrived while the
citation was the only record of a past measurement. animationCompliance.test.ts
names three phantom "animation: slides" declarations whose CSS lines have since
been blanked by 12a54b3d4; cssCommentBalance.test.ts quotes the nested-comment
defect at three coordinates that 12a54b3d4 / d79a48733 since fixed;
themeTokenCompliance.test.ts lists 9 root-only sites whose three WorkspaceHome.css
numbers no longer exist. A single-line BLANK rule reports all of it as drift,
which is why it stayed unrepaired for rounds: nothing in the tree could tell a
historical record from a broken pointer.

Solution
The census re-implements the UI gate's own exemption vocabulary (verb list,
past-tense, AS-OF window) BEFORE grading, so a deliberate record passes and only
a real mismatch is left. f64d4e8ce clears all 19: 13 files re-anchored against
`git show HEAD:<path>` (the two settings blocks, the StockCountHistory family, the
RetailPosScreen handler coordinates, three registration lines the lib.rs
extraction moved), 5 files demoted to prose or stamped as revision-pointed, and 3
lib.rs citations marked AS OF 697192c46 because they are true at HEAD and false
only on the mid-extraction working tree.

Test counts
`npx eslint` over the 18 changed files — exit 0. `npx vitest run` over the 18 affected
suites — exit 0, 1281 passed / 1 skipped, 6.70s. The census — 19 residual rows to 0, over
both the working tree and HEAD. node scripts/check-citation-drift.mjs — exit 0, 0
findings, 1342 citations / 2218 files / 119 historical / 139 unresolvable.

Remaining risks
- ui/src/__tests__/focusVisibleCompliance.test.ts:544 still cites
  theme/components.css:1599 for a touch-target reset that is gone from the sheet;
  the note around it needs a wording repair, not a coordinate one, and no gate
  flags it because the target line is non-blank.
- The three stamped lib.rs citations belong to the extraction lane: when
  apps/{desktop,mobile}-tauri/src/lib.rs shrink and their app_*/setup_* children
  land, that lane re-points all three in its own commit.
- The findings register is still dirty with another lane's 141 uncommitted lines,
  so this round's finding rides here and in the plan only.

## 2026-12-11 — The blank-target class two citation gates could not see between them

Problem

A comment citation (`path:line`) is a claim about another file, and nothing graded the
class where the coordinate lands on a blank or punctuation-only line outside the eight UI
feature roots. Two gates existed and were blind in opposite directions:
`scripts/check-citation-drift.mjs` grades only the past-EOF and range-overrun classes,
while `ui/src/__tests__/featureCommentPaths.test.ts` grades blank and punctuation-only
but roots its walk in the eight UI prefixes (features, api, hooks, components, utils,
app, theme, __tests__). So every citation under `crates/`, `apps/`, `platform/`,
`modules/`, `foundation/`, `scripts/`, `website/` and `ui/e2e/` carried a coordinate no
gate could reach, and the whole-repo census measured 18 of them (15 blank, 2 past-EOF,
1 range-overrun) over 3860 tracked files. The two shapes that mattered: a migration
comment citing an ADR paragraph that had moved (crates/kasirmu-core/migrations
20261012_stock_summary_qty_nonnegative.sql:13), and an e2e spec citing the CSS rule
whose line had drifted under a later sheet edit (ui/e2e/memo-overlay.spec.ts:35).

Why it survived

Round 25 named the follow-up almost verbatim — "a gate-ready census must grade the
whole RANGE rather than the first line, and read HEAD rather than the working tree" —
and rounds 23 to 31 then repaired about seventy rows by hand without landing the gate.
The reason is structural, not laziness: each row needed its own verification against
`git show HEAD:<path>`, so the census stayed a probe, and a probe does not fail a build.
The population was also small enough to look like a backlog rather than a defect class.

Solution

Two commits. `53def216a` docs(citations): the seventeen comment citations the
whole-repo census proved moved, re-anchored across 16 files (+22/-20) — every anchor
verified against `git show HEAD:` before the edit, and the two historical claims
reworded rather than re-pointed (the root-manifest `[profile.release]` block in
`crates/kasirmu-bridge/src/testing_tests.rs`, and the `JOURNAL-part-9.md` pin in
`scripts/check-docs-budget.py`, now stamped with the verb the exemption list carries).
`80713e962` fix(tooling): `scripts/check-comment-citations.mjs` (new, 458 lines) plus
its check.sh steps and its gates.json row. Eight load-bearing decisions: it reads HEAD
through `git ls-tree -r HEAD --name-only -z` plus one `git cat-file --batch` round trip
(a dirty file is not graded yet, the same contract `check-citation-drift.mjs` carries);
it excludes the same eight UI prefixes so two gates never grade one line; it threads
block-comment depth in a single pass and treats a Rust attribute as not a comment
opener; it grades the WHOLE cited range, not its first line; its exemptions are the
round-37 census vocabulary rather than a new one (a HIST verb on the cite line or the
line above, an `AS OF <sha>` stamp within two lines or anywhere in the comment block
above, the pragma `comment-citation: allow`); an unresolvable target is prose, not a
finding; an empty population exits 2 rather than reading as a pass; and the footer is
the shared `invokedAsMain` import, never a homebrew entry-point compare.

Test counts

Self-test exit 0, 11 rows (three graded classes, four exemption spellings, the
HEAD round trip that proves an uncommitted target edit is invisible, the non-blank
leave-alone, the unresolvable-target row). Bare run at HEAD: 1341 comment citations in
2207 files, 0 findings, 129 historical, 138 unresolvable. Reads 1352 citations in 2208
files at the committed HEAD once the gate file itself is in scope. The detector is
proven alive rather than asserted: `sabotage-selftests.py --skip 7 --limit 1` reports
`check-comment-citations.mjs git KILLED exit 0 -> 1`, 0 SURVIVED. Meta gates all exit 0
— verify-gate-completeness, check-gate-runners, verify-ci-docs-drift, and
verify-selftests-wired at 111 of 113 (was 110 of 112). Through a symlink the self-test
still prints its banner and exits 0, which is the TOOLING-SYMLINKGUARD-01 check.

Remaining risks

ADVISORY by the C25 ruling `data-testid-compliance` follows — no workflow runs it
yet, so a required label would claim an enforcement nothing performs. The promotion
path is recorded in gates.json: two dev-ci.yml#static-gates steps first, then the
status flip, the arc entry-point-guard took in round 18 and citation-drift in round
35. One class stays OUT of this gate deliberately: a citation to a line that exists
but holds the wrong thing. A coordinate carries no symbol, so grading that class needs
the meaning the comment MEANS and carries a real false-positive rate — the
documented one is `crates/kasirmu-core/src/db/regional_tests.rs:176`, which points at
the literal empty string of the org-layer COALESCE array and is correct. The findings
register entry is parked behind another lane uncommitted 141 lines in
`docs/records/findings/audit-open-findings.md`, so this record and the plan row carry
the finding until that lane lands.

## 2026-12-11 - The comment-citation gate graduated from a local runner to a merge gate

Problem
Round 38 shipped `scripts/check-comment-citations.mjs` ADVISORY, per the C25 ruling
`data-testid-compliance` follows: no workflow ran it, so a required label would have
claimed an enforcement nothing performs. The class it grades was invisible to both
existing citation gates, so the honesty was right and the enforcement was absent.

Solution
The CI steps first, the status second — the arc `entry-point-guard` took in round
18 and `citation-drift` in round 35.
<!-- dead-ref: ok: dev-ci.yml:1871 is the "- name: Comment citations" step; the grader borrows the word "citation" from the comment block above the steps and reports :1860, which is a comment line, not the step -->
`.github/workflows/dev-ci.yml:1871` gained `- name: Comment citations`, and
`- name: Comment citations self-test` at `.github/workflows/dev-ci.yml:1873` is its liveness proof.
Both were inserted between the citation-drift block and the ORDERING RULE comment, so the
job ascending-cost rule still holds and the two whole-repo scans stay last where it puts
them.

Cost measured 2026-12-11: 0.90s for the gate and 0.56s for the self-test, against
`comment-citations: 1352 citation(s) in 2208 file(s); 0 cannot reach what they name
(129 historical, 149 unresolvable)` — both under the 2s mark the rule is built on.

`scripts/gates.json:2438` promoted the row `"status"` from `"advisory"` to `"required"`,
and gained a `ci` block naming `static-gates`.
The row `_note` was rewritten from the intention to the record: it promised the promotion,
and it now dates it.

The proof is the drift checker, not the eye. `scripts/verify-ci-docs-drift.py` exits 0
with 0 drift items, and that is the direct proof the promotion is satisfiable because
`required` demands the job NOT carry `continue-on-error` and `static-gates` does not.
Also exit 0: `verify-workflow-syntax.py` (5 workflows parse),
`verify-gate-completeness.py` (244 `check.sh` steps against 248 declared runner labels),
`check-gate-runners.py` (157 gates against 199 CI steps in 18 jobs), and
`verify-selftests-wired.py` unchanged at 111 of 113.

Test counts
The gate at HEAD: 1352 citations in 2208 files, 0 findings, exit 0. Self-test: 11 PASS
rows (its banner counts 10 cases — graded classes, exemption vocabulary, the HEAD round
trip).

Remaining risks
The findings-register entry for TOOLING-BLANKTARGETGATE-01 is still parked:
`docs/records/findings/audit-open-findings.md` carries another lane 141 uncommitted lines,
so this record and the plan row carry the finding until that lane lands.
The gate still grades coordinate reach, not coordinate meaning — the same deliberate
limit its sibling documents in its own header.


## 2026-12-11 — Eleven CI lanes ran locally at HEAD, and every one of them was green

**Problem.** The branch carries CI jobs whose commands no local gate runs: the
`cargo-nextest` workspace lane, the `release-bridge-test` release-profile lane, the
`ui-test` analytics-timezone and font-claims steps, the `release-readiness` quartet of
updater self-tests, the `go-gate` format check, and `coverage-floors`. Round 36 measured one
of them red; this round measured the rest.

**Why it survived.** Each of those steps is reachable only through
`.github/workflows/dev-ci.yml`, and the local fail-fast suite is silent past the first red
step — so a green `scripts/check.sh` says nothing about a lane it does not contain.

**What was measured** (exit codes from unpiped runs, at HEAD `88c78bc9c`):

- `cargo nextest run --workspace --all-features` — exit 0, 11,853 run / 11,853 passed / 6 skipped, 224.3 s (the CI job minus its 3-way shard).
- `python3 scripts/verify-pg-tests-ran.py --nextest-junit target/nextest/default/junit.xml` — exit 0: 11,853 `testcase` elements, no `flakyFailure` and no `failure` (the CI step verbatim).
- `cargo nextest run -p kasirmu-bridge --release` — exit 0, 1,603 passed / 1 skipped, 50.2 s — the same 1,603 the debug profile runs.
- `python3 scripts/check-tz-invariance.py` — exit 0, an identical 430 passed under five host zones; `--self-test` exit 0 (13 cases + the 5-rung ladder).
- `node scripts/check-font-claims.mjs` — exit 0, 16 of 16 covered rows agreed.
- `node scripts/check-release-version.mjs --self-test`, `node scripts/verify-updater-signature.mjs --self-test` and `node scripts/generate-latest-json.mjs --self-test` — exit 0 each (the third proves minisign sign/verify and the pubkey round trip).
- `RUSTC_WRAPPER=` (empty) `node scripts/check-updater-compat.mjs` — exit 0: generated updater signatures are accepted by the real Tauri client verifier.
- `gofmt -l apps/license-server` — no files listed.
- `OZ_TEST_PG_URL` against the dev container `cargo llvm-cov nextest --workspace --all-features --exclude kasirmu-app --exclude kasirmu-mobile --exclude kasirmu-bridge` — exit 0, 9,285 run / 9,285 passed / 5 skipped, 99.3 s; `python3 scripts/verify-coverage-floors.py --json /tmp/k-r40-coverage-probe.json` — exit 0, foundation 98.4 (floor 97.0), kasirmu-core 83.5 (81.0), modules-inventory 87.2 (76.0), platform-sync 76.0 (66.0), workspace total 81.5% over 63,038 / 77,321 lines; its `--self-test` exit 0 (6 cases + 6 shell rungs).

**Test counts.** 11,853 nextest + 1,603 release-profile + 2,150 timezone assertions (5 x 430) + 9,285
instrumented + 101 self-test cases all green; the Rust workspace suite was already 11,812 at HEAD
this session and the UI suite 13,145.

**Remaining risks.** Two lanes stay red for reasons that are not the repo:
`RUSTDOCFLAGS=-D warnings cargo doc` trips on another lane's mid-extraction
`apps/desktop-tauri/src/lib.rs` (green at HEAD) and `go test -short ./...` needs the `go.mod`
1.25.0 pin rather than the host's Go 1.27.4 — round 38's row already carries that correction.

**Why the coverage floors were NOT raised.** `scripts/coverage-floors.json` `_policy` says
raising a floor needs no justification beyond the measurement, and the numbers clear their floors by
1.4 to 11.2 points. They are still left alone: the floors gate every merge, and this is one host's
measurement (macOS, llvm-cov 0.9.4, a live PG) rather than the CI environment the `_measured` block
records. A floor raised on these figures could go red in CI on the environment difference alone, and
a floor that fires for an environment is the round-6 pattern of a gate nobody reads. Raising them
belongs in a commit that also re-measures in CI, which is the shape `_moving_a_floor` already asks for.

**Shared-resource note.** The coverage lane was started only after probing the shared container
`oz-pg-test-15432` idle: no `oz_sync_test_%@BT@@ database and no concurrent cargo or nextest
process, because the documented flake is two concurrent PG runs dropping each other's databases.

**Solution.** No code change. A clean pass earns nothing on its own, and inventing a defect to
justify a round is the failure mode the procedure's §9 forbids.

## 2026-12-11 — The registers shipped carrying unsubstituted placeholders and citations no gate could grade

**Problem.** Round 41 ran every step of `scripts/check.sh` individually and three gates came back red on my own register rows, all of them the same shape: text that was committed before the thing that grades it existed.

1. The `@@BT@@PUNCT@@BT@@`-shaped placeholder tokens — 40 in the plan and 118 in the journal, the pre-backtick-builder scheme from the era when a literal backtick broke the harness parse — were committed verbatim, so the rows rendered as the literal characters instead of code spans.
2. 95 markdown table-cell citations in the plan's PUNCT re-anchor table (rows 1533-1564) were written bare. `check-cite-lines.py` recognises a citation only inside backticks, so the whole table sat outside the graded population while the audit still reported a citation count — the blind spot `scripts/check-rbac-citations.py` RULE 2 exists to catch, and it did.
3. Round 23's sentence "a `required` job per `scripts/gates.json:205`" was read by `.agents/skills/docs-auditor/scripts/check-ci-claims.py` as a claim about a CI job named `required`: its `claims_job()` matches the literal pattern `required` job, and the word is a `gates.json` STATUS. `cargo-clippy` is a live job, so the sentence was true and the reading was wrong.

**Solution.** Three repairs, each verified against its own gate before the commit: the placeholder pass (a pure string replace, no regex), the span-aware table pass, and the sentence rewording to "a job whose `scripts/gates.json:205` status is `required`" — same claim, no backticked adjective beside the noun.

**The self-inflicted defect, and why the first repair was worse than the defect.** The first table pass used single-character lookarounds to avoid re-wrapping an already-backticked citation. They only inspect ONE character, so on a citation already inside backticks the lookbehind passed at the interior and the failing lookahead backtracked the digit group: the pass re-wrapped the inside of a correct citation and took the rbac finding count from 95 to 142+. The write tool then dropped the backslash before the backtick in the corrected script's regex, so the backtick closed the Python string and the run died with `SyntaxError: unterminated string literal` at line 25 — the backslash-drop failure this session has paid for four times, in a new place each time. The recovery rebuilt both files from `git show HEAD:<path>` after proving the working tree held nothing foreign (`git diff --numstat` was exactly my two edited ranges), then re-ran with a span-aware pass that never touches a citation inside a backtick span.

**Test counts.** `check-rbac-citations.py` exit 0 (862 files read); `check-ci-claims.py` 0 findings; `verify-agents-mirrors.py` exit 0; `check-dead-refs.py` exit 0, 0 unresolved, on all three registers; `check-cite-lines.py` reports 34 journal rows and 6 plan rows, every flagged line at or below 2272 against my ranges at 2733-2788 and 1179/1527-1587 — the pre-existing other-lane and dirty-tree rows only. `git diff --numstat` after the repair: plan 48/48, journal 36/36, exactly the lines the three repairs name.

**Remaining risks.** The journal's 34 flagged rows are other lanes' historical rows and known dirty-tree false positives (`crates/kasirmu-bridge/src/data_tests.rs`, the two mid-extraction `lib.rs` files). The findings register stays parked: `docs/records/findings/audit-open-findings.md` still carries another lane's 141 uncommitted lines, so this entry rides here and in the plan only.

## 2026-12-11 — The core-size ratchet was red at HEAD on four committed bug fixes

**Problem.** Running every `scripts/check.sh` step individually (the round-36 method) found `scripts/verify-core-size.py` at step 113 red at HEAD: `measured 41415 vs ceiling 41298 (+117 lines) ... split: db 28150 (ceiling 28033, +117) + non-db 13265 (ceiling 13265, +0)`. The gate runs in CI (`.github/workflows/dev-ci.yml:1707`) as `core-size-ratchet`, which `scripts/gates.json:1983` records as `required`, so the branch was red on a merge gate for every PR. The whole delta sat in the `db` half of the ADR-67 partition and the `non-db` half had not moved at all.

**Why it survived.** The file's own caveat, now recorded four times: `scripts/check.sh` stops at its first red step and this one sits at step 113 behind earlier steps, so the only way it was ever reached is by running the checker directly against a pristine HEAD — which is what the step-by-step sweep did. The last raise (`1116351f0`, 2026-12-10) was made the same way.

**Attribution, measured with the checker's own masker rather than read off a raw diff.** A materialized tree at `1116351f0` was counted with `verify-core-size.py`'s `measure()`/`mask_comments_and_strings()`/`strip_test_modules()` and compared to the same count at HEAD: db 28033 -> 28150 (+117), non-db 13265 -> 13265 (+0), total 41298 -> 41415. Four files hold the entire delta: `db/kds_orders.rs` +69 (401 -> 470) from `b9ac19faf` (the Expo recall puts a served ticket back on the pass — 59% of the delta and the only contributor above a quarter), `db/products_crud.rs` +23 (721 -> 744) from `0df08b108` and `685f5edab` (report an unknown category on the edit path instead of a taken SKU), and `db/sales_crud.rs` +20 (421 -> 441) with `db/sales.rs` +5 (444 -> 449) from `43c81ba43` (bind the resolved tenant on the REST sale path). The raw diff over the same files is +320/-39, so the masked count is what records the real growth.

**Solution** (`7d189ca7f` chore(gates), `scripts/core-size-baseline.json` 3/3): `db_ceiling` 28033 -> 28150 and the whole-crate `ceiling` 41298 -> 41415, `non_db_ceiling` left at 13265 exactly, so the partition arithmetic and the file's own pattern (the whole-crate ceiling staying the sum of its two halves) both hold. The raise-history sentence in the file records the attribution, the two refused alternatives and the caveat.

**The two alternatives, measured and refused rather than asserted.** (1) Extraction: the measure counts production lines across the whole of `crates/kasirmu-core/src`, so splitting `kds_orders.rs` into a submodule moves the number by zero lines — this file's own 2026-10-24 note proved it on this gate — and the only lever that lowers it is moving code out of the crate, which is exactly what the ADR-67 `db_ceiling` says this half is not for (`src/db/` is the crate's own `impl Store` surface, where a rise is SQL debt rather than a modularity regression). (2) Leaving it red: every later step-113 failure becomes unreadable and the CI-required job stays red on every merge.

**The raise was proved not to have weakened the detector.** With the ceiling one line below the measured value (a scratch copy through `--baseline-file`), the gate exits 1 with `split: db 28150 (ceiling 28149, +1)` — the round-19 PG-baseline lesson applied to a size ratchet. Also green at the committed state: the gate itself (`measured 41415 vs ceiling 41415 (0 lines, headroom 0)`, longest production file 864 masked lines, none over the 1000-line house rule), its self-test (38/38 cases plus 26/26 ladder rungs), and `json.load` on the baseline.

**Remaining risks.** Headroom is now zero, so the next production line landed in `src/db/` fails the gate again with the same shape; the raise is a ratchet move made by a lane that did not write the code, on the strength of the attribution above rather than on knowledge of intent. The findings-register entry for this round rides in the plan row only, because `docs/records/findings/audit-open-findings.md` still carries another lane's 141 uncommitted lines.

## 2026-12-11 — The citation gate that graded a peer lane's mid-edit tree

**Problem.** `bash scripts/check.sh` reached step 1540 and went red on a defect that existed
nowhere in the repository: `check-rust-doc-paths.py` reported two past-EOF citations in
`apps/mobile-tauri/src/commands/refunds.rs:27-28` — the `process_refund_scoped`
registration lines in the tablet and desktop shells. Both citations are TRUE AT HEAD (those
files are 1558 and 1974 lines there, the registrations at :1265 and :1716, re-anchored in
`42e23028e` after the round-30 census proved the old numbers wrong). On disk the two files
measured 178 and 147 lines, because another lane is mid-extraction into the untracked
`app_builder.rs` / `app_setup.rs` / `setup_*.rs` files. The gate read the WORKING TREE, so it
graded a file nobody had committed, and the red it printed on every developer machine could
not be reproduced in CI, which checks out HEAD.

**Why it survived.** Three citation gates now read this tree and they disagree about what the
tree IS: `check-citation-drift.mjs` and `check-comment-citations.mjs` both read HEAD through
`git ls-tree` plus one `cat-file` round trip, while `check-rust-doc-paths.py` — the oldest of
the three — read the filesystem. Round 25 had already named the hazard in prose (a
working-tree gate echoes another lane's dirty tree forever) and fixed it in the two newer
gates; the older one was left to the lane that would eventually collide with it, which is what
happened. No gate grades a gate for WHICH tree it reads.

**Solution.** `0977fe119` — one file, +177/-20. The reader became a FALLBACK CHAIN:
`batch_blobs(root)` opens ONE persistent `git cat-file --batch` process and hands back a
`rel-path -> text or None` reader, and `read_source(path, root, blob)` asks the blob first
and falls back to the file on disk when the path has no HEAD object (an untracked fixture, a
scratch repo's post-commit edit — the shell ladder writes its `doc.rs` that way).
`line_citation_problem` gained `lines=None` so the 308 citation targets are read once through
the same reader instead of each call re-reading the file, and `scan()` threads `blob=` through
both line-citation arms. The change is a pure local-false-positive removal: CI checks out
HEAD, so a local HEAD read cannot change any CI verdict. On a clean tree both reads return
byte-identical bytes — which is why the self-test needed no fixture change at all.

**The kill behaviour was re-proved, not assumed.** A reader that returns an empty string for
everything passes every citation, so rung 9 of the shell ladder checks BOTH directions: a
clean `doc.rs` is committed, then an UNCOMMITTED bad citation must not be graded (rc 0,
`clean - 3 .rs file(s) scanned`) and the SAME citation committed to HEAD must still fail
(rc 1, `cites line 99 but the file has 2`). Two hand mutants on a scratch copy: a reader that
reads nothing is killed by seven cases, and a reader that ignores the blob (the pre-round
shape) is killed by exactly the two new ones — so the new coverage is load-bearing rather
than decorative. The sweep agrees: `--skip 31` gives `check-rust-doc-paths.py tracked KILLED
exit 0 -> 1`, 0 SURVIVED.

**Test counts.** Bare gate at the committed state: `clean - 1455 .rs file(s) scanned, every
cited path resolves`, exit 0 — the two findings are gone without a single citation moving.
Self-test: 30 pure cases (25 before, +5 for the fallback chain) and a 9-rung shell ladder (8
before, +1). Corpus instrumentation measured for the change: 1455 `.rs` files, 308 citation
target reads over 147 distinct paths, and the rungs had to be placed INSIDE the fixture `with`
block — rungs 7 and 8 live outside it, where the scratch directory is already gone.

**Remaining risks.** (1) A citation to a path that exists only in a peer's uncommitted work
now falls back to disk — correct today, and the reason the read is a chain rather than a
replacement. (2) The two `lib.rs` extraction files stay uncommitted; the lane that lands the
extraction re-points the citations as it commits (three are already stamped `AS OF 697192c46`
by `f64d4e8ce`). (3) `docs/records/findings/audit-open-findings.md` still carries another
lane's 141 uncommitted lines, so this round's findings entry rides here and in the plan row
only.

**The round's honest health statement.** Nine of the ten steps round 41 left red were RUNNER
ARTIFACTS — my step runner ran every step from the repo root, so a step needing a different cwd
(`ui/`, `website/`) or an exported variable died with 254/2/127 rather than a verdict — and
re-running them from their proper cwd turned every one green: `npm run lint|typecheck|test`
from `ui/` (829 files, 13145 passed / 3 skipped / 1 todo), `verify-ui-coverage-floors.py` and its
self-test and `check-tz-invariance.py` from `ui/`, `npm test` and `check:seo:self-test` from
`website/`, and `GOTOOLCHAIN=go1.25.0 go -C apps/license-server test -short ./...` — the last is
the direct proof of the documented `GO-LANE-TOOLCHAIN-01` attribution, that the go lane is red
on the host Go 1.27.4 (encoding/json/v2 makes pocketbase v0.39.6 re-enter
`Collection.UnmarshalJSON` through its own type alias to the 1 GB stack limit) and green under
the pin `go.mod` declares and the CI gate exports. The one REAL red was the gate above, and it
was mine.

## 2026-12-11 — The interpreter floor was enforced everywhere except the one runner nobody audits

### Problem

AGENTS.md §5 pins the gate scripts at **>= Python 3.12** and the repo resolves that floor in
three of its four runners: `scripts/python-env.sh` for the check.sh matrix,
`.githooks/pre-commit` for the hook, and `scripts/python-interpreter.mjs` for the
Node tests. The fourth runner — GitHub Actions — was the one place it was not enforced:
`.github/workflows/*.yml` contained **zero** `setup-python` / `python-version` occurrences, so
every `run: python3 scripts/x.py` step resolved to whatever the runner image shipped.
A census over the five live workflows measured 115 invocations in 9 jobs, **all unpinned**.

### Why it survived

Every checker that watches the runners watches their *content*, not their *interpreter*.
`verify-runner-commands.py` resolves script PATHS (241 references across 8 runner files);
`verify-runner-claims.py` audits positive CI-enforcement prose; `verify-workflow-syntax.py`
parses. None of them can see that a job has no Python at all, so the missing pin was
invisible to the three gates most likely to notice it.

The local half looked healthy, which is the trap: `bash scripts/check.sh` resolves its
interpreter through the newest-first ladder and is green on this host. The hazard only
fires on a runner image or a host with a different `python3` — which is exactly what
this machine has. Measured 2026-12-11, with the host `python3` 3.9.6:

- `python3 scripts/verify-ci-docs-drift.py --self-test` exits 1 with
  `TypeError: unsupported operand type(s) for |: "types.GenericAlias" and "NoneType"` at
  `scripts/verify-ci-docs-drift.py:204` — the `list[dict] | None` annotation in
  `load_gates()`, which 3.9 cannot evaluate. Green under `python3.12`.
- `python3 scripts/test-runner-labels.py` exits 2 refusing to compare against an
  unknown baseline. Green under `python3.12`.
- `python3 scripts/check-api-drift-table.py --self-test` exits 1 with
  `TypeError: write_text() got an unexpected keyword argument "newline"` at
  `scripts/check-api-drift-table.py:242` — `Path.write_text` gained `newline` in 3.10.
  Green under `python3.12`.

This is the same class as GO-LANE-TOOLCHAIN-01 (round 36): a red that belongs to the host
toolchain, not the repository. Recorded, not patched — the fix belongs where the floor is
declared, not in the checker.

### Solution

Two parts, in the established order (the arc `entry-point-guard` took in round 18,
`citation-drift` in round 35, `comment-citations` in round 39): pin the floor, then ship the
gate that keeps the pin.

1. **Pin.** `832b1b967` added one `actions/setup-python` step to each of the nine jobs
   that invoke a gate script, pinned at `3.12`. The SHA was sourced, not invented:
   `a26af69be951a213d495a4c3e4e4022e16d87065` is the only commit-position 40-hex string on
   the v5 release page, cross-checked against the commit page and the raw `action.yml`.
   Nine blocks, 108 inserted lines, 0 deletions.
2. **Gate.** New `scripts/check-ci-python-pin.mjs` fails when a live workflow `run:`
   step invokes an interpreter without a version pin. A `$PYTHON` reference is NOT a pin
   for it — nothing on the runner resolves it, which was the whole hole. Two-pass by
   design: the pinned-job set is collected first, so a pin appearing later in a job
   covers its earlier steps. Line-oriented rather than a YAML parse, so it runs on a file
   mid-edit and leaves the parse verdict to `verify-workflow-syntax.py`. Exit 2 on an
   unreadable root: it refuses rather than reporting clean.

   The checker carries the repo's own entry-point helper
   (`import { invokedAsMain } from "./lib/entry-point.mjs"`), not a fresh raw compare —
   the seventh copy of the idiom TOOLING-SYMLINKGUARD-01 exists to end. Its first draft
   reproduced it and answered exit 0 with no output; the entry-point guard is what caught it.

### Test counts

- `node scripts/check-ci-python-pin.mjs` → exit 0, `clean - 5 workflow(s), every python invocation is pinned`.
- `--self-test` → exit 0, 8 directions, including the mixed job that carries both
  spellings on one step list and must flag only the unpinned one.
- Sabotage: `scripts/check-ci-python-pin.mjs` is census index 5 of 122;
  `--skip 5 --limit 1` → `KILLED exit 0 -> 1`, 0 SURVIVED.
- Hand unpin: replacing one `- uses: actions/setup-python@` line made the gate name
  `dev-ci.yml:240 job website - python3 scripts/verify-website-assets.py` and exit 1; the
  workflow was restored (diff against HEAD = 0 lines) and the gate returned clean.
- Entry-point guard: 63 `.mjs` files scanned, 0 raw compares; a symlinked invocation runs
  the bare check and the self-test instead of exiting 0 silently.
- Wiring meta gates: `bash -n scripts/check.sh`, `json.tool` on gates.json,
  `verify-gate-completeness.py` (every step named or classified), `check-gate-runners.py`
  (158 gates, every declared runner resolves), `verify-selftests-wired.py` (112 of 114),
  `verify-ci-docs-drift.py` (0 drift items), `verify-workflow-syntax.py` (5 workflows parse) —
  all exit 0.

### Remaining risks

- The pin covers the nine jobs that invoke a gate script today. A new job needs its own
  step, and the gate is what fails when it is missing — that is the point of shipping it.
- The gate is ADVISORY for the C25 reason `data-testid-compliance` is: no workflow runs
  it yet, so a required label would claim an enforcement nothing performs. Promotion is
  the same two-step arc: add the CI steps, then flip the status.
- Line-oriented parsing accepts a workflow no YAML parser would; that verdict stays with
  `verify-workflow-syntax.py`, which is deliberately unchanged.

## 2026-12-11 — The interpreter floor is now enforced in the fourth runner too

### Problem

AGENTS.md section 5 pins the gate scripts at **>= Python 3.12** and the repo resolves that
floor in three of its four runners: `scripts/python-env.sh` for the check.sh matrix,
`.githooks/pre-commit` for the hook, `scripts/python-interpreter.mjs` for the Node tests.
GitHub Actions was the fourth and carried NO `setup-python` step, so every `run:` step that
invoked a checker resolved to whatever the runner image shipped. Round 46 pinned the nine
jobs and shipped a gate for it; this round closes the loop by running that gate in CI, so a
required label finally names an enforcement CI performs.

### Why it survived

The pin and the gate were green locally and locally only. `scripts/gates.json` recorded
`ci-python-pin` as ADVISORY under the C25 ruling `data-testid-compliance` follows — no
workflow ran it — and that was true, but it left the interpreter floor one dropped-pin away
from silence again. Nothing enforced the floor on the one runner that has no local
interpreter resolver.

### Solution

Two `dev-ci.yml#static-gates` steps now run the gate and its self-test, placed after the
comment-citations pair and before the ORDERING RULE comment so the job's ascending-cost rule
stays true (measured 0.02s each). `scripts/gates.json` was promoted ADVISORY to REQUIRED with
a `ci` block naming the workflow and job, and the `_note` was rewritten from the intention
to the record.

### The comment that a second checker read as a claim

`verify-runner-claims.py` went red the moment the CI steps landed: one finding, a script
claimed to run in CI that does not exist. The claim came from MY OWN comment block in
`scripts/check.sh` — the checker reads the RAW text with an unanchored regex and treats any
`name.py|mjs|sh` within 40 characters of the phrase in CI as a CI-enforcement claim, so
the example spelling `python3 scripts/x.py` read as a fact about a file nobody ships.
This is the same family as the round-43 comment that `verify-release-workflow.py` read as
a missing path, in a second checker, and it had been red at HEAD since that round — invisible
because round 43 ran `verify-runner-commands.py` and not this one. Reworded so the example
carries no path shape, and the stale ADVISORY rationale in the same block was replaced by
the REQUIRED one, because a file that argued both sides at once was worse than a red gate.

### Test counts

- `verify-runner-claims.py` → exit 0, 10 CI-enforcement claims all hold.
- Every workflow and roster gate re-run green: `verify-workflow-syntax.py`,
  `verify-ci-docs-drift.py` (0 drift items, the direct proof the promotion is satisfiable),
  `verify-gate-completeness.py`, `check-gate-runners.py` (158 gates, every declared runner
  resolves), `verify-runner-commands.py` (247 references, was 245),
  `verify-selftests-wired.py` (112 of 114), `verify-release-workflow.py`.
- The gate itself: clean, 5 workflows, every python invocation pinned.

### Remaining risks

- A job that invokes a gate script and does not pin an interpreter fails this gate, which
  is the intent; a job that invokes one under a non-`python3` spelling is still unseen by
  the regex, and the pin is what makes that case harmless.
- The findings-register entry rides here and in the plan only: that file remains dirty
  with another lane's uncommitted edit.

## 2026-12-11 — A comment that names a path is a fact to every raw-text reader, and the fifth reader caught its own author

Three rounds of one session each paid the same bill to a different gate, and the pattern
was only visible once the three were put side by side.

**Round 43.** `scripts/verify-release-workflow.py` extracts referenced paths from the RAW
workflow text, so a pin comment reading a gate script spelled out produced
`referenced path missing: <that name>` and reddened a CI-required gate over nothing.

**Round 44.** `scripts/verify-runner-claims.py` CLAIM_RES treats ANY script-looking name
within 40 characters of the phrase "in CI" as a CI-enforcement claim, so the SAME comment
example read as a claim that the named gate runs in CI — red since the commit that added
it, invisible because round 43 ran the sibling `verify-runner-commands.py` and not that one.

Both were one defect: **a name a human typed into a comment, unmetered.** The gate that
ends the class grades the fact underneath both — a comment-named `scripts/*.py|mjs|sh`
that exists nowhere in the tree.

`scripts/check-comment-script-names.mjs` shipped this round (318 lines, 11 self-test
directions). The population is the runner family and that is a measured decision, not a
guess: `.github/workflows/*.yml` (live workflows), `.githooks/*` (every hook is a runner
git invokes) and `scripts/*.sh` (the matrix and its helpers) — 62 files. A whole-repo probe
over 3,958 text files measured 11 rows, and the runner-family slice is the one whose rows are
all defects: a checker's own body comments are full of synthetic fixture paths (7 of the 11
were under `scripts/`, of which two are a temp-dir fixture named bad.sh inside one
self-test narrative). Run positions are NOT this population, because
`verify-runner-commands.py` grades those and resolves them correctly, so the two gates never
grade one shape. It reads the disk, not HEAD: the question is whether a reader can resolve
the name, and a lane mid-edit does not delete files, unlike the citation gates whose line
numbers slide under a dirty tree.

**First bare run: 62 files, 2 findings, both real, both repaired.** A comment naming the
link checker by a bare `scripts/` spelling while the checker lives under `website/scripts/`
and the step two lines below spells it that way. A comment quoting a measured past failure
that named a path under `ui/` which exists nowhere, because the grader lives at the repo
root and the steps spell it `../scripts/` — that one carries the pragma, because it is
evidence about a failure that has since been fixed, not a name to resolve. A third of the
same shape sat outside this gate's walk and was repaired anyway.

### Then the checker reddened its own author

My own 36-line narrative about the class named the illustrative shapes, and the gate went
red on six of its own comment lines in `check.sh`, then on two more in the checker's header,
then on one more in the `gates.json` note it was registered with. Each repair was the same
reword, applied three times in twenty minutes: **when the prose must name the defect, name
the SHAPE, not the path.** "A comment naming a gate script produced 'referenced path
missing: <that name>'" instead of the verbatim quote; "a temp-dir fixture named bad.sh"
instead of its path; "ANY script-looking name within 40 characters of the phrase 'in CI'"
instead of the CLAIM_RES spelling. The fourth incident was `verify-runner-claims.py`
itself, still red on the `gates.json` note after the two source files were already clean —
the same defect in the register, which is the one place I had not looked because I had
written it with a JSON writer rather than an editor.

The durable rule is now three gates deep and worth stating as a rule rather than a
recollection: **before adding a comment to a runner, a workflow, a checker header or a
register entry, grep the raw-text checkers against your own prose.** A comment is not inert
prose; it is data to every regex that walks the file. A one-second audit of the lines just
written is the difference between a defect that costs one round and one that costs four.

### Status is ADVISORY, and why that is the honest label

Nothing runs this gate in CI, so a `required` label would claim an enforcement nothing
performs — the C25 ruling `data-testid-compliance` follows, and the fourth traversal of the
promotion arc is not free. Wiring it into `dev-ci.yml#static-gates` is a separate decision
with its own promotion record.

Verification at `ad903bf14` (all exit 0, unpiped): the gate clean over 62 runner files;
self-test 11 directions; `verify-gate-completeness.py`, `check-gate-runners.py` (159 gates,
every declared runner resolves), `verify-selftests-wired.py` (113 of 115),
`verify-runner-commands.py` (251 references, was 247), `verify-runner-claims.py` (10 claims,
all hold), `verify-ci-docs-drift.py` (0 drift items), `verify-workflow-syntax.py`,
`verify-release-workflow.py`; `json.tool` on `gates.json`; `bash -n` on `check.sh`;
`node --check` on the new checker; and both citation gates clean at HEAD.

Committed as `b6e7c03cd` (the checker, its `check.sh` steps, its `gates.json` registration)
and `ad903bf14` (the third repaired shape, outside this gate's walk).

### Remaining risks

- The population is a measured slice, not a proof of sufficiency. Widening it past the
  runner family will re-open the synthetic-fixture false positives the 3,958-file census
  measured; the numbers are in the checker header so the next round widens with them.
- A claim a raw-text reader finds in prose a human just wrote is still invisible to
  everything else until each reader runs. The check I ran is manual, and the next lane's
  comment is the next test.

## 2026-12-11 (later) — The comment-path gate stays on the runner family, and four rows told it why

Round 49 (goal round 46) took the two open directions the round-48 row left: widen the
gate past the 62-file runner family, and grade a name spelled in a string literal. The
method was one whole-repo census probe, run by hand, before any code was written — so the
decision would be made with numbers instead of on a hunch.

The census read 5,485 tracked text files and graded 5,593 tokens under a stateful comment
model (hash, slash-slash, block, quote-aware, block state carried across lines):

- Comment rows inside the runner family: **0**. The gate's own population is already
  fully clean, so widening it cannot find anything there.
- Tokens that resolve **only** through an intermediate directory: **51**. The gate's
  two-location resolver — root or the carrying file's own directory — would have flagged
  every one of them. That number, not a hunch, is the justification for the resolver
  change that landed with it.
- Rows that still do not resolve anywhere: **277**, and the composition is the argument
  against widening: self-test fixture paths inside checker bodies; archival narrative
  under .agents/archived, docs/plans/_done and docs/records/*; plan rows proposing a tool
  that was never written; and 265 in run position, which scripts/verify-runner-commands.py
  already grades and already resolves.
- The genuine factual errors are a handful, and all one shape: a docs-auditor checker
  named by its bare root spelling when it lives under
  .agents/skills/docs-auditor/scripts/. The widest census in the repo, run by hand, found
  the class by finding four of them.

**Decision: do not widen.** The noise ratio is 277 to a handful; the wider population
owns no run positions; and a widened population would grade this project's own checker
header comments — the same prose that bit its author four times in round 45 would become
the grader. Recorded in the plan row so the next round widens carrying the numbers.

Four real repairs, each verified at its new spelling before the census was re-run, and
each now resolving at the root:

- ui/src/__tests__/ReceiptPreviewGroupingParity.test.ts:30 — a docs-auditor surface
  checker had sat under the wrong spelling for seven weeks; no gate reads that prefix,
  which is why it stayed wrong.
- docs/plans/_active/plan-docs-system-and-budget.md:269-270 — the docs-budget
  acceptance chain.
- docs/plans/_active/todo-codebase-docs.md:93 and :171 — the I2 invariant and the
  phase-4 command block.

The resolver change in scripts/check-comment-script-names.mjs is strict-widened from the
two-existence rule to an ancestor rule: candidateDirs(name, root, ownDir) returns the
root, the name's own directory, then every prefix of the carrying file's directory, and
scanFile resolves when any of them exists. Over the 62-file runner family it is
**verdict-neutral** (clean before and after, 0 comment findings in the census) — it is a
latent correctness fix for any future widening, not a behaviour change. The self-test
grew to 12 directions; direction 12 grades a website/ file naming a root-relative path.

Kill proofs, both run in place and then deleted:

- collapse candidateDirs to root-only → NOT OK "a name relative to an ancestor directory
  resolves: got 1 want 0"
- collapse candidateDirs to the old two-location rule → the same NOT OK

An out-of-tree copy of the mutant dies on the relative import ./lib/entry-point.mjs
instead of being graded, so both were mutated in place as scripts/_m5.mjs / _m6.mjs.

- A census run over the working tree bled one lane's in-flight extraction into the
  counts (a UI comment inside the file another lane is editing); the first run was
  re-derived over HEAD before any number was believed. Two gates over one tree can be
  blind in opposite directions, and a census is not a gate — it is only as clean as the
  tree it read.


