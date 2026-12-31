#!/usr/bin/env python3.12
"""Census every SQL write in the module and core-db families for the door it runs through.

WHY THIS EXISTS
===============

AGENTS.md section 3 marks one rule agent-enforced with no gate, the same class as
Money: "ALWAYS use rusqlite transactions for database writes". Round 48 closed the
one measured violation of it - SET-WRITE-TX-01, where modules/settings wrote its
UPSERT through autocommit - and the census taken to find it measured the shape of
the debt behind it: 1,603 SQL call sites across 201 production .rs files, most of
them legitimately inside a caller-owned transaction. That number is why a
grader is not trivial: most sites are correct, a door is the exception, and a
checker that flags every site is a checker nobody runs.

The rule this gate grades is therefore about a DOOR, not about a change. A write
is safe when it runs through one of four doors, in descending order of strength:

  own-tx      the enclosing function opens a transaction BEFORE the write
              (unchecked_transaction / transaction / with_transaction /
              immediate_transaction / savepoint) - the strongest door, because
              the evidence is local to the function that writes.
  tx-handle   the statement runs through a handle named tx or conn
              (tx.execute(..), ns_own(Store::new(&tx)).execute(..)).
  tx-param    the function receives a &Transaction / &mut Transaction
              parameter, so the door belongs to the caller's transaction.
  conn-param  the function receives a &Connection parameter: the write may sit
              inside a caller's transaction, and this census CANNOT see the
              caller, so the door is counted and named and never graded.

BOTH param buckets match the house spelling, not just the bare one. The first
version of these two regexes allowed an ampersand, optional whitespace, an
optional "mut", and the type name - which matches a bare `&Transaction` but NOT the
`&rusqlite::Transaction` this repository actually writes - so 17 of the 104
censused doors were PHANTOM doors, all of them helpers whose own names say so
(`upsert_stock_summary_in_tx`, `create_product_variant_on`,
`create_kds_order_fanout_in_tx`, `mark_synced_on`, `reverse_loyalty_on_refund`,
`remove_transfer_line_on`, `assign_table_order_on`, `apply_remote_table_status_on`,
`release_table_on`) and whose doc comments name the Deref they were written for.
Round 50 widened both with one shared QUALIFIER group and re-measured: 104 doors
became 87 and conn-param 6 became 23, so exactly the 17 phantom doors moved to
the bucket they were always in.

Anything else is a DOOR: a write in autocommit, graded by position, because
SET-WRITE-TX-01 itself taught the ordering rule - a transaction that opens after
the write guards nothing that came before it.

WHAT THIS CENSUS DELIBERATELY CANNOT SEE
========================================

A write whose SQL is not a literal at the call site (a const this file does not
define, a format!() template, a parameter) is counted UNRESOLVED and never
graded. The measurement behind that split, over HEAD on 2026-12-12:
1,068 SQL call sites across 152 production files, of which 162 are unresolved and
377 are writes graded - 203 own-tx, 52 tx-handle, 3 tx-param, 30 conn-param and 89
DOORS. (Round 52 first measured 1,303 / 524 / 322 / 171 / 41 / 2 / 23 / 85; the two
reader fixes in that round then moved those same totals to 1,303 / 398 / 376 /
200 / 48 / 3 / 30 / 89; the ROUND-56 repair below cut the same totals to the
1,068 / 162 / 377 pair.) (The first count published 6 conn-param and 104 doors; the param regexes
missed the fully-qualified spelling, and the 17 phantom doors it counted are
part of today's 23 - see the bucket list above.) Inside those totals: the 15
tx-handle sites the widened OWN_TX re-read as own-tx, and the 3
mark_push_attempt sites IMG-WORKER-RACE-01 repaired. Measured over the staged
post-repair tree on 2026-12-12. So the honest number is the pair, not the one
number that flatters, and the doors are real by the rule rather than by an
atomicity argument.

ROUND-56 ADDENDUM (a bind array is not an SQL argument): the 284 ident-shaped
unresolved sites inside the 398 collapse to 14 distinct names, and 235 of them
are a rusqlite BIND array (params, rusqlite::params!, param_refs, params_refs,
binds, bound, ids_only) sitting as the FIRST argument of a call on an
ALREADY-PREPARED Statement handle - stmt.execute(params![id]). The SQL was
graded at the prepare; first_arg_sql read the bind array as an unresolvable SQL
ident, so the site joined no bucket and a real write through a prepared handle
was invisible to the door census. BIND_ARGS (named after the measured
spellings) now skips such a first argument, guarded by consts.get(sql) is None so
a binding that DOES resolve keeps its grade, and a per-fn let_map resolves
`let insert_sql = "INSERT ..."` the way const_map already resolved const|static
literals. The stock-movement insert in db/products_stock_adjust/ledger.rs is the
one write that moved out of unresolved into own-tx. Measured 2026-12-12: sites
-235, unresolved -236, writes +1, doors UNCHANGED at 89 with no baseline row
withdrawn and no new door - which is the evidence the bucket was protection all
along. The blind spot that REMAINS: 162 unresolved sites, of which about 90 are
ident-shaped and 9 of the 14 names are format!/Lazy-built, so they cannot be
resolved without evaluating the template.

ROUND-51 ADDENDUM (the third SQL-text spelling): SQL_TX matched only a
SAVEPOINT word followed by a name, so a transaction opened as SQL TEXT
through execute_batch(BEGIN IMMEDIATE) was invisible to BOTH regexes and
every statement inside it graded as an autocommit door. Two real doors
wore that clothes - crates/kasirmu-core/src/db/popularity.rs:982
recompute_popularity_batch and crates/kasirmu-core/src/db/stock_counts.rs:112-114
create_stock_count_with_next_number, each of which opens its own
transaction and then commits or rolls back - so the census UNDERCOUNTED
protection, the opposite direction of a missed defect. SQL_TX now also
matches the whole BEGIN family (IMMEDIATE / DEFERRED / EXCLUSIVE), a trailing
word boundary keeps BEGINNING from matching, and a COMMIT / ROLLBACK /
RELEASE of the same name does not match because none carries the opening
word. Comments are masked before this runs, so only string contents reach
the regex. Measured over the graded population before / after: core-db
own-tx 195 -> 197, door 91 -> 89, single 87 -> 85, multi 4, and every other
bucket identical - no new door, so the widening moved exactly those two
rows. Both baseline entries were withdrawn, and the fixture gained a
sql_text_begin_write case pinning the spelling in both directions.

ROUND-50 ADDENDUM (the second constructor): the transaction a function opens is
not only spelled as a METHOD. rusqlite also constructs one as an associated
function, rusqlite::Transaction::new_unchecked(conn, behavior), which is the
only spelling a shared &Connection can reach - Connection::transaction_with_
behavior takes &mut self. It emits the same BEGIN as the methods (deferred,
immediate or exclusive by its argument), so a census that recognizes only the
method call reports the constructor as NO transaction and re-opens the door
over a function that does open one. Both spellings are in OWN_TX.

ROUND-51 ADDENDUM (the shape of a door): the census now records whether a door
holds ONE transaction-uncovered write or MORE THAN ONE, and the report prints
both counts. The count is of DOORS, not of statements: mark_push_attempt
still runs three writes, two of them inside one BEGIN IMMEDIATE, and it is
single because only its success-path DELETE is uncovered. A single
autocommit statement is wrapped in a transaction by SQLite itself, so a one-write
door is not a defect - the round-50 triage read all 85 doors by hand to reach that
conclusion, and the count replaces that read. A multi-write door is the shape that
actually loses atomicity (IMG-WORKER-RACE-01 wrote three statements, two workers
read-modify-wrote the same row, and every landed value was an update lost).
Measured over HEAD 05fdf1ccc on 2026-12-12: 85 doors, 83 single-statement and 2
multi-write - and both of those two are crates/kasirmu-core/src/db/staff.rs
create_user_in_tx, whose own doc comment (staff.rs:572-579) says it writes on
self.conn WITHOUT opening a transaction because the caller must already hold one
on this connection, and whose every caller does Store::new(&tx) (staff.rs:540,
profile/user.rs:147, provisioning.rs:1042). The shape is therefore a TRIAGE
POINTER, not a verdict: it names the fns whose statements are not already
atomic, and the by-design spelling is the same one round 50 measured 17 times.

ROUND-52 ADDENDUM: a savepoint opened as SQL TEXT is a transaction. The census
recognized a transaction only as a METHOD or CONSTRUCTOR spelling followed by an
open paren, so execute_batch("SAVEPOINT over_quota_markers_refresh") in
crates/kasirmu-core/src/db/downgrade.rs:78-80 was invisible and every statement
inside its correctly-nested savepoint graded as an autocommit door. SQL_TX matches
the SAVEPOINT word followed by a name, and census_family() feeds the position
comparison from BOTH regexes, so a savepoint opened after the write still guards
nothing. A RELEASE or ROLLBACK TO of the same name does not match: neither carries
the SAVEPOINT word. The same round fixed a second blind spot - first_arg_sql had
sliced its argument with a fixed 400-character window, so every SQL literal longer
than that window graded opaque and 53 write sites, 8 of them doors, were invisible
to the whole census. The window fix revealed 8 doors and the savepoint fix closed
2 of them (downgrade.rs:83 and :105), so the door count moved 85 to 91.

ROUND-52 ADDENDUM (the quoted savepoint NAME): SQL_TX accepted a savepoint name
only as a plain identifier, but a savepoint NAME is a name in the SQLite grammar
and may be a quoted identifier or a string literal, so SAVEPOINT "over_quota" is
the same statement as SAVEPOINT over_quota. A fn opened that way would grade
every statement inside it as an autocommit DOOR, so the ledger would pay a
hand-audit for protection the code already had - the same undercount direction
as TOOLING-WTXBEGIN-01, repaired for the next use rather than behind a measured
door. Both quote spellings now match, each with an optional leading backslash,
because mask_comments() preserves string contents RAW and a Rust escaped quote
reaches the regex as backslash + quote rather than as one quote. The census
taken first, to answer the question the round-52 plan row asked: NO third
spelling exists in the code. Over modules/*.rs and crates/kasirmu-core/src/db,
every transaction-opening spelling measures 163 candidate lines, of which 3
carry a BEGIN and 1 a SAVEPOINT in CODE, and all four are the already-known
sites (downgrade.rs:80, popularity.rs:982, stock_counts.rs:114); walking each
of the 89 door fns forward from its header for an unmatched begin/savepoint
spelling measures 5 hits, ALL of them COMMENTS that mask_comments() blanks
(image_refs.rs:342 and :350, staff.rs:575, tables.rs:318). The three spellings
the plan row named were dispositioned: a bare execute_batch(BEGIN) string was
already covered by the round-51 optional mode word; a SAVEPOINT whose name is a
bind (SAVEPOINT ?1) is not valid SQLite, because a savepoint name is a name,
plain or quoted, never a bind; and with_immediate_transaction was already
covered, because OWN_TX alternation carries no leading boundary, so the
immediate_transaction tail matches inside it. The production numbers are
therefore IDENTICAL before and after this widening - core-db own-tx 197, door
89 (85 single + 4 multi), sites 1261, unresolved 387; modules door 0 - and the
kill proof is the FIXTURE direction, not the census, because the census has
nothing left to find.

The 12 writes that moved between those two measurements are the accessor chain,
and they are the reason this gate exists. The first reader skipped ANY call whose
receiver ended in a close paren as a double-graded prepared statement, which made
it blind to the exact shape SET-WRITE-TX-01 shipped:

    self.ns.conn().execute(SQL, params)      // a door, graded nowhere by v1
    conn.prepare(SQL)?.execute(params)       // graded once, at the prepare

The two are distinguished by the receiver tail, not by its shape: only a prepare
or prepare_cached tail is skipped, and an accessor chain is graded. A gate that
cannot see the defect it was written behind is worse than no gate, because its
green line is read as evidence.

That last point is the whole reason the bucket exists, and SET-WRITE-TX-01
proved it: the settings UPSERT was ONE statement, which is atomic in autocommit
too, and it was still graded a violation, because AGENTS.md section 3 requires
the door and not the semantics - the same sentence the repaired
modules/settings/src/repository.rs now carries ("The rule is the door, not the
semantics"). A census that insisted on a multi-statement sequence before it
flagged a write would therefore never have caught the defect this gate exists
behind. The 85 doors are recorded in the baseline as accepted debt with a note,
not deleted, so the gate refuses a NEW one.

A connection the caller opened is invisible here, which is why conn-param is a
bucket and not a pass. The census reports the bucket counts so a later round can
ask what fraction of writes depend on a caller it cannot see.

WHY IT READS HEAD, NOT THE WORKING TREE
=======================================

The population is a Rust source family, and three lanes in this session have been
mid-extraction through apps/*-tauri/src/lib.rs and crates/kasirmu-core/src/db/
sales_*.rs. A census over the working tree grades another lane's half-written
file and reports a door that does not exist at HEAD. The citation gates already
learned this; this one starts there. --from-disk exists for the fixture and is
the only mode that reads a tree other than HEAD.

WHAT THE GREEN LINE NAMES
=========================

The printed line carries the population it examined, not only the verdict:
files, SQL call sites, writes graded, unresolved sites, and the four bucket
counts. A run that graded zero files is refused with exit 2 rather than reported
clean, because that is the failure this project keeps finding - a guard written,
armed, and pointed at nothing.

Run:
    python3 scripts/db/check-write-transactions.py
    python3 scripts/db/check-write-transactions.py --report-only
    python3 scripts/db/check-write-transactions.py --json
    python3 scripts/db/check-write-transactions.py --self-test
    python3 scripts/db/check-write-transactions.py --callersExit 0 = no new door and no stale baseline entry; 1 = a new door or a stale entry;
2 = malformed input, unreadable source, or a population too small to be this tree.

The caller census (round 53) is the same checker with one more population. A door the
census sees is not always a defect: four of them are multi-write fns whose callers
open the transaction, which the baseline accepts on the strength of a sentence in a
comment and nothing else. `--callers` traces every production call site of every
multi-write fn and grades the one thing that sentence claims: does the caller open a
transaction BEFORE the call? Exit 1 now also covers a call site that does not.

ROUND-55 ADDENDUM: the traced population is no longer the doors alone. Two widening
rounds took it past the buckets the door census cannot grade - conn-param (54) and
tx-handle (55) - because a fn that writes two or more statements through a handle its
caller opened is caller-owned by exactly the multi-door rule, and until those rounds
nothing could name one of them: conn-param and tx-handle are counted as aggregates and
were recorded per site only from round 54 and 55 respectively. Measured over HEAD
b6b3ad16d on 2026-12-12: 16 traced fns - 2 door, 4 conn-param, 10 tx-handle - across
53 call sites (36 own-tx, 17 param, 0 self, 0 no-tx). The 10 tx-handle fns are the
ones a hand census measured 39 call sites for (26 own-tx, 13 param, 0 no-tx), and the
machine run reproduced that verdict exactly while closing the one name that census
had not reached, claim_statutory_number_for_sale (3 own-tx call sites: fiscal.rs:590,
sales_checkout.rs:923, sales_lifecycle.rs:741). The tx bucket is GRADED - a receiver
spelled tx is protected - so its rows are a recorder, never a judgement, and the same
aggregate cross-check that guards the conn recorder guards this one: a census that
stopped recording would report the tx-handle population clean without reading it.
ROUND-56 ADDENDUM: the census still graded ONE hop, and a `param` verdict is an
ASSUMPTION rather than a measurement - the door belongs to the caller's caller, and
nothing read the frame that opens it. Round 53 chased that assumption by hand for one
fn (provisioning.rs:1042, whose caller opens the tx at :419). `--chains` does the same
chase for every traced fn: it follows a call chain only while each frame takes the
handle as a parameter, and stops at the first frame that OPENS one (tx), the first
that opens none (no-tx), the first that has no caller anywhere in the production
population (root), a loop (cycle), or CHAIN_DEPTH frames (depth). A no-tx chain and a
root the baseline does not name are exit 1; a cycle is reported and never refused,
because a mutually recursive pair of param frames proves nothing about a door - the
pair measured in this repository is products_stock_query.rs
create_product_if_absent_in_tx / create_product_if_absent_with_tx. A callee with one
protected caller is not walked past that caller, so the walk never grades a frame
that was never the callee's door. Measured over HEAD on 2026-12-13: 18 terminals -
16 reach a transaction, 0 reach none, 2 dead-end, 0 cycle, 0 deeper than 8 - and both
dead ends are named in the baseline chain_roots rows with the reason each is safe.
ROUND-58 ADDENDUM (the branch walk, and the short-circuit it removed): the first
walk stopped at the first door it found. A callee with one own-tx caller and one
param caller was reported as a SINGLE tx terminal, so the second branch - the one
the whole mode exists to grade - was never visited. That is the same assumption
`--chains` was built to test, reintroduced inside the tester, and it is now gone:
`chain_terminals` walks EVERY call site, appends one terminal per site (own-tx is
the door, no-tx is the gap), and only then hands a param or self frame up one
level. Measured over HEAD on 2026-12-13: 89 terminals - 87 reach a transaction, 0
reach none, 2 dead-end, 0 cycle, 0 deeper than 8 - against 18 before, with the
door census and the caller census byte-identical (core-db 97 files / 1034 sites /
365 writes / 159 unresolved, door 89 = 85 single + 4 multi; modules 55/34/12/3; 16
traced fns - 2 door + 4 conn-param + 10 tx-handle - 53 protected call sites, 0
no-tx). The 18 became 89 because the two hottest callees each carry every branch
in the tree: adjust_stock_at_location_with_reason 25 terminals and
check_stock_threshold_and_alert_in_tx 25, then clear_tier_default 6,
earn_points_with_conn 4, nine fns at 3, two at 2 and two at 1. The two dead ends
are the baselined ones (create_product_if_absent_with_tx ->
create_product_if_absent_in_tx at products_stock_query.rs:230,
set_audit_rate_limit_for_test -> reset_audit_rate_limit_for_test at audit.rs:383),
so the verdict is unchanged and better evidenced: **no atomicity gap in the
tree**, now measured on every branch instead of on the branch the walk happened
to reach first. What the widening did NOT close: a frame reached only from test
code is still a root by construction (population() drops tests), a loop still
terminates as a reported cycle rather than a verdict, and the walk still cannot
grade a door opened outside the traced names.

ROUND-59 ADDENDUM (a format! head carries the verb, and a verbless one does not):
the round-56 widening resolved a bind array and a let-bound LITERAL, and left the
half of the tree that ASSEMBLES its SQL - 33 rows, 8 of them real writes, in the
files a hand audit walked (db/products_stock_adjust/ledger.rs
rebuild_stock_summary_for, db/products_stock_adjust/movements.rs, db/kds_lines.rs,
db/kds_orders.rs, db/products_crud.rs, db/receipt_code.rs ensure_entity_index and
db/profile/user.rs write_user_profile_with - the round-59 plan row records each).
Three readers now cover it. (1) fmt_let_map binds
`let NAME = format!("HEAD", ..)` and `let NAME = String::from("HEAD")` to the HEAD
literal, advancing past newline and space so a literal that opens on the NEXT line
resolves (without that skip only 11 of the 33 rows do); a name let_map already
bound wins, and a BIND_ARGS name is never read, for the cross-fn shadow reason
LET_RE documents. (2) first_arg_sql grades an INLINE format!/concat!/String::from
argument by the head literal the caller wrote, and returns unknown - never a guess -
when the head carries no verb. (3) an ident that RESOLVES to a verbless literal now
joins the unresolved population instead of falling through as a read:
format!("{} WHERE wi.location_id = ?1 ...", base) puts its verb in the
interpolated part, so the head is silent, and calling that a read is the guess this
census refuses to make (over HEAD that is three list_store_instances reads in
db/workspaces_instances.rs). Measured over HEAD on 2026-12-13: sites 1068 -> 965
(the round-56 BIND_ARGS half, now measured with the 76 empty-array query_map rows
refused as the second spelling of the same skip), unresolved 398 -> 34, writes 376
-> 373, and doors 89 -> 90 with exactly ONE new door -
db/profile/user.rs:366 write_user_profile_with, baselined with the two-caller
evidence (apps/mobile-tauri/src/commands/staff.rs:340 opens at :391 and calls at
:461; crates/kasirmu-bridge/src/staff.rs:726 opens at :773 and calls at :837),
because the caller census traces a multi-write fn only and this one holds a single
write. Every other bucket is byte-identical (core-db own-tx 204, tx-handle 49,
conn-param 30, tx-param 0; modules unchanged), no baseline row was withdrawn, and
--callers and --chains both stay green (16 traced fns, 53 protected call sites, 0
no-tx; 89 terminals, 87 reach a transaction). The 34 that stay unresolved are the
11 transaction-control statements (BEGIN IMMEDIATE / COMMIT / SAVEPOINT / RELEASE /
ROLLBACK, which are openers and closers and carry no verb either), the facade fns
that take sql: &str (namespaced.rs), and the placeholder-first heads whose verb is
interpolated. Self-test 84 -> 96 directions; five kill proofs, one per reader half,
each killed by a DIFFERENT direction (a reader that returns no format! binding
fails the door count, one that keeps counting the empty array fails the unresolved
total, one that cannot read an inline head fails the tx-handle total, one that
cannot skip the newline fails the unresolved total again, and one that reads a
verbless head as a statement fails it in the other direction).
ROUND-60 ADDENDUM (a continuation joins two halves of one literal, and a span
walk adopted an impl block): two repairs in the same round, found by the same
hand audit that walked the round-59 residue - 28 core-db unresolved rows and 1
modules row, the 11 transaction-control statements, and the hand question of
whether any read-shaped opaque row is a write in disguise.

1. STRING_RE could not read a Rust BACKSLASH line continuation. The pattern
   carried three arms - a char class, backslash-any, and a newline - and NONE
   of them matches a backslash followed by a NEWLINE, because the backslash-any
   arm has no DOTALL. So a literal written in the continuation spelling
   resolved NOTHING for all five readers that consult it: const_map, let_map,
   fmt_let_map and both first_arg_sql branches. Five of the files the round-59
   audit walked wear that spelling. Measured over HEAD on 2026-12-13:
   core-db 965 sites / 374 writes / 28 unresolved BEFORE (round 59 left 34),
   965 / 373 / 34 after the widening - one write made visible,
   db/kds_orders.rs:521 update_kds_status, a let-bound format! whose fn opens
   its own transaction at :509, so it grades OWN-TX and not tx-handle - and
   five reads resolved (products_crud.rs:991 and :1055,
   tax/assignments.rs:135 and :206, rates.rs:269). No new door, so no baseline
   row. The round-59 plan row and the journal table both listed
   kds_orders.rs:521 among the writes that round graded: it was NOT graded
   then - it was unresolved, and round 60 grades it. The honest per-round
   counts are eight writes in round 59 and one in round 60.

   The arm alone was not the whole repair. A Rust backslash NEWLINE pair is
   SYNTAX, not content: it means the newline and the indentation that opens
   the next line are not part of the string. STRING_RE now matches the pair, and
   CONT_RE removes it plus that indentation, so the head literal a reader sees
   is the SQL the runtime will build and not a text holding a stray backslash.

2. fn_spans found a body by code.find of the opening brace after a header, with
   no test that the brace belonged to that header. A trait method DECLARATION -
   no body - adopted the next item that opens a brace, which can be an ENTIRE
   IMPL BLOCK, so every write inside it was graded under the first declared
   name and collected whichever sibling fn happened to open a transaction.
   Measured over the whole population: exactly one file wears the shape today
   (db/facade.rs, four declared methods and one impl block, so ONE span covered
   six headers) and it holds zero SQL call sites, so nothing is mis-graded at
   HEAD - the defect was latent, not live, and the repair moves NO census
   number. The repair is two halves of one fact, and only one of them is
   load-bearing: a declaration ends with a semicolon before the first brace and
   a header that owns a body never does; and a body cannot hold another header
   between the header and its opening brace, so a header in that gap proves the
   brace is not ours. Kill proofs: removing the semicolon half fails four
   directions (the impl write loses its own name); removing the next-header half
   alone is GREEN, because the semicolon decides - it is recorded here as the
   secondary half rather than pretended to be a graded one.

The residue is now 28 core-db rows and 1 modules row. By hand, all 11
transaction-control statements are openers and closers inside fns whose writes
are already graded, and the only execute left is the Namespace::execute facade
(namespaced.rs:310), which takes sql: &str and is graded at its literal-SQL
call sites. query_map / query_row / query / prepare / prepare_cached cannot
write, so the residue holds no ungraded write - the hand question round 59 left
open (is any read-shaped opaque row a write in disguise?) is closed NO,
mechanically rather than by fn naming. Self-test 96 -> 102 directions; three
kill proofs, two of them killed by the fixture (the third is the documented
secondary half).
"""
from __future__ import annotations

import argparse
import datetime
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Any

# --- the population ---------------------------------------------------------
# Two families, chosen deliberately: modules/* is the business layer that owns
# the settings defect this gate exists behind, and crates/kasirmu-core/src/db is
# where 20 of the 25 largest site counts live. The other 176 production files
# (apps/, platform/, foundation/, crates/*) are NOT in this population; their
# call sites were measured but not graded, and the note in gates.json records
# that scope so a later round widens with the number in hand.
# The round-68 widening. The two families below graded 152 of the 812 tracked
# production .rs files at HEAD on 2026-12-13, so 197 writes and 30 doors - the
# Tauri command layer, kasirmu-bridge, the cloud server, platform/, the API
# routes - ran with NO transaction evidence asked of them at all. The caller
# census already walked all 812 files (see the comment above DEF_HEAD) and its
# own note said why: "the 152 files the door census walks cannot see a caller in
# kasirmu-bridge or in apps/". Round 48 deferred this widening on the premise
# that the rest is dormant code with no caller; measured now that premise is
# false - the rest holds 30 doors, 14 of them multi-write, and the caller
# evidence the census itself baselined for the profile/user.rs door points into
# apps/mobile-tauri/src/commands/staff.rs.
#
# A spec is a tuple of git pathspecs. The third family is "everything the two
# tracked families do not cover": one positive pathspec (the whole tree) minus
# the two family roots by pathspec exclusion magic, so a file added under a new
# crate is graded without this list being edited. Exclusion by ROOT rather than
# by pattern is what keeps the families disjoint, which matters because the same
# writer can be reached from both sides of a re-export.
POPULATIONS: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("modules", ("modules/*.rs",)),
    ("core-db", ("crates/kasirmu-core/src/db/*.rs",)),
    (
        "rest",
        (
            ".",
            ":!modules",
            ":!crates/kasirmu-core/src/db",
        ),
    ),
)

# The round-68 second half: the production filter was name-shaped, and the tree
# carries test code under production names. Measured at HEAD, seven tracked files
# are named tests.rs / testing.rs / test_helpers.rs (apps/mobile-tauri/
# src/commands/testing.rs, crates/kasirmu-bridge/src/testing.rs,
# crates/kasirmu-security/src/test_helpers.rs, platform/core/src/settings/,
# platform/kernel/src/kernel/, platform/sync/src/), and
# platform/core/src/database/identity_sync.rs holds four #[test] fns whose
# writes seed an in-memory db. Neither spelling is caught by `_tests.rs` or
# `/tests/`, so both were graded as production SQL - which is how a test fixture
# can be counted as an uncovered door. Dropping the whole FILE is the right call
# for the helper files, because a helper exists only to serve tests; an in-file
# #[test] fn is dropped by the span walk instead, so a production fn in the same
# file keeps its grade.
TEST_SUPPORT_NAMES = frozenset(
    {
        "tests.rs",
        "testing.rs",
        "test_helpers.rs",
        "tests_helpers.rs",
        "benches.rs",
    }
)


def is_production(rel: str) -> bool:
    """Whether a tracked .rs path is production code for the door census.

    Two spellings of test code the old filter missed, both measured at HEAD: a
    file NAMED tests.rs / testing.rs / test_helpers.rs (seven tracked files), and
    the conventional _tests.rs sibling plus a tests/ directory. A file is
    dropped by name; a #[test] fn inside a production-named file is handled by
    the span walk, because dropping the whole file there would silently ungrade
    every production fn it holds.
    """
    if not rel.endswith(".rs") or rel.endswith("_tests.rs") or "/tests/" in rel:
        return False
    return rel.rsplit("/", 1)[-1] not in TEST_SUPPORT_NAMES
# Written as an escaped literal bracket, not the "[[ ]]" character-class spelling this
# line carried until 2026-12-14. That spelling still MATCHED (a class holding one
# character is that character's match), but Python parsed it through the nested-set
# path and emitted `FutureWarning: Possible nested set at position 2` on every run of
# this checker - including every CI invocation. Behaviour was correct and the warning
# still cost something: a warning on a gate's stderr trains readers to skim past the
# line where a real one would appear. Same predicate, no class:
TEST_ATTR = re.compile("#\\[\\s*(?:cfg\\(\\s*)?(?:tokio::)?test\\b")


TEST_MOD_ATTR = re.compile(
    '#\\[\\s*cfg\\(\\s*test\\s*\\)\\s*\\]\\s*'
    '(?:#\\[\\s*path\\s*=\\s*"[^"]*"\\s*\\]\\s*)?'
    '(?:pub(?:\\([^)]*\\))?\\s+)?mod\\b'
)


def enclosing_test_mod(code: str, start: int) -> bool:
    """Whether start sits inside a #[cfg(test)] mod block.

    The fn-level attribute walk in is_test_frame cannot see one of these: it stops
    at the first line that is not an attribute, and a 'mod tests {' line is not an
    attribute. So every fn INSIDE a '#[cfg(test)] mod tests { ... }' was graded as
    production code, however test-only its enclosing item. That is the shape the
    round-68 note named and did not close: identity_sync.rs declares
    '#[cfg(test)] mod tests' at :144 and its 'fn schema' (:150) and
    'fn seed_global_user' (:176) still reach the chain walk as roots that reach no
    transaction anywhere - true of a test, meaningless as a finding.

    Measured 2026-12-14: of 546 '#[cfg(test)]' lines in the tree, 535 attach to a
    '#[path = "..._tests.rs"]' module declaration (already excluded with its file)
    and 5 attach to a plain 'mod tests {'. The mod attribute is the only one whose
    reach the fn-level walk misses, and it is the only shape graded here.

    A 'mod x;' declaration carries no braces, so nothing nests inside it and the
    match is skipped. The containment test walks braces forward from the mod's own
    opener rather than counting backwards from start, so a string literal or a
    nested block between the two cannot make a production fn look enclosed.
    """
    if 'cfg(test)' not in code:
        return False
    for m in TEST_MOD_ATTR.finditer(code):
        if m.end() > start:
            break
        brace = code.find('{', m.end(), m.end() + 200)
        if brace < 0 or brace > start:
            continue
        depth = 0
        i = brace
        while i < start:
            ch = code[i]
            if ch == '{':
                depth += 1
            elif ch == '}':
                depth -= 1
                if depth == 0:
                    break
            i += 1
        if i >= start and depth > 0:
            return True
    return False


def is_test_frame(code: str, start: int) -> bool:
    """Whether the fn whose header starts at start carries a test attribute.

    The attribute lines attached to THIS header, and only those. It walks LINE
    boundaries, not a character window, and both halves are measured defects:
    a 96-character window reaches backwards past a short sibling body and into
    that sibling's attribute, which grades a production caller - one
    opening its own transaction - as a test frame and drops the site the census
    exists to count; and a window that stops at `fn` alone misses an
    attribute on the line above an `async fn`, because the walk breaks
    on the word `async`. The walk therefore starts at the beginning of the
    header LINE, so an attribute on that same line, or a preceding one, is
    seen, and stops at the first non-attribute line above it. The line above a
    production fn is its sibling closing brace, which breaks the walk, so a
    sibling attribute can never be seen here. The direction that found this
    failed with the caller-census no-call-site refusal, because a sibling
    attribute sitting about 66 characters above a real caller skipped it.
    """
    hline = code.rfind(chr(10), 0, start) + 1
    if TEST_ATTR.search(code[hline:start]):
        return True
    for line in reversed(code[:hline].split(chr(10))):
        s = line.strip()
        if not s:
            continue
        if not s.startswith("#["):
            break
        if TEST_ATTR.search(s):
            return True
    # Nothing on the fn itself. A fn nested inside a #[cfg(test)] mod is still
    # test-only code - the attribute belongs to its parent item, not to it.
    return enclosing_test_mod(code, start)


# The tail of a receiver that proves the SQL was already graded at a prepare:
# only this shape is skipped as a double-grade, an accessor chain is graded.
PREPARE_TAIL = re.compile(r"[.](?:prepare|prepare_cached)[ ]*[(]")


# The seven rusqlite shape names a SQL call arrives through. A statement
# prepared once and then executed is graded at the prepare, which is where the
# SQL literal lives; the execute of a prepared statement carries params, not SQL.
CALLS = (
    ".execute(",
    ".execute_batch(",
    ".execute_cached(",
    ".query(",
    ".query_row(",
    ".query_map(",
    ".prepare(",
    ".prepare_cached(",
)

# A transaction opened by the function that writes. Ordered evidence only: the
# position of the match is compared against the position of the write, so a
# transaction that opens after the write guards nothing.
OWN_TX = re.compile(
    # Transaction::new_unchecked is the constructor a shared &Connection can
    # reach: Connection::transaction_with_behavior takes &mut self, which a
    # Store-style holder cannot offer. It emits the same BEGIN as the method
    # spellings above, behavior chosen by its second argument.
    r"(?:unchecked_transaction|immediate_transaction|with_transaction|transaction|savepoint|Transaction::new_unchecked)\s*\("
)

CHAR_LITERAL = re.compile(r"'(?:\\.|[^\\'])'")
FN_HEAD = re.compile(r"\bfn\s+[A-Za-z_][A-Za-z0-9_]*")
STRING_RE = re.compile(r'"((?:[^"\\]|\\.|\\\n|\n)*)"')
CONST_RE = re.compile(r"\b(?:const|static)\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=]+)?=\s*\"")
# The round-56 half: a LET binding of a string literal, scoped to the fn it is
# written in. It is deliberately a separate regex and NOT a third alternative in
# CONST_RE above, because const_map is called once per FILE: putting `let` there
# would let a `let params = "INSERT ..."` in one fn resolve the literal
# `params![..]` bind array of a call in a DIFFERENT fn, which is exactly the
# cross-fn shadow the census must never do. The fn-scoped map is merged per fn in
# census_family, so a binding can only ever serve the fn that wrote it.
LET_RE = re.compile(r"\blet\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=]+)?=\s*\"")
# The round-59 half: the SAME binding, but for a SQL text BUILT at runtime.
# `let sql = format!("UPDATE products SET {} WHERE sku = ?")` and
# `let insert_sql = String::from("INSERT INTO stock_movements ...")` are both
# invisible to LET_RE, which reads a string literal only, so the write their
# prepare opened was UNRESOLVED: 33 of the 162 unresolved rows at HEAD on
# 2026-12-13 wore this shape (ledger.rs rebuild_stock_summary_for, kds_lines.rs,
# products_crud.rs, receipt_code.rs, profile/user.rs). Only the HEAD literal is
# read - the part before the first interpolation - because that is where the
# statement's verb lives, and a head with no verb stays unresolved, which is
# the direction that fails closed.
FMT_LET_RE = re.compile(
    r"\blet\s+(?:mut\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=]+)?=\s*(?:format!|concat!|String::from)\s*\("
)
# The three builders again, as a FIRST ARGUMENT instead of a binding:
# conn.execute(&format!("UPDATE {table} SET index_id = ?1 WHERE id = ?2")) - the
# receipt_code.rs:375 write through a caller-owned handle. The bang keeps this
# off the bare identifiers `format` and `concat`, which the IDENT branch of
# first_arg_sql still resolves by name exactly as it resolves any other local.
MACRO_HEAD = re.compile(r"(?:format!|concat!|String::from)\s*\(")
WRITE_WORDS = re.compile(r"\b(insert|update|delete|replace|create|drop|alter|truncate)\b", re.I)
READ_WORDS = re.compile(r"\b(select|pragma|explain|analyze)\b", re.I)
QUALIFIER = r"(?:[A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*::)?"
TX_PARAM = re.compile(r"&\s*(?:mut\s+)?" + QUALIFIER + r"Transaction\b")
CONN_PARAM = re.compile(r"&\s*(?:mut\s+)?" + QUALIFIER + r"Connection\b")
IDENT_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")

# The round-56 half of the blind spot. A Statement invocation whose FIRST
# argument is a rusqlite BIND array - stmt.execute(params![id]),
# stmt.query_map(params![a, b], |r| ...), stmt.query_row(rusqlite::params![id]) -
# is read by first_arg_sql as an unresolvable SQL identifier, which is wrong in
# both directions at once: the call is not a new SQL site (the SQL was graded
# at the prepare, the same place the PREPARE_TAIL chase above refuses to grade
# a second time), and counting it unresolved inflates the population this census
# reports it cannot see. Measured over HEAD on 2026-12-12, these
# spellings are 235 of the 284 ident-shaped unresolved sites: params 196,
# rusqlite 21, param_refs 10, bound 4, binds 2, params_refs 1, ids_only 1. The
# set is MEASURED, not exhaustive - a spelling the tree does not write yet joins
# it when the census own unresolved report names one, never in advance.
BIND_ARGS = frozenset(
    {
        "binds",
        "bound",
        "ids_only",
        "param_refs",
        "params",
        "params_refs",
        "rusqlite",
    }
)
DOOR_ORDER = ("own-tx", "tx-handle", "tx-param", "conn-param", "door")
# A transaction opened as SQL TEXT rather than as a method. This repo writes two
# spellings, both as a string argument to execute_batch, so the method-shaped
# OWN_TX cannot see either and the fn reads as one autocommit statement per
# line: a SAVEPOINT <name> (TOOLING-WTXWINDOW-01, round 52, downgrade.rs:78) and
# a BEGIN [IMMEDIATE|DEFERRED|EXCLUSIVE] (TOOLING-WTXBEGIN-01, round 51,
# popularity.rs:982 and stock_counts.rs:145). Both feed the position comparison,
# so a transaction that opens AFTER the write still guards nothing. What does
# NOT open one: a RELEASE, a ROLLBACK TO or a COMMIT of the same name - none of
# them carries the opening word. The trailing boundary keeps BEGINNING from
# matching, and comments are masked before this runs, so only the string
# contents (the SQL itself) reach the regex.

# The savepoint NAME is a name in the SQLite grammar, not only a bare identifier:
# it may be a quoted identifier or a string literal, so SAVEPOINT "over_quota"
# is the same statement as SAVEPOINT over_quota. A reader that accepts only the
# plain spelling grades every statement inside a quoted-name savepoint as
# autocommit - the undercount direction of TOOLING-WTXBEGIN-01, where the census
# baselined real doors as debt because it could not see the protection they
# already had. Both quote spellings therefore match, with an optional leading
# backslash in each, because mask_comments() preserves string CONTENTS RAW and
# a Rust escaped quote (chr(92) + chr(34)) reaches the regex as those two
# characters rather than as one quote. Round 52 measured the whole graded
# population for a third unmatched spelling and found none - see the census in
# the round-52 journal entry - so this is a blind-direction repair for the next
# use, pinned by fixture directions, not a repair behind a measured door.
SQL_TX = re.compile(
    r"\bSAVEPOINT\s+(?:[A-Za-z_][A-Za-z0-9_]*"
    r"|\\?"
    r'"(?:[^"\\]|\\.)*\\?"'
    r"|\\?\'(?:[^'\\]|\\.)*\\?\')"
    r"|\bBEGIN(?:\s+(?:IMMEDIATE|DEFERRED|EXCLUSIVE))?\b"
)


class CensusError(Exception):
    """The census cannot describe the tree it was pointed at (exit 2)."""


# --- masking -----------------------------------------------------------------
# Copied from the house pair at scripts/verify/verify-architecture-boundaries.py:390
# (mask_comments_and_strings) and :538 (mask_code_preserving_comments), because
# the load-bearing detail is theirs. This one masks comments and PRESERVES string
# contents, since the SQL text is the subject; block comments nest in Rust, so a
# depth counter rather than a boolean; and a quote opens a string only when it
# closes within one character, so a lifetime (&'static str) does not swallow the
# rest of the file - the exact trap that comment at :127-129 records.
def mask_comments(text: str) -> str:
    out: list[str] = []
    i = 0
    in_block = 0
    n = len(text)
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        if in_block:
            if ch == "/" and nxt == "*":
                in_block += 1
                out.append("  ")
                i += 2
            elif ch == "*" and nxt == "/":
                in_block -= 1
                out.append("  ")
                i += 2
            else:
                out.append(ch)
                i += 1
            continue
        if ch == "/" and nxt == "/":
            while i < n and text[i] != "\n":
                out.append(" ")
                i += 1
            continue
        if ch == "/" and nxt == "*":
            in_block = 1
            out.append("  ")
            i += 2
            continue
        if ch == '"':
            out.append(ch)
            i += 1
            while i < n:
                c = text[i]
                if c == "\\" and i + 1 < n:
                    out.append(text[i : i + 2])
                    i += 2
                    continue
                out.append(c)
                i += 1
                if c == '"':
                    break
            continue
        if ch == "'":
            lit = CHAR_LITERAL.match(text, i)
            if lit:
                out.append(text[i : lit.end()])
                i = lit.end()
            else:
                out.append(ch)
                i += 1
            continue
        out.append(ch)
        i += 1
    return "".join(out)


def fn_spans(code: str) -> list[tuple[int, int, str]]:
    """Outermost fn spans as (start, end, header) over masked code.

    A nested fn (a closure is not matched; a real nested fn is) is skipped while
    its parent is open, so a site is graded once, by the function that owns it.
    """
    spans: list[tuple[int, int, str]] = []
    open_end = -1
    # ALL headers first: the second half of the swallow check below needs the NEXT
    # header, and finding it after the fact re-walks the whole file.
    matches = list(FN_HEAD.finditer(code))
    for i, m in enumerate(matches):
        if m.start() < open_end:
            continue
        brace = code.find("{", m.end())
        if brace < 0:
            continue
        # The swallow: a header with NO BODY adopts the next item that opens a
        # brace. A trait method DECLARATION is exactly that header - it ends with a
        # semicolon - and the next item to open a brace can be an entire IMPL
        # block, so one span covers every fn in the impl and the first
        # declaration collects their sites as its own. Two halves of one fact: a
        # declaration ends with a semicolon before the first brace and a header
        # that owns a body never does; and a body cannot hold another header
        # between the header and its opening brace, so a header in that gap
        # proves the brace is not ours. Measured over the population: exactly one
        # file wears the shape today (db/facade.rs, four declared methods and one
        # impl block, so ONE span covered six headers) and it holds zero SQL call
        # sites - the defect was latent, not live, so this changes NO census
        # number today; the cost of leaving it is any site added to that file.
        gap = code[m.end() : brace]
        nxt = matches[i + 1] if i + 1 < len(matches) else None
        if ";" in gap or (nxt is not None and nxt.start() < brace):
            continue
        depth = 0
        j = brace
        while j < len(code):
            if code[j] == "{":
                depth += 1
            elif code[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        spans.append((m.start(), j + 1, m.group(0)))
        open_end = j + 1
    return spans


# A Rust string literal may join two of its lines with a BACKSLASH followed by
# a NEWLINE: the pair means the newline and the indentation that opens the
# next line are not part of the string. STRING_RE now matches the pair, so a
# reader that took s.group(1) plain carried backslash, newline and indentation
# into the SQL text and no verb could be found in it - the kds_orders.rs:521
# spelling, the one write the round-60 repair made visible. The pattern is
# built from chr(92) rather than written as a literal, so the file carries no
# backslash of its own for a later edit to double again.
CONT_RE = re.compile(chr(92) * 2 + "r?" + chr(92) + "n[ " + chr(92) + "t]*")


def lit_body(s: re.Match) -> str:
    """The Rust string text a STRING_RE match carries, line continuation removed.

    See CONT_RE above: a backslash NEWLINE pair and the indentation that
    follows it are syntax, not content, so they are removed before the text is
    classified. A literal with no continuation is returned unchanged.
    """
    text = s.group(1)
    if chr(92) in text:
        text = CONT_RE.sub("", text)
    return text

def const_map(code: str) -> dict[str, str]:
    """const/static NAME: &str = "SQL" in this file, by name. File-scoped."""
    out: dict[str, str] = {}
    for m in CONST_RE.finditer(code):
        s = STRING_RE.match(code, m.end() - 1)
        if s:
            out[m.group(1)] = lit_body(s)
    return out


def let_map(code: str) -> dict[str, str]:
    """let NAME [: type] = "SQL" in this fn, by name. FN-SCOPED - see LET_RE.

    The shape is ledger.rs:221, which writes
    `let insert_sql = "INSERT INTO stock_movements ..."` and hands it to
    prepare_cached. CONST_RE read const/static only, so the write that prepare
    opened was UNRESOLVED: the census refused to grade a write whose SQL literal
    sat four lines above the call. Called per fn by census_family, never per
    file, so a binding can only serve the fn that wrote it - the reason this is
    a separate reader and not a third alternative inside CONST_RE.
    """
    out: dict[str, str] = {}
    for m in LET_RE.finditer(code):
        s = STRING_RE.match(code, m.end() - 1)
        if s:
            out[m.group(1)] = lit_body(s)
    return out


def fmt_let_map(code: str, taken: dict[str, str] | None = None) -> dict[str, str]:
    """let NAME [: type] = format!("HEAD", ..) in this fn, by name. FN-SCOPED.

    The half of the binding the tree writes more often than the literal half,
    and the reason the unresolved population was not a triage of writes: a SQL
    text ASSEMBLED at runtime still carries its verb in the head literal, so a
    census that refused to look at it filed 33 rows unreadable, 8 of them real
    writes (ledger.rs rebuild_stock_summary_for, kds_lines.rs,
    products_crud.rs, receipt_code.rs, profile/user.rs - the hand audit behind
    the round-59 plan row). Only the head is recorded. Two refusals keep the
    reader from guessing:

    * a name `taken` (let_map) already bound wins. The literal
      binding is what the code reads; a format! of the same name would be a
      guess at a text nobody wrote.
    * a name in BIND_ARGS is never read here, for the cross-fn shadow reason
      LET_RE documents - `let params = format!(...)` is a bind array
      with a format! in it, not SQL, whatever its shape.

    A head with no verb - format!("AND sku IN ({})") - is classified unknown by
    classify() and stays unresolved. That is the direction that fails closed,
    and it is what the fmt_fragment fixture pins.
    """
    out: dict[str, str] = {}
    for m in FMT_LET_RE.finditer(code):
        name = m.group(1)
        if name in out or (taken is not None and name in taken):
            continue
        if name in BIND_ARGS:
            continue
        at = m.end()
        while at < len(code) and code[at] in " \t\r\n":
            at += 1
        s = STRING_RE.match(code, at)
        if s:
            out[name] = lit_body(s)
    return out


# A PRAGMA is not a data write, and the `truncate` in
# `PRAGMA wal_checkpoint(TRUNCATE)` is that pragma's mode argument, not the DDL
# keyword WRITE_WORDS matches. rusqlite runs a pragma on the connection, so no
# transaction the caller could hold open changes what it does: grading it as a
# write through a door reports an atomicity gap where there is no statement to
# make atomic. Measured at HEAD, that is crates/kasirmu-cli/src/commands/
# crates/kasirmu-cli/src/commands/backup.rs:473 in restore_database (split out of run_restore), one of the
# 25 doors the rest widening surfaced.
# It stays a graded SITE - a reader can still see it ran - and stops being a
# write.
def classify(sql: str) -> str:
    if re.match(r"\s*pragma\b", sql, re.I):
        return "read"
    if WRITE_WORDS.search(sql):
        return "write"
    if READ_WORDS.search(sql):
        return "read"
    return "unknown"


def first_arg_sql(code: str, at: int) -> tuple[str, str]:
    """(kind, text) for the first argument starting at offset at.

    kind is write / read / unknown / ident / bind / inline. ident names a const
    the caller resolves separately; opaque is a spelling this census refuses to
    guess at; bind is a rusqlite bind array, which is not an SQL argument at
    all; inline is a format!()/concat!/String::from() argument, graded by the
    HEAD literal it opens with.
    """
    at = _skip_ref(code, at)
    # An EMPTY bind array as the first argument: stmt.query_map([], |row| ...).
    # The SQL was graded at the prepare that produced the handle, so this call
    # is the PREPARE_TAIL double-grade class in a second spelling - the array is
    # where the binds would be and it is empty. Over HEAD on 2026-12-13 the
    # tree writes it 76 times, and every one of those rows was counted as an
    # SQL site this census then refused to read. It is a SKIP, so it lands next
    # to PREPARE_TAIL above the site count rather than inside the unresolved
    # branch, for the reason that comment gives.
    if at + 1 < len(code) and code[at] == "[" and code[at + 1] == "]":
        return "bind", ""
    if at < len(code) and code[at] == chr(34):
        end = _string_end(code, at)
        if end > 0:
            sql = code[at + 1 : end]
            return classify(sql), sql
        return "opaque", ""
    # A builder as the first argument: conn.execute(&format!("UPDATE {table}
    # SET index_id = ?1 WHERE id = ?2")). The head literal is the part of the
    # text the caller wrote, so classify() can grade it; the interpolated tail
    # is not, and a head that carries no verb returns unknown - which
    # census_family files unresolved rather than resolving by guesswork.
    macro = MACRO_HEAD.match(code, at)
    if macro:
        at = macro.end()
        while at < len(code) and code[at] in " \t\r\n":
            at += 1
        s = STRING_RE.match(code, at)
        if s:
            return classify(lit_body(s)), lit_body(s)
        return "unknown", ""
    m2 = IDENT_RE.match(code, at)
    if m2:
        return "ident", m2.group(0)
    return "opaque", ""


def _skip_ref(code: str, at: int) -> int:
    """Skip whitespace and one leading & so the argument head is exposed.

    Index arithmetic rather than slicing: the first reader cut the argument
    with a fixed 400-character window, which silently graded every SQL literal
    longer than that window as opaque. See the ROUND-51 ADDENDUM.
    """
    while at < len(code) and code[at] in " \t\r\n":
        at += 1
    if at < len(code) and code[at] == "&":
        at += 1
        while at < len(code) and code[at] in " \t\r\n":
            at += 1
    return at


def _string_end(code: str, at: int) -> int:
    """Offset of the closing quote of the literal starting at at, or -1.

    Offset arithmetic, not a regex over a bounded slice: a bounded slice
    answers "does this literal terminate inside N characters", and for a
    405-character INSERT the answer is no, which drops the site into the
    opaque bucket where no later stage looks at it. A backslash escapes the
    next character, so a Rust line continuation inside the literal is
    skipped whole.
    """
    i = at + 1
    total = len(code)
    while i < total:
        char = code[i]
        if char == chr(92):
            i += 2
            continue
        if char == chr(34):
            return i
        i += 1
    return -1


class Reader:
    """Where a file's bytes come from: one git cat-file round trip, or disk.

    ONE round trip, not an interactive conversation. The interactive form
    (write a rev, flush, read a header) deadlocked under this host's shell
    wrapper during development - the pipe buffer holds the rev while git waits
    for more input, the caller waits for a header that never comes, and ten
    identical probes hung at 60s each. Writing every rev at once, closing
    stdin, and parsing the whole stream back is the shape that never hung, and
    it is the cheap one too: a single process for the whole population instead
    of one git invocation per file. That deadlock is why this is not the
    obvious interactive reader, and it is recorded here so a later reader does
    not "simplify" it back.
    """

    def __init__(self, root: Path, from_disk: Path | None) -> None:
        self.root = root
        self.from_disk = from_disk
        self.cache: dict[str, str] = {}

    def load(self, rels: list[str]) -> None:
        """Read every rel into the cache in one cat-file round trip."""
        if self.from_disk is not None:
            for rel in rels:
                path = self.from_disk / rel
                try:
                    self.cache[rel] = path.read_text(encoding="utf-8", errors="replace")
                except OSError as exc:
                    raise CensusError(f"cannot read {rel}: {exc}") from exc
            return
        missing = [rel for rel in rels if rel not in self.cache]
        if not missing:
            return
        # A bare path is not a rev: HEAD:path is the spelling that resolves. The
        # wrong one returns "missing" and an empty body, which is exactly how
        # the first version of this reader produced a census of zero sites.
        #
        # BYTES, NOT TEXT. git sizes a blob in bytes; a text-mode stream sizes it
        # in characters, and modules/crm/src/lib.rs carries em dashes, so the
        # character count sits below the byte count, the parse under-consumes,
        # and every later file in the stream is read out of its own body as a
        # header line. The symptom is a census that grades a handful of files and
        # reports zero sites for the rest - the same silent-zero failure mode the
        # population floor exists to catch, wearing a different hat.
        payload = (chr(10).join("HEAD:" + rel for rel in missing) + chr(10)).encode()
        proc = subprocess.run(
            ["git", "-C", str(self.root), "cat-file", "--batch"],
            input=payload,
            capture_output=True,
            timeout=300,
        )
        if proc.returncode != 0:
            raise CensusError(f"git cat-file failed: {proc.stderr.decode(errors='replace').strip()}")
        stream = proc.stdout
        pos = 0
        idx = 0
        while pos < len(stream) and idx < len(missing):
            nl = stream.find(b"\n", pos)
            if nl < 0:
                break
            header = stream[pos:nl]
            parts = header.split()
            if len(parts) < 3 or parts[1] != b"blob":
                self.cache[missing[idx]] = ""
                idx += 1
                pos = nl + 1
                continue
            size = int(parts[2])
            self.cache[missing[idx]] = stream[nl + 1 : nl + 1 + size].decode(
                encoding="utf-8", errors="replace"
            )
            pos = nl + 1 + size + 1
            idx += 1

    def read(self, rel: str) -> str:
        return self.cache.get(rel, "")

    def close(self) -> None:
        self.cache = {}


def _from_disk_files(from_disk: Path, specs: tuple[str, ...]) -> list[str]:
    """The same population, read from a fixture copy instead of git.

    Two halves so a fixture cannot double-grade a file. A positive pathspec is a
    directory glob, exactly as before. An EXCLUDED pathspec (`:!modules`) has no
    git to evaluate it on a disk copy, so it is applied here as a path-prefix
    filter - the same root the real pathspec excludes, and the only spelling the
    fixture walk needs, because the fixture never contains a symlink or a nested
    crate whose root differs.
    """
    positives = [s for s in specs if not s.startswith(":!")]
    excludes = [s[len(":!"):].rstrip("/") for s in specs if s.startswith(":!")]
    found: list[str] = []
    if positives == ["."] or not positives:
        found = [str(p.relative_to(from_disk)) for p in from_disk.rglob("*.rs")]
    else:
        for spec in positives:
            base = from_disk / spec[: -len("/*.rs")] if spec.endswith("/*.rs") else from_disk / spec
            found.extend(str(p.relative_to(from_disk)) for p in base.rglob("*.rs"))
    kept: list[str] = []
    for rel in found:
        if any(rel == ex or rel.startswith(ex + "/") for ex in excludes):
            continue
        kept.append(rel)
    return kept


def population(root: Path, from_disk: Path | None) -> dict[str, list[str]]:
    """The production .rs files per family, by rel path.

    Three ways in, one filter out: git ls-files per spec (the real census), a
    disk walk (a fixture), and is_production at the end for both. The filter is
    the only place a test spelling is decided, so a new family cannot forget it.
    """
    out: dict[str, list[str]] = {}
    for label, specs in POPULATIONS:
        if from_disk is not None:
            found = _from_disk_files(from_disk, specs)
        else:
            proc = subprocess.run(
                ["git", "-C", str(root), "ls-files", *specs],
                capture_output=True,
                text=True,
                check=False,
            )
            if proc.returncode != 0:
                raise CensusError(f"git ls-files failed: {proc.stderr.strip()}")
            found = [line for line in proc.stdout.splitlines() if line.strip()]
        out[label] = sorted({rel for rel in found if is_production(rel)})
    return out


def line_of(code: str, at: int) -> int:
    return code.count("\n", 0, at) + 1


def census_family(
    rel: str,
    code: str,
    bucket_counts: dict[str, int],
    doors: list[dict[str, str]],
    door_shapes: dict[str, int] | None = None,
    conn_rows: list[dict[str, str]] | None = None,
    tx_rows: list[dict[str, str]] | None = None,
) -> tuple[int, int, int]:
    """Grade one file: (sites, writes, unresolved).

    The per-door shape field (single / multi) is collected while walking the
    call sites, because the shape is a property of the whole fn, not of the
    statement, and each door is appended once its fn has been fully walked.

    conn-param rows are recorded alongside the doors since round 54: the bucket
    is counted (rusqlite's Transaction derefs to Connection, so a callee
    taking &Connection may hold one), never graded by this census, and its
    aggregate is unreachable per site - which left the multi-write helpers in
    it untraceable by the caller census until a row per write existed. The
    recorder is not optional in spirit: caller_census cross-checks these rows
    against the aggregate bucket and refuses a tree where the two disagree,
    because that is a census whose recorder fell off, not one that found none.

    tx-handle rows are recorded the same way since round 55. That bucket IS
    graded - a receiver spelled tx is a transaction handle, so the statement is
    protected - and the row adds what the grade cannot say: WHO opens that
    handle. A callee taking a &Transaction parameter and writing two or more
    statements through it is caller-owned exactly as a multi door is, and until
    this round nothing could name one of them: the bucket was an aggregate count
    with no per-site row, so a multi-write *_in_tx helper was invisible to the
    caller census and to a hand audit alike. Same rule as the conn bucket - the
    row is a recorder, never a judgement, and the aggregate cross-check applies
    to it unchanged.
    """
    file_consts = const_map(code)
    sites = writes = unresolved = 0
    for start, end, _head in fn_spans(code):
        # The round-68 third half. A file is not the only spelling of test code:
        # platform/core/src/database/identity_sync.rs holds four #[test] fns that
        # seed an in-memory db, and their writes graded as production DOORS - the
        # file is production-named, so is_production keeps it and the span walk
        # walked the test fns with the rest. Measured at HEAD, that is four of the
        # 30 doors the widening surfaces, all inside `mod tests { ... }`. A test fn
        # never reaches a shipped transaction, so grading one is a false door and a
        # reader who trusts the count walks the wrong file. The attribute is the
        # evidence, and it is read from the text immediately before the fn header.
        if is_test_frame(code, start):
            continue
        body = code[start:end]
        # A let binding is fn-scoped and const_map is file-scoped, so the two
        # are merged per fn rather than once per file: two fns each holding a
        # `let sql = "..."` would otherwise shadow each other, and the last one
        # read would win for both. The fn-local binding wins over a file const of
        # the same name, because that is what the call resolves against.
        literals = let_map(body)
        # The round-59 half: a fn that BUILDS its SQL still names it, and the
        # head literal of the builder still carries the verb. Merged after
        # let_map and keyed the same way, so a literal binding wins over a
        # built one of the same name - the code reads the literal.
        consts = {**file_consts, **literals, **fmt_let_map(body, literals)}
        fn_doors: list[dict[str, str]] = []
        fn_writes = 0
        # The header is read to the fn BODY brace, never from a fixed window.
        #
        # The window was 500 characters and it under-graded a real transaction
        # parameter: crates/kasirmu-api/src/routes/settings.rs fn apply_ops_sqlite
        # takes `conn: &rusqlite::Transaction<'_>`, but its parameter list opens
        # with a six-line comment (O-M27, the note that records the type change
        # that repaired the defect), so the masked file carries ~1,400 blanked
        # characters before the first parameter and the window cut the header at
        # "fn apply_ops_sqlite(" - tx_param False, conn_param False, and its
        # DELETE at :568 graded a DOOR the signature already refuses. Same class
        # as the ROUND-51 ADDENDUM in _skip_ref: a bounded slice answers "does
        # this fit in N characters", and for a long doc comment between the
        # header and its parameters the answer is no, silently.
        #
        # The brace is the boundary that is always right: span starts at the
        # `fn` keyword and the first brace after it opens the body, so nothing
        # between them can be anything but the header. One find() per fn.
        brace = code.find("{", start)
        sig = code[start:brace] if brace > 0 else code[start : start + 500]
        txs = [m.start() for m in OWN_TX.finditer(body)]
        # Both spellings of the same evidence: the method/constructor OWN_TX and
        # the SQL-text savepoint below. Both feed the position comparison, so a
        # transaction that opens after the write still guards nothing.
        txs += [m.start() for m in SQL_TX.finditer(body)]
        tx_param = bool(TX_PARAM.search(sig))
        conn_param = bool(CONN_PARAM.search(sig))
        for call in CALLS:
            pos = 0
            while True:
                at = body.find(call, pos)
                if at < 0:
                    break
                pos = at + 1
                recv = body[max(0, at - 60) : at]
                # A call whose receiver is a prepared statement (conn.prepare(
                # "..")?.execute(..)) was already graded at the prepare, where the
                # SQL literal lives, and counting it twice would inflate the
                # population without grading anything new. A receiver that ends in
                # a close paren for any OTHER reason - an accessor chain such as
                # self.ns.conn() or ns.own() - is a live write site: that is the
                # exact shape SET-WRITE-TX-01 shipped, and grading it is the whole
                # reason this gate exists.
                # The try operator can sit between the close paren and the call
                # (conn.prepare(SQL)?.execute(params)), so the receiver is chased
                # past every trailing ? before the tail is read.
                chased = recv.rstrip().rstrip("?").rstrip()
                if chased.endswith(")") and PREPARE_TAIL.search(chased):
                    continue
                kind, sql = first_arg_sql(code, start + at + len(call))
                if kind == "bind" or (
                    kind == "ident"
                    and sql in BIND_ARGS
                    and consts.get(sql) is None
                ):
                    # An unresolvable first argument that names a rusqlite BIND
                    # array is not an SQL argument at all, so the call is not a
                    # new SQL site: the SQL was graded at the prepare, exactly as
                    # the PREPARE_TAIL chase above refuses to grade
                    # conn.prepare(SQL)?.execute(params) twice. The skip therefore
                    # sits before the site count, next to PREPARE_TAIL rather than
                    # inside the unresolved branch, so the population is not
                    # inflated by 235 rows that carry no SQL to grade. The consts
                    # lookup keeps the precedence honest: a `let params = "INSERT
                    # .."` in scope resolves the ident and the site keeps its
                    # grade, which is the over-reach the const_named_params fixture
                    # pins. The `bind` half is the same spell as an EMPTY array -
                    # stmt.query_map([], |row| ...) - which first_arg_sql reads
                    # itself rather than leaving it to the ident path, because an
                    # empty array is not a name anything can bind.
                    continue
                sites += 1
                if kind == "ident":
                    got = consts.get(sql)
                    if got is None:
                        unresolved += 1
                        continue
                    kind = classify(got)
                    sql = got
                    if kind == "unknown":
                        # A resolved name whose literal carries NO verb is not a
                        # read and not a write: it is a statement this census
                        # cannot grade, which is what unresolved MEANS. The tree
                        # writes the shape as a placeholder-FIRST head -
                        # format!("{} WHERE wi.location_id = ?1 ...", base) -
                        # where the verb is the interpolated part, so the head
                        # literal is silent. Over HEAD on 2026-12-13 that is
                        # three list_store_instances reads in
                        # db/workspaces_instances.rs. Dropping the site instead
                        # (the old behaviour when the elif below was the only
                        # unknown branch) called a verbless statement a READ,
                        # which is the guess this census refuses to make.
                        unresolved += 1
                        continue
                elif kind in ("opaque", "unknown"):
                    unresolved += 1
                    continue
                if kind != "write":
                    continue
                writes += 1
                fn_writes += 1
                recv_tx = bool(re.search(r"\btx\b", recv))
                if any(t < at for t in txs):
                    bucket = "own-tx"
                elif recv_tx:
                    bucket = "tx-handle"
                elif tx_param:
                    bucket = "tx-param"
                elif conn_param:
                    bucket = "conn-param"
                else:
                    bucket = "door"
                bucket_counts[bucket] += 1
                if bucket == "conn-param" and conn_rows is not None:
                    # The per-site half of a bucket the census only ever counts in
                    # aggregate. Round 54 asked what depends on a caller this census
                    # cannot see, and the answer was unreachable: two multi-write
                    # helpers sit here (earn_points_with_conn and
                    # reverse_loyalty_on_refund, 3 and 2 writes), and a multi-write
                    # fn is exactly what the caller census traces when it is a door.
                    # The row is therefore recorded, never judged - this bucket stays
                    # ungraded by construction - and the aggregate cross-check in
                    # caller_census() refuses a tree where the two disagree.
                    conn_rows.append(
                        {
                            "file": rel,
                            "line": line_of(code, start + at),
                            "fn": _head.strip(),
                            "call": call.strip("("),
                            "sql": " ".join(sql.split())[:70],
                        }
                    )
                if bucket == "tx-handle" and tx_rows is not None:
                    # See the docstring: this bucket is graded, so the row is not
                    # a verdict about the statement - it is the only way to say
                    # which fn opens the handle the write runs through.
                    tx_rows.append(
                        {
                            "file": rel,
                            "line": line_of(code, start + at),
                            "fn": _head.strip(),
                            "call": call.strip("("),
                            "sql": " ".join(sql.split())[:70],
                        }
                    )
                if bucket == "door":
                    door = {
                        "file": rel,
                        "line": line_of(code, start + at),
                        "fn": _head.strip(),
                        "call": call.strip("("),
                        "sql": " ".join(sql.split())[:70],
                    }
                    fn_doors.append(door)
        for door in fn_doors:
            door["writes_in_fn"] = str(fn_writes)
            # Doors, not statements: a fn whose other writes run through a
            # transaction is single, because those statements are atomic.
            shape = "multi" if len(fn_doors) > 1 else "single"
            door["shape"] = shape
            doors.append(door)
            if door_shapes is not None:
                door_shapes[shape] = door_shapes.get(shape, 0) + 1
    return sites, writes, unresolved


def door_key(door: dict[str, str]) -> str:
    return f"{door['file']}:{door['line']}:{door['call']}"


def load_baseline(path: Path) -> dict[str, Any]:
    if not path.exists():
        raise CensusError(f"baseline file is missing: {path}")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise CensusError(f"baseline file is unreadable: {exc}") from exc
    if not isinstance(data, dict) or not isinstance(data.get("doors"), dict):
        raise CensusError("baseline must be an object with a 'doors' object")
    return data


BASELINE_DEFAULT = Path(__file__).resolve().parent / "write-transactions-baseline.json"
# Measured over HEAD 2026-12-12: modules 55 files / 42 sites / 12 writes,
# core-db 97 files / 1,261 sites / 364 writes. The floors sit below those numbers
# with margin, and the empty-population case in the self-test proves they bite:
# a census that grades nothing must be refused (exit 2), never reported clean.
POPULATION_FLOOR = {
    "modules": {"files": 40, "sites": 15, "writes": 4},
    "core-db": {"files": 75, "sites": 500, "writes": 100},
}


def should_enforce_floor(from_disk_is_fixture: bool, report_only: bool) -> bool:
    """When the population floor bites, copied from scripts/verify/verify-architecture-boundaries.py:1245.

    Three ways a census can be pointed at nothing, and this function separates them:

    - a real census, not in report-only mode -> the floor FAILS. That is its whole job:
      an earlier draft of this tool wired floor_violation() as dead code and the
      empty-population case printed zeros and exited 0. The floor is the only thing
      standing between a broken reader and a green line.
    - a fixture census (--from-disk) -> exempt. A fixture is one or two files by
      construction, so applying the real floors to it refuses every fixture-driven
      direction. The fixture's own cases carry its correctness; the floor is a
      property of a census claimed to describe THIS repository.
    - --report-only -> exempt. Reporting mode is not a permission to stop measuring,
      but the floor then reads the same tree, so its verdict carries no information
      the report's own numbers do not.

    Return True only when the floor's failure would be a true statement about this
    repository's tree.
    """
    return not from_disk_is_fixture and not report_only


def floor_violation(scope: dict[str, dict[str, int]]) -> str:
    for label, floors in POPULATION_FLOOR.items():
        got = scope.get(label, {})
        for key, floor in floors.items():
            if got.get(key, 0) < floor:
                return (
                    f"population floor: {label} {key} is {got.get(key, 0)}, "
                    f"below the measured floor {floor} - a census this small cannot "
                    f"describe this tree, so its zero means nothing"
                )
    return ""


# --- the caller census -------------------------------------------------------
# A DOOR the census can see, and the claim the baseline cannot prove. The four
# multi doors in this repository are staff.rs create_user_in_tx (:629 + :648)
# and update_user_in_tx (:718 + :764), and the reason the baseline accepts them
# is a sentence in a comment: "the caller must already hold a transaction on
# this connection" (staff.rs:572-579). That sentence was true on 2026-12-12 and
# nothing keeps it true: a caller that stops opening its transaction edits a file
# the door census never reads, so the debt silently becomes an atomicity gap and
# no gate goes red. Round 53 verified the sentence by hand over every production
# call site - six of them, across the bridge, both Tauri apps and two core-db
# files - and this mode is that verification as an instrument.
#
# Wider than POPULATIONS on purpose: the 152 files the door census walks cannot
# see a caller in kasirmu-bridge or in apps/, so the caller population is every
# tracked production .rs file in the repository (812 at HEAD). One cat-file round
# trip still covers both populations, because the reader is one process, not one
# per file, and load() skips what the cache already holds.
DEF_HEAD = re.compile(r"\bfn\s+$")

# The floor is on the population this mode can describe, and it is 1 for the same
# reason the door floors are 40 and 75 files: a census that grades nothing is a
# broken reader, not a clean tree. A reader that finds no multi-door fn reports
# the tree clean, which is the failure the floor refuses.
CALLER_FLOOR = {"multi_fns": 1}

# The floor key and the separator, spelled once so both CensusError messages
# name the same thing and neither carries a nested quote inside an f-string -
# the shape that reads as an expression error at compile time (round 54).
MULTI_FNS_KEY = "multi_fns"
CONN_JOIN = ", "



def multi_door_fns(doors: list[dict[str, str]]) -> list[str]:
    """The fn names holding MORE THAN ONE uncovered write.

    Only the multi shape is traced. A single write is its own SQLite
    transaction, so it cannot be the atomicity gap this mode exists to refuse,
    and a one-write door is debt the baseline already names. Tracing every door
    instead would grade the 85 single doors by a caller rule that does not apply
    to them.
    """
    seen: list[str] = []
    for door in doors:
        if door.get("shape") != "multi":
            continue
        name = re.sub(r"^fn\s+", "", door["fn"].strip())
        if name not in seen:
            seen.append(name)
    return sorted(seen)


def conn_multi_fns(conn_rows: list[dict[str, str]]) -> list[str]:
    """The fn names holding MORE THAN ONE conn-param write.

    Round 54 triaged this bucket and measured the gap that made it blind: it is
    counted in aggregate only (30 sites, measured over HEAD), so a multi-write
    helper hiding in it is unreachable - unreachable by the caller census, which
    traces doors, and unreachable by hand, because the aggregate names no site.
    The bucket stays UNGRADED by construction (a callee taking &Connection may
    validly hold a caller-opened transaction), but the caller rule applies to
    it exactly as it applies to a multi door, so its multi-write fns are traced
    like any other. Two fns in this repository wear that shape at HEAD:
    loyalty.rs earn_points_with_conn (3 writes) and reverse_loyalty_on_refund (2),
    and both were read by hand in round 54 to confirm the callers open one.
    """
    seen: list[str] = []
    counts: dict[str, int] = {}
    for row in conn_rows:
        name = re.sub(r"^fn\s+", "", row["fn"].strip())
        counts[name] = counts.get(name, 0) + 1
    for name, count in counts.items():
        if count > 1 and name not in seen:
            seen.append(name)
    return sorted(seen)


def tx_multi_fns(tx_rows: list[dict[str, str]]) -> list[str]:
    """The fn names holding MORE THAN ONE tx-handle write.

    The mirror of conn_multi_fns, for the bucket the census CAN grade: a write
    whose receiver is spelled tx runs inside a transaction, so the census says
    protected and stops. What it cannot say is WHOSE transaction that is. A
    callee taking a &Transaction parameter and writing two statements through
    it is caller-owned by exactly the rule multi_door_fns traces, and ten such
    fns exist at HEAD (nine in core-db, one in modules/inventory) - invisible
    until the row per write existed. Traced, never judged, for the same reason.
    """
    seen: list[str] = []
    counts: dict[str, int] = {}
    for row in tx_rows:
        name = re.sub(r"^fn\s+", "", row["fn"].strip())
        counts[name] = counts.get(name, 0) + 1
    for name, count in counts.items():
        if count > 1 and name not in seen:
            seen.append(name)
    return sorted(seen)


def production_rs(root: Path, from_disk: Path | None) -> list[str]:
    """Every tracked production .rs file - the population a caller lives in.

    The same three exclusions population() applies, over the whole repository
    instead of two families: a _tests.rs sibling and a file under a tests/
    directory carry no production caller.
    """
    if from_disk is not None:
        found = [str(p.relative_to(from_disk)) for p in from_disk.rglob("*.rs")]
    else:
        proc = subprocess.run(
            ["git", "-C", str(root), "ls-files", "*.rs"],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            raise CensusError(f"git ls-files failed: {proc.stderr.strip()}")
        found = proc.stdout.splitlines()
    # The SAME filter population() applies, not a second copy of its first
    # half. The caller population was the LAST place still name-shaped only: it
    # dropped a _tests.rs sibling and a tests/ directory and nothing else, so the
    # seven tracked files named tests.rs / testing.rs / test_helpers.rs were
    # walked as callers. Measured over HEAD, platform/core/src/database/
    # identity_sync.rs and starter_catalog.rs hold #[test] fns that call the real
    # production doors - 34 of the 42 unprotected call sites the rest widening
    # first measured, every one a test frame naming a production callee. A caller
    # census that grades a test fn reports a refusal the tree does not have, and
    # the reader who trusts it walks production code that is already protected.
    return [rel for rel in found if is_production(rel)]


def caller_sites(rel: str, code: str, name: str) -> list[dict[str, str]]:
    """Every call site of name in this masked file, with the door it runs through.

    Four kinds, one of them graded:

    own-tx   the enclosing fn opens a transaction (either spelling) BEFORE the
             call - the same position rule the door census uses, so a caller
             that opens one after the call site is still graded.
    param    the enclosing fn takes a &Transaction / &Connection parameter, so
             the door belongs to the caller's caller: the one shape the round-53
             hand census had to chase two hops (provisioning.rs:1042
             create_owner_in_tx, whose own caller opens it at :419).
    self     a recursive call inside the fn itself. No frame in it carries a
             caller's transaction, and its doors are baselined debt rather than
             a finding, so it is named and never graded.
    no-tx    anything else, including a call with no enclosing fn at all.

    A definition is not a call site (the name in `fn name(`), and a mention
    inside a comment never was one: mask_comments blanks comments before this
    runs, so only a spelling in code reaches here. Both directions are pinned by
    fixture cases, because a reader that counts the definition reports a phantom
    unprotected site on every callee it can see.
    """
    spans = fn_spans(code)
    needle = name + "("
    out: list[dict[str, str]] = []
    pos = 0
    while True:
        at = code.find(needle, pos)
        if at < 0:
            break
        pos = at + 1
        # A callee NAME is a whole identifier, not a suffix of one. The needle is
        # `name + "("`, and code.find matches it inside a longer name too: at
        # HEAD that produced two phantom rows naming a multi-write `schema` -
        # crates/kasirmu-core/src/db/recovery.rs:124 fn build_schema and :170 fn
        # validate_candidate, both of them the CALL to `build_schema()`, whose
        # tail is the eight characters `schema(`. A caller census that reports a
        # refusal the tree does not have is worse than one that reports fewer: the
        # reader walks eight real sites against forty-two and stops trusting the
        # count. The guard is the character immediately before the match.
        if at > 0 and (code[at - 1].isalnum() or code[at - 1] == "_"):
            continue
        if DEF_HEAD.search(code[max(0, at - 40) : at]):
            continue
        enclosing = next(((s, e, h) for s, e, h in spans if s <= at < e), None)
        if enclosing is None:
            out.append(
                {
                    "file": rel,
                    "line": str(line_of(code, at)),
                    "fn": "(no enclosing fn)",
                    "callee": name,
                    "kind": "no-tx",
                }
            )
            continue
        start, end, span_head = enclosing
        # The SAME test-fn skip census_family applies, and for the same reason.
        # Measured over HEAD, the rest widening put 34 #[test] frames into the
        # caller census: platform/core/src/database/identity_sync.rs and
        # starter_catalog.rs are production-NAMED, so is_production keeps both,
        # and the caller population has no other filter. A #[test] fn that calls
        # a real door names a refusal the tree does not have, and it is 34 of the
        # 42 unprotected sites first measured - which is how a census reports
        # "42 without a transaction in the caller" when the production answer is
        # 8. Reader trusts the number, walks eight real sites against forty-two.
        if is_test_frame(code, start):
            continue
        if re.sub(r"^fn\s+", "", span_head.strip()) == name:
            # A same-named enclosing fn is not proof of recursion: the call may
            # be path-qualified to a DIFFERENT definition. Measured over HEAD:
            # the Tauri wrapper apps/desktop-tauri/src/commands/settings.rs:142
            # `fn get_hardware_settings` calls
            # `kasirmu_bridge::settings::get_hardware_settings(&ctx, &base_dir)`
            # at :147 - a caller of the bridge door, not a self-call. Grading it
            # `self` turned that real call site into a phantom cycle in the
            # chain walk. Only an unqualified call, a dot-receiver call, or a
            # `self::` / `Self::` path names the enclosing definition itself;
            # every other path head is another module and is graded normally.
            before = code[max(0, at - 200) : at]
            path = re.search(
                r"([A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*)::\s*$",
                before,
            )
            if path is None or path.group(1).split("::", 1)[0] in ("self", "Self"):
                out.append(
                    {
                        "file": rel,
                        "line": str(line_of(code, at)),
                        "fn": span_head.strip(),
                        "callee": name,
                        "kind": "self",
                    }
                )
                continue
        sig = code[start : start + 500].split("{")[0]
        offset = at - start
        opened = any(m.start() < offset for m in OWN_TX.finditer(code[start:end]))
        opened = opened or any(
            m.start() < offset for m in SQL_TX.finditer(code[start:end])
        )
        if opened:
            kind = "own-tx"
        elif TX_PARAM.search(sig) or CONN_PARAM.search(sig):
            kind = "param"
        else:
            kind = "no-tx"
        out.append(
            {
                "file": rel,
                "line": str(line_of(code, at)),
                "fn": span_head.strip(),
                "callee": name,
                "kind": kind,
            }
        )
    return out


def conn_recorder_violation(conn_rows, conn_total) -> str:
    """The empty string when the per-site recorder and the aggregate agree.

    census_family() records one row per conn-param write AND increments the same
    bucket that row is read from, so the two numbers are equal on every tree by
    construction. That is exactly why a disagreement means one of the two paths
    died - a recorder that stopped appending, or a counter that started counting
    something else - and the only safe reading of a silently narrowed census is
    to refuse it, not to report the smaller population clean. The conn-param
    bucket is the one place this census cannot grade, so a green line over it is
    read as nothing to see and a recorder that fell off would be invisible.
    """
    if conn_total is None:
        return ""
    if len(conn_rows) == conn_total:
        return ""
    return (
        f"conn-param recorder and aggregate disagree: {len(conn_rows)} "
        f"recorded row(s) vs {conn_total} counted - a census that stopped "
        "recording would report the conn-param population clean without "
        "reading it"
    )


def scope_conn_total(scope: dict[str, dict[str, int]]) -> int | None:
    """The conn-param writes both graded families recorded, or None when neither did."""
    total = sum(c.get("conn-param", 0) for c in scope.values())
    return total or None


def tx_recorder_violation(tx_rows, tx_total) -> str:
    """The empty string when the per-site recorder and the aggregate agree.

    Same argument as conn_recorder_violation, over the one bucket this census
    grades on a spelling rather than on evidence of an open frame: the write is
    protected because its receiver is named tx, and nothing checks that the tx
    the callee receives was opened by the caller. The two numbers are equal on
    every tree by construction - one append and one increment from the same
    statement - so a disagreement is a recorder that fell off, and the only safe
    reading of a silently narrowed census is to refuse it.
    """
    if tx_total is None:
        return ""
    if len(tx_rows) == tx_total:
        return ""
    return (
        f"tx-handle recorder and aggregate disagree: {len(tx_rows)} "
        f"recorded row(s) vs {tx_total} counted - a census that stopped "
        "recording would report the tx-handle population clean without "
        "reading it"
    )


def scope_tx_total(scope: dict[str, dict[str, int]]) -> int | None:
    """The tx-handle writes both graded families recorded, or None when neither did."""
    total = sum(c.get("tx-handle", 0) for c in scope.values())
    return total or None


def caller_census(
    root: Path,
    from_disk: Path | None,
    doors: list[dict[str, str]],
    reader: Reader,
    conn_rows: list[dict[str, str]] | None = None,
    conn_total: int | None = None,
    tx_rows: list[dict[str, str]] | None = None,
    tx_total: int | None = None,
) -> dict[str, Any]:
    """Grade every production call site of every multi-door fn. See caller_sites.

    Measured over HEAD b6b3ad16d on 2026-12-12: 16 traced fns (2 door, 4 conn-param,
    10 tx-handle), 53 call sites, all protected - 36 own-tx, 17 param, 0 self,
    0 no-tx. The door half alone measured 2 fns over 6 sites (5 own-tx, 1 param,
    0 self, 0 no-tx); the param one is provisioning.rs:1042, reached by a second
    hop, which is exactly the claim the baseline sentence made and nothing could
    check, and the round-55 census confirmed it at 4 param sites in the conn
    family too (write_assignment_scope_on at assignments.rs and
    set_audit_rate_limit_for_test at audit.rs).

    Round 54 widened the traced population one bucket past the doors. A conn-param
    fn holding more than one write is the same shape as a multi door - two or
    more statements that are not individually atomic - and until this round it
    was invisible: the bucket is recorded only as an aggregate count, so neither
    the census nor a hand audit could name its multi-write fns. The traced names
    are now the union of the two sets, tagged per site so a reader sees which
    shape it came from, and a traced name with no call site anywhere in the
    walked population is refused, because a silently narrowed census reported
    clean is the failure this mode exists to refuse.

    Round 55 widened it one bucket further, into the bucket the census CAN grade.
    A write whose receiver is spelled tx is protected, and the grade says nothing
    about whose transaction that is: a callee taking tx: &Transaction and writing
    two statements through it is caller-owned by the multi-door rule, and ten such
    fns exist at HEAD (fiscal.rs claim_statutory_number_for_sale, kds.rs
    create_kds_order_with_target_in_tx, kds_orders.rs
    cancel_kds_orders_for_sale_in_tx, products_stock_adjust/adjust.rs
    adjust_stock_at_location_with_reason and
    check_stock_threshold_and_alert_in_tx, products_stock_query.rs
    adjust_stock_in_tx and create_product_if_absent_with_tx, provisioning.rs
    provision_device_inner, tax/scopes.rs clear_tier_default,
    modules/inventory/src/handlers.rs handle_line). The first line of this
    docstring is the measured result: 16 fns, 53 sites, 0 no-tx.
    """
    conn_rows = conn_rows or []
    tx_rows = tx_rows or []
    conn_recorder = conn_recorder_violation(conn_rows, conn_total)
    if conn_recorder:
        raise CensusError(f"caller census: {conn_recorder}")
    tx_recorder = tx_recorder_violation(tx_rows, tx_total)
    if tx_recorder:
        raise CensusError(f"caller census: {tx_recorder}")
    door_names = multi_door_fns(doors)
    conn_names = conn_multi_fns(conn_rows)
    tx_names = tx_multi_fns(tx_rows)
    names = sorted(set(door_names) | set(conn_names) | set(tx_names))
    if len(names) < CALLER_FLOOR["multi_fns"]:
        raise CensusError(
            f"caller census floor: {len(names)} multi-fn tracing name(s) in the graded "
            f"population, below the floor {CALLER_FLOOR[MULTI_FNS_KEY]}"
            " - a census that cannot see one cannot describe this tree, so its "
            "clean means nothing"
        )
    files = production_rs(root, from_disk)
    reader.load(files)
    sites: list[dict[str, str]] = []
    for rel in files:
        code = mask_comments(reader.read(rel))
        for name in names:
            for site in caller_sites(rel, code, name):
                if name in tx_names:
                    site["shape"] = "tx"
                elif name in conn_names:
                    site["shape"] = "conn"
                else:
                    site["shape"] = "door"
                sites.append(site)
    for label, group, shape, joiner in (
        ("tx-handle", tx_names, "tx", CONN_JOIN),
        ("conn-param", conn_names, "conn", CONN_JOIN),
    ):
        if group and not any(s["shape"] == shape for s in sites):
            # The traced name exists but was never called anywhere in the walked
            # population, which cannot be true of a census that traced every
            # production .rs file. A silently narrowed population reported clean is the
            # failure this census exists to refuse, so it is a CensusError here too.
            # The bucket name and the shape tag are deliberately separate: the
            # message names the bucket a reader recognises from the census line,
            # and the tag is what the report groups by.
            raise CensusError(
                f"caller census: the {label} multi-write fn(s) "
                f"({joiner.join(group)}) have no call site in the walked population, "
                "which cannot be true of a census that traced every production .rs"
            )
    return {
        "multi_fns": names,
        "door_fns": door_names,
        "conn_fns": conn_names,
        "tx_fns": tx_names,
        "call_sites": sites,
        "unprotected": [s for s in sites if s["kind"] == "no-tx"],
        "counts": {
            kind: sum(1 for s in sites if s["kind"] == kind)
            for kind in ("own-tx", "param", "self", "no-tx")
        },
    }


def caller_violation(report: dict[str, Any]) -> str:
    """The one-sentence verdict, or the empty string when every caller holds one."""
    bad = report["unprotected"]
    if not bad:
        return ""
    names = sorted({s["callee"] for s in bad})
    return (
        f"{len(bad)} call site(s) of a multi-write fn run with no transaction open "
        f"before the call: {', '.join(names)}"
    )


# --- the chain walk ---------------------------------------------------------


CHAIN_DEPTH = 8




def bare_fn(head: str) -> str:
    """The callee name a caller_sites row carries, without the span-header prefix.

    caller_sites records the enclosing span HEAD, and fn_spans builds that head
    from the WHOLE FN_HEAD match - so the value a row carries is
    "fn adjust_stock_at_location_with_reason", with the "fn " still on it, and
    not the bare name. The chain walk recurses on the callee NAME, so a head
    that keeps its prefix matches no call site anywhere in the tree: every chain
    then dead-ends at what reads exactly like a root, and a self-recursive pair
    reads exactly like a cycle. Both failures are silent, which is why this
    helper exists rather than one strip per call site.

    Written without a regex on purpose. The obvious spelling is a substitution
    on a pattern containing a backslash, and this host's edit path has now
    dropped that backslash twice, turning the strip into a no-op that still
    passes every syntax check and only shows up as a wrong walk. prefix removal
    cannot fail that way.
    """
    head = head.strip()
    return head[3:].lstrip() if head.startswith("fn ") else head

def frame_attributable(
    site: dict[str, str],
    name: str,
    defs_files: dict[str, set[str]] | None,
    allow: frozenset[str] | None = None,
) -> bool:
    """True when a call site of `name` can be a call of the fn being walked.

    The walk holds names. A name is a fn only once, and in this tree the common
    ones are many: `run` is defined eight times, `record` six, `new` one hundred
    and sixty-eight, and a caller census that searches the whole population for
    the text `name(` finds the call sites of ALL of them. Two conditions make a
    site a genuine call: the site sits in a file that holds a definition (a
    module-local call resolves there), or the name is carried by exactly one
    definition anywhere (an unqualified call then has only one target). Neither
    condition reaching, the honest verdict is that the frame cannot be named -
    not a gap.

    `allow` is the closed set of files one definition can live in, carried down
    the walk. Once a hop has been attributed to a caller, that caller's OWN
    definition is known by file: the call site that reached it named the file.
    Every later hop is therefore checked against that file and not against the
    whole tree, which is what ends the class the name-keyed walk cannot - a
    `self.record(` inside an impl whose file also defines a free `fn record`
    is a call of the METHOD and never reaches the free fn's callers.
    """
    if allow is not None:
        # A hop of the walk follows ONE definition, and the call site that
        # reached it already named the file that definition lives in. So the
        # next hop is checked against that definition, not against every fn in
        # the tree that shares the name:
        #
        #   one definition of the name -> an unqualified call has exactly one
        #     possible target, so any site can be it (the pre-existing rule).
        #   several definitions -> only a site in the attributed file can be a
        #     call of the attributed def. A bare name( in another file resolves
        #     to that file's own fn of the same name, which is a different
        #     definition and must not continue this chain.
        #
        # This is the part a name-keyed walk cannot express: without it,
        # self.record( inside crates/qris-core/src/notification.rs reaches the
        # call sites of fn record in five other files, and fn matches is reported
        # as a frame of the CLI rekey chain.
        local = defs_files.get(name) if defs_files else None
        if not local:
            return True
        if len(local) == 1:
            return True
        return site["file"] in allow and site["file"] in local
    if defs_files is None:
        return True
    holders = defs_files.get(name)
    if not holders:
        return True
    if site["file"] in holders:
        return True
    return len(holders) == 1


def chain_terminals(
    name: str,
    sites_of,
    origin: str = "",
    depth: int = CHAIN_DEPTH,
    seen: frozenset = frozenset(),
    defs_of=None,
    defs_files: dict[str, set[str]] | None = None,
    allow: frozenset[str] | None = None,
) -> list[dict[str, str]]:
    """Every terminal the call chains of name reach, one dict per terminal.

    The caller census grades ONE hop and then stops. A site whose caller takes
    a &Transaction / &Connection parameter is graded `param`, and that grade is
    an ASSUMPTION, not a measurement: the door belongs to the caller's caller,
    and nothing in that census looks at the frame that opens it. Round 53 chased
    the assumption by hand for one fn (provisioning.rs:1042
    create_owner_in_tx, whose own caller opens it at :419); this walk generalises
    that chase, so the one thing a `param` verdict takes on faith is something a
    checker can now test. A chain is followed only while every frame takes the
    handle as a parameter, which is the only shape the assumption covers.

    Terminals, and what each one means:

    tx     a caller opens a transaction before the call. The door the `param`
           grade assumed, traced to the frame that actually holds it.
    no-tx  a caller opens none. For a multi-write callee that is the atomicity
           gap this whole family refuses: its statements then run one per
           SQLite autocommit.
    root   no call site anywhere in the walked population. Either the chain
           runs into test code the production census cannot see by
           construction, or it runs into a door nothing has wired a caller to
           yet. A root is safe to accept only BY NAME - a dead end someone
           wrote down and explained - which is what the baseline entry
           chain_violation enforces exists for.
    cycle  the chain loops back onto a frame already on it.
    depth  the chain runs past CHAIN_DEPTH frames.

    EVERY branch of a callee is walked, one terminal per call site. The first
    version of this walk stopped at the first own-tx caller it found and graded
    nothing else, which reintroduced the one assumption the mode was written to
    test: a callee called from a frame that opens a transaction AND from a frame
    that opens none was reported through the protected frame alone, so the
    unprotected path - the only thing this mode exists to find - was invisible.
    Walking every site costs nothing measurable (89 terminals over HEAD instead
    of 18) and removes the need for a reader to trust that the walk happened to
    reach the interesting branch first.
    """
    origin = origin or name
    if name in seen:
        return [
            {"terminal": "cycle", "fn": origin, "frame": name, "file": "", "line": ""}
        ]
    if depth == 0:
        return [{"terminal": "depth", "fn": origin, "frame": name, "file": "", "line": ""}]
    seen = seen | {name}
    sites = sites_of(name)
    if not sites:
        # A dead end is actionable only if it names a file and a line, so the
        # root carries the DEFINITION of the caller that has no caller of
        # its own - otherwise the refusal sends the reader to grep a name.
        spot = defs_of(name) if defs_of is not None else ("", "")
        return [
            {
                "terminal": "root",
                "fn": origin,
                "frame": name,
                "file": spot[0],
                "line": spot[1],
            }
        ]
    # EVERY branch is walked. A callee with one protected caller is still called
    # from somewhere else, and the first version of this walk stopped at the
    # protected frame and treated the other branch as not its business - which
    # is exactly the assumption this mode exists to test. One terminal per call
    # site: an own-tx site IS the door, a no-tx site is the gap, and a param or
    # self site hands the question to the frame above it.
    out: list[dict[str, str]] = []
    for s in sites:
        kind = s["kind"]
        if not frame_attributable(s, name, defs_files, allow):
            # A call of a NAME is not a call of a DEFINITION. The walk holds
            # names only, and when a name is carried by more than one fn the
            # sites in other files are calls to some other fn that happens to
            # share it - measured over HEAD: the callee
            # ensure_schema_migrations_table has ONE definition and TWO call
            # sites, both in migrations.rs, but their caller is `fn run`, and
            # `run` is defined EIGHT times, so the walk followed the call sites
            # of all eight and reported 34 terminals reaching rate-limit
            # middleware, auth middleware and bench harnesses that never open
            # this connection. Same shape for write_target: its caller
            # `fn record` is defined SIX times, and `self.record(` in a CRDT
            # version vector ends the chain in fn observe. A frame the walk
            # cannot name is a terminal of its own - reported, never refused -
            # and the chain stops there instead of guessing.
            out.append(
                {
                    "terminal": "ambiguous",
                    "fn": origin,
                    "frame": bare_fn(s["fn"]),
                    "file": s["file"],
                    "line": s["line"],
                }
            )
            continue
        if kind == "own-tx":
            out.append(
                {
                    "terminal": "tx",
                    "fn": origin,
                    "frame": bare_fn(s["fn"]),
                    "file": s["file"],
                    "line": s["line"],
                }
            )
        elif kind == "no-tx":
            out.append(
                {
                    "terminal": "no-tx",
                    "fn": origin,
                    "frame": bare_fn(s["fn"]),
                    "file": s["file"],
                    "line": s["line"],
                }
            )
        else:
            # param and self: the door belongs to the caller caller, so the
            # chain continues one frame up. A self site re-enters the name the
            # walk already holds, which the seen guard turns into a cycle
            # terminal rather than an unbounded descent.
            #
            # The frame one hop up is the one THIS site names, so the next hop
            # is attributed against the file this site lives in and not against
            # the whole tree. That is the second half of def-keying: a name that
            # is carried by several fs can only be followed once a file has been
            # chosen, and a call site chooses it. Without the narrowed set, a
            # self.record( inside one impl re-enters the call sites of every fn
            # in the tree that happens to carry that name - the residual defect
            # the round-69 name-keyed walk left in this branch.
            out += chain_terminals(
                bare_fn(s["fn"]),
                sites_of,
                origin,
                depth - 1,
                seen,
                defs_of,
                defs_files,
                frozenset({s["file"]}),
            )
    return out



IPC_HANDLER_HEAD = re.compile(r"generate_handler!\s*\[")
IPC_HANDLER_ENTRY = re.compile(r"([A-Za-z_][A-Za-z0-9_]*)\s*$")


def ipc_command_names(root: Path, from_disk: Path | None, reader) -> set[str]:
    """Every command name a Tauri `generate_handler![...]` list registers.

    A root terminal is a frame the Rust census cannot see a caller for, and one
    whole class of those is not a gap at all: a `#[tauri::command]` is called by
    the WebView over IPC, so it has no Rust call site by construction. Measured
    2026-12-14, the chain walk reported
    '`prepare_and_launch_update` reaches `prepare_and_launch_update`
    (apps/mobile-tauri/src/commands/updater.rs:990) with no transaction anywhere
    on the chain' - which reads as self-recursion and is really a registered
    command (apps/mobile-tauri/src/app_builder.rs:550). The walk cannot follow
    IPC, so it must say so rather than let the reader assume a caller is missing.

    The scan is textual on purpose: the lists are macro arguments, not items a
    parser for fn definitions can see, and each entry is the last path segment
    of `commands::<module>::<name>`.
    """
    names: set[str] = set()
    files = production_rs(root, from_disk)
    # Explicit load, not a bare read(): Reader.read answers "" for a file it
    # never cached, so a caller that read before loading would see every list as
    # empty and report zero IPC commands - the same silent-zero shape the
    # --derive-notes pass shipped once (every row claimed "no production call
    # site") and that the population floor exists to refuse.
    reader.load(files)
    for rel in files:
        code = mask_comments(reader.read(rel))
        for m in IPC_HANDLER_HEAD.finditer(code):
            close = code.find('])', m.end())
            body = code[m.end() : close if close >= 0 else len(code)]
            # ONE identifier per entry, and it is the LAST segment. Taking every
            # identifier in the list instead would put the module names into the
            # set (commands::audit::list_audit_log_scoped contributes 'commands'
            # and 'audit'), and a root frame that happens to be called `audit`
            # would then be described as IPC surface it is not. Each entry is a
            # path, so the name a handler is registered under is its tail.
            for entry in body.split(','):
                tail = IPC_HANDLER_ENTRY.search(entry)
                if tail:
                    names.add(tail.group(1))
    return names

def chain_census(
    root: Path, from_disk: Path | None, names: list[str], reader
) -> dict[str, Any]:
    """Walk every traced fn's chains and report where they terminate.

    The population is the production .rs set the caller census walks, and the
    per-name lookup is memoised, so a chain that revisits a caller costs one
    walk of the tree rather than one walk per hop.
    """
    files = production_rs(root, from_disk)
    reader.load(files)
    memo: dict[str, list[dict[str, str]]] = {}

    holders: dict[str, set[str]] = {}

    # Every file that carries a definition of a name. defs_of above stops at the
    # first one (a root needs a file and a line, not a census), but the
    # attribution test needs the WHOLE set: a name defined in two files is a
    # name the walk cannot resolve, however many times the first match happens
    # to sit in the frame under test. Measured over HEAD, the names the walk
    # meets are carried this unevenly: run 8 definitions, record 6, matches 2,
    # observe 2, create_tax_rate 3, list_workspaces 4, new 168.
    for rel in files:
        code = mask_comments(reader.read(rel))
        for start, _end, header in fn_spans(code):
            holders.setdefault(bare_fn(header), set()).add(rel)

    defs: dict[str, tuple[str, str]] = {}

    def sites_of(name: str) -> list[dict[str, str]]:
        if name not in memo:
            found: list[dict[str, str]] = []
            for rel in files:
                code = mask_comments(reader.read(rel))
                found += caller_sites(rel, code, name)
            memo[name] = found
        return memo[name]

    def defs_of(name: str) -> tuple[str, str]:
        """The (file, line) of a fn definition, or two empty strings."""
        if name not in defs:
            spot = ("", "")
            for rel in files:
                code = mask_comments(reader.read(rel))
                for start, _end, header in fn_spans(code):
                    if bare_fn(header) == name:
                        spot = (rel, str(line_of(code, start)))
                        holders.setdefault(name, set()).add(rel)
                        break
                if spot[0]:
                    break
            defs[name] = spot
        return defs[name]

    terminals: list[dict[str, str]] = []
    for name in names:
        terminals += chain_terminals(
            name, sites_of, name, defs_of=defs_of, defs_files=holders
        )
    # Mark the roots that are IPC surface, so the report can tell a WebView-only
    # caller from a frame nothing has wired. This does NOT subtract them from the
    # counts: a command with no Rust caller still has no transaction evidence, and
    # refusing it silently would be the kind of narrowing the population floor
    # exists to catch. The flag only changes how the row is WORDED.
    ipc = ipc_command_names(root, from_disk, reader)
    for t in terminals:
        if t["terminal"] == "root" and t["frame"] in ipc:
            t["ipc"] = "1"
    return {
        "terminals": terminals,
        "unprotected": [t for t in terminals if t["terminal"] == "no-tx"],
        "roots": [t for t in terminals if t["terminal"] == "root"],
        "unfinished": [t for t in terminals if t["terminal"] in ("cycle", "depth")],
        "ambiguous": [t for t in terminals if t["terminal"] == "ambiguous"],
        "counts": {
            kind: sum(1 for t in terminals if t["terminal"] == kind)
            for kind in ("tx", "no-tx", "root", "cycle", "depth", "ambiguous")
        },
    }


# --- derived door notes ------------------------------------------------------
# A baselined door carries a NOTE, and the note is the only thing that tells a
# reader why accepted debt is safe. 82 of the 114 baseline rows carried the same
# 163-character placeholder instead ("accepted debt by the round-50 re-baseline;
# no transaction evidence is visible to the census - the caller or a
# struct-owned connection sits outside it"), which is a statement about what the
# READER could not see, never about the write: it is equally true of a correct
# caller-held helper and of a real gap, so it discharges nothing. The notes that
# do earn their place name the evidence - "the caller must already hold a
# transaction" (staff.rs:571-579), "branch-exclusive", "OR IGNORE is idempotent"
# - and every one of those is a fact this census already measures. So the
# placeholder is replaceable mechanically by the facts, which is what this
# function does; it is a REPORTER, never a judge, exactly as the conn and
# tx-handle recorders are.
PLACEHOLDER_MARKERS = (
    "no transaction evidence is visible to the census",
)


def is_placeholder_note(note: str) -> bool:
    """Whether a baseline note is the boilerplate rather than a written reason."""
    return any(m in (note or "") for m in PLACEHOLDER_MARKERS)


def derive_door_note(
    door: dict[str, str], sites: list[dict[str, str]], measured_on: str
) -> str:
    """A note for a baselined door, built only from facts this census measured.

    Three shapes, and the shape is chosen by evidence rather than by name, so a
    fn called update_user cannot be described as caller-held on the strength of
    its spelling:

    caller-held   EVERY production call site opens a transaction before the call,
                  or sits behind a &Transaction / &Connection parameter that the
                  census cannot follow. Then the door is the body of a helper whose
                  transaction belongs one frame up, which is what the baseline
                  sentence claims, and the call sites are named so a reader can
                  check the claim in one grep.
    unwired       no production call site at all. Nothing ungated runs today, and
                  whoever wires a caller has to gate first - the same argument the
                  products_stock_query.rs canonical root carries.
    autocommit    at least one caller runs the write with no transaction open.
                  Then the honest note is the single-statement fact (SQLite wraps
                  one autocommit statement by itself, so a fn holding ONE
                  uncovered write loses no cross-statement atomicity) and NOT a
                  protection claim the census just contradicted.
    """
    name = bare_fn(door["fn"])
    writes = door.get("writes_in_fn", "?")
    # shape and writes_in_fn live on the CENSUS door record, not on the baseline
    # row (a baseline row is a key plus a note), so a caller that only has the
    # baseline row passes them in or gets the honest "?" rather than a guess.
    shape = door.get("shape", "unknown")
    kinds = [s["kind"] for s in sites]
    if not sites:
        return (
            f"no production call site anywhere in the walked population, measured "
            f"{measured_on}: nothing ungated runs today, and whoever wires the first "
            f"caller has to open the transaction there. {writes} uncovered write(s) in "
            f"this fn, so the shape ({shape}) is unchanged by wiring one up."
        )
    if all(k in ("own-tx", "param", "self") for k in kinds):
        where = ", ".join(
            f"{s['file']}:{s['line']} ({s['kind']})" for s in sites[:6]
        )
        more = "" if len(sites) <= 6 else f" and {len(sites) - 6} more"
        return (
            f"caller-held, measured {measured_on}: all {len(sites)} production call "
            f"site(s) of {name} either open the transaction before the call or hold it "
            f"as a parameter - {where}{more}. The fn writes on its own connection "
            f"because the transaction belongs one frame up, so the door is the body of "
            f"a helper and not an ungated path."
        )
    unprotected = [s for s in sites if s["kind"] == "no-tx"]
    where = ", ".join(f"{s['file']}:{s['line']}" for s in unprotected[:4])
    more = "" if len(unprotected) <= 4 else f" and {len(unprotected) - 4} more"
    return (
        f"single-statement autocommit, measured {measured_on}: {writes} uncovered "
        f"write(s) in this fn and shape {shape}, so SQLite wraps the statement in its "
        f"own transaction and there is no cross-statement atomicity to lose here. "
        f"{len(unprotected)} call site(s) run it with no transaction open ({where}{more}), "
        f"which is why the note claims single-statement safety and NOT a caller-held "
        f"transaction. Read --callers before treating the shape as anything but a "
        f"triage pointer."
    )


def census_exit_code(
    door_problems: bool, verdict_problems: bool, report_only: bool
) -> int:
    """The exit code, split into the two classes of finding this tool reports.

    The split is the whole point of --report-only and it is worth stating as a
    function rather than as one boolean expression inside main(), because the
    shape it replaces was wrong for a year:

    door_problems     a door outside the baseline, or a stale baseline entry.
                      This is the gate's verdict and it FAILS THE RUN in either
                      mode - --report-only may suppress the verdict flags, never
                      the ledger's own consistency.
    verdict_problems  the --callers / --chains lists. Both grade a triage claim
                      over the repo-wide production population, so neither is a
                      defect verdict on its own (the census header calls the
                      shape "a TRIAGE POINTER, not a verdict") and both are
                      suppressed under --report-only.

    The bug this function exists to keep dead: an `if not judging: return 0`
    sat ABOVE the block that printed the evidence, so a report-only run emitted
    the two summary lines and NONE of the lists - a count with no list - and any
    caller wiring these steps into a matrix would have wired a step that prints
    nothing. Verified on the fix: --callers --report-only prints all 10 sites
    and exits 0, --callers alone exits 1.
    """
    if door_problems:
        return 1
    if verdict_problems and not report_only:
        return 1
    return 0


def chain_stale(
    chains: dict[str, Any], baseline: dict[str, Any]
) -> list[dict[str, str]]:
    """Baselined chain roots the walk no longer reaches.

    chain_violation's docstring says "Terminals that disappear are reported and
    never refused", and until now NOTHING reported them: the set difference was
    never computed, so a chain_roots row outlived the shape it described with no
    signal at all. Measured 2026-12-14 while grading the cfg(test) exclusion: the
    baseline named
    (set_audit_rate_limit_for_test, reset_audit_rate_limit_for_test) and the walk
    no longer produced it, because
    crates/kasirmu-core/src/db/audit.rs:383/:392 are now recognised as test code
    (both are #[cfg(test)] fns taking a &Connection, so the population filter
    drops them at the root). A stale row is exactly as much a claim about the
    tree as a new door is, and the doors half already refuses to let one sit
    silently - this is the missing half of the same argument.

    Reported, never refused, and that asymmetry is deliberate: the door baseline
    records debt that must not grow, while a chain root records a shape someone
    explained. A tree that closed the shape is an improvement, so it must not
    fail the run - but it must be visible, or the list rots into folklore.
    """
    live = {(t['fn'], t['frame']) for t in chains['roots']}
    return [
        row
        for row in baseline.get("chain_roots", [])
        if (row.get("fn", ""), row.get("frame", "")) not in live
    ]

def chain_violation(chains: dict[str, Any], baseline: dict[str, Any]) -> str:
    """The one-sentence verdict, or the empty string when every chain holds.

    Two refusals, in the order they matter. A chain that reaches a caller
    opening no transaction is the gap itself. A chain that dead-ends at a frame
    the baseline does not name is the other half: a root is safe only when
    someone wrote down why it is one, and a root that is NOT in the baseline is
    a dead end the tree gained since that list was taken - the same argument
    the doors baseline makes about a new door. Terminals that disappear are
    reported and never refused: a chain reaching a transaction today cannot
    have been a defect yesterday.
    """
    gaps = chains["unprotected"]
    if gaps:
        named = ", ".join(sorted({t["fn"] for t in gaps}))
        return (
            f"{len(gaps)} call chain(s) of a multi-write fn reach a caller that "
            f"opens no transaction: {named}"
        )
    known = {
        (row.get("fn", ""), row.get("frame", ""))
        for row in baseline.get("chain_roots", [])
    }
    fresh = [t for t in chains["roots"] if (t["fn"], t["frame"]) not in known]
    if fresh:
        named = ", ".join(sorted({t["fn"] for t in fresh}))
        return (
            f"{len(fresh)} call chain(s) dead-end at a caller the baseline does "
            f"not name: {named}"
        )
    return ""

def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Census SQL writes for the transaction door they run through.")
    parser.add_argument("--root", type=Path, help="Repository root (defaults to this script's repository).")
    parser.add_argument("--from-disk", type=Path, help="Grade a copy of the tree at this path, reading files from disk instead of HEAD.")
    parser.add_argument("--baseline-file", type=Path, help="Baseline JSON path (defaults to scripts/db/write-transactions-baseline.json).")
    parser.add_argument("--report-only", action="store_true", help="Report the census but do not judge it; the printed line then says NOT JUDGING.")
    parser.add_argument("--json", action="store_true", help="Emit stable JSON instead of human-readable output.")
    parser.add_argument("--self-test", action="store_true", help="Run the fixture cases and exit. No file outside a tempdir is touched.")
    parser.add_argument(
        "--derive-notes",
        action="store_true",
        help="Rewrite every PLACEHOLDER baseline note with the facts the census measured (caller evidence, shape, write count). Written reasons are never touched.",
    )
    parser.add_argument(
        "--callers",
        action="store_true",
        help="Also grade every production call site of a multi-door fn for the transaction its caller opens (the caller census).",
    )
    parser.add_argument(
        "--chains",
        action="store_true",
        help="Also follow every traced multi-write fn's call chains to the frame that opens (or fails to open) a transaction (the chain walk). Implies --callers.",
    )
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    root = (args.root or Path(__file__).resolve().parents[2]).resolve()
    from_disk = args.from_disk.resolve() if args.from_disk else None
    baseline_path = (args.baseline_file or BASELINE_DEFAULT).resolve()
    try:
        families = population(root, from_disk)
        baseline = load_baseline(baseline_path)
        reader = Reader(root, from_disk)
        scope: dict[str, dict[str, int]] = {}
        doors: list[dict[str, str]] = []
        conn_rows: list[dict[str, str]] = []
        tx_rows: list[dict[str, str]] = []
        callers: dict[str, Any] | None = None
        chains: dict[str, Any] | None = None
        try:
            if args.callers or args.chains:
                # ONE cat-file round trip covers both populations: the door
                # families are a subset of the repo-wide production .rs set, and
                # load() skips what the cache already holds.
                reader.load(production_rs(root, from_disk))
            for label, files in families.items():
                counts = {
                    "files": len(files),
                    "sites": 0,
                    "writes": 0,
                    "unresolved": 0,
                    "single": 0,
                    "multi": 0,
                }
                buckets: dict[str, int] = {k: 0 for k in DOOR_ORDER}
                reader.load(files)
                shapes: dict[str, int] = {}
                for rel in files:
                    code = mask_comments(reader.read(rel))
                    s, w, u = census_family(
                        rel, code, buckets, doors, shapes, conn_rows, tx_rows
                    )
                    counts["sites"] += s
                    counts["writes"] += w
                    counts["unresolved"] += u
                counts.update(shapes)
                counts.update(buckets)
                scope[label] = counts
            if args.callers or args.chains:
                callers = caller_census(
                    root,
                    from_disk,
                    doors,
                    reader,
                    conn_rows,
                    scope_conn_total(scope),
                    tx_rows,
                    scope_tx_total(scope),
                )
                if args.chains:
                    chains = chain_census(root, from_disk, callers["multi_fns"], reader)
        finally:
            reader.close()
    except CensusError as exc:
        print(f"write-transactions: {exc}", file=sys.stderr)
        return 2
    # The floor bites on a real census only -- see should_enforce_floor for why a
    # fixture and a report-only run are exempt. It was dead code until the
    # self-test's empty-population case caught it printing zeros and exiting 0.
    violation = (
        floor_violation(scope)
        if should_enforce_floor(from_disk is not None, args.report_only)
        else ""
    )
    if violation:
        print(f"write-transactions: {violation}", file=sys.stderr)
        return 2
    known = set(baseline["doors"])
    found = {door_key(d): d for d in doors}
    new = [d for k, d in found.items() if k not in known]
    stale = [k for k in known if k not in found]
    if args.derive_notes:
        # A placeholder note is a statement about the READER ("no transaction
        # evidence is visible to the census"), which is true of a correct
        # caller-held helper and of a real gap alike, so it discharges nothing.
        # Every fact the replacement needs is already measured here: the call
        # sites of this exact fn, their kinds, and the door's own shape. A
        # WRITTEN reason is never touched, and a stale row is left for the stale
        # verdict to name rather than annotated as if it still existed.
        measured_on = datetime.date.today().isoformat()
        files_all = production_rs(root, from_disk)
        # LOADED, not merely listed. reader.read() answers "" for a file that was
        # never loaded, and the door families loaded above are 152 of the 815, so
        # without this line every caller outside those families is invisible and
        # every note reads "no production call site anywhere" - a census of one
        # population quoted about another. That is the same silent-zero shape the
        # population floor exists to refuse, in a helper that has no floor.
        reader.load(files_all)
        sites_cache: dict[str, list[dict[str, str]]] = {}
        rewritten = 0
        for key, row in baseline["doors"].items():
            if not is_placeholder_note(row.get("note", "")):
                continue
            record = found.get(key)
            if record is None:
                continue
            name = bare_fn(record["fn"])
            if name not in sites_cache:
                sites_cache[name] = [
                    s
                    for rel in files_all
                    for s in caller_sites(rel, mask_comments(reader.read(rel)), name)
                ]
            row["note"] = derive_door_note(record, sites_cache[name], measured_on)
            rewritten += 1
        baseline_path.write_text(
            json.dumps(baseline, indent=2, ensure_ascii=False) + chr(10), encoding="utf-8"
        )
        print(
            f"write-transactions: {rewritten} placeholder note(s) derived from "
            f"measured evidence in {baseline_path.name}"
        )
    judging = not args.report_only
    # A report-only run prints the SAME verdicts as a judging one - the lists are
    # the reason the mode exists - and only the exit code differs. The old
    # `if not judging: return 0` sat ABOVE the print block, so --report-only
    # printed the two summary lines and none of the evidence, which makes the
    # mode a count without a list and the run useless to the human it is for.
    if args.json:
        print(
            json.dumps(
                {
                    "doors": [found[k] for k in sorted(found)],
                    "new_doors": new,
                    "stale_baseline": stale,
                    "population": scope,
                    "callers": callers,
                    "chains": chains,
                    "judging": judging,
                },
                indent=2,
                sort_keys=True,
            )
        )
    else:
        print("write-transactions: SQL writes and the transaction door they run through")
        for label in sorted(scope):
            c = scope[label]
            print(
                f"  {label}: {c['files']} file(s), {c['sites']} SQL call site(s), "
                f"{c['writes']} write(s) graded, {c['unresolved']} unresolved - "
                f"own-tx {c['own-tx']}, tx-handle {c['tx-handle']}, "
                f"tx-param {c['tx-param']}, conn-param {c['conn-param']}, door {c['door']}"
                f"    of those doors: {c['single']} single-statement, "
                f"{c['multi']} multi-write (an atomicity gap)"
            )
        if callers is not None:
            c = callers
            print(
                f"  caller census: {len(c['multi_fns'])} multi-write fn(s), "
                f"{len(c['door_fns'])} door + {len(c['conn_fns'])} conn-param + "
                f"{len(c['tx_fns'])} tx-handle, "
                f"{c['counts']['own-tx'] + c['counts']['param']} protected call site(s), "
                f"{c['counts']['no-tx']} without a transaction in the caller"
            )
        if chains is not None:
            c = chains
            print(
                f"  chain walk: {len(c['terminals'])} chain terminal(s) - "
                f"{c['counts']['tx']} reach a transaction, "
                f"{c['counts']['no-tx']} reach none, "
                f"{c['counts']['root']} dead-end, "
                f"{c['counts']['cycle']} cycle, "
                f"{c['counts']['depth']} deeper than {CHAIN_DEPTH}"
                + (
                    f", {c['counts']['ambiguous']} of them frames the walk "
                    f"cannot name by the name it holds"
                    if c["counts"].get("ambiguous")
                    else ""
                )
            )
        if args.report_only:
            print("  NOT JUDGING (--report-only): the door verdict still decides the exit code")
    unprotected = caller_violation(callers) if callers is not None else ""
    chain_refusal = chain_violation(chains, baseline) if chains is not None else ""
    chain_stale_rows = chain_stale(chains, baseline) if chains is not None else []
    if new:
        print(f"write-transactions: {len(new)} new door(s):", file=sys.stderr)
        for d in new:
            print(
                f"  {d['file']}:{d['line']} {d['fn']} {d['call']} runs a write outside any transaction: {d['sql']}",
                file=sys.stderr,
            )
    if stale:
        print(f"write-transactions: {len(stale)} stale baseline entry(ies): {', '.join(sorted(stale))}", file=sys.stderr)
    if chain_stale_rows:
        named = sorted(f"{r.get('fn', '')} -> {r.get('frame', '')}" for r in chain_stale_rows)
        print(
            f"write-transactions: {len(chain_stale_rows)} stale chain_roots row(s) - the walk no longer reaches them: "
            + ", ".join(named),
            file=sys.stderr,
        )
    if unprotected:
        print(f"write-transactions: {unprotected}", file=sys.stderr)
        for s in callers["unprotected"]:
            print(
                f"  {s['file']}:{s['line']} {s['fn']} calls {s['callee']} with no transaction open before the call",
                file=sys.stderr,
            )
    if chain_refusal:
        print(f"write-transactions: {chain_refusal}", file=sys.stderr)
        # A no-tx terminal and a root terminal are DIFFERENT findings and used to
        # print the same sentence, which made the second one read like a
        # self-referential gap: 'prepare_and_launch_update reaches
        # prepare_and_launch_update (commands/updater.rs:1320) with no transaction
        # anywhere on the chain' is a frame with NO RUST CALLER (it is a Tauri
        # command the WebView invokes), not a frame whose caller forgot a
        # transaction. A reader who believes the old sentence greps a name that is
        # called from nowhere on purpose.
        for t in chains["unprotected"]:
            where = f"{t['file']}:{t['line']}" if t["file"] else "no call site"
            print(
                f"  {t['fn']} reaches {t['frame']} ({where}) with no transaction anywhere on the chain",
                file=sys.stderr,
            )
        for t in chains["roots"]:
            where = f"{t['file']}:{t['line']}" if t["file"] else "no call site"
            how = (
                "registered as a Tauri IPC command, so the WebView is its only caller"
                if t.get("ipc")
                else "test-only callers, or nothing wired to it yet"
            )
            print(
                f"  {t['fn']} dead-ends at {t['frame']} ({where}) - a frame with no "
                f"production call site: {how}",
                file=sys.stderr,
            )
    return census_exit_code(
        door_problems=bool(new or stale),
        verdict_problems=bool(unprotected or chain_refusal),
        report_only=args.report_only,
    )


# --- self-test ---------------------------------------------------------------
# Fixture-driven: every case writes a small Rust file into a tempdir, runs the
# census over it from disk, and asserts a VERDICT (a door count, or an exit
# code), never only a number. A case that could pass while main() ignored its
# answer is the failure mode this project keeps finding, so the assertions name
# the door list and the exit code together.
WRITE_TX_SOURCE = """use rusqlite::{Connection, Transaction};

struct Namespace { conn: Connection }

impl Namespace {
    fn conn(&self) -> &Connection {
        &self.conn
    }

    fn own(&self) -> &Connection {
        &self.conn
    }
}

struct Repo {
    ns: Namespace,
}

const SQL_INSERT: &str = "INSERT INTO settings (key, value) VALUES (?1, ?2)";

impl Repo {
    // The shape SET-WRITE-TX-01 shipped: a write through an accessor chain, with
    // no transaction anywhere in the function. The receiver ends in a close paren,
    // so an earlier reader skipped it as a double-graded prepared statement and
    // graded nothing - the gate was blind to its own reason to exist.
    fn accessor_write(&self) -> rusqlite::Result<usize> {
        self.ns.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])
    }

    // The accessor chain through a prepared statement: the SQL literal lives at
    // the prepare, so the execute after the ? is the same write graded twice. A
    // census that counts both inflates its own doors, which is why the receiver
    // tail, not its shape, decides what is skipped.
    fn accessor_prepare_chain(&self) -> rusqlite::Result<usize> {
        self.ns.conn().prepare("INSERT INTO t (a) VALUES (?1)")?.execute([1])
    }

    // A write that exists only in a comment must never be graded: the masker
    // blanks comments before the census walks the code, so this line is read as
    // prose, and a mutant that stops masking reports a door here.
    fn commented_out_write(&self) -> rusqlite::Result<usize> {
        // self.ns.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])
        Ok(0)
    }

    fn own_tx_write(&self) -> rusqlite::Result<usize> {
        let tx = self.ns.conn().unchecked_transaction()?;
        let rows = tx.execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        tx.commit()?;
        Ok(rows)
    }

    fn tx_after_write(&self) -> rusqlite::Result<usize> {
        let rows = self.ns.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        let tx = self.ns.conn().unchecked_transaction()?;
        tx.commit()?;
        Ok(rows)
    }

    fn const_write(&self) -> rusqlite::Result<usize> {
        self.ns.conn().execute(SQL_INSERT, [1, 2])
    }

    fn const_write_in_tx(&self) -> rusqlite::Result<usize> {
        let tx = self.ns.conn().unchecked_transaction()?;
        let rows = tx.execute(SQL_INSERT, [1, 2])?;
        tx.commit()?;
        Ok(rows)
    }

    fn multiline_write(&self) -> rusqlite::Result<usize> {
        self.ns.conn().execute(
            "INSERT INTO t (a, b)
             VALUES (?1, ?2)",
            [1, 2],
        )
    }

    fn lifetime_and_prose(&self, note: &str) -> rusqlite::Result<usize> {
        // this prose names INSERT INTO t but writes nothing
        let _ = note;
        let tx = self.ns.conn().unchecked_transaction()?;
        let rows = tx.execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        tx.commit()?;
        Ok(rows)
    }

    // The round-59 half A: a SQL text BUILT at runtime, bound to a name, whose
    // head literal still carries the verb. The let-literal half (let_map) was
    // already read; this is the format! half, and without it the write is
    // invisible - ledger.rs rebuild_stock_summary_for, kds_lines.rs,
    // products_crud.rs, receipt_code.rs and profile/user.rs all wear it. No
    // transaction anywhere in this fn, so it is the door the sharpening found
    // at profile/user.rs:366, shrunk to size.
    fn fmt_let_write(&self) -> rusqlite::Result<usize> {
        let sql = format!("UPDATE t SET a = ?1 WHERE id = ?2");
        self.ns.conn().execute(&sql, params![1, 2])
    }

    // The read half, and the direction that keeps a resolved read from staying
    // unresolved: 101 of the 103 opaque rows were reads, and a census that
    // resolved only writes would leave them as noise the next round re-reads.
    fn fmt_let_read(&self) -> rusqlite::Result<i64> {
        let sql = format!("SELECT COUNT(*) FROM t WHERE a = ?1");
        self.ns.conn().query_row(&sql, params![1], |r| r.get(0))
    }

    // The spelling ledger.rs actually writes: the literal starts on the line
    // AFTER the format!(. A reader that expects the head at the macro's open
    // paren resolves NOTHING in this fn - measured, that first attempt found 11
    // of the 33 rows - so the whitespace skip is pinned by its own fn rather
    // than left to the literal head above.
    fn fmt_let_read_multiline(&self) -> rusqlite::Result<i64> {
        let heal_sql = format!(
            "SELECT COUNT(*) FROM t WHERE a = ?1"
        );
        self.ns.conn().query_row(&heal_sql, params![1], |r| r.get(0))
    }

    // The half C: the builder INLINE as the first argument. receipt_code.rs:375
    // writes it through a caller-owned handle, so it grades tx-handle - which is
    // why this fixture takes a tx parameter instead of opening its own.
    fn inline_fmt_write(&self, tx: &rusqlite::Transaction<'_, rusqlite::Connection>) -> rusqlite::Result<usize> {
        tx.execute(&format!("UPDATE t SET a = ?1 WHERE id = ?2"), params![1, 2])
    }

    // The read half of the same, which is what a census that graded only inline
    // WRITES would leave unresolved.
    fn inline_fmt_read(&self) -> rusqlite::Result<i64> {
        self.ns.conn().query_row(&format!("SELECT COUNT(*) FROM t WHERE a = ?1"), params![1], |r| r.get(0))
    }

    // The refusal, and the reason this widening is not a heuristic: a fragment
    // whose head carries no verb is NOT guessed at. format!("AND sku IN ({})")
    // grades unknown and stays unresolved - the direction that fails closed. A
    // census that inferred a verb from the interpolations would grade rows it
    // cannot read, which is how a gate earns a green it never measured.
    fn fmt_fragment_stays_unresolved(&self) -> rusqlite::Result<usize> {
        let frag = format!("AND sku IN ({})");
        self.ns.conn().execute(&frag, params![1])
    }
    fn fmt_let_write_continuation(&self, tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<usize> {
        let sql = format!(
            "UPDATE t SET a = ?1 WHERE id = ?2" \

            " AND b = ?3" \

            " AND c = ?4"
        );
        tx.execute(&sql, params![1, 2, 3, 4])
    }

    fn fmt_let_read_continuation(&self) -> rusqlite::Result<i64> {
        let sql = format!(
            "SELECT COUNT(*) FROM t WHERE a = ?1" \

            " AND b = ?2"
        );
        self.ns.conn().query_row(&sql, params![1, 2], |row| row.get(0))
    }
}

fn read_only(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("SELECT COUNT(*) FROM t", [])
}

fn chained(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM t")?;
    let out = stmt.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(out)
}

fn prepare_chain(conn: &Connection) -> rusqlite::Result<usize> {
    conn.prepare("INSERT INTO t (a) VALUES (?1)")?.execute([1])
}

fn tx_param_write(tx: &Transaction) -> rusqlite::Result<usize> {
    tx.execute("INSERT INTO t (a) VALUES (?1)", [1])
}

fn conn_param_write(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("INSERT INTO t (a) VALUES (?1)", [1])
}

fn conn_param_fq_write(conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
    conn.execute("INSERT INTO t (a) VALUES (?1)", [1])
}

fn tx_param_fq_write(tx: &rusqlite::Transaction) -> rusqlite::Result<usize> {
    tx.execute("INSERT INTO t (a) VALUES (?1)", [1])
}

    fn new_unchecked_tx_write(&self) -> rusqlite::Result<usize> {
        let mut tx = rusqlite::Transaction::new_unchecked(
            self.ns.conn(),
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let attempts: i32 = tx
            .query_row("SELECT attempts FROM t", [], |r| r.get(0))
            .optional()?
            .unwrap_or(0);
        let rows = tx.execute("UPDATE t SET attempts = ?1", [attempts + 1])?;
        tx.commit()?;
        Ok(rows)
    }

    // The shape the round-51 triage counts: TWO writes in one function with
    // no transaction anywhere, so neither statement is atomic with the other.
    // This is the fixture of IMG-WORKER-RACE-01, shrunk to size.
    fn multi_write_no_tx(&self) -> rusqlite::Result<usize> {
        self.ns.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        self.ns.conn().execute("UPDATE t SET a = ?1 WHERE b = ?2", [1, 2])
    }

    // The other side of the shape rule, and the direction that grades it: ONE
    // transaction-covered write plus ONE autocommit write in the same fn. The
    // count is of doors, not of statements, so this fn is single - counting
    // statements would flag it and miss the point entirely.
    fn door_before_tx_write(&self) -> rusqlite::Result<usize> {
        let rows = self.ns.conn().execute("INSERT INTO t2 (a) VALUES (?1)", [1])?;
        let tx = rusqlite::Transaction::new_unchecked(
            self.ns.conn(),
            rusqlite::TransactionBehavior::Immediate,
        )?;
        tx.execute("UPDATE t SET a = ?1", [1])?;
        tx.commit()?;
        Ok(rows)
    }

    // The other SQL-text spelling, and the round-51 half of the same defect:
    // recompute_popularity_batch in popularity.rs opens its transaction as SQL
    // text through execute_batch (BEGIN IMMEDIATE), so a reader that
    // only understands SAVEPOINT graded the UPDATE inside it as autocommit.
    // A COMMIT and a ROLLBACK must NOT count as opening one - a mutant that
    // matches them raises own-tx without covering anything.
    fn sql_text_begin_write(&self) -> rusqlite::Result<usize> {
        self.ns.conn().execute_batch("BEGIN IMMEDIATE")?;
        let out: rusqlite::Result<usize> = (|| -> rusqlite::Result<usize> {
            self.ns.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])
        })();
        if out.is_ok() {
            self.ns.conn().execute_batch("COMMIT")?;
        } else {
            self.ns.conn().execute_batch("ROLLBACK")?;
        }
        out
    }
    // The transaction the census could not see: a SQL-text savepoint opened
    // through execute_batch, two writes inside it, a RELEASE after it. This is
    // TOOLING-WTXWINDOW-01 second half - the by-hand repair downgrade.rs
    // already makes for its marker refresh, shrunk to size.
    fn sql_text_savepoint_write(&self) -> rusqlite::Result<usize> {
        self.ns
            .conn()
            .execute_batch("SAVEPOINT round_52_tx")?;
        let out: rusqlite::Result<usize> = (|| -> rusqlite::Result<usize> {
            self.ns.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])?;
            self.ns.conn().execute("UPDATE t SET a = ?1", [1])
        })();
        if out.is_ok() {
            self.ns.conn().execute_batch("RELEASE round_52_tx")?;
        } else {
            self.ns.conn().execute_batch("ROLLBACK TO round_52_tx")?;
        }
        out
    }

    // The third SQL-text savepoint spelling, and the round-52 blind-direction
    // repair: a savepoint NAME may be a quoted identifier or a string literal in
    // the SQLite grammar, so SAVEPOINT "round_52_q" is the same statement as
    // SAVEPOINT round_52_q. No measured door wears those clothes - the round-52
    // census found no unmatched opening spelling anywhere in the graded
    // population - so this pins the direction for the next use. Without it a
    // quoted-name savepoint grades every statement inside it as an autocommit
    // DOOR: the undercount direction of TOOLING-WTXBEGIN-01, where the ledger
    // paid a hand-audit for protection the code already had. The RELEASE and the
    // ROLLBACK TO carry the same quoted name and must NOT match - neither
    // carries the opening word, and a mutant that matches them raises own-tx
    // without covering anything.
    fn sql_text_savepoint_quoted_write(&self) -> rusqlite::Result<usize> {
        self.ns
            .conn()
            .execute_batch("SAVEPOINT \"round_52_q\"")?;
        let out: rusqlite::Result<usize> = (|| -> rusqlite::Result<usize> {
            self.ns.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])?;
            self.ns.conn().execute("UPDATE t SET a = ?1", [1])
        })();
        if out.is_ok() {
            self.ns
                .conn()
                .execute_batch("RELEASE \"round_52_q\"")?;
        } else {
            self.ns
                .conn()
                .execute_batch("ROLLBACK TO \"round_52_q\"")?;
        }
        out
    }

    // The round-55 shape: a callee that RECEIVES a transaction handle and
    // writes through it. The receiver is spelled tx, so the receiver rule
    // fires, the write grades tx-handle - protected - and the grade stops
    // there. Nothing asked who opened the handle, which is the caller job,
    // so this fn is the fixture every tx-handle direction measures. The
    // parameter is spelled the way the tree spells it (&Transaction holding
    // a &Connection) so the caller census sees a real callee, not a
    // synthetic one - provision_device_inner in provisioning.rs wears
    // exactly these clothes and holds ten writes through it.
    fn tx_handle_write(
        &self,
        tx: &rusqlite::Transaction<'_, &rusqlite::Connection>,
    ) -> rusqlite::Result<usize> {
        let rows = tx.execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        tx.execute("UPDATE t SET a = ?1 WHERE b = ?2", [1, 2])?;
        Ok(rows)
    }

    // The single-write half: ONE statement through a received handle grades
    // the same bucket and must NOT be traced by the caller census, because
    // the traced set counts writes per fn. Without this the floor could be
    // met by a one-write helper that no caller owes anything to, which is
    // the undercount direction - a traced population that looks complete
    // while the real multi-write helpers stay unnamed.
    fn tx_handle_write_single(
        &self,
        tx: &rusqlite::Transaction<'_, &rusqlite::Connection>,
    ) -> rusqlite::Result<usize> {
        tx.execute("INSERT INTO t (a) VALUES (?1)", [1])
    }

    // The round-56 shape, and the one the ledger.rs write wears: the SQL literal
    // sits in a `let` binding above the call, the statement is prepared FROM that
    // binding, and the write runs through the STATEMENT HANDLE with a bind array
    // as the first argument. Two corrections in one fn, and both halves must be
    // true: the prepare resolves its SQL from the let binding, so the write is
    // graded at all; and the execute is not a second SQL site, so the same write
    // is neither counted twice nor filed unresolved.
    fn let_sql_bind_write(tx: &rusqlite::Transaction<'_, rusqlite::Connection>) -> rusqlite::Result<usize> {
        let insert_sql = "INSERT INTO t (a) VALUES (?1)";
        let mut insert_stmt = tx.prepare_cached(insert_sql)?;
        let rows = insert_stmt.execute(params![1])?;
        Ok(rows)
    }

    // The same handle shape with the SQL literal inline, which is what
    // movements.rs already does: the execute adds no site, no unresolved row and
    // no door. If it did, one reused statement would be graded once per loop it
    // appears in.
    fn stmt_handle_bind_write(tx: &rusqlite::Transaction<'_, rusqlite::Connection>) -> rusqlite::Result<usize> {
        let mut insert_stmt = tx.prepare_cached("INSERT INTO t (a) VALUES (?1)")?;
        let rows = insert_stmt.execute(params![1])?;
        Ok(rows)
    }

// The over-reach direction. The bind array is only the SECOND argument here, so
// the bind rule must not fire: this is the ordinary
// conn.execute("INSERT ...", params![..]) spelling, and a mutant that skips any
// call mentioning params loses this door. The receiver is a local handle, not a
// &Connection parameter, so there is nothing to protect the write.
fn bind_arg_with_literal_sql() -> rusqlite::Result<usize> {
    let conn = rusqlite::Connection::open_in_memory()?;
    conn.execute("INSERT INTO t (a) VALUES (?1)", params![1])
}

// The precedence direction. An unresolvable bind spelling is skipped only when
// nothing in scope resolves it; here a `let params = "INSERT ..."` resolves, so
// the call is graded by its real SQL and stays a door. This is what stops the
// bind list from swallowing a write whose SQL is spelled with a name the list
// happens to share.
fn const_named_params() -> rusqlite::Result<usize> {
    let params = "INSERT INTO t (a) VALUES (?1)";
    let conn = rusqlite::Connection::open_in_memory()?;
    conn.execute(params, [1])
}

// The read half: a query_map through a statement handle is not a SQL site either,
// so it cannot be an unresolved row. The fixture already had `chained` with an
// empty array for this shape; the bind spelling is the one the tree writes.
fn read_through_handle(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut sel = conn.prepare("SELECT id FROM t WHERE a = ?1")?;
    sel.query_map(params![1], |row| row.get(0))
        .collect::<rusqlite::Result<Vec<_>>>()
}

trait DeclaredOnly {
    fn declared_read(&self, conn: &Connection) -> rusqlite::Result<i64>;
}

impl DeclaredOnly for Store<'_> {
    fn declared_read(&self, conn: &Connection) -> rusqlite::Result<i64> {
        conn.query_row("SELECT 1", [], |row| row.get(0))
    }

    fn sibling_in_tx(&self) -> rusqlite::Result<usize> {
        let tx = self.ns.conn().unchecked_transaction()?;
        let n = tx.execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        tx.commit()?;
        Ok(n)
    }

    fn declared_door(&self) -> rusqlite::Result<usize> {
        self.ns.conn().execute("DELETE FROM t WHERE a = ?1", [1])
    }
}

}
"""


def self_test() -> int:
    import tempfile

    cases: list[str] = []
    ran: list[str] = []

    def want(name: str, got, expect) -> None:
        ran.append(name)
        if got != expect:
            cases.append(f"{name}: expected {expect!r}, got {got!r}")

    def run(source: str, tmp: Path, label: str, baseline_doors: dict[str, Any] | None = None):
        mod = tmp / "modules"
        db = tmp / "crates/kasirmu-core/src/db"
        mod.mkdir(parents=True, exist_ok=True)
        db.mkdir(parents=True, exist_ok=True)
        (mod / "repository.rs").write_text(source, encoding="utf-8")
        (db / "one.rs").write_text("fn placeholder(conn: &rusqlite::Connection) {}", encoding="utf-8")
        (tmp / "scripts").mkdir(exist_ok=True)
        bpath = tmp / "scripts" / "baseline.json"
        bpath.write_text(
            json.dumps({"doors": baseline_doors or {}}), encoding="utf-8"
        )
        rc = main(
            [
                "--root",
                str(tmp),
                "--from-disk",
                str(tmp),
                "--baseline-file",
                str(bpath),
            ]
        )
        return rc

    def census_of(source: str, tmp: Path, label: str) -> dict[str, Any]:
        """Run the census and capture the whole JSON payload."""
        import io as _io
        from contextlib import redirect_stdout

        mod = tmp / "modules"
        db = tmp / "crates/kasirmu-core/src/db"
        mod.mkdir(parents=True, exist_ok=True)
        db.mkdir(parents=True, exist_ok=True)
        (mod / "repository.rs").write_text(source, encoding="utf-8")
        (db / "one.rs").write_text("fn placeholder(conn: &rusqlite::Connection) {}", encoding="utf-8")
        (tmp / "scripts").mkdir(exist_ok=True)
        bpath = tmp / "scripts" / "baseline.json"
        bpath.write_text(json.dumps({"doors": {}}), encoding="utf-8")
        buf = _io.StringIO()
        with redirect_stdout(buf):
            main(
                [
                    "--json",
                    "--root",
                    str(tmp),
                    "--from-disk",
                    str(tmp),
                    "--baseline-file",
                    str(bpath),
                ]
            )
        payload = json.loads(buf.getvalue())
        want(f"{label}: json names the population", "population" in payload, True)
        return payload

    # A call of a NAME is not a call of a DEFINITION, and the chain walk holds
    # names only. Measured over HEAD on 2026-12-13, the callee
    # ensure_schema_migrations_table has ONE definition and TWO call sites,
    # both in migrations.rs - but their caller is `fn run`, and `run` is
    # defined EIGHT times, so the walk followed the call sites of all eight
    # and reported 34 terminals reaching rate-limit middleware, auth
    # middleware and bench harnesses that never open this connection. Same
    # shape for write_target: its caller `fn record` is defined six times and
    # `self.record(` in a CRDT version vector ended the chain in fn observe.
    # A name carried twice is a name the walk cannot resolve.
    want(
        "a call in another file of a name carried twice is not attributable",
        frame_attributable(
            {"file": "a/other.rs"}, "schema", {"schema": {"a/one.rs", "a/two.rs"}}
        ),
        False,
    )
    want(
        "a call in the defining file is attributable, however many carry it",
        frame_attributable(
            {"file": "a/one.rs"}, "schema", {"schema": {"a/one.rs", "a/two.rs"}}
        ),
        True,
    )
    want(
        "an unqualified call of a uniquely carried name is attributable",
        frame_attributable(
            {"file": "a/other.rs"}, "schema", {"schema": {"a/one.rs"}}
        ),
        True,
    )
    want(
        "with no def set the walk stays attached to every site",
        frame_attributable({"file": "a/other.rs"}, "schema", None),
        True,
    )
    # The second half of def-keying: once a hop has been attributed to a caller,
    # that caller's definition is known by FILE, so the next hop is checked
    # against that definition rather than against every fn sharing the name.
    # Without it, `self.record(` in a file that also defines a free `fn record`
    # continues a chain that belongs to another file's `record`: measured over
    # HEAD 2026-12-14, that produced SIX phantom no-tx terminals (fn matches in
    # crates/qris-core/src/notification.rs, fn observe in the CRDT version
    # vector, three benches and a CLI run) for the write_target chain alone.
    want(
        "a uniquely carried name is attributable from any file, allow set or not",
        frame_attributable(
            {"file": "a/other.rs"}, "schema", {"schema": {"a/one.rs"}},
            frozenset({"a/one.rs"}),
        ),
        True,
    )
    want(
        "with an allow set, a site in the attributed file is attributable",
        frame_attributable(
            {"file": "a/one.rs"}, "schema", {"schema": {"a/one.rs", "a/two.rs"}},
            frozenset({"a/one.rs"}),
        ),
        True,
    )
    want(
        "a site carrying the name but outside the attributed def is not",
        frame_attributable(
            {"file": "a/two.rs"}, "schema", {"schema": {"a/one.rs", "a/two.rs"}},
            frozenset({"a/one.rs"}),
        ),
        False,
    )
    want(
        "a site in the attributed file of a name defined elsewhere is not",
        frame_attributable(
            {"file": "a/one.rs"}, "schema", {"schema": {"a/two.rs", "a/three.rs"}},
            frozenset({"a/one.rs"}),
        ),
        False,
    )
    # --- a derived note is a REPORTER, not a judge (round 70) -----------------
    # 82 of the 114 baseline rows carried the same 163-character placeholder
    # ("no transaction evidence is visible to the census - the caller or a
    # struct-owned connection sits outside it"). That sentence is true of a
    # correct caller-held helper and of a real gap alike, so it discharges
    # nothing and the gate could not tell the two apart. derive_door_note builds
    # the note out of facts this census already measured, so each direction below
    # pins the SHAPE the evidence selects - never the prose.
    want(
        "the round-50 boilerplate is recognised as a placeholder",
        (
            is_placeholder_note(
                "accepted debt by the round-50 re-baseline (2026-12-12); no transaction "
                "evidence is visible to the census - the caller or a struct-owned "
                "connection sits outside it."
            ),
            is_placeholder_note(
                "PG single INSERT INTO settings. One statement, one implicit transaction."
            ),
        ),
        (True, False),
    )
    door_single = {"fn": "fn write_thing", "shape": "single", "writes_in_fn": "1"}
    door_multi = {"fn": "fn write_thing", "shape": "multi", "writes_in_fn": "2"}
    own_tx_site = {"file": "apps/x.rs", "line": "10", "fn": "fn caller", "kind": "own-tx"}
    param_site = {"file": "apps/y.rs", "line": "20", "fn": "fn wrapper", "kind": "param"}
    no_tx_site = {"file": "apps/z.rs", "line": "30", "fn": "fn ungated", "kind": "no-tx"}
    want(
        "a caller-held door says so, and names the call sites",
        (
            derive_door_note(door_multi, [own_tx_site, param_site], "2026-12-14").startswith(
                "caller-held"
            ),
            "apps/x.rs:10 (own-tx)" in derive_door_note(
                door_multi, [own_tx_site, param_site], "2026-12-14"
            ),
        ),
        (True, True),
    )
    want(
        "an ungated caller is never described as caller-held",
        derive_door_note(door_single, [no_tx_site], "2026-12-14").startswith(
            "single-statement"
        ),
        True,
    )
    want(
        "a fn with no production caller is described as unwired, not as safe",
        derive_door_note(door_single, [], "2026-12-14").startswith("no production call site"),
        True,
    )
    want(
        "a self site alone does not earn a caller-held note",
        derive_door_note(
            door_multi,
            [{"file": "a.rs", "line": "1", "fn": "fn write_thing", "kind": "self"}],
            "2026-12-14",
        ).startswith("caller-held"),
        True,
    )
    want(
        "a path-qualified call inside a same-named wrapper is not a self-call",
        [
            s["kind"]
            for s in caller_sites(
                "apps/desktop-tauri/src/commands/settings.rs",
                """
pub async fn get_hardware_settings(state: State<'_, AppState>) -> Result<(), ()> {
    kasirmu_bridge::settings::get_hardware_settings(&ctx, &base_dir)
}
""",
                "get_hardware_settings",
            )
        ],
        ["no-tx"],
    )
    want(
        "a Self:: call inside the fn is still a self-call",
        [
            s["kind"]
            for s in caller_sites(
                "a.rs",
                """
impl Store {
    fn create_user_in_tx(&self) -> rusqlite::Result<()> {
        Self::create_user_in_tx(self)?;
        Ok(())
    }
}
""",
                "create_user_in_tx",
            )
        ],
        ["self"],
    )
    # The kill direction: a mutant that ignores the call sites and always claims
    # caller-held must be red. This is the one assertion that would pass under
    # the placeholder it replaced, so it is the direction that matters.
    want(
        "with no-tx evidence present the note cannot claim the transaction is held",
        "one frame up" in derive_door_note(door_single, [no_tx_site], "2026-12-14"),
        False,
    )
    with tempfile.TemporaryDirectory() as td:
        tmp = Path(td)
        payload = census_of(WRITE_TX_SOURCE, tmp, "census")
        doors = payload["doors"]
        names = sorted(d["fn"] for d in doors)
        want(
            "the accessor-chain write is a door - the SET-WRITE-TX-01 shape",
            "fn accessor_write" in names,
            True,
        )
        want(
            "the write inside its own transaction is not",
            "fn own_tx_write" in names,
            False,
        )
        want(
            "a transaction that opens AFTER the write leaves the door open",
            "fn tx_after_write" in names,
            True,
        )
        want(
            "a const SQL write is graded by its const",
            "fn const_write" in names,
            True,
        )
        want(
            "a const SQL write inside its own transaction is not a door",
            "fn const_write_in_tx" in names,
            False,
        )
        want(
            "a read is not a write and never a door",
            "fn read_only" in names,
            False,
        )
        want(
            "a statement reused through a prepared statement is not graded twice",
            "fn prepare_chain" in names,
            False,
        )
        want(
            "a &Transaction parameter is a door that belongs to the caller's tx",
            "fn tx_param_write" in names,
            False,
        )
        want(
            "a multi-line SQL literal is graded",
            "fn multiline_write" in names,
            True,
        )
        want(
            "a lifetime and prose naming INSERT do not open a door",
            "fn lifetime_and_prose" in names,
            False,
        )
        want(
            "a &Connection parameter is named conn-param and never graded",
            "fn conn_param_write" in names,
            False,
        )
        # The round-50 defect both directions: a fully-qualified parameter is the
        # spelling this repo writes, and a regex that matches only the bare
        # "&Connection" turns every helper into a phantom door. These two names
        # are the census of products.rs / kds.rs / tables.rs, shrunk to size.
        want(
            "a fully-qualified &rusqlite::Connection parameter is conn-param",
            "fn conn_param_fq_write" in names,
            False,
        )
        want(
            "a fully-qualified &rusqlite::Transaction parameter is never a door",
            "fn tx_param_fq_write" in names,
            False,
        )

        want(
            "Transaction::new_unchecked opens a door-closing transaction",
            "fn new_unchecked_tx_write" in names,
            False,
        )
        # The door verdict alone cannot grade this direction: the fixture writes through
        # the transaction handle, so with the constructor unrecognized it moves to
        # tx-handle, which is also not a door. The bucket is what the round-50
        # widening changes, so the bucket is what is asserted - see KP2 in the record.
        want(
            "Transaction::new_unchecked counts as own-tx, not tx-handle",
            payload["population"]["modules"]["own-tx"],
            11,
        )
        # 8 since round 59, was 7 since round 56, 5 before it and 2 before round
        # 55: each widening added received-handle fixtures and none to any other
        # bucket. Round 56 added two (let_sql_bind_write and
        # stmt_handle_bind_write each prepare_cached through a received handle,
        # which is a tx-handle WRITE), round 55 added three (two in
        # tx_handle_write, one in tx_handle_write_single), and round 59 added one
        # (inline_fmt_write, the inline format! through a received handle). The
        # number is a pin because it is a SUM: a mutant that grades a received
        # handle as a DOOR moves them out of this bucket, and one that stops
        # grading a prepared write moves them out of writes entirely - both fail
        # this direction.
        want(
            "Transaction::new_unchecked leaves the tx-handle bucket where it was",
            payload["population"]["modules"]["tx-handle"],
            9,
        )
        # One fn yields a door PER STATEMENT it leaves uncovered, so the count
        # exceeds the distinct names by one - the shape is per door and the door
        # is per statement, which is what the direction above grades. Round 59
        # added fmt_let_write, a single-write door, so both numbers rose by one.
        want(
            "twelve doors in the fixture, eleven distinct functions",
            (len(names), len(set(names))),
            (12, 11),
        )
        want(
            "the distinct door names",
            sorted(set(names)),
            [
                "fn accessor_prepare_chain",
                "fn accessor_write",
                "fn bind_arg_with_literal_sql",
                "fn const_named_params",
                "fn const_write",
                "fn declared_door",
                "fn door_before_tx_write",
                "fn fmt_let_write",
                "fn multi_write_no_tx",
                "fn multiline_write",
                "fn tx_after_write",
            ],
        )
        want(
            "a prepare chain is graded ONCE, at the prepare",
            [d for d in doors if d["fn"] == "fn accessor_prepare_chain"].__len__(),
            1,
        )
        want(
            "a commented-out write is masked, never graded",
            "fn commented_out_write" in names,
            False,
        )
        # A prepare chain whose execute is graded a second time cannot be seen
        # in the door list - the execute carries params, not SQL, so it lands
        # UNRESOLVED. The count is therefore the half that proves the skip, and
        # it is a SUM with a swap inside it: round 59 refused the chained
        # fixture empty-array query_map (-1 unresolved) while adding the
        # fmt_fragment fn (+1, a head with no verb), so the total stays 10. A
        # mutant that removes the bind skip takes it to 11; one that resolves
        # the fragment takes it to 9.
        want(
            "a prepare chain is not double-graded, so it adds no unresolved site",
            payload["population"]["modules"]["unresolved"],
            10,
        )
        # The round-56 half of the same refusal, and the reason this round was
        # one at all: a call whose FIRST argument is a rusqlite BIND array is not
        # an SQL argument, so it is not a site. The fixture carries three such
        # calls - the ledger let-sql shape (let_sql_bind_write), the
        # stmt-handle shape and the read-through-handle query_map
        # (read_through_handle) - and the pair below is what a mutant that counts
        # them again breaks in BOTH columns: 49 -> 52 sites and 10 -> 13
        # unresolved at HEAD of the fixture, with the six round-59 fns already
        # inside the number. The sites half is the load-bearing one, because the
        # skip sits BEFORE sites += 1 next to PREPARE_TAIL: a census that
        # skipped only inside the unresolved branch would still inflate the
        # population it names.
        want(
            "a bind-array call is not a SQL site, so it joins no bucket",
            (payload["population"]["modules"]["sites"],
             payload["population"]["modules"]["unresolved"]),
            (54, 10),
        )

        # --- round 60: a continuation joins two halves of one literal ------
        # STRING_RE had no arm for a backslash followed by a NEWLINE (no
        # DOTALL), so a literal written in the continuation spelling resolved
        # NOTHING for all five readers and the write it carried was filed
        # unresolved. The fixture carries both halves so a mutant cannot pass
        # by grading only the tree.
        want(
            "a head literal joined by a backslash continuation is graded, not unresolved",
            "fn fmt_let_write_continuation" in names,
            False,
        )
        want(
            "a continuation-joined head literal can carry a READ, resolved",
            "fn fmt_let_read_continuation" in names,
            False,
        )
        joined = fmt_let_map(
            'let sql = format!("UPDATE t SET a = ?1 '
            + chr(92)
            + chr(10)
            + 'WHERE id = ?2")'
        )
        want(
            "fmt_let_map joins the two halves of a continuation literal",
            joined["sql"],
            "UPDATE t SET a = ?1 WHERE id = ?2",
        )
        # --- round 60: a declaration adopted the impl block after it --------
        # fn_spans took the first brace after a header with no test that the
        # brace belonged to that header, so a trait method DECLARATION (no
        # body) adopted the next item that opens a brace, which can be an
        # ENTIRE IMPL BLOCK. The fixture pins all three halves: the write
        # inside the impl keeps its own name, the read is not a door under a
        # declaration, and a sibling fn transaction does not cover a write in
        # another fn.
        want(
            "a write inside an impl block is not graded under a trait declaration",
            "fn declared_door" in names,
            True,
        )
        want(
            "a read inside an impl block is not a door under a trait declaration",
            "fn declared_read" in names,
            False,
        )
        want(
            "a sibling fn transaction does not cover a write in another fn",
            "fn sibling_in_tx" in names,
            False,
        )        # The three halves of round 59, each pinned where it acts. The two writes
        # the sharpening exposed in the TREE - ledger.rs rebuild_stock_summary_for
        # and products_crud.rs - are named in the plan row; the fixture carries
        # the same shapes so a mutant cannot pass by grading only the tree.
        want(
            "a let-bound format! write is graded, and it is a door",
            "fn fmt_let_write" in names,
            True,
        )
        want(
            "an inline format! write is graded as a tx-handle write",
            "fn inline_fmt_write" in names,
            False,
        )
        want(
            "a let-bound format! READ is resolved rather than unreadable",
            "fn fmt_let_read" in names,
            False,
        )
        want(
            "a format! read whose head literal opens on the NEXT line is resolved",
            "fn fmt_let_read_multiline" in names,
            False,
        )
        want(
            "an inline format! read is resolved rather than unreadable",
            "fn inline_fmt_read" in names,
            False,
        )
        # The fail-closed half, and the one direction that would go RED if the
        # fragment were resolved by guesswork: a head with no verb joins the
        # unresolved population (pinned at 10 above) rather than being read as a
        # statement it does not name.
        want(
            "a head literal with no verb is never graded by guesswork",
            "fn fmt_fragment_stays_unresolved" in names,
            False,
        )
        # The reader halves, pinned at the reader rather than through the
        # population, so a mutant cannot restore the old behaviour and still pass
        # by moving a count somewhere else.
        want(
            "a format! head literal opening on the next line is still bound",
            fmt_let_map('let sql = format!(\n    "UPDATE t SET a = ?1 WHERE id = ?2"\n);'),
            {"sql": "UPDATE t SET a = ?1 WHERE id = ?2"},
        )
        want(
            "a let literal wins over a format! binding of the same name",
            fmt_let_map(
                'let sql = "SELECT 1"; let sql = format!("UPDATE t SET a = ?1");',
                {"sql": "SELECT 1"},
            ),
            {},
        )
        want(
            "a BIND_ARGS name is never read as a format! SQL head",
            fmt_let_map('let params = format!("INSERT INTO t (a) VALUES (?1)");'),
            {},
        )
        want(
            "an empty bind array as the first argument is not an SQL argument",
            first_arg_sql("stmt.query_map([], |row| row.get(0))", 15),
            ("bind", ""),
        )
        want(
            "an inline format! head with no verb is unknown, not a guess",
            first_arg_sql('conn.execute(&format!("AND sku IN ({})"), params![1])', 13),
            ("unknown", "AND sku IN ({})"),
        )
        # The round-52 defect second half. A transaction is not only spelled as a
        # method or a constructor: the marker refresh in downgrade.rs opens one as
        # SQL text through execute_batch, which the OWN_TX regex cannot see, so
        # every statement inside it graded as an autocommit door. A RELEASE and a
        # ROLLBACK TO of the same name must NOT count as opening one - both are
        # in the fixture, and a mutant that matches them raises own-tx to 9.
        want(
            "a savepoint opened as SQL text through execute_batch is a transaction",
            "fn sql_text_savepoint_write" in names,
            False,
        )
        # The round-52 third spelling: a savepoint NAME may be a quoted identifier
        # or a string literal. The fixture below opens one that way, so a reader that
        # accepts only the plain spelling reports the fn as a door. No measured site
        # uses it today, which is exactly why it belongs in the fixture.
        want(
            "a savepoint with a QUOTED name opened as SQL text is a transaction",
            "fn sql_text_savepoint_quoted_write" in names,
            False,
        )
        # The round-51 half of the same defect: BEGIN [IMMEDIATE] is a transaction
        # opened as SQL text, and the census must see it as one. The by-hand pair is
        # popularity.rs recompute_popularity_batch and stock_counts.rs
        # create_stock_count_with_next_number, both of which the old reader graded
        # autocommit. A COMMIT and a ROLLBACK must NOT count as opening one - both
        # are in the fixture, so a mutant that matches them raises own-tx without
        # covering anything.
        want(
            "a BEGIN IMMEDIATE opened as SQL text through execute_batch is a transaction",
            "fn sql_text_begin_write" in names,
            False,
        )

        # The round-51 addendum: a door holding one write is not a defect at all,
        # and the census must say so per door. A mutant that counts every door as
        # multi fails the first direction; one that never splits fails the second.
        want(
            "a two-write door carries its shape per door",
            sorted(d["writes_in_fn"] for d in doors if d["fn"] == "fn multi_write_no_tx"),
            ["2", "2"],
        )
        want(
            "the population splits single from multi",
            (payload["population"]["modules"]["single"], payload["population"]["modules"]["multi"]),
            (10, 2),
        )
        # The shape, per door, which is what a triage filters on: the fn whose
        # only uncovered write sits BEFORE a transaction is single, and the fn
        # with two uncovered writes is multi. The first is the direction that
        # grades the count as doors rather than statements.
        want(
            "a fn with one uncovered write and one covered write is single",
            sorted(d["shape"] for d in doors if d["fn"] == "fn door_before_tx_write"),
            ["single"],
        )
        want(
            "a fn with two uncovered writes is multi, per door",
            sorted(d["shape"] for d in doors if d["fn"] == "fn multi_write_no_tx"),
            ["multi", "multi"],
        )

        # The floor's two halves, graded purely: population_floor_violation names
        # the key that is too small, and should_enforce_floor decides WHEN it may
        # fire. Measured HEAD numbers, so a real census stays green.
        measured = {
            "modules": {"files": 55, "sites": 42, "writes": 12},
            "core-db": {"files": 97, "sites": 1261, "writes": 364},
        }
        want("a real census passes the floor", floor_violation(measured), "")
        want(
            "an empty census is refused by name",
            "modules files is 0" in floor_violation({"modules": {}, "core-db": {}}),
            True,
        )
        want("a real run enforces the floor", should_enforce_floor(False, False), True)
        want("a fixture census is exempt", should_enforce_floor(True, False), False)
        want("report-only is exempt", should_enforce_floor(False, True), False)

        # A door the baseline accepts is not a finding; withdrawing it is stale
        # and therefore red. Both directions, because one half alone would pass
        # with the other half deleted. The key list is the eleven keys the census
        # above reports, so it is re-derived whenever a fixture fn is added - a
        # missing row would make THIS direction red, which is the price of a
        # fixture that carries doors.
        rc = run(WRITE_TX_SOURCE, tmp, "accepted",
                 baseline_doors={k: {"note": "fixture door"}
                 for k in ("modules/repository.rs:27:.execute",
                           "modules/repository.rs:35:.prepare",
                           "modules/repository.rs:54:.execute",
                           "modules/repository.rs:61:.execute",
                           "modules/repository.rs:72:.execute",
                           "modules/repository.rs:97:.execute",
                           "modules/repository.rs:208:.execute",
                           "modules/repository.rs:209:.execute",
                           "modules/repository.rs:217:.execute",
                           "modules/repository.rs:359:.execute",
                           "modules/repository.rs:370:.execute",
                           "modules/repository.rs:399:.execute")})
        want("a baseline-accepted door exits 0", rc, 0)
        rc = run(WRITE_TX_SOURCE, tmp, "stale",
                 baseline_doors={"modules/repository.rs:27:.execute": {"note": "fixture door"},
                                 "modules/repository.rs:999:.execute": {"note": "gone"}})
        want("a withdrawn baseline entry is stale and red", rc, 1)

        # The empty population, in the mode where the floor bites. --from-disk is
        # the fixture mode and is exempt (see should_enforce_floor), so this rung
        # builds a REAL one-file repository and runs it over HEAD: a census that
        # grades nothing must be refused with exit 2, never reported clean.
        real = tmp / "real"
        (real / "modules").mkdir(parents=True, exist_ok=True)
        (real / "crates/kasirmu-core/src/db").mkdir(parents=True, exist_ok=True)
        (real / "scripts").mkdir(exist_ok=True)
        (real / "scripts" / "baseline.json").write_text(
            json.dumps({"doors": {}}), encoding="utf-8"
        )
        (real / "modules" / "repository.rs").write_text(WRITE_TX_SOURCE, encoding="utf-8")
        for cmd in (
            ["git", "init", "-q", str(real)],
            ["git", "-C", str(real), "add", "-A"],
            [
                "git",
                "-C",
                str(real),
                "-c",
                "user.email=fixture@example.com",
                "-c",
                "user.name=fixture",
                "commit",
                "-q",
                "-m",
                "fixture",
            ],
        ):
            subprocess.run(cmd, capture_output=True, check=False)
        rc = main(
            [
                "--root",
                str(real),
                "--baseline-file",
                str(real / "scripts" / "baseline.json"),
            ]
        )
        want("an empty population is refused rather than reported clean", rc, 2)

        # A missing baseline is exit 2, never a silent pass.
        rc = main(["--root", str(tmp), "--from-disk", str(tmp),
                   "--baseline-file", str(tmp / "scripts" / "absent.json")])
        want("a missing baseline is refused", rc, 2)

        # --- the caller census (round 53) -----------------------------------
        # The by-design claim the baseline verdict could not check: a multi-door
        # fn is called only by fns that hold a transaction, and the ONLY evidence
        # was a sentence in the JSON and a hand census of six call sites. The
        # callee below is staff.rs create_user_in_tx shrunk to size - two
        # uncovered writes - and every fixture door is seeded into the baseline
        # from a first pass, so the exit code under test is the CALLER verdict
        # and not a new-door verdict that would mask it.
        callee = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn conn(&self) -> &rusqlite::Connection {
        &self.conn
    }

    // Two uncovered writes in one function: the multi-door shape.
    fn create_user_in_tx(&self) -> rusqlite::Result<usize> {
        self.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        self.conn().execute("INSERT INTO t2 (b) VALUES (?2)", [2])?;
        Ok(2)
    }
}
"""
        single = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn conn(&self) -> &rusqlite::Connection { &self.conn }

    fn create_user_in_tx(&self) -> rusqlite::Result<usize> {
        self.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])
    }
}
"""
        own_tx_caller = """
fn update_staff_scoped(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    store.create_user_in_tx()?;
    tx.commit()?;
    Ok(())
}
"""
        param_caller = """
fn create_owner_in_tx(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    // create_user_in_tx is named in this prose and must not count
    store.create_user_in_tx()?;
    Ok(())
}
"""
        no_tx_caller = """
fn update_user() -> rusqlite::Result<()> {
    store.create_user_in_tx()?;
    Ok(())
}
"""
        self_caller = """
impl Store {
    fn create_user_in_tx(&self) -> rusqlite::Result<()> {
        store.create_user_in_tx()?;
        Ok(())
    }
}
"""
        caller_files = {
            "crates/kasirmu-bridge/src/staff.rs": own_tx_caller,
            "apps/mobile-tauri/src/commands/staff.rs": param_caller,
            "apps/desktop-tauri/src/commands/staff.rs": no_tx_caller,
            "crates/kasirmu-core/src/db/selfref.rs": self_caller,
        }

        # A PRAGMA is not a data write, and `truncate` is that pragma's mode
        # argument rather than the DDL keyword WRITE_WORDS matches. Graded as a
        # write it produced one of the 25 doors the rest widening surfaced -
        # crates/kasirmu-cli/src/commands/backup.rs:424 fn restore_database - and an
        # atomicity gap where rusqlite runs the statement on the connection, so
        # no transaction the caller could hold open changes what it does.
        want(
            "a PRAGMA is a graded site and never a write: truncate is a mode, not DDL",
            (
                classify("PRAGMA wal_checkpoint(TRUNCATE)"),
                classify("PRAGMA foreign_keys = ON"),
                classify("DELETE FROM settings WHERE id = ?1"),
            ),
            ("read", "read", "write"),
        )

        def callers_of(callee_src, files):
            """Run the caller census over its own fixture tree; return (payload, rc). A private tempdir keeps the caller files out of the census of WRITE_TX_SOURCE beside it, and the fixture doors are seeded into the baseline from a first pass so the verdict under test is the caller verdict."""
            import io as _io
            from contextlib import redirect_stdout, redirect_stderr

            with tempfile.TemporaryDirectory() as tc:
                ctmp = Path(tc)
                dbp = ctmp / "crates/kasirmu-core/src/db"
                dbp.mkdir(parents=True, exist_ok=True)
                (dbp / "one.rs").write_text(callee_src, encoding="utf-8")
                for rel, text in files.items():
                    p = ctmp / rel
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_text(text, encoding="utf-8")
                (ctmp / "scripts").mkdir(exist_ok=True)
                bpath = ctmp / "scripts" / "baseline.json"
                bpath.write_text(json.dumps({"doors": {}}), encoding="utf-8")
                base = ["--json", "--callers", "--root", str(ctmp), "--from-disk", str(ctmp), "--baseline-file", str(bpath)]
                buf = _io.StringIO()
                ebuf = _io.StringIO()
                with redirect_stdout(buf), redirect_stderr(ebuf):
                    _rc = main(base)
                if not buf.getvalue():
                    # The floor census exits before it prints: no multi-door fn,
                    # which is the refusal the direction below asserts. Return the
                    # empty payload so the caller of this helper sees rc 2 - and
                    # the refusal text, because exit code 2 is shared by the caller
                    # floor, the population floor and the no-call-site refusal, so a
                    # direction that grades only the code passes under a mutant that
                    # removed the refusal it was written for.
                    return {}, _rc, ebuf.getvalue()
                first = json.loads(buf.getvalue())
                seeded = {door_key(d): {"note": "fixture door"} for d in first["doors"]}
                bpath.write_text(json.dumps({"doors": seeded}), encoding="utf-8")
                buf2 = _io.StringIO()
                ebuf2 = _io.StringIO()
                with redirect_stdout(buf2), redirect_stderr(ebuf2):
                    rc = main(base)
                return (
                    (json.loads(buf2.getvalue()) if buf2.getvalue() else {}),
                    rc,
                    ebuf.getvalue() + ebuf2.getvalue(),
                )

        payload, rc, err = callers_of(callee, caller_files)
        report = payload["callers"]
        want(
            "the caller census grades the multi-door fn it found",
            report["multi_fns"],
            ["create_user_in_tx"],
        )
        want(
            "one call site per kind: own-tx, param, self, no-tx",
            report["counts"],
            {"own-tx": 1, "param": 1, "self": 1, "no-tx": 1},
        )
        want(
            "the no-tx call site is the one the verdict names",
            [(s["file"], s["fn"]) for s in report["unprotected"]],
            [("apps/desktop-tauri/src/commands/staff.rs", "fn update_user")],
        )
        want(
            "a caller naming the callee in a masked comment is not a call site",
            len([s for s in report["call_sites"]
                 if s["file"] == "apps/mobile-tauri/src/commands/staff.rs"]),
            1,
        )
        want(
            "a multi-door fn called without a transaction in its caller is red",
            rc,
            1,
        )
        # The other half of the verdict: with the unprotected caller withdrawn,
        # the SAME callee and the SAME protected call sites exit 0.
        protected = {k: v for k, v in caller_files.items()
                     if k != "apps/desktop-tauri/src/commands/staff.rs"}
        payload2, rc2, err2 = callers_of(callee, protected)
        want(
            "every caller holding a transaction is green",
            (payload2["callers"]["counts"]["no-tx"], rc2),
            (0, 0),
        )
        # The floor: a census that cannot see one multi-door fn describes no
        # tree, so its clean means nothing and it must be refused, exit 2 - and
        # by name, because the caller floor, the population floor and the
        # no-call-site refusal all exit 2.
        payload3, rc3, err3 = callers_of(single, caller_files)
        want(
            "a census that cannot see a multi-door fn is refused by name",
            (rc3, "caller census floor" in err3),
            (2, True),
        )
        # A callee NAME is a whole identifier, not a suffix of one. The needle is
        # `name + "("`, and code.find matches it inside a longer name too: at
        # HEAD the caller census named recovery.rs:124 fn build_schema and :170 fn
        # validate_candidate as two `schema` call sites with no transaction,
        # which are the CALL to `build_schema()` - the tail of that name IS the
        # needle. A refusal the tree does not have costs more than a missing one,
        # because the reader stops trusting the count and walks eight real sites
        # against forty-two. The fixture puts the callee's name at the tail of a
        # longer fn name and asserts the phantom is not reported.
        # The callee is named so that another fn's name ENDS with it, which
        # is the whole defect: the needle is `schema(` and the match lands
        # inside `load_schema(`. The fixture carries one genuine caller (own-tx)
        # and one long-named fn that calls something else entirely, so the only
        # difference a mutant makes is the phantom.
        schema_callee = """
struct Store { conn: rusqlite::Connection }
fn schema(conn: &Connection) {
    conn.execute("CREATE TABLE IF NOT EXISTS t (id INTEGER)", []).unwrap();
    conn.execute("INSERT INTO t VALUES (1)", []).unwrap();
}
"""
        suffix_caller = """
struct Store { conn: rusqlite::Connection }
fn read_config(conn: &Connection) {
    conn.query_row("SELECT 1", [], |r| r.get::<_, i64>(0)).unwrap();
}
fn load_schema() {
    read_config(&conn());
}
fn apply_schema() {
    let tx = conn().unchecked_transaction().unwrap();
    schema(&tx);
    tx.commit().unwrap();
}
"""
        payload_s, rc_s, err_s = callers_of(schema_callee, {"platform/rest/src/seed.rs": suffix_caller})
        want(
            "a fn whose name ends with the callee name is not a call site of it",
            (payload_s["callers"]["counts"]["no-tx"], rc_s),
            (0, 0),
        )
        want(
            "the long-named fn is not reported as a caller of the callee",
            sorted(s["fn"] for s in payload_s["callers"]["unprotected"]),
            [],
        )
        want(
            "the callee still has its production caller, so the fixture grades it",
            payload_s["callers"]["multi_fns"],
            ["schema"],
        )

        # --- the conn-param widening (round 54) -----------------------------
        # The bucket the door census cannot grade, holding the same multi-write
        # shape. Until this round it was invisible to the caller census: the
        # recorder produced no per-site row, so neither the census nor a hand
        # audit could name the fns inside it. The four fns measured in this
        # repository are loyalty.rs earn_points_with_conn (3 writes),
        # reverse_loyalty_on_refund (2), assignments.rs write_assignment_scope_on (5)
        # and audit.rs set_audit_rate_limit_for_test (2, a cfg(test) helper) - and
        # the round-54 hand census read every call site of all four to confirm
        # they are protected. Both halves of that widening are pinned here.
        conn_callee = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn conn(&self) -> &rusqlite::Connection { &self.conn }

    // Two uncovered writes behind a &Connection parameter: the conn-param shape.
    // loyalty.rs earn_points_with_conn shrunk to size - the round-54 census could
    // not name it, because the bucket it sits in was recorded as a count only.
    fn earn_points_with_conn(&self, conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
        self.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        self.conn().execute("INSERT INTO t2 (b) VALUES (?2)", [2])?;
        Ok(2)
    }
}
"""
        # One write, not two: a single conn-param write is its own SQLite
        # transaction and is not traced, exactly as a single door is not.
        conn_single = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn conn(&self) -> &rusqlite::Connection { &self.conn }

    fn earn_points_with_conn(&self, conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
        self.conn().execute("INSERT INTO t (a) VALUES (?1)", [1])
    }
}
"""
        CONN_NAME = "earn_points_with_conn"
        conn_callers = {
            "crates/kasirmu-bridge/src/loyalty.rs": own_tx_caller.replace("create_user_in_tx", CONN_NAME),
            "apps/mobile-tauri/src/commands/loyalty.rs": param_caller.replace("create_user_in_tx", CONN_NAME),
            "apps/desktop-tauri/src/commands/loyalty.rs": no_tx_caller.replace("create_user_in_tx", CONN_NAME),
            "crates/kasirmu-core/src/db/selfref.rs": self_caller.replace("create_user_in_tx", CONN_NAME),
        }

        # The pure halves first, because a fixture cannot reach them: the recorder
        # cross-check is only satisfiable by hand, and the fn-name extraction is
        # only visible on a row list.
        want(
            "a recorder that matches its aggregate is clean",
            conn_recorder_violation([{"fn": "fn a"}, {"fn": "fn b"}], 2),
            "",
        )
        want(
            "an absent aggregate is not a disagreement",
            conn_recorder_violation([], None),
            "",
        )
        want(
            "a recorder that stopped recording is refused by name",
            "disagree" in conn_recorder_violation([{"fn": "fn a"}], 30),
            True,
        )
        want(
            "a fn with two conn-param writes is traced as a multi fn",
            conn_multi_fns([{"fn": "fn a"}, {"fn": "fn a"}]),
            ["a"],
        )
        want(
            "a fn with one conn-param write is not traced, like a single door",
            conn_multi_fns([{"fn": "fn a"}, {"fn": "fn b"}, {"fn": "fn b"}]),
            ["b"],
            )

        payload4, rc4, err4 = callers_of(conn_callee, conn_callers)
        want(
            "the conn-param multi-write fn is the one the caller census names",
            payload4["callers"]["conn_fns"],
            [CONN_NAME],
        )
        want(
            "a conn-param callee is graded by the same caller rule as a door",
            payload4["callers"]["counts"],
            {"own-tx": 1, "param": 1, "self": 1, "no-tx": 1},
        )
        want(
            "every conn site carries the shape it came from",
            sorted(s["shape"] for s in payload4["callers"]["call_sites"]),
            ["conn", "conn", "conn", "conn"],
        )
        want(
            "an unprotected conn-param caller is red",
            [(s["file"], s["fn"]) for s in payload4["callers"]["unprotected"]],
            [("apps/desktop-tauri/src/commands/loyalty.rs", "fn update_user")],
        )
        want(
            "the conn-param widening changes the verdict, not only the report",
            rc4,
            1,
        )
        # The other half: the same callee, the protected callers only, green.
        protected_conn = {k: v for k, v in conn_callers.items()
                          if k != "apps/desktop-tauri/src/commands/loyalty.rs"}
        payload5, rc5, err5 = callers_of(conn_callee, protected_conn)
        want(
            "every conn-param caller holding a transaction is green",
            (payload5["callers"]["counts"]["no-tx"], rc5),
            (0, 0),
        )
        # The floor: a conn-param fn with ONE write is not traced, exactly as a
        # single door is not, and a census that can see nothing is refused.
        payload6, rc6, err6 = callers_of(conn_single, conn_callers)
        want(
            "a single-write conn-param fn leaves nothing to trace, so the caller floor refuses it",
            (rc6, "caller census floor" in err6),
            (2, True),
        )
        # The other half of the floor: a traced conn-param fn with NO call site
        # anywhere in the walked population is refused, not quietly graded as a
        # zero-site green. A fn nobody calls is a census that cannot speak for it.
        payload7, rc7, err7 = callers_of(conn_callee, {})
        want(
            "a traced conn-param fn with no call site is refused by name",
            (rc7, "conn-param multi-write fn" in err7),
            (2, True),
        )

        # --- the tx-handle widening (round 55) -----------------------------
        # The bucket the census CAN grade, which is exactly why it stayed blind:
        # a write whose receiver is spelled tx is protected, the grade says
        # protected, and nothing asks WHO OPENED the handle the callee received.
        # Ten fns in this repository hold two or more such writes - fiscal.rs
        # claim_statutory_number_for_sale (2), kds.rs create_kds_order_with_target_in_tx (2),
        # kds_orders.rs cancel_kds_orders_for_sale_in_tx (2),
        # products_stock_adjust/adjust.rs adjust_stock_at_location_with_reason (3) and
        # check_stock_threshold_and_alert_in_tx (2),
        # products_stock_query.rs adjust_stock_in_tx (2) and
        # create_product_if_absent_with_tx (3), provisioning.rs provision_device_inner (10,
        # taking tx: &Connection), tax/scopes.rs clear_tier_default (3),
        # modules/inventory/src/handlers.rs handle_line (4) - and until this round
        # no census could name one of them. Same widening as round 54, same two
        # halves: a recorder cross-check and a name extractor on the pure side,
        # and the same four caller kinds plus the two floor refusals.
        tx_callee = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn conn(&self) -> &rusqlite::Connection { &self.conn }

    // Two writes behind a RECEIVED transaction handle: the tx-handle shape, and
    // the one the census already grades protected. provision_device_inner in
    // provisioning.rs shrunk to size - ten writes through this same receiver.
    fn provision_device_inner(
        &self,
        tx: &rusqlite::Transaction<'_, &rusqlite::Connection>,
    ) -> rusqlite::Result<usize> {
        let rows = tx.execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        tx.execute("UPDATE t SET a = ?1 WHERE b = ?2", [1, 2])?;
        Ok(rows)
    }
}
"""
        # One write, not two: the bucket grades either way, so the direction that
        # separates them is the TRACED set, not the verdict about the statement.
        tx_single = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn conn(&self) -> &rusqlite::Connection { &self.conn }

    fn provision_device_inner(
        &self,
        tx: &rusqlite::Transaction<'_, &rusqlite::Connection>,
    ) -> rusqlite::Result<usize> {
        tx.execute("INSERT INTO t (a) VALUES (?1)", [1])
    }
}
"""
        TX_NAME = "provision_device_inner"
        tx_callers = {
            "crates/kasirmu-bridge/src/staff.rs": own_tx_caller.replace("create_user_in_tx", TX_NAME),
            "apps/mobile-tauri/src/commands/staff.rs": param_caller.replace("create_user_in_tx", TX_NAME),
            "apps/desktop-tauri/src/commands/staff.rs": no_tx_caller.replace("create_user_in_tx", TX_NAME),
            "crates/kasirmu-core/src/db/selfref.rs": self_caller.replace("create_user_in_tx", TX_NAME),
        }

        # The pure halves first, for the reason the conn ones were: a fixture
        # cannot reach a recorder disagreement, and the extraction is only
        # visible on a row list.
        want(
            "a recorder that matches its aggregate is clean",
            tx_recorder_violation([{"fn": "fn a"}, {"fn": "fn b"}], 2),
            "",
        )
        want(
            "an absent aggregate is not a disagreement",
            tx_recorder_violation([], None),
            "",
        )
        want(
            "a recorder that stopped recording is refused by name",
            "disagree" in tx_recorder_violation([{"fn": "fn a"}], 30),
            True,
        )
        want(
            "a fn with two tx-handle writes is traced as a multi fn",
            tx_multi_fns([{"fn": "fn a"}, {"fn": "fn a"}]),
            ["a"],
        )
        want(
            "a fn with one tx-handle write is not traced, like a single door",
            tx_multi_fns([{"fn": "fn a"}, {"fn": "fn b"}, {"fn": "fn b"}]),
            ["b"],
        )

        payload8, rc8, err8 = callers_of(tx_callee, tx_callers)
        want(
            "the tx-handle multi-write fn is the one the caller census names",
            payload8["callers"]["tx_fns"],
            [TX_NAME],
        )
        want(
            "a tx-handle callee is graded by the same caller rule as a door",
            payload8["callers"]["counts"],
            {"own-tx": 1, "param": 1, "self": 1, "no-tx": 1},
        )
        want(
            "every tx site carries the shape it came from",
            sorted(s["shape"] for s in payload8["callers"]["call_sites"]),
            ["tx", "tx", "tx", "tx"],
        )
        want(
            "an unprotected tx-handle caller is red",
            [(s["file"], s["fn"]) for s in payload8["callers"]["unprotected"]],
            [("apps/desktop-tauri/src/commands/staff.rs", "fn update_user")],
        )
        want(
            "the tx-handle widening changes the verdict, not only the report",
            rc8,
            1,
        )
        # The other half: the same callee, the protected callers only, green.
        protected_tx = {k: v for k, v in tx_callers.items()
                        if k != "apps/desktop-tauri/src/commands/staff.rs"}
        payload9, rc9, err9 = callers_of(tx_callee, protected_tx)
        want(
            "every tx-handle caller holding a transaction is green",
            (payload9["callers"]["counts"]["no-tx"], rc9),
            (0, 0),
        )
        # The floor: a received handle holding ONE write is not traced, exactly
        # as a single door is not, and a census that can see nothing is refused.
        payload10, rc10, err10 = callers_of(tx_single, tx_callers)
        want(
            "a single-write tx-handle fn leaves nothing to trace, so the caller floor refuses it",
            (rc10, "caller census floor" in err10),
            (2, True),
        )
        # The other half of the floor: a traced fn with no call site anywhere in
        # the walked population is refused, not quietly graded as a zero-site green.
        payload11, rc11, err11 = callers_of(tx_callee, {})
        want(
            "a traced tx-handle fn with no call site is refused by name",
            (rc11, "tx-handle multi-write fn" in err11),
            (2, True),
        )

        # --- the chain walk (round 56) -------------------------------------
        # The one-hop census grades a site `param` and stops. That grade is an
        # ASSUMPTION - the door belongs to the caller's caller, and round 53 had
        # to chase it by hand for provisioning.rs:1042. The walk below follows the
        # chain until a frame opens a transaction, dead-ends, or loops, and every
        # direction here is one the caller census alone cannot express: in each
        # of these fixtures the callee's own call site is `param`, so the census
        # is green and the verdict under test belongs to the chain walk only.
        def chains_of(callee_src, files, chain_roots=None):
            """Run the CHAIN walk over its own fixture tree; return (payload, rc, stderr).

            Same seeding discipline as callers_of: a first pass reads the fixture
            doors so the verdict is the chain verdict, and the chain_roots the
            caller passes are written into that baseline so a direction can name
            the dead ends it is willing to accept.
            """
            import io as _io
            from contextlib import redirect_stdout, redirect_stderr

            with tempfile.TemporaryDirectory() as tc:
                ctmp = Path(tc)
                dbp = ctmp / "crates/kasirmu-core/src/db"
                dbp.mkdir(parents=True, exist_ok=True)
                (dbp / "one.rs").write_text(callee_src, encoding="utf-8")
                for rel, text in files.items():
                    p = ctmp / rel
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_text(text, encoding="utf-8")
                (ctmp / "scripts").mkdir(exist_ok=True)
                bpath = ctmp / "scripts" / "baseline.json"
                bpath.write_text(json.dumps({"doors": {}}), encoding="utf-8")
                base = [
                    "--json",
                    "--chains",
                    "--root",
                    str(ctmp),
                    "--from-disk",
                    str(ctmp),
                    "--baseline-file",
                    str(bpath),
                ]
                buf = _io.StringIO()
                ebuf = _io.StringIO()
                with redirect_stdout(buf), redirect_stderr(ebuf):
                    _rc = main(base)
                if not buf.getvalue():
                    return {}, _rc, ebuf.getvalue()
                first = json.loads(buf.getvalue())
                out = {
                    "doors": {door_key(d): {"note": "fixture door"} for d in first["doors"]},
                    "chain_roots": [
                        {"fn": row[0], "frame": row[1]} for row in (chain_roots or [])
                    ],
                }
                bpath.write_text(json.dumps(out), encoding="utf-8")
                buf2 = _io.StringIO()
                ebuf2 = _io.StringIO()
                with redirect_stdout(buf2), redirect_stderr(ebuf2):
                    rc = main(base)
                return (
                    (json.loads(buf2.getvalue()) if buf2.getvalue() else {}),
                    rc,
                    ebuf.getvalue() + ebuf2.getvalue(),
                )

        # A callee whose writes are conn-param, called by a frame that takes the
        # same connection, called by a frame that OPENS the transaction: the two-hop
        # shape the one-hop census can only assume. Every fn sits in its own file,
        # so the chain has to cross a file boundary to reach the door.
        chain_callee = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn create_user_in_tx(&self, conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
        conn.execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        conn.execute("INSERT INTO t2 (b) VALUES (?2)", [2])?;
        Ok(2)
    }
}
"""
        CHAIN_NAME = "create_user_in_tx"
        chain_middle = """
fn create_owner_in_tx(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    // create_user_in_tx is named in this prose and must not count
    create_user_in_tx(conn)?;
    Ok(())
}
"""
        chain_door = """
fn update_staff_scoped(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    create_owner_in_tx(&tx)?;
    tx.commit()?;
    Ok(())
}
"""
        chain_bare = """
fn update_user() -> rusqlite::Result<()> {
    create_owner_in_tx(db)?;
    Ok(())
}
"""
        chain_files = {
            "apps/mobile-tauri/src/commands/staff.rs": chain_middle,
            "crates/kasirmu-bridge/src/staff.rs": chain_door,
        }

        payload12, rc12, err12 = chains_of(chain_callee, chain_files)
        want(
            "--chains implies the caller census, not a mode beside it",
            ("callers" in payload12, "chains" in payload12),
            (True, True),
        )
        want(
            "a two-hop param chain is followed to the frame that opens the transaction",
            [
                (t["terminal"], t["fn"], t["frame"], t["file"])
                for t in payload12["chains"]["terminals"]
            ],
            [
                (
                    "tx",
                    CHAIN_NAME,
                    "update_staff_scoped",
                    "crates/kasirmu-bridge/src/staff.rs",
                )
            ],
        )
        want(
            "a chain that reaches a transaction is green",
            (payload12["chains"]["counts"], rc12),
            ({"tx": 1, "no-tx": 0, "root": 0, "cycle": 0, "depth": 0, "ambiguous": 0}, 0),
        )
        # The other half, and the direction that belongs to the walk alone: the
        # SAME callee and the SAME middle frame, with the frame that opened the
        # transaction replaced by one that opens none. The caller census cannot
        # see this at all - the callee's own call site is still `param`.
        payload13, rc13, err13 = chains_of(
            chain_callee,
            {
                "apps/mobile-tauri/src/commands/staff.rs": chain_middle,
                "crates/kasirmu-bridge/src/staff.rs": chain_bare,
            },
        )
        want(
            "a param chain that dead-ends in a caller opening no transaction is red",
            (payload13["chains"]["counts"]["no-tx"], rc13),
            (1, 1),
        )
        want(
            "the no-tx refusal names the fn whose chain it walked",
            (
                CHAIN_NAME in err13,
                "no transaction" in err13,
                "update_user" in err13,
            ),
            (True, True, True),
        )
        # A dead end: the middle frame has no caller anywhere. A root is safe
        # only when the baseline NAMES it, so the same tree is red with an empty
        # chain_roots and green with the row written down.
        payload14, rc14, err14 = chains_of(
            chain_callee, {"apps/mobile-tauri/src/commands/staff.rs": chain_middle}
        )
        want(
            "a chain that dead-ends is red until the baseline names the dead end",
            (payload14["chains"]["counts"]["root"], rc14),
            (1, 1),
        )
        want(
            "the root refusal names the frame the chain reached",
            (
                "dead-end" in err14,
                CHAIN_NAME in err14,
                "create_owner_in_tx" in err14,
            ),
            (True, True, True),
        )
        payload15, rc15, err15 = chains_of(
            chain_callee,
            {"apps/mobile-tauri/src/commands/staff.rs": chain_middle},
            [(CHAIN_NAME, "create_owner_in_tx")],
        )
        want(
            "a dead end the baseline names is accepted, and reported",
            (payload15["chains"]["counts"]["root"], rc15),
            (1, 0),
        )
        # A dead end a reader can act on. A root that names no file and no
        # line sends the reader to grep a name, so the terminal carries the
        # DEFINITION of the caller that has no caller of its own - the frame
        # the chain stopped at, not the callee the walk started from.
        want(
            "a root names the file and the line of the caller with no caller",
            (
                payload15["chains"]["roots"][0]["fn"],
                payload15["chains"]["roots"][0]["frame"],
                payload15["chains"]["roots"][0]["file"],
                payload15["chains"]["roots"][0]["line"],
            ),
            (
                CHAIN_NAME,
                "create_owner_in_tx",
                "apps/mobile-tauri/src/commands/staff.rs",
                "2",  # the fixture opens with a newline, so the fn is line 2
            ),
        )
        # A dead end the baseline names is accepted, and reported - never
        # silently dropped, because a chain that stops being a dead end tomorrow
        # is a fact a reader wants to see.
        #
        # The other two shapes a chain can end in, and why neither is a verdict.
        #
        # A mutually recursive pair of param frames. The walk records the loop and
        # STOPS, because a cycle on its own says nothing about a door: the door is
        # a property of the frame that opens one, and a loop only proves the two
        # frames call each other. Measured in this repository at round 56, the pair
        # is products_stock_query.rs create_product_if_absent_in_tx and
        # create_product_if_absent_with_tx, and the same shape appears in the sync
        # appliers. Making it a verdict would redden a tree that holds no gap, so
        # it stays informational - which is what the direction below pins.
        cycle_callee = """
struct Store { conn: rusqlite::Connection }

impl Store {
    fn create_user_in_tx(&self, conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
        conn.execute("INSERT INTO t (a) VALUES (?1)", [1])?;
        conn.execute("INSERT INTO t2 (b) VALUES (?2)", [2])?;
        create_owner_in_tx(conn)?;
        Ok(2)
    }
}
"""
        payload16, rc16, err16 = chains_of(
            cycle_callee,
            {"apps/mobile-tauri/src/commands/staff.rs": chain_middle},
        )
        want(
            "a mutually recursive pair of param frames terminates in a cycle, not in the walker",
            (payload16["chains"]["counts"], rc16),
            ({"tx": 0, "no-tx": 0, "root": 0, "cycle": 1, "depth": 0, "ambiguous": 0}, 0),
        )

        # The blind direction the first walk left, now closed. A callee with TWO
        # callers - one opening a transaction, one taking a handle whose own caller
        # opens none - was reported as the protected frame alone: the walk stopped
        # at the first door it found and treated the other branch as not its
        # business, which is exactly the assumption this mode exists to test. Both
        # branches are walked now, one terminal per call site, so the unprotected
        # path is the refusal instead of the silence.
        chain_own = """
fn update_staff_scoped(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    create_user_in_tx(&tx)?;
    tx.commit()?;
    Ok(())
}
"""
        short_files = {
            "apps/mobile-tauri/src/commands/staff.rs": chain_middle,
            "crates/kasirmu-bridge/src/staff.rs": chain_bare,
            "apps/desktop-tauri/src/commands/staff.rs": chain_own,
        }
        payload17, rc17, err17 = chains_of(chain_callee, short_files)
        want(
            "a callee with one protected caller is still walked on its other branch",
            sorted(
                (t["terminal"], t["frame"]) for t in payload17["chains"]["terminals"]
            ),
            [("no-tx", "update_user"), ("tx", "update_staff_scoped")],
        )
        want(
            "the unprotected branch is the refusal, and it names the fn and the frame",
            (
                payload17["chains"]["counts"]["no-tx"],
                rc17,
                CHAIN_NAME in err17,
                "no transaction" in err17,
                "update_user" in err17,
            ),
            (1, 1, True, True, True),
        )
        # The same repair in the direction that stays GREEN, because a widening
        # that only ever produces refusals is a widening nobody believes. Both
        # branches reach a door here: the direct caller opens one, and the param
        # branch is followed up to the frame that opens one for the middle frame.
        chain_door_two = """
fn update_owner_scoped(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    create_owner_in_tx(&tx)?;
    tx.commit()?;
    Ok(())
}
"""
        payload18, rc18, err18 = chains_of(
            chain_callee,
            {
                "apps/mobile-tauri/src/commands/staff.rs": chain_middle,
                "apps/desktop-tauri/src/commands/staff.rs": chain_own,
                "platform/sync/src/queue.rs": chain_door_two,
            },
        )
        want(
            "every branch reaching a transaction is one tx terminal per branch, and green",
            (
                sorted(
                    (t["terminal"], t["frame"])
                    for t in payload18["chains"]["terminals"]
                ),
                rc18,
            ),
            ([("tx", "update_owner_scoped"), ("tx", "update_staff_scoped")], 0),
        )

        # --- the third family (round 66) ------------------------------------
        # POPULATIONS walked two directories until round 66, so the 660 files
        # outside modules/ and core db/ were graded by nothing at all. The
        # "rest" family closes that with a pathspec-exclusion-by-root spec, and
        # the fixture above has to prove THREE things the real census gets free:
        # that the family is walked from a fixture, that the exclusion prefixes
        # drop the two positive families instead of double-grading them, and
        # that is_production filters a test-support name that sits INSIDE the
        # rest root (platform/core/src/settings/tests.rs and its six siblings
        # were graded as production callers at HEAD). Without a fixture file in
        # the rest root the whole family runs through an empty population, which
        # is exactly how the hole survived round 48.
        rest_probe = """
fn update_rate_scoped(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    create_user_in_tx(&tx)?;
    tx.commit()?;
    Ok(())
}
"""
        rest_probe = """
fn update_rate_scoped(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    create_user_in_tx(&tx)?;
    tx.commit()?;
    Ok(())
}
"""
        payload19, rc19, err19 = chains_of(
            chain_callee,
            {
                "crates/kasirmu-api/src/routes/rest_probe.rs": rest_probe,
                "crates/kasirmu-api/src/routes/testing.rs": rest_probe,
            },
        )
        want(
            "the rest family is walked from a fixture, and a test-support name inside it is not",
            (
                payload19["population"]["rest"]["files"],
                payload19["population"]["modules"]["files"],
                payload19["population"]["core-db"]["files"],
            ),
            # The chain fixture ships no modules/ file, so that family is empty
            # here - and is still named, which is the point: three families are
            # reported from one disk walk instead of two.
            (1, 0, 1),
        )
        want(
            "a rest-family frame is a frame the chain walk can reach",
            [(t["terminal"], t["file"]) for t in payload19["chains"]["terminals"]],
            [("tx", "crates/kasirmu-api/src/routes/rest_probe.rs")],
        )
        want(
            "a chain that reaches a rest-family transaction is green",
            (payload19["chains"]["counts"], rc19),
            ({"tx": 1, "no-tx": 0, "root": 0, "cycle": 0, "depth": 0, "ambiguous": 0}, 0),
        )

        # The IPC flag is MEASURED off the handler list, so a fixture that
        # registers the callee must mark its root terminal. Without this
        # direction the flag is only ever exercised against the real tree, where
        # the verdict happens not to change - a mutant that never sets it stays
        # green (measured: 'never flag any root' survived the first four
        # directions).
        ipc_root_callee = """
fn make_api_key() {
    let _ = db.execute("INSERT INTO t (a) VALUES (?1)", [1]);
    let _ = db.execute("INSERT INTO t2 (b) VALUES (?2)", [2]);
    let _ = db.execute("INSERT INTO t3 (c) VALUES (?3)", [3]);
}
"""
        ipc_root_list = ("            commands::updater::make_api_key,\n")
        payload23, rc23, _err23 = chains_of(
            ipc_root_callee,
            {
                "apps/mobile-tauri/src/app_builder.rs": (
                    "        .invoke_handler(tauri::generate_handler![\n"
                    + ipc_root_list
                    + "        ])\n"
                ),
            },
        )
        want(
            "a root registered as an IPC command is flagged as one",
            [t.get("ipc", "") for t in payload23["chains"]["roots"]],
            ["1"],
        )
        # The inverse, and the one that keeps the flag honest: the SAME callee in
        # a tree with no handler list registering it must come back unflagged,
        # or every root would read as IPC surface.
        payload24, _rc24, _err24 = chains_of(
            ipc_root_callee,
            {
                "apps/mobile-tauri/src/app_builder.rs": (
                    "        .invoke_handler(tauri::generate_handler![\n"
                    + "            commands::updater::something_else,\n"
                    + "        ])\n"
                ),
            },
        )
        want(
            "a root the handler list does not register stays unflagged",
            [t.get("ipc", "") for t in payload24["chains"]["roots"]],
            [""],
        )

        # --- a #[test] frame is not a caller (round 66) ----------------------
        # The rest widening first measured 42 unprotected call sites and the
        # production answer was always 8: 34 of them were #[test] fns in two
        # production-NAMED files (platform/core/src/database/identity_sync.rs and
        # starter_catalog.rs), which is_production keeps because the name is
        # production. A test that seeds an in-memory db opens no transaction
        # because it does not need one, so the count was noise that buried the
        # eight real ones. The fixture puts a #[test] fn and a #[tokio::test]
        # beside a production caller and asserts neither is graded.
        testfn_callee = schema_callee
        testfn_caller = """
struct Store { conn: rusqlite::Connection }
#[test]
fn seeds_an_in_memory_db() {
    schema(&conn());
}
#[tokio::test]
async fn seeds_with_a_runtime() {
    schema(&conn());
}
fn apply_it(db: &rusqlite::Connection) {
    let tx = db.unchecked_transaction().unwrap();
    schema(&tx);
    tx.commit().unwrap();
}
#[test] fn inline_attr_seeds() { schema(&conn()); }
"""
        payload20, rc20, err20 = callers_of(
            testfn_callee,
            {"platform/rest/src/seed.rs": testfn_caller},
        )
        want(
            "a #[test] or #[tokio::test] frame is not a caller of the callee",
            (
                payload20["callers"]["counts"]["no-tx"],
                sorted(s["fn"] for s in payload20["callers"]["unprotected"]),
                payload20["callers"]["counts"]["own-tx"],
            ),
            (0, [], 1),
        )
        want(
            "an attribute on the same line as the fn header is seen too",
            payload20["callers"]["counts"]["no-tx"],
            0,
        )
        want(
            "the production caller beside them is still graded, so the census is not empty",
            payload20["callers"]["multi_fns"],
            ["schema"],
        )

        # --- a fn inside #[cfg(test)] mod is not a caller either (round 69) --
        # The fn-level attribute walk stops at the first non-attribute line, and
        # 'mod tests {' is not an attribute, so every fn nested inside a
        # '#[cfg(test)] mod tests { ... }' was graded as production code however
        # test-only its parent. Measured 2026-12-14: of 546 '#[cfg(test)]' lines
        # in the tree, 535 attach to a '#[path = "..._tests.rs"]' module (already
        # excluded with its file) and 5 attach to a plain 'mod tests {'.
        # platform/core/src/database/identity_sync.rs is the one that still reached
        # the chain walk: ':144' declares the mod and 'fn schema' (:150) and
        # 'fn seed_global_user' (:176) were reported as roots reaching no
        # transaction, which is what a test helper does by design.
        mod_callee = schema_callee
        mod_caller = """
struct Store { conn: rusqlite::Connection }
#[cfg(test)]
mod tests {
    use super::*;

    // Two writes behind no transaction: graded as a production door before this
    // case existed, because the attribute belongs to the mod and not to this fn.
    fn seed_an_in_memory_db() {
        schema(&conn());
    }

    // A NESTED module: the enclosing test walk must not stop at the nearest
    // brace pair, because that one is a plain block inside the same test mod.
    mod inner {
        fn also_seeds() {
            schema(&conn());
        }
    }
}
#[cfg(test)]
#[path = "seed_tests.rs"]
mod seed_tests;

fn apply_it(db: &rusqlite::Connection) {
    let tx = db.unchecked_transaction().unwrap();
    schema(&tx);
    tx.commit().unwrap();
}
"""
        payload21, rc21, err21 = callers_of(
            mod_callee,
            {"platform/rest/src/seed.rs": mod_caller},
        )
        want(
            "a fn inside #[cfg(test)] mod is not a caller, nested module included",
            (
                payload21["callers"]["counts"]["no-tx"],
                sorted(s["fn"] for s in payload21["callers"]["unprotected"]),
                payload21["callers"]["counts"]["own-tx"],
            ),
            (0, [], 1),
        )
        want(
            "the production caller beside a test mod is still graded",
            payload21["callers"]["multi_fns"],
            ["schema"],
        )
        # The other direction: a MOD-LESS file with the same bodies must still be
        # graded, or the walk would be dropping production code by proximity.
        prod_caller = mod_caller.replace("#[cfg(test)]\nmod tests {", "mod tests {")
        payload22, rc22, _err22 = callers_of(
            mod_callee,
            {"platform/rest/src/seed.rs": prod_caller},
        )
        want(
            "without the #[cfg(test)] attribute the same fns are graded again",
            payload22["callers"]["counts"]["no-tx"] >= 1,
            True,
        )

        # census_exit_code: the door verdict fails the run in EITHER mode, and a
        # report-only run suppresses only the verdict flags. Written because the
        # shape this replaces (`if not judging: return 0` above the print block)
        # made --report-only emit a count with no list, and nothing pinned it.
        want(
            "a clean census exits 0",
            census_exit_code(door_problems=False, verdict_problems=False, report_only=False),
            0,
        )
        want(
            "a new door fails the run",
            census_exit_code(door_problems=True, verdict_problems=False, report_only=False),
            1,
        )
        want(
            "a verdict flag alone fails a judging run",
            census_exit_code(door_problems=False, verdict_problems=True, report_only=False),
            1,
        )
        want(
            "a verdict flag alone passes a report-only run",
            census_exit_code(door_problems=False, verdict_problems=True, report_only=True),
            0,
        )
        want(
            "report-only never excuses a new door",
            census_exit_code(door_problems=True, verdict_problems=False, report_only=True),
            1,
        )
        want(
            "report-only never excuses both at once",
            census_exit_code(door_problems=True, verdict_problems=True, report_only=True),
            1,
        )

        # --- an IPC command is a root by construction (round 70) -----------
        # A #[tauri::command] has NO Rust caller: the WebView invokes it over
        # IPC. The walk reported
        #   prepare_and_launch_update reaches prepare_and_launch_update
        #   (apps/mobile-tauri/src/commands/updater.rs:1320) with no transaction
        #   anywhere on the chain
        # which reads as self-recursion. The fix is a WORDING fix plus a
        # measured flag, and these directions pin both halves: the flag exists
        # where a handler list registers the name, and it does not exist merely
        # because a module path appears in the list.
        def ipc_fixture(list_body: str):
            """Run ipc_command_names over a fixture shell crate; return the set."""
            with tempfile.TemporaryDirectory() as tc:
                froot = Path(tc)
                shell = froot / 'apps' / 'desktop-tauri' / 'src'
                shell.mkdir(parents=True)
                (shell / 'app_builder.rs').write_text("        .invoke_handler(tauri::generate_handler![" + list_body + "])\n", encoding='utf-8')
                return ipc_command_names(froot, froot, Reader(froot, froot))

        want(
            'a registered IPC command is named by its entry tail',
            ipc_fixture('commands::updater::prepare_and_launch_update, commands::audit::list_audit_log_scoped,') >= {'prepare_and_launch_update', 'list_audit_log_scoped'},
            True,
        )
        want(
            'a module path in the handler list is not itself a command name',
            sorted(ipc_fixture('commands::updater::prepare_and_launch_update,') & {'commands', 'updater'}),
            [],
        )
        want(
            'an empty handler list registers nothing',
            sorted(ipc_fixture('')),
            [],
        )
        # The inverse: the flag must come from the LIST, not from the file the
        # command is defined in. A crate with no generate_handler! anywhere must
        # report no command names, or every root in a fixture tree would be
        # excused as IPC surface.
        with tempfile.TemporaryDirectory() as tc:
            bare = Path(tc)
            (bare / 'apps' / 'desktop-tauri' / 'src').mkdir(parents=True)
            (bare / 'apps' / 'desktop-tauri' / 'src' / 'commands.rs').write_text('pub fn nothing() {}\n', encoding='utf-8')
            want(
                'without a generate_handler! list nothing is an IPC command',
                sorted(ipc_command_names(bare, bare, Reader(bare, bare))),
                [],
            )

        # chain_stale: a baselined root the walk no longer reaches is REPORTED,
        # never refused. chain_violation's docstring always claimed this and
        # nothing implemented it - the set difference was never computed, so a
        # row outlived the shape it described. Measured 2026-12-14: the cfg(test)
        # exclusion dropped audit.rs:383/:392 out of the population and the
        # baseline kept naming the root.
        want(
            'a baselined root the walk still reaches is not stale',
            chain_stale(
                {'roots': [{'fn': 'a', 'frame': 'b'}]},
                {'chain_roots': [{'fn': 'a', 'frame': 'b'}]},
            ),
            [],
        )
        want(
            'a baselined root the walk no longer reaches is named stale',
            [r['frame'] for r in chain_stale(
                {'roots': [{'fn': 'a', 'frame': 'b'}]},
                {'chain_roots': [{'fn': 'a', 'frame': 'b'}, {'fn': 'gone', 'frame': 'vanished'}]},
            )],
            ['vanished'],
        )
        want(
            'a baseline with no chain_roots rows has nothing stale',
            chain_stale({'roots': [{'fn': 'a', 'frame': 'b'}]}, {}),
            [],
        )

    if cases:
        print("check-write-transactions self-test FAILED:")
        for c in cases:
            print("  " + c)
        return 1
    print(f"check-write-transactions self-test: OK - {len(ran)} direction(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
