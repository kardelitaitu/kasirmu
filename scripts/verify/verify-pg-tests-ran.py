"""Fail a verification run whose Postgres cases silently did not execute.

Why this exists.  In `apps/cloud-server`, `crates/kasirmu-api` and `platform/sync` a
Postgres-gated test does not use `#[ignore]`.  It probes for a database, prints
an "… test skipped …" line through `eprintln!`, and then `return`s.  A `return`
is a PASS to the runner, so `cargo test` exits 0 and the summary reads
`347 passed; 0 failed` on a machine with no container.  Measured 2026-09-15 at
tip `8eec36261`: of 354 reported-ok cases in `kasirmu-cloud`, 36 printed a skip
and therefore verified nothing -- 10.2% of a clean-looking green.

It is worse than merely quiet.  The skip line cannot be grepped out of a default
run either, because libtest captures and discards the stdout/stderr of tests that
PASS.  A condition written as "the log must show zero skipped lines" is therefore
satisfied by the exact run that verified least.  `-- --nocapture` is the only
thing that makes the message reach the log, and this script demands it.

Scope note, and it matters: CI is NOT the broken environment.
`dev-ci.yml:205`-`:220` declares a `postgres:17-alpine` service and sets
`OZ_TEST_PG_URL` at job level, and every gated test reads that variable first, so
in CI these arms connect and those cases really run.  That is also why the obvious
"cleanup" -- converting the arms to `#[ignore]`, the idiom `platform/sync` already
uses elsewhere -- would be a regression: nothing in `scripts/` or `.github/` passes
`--run-ignored`, so `#[ignore]` removes 62 PG cases from the only environment that
executes them.  This script deliberately changes no test. In its plain mode it grades a local run
a human or a lane asked to *verify* something.

It IS wired into CI, but only through `--nextest-junit` -- a different mode, added
2026-09-25 in `15192c315a` to fail CI when nextest retries mask a flaky test. That
wiring does not run cargo and does not exercise the skip-arm channel below. (This
paragraph used to say "not wired into any workflow", which was true on 2026-09-16 when
it was written and stopped being true nine days later; corrected 2026-10-26.)

Two independent checks, because one channel already lied once here:
  1. LOG    -- a `--nocapture` run must print zero skip events.
  2. SOURCE -- the tree must still contain the skip arms.  Without this, deleting
     the `eprintln!` while keeping the `return` makes check 1 vacuously green,
     which is "decoration wearing a guard" (the `30c2470e9` lesson in this repo's
     own records).

Run:
    python scripts/verify/verify-pg-tests-ran.py                     # runs cargo itself
    python scripts/verify/verify-pg-tests-ran.py --log captured.log   # grade an existing log
    python scripts/verify/verify-pg-tests-ran.py --self-test          # prove both directions
Exit 0 = clean, 1 = findings or unprovable run.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET
from pathlib import Path

TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root


ROOT = Path(__file__).resolve().parents[2]

CRATES = ["kasirmu-cloud", "kasirmu-api", "platform-sync"]

# Source trees the arm census walks. Deliberately a filesystem walk, not
# `git ls-files`: subprocess with captured stdio is denied under some agent
# sandboxes, and a guard that cannot run is not a guard.
SRC_TREES = ["apps", "crates", "platform", "modules", "foundation"]

# An arm = an `eprintln!` whose literal says "skip". IGNORECASE covers the case
# folding; an earlier revision also spelled out [Ss][Kk][Ii][Pp], which is
# redundant under the flag and was simplified only after --self-test confirmed the
# census byte-identical at 64/12, not on the assumption that it was.
ARM_RE = re.compile(r'eprintln!\s*\(\s*"[^"]*skip', re.IGNORECASE)

# ── The SOURCE channel is armed with TWO guards, not one, and both directions
#    are planted in --self-test.
#
# A bare "arms > 0" check catches only total blindness. If a lane rewrites the
# messages ("PG test unavailable, continuing") or a parser drifts, the census
# quietly shrinks 64 -> 40 and a green still prints. This repo already learned
# that lesson twice, and `AGENTS.md` records both cases: `402b11660` replaced
# `popupBackgroundCompliance`'s five `toBeGreaterThan(0)` floors with "magnitude
# floors set with headroom below the value each was measured from", each failure
# naming the baseline it fell from, AND a graded-set identity check; and
# `b65ced27a` gave `themeTokenCompliance` floors on nested reads (>= 60) and on
# distinct inner names (>= 15) so "a harvest that stops descending reads red".
# The plant that settles it, quoted from that page: with a gradable rule filtered
# out of the graded door, "all four magnitude floors passed and only the identity
# check fired -- a floor on size and a check on membership are different guards,
# and this suite needs both." Same reasoning here: ARM_FLOOR bounds the size,
# ARM_CRATES bounds the membership, and a partition that sums correctly can still
# be walking a silently narrowed population.
#
# Measured baseline: 103 arms across 16 test files in 3 crates. Moved 64 -> 66 -> 68 -> 84 -> 88 -> 95 -> 97 -> 103:
# +16 across cloud-server (quota detector, reconciliation, stock guard, trigger ports)
# and platform-sync; +4 measured 2026-09-27; +7 measured 2026-10-22 (+4 in kasirmu-api/src/pg_tests.rs
# to 19, plus email_pg and db_tests additions); +2 measured 2026-12-10, BOTH landing in the ONE
# file it already counted (kasirmu-api/src/pg_tests.rs 19 -> 21, one arm apiece from d32121f0c
# and 0df08b108, while every other arm file held its count exactly); +6 measured 2026-12-22 on the
# in-window tree -- case 3 of this self-test reported 103 and failed the pin at 97, which is the
# signal working as designed. The membership channel stayed empty, so every extra arm sits in a
# file the census already counted: the population grew in size, not in scope. The floor is NOT
# moved with it: 103 received arms push the
# census further above the floor, which is the direction this guard is meant to
# tolerate, and re-raising the floor would erode the headroom that absorbs a
# legitimate conversion.
#
# +5 measured 2026-12-23: the same 16 files grew (kasirmu-api/src/pg_tests.rs
# 21 -> 23, plus single arms in the cloud-server and sync stores). Membership is
# unchanged, so this is population size, not scope; the floor stays put.
ARM_FLOOR = 65  # headroom below 97: absorbs a legitimate conversion, fires on drift
# +1 measured 2026-12-24: one new arm in crates/kasirmu-api/src/routes/settings_tests.rs
# (a PG-gated settings case that prints its skip and returns). Membership unchanged --
# the arm sits in a crate the census already walks -- so this is population size, not
# scope, and the floor stays put.
# +1 measured 2026-12-25: one new arm in apps/cloud-server/src/email_pg_tests.rs
# (13 -> 14, the scheduled-report dedupe loop), added by 486463c1b. Membership is
# unchanged -- the arm sits in a crate the census already walks -- so this is
# population size, not scope; the floor stays put.
# +1 measured 2026-12-25: one new arm in apps/cloud-server/src/sync_store_tests.rs
# (pg_integration_location_materialize_quota_axis, the locations-quota
# materialize PG case). Membership unchanged -- the arm sits in a crate the
# census already walks -- so this is population size, not scope, and the
# floor stays put.
# +1 measured 2026-12-26: one new arm in crates/kasirmu-api/src/lib_tests.rs
# (the shared pg_router helper behind the two PG router round-trips; one
# helper, one arm, however many callers). Membership unchanged -- the arm
# sits in a crate the census already walks -- so the floor stays put.
# +16 measured 2026-12-26: the kasirmu-api gap-closure lanes landed their
# throwaway-PG cases after the 112 pin (5e3b476e1): pg/sales_tests.rs
# 0 -> 11 (b58a38e64), and one arm each in pg/categories_tests.rs and
# pg/settings_tests.rs (b91889159), pg/products_tests.rs (526d4985f),
# pg/tax_rates_tests.rs (e82d99daf) and routes/memos_tests.rs (a4305b6fb).
# Every arm is the loud shape this census exists to count -- an eprintln!
# skip line, then return without pg-tests and panic! with it -- so the
# silent channel still measures 0 and nothing was weakened to get here.
# Attribution was per-file at 5e3b476e1 (112) vs HEAD (128) vs the
# worktree (128): the whole delta is committed api test code, uncommitted
# lanes in other crates contribute none of it. Membership is unchanged --
# all six files sit in crates/kasirmu-api, a crate the census already
# walks -- so this is population size, not scope, and the floor stays put.
# +23 measured 2026-12-26 (PR #160 round 1): per-file census at the 134 pin
# (b838f1f58) vs HEAD (157) attributes the whole delta to committed cloud-server
# PG test code -- sync_store_tests.rs 12 -> 17, outbox_tests.rs 0 -> 4,
# sync_store/conflicts_tests.rs 0 -> 4, migrate_sqlite_to_pg_tests.rs 4 -> 6,
# image_gc_tests.rs 2 -> 4, outbound_webhooks_tests.rs 0 -> 2, single arms in
# db/email_pg/main/prune/quota_detector/webhooks tests, and redis_backend_tests.rs
# 2 -> 0. Membership is unchanged -- every file sits in apps/cloud-server, a tree
# the census already walks -- so this is population size, not scope, and the
# floor stays put. The silent channel's one measured site was a detector false
# positive, not a quiet test: image_gc_tests.rs abandons through
# throwaway_pg_db, which prints its skip, but that helper name was missing from
# PG_HELPER_RE so resolution never found the print; the name (and pg_pool) are
# in the list now, with a fixture pinning the shape.
# +6 measured 2026-12-26 (PR #159 round 3): per-file census at the 128 pin
# (e8739290f) vs HEAD (134) attributes the whole delta to committed PG
# test code added since -- quota_detector_tests.rs 5 -> 6 (262fe5533),
# image_gc_tests.rs 0 -> 2 (6afb146c6), midtrans_ledger_tests.rs 0 -> 2
# (8bcc9c736) and routes/images_tests.rs 0 -> 1 (3f1408e82), 23 -> 26
# files. Every arm is the loud eprintln! skip shape this census counts,
# the silent channel still measures 0, and all four files sit in trees
# the census already walks (apps/cloud-server, crates/kasirmu-api), so
# membership is unchanged -- population size, not scope -- and the floor
# stays put.
# +1 measured 2026-12-26 (PR #160 round 5): b093c6b4b added one loud
# eprintln! skip arm in email_pg_tests.rs (15 -> 16) with the renamed-SKU
# popularity PG test; membership unchanged, floor stays put.
# +19 measured 2026-12-28: per-file census at the 158 pin (d69c08875) vs
# HEAD (170) attributes +12 to committed PG test code added since --
# migrate_sqlite_to_pg_tests.rs 6 -> 8, email_pg/queue_worker_tests.rs
# 0 -> 1, pg/memos_tests.rs 0 -> 4, pg/plans_tests.rs 0 -> 1,
# pg/sales_tests.rs 11 -> 13, pg/terminals_tests.rs 0 -> 1 and
# routes/sales_tenant_tests.rs 0 -> 1 (28 -> 33 files) -- plus +1 in this
# slice (pg_init_reconciliation.rs, the legacy boolean-flag convergence
# case), and +6 more that were always there but invisible: counts_as_arm
# searched one line at a time, so a rustfmt-wrapped eprintln!( / "SKIP: ..."
# arm never counted (pg_init_reconciliation.rs memo case, db_tests.rs
# cutover case, pg_tests.rs concurrent-adjust case, routes/settings_tests.rs
# three cases; this slice's own arm was the seventh wrapped one, which is
# how the blindness was found). The predicate now searches the joined
# pair of lines, with a self-test fixture. Every arm is the loud
# eprintln! skip shape this
# census counts, the silent channel still measures 0, and every file sits
# in a tree the census already walks (apps/cloud-server, crates/kasirmu-api),
# so membership is unchanged -- population size, not scope -- and the
# floor stays put.
# +2 measured 2026-12-29: per-file census at the 177 pin (2bfe54427) vs
# HEAD (608c51cef) attributes the whole delta to one file --
# crates/kasirmu-api/src/pg/sales_tests.rs 13 -> 15, the two foreign-parent
# line cases added by 449a7fb0f (the pg_sales_line_filed_under_foreign_sale
# and pg_sales_refund_line_filed_under_foreign_refund cases), each with the
# loud eprintln! skip arm this census counts (return without pg-tests,
# panic! with it). The file count holds at 33 and membership is unchanged
# -- the arms sit in crates/kasirmu-api, a tree the census already walks --
# so this is population size, not scope, the silent channel still measures
# 0, and the floor stays put.
# +2 measured 2026-12-29 (PR #182): per-file census at the 179 pin
# vs HEAD attributes the whole delta to one file --
# apps/cloud-server/tests/pg_init_reconciliation.rs 5 -> 7, the two
# boolean CHECK cases added by 68f1291cb8 (the migrated-schema and
# fresh-schema PG proofs), each with the loud eprintln! skip arm this
# census counts. The file count holds at 33 and membership is unchanged
# -- the arms sit in apps/cloud-server, a tree the census already walks
# -- so this is population size, not scope, the silent channel still
# measures 0, and the floor stays put.
# +2 measured 2026-12-29 (PR #183): per-file census at the 181 pin (main)
# vs HEAD attributes the whole delta to two new files --
# crates/kasirmu-api/src/pg/refunds_tests.rs 0 -> 1 and
# crates/kasirmu-api/src/pg/sales_list_tests.rs 0 -> 1, the PG list cases
# added by b68abaf4a (ADR-87 D1 sales/refunds list endpoints), each with
# the loud eprintln! skip arm this census counts. The file count moves
# 33 -> 35 and membership is unchanged -- the arms sit in
# crates/kasirmu-api, a tree the census already walks -- so this is
# population size, not scope, the silent channel still measures 0, and
# the floor stays put.
# +23 measured 2026-12-30 (PR #184): per-file census at the 183 pin
# (f2ddd1fed) vs the worktree attributes the whole delta to five files --
# apps/desktop-tauri/src/commands/local_api_lan_tests.rs 0 -> 14 and
# local_api_command_tests.rs 0 -> 4 and crates/kasirmu-local-api/src/
# lan_tests.rs 0 -> 3 (the ADR-88 LAN cases: a host with no assigned
# private interface prints its skip and returns, the same loud shape this
# census counts, even though the missing resource is an interface rather
# than Postgres), crates/kasirmu-api/src/pg/inventory_tests.rs 0 -> 1 and
# apps/cloud-server/src/sync_store_tests.rs 17 -> 18 (PG cases proper).
# The file count moves 35 -> 39; the three ARM_CRATES each still hold
# arms, the silent channel still measures 0, and the floor stays put.
# +4 measured 2026-12-31 (PR #188): per-file census at main (5f052be55)
# vs the reconcile worktree attributes the whole delta to two files --
# apps/cloud-server/src/webhooks_tests.rs 4 -> 5 (a PG webhook case) and
# apps/desktop-tauri/src/commands/local_api_lan_tests.rs 14 -> 17 (LAN
# cases with no assigned private interface, the same loud skip shape).
# The file count holds at 39, membership is unchanged, the silent
# channel still measures 0, and the floor stays put.
# +2 measured 2027-01-01 (PR #193): per-file census at the 210 pin
# (origin/main) vs HEAD attributes the whole delta to one new file --
# crates/kasirmu-api/src/pg/exchange_rates_tests.rs 0 -> 2, the legacy
# non-positive-rate case added by 3dfc21ba6 and the legacy
# same-currency/non-canonical-date case added by be28c063a, each with
# the loud eprintln! skip arm this census counts (return without
# pg-tests, panic! with it). The file count moves 39 -> 40 and
# membership is unchanged -- the arms sit in crates/kasirmu-api, a
# tree the census already walks -- so this is population size, not
# scope, the silent channel still measures 0, and the floor stays put.
# +1 measured 2027-01-01 (PR #195): per-file census at the 212 pin
# (origin/main) vs HEAD attributes the whole delta to one file --
# apps/cloud-server/src/sync_store_tests.rs 18 -> 19, the PG ledger
# materializer case added by fb2666ee4
# (pg_ledger_materializer_is_idempotent_and_tenant_scoped), with the
# loud eprintln! skip arm this census counts (return without pg-tests,
# panic! with it). The file count holds at 40 and membership is
# unchanged -- the arm sits in apps/cloud-server, a tree the census
# already walks -- so this is population size, not scope, the silent
# channel still measures 0, and the floor stays put.
# +5 measured 2027-01-02 (PR #198): per-file census at the 213 pin
# (origin/main) vs HEAD attributes the whole delta to two files --
# apps/desktop-tauri/src/commands/local_api_lan_tests.rs 17 -> 20 (the
# LAN primary-move cases, each printing its no-assigned-private-
# interface skip and returning) and platform/sync/src/
# pg_transport_tests.rs 8 -> 10 (the two arms of
# push_chunk_failure_must_not_roll_back_accepted_chunks, loud
# eprintln! skip shape: return without pg-tests, panic! with it).
# The file count holds at 40 and membership is unchanged -- the arms
# sit in trees the census already walks -- so this is population
# size, not scope, the silent channel still measures 0, and the
# floor stays put.
# +1 measured 2027-01-02 (PR #199): per-file census at the 218 pin
# (origin/main) vs HEAD attributes the whole delta to one file --
# apps/desktop-tauri/src/commands/local_api_lan_tests.rs 20 -> 21, the
# discovery_toggle_audit_binds_to_authorized_store case added by
# 4b7da5a2c, with the loud eprintln! skip arm this census counts (a host
# with no assigned private interface prints its skip and returns). The
# file count holds at 40 and membership is unchanged -- the arm sits in
# a tree the census already walks -- so this is population size, not
# scope, the silent channel still measures 0, and the floor stays put.
# +1 measured 2027-01-02 (PR #204): per-file census at the 219 pin
# (origin/main) vs HEAD attributes the whole delta to one file --
# crates/kasirmu-api/src/pg/exchange_rates_tests.rs 2 -> 3, the
# pg_garbage_magnitude_rates_are_refused_and_never_returned case added
# by 92bd7dfe3c, with the loud eprintln! skip arm this census counts
# (return without pg-tests, panic! with it). The file count holds at
# 40 and membership is unchanged -- the arm sits in crates/kasirmu-api,
# a tree the census already walks -- so this is population size, not
# scope, the silent channel still measures 0, and the floor stays put.
ARM_BASELINE = 220  # measured 2027-01-02 -- see the census history above
# Per-crate membership: each crate that owns arms today must keep at least one.
# Renaming a file survives this; a whole crate's arms going uncounted does not,
# which is the "fix landed in one crate, 17 left behind" failure in another form.
ARM_CRATES = ("apps/cloud-server", "crates/kasirmu-api", "platform/sync")

# A skip EVENT in test output: the word "skip" as its own word, on a line that is
# NOT a runner result line. The exclusion is the whole point --
# `test sync_store::tests::sqlite_unstamped_payload_is_skipped_not_flagged ... ok`
# contains "skipped" and is a test NAME, not a skip. Counting it would report a
# false finding on a machine that has Postgres.
SKIP_RE = re.compile(r"\bskip(?:ped|s|ping)?\b", re.IGNORECASE)
RESULT_LINE_RE = re.compile(r"^\s*(?:test\s+\S+\s+\.\.\.\s|\s*test result:|running \d|\[\s*\d+/)")

SUMMARY_RE = re.compile(
    r"test result: (?:ok|FAILED)\.\s+(\d+) passed;\s+(\d+) failed;\s+(\d+) ignored"
)

# Nextest prints a different summary shape; see the diagnosis in grade().
NEXTEST_SUMMARY_RE = re.compile(r"^\s*Summary\s*\(\s*[\d,]+\s+tests?\s+run", re.MULTILINE)

# libtest's per-test failure line, captured by group so the report can NAME the
# failing test rather than only counting it.
FAILED_TEST_RE = re.compile(r"^\s*test\s+(\S+)\s+\.\.\.\s+FAILED\s*$", re.MULTILINE)


def _arm_body(lines: list[str], start: int) -> list[str]:
    """Lines of the skip arm's own block, from `start` up to where it closes.

    "Where it closes" = the first following line that starts with `}` at an
    indent no greater than the eprintln's. Without this the census reads the
    *neighbouring* match arm and calls it a skip:
    crates/kasirmu-security/src/lib_tests.rs:95 ends its `KeyUnavailable` arm with a
    bare `}`, and the `panic!` two lines later belongs to `Err(other)`, a
    different arm that genuinely does fail. Reading across the boundary would
    count a print-and-continue fallback as a silent pass.
    """
    base = len(lines[start]) - len(lines[start].lstrip())
    body: list[str] = []
    for line in lines[start + 1 :]:
        stripped = line.strip()
        if not stripped:
            continue
        indent = len(line) - len(line.lstrip())
        if stripped.startswith("}") and indent <= base:
            break
        body.append(line)
    return body


# An arm abandons the test if its own block returns, panics, or propagates `None`
# (a helper's skip). Note the macros are matched as `name!` followed by `(`:
# `\bpanic!\b` NEVER matches, because `!` is a non-word character and `(` after it
# is also non-word, so there is no boundary to assert. That bug made this census
# silently `return`-only until it was caught by probing an excluded site.
ABANDON_RE = re.compile(r"\breturn\b|(?:\bpanic!|\bfail!|\bunreachable!)\s*\(")
PROPAGATE_RE = re.compile(r"^\s*None\s*,?\s*$", re.MULTILINE)


def is_comment_line(line: str) -> bool:
    s = line.lstrip()
    return s.startswith("//") or s.startswith("/*") or s.startswith("*")


def counts_as_arm(lines: list[str], i: int) -> bool:
    """The single arm predicate, shared by the tree walk and the self-test.

    Shared on purpose: `arm_abandons` already has a docstring promising one
    implementation so a fixture cannot drift from the scan, and the comment rule
    was about to be added to only one of the two call sites -- which would have
    made the fixture prove something the census does not do.
    """
    line = lines[i]
    if is_comment_line(line):
        return False
    # rustfmt wraps a long eprintln! as `eprintln!(` / `"SKIP: ..."` on
    # two lines, and a per-line ARM_RE cannot see that arm at all
    # (measured 2026-12-28: 7 live arms were invisible this way, in
    # pg_init_reconciliation.rs, db_tests.rs, pg_tests.rs and
    # routes/settings_tests.rs, while the silent channel -- which
    # searches joined body text -- saw them fine). Search the line
    # joined with its successor; ARM_RE still requires the quote
    # immediately after the paren, so a following unrelated string
    # cannot fabricate an arm.
    # Join ONLY the wrapped shape (the line ends at the open paren):
    # joining every line with its successor also matches at the line
    # BEFORE a one-line arm, double-counting the whole census
    # (measured: 170 -> 346 on the first attempt).
    if re.search(r"eprintln!\s*\(\s*$", line) and i + 1 < len(lines):
        joined = line + "\n" + lines[i + 1]
    else:
        joined = line
    if not ARM_RE.search(joined):
        return False
    return arm_abandons(lines, i)


def arm_abandons(lines: list[str], start: int) -> bool:
    """Does the skip at `lines[start]` actually give up on the test?

    One implementation, used by both the census and the self-test, so a fixture
    can never drift away from what the tree scan does.
    """
    joined = "\n".join(_arm_body(lines, start))
    return bool(ABANDON_RE.search(joined) or PROPAGATE_RE.search(joined))


def count_source_arms(root: Path | None = None) -> tuple[int, dict[str, int]]:
    """Return (arm_count, per_file) for print-then-abandon skip arms in test files.

    Two shape rules, not a filename allowlist, so the census cannot silently
    widen as files are renamed:
      * only test code -- path contains `_tests` or a `tests/` segment, which
        excludes production `eprintln!` notes like the WAL-checkpoint line in
        crates/kasirmu-cli/src/commands/backup.rs;
      * only arms that actually abandon the test -- a `return`, `panic!`, `fail!`,
        `unreachable!` or a bare `None` *inside the arm's own block*. The bare
        `None` is how a helper propagates a skip to its callers (both arms in
        apps/cloud-server/src/redis_backend_tests.rs:85/:89 are that shape, and
        their callers then do `let Some(..) = helper() else { return }`).
    """
    base_root = root if root is not None else ROOT
    per_file: dict[str, int] = {}
    for tree in SRC_TREES:
        base = base_root / tree
        if not base.is_dir():
            continue
        for path in base.rglob("*.rs"):
            rel = path.relative_to(base_root).as_posix()
            if "_tests" not in rel and "/tests/" not in rel:
                continue
            try:
                lines = path.read_text(encoding="utf-8").splitlines()
            except (OSError, UnicodeDecodeError):
                continue
            hits = 0
            for i in range(len(lines)):
                # Comment exclusion lives inside counts_as_arm, shared with the
                # self-test's fixture helper so the two cannot drift. Measured
                # 2026-09-15: 0 of the 64 counted arms sit on a comment line, so
                # the rule changes today's number by nothing -- it removes a way
                # the number could be inflated later without anyone noticing.
                if counts_as_arm(lines, i):
                    hits += 1
            if hits:
                per_file[rel] = hits
    return sum(per_file.values()), per_file


# ── The SILENT channel ──────────────────────────────────────────────────────
# A second, separately-reported census. ARM_RE needs an `eprintln!` containing
# "skip", so a test that abandons on a PG helper's `None` with a bare
# `else { return; }` is INVISIBLE to the arm census above: it runs, gives up,
# and is reported as a pass, without printing anything the census can count.
# Eight such sites were found on 2026-09-28 and feature-gated; this channel
# exists so the class cannot go unseen again.
#
# Reported as a NOTE, never as a FAIL, deliberately: these sites are legal
# today (they are behind `pg-tests` gates), so a channel that failed on them
# would be a permanently-red tool, which is the failure mode "a gate people
# learn to ignore". What it buys is visibility: the number is printed every
# run, next to the census that cannot see it.
#
# CORRECTION 2026-11-13: the note this channel printed was FALSE on this tree,
# and the fault was the detector's, not the tests'. It read only a 60-line
# window per test, so a test that abandons through a SHARED helper -- where the
# `eprintln!` lives in the helper's body, tens of lines above -- counted as
# silent even though the run prints the reason. All eight sites the note named
# (`pg_trigger_ports.rs` 6 via `harness`, `sync_api_tests.rs` 2 via
# `pg_router_with_pool_size`) are loud that way: each helper prints a `SKIP:` /
# `skipped:` line before returning `None`. The window is kept (it is what makes
# the per-test case provable) and the detector now RESOLVES the PG helper the
# test calls and looks for the skip print in that helper's own body.
PG_HELPER_RE = re.compile(
    r"\b(harness|throwaway_db|throwaway_pg_db|throwaway_test_pool|empty_throwaway_db"
    r"|admin_client|pg_router_with_pool_size|raw_pool|connect_postgres|test_pool"
    r"|pg_pool|pg_state)\s*\("
)
SILENT_ABANDON_RE = re.compile(r"else\s*\{[^}]{0,120}?\breturn\b", re.S)
TEST_FN_RE = re.compile(r"^\s*#\[(?:tokio::)?test")
# Matches the census's own visibility rule, so a site the arm census CAN see is
# not double-reported here.
SKIP_PRINT_RE = re.compile(r'eprintln!\s*\(\s*"[^"]*skip', re.IGNORECASE)
# R13 (owner, 2026-09-20): the two Redis arms are left as they are by ruling.
SILENT_EXCLUDE = ("redis_backend_tests.rs",)
FUNC_DEF_RE = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)\s*[(<]"
)


def _function_bodies(lines: list[str]) -> dict[str, str]:
    """Map every `fn` name in the file to its body text.

    Sliced to the first following line that is exactly `}` in column 0, which is
    how every helper in these test files closes. A nested block's brace is
    indented, so this cannot stop early -- and if a file ever formats one at
    column 0 the slice just runs long, which can only make a helper look LOUDER,
    never quieter, so the failure direction is the safe one.
    """
    bodies: dict[str, str] = {}
    for i, line in enumerate(lines):
        m = FUNC_DEF_RE.match(line)
        if not m:
            continue
        end = len(lines)
        for j in range(i + 1, len(lines)):
            if lines[j].rstrip() == "}":
                end = j + 1
                break
        bodies.setdefault(m.group(1), "\n".join(lines[i:end]))
    return bodies


def silent_abandons_in(lines: list[str]) -> int:
    """Count test fns that abandon on a PG helper with no skip message.

    Operates on `lines` rather than a path so the self-test can plant both
    directions as fixtures, the same way `counts_as_arm` is shared between the
    tree walk and the self-test.
    """
    bodies = _function_bodies(lines)
    total = 0
    for i, line in enumerate(lines):
        if not TEST_FN_RE.match(line):
            continue
        body = "\n".join(lines[i : i + 60])
        if not PG_HELPER_RE.search(body) or not SILENT_ABANDON_RE.search(body):
            continue
        if SKIP_PRINT_RE.search(body):
            continue  # the arm census can see this one
        # A shared helper that prints the reason IS loud, even though the
        # message lies outside this test's 60-line window. Resolve each PG
        # helper the test calls against its definition in the same file.
        if any(
            SKIP_PRINT_RE.search(bodies.get(m.group(1), ""))
            for m in PG_HELPER_RE.finditer(body)
        ):
            continue
        total += 1
    return total


def count_silent_abandons(root: Path | None = None) -> tuple[int, dict[str, int]]:
    """Tree-wide counterpart to `count_source_arms`, over the same files."""
    base_root = root if root is not None else ROOT
    per_file: dict[str, int] = {}
    for tree in SRC_TREES:
        base = base_root / tree
        if not base.is_dir():
            continue
        for path in base.rglob("*.rs"):
            rel = path.relative_to(base_root).as_posix()
            if "_tests" not in rel and "/tests/" not in rel:
                continue
            if rel.endswith(SILENT_EXCLUDE):
                continue
            try:
                lines = path.read_text(encoding="utf-8").splitlines()
            except (OSError, UnicodeDecodeError):
                continue
            hits = silent_abandons_in(lines)
            if hits:
                per_file[rel] = hits
    return sum(per_file.values()), per_file


def parse_log(text: str) -> dict:
    passed = failed = ignored = 0
    events: list[str] = []
    for line in text.splitlines():
        m = SUMMARY_RE.search(line)
        if m:
            passed += int(m.group(1))
            failed += int(m.group(2))
            ignored += int(m.group(3))
            continue
        if SKIP_RE.search(line) and not RESULT_LINE_RE.search(line):
            events.append(line.strip())
    return {"passed": passed, "failed": failed, "ignored": ignored, "events": events}


def run_cargo(crates: list[str], serialize: bool = False) -> tuple[int, str]:
    cargo = shutil.which("cargo")
    if cargo is None:
        return 127, "cargo not found on PATH; nothing was run"
    chunks: list[str] = []
    rc = 0
    for krate in crates:
        # `--all-features` because CI's own command is
        # `cargo nextest run --workspace --all-features` (dev-ci.yml:1047). Without
        # it, a test module sitting behind a feature gate never compiles, so this
        # runner would report fewer cases than the environment it is being compared
        # to -- the same under-read, arriving from the opposite direction.
        cmd = [cargo, "test", "-p", krate, "--all-features", "--", "--nocapture"]
        if serialize:
            # See the harness note in main(): one base-DB-writing test in
            # apps/cloud-server skips under the default parallel harness on every
            # run and never under this one, so "0 events" means different things
            # depending on which was used, and the flag has to be declared, not
            # inferred from context.
            cmd.append("--test-threads=1")
        print(f"$ {' '.join(cmd)}", file=sys.stderr)
        # check=False: a failing test run is data for the grader, and
        # the return code is folded into rc below.
        proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True,
                              check=False)
        chunks.append(proc.stdout or "")
        chunks.append(proc.stderr or "")
        if proc.returncode != 0:
            rc = proc.returncode
    return rc, "\n".join(chunks)


def source_findings(arms: int, per_file: dict[str, int]) -> list[str]:
    """The SOURCE channel's guards, as a function so both directions are plantable.

    Three checks, deliberately of different kinds -- a magnitude floor and a
    membership check are not substitutes for each other (see ARM_FLOOR's note):
      1. total arms below the floor  -> parser drift or a mass message rewrite;
      2. a crate that owns arms today contributing none -> a whole-crate loss;
      3. census exactly zero         -> the vacuity case that makes LOG meaningless.
    Returns [] when the census is healthy.
    """
    notes: list[str] = []

    if arms == 0:
        notes.append(
            "SOURCE: zero skip arms found in the tree. The LOG channel is now\n"
            "      vacuous: either the arms were genuinely converted to a mechanism\n"
            "      that reports a number, or the eprintln! lines were deleted while\n"
            "      the `return` stayed. Re-read this file's shape rules before\n"
            "      believing any green it prints."
        )
        return notes

    if arms < ARM_FLOOR:
        notes.append(
            f"SOURCE: {arms} arms is below the floor of {ARM_FLOOR} (baseline\n"
            f"      {ARM_BASELINE} measured 2027-01-02 across 40 files).\n"
            "      A silent shrink is the failure this floor exists for: if the\n"
            "      messages were reworded, or a shape rule narrowed, the census\n"
            "      drops and a green still prints. Diff\n"
            "      `--census-only` against the table in docs/plans/_done/done-todo-open-debt-program.md\n"
            "      Phase 5 before proceeding."
        )

    for crate in ARM_CRATES:
        if not any(rel.startswith(crate + "/") for rel in per_file):
            notes.append(
                f"SOURCE: no arms counted anywhere under `{crate}/`, though it owns\n"
                "      arms at baseline. A magnitude floor can pass while one crate\n"
                "      goes wholly uncounted -- that is the membership case, and it\n"
                "      is what 'fixed in one crate, the rest left behind' looks like\n"
                "      from the census side."
            )
    return notes


def grade(text: str, arms: int, per_file: dict[str, int], *, proven: bool,
          harness: str = "parallel (default harness)", root: Path | None = None) -> int:
    report = parse_log(text)
    ok = True
    print(f"      harness: {harness}")

    findings = source_findings(arms, per_file)
    if findings:
        for note in findings:
            print("FAIL  " + note)
        ok = False
    else:
        print(f"ok    SOURCE: {arms} skip arms across {len(per_file)} test files in "
              f"{len({r.split('/')[0] + '/' + r.split('/')[1] for r in per_file})} crates"
              f" -- TREE-WIDE census, not the selected crate's (floor {ARM_FLOOR},"
              f" baseline {ARM_BASELINE})")

    # The SILENT channel. Informational by design -- see its block above for
    # why it is never a FAIL. Printed unconditionally, because a number nobody
    # sees is the same as no number.
    silent, silent_files = count_silent_abandons(root=root)
    if silent:
        worst = sorted(silent_files.items(), key=lambda kv: -kv[1])[:3]
        where = ", ".join(f"{k.split('/')[-1]} {v}" for k, v in worst)
        print(f"note  SILENT: {silent} test fn(s) abandon on a PG helper's `None`\n"
              f"      with no skip message, so the census above cannot count them\n"
              f"      (heaviest: {where}). Each one runs, gives up, and reports a\n"
              f"      pass. They are `pg-tests`-gated today, which is why this is a\n"
              f"      note and not a failure.")
    else:
        print("ok    SILENT: no test abandons on a PG helper without saying so")

    if not report["passed"] and not report["failed"]:
        print("FAIL  LOG: no `test result:` summary line found.")
        if NEXTEST_SUMMARY_RE.search(text):
            # Diagnosed, not guessed: CI's own command is `cargo nextest run
            # --workspace --all-features` (dev-ci.yml:1047), so a lane grabbing the
            # nearest green will hand this tool a nextest log. It must not be read
            # as libtest output, and the two are NOT interchangeable in meaning:
            # nextest's "N skipped" counts tests it deliberately did not run
            # (filters, `#[ignore]`), whereas this tool's skip EVENT is a test that
            # DID run, printed, and returned as a pass. Reparsing one as the other
            # would manufacture exactly the false clean this file exists to refuse.
            print("      This looks like `cargo nextest` output (a `Summary (N tests")
            print("      run: …)` line). The two formats are not interchangeable:")
            print("      nextest's `skipped` counts tests deliberately NOT run, while")
            print("      the skip EVENT counted here is a test that ran, printed, and")
            print("      returned as a pass. Grading nextest output would need its own")
            print("      parser and its own semantics -- not a relabel of this one.")
            print("      Re-capture with `cargo test -p <crate> --all-features -- --nocapture`.")
        else:
            print("      A run with no summary proves nothing; if you piped a log,")
            print("      check it is a cargo-test capture and not a build log.")
        return 1

    print(
        f"      RUN: {report['passed']} passed; {report['failed']} failed; "
        f"{report['ignored']} ignored"
    )

    if report["failed"]:
        print(f"FAIL  LOG: {report['failed']} failed test(s) -- real failures, fix those first.")
        # Name them. Without this the report said "1 failed" and stopped, which is
        # strictly worse than `cargo test` itself: the guard captures cargo's stdout
        # in memory, so the raw output -- and the failing names, and the panic text
        # -- was discarded unless the caller passed --emit-log. Discovered by real
        # use on 2026-09-15, when a container that had just come up turned a masked
        # skip into a genuine failure this tool could report the COUNT of and not the
        # IDENTITY of.
        named = FAILED_TEST_RE.findall(text)
        for name in named:
            print(f"        FAILED  {name}")
        if not named:
            print("        (cargo reported failures but no `... FAILED` line was found")
            print("         in the captured output -- re-run with --emit-log to keep it.)")
        ok = False

    if report["events"]:
        # A skip event is itself proof the run was not suppressing output, so
        # `proven` cannot rescue this branch -- and it should not: this is a finding.
        print(f"FAIL  LOG: {len(report['events'])} silent skip event(s) -- cases that"
              " printed a skip and then returned, which the runner reports as PASS:")
        for ev in report["events"]:
            print(f"        {ev}")
        print()
        print("      These are NOT failures and NOT ignores. They are unverified")
        print("      tests wearing a pass, and the summary line cannot see them.")
        print("      Bring up the container -- see scripts/db/reset-dev-pg.sh:19-21 --")
        print("      or drop this run's claim to say 'local, PG cases unrun'.")
        ok = False
    elif not proven:
        # Load-bearing, not advisory. Absence of skip lines in a log that may not
        # have been captured with --nocapture is UNPROVABLE, and an earlier version
        # of this script printed a warning here and then exited 0 -- reproducing,
        # inside the tool built to catch it, the exact vacuous-green failure that
        # `.agents/reviews/done-todo-refactor-cloud-sync-agents-1.md:64` was wrong about all evening.
        print("FAIL  LOG: zero skip events, but the run is UNPROVEN.")
        print("      libtest suppresses a passing test's stdout, so a log captured")
        print("      without `-- --nocapture` reads identical whether 36 cases")
        print("      skipped or 0 did. A clean reading here cannot be distinguished")
        print("      from a suppressed one, and this tool does not report PASS on")
        print("      something it cannot see. Options:")
        print("        * run it without --log, so the cargo call is made here with")
        print("          --nocapture and the result is proven by construction;")
        print("        * or pass --assume-nocapture if YOU captured it that way --")
        print("          that moves the claim onto you, loudly, which is the point.")
        ok = False
    else:
        print("ok    LOG: zero skip events; every gated case actually executed.")
        if harness.startswith("serialized"):
            # The honest cost of the flag that makes this reachable: a serialized
            # run proves the cases ran, but proves nothing about behaviour under
            # the harness CI and `check.sh` actually use, which is the one that
            # reproduces the base-DB contention. Say it in the PASS, not after it.
            print("      note: this is a SERIALIZED run. It proves every case executed;")
            print("      it cannot show whether they interfere under the default")
            print("      parallel harness, which is what CI and scripts/check.sh use.")
        elif harness.startswith("parallel"):
            print("      note: parallel run -- a zero here is the strong result, since")
            print("      it means no case lost the base-DB contention.")

    print("\n" + ("PASS" if ok else "FAIL"))
    return 0 if ok else 1


# --- self-test ---------------------------------------------------------------
# A guard nobody can prove is failable is decoration. Both directions are
# planted in memory: no fixture file is ever written to the tree.
CLEAN_LOG = """
running 12 tests
test a::pg_integration_one ... ok
test a::sqlite_unstamped_payload_is_skipped_not_flagged ... ok
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
"""

DIRTY_LOG = """
running 12 tests
PG sync-store integration test skipped: cannot create throwaway DB
test a::pg_integration_one ... ok
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
"""


# ── The nextest channel: JUnit XML, because the retry signal is not in stdout ──
#
# grade() refuses a nextest stdout log, and that refusal was the whole truth only
# until this section existed. A test rescued on its second attempt prints no
# `skipped:` line, so neither the SOURCE census nor the LOG channel above can see
# it; nextest's own summary does say `2 tests run: 2 passed (1 flaky)`, but that
# string belongs to a runner whose shape these libtest regexes deliberately do not
# parse. The signal is in the JUnit report instead.
#
# Everything in this section was measured against a scratch crate built for the
# purpose -- one test that panics on attempt 1 and passes on attempt 2, `retries =
# 1` -- because the alternative was reasoning from the schema's documentation,
# which is how this file got the numbers it later retracted. The run printed
# `TRY 1 FAIL`, `TRY 2 PASS`, `Summary ... 2 passed (1 flaky)`, exit 0, and wrote
# a report whose relevant lines were:
#
#   <testsuites tests="2" failures="0" errors="0">            <-- zero
#     <testsuite tests="2" failures="0" errors="0">           <-- zero
#       <testcase name="flaky_on_first_attempt">
#         <flakyFailure message="... panicked at src\lib.rs:8:9">   <-- the only copy
#
# So both aggregate attributes AND the conventional <failure> element report a
# clean run for a test that failed and was then talked into passing. A consumer
# written against the JUnit shape everyone knows -- count <failure>, read
# testsuites@@failures -- reads a rescued flake as green. Same shape as the rest of
# this file: the evidence exists, in an element nobody is looking at, under a name
# that sounds like the thing you asked for.
#
# Path resolution, also measured: `path` is relative to the profile's artifact
# directory, so `[profile.default] path = "junit.xml"` wrote
# target/nextest/default/junit.xml in the probe. That is why the repo's
# `.config/nextest.toml:21`-`:22` -- which says `target/nextest/ci/junit.xml`,
# under a comment reading "JUnit XML output for CI reporting" -- actually writes
# target/nextest/default/target/nextest/ci/junit.xml, and why the only file that
# ever referenced the undoubled path is `.github/workflows/ci.yml.bak:433`, a
# retired workflow GitHub does not execute.
FLAKY_JUNIT = """<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="2" failures="0" errors="0" uuid="d6d92697-be2f-4920-93fd-2fb7464403c0" timestamp="2026-09-16T12:14:24.215+07:00" time="0.024">
  <testsuite name="flake_probe" tests="2" disabled="0" errors="0" failures="0">
    <testcase name="always_passes" classname="flake_probe" time="0.024">
    </testcase>
    <testcase name="flaky_on_first_attempt" classname="flake_probe" time="0.015">
      <flakyFailure timestamp="2026-09-16T10:39:46.988+07:00" time="0.031" message="thread 'flaky_on_first_attempt' (23816) panicked at src\\lib.rs:8:9" type="test failure with exit code 101">
        <system-out>test result: FAILED. 0 passed; 1 failed</system-out>
      </flakyFailure>
    </testcase>
  </testsuite>
</testsuites>
"""

CLEAN_JUNIT = """<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="2" failures="0" errors="0">
  <testsuite name="flake_probe" tests="2" disabled="0" errors="0" failures="0">
    <testcase name="always_passes" classname="flake_probe" time="0.024">
    </testcase>
    <testcase name="second_test" classname="flake_probe" time="0.011">
    </testcase>
  </testsuite>
</testsuites>
"""

HARDFAIL_JUNIT = """<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="2" failures="1" errors="0">
  <testsuite name="flake_probe" tests="2" disabled="0" errors="0" failures="1">
    <testcase name="always_passes" classname="flake_probe" time="0.024">
    </testcase>
    <testcase name="pg_tenant_isolation" classname="flake_probe" time="0.011">
      <failure message="deadlock detected" type="test failure with exit code 101">
      </failure>
    </testcase>
  </testsuite>
</testsuites>
"""


def parse_junit(xml_text: str) -> dict:
    """Split a nextest JUnit report into what it records and where it hides it."""
    root = ET.fromstring(xml_text)
    rep = {
        "cases": 0, "flaky": [], "failed": [], "skipped": 0,
        "attrs": {k: root.get(k, "?") for k in
                  ("tests", "failures", "errors", "timestamp", "uuid")},
    }
    for tc in root.iter("testcase"):
        rep["cases"] += 1
        cls, name = tc.get("classname") or "", tc.get("name") or "?"
        label = f"{cls}::{name}" if cls else name
        for key, tag in (("flaky", "flakyFailure"), ("failed", "failure")):
            for node in tc.findall(tag):
                msg = re.sub(r"\s+", " ", (node.get("message") or "").strip())[:150]
                rep[key].append((label, msg))
        rep["skipped"] += len(tc.findall("skipped"))
    return rep


def grade_junit(xml_text: str, *, source: str) -> int:
    """Grade a nextest JUnit report. Returns a process exit code."""
    try:
        rep = parse_junit(xml_text)
    except ET.ParseError as exc:
        print(f"FAIL  JUNIT: {source} is not well-formed XML ({exc}).")
        print("        Refusing to read a report I cannot parse: a truncated XML file")
        print("        is precisely how a green gets invented out of an aborted red run.")
        return 1

    print(f"ok    JUNIT: parsed {rep['cases']} <testcase> element(s) from {source}")
    a = rep["attrs"]
    print(f"      the report's own totals: tests={a['tests']} failures={a['failures']}"
          f" errors={a['errors']}  (these count rescued flakes as passes)")
    # Run identity, because the report path is a single mutable slot, not an archive:
    # every `cargo nextest` invocation overwrites it, whatever the filter. A lane that
    # ran a 38-case filtered suite at 11:40 and grades the path at 11:50 is reading
    # 38 cases while believing it graded the workspace -- measured on 2026-09-16, when
    # that is exactly what happened here and it produced a green with no failure in it.
    # So the run being graded is named on the line, not implied by the path.
    print(f"      run identity: timestamp={a['timestamp']} uuid={a['uuid']}"
          "  -- confirm this is the run you just made (the path is overwritten by every"
          " nextest invocation, so a stale report can otherwise read as a fresh one)")

    ok = True
    if rep["failed"]:
        print(f"FAIL  JUNIT: {len(rep['failed'])} hard failure(s) -- every attempt failed:")
        for label, msg in rep["failed"]:
            print(f"        {label}" + (f"  {msg}" if msg else ""))
        ok = False

    if rep["flaky"]:
        # The reason this function exists. None of these appear in `failures` above,
        # none of them carry a <failure> element, and none of them failed the run.
        print(f"FAIL  JUNIT: {len(rep['flaky'])} test(s) failed and were then rescued by a"
              " retry. nextest calls these `flaky`; the report totals and the <failure>"
              " element both count them as passes:")
        for label, msg in rep["flaky"]:
            print(f"        {label}" + (f"  {msg}" if msg else ""))
        ok = False

    if ok:
        print("ok    JUNIT: no <flakyFailure> and no <failure> in this report.")
        # The boundary of that sentence. A rescued flake with retries on lands in
        # <flakyFailure>; the same failure with retries off lands in <failure>. Both
        # are counted above, so the residual gap is not the retry budget at all --
        # it is the population the report covers.
        print("      Caveat: a report records one run of whatever population nextest"
              " reached before it stopped. `[profile.default] fail-fast = { max-fail = 1 }`"
              " (.config/nextest.toml:12) aborts after the first hard failure, so a small"
              " `tests=` count is not evidence the suite is small, and this PASS says"
              " nothing about any case that never ran.")
    print()
    print("PASS" if ok else "FAIL")
    return 0 if ok else 1


def self_test() -> int:
    fails = 0

    def expect(name: str, cond: bool) -> None:
        nonlocal fails
        print(f"  {'ok  ' if cond else 'FAIL'}  {name}")
        if not cond:
            fails += 1

    # (1) the test-name false positive must NOT be counted as a skip.
    clean = parse_log(CLEAN_LOG)
    expect("clean log yields 0 skip events despite a test NAMED *_is_skipped_*",
           clean["events"] == [])
    expect("clean log still reads its summary (12 passed)", clean["passed"] == 12)

    # (2) a real skip must be caught.
    dirty = parse_log(DIRTY_LOG)
    expect("dirty log yields exactly 1 skip event", len(dirty["events"]) == 1)
    expect("the event is the throwaway-DB line",
           any("throwaway DB" in e for e in dirty["events"]))

    # (3) the SOURCE census must be non-zero on this tree, and its two shape
    #     rules must each exclude the case they were written for.
    arms, per_file = count_source_arms()
    expect(f"tree census finds skip arms (measured {arms})", arms > 0)
    expect("production WAL-checkpoint eprintln is NOT counted as an arm",
           not any(p.endswith("commands/backup.rs") for p in per_file))
    expect("print-and-continue keyring fallback is NOT counted as an arm",
           not any("kasirmu-security" in p for p in per_file))

    # (3c) the SILENT channel -- both directions as fixtures, then the tree.
    #      It reports the class the arm census is blind to: a test that gives up
    #      on a PG helper without printing a skip, and so reads as a pass.
    def silent_in(src: str) -> int:
        return silent_abandons_in(src.splitlines())

    expect("silent: a bare `else { return; }` after a PG helper IS counted",
           silent_in('#[tokio::test]\nasync fn t() {\n'
                     '    let Some(x) = harness("1").await else { return; };\n}') == 1)
    expect("silent: a helper call that never abandons is NOT counted",
           silent_in('#[tokio::test]\nasync fn t() {\n'
                     '    let x = harness("1").await;\n}') == 0)
    expect("silent: a site the arm census CAN see is NOT double-reported",
           silent_in('#[tokio::test]\nasync fn t() {\n'
                     '    let Some(x) = harness("1").await else {\n'
                     '        eprintln!("PG test skipped");\n'
                     '        return;\n'
                     '    };\n}') == 0)
    # The helper is declared ABOVE the test on purpose: below it, it would land
    # inside the test's 60-line window and the fixture would pass for the wrong
    # reason (the window match), proving nothing about helper resolution.
    expect("silent: a helper that PRINTS the skip is NOT counted (2026-11-13)",
           silent_in('async fn harness(n: &str) -> Option<u32> {\n'
                     '    eprintln!("SKIP: PostgreSQL unreachable for {n}");\n'
                     '    return None;\n'
                     '}\n'
                     '#[tokio::test]\n'
                     'async fn t() {\n'
                     '    let Some(x) = harness("1").await else { return; };\n'
                     '}') == 0)
    expect("silent: throwaway_pg_db/pg_pool helpers that print are NOT counted",
           silent_in('async fn throwaway_pg_db(n: &str) -> Option<u32> {\n'
                     '    eprintln!("PG test skipped: unreachable");\n'
                     '    return None;\n'
                     '}\n'
                     '#[tokio::test]\n'
                     'async fn t() {\n'
                     '    let Some(x) = throwaway_pg_db("1").await else { return; };\n'
                     '}') == 0)
    expect("silent: a helper that gives up QUIETLY is still counted",
           silent_in('async fn harness(n: &str) -> Option<u32> {\n'
                     '    return None;\n'
                     '}\n'
                     '#[tokio::test]\n'
                     'async fn t() {\n'
                     '    let Some(x) = harness("1").await else { return; };\n'
                     '}') == 1)
    silent_tree, silent_files = count_silent_abandons()
    expect(f"silent channel reports no site on this tree (measured {silent_tree})",
           silent_tree == 0)
    expect("silent channel no longer mislabels the shared-helper callers",
           not any("pg_trigger_ports" in p or "sync_api_tests" in p
                   for p in silent_files))
    expect("silent channel leaves the Redis arms R13 parked alone",
           not any(p.endswith("redis_backend_tests.rs") for p in silent_files))

    # (3b) the arm-boundary and macro rules, as fixtures. These exist because
    #      `\bpanic!\b` cannot ever match -- `!` is non-word and `(` after it is
    #      too, so there is no boundary to assert -- which made an early version
    #      of this census silently `return`-only while still printing a plausible
    #      total. Both directions are planted here so that bug cannot return.
    def arms_in(src: str) -> int:
        # Uses counts_as_arm, the same predicate the tree walk runs, so a fixture
        # can never prove a rule the census does not actually apply.
        lines = src.splitlines()
        return sum(1 for i in range(len(lines)) if counts_as_arm(lines, i))

    panic_arm = (
        'fn t() {\n'
        '    match connect() {\n'
        '        Ok(c) => c,\n'
        '        Err(e) => {\n'
        '            eprintln!("PG test skipped: {e}");\n'
        '            panic!("required");\n'
        '        }\n'
        '    }\n'
        '}\n'
    )
    expect("an arm that ends in panic! IS counted (the \\b macro bug cannot return)",
           arms_in(panic_arm) == 1)

    neighbour_arm = (
        'fn t() {\n'
        '    match default_keyring() {\n'
        '        Ok(k) => { let _ = k; }\n'
        '        Err(KeyUnavailable(_)) => {\n'
        '            eprintln!("skipped: no keyring on this host");\n'
        '        }\n'
        '        Err(other) => panic!("unexpected: {other:?}"),\n'
        '    }\n'
        '}\n'
    )
    expect("a panic! in the NEXT match arm is NOT read as this arm abandoning",
           arms_in(neighbour_arm) == 0)

    helper_none = (
        'fn helper() -> Option<Pool> {\n'
        '    match connect() {\n'
        '        Ok(Some(b)) => Some(b),\n'
        '        Ok(None) => {\n'
        '            eprintln!("Redis integration test skipped");\n'
        '            None\n'
        '        }\n'
        '    }\n'
        '}\n'
    )
    expect("a helper propagating a bare None IS counted (redis_backend_tests shape)",
           arms_in(helper_none) == 1)

    # (3c) comment exclusion, both directions. The over-count this prevents is
    #      real: a lane commenting out a PG arm while debugging would ADD to a
    #      census that is supposed to measure live silent-pass sites.
    commented = (
        'fn t() {\n'
        '    // let Some(p) = pool().await else {\n'
        '    //     eprintln!("PG integration test skipped: no db");\n'
        '    //     return;\n'
        '    // };\n'
        '}\n'
    )
    expect("a commented-out arm is NOT counted", arms_in(commented) == 0)

    blocked = (
        'fn t() {\n'
        '    /*\n'
        '     * eprintln!("PG integration test skipped");\n'
        '     * return;\n'
        '     */\n'
        '}\n'
    )
    expect("an arm inside a /* */ block is NOT counted", arms_in(blocked) == 0)

    url_string = (
        'fn t() {\n'
        '    match connect() {\n'
        '        Err(e) => {\n'
        '            eprintln!("PG test skipped: see http://example.test/x");\n'
        '            return;\n'
        '        }\n'
        '    }\n'
        '}\n'
    )
    expect("a // INSIDE the message string does not suppress a real arm",
           arms_in(url_string) == 1)

    wrapped = (
        'fn t() {\n'
        '    let Some(p) = pool().await else {\n'
        '        eprintln!(\n'
        '            "SKIP: PostgreSQL unreachable — a message long enough to wrap"\n'
        '        );\n'
        '        return;\n'
        '    };\n'
        '}\n'
    )
    expect("a rustfmt-wrapped eprintln! arm IS counted (per-line blindness)",
           arms_in(wrapped) == 1)

    # (3d) the baseline is asserted, not merely printed. When the tree legitimately
    #      changes -- the `slow-tests` migration Phase 5 files, for instance, which
    #      deletes these eprintln arms -- this case goes red and forces ARM_BASELINE
    #      and ARM_FLOOR to be moved deliberately, in the same commit as the edit,
    #      rather than leaving a stale floor silently firing or silently stale.
    expect(f"tree census still equals the stated baseline ({ARM_BASELINE})",
           arms == ARM_BASELINE)

    # (4) the SOURCE channel's own guards. A guard whose floor cannot fire is
    #     itself decoration, so each is planted in both directions using the real
    #     census as the "healthy" side.
    expect("real census yields no SOURCE findings (floor + membership both satisfied)",
           source_findings(arms, per_file) == [])
    expect("a census below the floor FIRES (a silent shrink cannot read green)",
           any("below the floor" in n for n in source_findings(40, per_file)))
    expect("a census at the floor does NOT fire (headroom, not equality)",
           source_findings(ARM_FLOOR, per_file) == []
           or not any("below the floor" in n for n in source_findings(ARM_FLOOR, per_file)))

    # Membership: keep the total healthy but delete one whole crate's rows.
    two_crates = {k: v for k, v in per_file.items() if not k.startswith("platform/sync")}
    reduced = sum(two_crates.values())
    mfst = source_findings(reduced, two_crates)
    floor_notes = [n for n in mfst if "below the floor" in n]
    member_notes = [n for n in mfst if "no arms counted anywhere under" in n.lower()]
    # The same shape as the plant AGENTS.md records for popupBackgroundCompliance:
    # "all four magnitude floors passed and only the identity check fired". Here,
    # dropping platform/sync's 4 arms leaves 60 counted, which is above the floor
    # of 55 -- so size reads healthy and only membership can see the loss.
    expect("dropping a whole crate keeps the TOTAL above the floor (size is blind to it)",
           reduced >= ARM_FLOOR and floor_notes == [])
    expect("membership fires on exactly that crate, once",
           len(member_notes) == 1 and "platform/sync" in member_notes[0])

    # A planted fake path must not satisfy membership (the rule is prefix-matched,
    # so an unrelated tree cannot silently stand in for a missing crate).
    fake = {f"vendor/thing/{c}_tests.rs": 30 for c in ("a", "b", "c")}
    expect("a fake tree cannot satisfy the crate membership rule",
           len(source_findings(sum(fake.values()), fake)) == len(ARM_CRATES))

    # (5) grade() must fail on a zero census even with a clean log -- the
    #     vacuity this guard exists to catch.
    import io
    from contextlib import redirect_stdout

    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_clean_zero = grade(CLEAN_LOG, 0, {}, proven=True)
    expect("grade() fails when the arm census hits 0 (vacuity guard)", rc_clean_zero == 1)

    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_dirty = grade(DIRTY_LOG, arms, per_file, proven=True)
    expect("grade() fails a run containing a skip event", rc_dirty == 1)

    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_ok = grade(CLEAN_LOG, arms, per_file, proven=True)
    expect("grade() passes a clean run with a live census AND a proven capture", rc_ok == 0)

    # (5) the case this tool exists for: a clean-looking log that may simply have
    #     suppressed the evidence must NOT pass. Before this assertion existed, the
    #     script printed a warning here and returned 0 -- the vacuous green,
    #     reproduced in the instrument meant to catch it.
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_unproven = grade(CLEAN_LOG, arms, per_file, proven=False)
    expect("grade() FAILS an unproven clean log (suppression cannot be read as absence)",
           rc_unproven == 1)
    expect("the unproven verdict says UNPROVEN rather than PASS",
           "UNPROVEN" in buf.getvalue() and "PASS\n" not in buf.getvalue())

    # (6) a nextest log must be diagnosed as nextest, and a mere empty log must
    #     NOT be -- the two share the property "no libtest summary line", and
    #     conflating them would send someone to re-run a capture that was fine.
    nextest_log = (
        "    SYNC apps/cloud-server::sync_store::tests pg_integration_one ... PASSED\n"
        "   Summary (4313 tests run: 4270 passed, 43 skipped)\n"
    )
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_nextest = grade(nextest_log, arms, per_file, proven=True)
    out = buf.getvalue()
    expect("a nextest log fails AND is named as nextest",
           rc_nextest == 1 and "nextest" in out)
    expect("  ...and explains that nextest `skipped` is not this tool's skip EVENT",
           "deliberately NOT run" in out)

    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_empty = grade("Compiling kasirmu-cloud v0.0.39\n", arms, per_file, proven=True)
    out = buf.getvalue()
    expect("an empty/build-only log fails", rc_empty == 1)
    expect("  ...without falsely blaming nextest", "nextest" not in out)

    # (7) a real failure must be NAMED, not only counted. The guard captures cargo's
    #     stdout in memory, so without this it reported "1 failed" and threw away the
    #     identity of the failure -- worse than plain `cargo test`.
    failed_log = (
        "test a::pg_integration_one ... ok\n"
        "test b::tenant_isolation ... FAILED\n"
        "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n"
    )
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_failed = grade(failed_log, arms, per_file, proven=True)
    out = buf.getvalue()
    expect("a failing run is graded FAIL", rc_failed == 1)
    expect("  ...and the failing test is named, not merely counted",
           "b::tenant_isolation" in out and "FAILED  b::tenant_isolation" in out)
    expect("  ...and a skip count is reported alongside it",
        "1 failed" in out)

    # (8) harness provenance: a serialized zero must not read like a parallel zero.
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_ser = grade(CLEAN_LOG, arms, per_file, proven=True,
                       harness="serialized (--test-threads=1)")
    out = buf.getvalue()
    expect("a serialized clean run still PASSes", rc_ser == 0)
    expect("  ...and says so, rather than passing as the stronger parallel result",
           "SERIALIZED" in out and "harness: serialized" in out)

    buf = io.StringIO()
    with redirect_stdout(buf):
        grade(CLEAN_LOG, arms, per_file, proven=True)
    expect("the default harness is named too, never left implicit",
           "harness: parallel" in buf.getvalue())

    # (9) the nextest JUnit channel, both directions. Fixtures are transcribed from
    #     the scratch-crate run described above, not from the schema's docs.
    rep_flaky = parse_junit(FLAKY_JUNIT)
    expect("the flake is in <flakyFailure> and in NOTHING else",
           len(rep_flaky["flaky"]) == 1 and len(rep_flaky["failed"]) == 0)
    expect("  ...which is why reading the aggregate attribute would invent a green",
           rep_flaky["attrs"]["failures"] == "0")
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_flaky = grade_junit(FLAKY_JUNIT, source="<fixture>")
    out = buf.getvalue()
    expect("a rescued flake is graded FAIL, not pass", rc_flaky == 1)
    expect("  ...and the rescued test is named", "flaky_on_first_attempt" in out)
    expect("  ...and the contradicting totals are printed, not hidden",
           "failures=0" in out)
    # (9b) Run identity. The report path is a single mutable slot: every `cargo
    #      nextest` invocation overwrites it regardless of filter, so a grade can
    #      silently describe an older run. That happened on 2026-09-16 -- a 38-case
    #      filtered report sat at the path where a 1084-case workspace run had been
    #      graded, and it read as clean. The fix is not to trust the path: name the
    #      run, in the output, so a human sees which one was graded...
    expect("  ...and the run graded is named by uuid+timestamp, not by the path",
           rep_flaky["attrs"]["uuid"] != "?"
           and rep_flaky["attrs"]["timestamp"].startswith("2026-09-16T12:14:24"))
    expect("  ...and that identity reaches the human reading the grade",
           "run identity:" in out and "uuid=d6d92697" in out)
    # ...and a report that carries no identity must say so rather than looking valid.
    expect("  ...and a missing identity reads as unknown, never as blank-and-fine",
           parse_junit(CLEAN_JUNIT)["attrs"]["uuid"] == "?")
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_jclean = grade_junit(CLEAN_JUNIT, source="<fixture>")
    out = buf.getvalue()
    expect("a report with nothing rescued PASSes", rc_jclean == 0)
    expect("  ...and PASSes out loud about how narrow that is",
           "no <flakyFailure>" in out and "fail-fast" in out)
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_jfail = grade_junit(HARDFAIL_JUNIT, source="<fixture>")
    expect("a real <failure> is FAIL, and is not confused with a flake", rc_jfail == 1)
    buf = io.StringIO()
    with redirect_stdout(buf):
        rc_jbad = grade_junit("<testsuites><not closed", source="<fixture>")
    expect("a truncated XML report is refused rather than read as clean", rc_jbad == 1)

    # A MISSING REPORT. main() refuses it in words (added 2026-10-24: it used to raise
    # FileNotFoundError, which exits 1 by accident rather than by decision). Grade the
    # real entry point here -- in a temp dir this never writes to -- so the refusal
    # cannot be deleted without reddening this case.
    with tempfile.TemporaryDirectory() as _td:
        absent = Path(_td) / "no-such-report.xml"
        _buf = io.StringIO()
        with redirect_stdout(_buf):
            rc_jmissing = main(["--nextest-junit", str(absent)])
        _out = _buf.getvalue()
    expect("a missing report is REFUSED, not crashed on", rc_jmissing == 1)
    expect("  ...and says in words that nothing was graded",
           "no report at" in _out and "Nothing was graded" in _out)
    expect("  ...and does not leak a python traceback into the verdict",
           "Traceback" not in _out)

    # THE SAME REFUSAL FOR --log. It was fixed one day later (2026-10-26) because the
    # junit branch above had been repaired and this sibling read had not: `--log` with
    # an absent path still raised FileNotFoundError. Graded through main() for the same
    # reason as above -- the refusal cannot be deleted without reddening this case.
    with tempfile.TemporaryDirectory() as _td:
        absent_log = Path(_td) / "no-such-log.txt"
        _buf2 = io.StringIO()
        with redirect_stdout(_buf2):
            rc_lmissing = main(["--log", str(absent_log)])
        _out2 = _buf2.getvalue()
    expect("a missing --log is REFUSED, not crashed on", rc_lmissing == 1)
    expect("  ...and says in words that nothing was graded",
           "no captured log at" in _out2 and "Nothing was graded" in _out2)
    expect("  ...and does not leak a python traceback into the verdict",
           "Traceback" not in _out2)

    print(f"\nself-test: {'PASS' if fails == 0 else f'FAIL ({fails})'}")
    if fails != 0:
        return 1
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard: a nested self-test must not run a second ladder."""
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _shell_ladder_body() -> int:
    """r297: main()'s shell -- argv and root graded against throwaway fixture trees."""
    import contextlib as _c
    import io as _io

    def _shell(files, argv=None):
        d = Path(tempfile.mkdtemp(dir=fixture_root()))
        try:
            for rel, content in files.items():
                dst = d / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_text(content, encoding="utf-8")
            buf_out, buf_err = _io.StringIO(), _io.StringIO()
            with _c.redirect_stdout(buf_out), _c.redirect_stderr(buf_err):
                try:
                    rc = main(argv=[] if argv is None else argv, root=d)
                except SystemExit as se:
                    rc = se.code if isinstance(se.code, int) else 1
            out = buf_out.getvalue() + buf_err.getvalue()
            return rc, out
        finally:
            shutil.rmtree(d, ignore_errors=True)

    rungs = []

    # 1. Killing rung: single-arm fixture tree under apps/cloud-server.
    #    Under the mutant (base = ROOT), it sees the real repo's 97 arms
    #    and fails the arm count check.
    sample_arm = (
        'fn t() {\n'
        '    eprintln!("PG test skipped");\n'
        '    return;\n'
        '}\n'
    )
    rc1, out1 = _shell(
        {"apps/cloud-server/src/sample_tests.rs": sample_arm},
        argv=["--census-only"],
    )
    rungs.append((
        "rung 1 (killing): census-only single arm",
        rc1 == 0 and "1  TOTAL skip arms across 1 test files" in out1,
        f"rc={rc1} text={out1!r}",
    ))

    # 2. Missing --log file path exits 1 with standard refusal.
    rc2, out2 = _shell({}, argv=["--log", "nonexistent.log"])
    rungs.append((
        "missing log file path exits 1",
        rc2 == 1 and "FAIL  LOG: no captured log at" in out2,
        f"rc={rc2} text={out2!r}",
    ))

    # 3. Missing --nextest-junit file path exits 1 with standard refusal.
    rc3, out3 = _shell({}, argv=["--nextest-junit", "nonexistent.xml"])
    rungs.append((
        "missing junit report path exits 1",
        rc3 == 1 and "FAIL  JUNIT: no report at" in out3,
        f"rc={rc3} text={out3!r}",
    ))

    # 4. Clean nextest junit report passes with exit 0.
    rc4, out4 = _shell(
        {"target/junit.xml": CLEAN_JUNIT},
        argv=["--nextest-junit", "target/junit.xml"],
    )
    rungs.append((
        "clean junit passes",
        rc4 == 0 and "no <flakyFailure>" in out4,
        f"rc={rc4} text={out4!r}",
    ))

    # 5. Flaky nextest junit report fails with exit 1.
    rc5, out5 = _shell(
        {"target/junit.xml": FLAKY_JUNIT},
        argv=["--nextest-junit", "target/junit.xml"],
    )
    rungs.append((
        "flaky junit fails",
        rc5 == 1 and "flaky_on_first_attempt" in out5,
        f"rc={rc5} text={out5!r}",
    ))

    # 6. Nested --self-test exits 0 under re-entry guard.
    rc6, out6 = _shell({}, argv=["--self-test"])
    rungs.append((
        "nested self-test exits 0",
        rc6 == 0 and "self-test: PASS" in out6,
        f"rc={rc6} text={out6!r}",
    ))

    fails = 0
    print("shell_ladder:")
    for name, ok, detail in rungs:
        status = "ok  " if ok else "FAIL"
        print(f"  {status}  {name}")
        if not ok:
            print(f"        {detail}")
            fails += 1
    print(f"ladder: {'PASS' if fails == 0 else f'FAIL ({fails})'}")
    return 0 if fails == 0 else 1


def main(argv: list[str] | None = None, root: Path | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--log", type=Path, help="grade an existing captured log instead of running cargo")
    ap.add_argument("--crate", action="append", dest="crates", help="crate to run (repeatable)")
    ap.add_argument("--census-only", action="store_true", help="print the source census and exit 0")
    ap.add_argument("--assume-nocapture", action="store_true",
                    help="assert that a supplied --log was captured with -- --nocapture; "
                         "without it, a log showing zero skips is UNPROVEN, not clean")
    ap.add_argument("--emit-log", type=Path,
                    help="write the raw combined cargo output here (the guard captures it "
                         "in memory, so without this a real failure's panic text is discarded)")
    ap.add_argument("--serialize", action="store_true",
                    help="run with --test-threads=1; one cloud-server base-DB test skips "
                         "under the default parallel harness on every run, so a zero-event "
                         "result is only meaningful once the harness that produced it is named")
    ap.add_argument("--nextest-junit", type=Path, metavar="PATH",
                    help="grade a nextest JUnit report instead of a cargo-test log. This is"
                         " the only channel on which a retry-rescued flake exists at all:"
                         " <flakyFailure> carries it, while the testsuites `failures=`"
                         " attribute, the testsuite attribute and the conventional"
                         " <failure> element all record the test as passed")
    ap.add_argument("--self-test", action="store_true", help="prove both directions failable")
    ns = ap.parse_args(argv)

    if ns.self_test:
        return self_test()

    base = ROOT if root is None else Path(root).resolve()

    if ns.nextest_junit:
        if ns.log:
            print("note  --nextest-junit takes precedence; --log was ignored")
        # A MISSING REPORT MUST BE A REFUSAL, NOT A TRACEBACK. `read_text` on an absent
        # path raises FileNotFoundError, which exits 1 -- the right DIRECTION, but by
        # accident of Python's exception handling rather than by decision, and the reader
        # gets a stdlib path instead of the sentence that says what went wrong. Measured
        # 2026-10-24: `--nextest-junit target/mstmp/nope.xml` printed a FileNotFoundError
        # traceback. The comment above the `else` branch already states the rule --
        # "a missing report must not be able to read as a clean one" -- so the refusal
        # belongs here too, in words, and with the two usual causes named.
        junit_path = ns.nextest_junit if ns.nextest_junit.is_absolute() else base / ns.nextest_junit
        if not junit_path.is_file():
            print("FAIL  JUNIT: no report at %s" % junit_path)
            print("      Nothing was graded. Either `cargo nextest` has not run since the")
            print("      artifact directory was cleaned, or it wrote its JUnit file")
            print("      somewhere else (the configured `path` resolves relative to the")
            print("      PROFILE's own artifact dir, not the workspace root).")
            return 1
        return grade_junit(junit_path.read_text(encoding="utf-8", errors="replace"),
                           source=str(junit_path))

    arms, per_file = count_source_arms(root=base)
    if ns.census_only:
        for rel, n in sorted(per_file.items(), key=lambda kv: (-kv[1], kv[0])):
            print(f"{n:3d}  {rel}")
        print(f"{arms:3d}  TOTAL skip arms across {len(per_file)} test files")
        return 0

    if ns.log:
        log_path = ns.log if ns.log.is_absolute() else base / ns.log
        if not log_path.is_file():
            print("FAIL  LOG: no captured log at %s" % log_path)
            print("      Nothing was graded. --log grades an ALREADY captured run; it")
            print("      does not run cargo. Point it at the file you captured with")
            print("      `cargo test ... -- --nocapture > LOG 2>&1`, or drop --log to")
            print("      have this script run cargo itself.")
            return 1
        text = log_path.read_text(encoding="utf-8", errors="replace")
        harness = "unknown (log supplied with --log; the harness that made it is not visible here)"
        # The flag's own text only counts if whoever captured the log echoed the
        # command; it is a hint, so it is reported, never silently trusted.
        echoed = "--nocapture" in text
        proven = ns.assume_nocapture or echoed
        if echoed and not ns.assume_nocapture:
            print("note  the string `--nocapture` appears in the log; treating the run"
                  " as proven. If that is the wrong read, this result is meaningless.")
    else:
        # Made here, with the flag, so absence of skips is evidence of absence.
        _, text = run_cargo(ns.crates or CRATES, serialize=ns.serialize)
        proven = True
        harness = ("serialized (--test-threads=1)" if ns.serialize
                   else "parallel (default harness)")

    if ns.emit_log:
        emit_path = ns.emit_log if ns.emit_log.is_absolute() else base / ns.emit_log
        emit_path.write_text(text, encoding="utf-8")
        print(f"note  raw cargo output written to {emit_path}")

    return grade(text, arms, per_file, proven=proven, harness=harness, root=base)


if __name__ == "__main__":
    sys.exit(main())
