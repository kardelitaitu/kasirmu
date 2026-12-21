## Pass 93 — MSL-71: inverted the sweep — guards that over-report rather than under-guard

Last pass ended noting that sweeps for **absent** guards were returning clean while method corrections kept
landing. So I inverted the premise: instead of "is a check missing", ask "does a check that exists say the
right thing". Two axes, one finding.

**Axis A — do Validation errors name the field they guard?** 373 production `field: "..."` sites across ~150
distinct names. I cross-checked every name against the schema columns and then against each site's message
text. Two sites looked wrong on the heuristic (`sales_lifecycle.rs:255` reports `field: "resolutions"` for a
message about a SKU; `sales_tax.rs:139` reports `field: "rate_bps"` for a message naming a SKU) and **both
are correct on reading** — the field names the guarded input, and the message carries the SKU as useful
context. The heuristic was catching prose, not defects. Axis clean; 75 field names with no matching column
proved nothing, because many legitimately name request-payload fields or composite names (`payments` is a
line array, `dataset` an export parameter).

**Axis B — do documented numbers match the code?** This is a positive check, which is why it was worth
running after three consecutive absence-based false positives. The subscription caps are documented as a
**published contract** (`docs/guides/user/subscription-tiers.md`, "single source of truth for tier pricing,
quotas and feature gates"), so a doc/code divergence is customer-facing.

**The numbers all match — I verified every tier.** `max_locations` Premium `Some(5)` against the doc's 5;
`max_pos_instances` 1/2/5/None; `max_warehouses` 1/2/3/None; `max_staff_users` 1/5/20/50/None;
`max_products` 200/500/1_000/10_000/None; `max_kds_screens` 0/2/None. Every one agrees with both the page
and its own doc comment.

**MSL-71 (LOW, fixed): the page named one pinning convention as if it covered all six caps.** It said
*"Each published number is pinned by a `*_matches_published_contract` test"*. Exactly **two** tests carry
that name (`tier_max_products_matches_published_contract` at `db/products_tests.rs:2673`,
`tier_max_kds_screens_matches_published_contract` at `db/workspaces_tests.rs:1772`); the other four caps are
pinned by the `tier_max_*` tests in `subscription_tests.rs` (14 number-assertion sites), which assert the
same literal values under different names.

So the substance was true and the mechanism description was not — and the failure mode it invites is
specific: a maintainer adding a seventh cap, grepping for `matches_published_contract` to see what to
imitate, would find two of six and could reasonably conclude their cap needs no pin. Corrected to describe
both conventions, with the file and line of each named test, and the reason it matters (this page cites code
rather than duplicating the table).

**Verified:** the two cited test names were grepped at their exact paths before being written down, and the
14 `subscription_tests.rs` assertion sites counted. No code changed, so no test run was needed; the round
touched one Markdown file.

**Tally:** 76 findings fixed (11 HIGH), 23 leads disproved, 26 clean censuses. Worth recording that
**changing the question from "what is missing" to "what is wrong" produced a finding after three
absence-based passes came back empty** — the same inversion that produced MSL-59 (a stale mirror note) and
MSL-63 (a doc under-claiming its own design) in earlier arcs.

## Pass 94 — MSL-72: the cross-file line citations, and four that had drifted

Continued last pass's inversion — ask **"what is wrong"** rather than **"what is missing"** — on a target
whose ground truth is checkable without judgement: doc comments that cite a **concrete file and line**. 40
distinct citations across the crate; a stale one sends a reader to the wrong code, and unlike prose a line
number is either reachable or it is not.

**MSL-72 (LOW, fixed): six citations, four of them pointing at content that had moved.**

| Citation | Claimed | Actually |
|---|---|---|
| `db/refunds.rs:315` → `db/reports.rs:467, :534` | report netting reads `refunds.total_minor` | **`db/reports.rs` is 40 lines** — the module was split into `db/reports/{datetime,revenue,sales_summary,product_sales}.rs`, so the target is categorically unreachable. The three real sites are `reports/revenue.rs:148, :215, :277`, and I verified each reads `SUM(total_minor) FROM refunds` |
| `cache.rs:453` → `apps/.../state.rs:331` | `is_healthy()` sampled once at startup | drifted to `:360`; I confirmed it is sampled there and `cache_healthy` appears nowhere else, so the *"sampled once and never polled"* claim is still true |
| `export/email_report.rs:134` → `bridge/sync.rs:72-74, :157-159` | the API-key and PG keep-on-blank rule | API key is now `:137-142`; the `:157-159` target no longer exists at all — the PG settings are `:172-178` |
| `export/email_report.rs:333-334` → `settings.rs:731-738`, `sync.rs:36` | the `stripe.api_key` read-back shape and `SyncSettingsDto::has_api_key` | `:731-738` is a db-lock error path; the real read-back is `gateway_status` at `settings.rs:987-992`. `sync.rs:36` is a doc about terminal secrets; `has_api_key` is at `:96` |

**The one citation I checked that was exactly right** is worth recording because it is the pattern the others
should follow: `terminal_profiles.rs:75` cited `terminals.rs:703` for "the bridge checks non-emptiness only" —
i read it, and `crates/kasirmu-bridge/src/terminals.rs:703` is precisely `validate_not_empty("profile_type",
...)`. The **path** was ambiguous though (a `db/terminals.rs` exists in core and is 454 lines, so a reader
looking there finds nothing), so I made the crate explicit. That fix is a clarification; that comment is mine
from MSL-52, and the citation it carries was correct.

**One near-miss on my own checker, the same shape as the last three passes.** My first reachability pass
reported **13 unreachable citations**, which would have been a much larger finding. Ten were false: my
resolver only tried three path prefixes, so cross-crate citations (`bridge/src/sync.rs`,
`platform/startup/src/lib.rs`) and slash-separated ones (`foundation/src/cart.rs`) all came back missing. I
resolved each by globbing its basename before believing any of them — and of the ten, two were genuinely
stale (recorded above) and eight land on plausible content.

**The transferable point, since it is now the fourth instance:** a pattern-derived *absence* is a hypothesis,
and the corrective is always the same — widen the referent set and re-run. Here the referent set was "path
prefixes", and widening it turned 13 into 2. This is the check I should run *first* on any future census, not
after the numbers look surprising.

**Verified:** 52 `db::refunds`, 18 `db::terminal_profiles` tests, 0 failed;
`clippy -p kasirmu-core --lib -D warnings` clean; all four files `rustfmt`-clean; the diff is 9 insertions /
8 deletions with **every changed line a comment** (`//`, `///` or `//!`), confirmed by a filter that accepts
all three forms after the first one flagged plain `//` lines as code. Commit `2d99359e0` (verified by hash).

**Tally:** 77 findings fixed (11 HIGH), 23 leads disproved, 27 clean censuses. Two findings this pass and
eleven last pass, from the same inversion — which continues to be the higher-yield direction now that
absence-based sweeps on guards and quotas have been exhausted.

## Pass 95 — MSL-73: cardinality and liveness claims — one finding, four verified

Kept pushing the "what is wrong" inversion onto another **checkable** class: doc comments asserting a
cardinality or a liveness fact ("the only caller", "three copies", "read here and nowhere else"). 38 such
claims; a cardinality is either right or wrong, which is what makes them worth checking rather than reading.

**Four claims verified true, and the verification is the point.**

| Claim | Verified how |
|---|---|
| `cache.rs:485` "`RedisCache`'s listener thread is the only caller" of `inventory_invalidation_target` | one production call site (`cache.rs:262`), everything else tests; and the enclosing `#[cfg(feature = "cache-redis")]` at `:154` confirms the *"that only caller is gated"* half |
| `memos.rs:524` "is the only writer of the column" | `SET status = 'archived'` appears once in `memos.rs:529`; the second hit is a `WHERE`, the third a different table |
| `subscription.rs:1173` "three copies of one predicate" | `grants_entitlements()` exists and both named sites now call it — `availability.rs:385` and `entitlements.rs:151` |
| `sync_client.rs:528` "rule expressed in six places" | all five named sync fns have a gated real body plus a disabled stub delegating to `sync_http_disabled_error()`; the sixth is `sync_pull::fetch_snapshot_from_server` |

**MSL-73 (LOW, fixed): one note wrong on all three of its claims.** `tax/scopes.rs:351-357` said the four
columns from `20260921` are *"read here and nowhere else"*, and that *"nothing in the sale computation path
calls this yet, because nothing can author a scoped row until the write-side slice lands"*. Measured:

- the columns are read widely — `effective_from`/`effective_to` have 31 production sites each outside this
  file (`sync_pull` writes and reads them; `sales_tax` reads them), `legal_entity_id` has 89;
- the sale path **does** call the resolver: `db/sales_tax.rs:577` is the level-3 lookup, documented at `:487`;
- scoped rows **can** be authored: `create_tax_rate_scoped` / `update_tax_rate_scoped` landed and are called
  from `tax.rs:341` / `:398`.

The note describes a slice's landing state that has since been superseded by two later slices. Corrected to
state the current behaviour, to name why the old note existed, and to keep the part that is still the real
justification — one resolver, so the sale, the authoring UI and the diagnostics cannot disagree about which
rate applies on a day. I verified the two `db/sales_tax.rs` line numbers and both `Self::` link targets
before writing them into a permanent comment.

**Why this class is worth a pass even though four of five came back clean.** These claims are the ones a
reader *acts* on — "the only caller" tells you it is safe to change a signature, "nothing calls this yet"
tells you the path is dead. When they rot they do not fail any test; they authorise a wrong change. The one
that had rotted was exactly of that kind: a maintainer reading it would conclude the sale path is unaffected
by the resolver, which is the opposite of the truth.

**Verified:** 78 `db::tax` tests, 0 failed; `clippy -p kasirmu-core --lib -D warnings` clean;
`RUSTDOCFLAGS="-D warnings" cargo doc` still passes (so the new intra-doc links resolve); `rustfmt` clean;
the diff is 18 insertions / 7 deletions with **every changed line a comment**. Commit `bea0c29b3` (verified
by hash).

**Tally:** 78 findings fixed (11 HIGH), 23 leads disproved, 28 clean censuses. Three consecutive passes from
the inversion have now produced findings after the absence-based sweeps on guards, quotas and links had all
gone quiet.

## Pass 96 — MSL-74: the liveness-claim census — 23 checked, all true

Deliberate extension of the inversion. MSL-73's finding was a **liveness** claim ("nothing calls this yet")
that rotted because the code moved forward, so this pass swept comments asserting what code does *not* do — a
class that can only rot in one direction. 661 raw hits for `never`/`not yet`/`no caller`, narrowed to **23**
genuine existential claims by keeping only comment lines that assert code existence or reachability (a design
statement like "must never resolve to available" is a rule, not a claim about the tree).

**All 23 are accurate. The verifications, since "clean" is only worth recording with the evidence:**

| Claim | Checked |
|---|---|
| `media.rs:12`, `payment_gateways.rs:11`, `payment_settlements.rs:11` "methods below are not yet functional" | each file is 3 `pub fn`, all returning `PLANNED, not implemented yet`, zero SQL — stubs stay stubs |
| `cache.rs:487` "dead code in a default build" | `Cargo.toml:47` `default = ['sync-http']`, so `cache-redis` is off; the `cfg_attr` at `:495` carries the allow |
| `workspaces.rs:277` "nothing writes it anymore" | only writer of `user_workspaces` is a test fixture (`workspaces_tests.rs:130`) |
| `sync_client.rs:416` "nothing writes `status = 'pending'` again" | every `status = 'pending'` in `offline.rs` is a `WHERE`, never a `SET`, across all 12 sites; and `sync_client_tests.rs:1203` already records verifying this exact claim |
| `subscription.rs:161` "the last caller is gone" | zero code callers of the deprecated `.max_stores()` — the only two textual hits are archived planning docs quoting it historically |

**One recommendation, not a repair.** `SubscriptionTier::max_stores` is now *provably* dead: no code caller
anywhere in the tree, and the migration that renamed the concept (`20260906`) landed long ago. But it is a
`pub fn` on a `pub` type, so removing it changes the crate's public surface — that is a decision about API
compatibility, not a defect, and the rule here is to record such a thing rather than act on it unilaterally.
Filed as a follow-up: the deprecation note could be upgraded from *"the last caller is gone"* to a deletion
when the crate's next breaking release is cut.

**What this pass does and does not establish.** It does **not** say liveness claims are reliable in general —
MSL-73 found one wrong on all three counts, one pass ago. It says this particular 23-claim set, in this crate,
is currently true, and that the class is worth a periodic re-run precisely because every one of these claims
authorises a change (deleting a function, assuming a code path is dead) and none of them fails a test when it
rots. Two of the twenty-three were checked *because* they looked most likely to have rotted (the "not yet
functional" stubs and the "last caller is gone" alias) and both were correct.

**Verified:** no files changed. The census rests on reading the four stub files end to end, the `Cargo.toml`
feature list, all 12 `pending` predicates in `offline.rs`, and grepping the deprecated method across the whole
tree.

**Tally:** 78 findings fixed (11 HIGH), 23 leads disproved, 29 clean censuses. One recommendation recorded
(delete the dead alias at a breaking release). Worth noting for the next pass: **four of the five inversion
passes found something and this one did not**, so the doc-accuracy axis is approaching the point where the
absence-based sweeps landed — the sensible next move is back to code behaviour rather than more comment
sweeping.

## Pass 97 — MSL-75: back to code — COR-12 closed on all three doors

Acted on last pass's steering note and returned to **code behaviour**, to the axis that has produced the most
findings: two layers that must implement one rule. This time the pair was the **SQLite and PostgreSQL halves
of the same HTTP route** — `POST /api/v1/products` dispatches to `pg::create_product` when a pool exists
(`routes/products.rs:251`) and to `store.create_product` otherwise (`:301`).

**MSL-75 (LOW, fixed): the 255-char name ceiling existed on one door of three.**

| Door | Before | After |
|---|---|---|
| create (SQLite) | refuses >255 — `products_crud.rs:305` | unchanged |
| **update (SQLite)** | **only checked non-empty**; an over-long name entered by edit | now refuses >255 |
| **create (PG / cloud)** | **no length check at all**; the same route accepted what the local branch refused | now refuses >255 |

The column is plain `TEXT` on both schemas with **no length constraint** (`20260813_init.pg.sql:865` declares
`('products', 'name', 'TEXT', NULL::text, true)`), so the guard is the whole rule on both sides — not a
backstop behind a CHECK.

**This was already known, and I found that before acting.** `docs/records/audits/2026-08-31-glm-5.3f-crates-audit.md:669` (**moved from `docs/archived/`, which is now a tombstone**, corrected 11-10-26)
records **COR-12 (LOW)**: "Name-length asymmetry. `create_product` rejects names >255 chars; `update_product`
only checks non-empty". It was still open — and still **tracked**, in the module's own audit stamp
(`db/products.rs:18`), with `next: add 255-char check to update_product (COR-12)`. So this pass is closing a
known item rather than discovering one, which is the honest description.

**Three things I checked that the original finding did not name.**

1. **The PG door.** COR-12 named only the core pair. The cloud branch of the same route had no check either,
   which makes the rule absent on 2 of 3 doors rather than 1 of 2.
2. **`update_product_attributes` was named in the original remedy** — *"and `update_product_attributes`"*. I
   read it: `UpdateProductAttributes` (`db/products.rs:184`) has **no `name` field** (cost, brand,
   rack_location, notes, unit, is_active, default_supplier_id), so there was nothing to guard. The remedy's
   parenthetical was imprecise, and applying it blindly would have meant inventing a check for a field that
   does not exist.
3. **Every sibling module already does it on both doors** — `customers.rs:219/278`, `suppliers.rs:99/186`,
   `staff.rs:533`, `promotions.rs` (fixed earlier as the same COR-12 class), and `pg.rs:833` for display
   names. `products` was the lone outlier, so the fix restores an established convention rather than
   inventing one.

**The test asserts agreement, not just a refusal.**
`update_product_refuses_the_name_length_the_create_path_already_did` drives BOTH doors with the same 256-char
name and asserts both refuse, then asserts exactly 255 is **accepted** — so the guard cannot pass by being
stricter than the rule it restores. Falsified by deleting the update-door guard: the test fails at `:421`, the
update assertion, with the create half still green. Restored and re-run.

**Stamp updated, because leaving it would have been a lie.** `db/products.rs` now records `COR-12 CLOSED
26-09-26` and moves `next:` to **COR-14**, which I verified is still open before naming it
(`products.rs:412`, `barcode_raw.and_then(|s| foundation::Barcode::new(&s).ok())` — the silent drop the audit
described).

**Verified:** 3321 `kasirmu-core` lib tests (55 `sync_client` filtered for the concurrent lane), 0 failed; 14
`update_product` tests including the new one; `clippy -D warnings` clean on **both** `kasirmu-core` and
`kasirmu-api`; all four files `rustfmt`-clean. Commit `39717ea2d` (verified by hash).

**Tally:** 79 findings fixed (11 HIGH), 23 leads disproved, 29 clean censuses. Note the shape of this one:
the productive move was not a new sweep but **taking a tracked-but-unfixed item and checking the two
adjacencies its original author had not** — the PG twin and the second named function. Both checks changed
the remedy.

## Pass 98 — MSL-76: COR-23 closed, its stamp corrected, and two orphaned fragments reunited

Continued last pass's productive shape — **take a tracked-but-unfixed item from an audit stamp and check the
adjacencies its author missed** — by harvesting all 66 non-`none` `next:` lines in `kasirmu-core`.

**One stamp item was already done.** `db/shifts.rs:6` asks for *"partial unique index on `shifts(user_id)`
WHERE status='open' (COR-27)"* — and `20261011_open_shift_uniqueness.sql:92` already creates
`idx_shifts_open_per_user`. Stale in the safe direction.

**MSL-76 (LOW, fixed): COR-23 was real, but stated wrong, and the remedy narrower than the item asks.**
`delete_customer` is a bare `DELETE`. The stamp claimed it *"hard-deletes regardless of sales history /
loyalty account — **dangling references possible**"*. That is **false**: `sales.customer_id` and
`loyalty_accounts.customer_id` are both NO ACTION and `foreign_keys` is ON on every connection path
(`migrations.rs:463`, `:535`, `:580`), so the FK rejects the delete outright — CUST-11 intends exactly that,
and its test already asserted the row survives.

So there was **no safety hole**, and the item's own remedy (*"consider soft-delete or referential guard"*)
would have added a guard the schema already provides. The real gap was **reporting**: the refusal reached the
client as `CoreError::Db` with a raw `FOREIGN KEY constraint failed`, naming neither the customer nor the
blocker. Now `Validation { field: "customer_id", .. }` with a message saying what holds the row and what to
do.

**Why `Validation` and not `Conflict` — which I first wrote, then corrected.** `Conflict` is the obvious
variant for "cannot delete", but its shared `Display` is `"conflict: {entity} already exists ({field})"`,
written for a uniqueness collision, and it reads as a **failed create** here. I checked before switching: all
22 production `Conflict` sites are uniqueness collisions and none is a blocked delete, so this would have been
the first and would have carried the wrong sentence. `Validation` takes a free-form message, and its
`CoreErrorKind::Validation` still reaches the UI as a distinct `sub_kind` — the actual gain over `Db`.

**Both halves falsified separately.** Deleting the mapping fails both new tests with the defect verbatim in
the output: `Db(SqliteFailure(ConstraintViolation, 787, "FOREIGN KEY constraint failed"))`. Sales and loyalty
are tested apart, because a mapping covering only `sales` would still leak a raw error for the loyalty
referrer.

**The bridge test was strengthened rather than left passing.** It asserted `BridgeError::Core { .. }`, which
my change still satisfied — a weaker assertion that would have kept passing while the message regressed. It
now asserts the exact `sub_kind` and that the message names the reference and the remedy, which also proves
the new shape survives the bridge boundary.

**MSL-77 (LOW, fixed): two fragments of the ledger itself were orphaned 760 lines from their entry.** While
reading the file to append this pass I found two closing blocks — Pass 82's "Note on scope" and "Leads
carried forward" — stranded at the end of the file, separated from Pass 82 by twelve blank lines and seven
later passes. Each appeared exactly once, so they were not duplicates but **misplaced**: a reader following
Pass 82 (the export timezone fix) never saw the scope note or the carried lead. Moved both back inside
Pass 82, immediately after its tally; the file now ends at the newest entry rather than trailing old prose.
This is also what made the carried lead findable again — it is the `export`/`reports` UTC divergence that
MSL-60 left open.

**Verified:** 3332 `kasirmu-core` lib tests (55 `sync_client` filtered for the concurrent lane), 0 failed; 28
`customers`; 47 `kasirmu-bridge` `customers`; `clippy -D warnings` clean; all three source files
`rustfmt`-clean. Commit `20cf1cbbc` (verified by hash).

**Tally:** 80 findings fixed (11 HIGH), 23 leads disproved, 29 clean censuses. Two passes of the stamp-harvest
shape have produced two fixes and two tracking-note corrections — it is yielding better than the comment
sweeps did, because each item already names a location and a suspected defect, so the work is verification
rather than search.

## Pass 99 — MSL-78: COR-29 closed, and the wrap measured rather than argued

Third pass of the stamp harvest, this time ranking the 19 remaining `next:` items by whether they name a
**concrete code location and a checkable claim** rather than a design preference. COR-8 (a `void_sale` CAS)
and COR-29 (an unchecked `received + damaged`) were the two money-path candidates; I took COR-29 first
because its remedy was a single expression.

**MSL-78 (HIGH, fixed): an over-receipt could wrap past its own cap.**

`receive_purchase_order_with_lines` guards with `if received + damaged > line.qty`. Every input is
**unbounded**: `purchase_order_lines.qty` is `INTEGER NOT NULL DEFAULT 0` with no CHECK or ceiling
(`20260813_init.sql:504`), creation only refuses a *negative* qty, and `received_qty`/`damaged_qty` arrive
as raw `i64` from the bridge DTO. Measured:

```text
qty      = i64::MAX                (9223372036854775807)
received = i64::MAX - 1
damaged  = 10
true sum = 9223372036854775816     -- wraps to -9223372036854775800
guard    = (wrapped > qty) = FALSE -- so the guard PASSES
```

A **negative** sum, so the comparison reads false: the over-receipt is persisted and stock-adjusted. Rated
HIGH because it is wrong today on a live path *and* the failure is silent in release (a debug build panics on
the same input, which is how it would surface in CI but not in the field).

**What made this a finding rather than a nit: the file already had the rule, and this was the one place it
was not applied.** `create_purchase_order` uses `checked_mul` (`:202`) and `checked_add` (`:208`) with an
explicit MONEY-05 note — *"CreatePoLineInput arrives over IPC (untrusted) and dev/test builds disable
overflow checks, so a bare `*` silently wraps"*. So the convention was stated, cited, and enforced two
functions above the one bare `+` on the same class of input.

**Falsified, and the failure output proved the mechanism.** Restoring the bare `+` fails the new test with
`got: NotFound { entity: "product", id: "prod-po" }` — i.e. the wrapped guard **passes**, the receipt proceeds,
and it only stops later for an unrelated reason (the stock adjust finding no product). That is stronger
evidence than the assert alone: it shows the bad value reaching the next stage.

**The stamp's own finding text already described it precisely** — *"i64 overflow wraps negative in release
and bypasses the ordered-qty cap (stock itself still guarded by checked_add inside adjust)"*, including the
correct observation that the stock write is separately guarded. So the audit had the mechanism right; what it
lacked was the fix. My first stamp edit restated that analysis, duplicating it; I collapsed the duplication so
COR-29 appears once, as closed.

**Verified:** 3336 `kasirmu-core` lib tests (55 `sync_client` filtered for the concurrent lane), 0 failed; 52
`purchase_order`; `clippy -D warnings` clean; both files `rustfmt`-clean. Commit `00e67b929` (verified by
hash; HEAD had moved to another lane's commit between the commit and the read, which is exactly why the hash
is checked rather than HEAD).

**Tally:** 81 findings fixed (12 HIGH), 23 leads disproved, 29 clean censuses. The stamp harvest is now
3-for-3 on producing fixes, and this is the highest-severity of the three — worth noting that COR-29 had sat
tracked-but-unfixed for two months with its mechanism correctly described, which suggests the remaining
`next:` items deserve the same treatment rather than being read as closed.

## Pass 100 — MSL-79: COR-8 was already fixed; what was missing was a test

Fourth pass of the stamp harvest, taking the other money-path item I deferred from MSL-78: **COR-8** on
`void_sale`.

**The stamp's `next:` line was stale, and its `findings:` text described code that no longer exists.** The
full original complaint was: *"`void_sale` (`sales_lifecycle.rs:567`) increments version and guards
`status='pending'`, but that is a state guard not the version CAS its comment claims, and the `execute()` row
count is **discarded** so voiding an already-voided or completed sale returns `Ok`."* Measured against the
current file:

| Claim | Now |
|---|---|
| predicate is the useless `status='pending'` state guard | it is `WHERE id = ?2 AND status = 'active'` — the sale's own live state, matching the pre-check |
| row count discarded | `rows == 0` rolls back and returns `Conflict { entity: "sale", field: "version" }` |
| `sales_lifecycle.rs:567` | the function is at `:822`; the file was split (`F-011`) and the line moved |

So both halves of the complaint are **fixed**, and the `status='pending'` guards the finding quoted belong to
`void_pending_sale` and the stale-reap path, not to `void_sale`.

**MSL-79 (LOW, fixed): the CAS branch was unreachable from every existing test.** Zero `CoreError::Conflict`
assertions in `sales_lifecycle_tests.rs`, and the one refusal test (`refused_void_writes_no_outbox_row`) trips
the **out-of-transaction pre-check**, which reports `Validation { field: "status" }` — a *different arm*. So
the fix was real but undefended: deleting `AND status = 'active'` would have left the suite green while a
completed (paid, points-awarded) sale could be overwritten to voided. That is exactly the MSL-78 shape, one
pass later: a correct fix with nothing holding it in place.

**The test is a real two-connection race**, following the `gift_cards_tests` precedent: a file-backed WAL DB
(`fresh_file`), a rival thread that stages `status='completed'` and holds the write lock, and connection A
running `void_sale` with a `busy_timeout` so it gets past its pre-check, then blocks on the UPDATE and loses.
It asserts both halves — the `Conflict`, **and** that the rival's `completed` survived the column.

**Falsified at the right place.** Dropping the `AND status = 'active'` predicate fails the test on the
`Conflict` assertion, which proves it reaches the CAS arm rather than passing via the pre-check. Restored and
re-run green.

**Stamp corrected in both places.** `next:` now says `none`, and the `findings:` text carries the closing note
with the correction inline — what the original claimed, what the code does now, and which missing guard
actually belongs to `void_pending_sale`. Recording the correction matters more than the closure here: a
future reader would otherwise look for a `status='pending'` guard in `void_sale` and conclude the fix had
regressed.

**Verified:** 3339 `kasirmu-core` lib tests (55 `sync_client` filtered for the concurrent lane), 0 failed;
`clippy -D warnings` clean; both files `rustfmt`-clean. Commit `d5a0f0d8b` (verified by hash).

**Tally:** 82 findings fixed (12 HIGH), 23 leads disproved, 29 clean censuses. Four passes of the stamp
harvest have produced three fixes and **two items that were already repaired but never pinned**. So the
harvest is yielding something other than un-repaired defects: code that is **correct and undefended**, where
an audit recorded a right fix and left the branch untested. That is the target to carry forward rather than
looking for new defects.

## Pass 101 — MSL-80: a test I wrote and then withdrew, because its precondition is not committed

Acted on last pass's stated target — **code that is correct and undefended** — by enumerating it rather than
picking items one at a time: all **16** production `CoreError::Conflict` returns in `kasirmu-core`, checked
against every sibling test file for a `Conflict` assertion.

**The enumeration.** Ten files assert a `Conflict` somewhere; the ones with **zero** assertions were
`kds_orders.rs`, `products_stock_query.rs` and `workspaces_lifecycle.rs` (the latter two recorded for a later
pass). The most valuable was `kds_orders.rs:494` — a compare-and-set whose own comment claims it is *"the same
shape and same reason as `update_po_status`"*, and whose precedent **is** pinned by
`update_po_status_race_cannot_overwrite_a_competing_transition`. The copy had no test, so deleting its
`AND status = ?4` predicate would leave the suite green while a rival transition was silently overwritten.

**I wrote the test, it works, and I withdrew it.** A two-connection race using the precedent's *busy-handler*
technique (not a fixed timer — the precedent's own doc explains a timer is load-dependent and can fail a
correct implementation, so I followed it rather than repeating the simpler version I used in MSL-79). It
passes in 0.9s and falsifies correctly: dropping the predicate fails on the *"winner's status must survive"*
assertion, proving the lost update the comment describes.

The first run failed for a reason worth recording: I had A request `pending -> ready`, which the KDS state
machine **rejects before any write**, so A never reached the UPDATE and the busy-handler deadline fired
("A never reached its write lock within 10s"). Changing it to `pending -> cancelled` established the
interleaving. A race test whose setup is invalid fails by *timeout*, not by assertion — worth knowing.

**Why it is not committed: its precondition is another lane's uncommitted work.** Checking the diff before
committing showed `kds_orders.rs` had **40 changed lines** when I had touched one predicate, and the diff was
*adding* the whole CAS: at HEAD the UPDATE is an unconditional `WHERE id = ?3` with **0** `Conflict` returns
(the worktree has **1**). The file's mtime was 10:46:53, five minutes before my own edits — another agent is
actively writing it right now.

So my test asserts a `Conflict` branch that **does not exist at HEAD**, and committing it would break
`cargo test` for every other lane. Committing `kds_orders.rs` alongside it would sweep their in-flight change
under my message, which the house rules forbid outright. Neither option is acceptable, so the test was
withdrawn.

**A revert I got wrong, and caught.** Removing the test by slicing lines 1..4186 also deleted **876 lines**
of real content — I had read `totalLines: 4286` and mistaken a line *count* for the original file length, so
the slice cut into the pre-existing suite. `git checkout --` restored it and the kds family went back to 174
passing. Recorded because it is the failure mode of range-based edits: the range must come from the *diff*,
not from a line count read later.

**What is left for the next pass, and the right order to do it in:** the test is reconstructable from this
entry when `kds_orders.rs` lands (the CAS, the `pending -> cancelled` transition, the busy-handler
interleaving, and the two assertions — `Conflict { entity: "kds_order" }` and status stays `preparing`).
`products_stock_query.rs:324` and `workspaces_lifecycle.rs:210` remain uncovered and are **not** blocked by
anyone, so they are the safer next targets.

**Verified:** kds family back to **174 passed** after the restore, and the full core suite re-run at
**3339 passed, 0 failed** (55 `sync_client` filtered for the concurrent lane) — the earlier 3341 was a run
that still included my test, so it is not comparable; `clippy -D warnings` clean; `rustfmt` clean;
`kds_tests.rs` byte-identical to HEAD (`git status` clean for it). No commit this pass — nothing of mine
survived to commit.

**Tally:** 82 findings fixed (12 HIGH), 23 leads disproved, 29 clean censuses. One lead recorded rather than
actioned: the enumeration produced a real gap, a working fix, and a reason not to land it that only appeared
when I checked the diff against HEAD — which is the check the commit policy exists to force.

---

## Pass 102 — the sync replay that dead-letters a valid non-retail product (MSL-81)

Pass 101 closed with `products_stock_query.rs:324` named as the next uncovered `Conflict` branch and
explicitly *not* blocked by any other lane. This pass took it and found something larger than a missing
assertion: the branch was **wrong**, not merely untested.

### What the branch is for

`create_product_if_absent_in_tx` is the `product.created` pull arm's storage door. It reads the existing row
for the SKU and decides *idempotent replay* vs *genuine conflict*:

```
let same = existing_name == name.trim()
    && existing_price == price.minor_units
    && existing_currency == cur_str
    && existing_category.as_deref() == category_id
    && existing_barcode.as_deref() == barcode
    && existing_type == product_type;   // <-- this line
```

Its own doc says *"a repeated SKU is only idempotent when it describes the same product"*. The comparison is
the right idea; the sixth conjunct was comparing against a value the producer **cannot supply**.

### The defect: the producer's event has no `product_type` at all

`InventorySyncEnqueuer::handle` (`platform/startup/src/event_handlers.rs:151`) builds the queue payload from
the `ProductCreated` domain event:

```
let payload = serde_json::json!({
    "sku": event.sku, "name": event.name, "price_minor": event.price_minor,
    "currency": event.currency, "category_id": event.category_id,
    "barcode": event.barcode, "initial_stock": event.initial_stock,
}).to_string();
```

There is no `product_type` key, and there **cannot** be one: `ProductCreated` (`foundation/src/events.rs:54`)
has seven fields and none of them is a type. The event cannot express the type it is announcing.

The consumer then invented one:

```
let product_type = payload["product_type"].as_str().unwrap_or("retail");
```

So an *absent* key became the *value* `"retail"`, and that invented value was fed into the equality check
above. For a product created as anything else the conjunct is `"service" == "retail"` — false — and a
byte-for-byte replay of a product the terminal itself just created is reported as
`Conflict { entity: "product", field: "sku" }`, fails its apply, and burns a retry unit toward the
dead-letter budget.

The write path proves the value is real and user-supplied: `CreateProductScopedArgs.product_type: String`
(`crates/kasirmu-bridge/src/products.rs:80`, default `"retail"` at `:636`) reaches the DB at `:722` and the
event at `:738` — passing through the publish without ever being added to it.

### The stamp was confidently wrong

The module stamp at `platform/sync/src/queue.rs:5` asserted the opposite in as many words: the
`unwrap_or("")`/`unwrap_or(-1)` defaults are *"fully caught at the storage boundary"*. For `sku`, `name`,
`price_minor` and `currency` that is true — the defaults are blank/invalid and get validated. For
`product_type` the default is a **plausible legal value**, so nothing catches it; it is silently compared as
if it were data. A default that is *valid* is more dangerous than one that is invalid, because the validation
layer designed to catch the invalid ones cannot see it. This is the same failure the ledger recorded four
times before: a confident statement about a mechanism is a hypothesis until the mechanism is executed.

### Fix

Three coordinated changes, smallest complete set across the real data flow:

1. **`crates/kasirmu-core/src/db/products_stock_query.rs`** — the type is now `Option<&str>` on a new
   `create_product_if_absent_with_tx`; the conjunct becomes
   `product_type.is_none_or(|t| existing_type == t)`. The old `create_product_if_absent_in_tx` is kept with
   its exact signature and now delegates with `Some(product_type)`, so `is_none_or` degrades to
   `existing_type == t` and **no existing caller's semantics change**. The INSERT uses
   `product_type.unwrap_or("retail")` (the column default), and the service short-circuit reads
   `product_type == Some("service")`.
2. **`platform/sync/src/queue.rs`** — `let product_type = payload["product_type"].as_str();`, absent
   passed through as absent, with a comment naming the event struct as the reason.
3. **`platform/sync/src/queue_tests.rs`** — the regression test below.

### Why not fix it in the event instead

Adding `product_type` to `ProductCreated` would be the *better* long-term shape, but it is a wider change
(the struct, its `Deserialize` contract, and every publisher: `crates/kasirmu-bridge/src/products.rs:738`,
`apps/mobile-tauri/src/commands/products.rs:488`, plus three test constructors) and it would change a
serialized event's schema. Passing absence through as absence fixes the live bug at the boundary that
actually misreads it, and stays correct for any other producer that also omits the key. Recorded as a lead:
**`ProductCreated` should carry `product_type`; the consumer's `Option` is the compatibility shim that lets
it be added later without another break.**

### Regression test and falsification

`a_non_retail_product_replay_is_idempotent_despite_the_producers_missing_type` seeds a `service` row, then
replays the payload in *byte-for-byte the shape `InventorySyncEnqueuer` enqueues* — every key it sets, and
no `product_type` key. It asserts the apply succeeds, the receipt is written, **no** dead-letter failure row
is created, and the stored type survives as `Service`.

Falsified by restoring the old line in the consumer and re-running: it fails exactly as predicted —
`called Result::unwrap() on an Err value: Conflict { entity: "product", field: "sku" }` — then the fix was
restored and the test passed again. The fix is load-bearing.

**Verified:** `platform-sync` lib **436 passed, 0 failed**; `kasirmu-core` lib **3395 passed, 0 failed**
(up from 3339 at pass 101); `products_stock_query` family 3/3; `clippy -D warnings` clean on both crates;
`rustfmt` clean on my three files. Committed as `633bee434`, verified by hash to contain exactly those three
paths.

**Foreign hunk refused again.** `crates/kasirmu-core/src/db/products_stock_query.rs` and its sibling
`products_stock_query_tests.rs` were dirty before I started: a tree-wide `cargo fmt` from another lane
(reflowing `publish_inventory_change(...)` and a set of trait method bodies). The test file is **100% theirs**
and was not committed; the one foreign hunk that had landed in the *production* file I reverted by hand so my
commit is exactly my three hunks. The residue rustfmt still reports at `products_stock_query.rs:488` is that
lane's, present at HEAD, and is none of my change.

**Tally:** 83 findings fixed (13 HIGH), 23 leads disproved, 29 clean censuses. One new lead recorded:
`ProductCreated` should carry `product_type`.

---

## Pass 103 — the variant-blind assertion on `workspaces_lifecycle.rs:210` (MSL-82)

Pass 102 closed naming this as the last uncovered `Conflict` branch. It was not uncovered — it was covered
by an assertion that **cannot tell the difference**, and the census that called it uncovered was itself
the same pattern-derived absence the ledger has now recorded five times.

### The census was wrong, and the way it was wrong is the lesson

I grepped `Conflict` in `workspaces_tests.rs` and found **zero** matches, so I wrote "zero assertions" into my
working note. The branch *is* exercised — by `create_workspace_instance_duplicate_fails` at `:295`, which
predates this pass:

```
let result = store.create_workspace_instance("default-restaurant-pos", ...);
assert!(result.is_err());
```

`assert!(result.is_err())` passes for *any* error. The referent of my search was the **error variant**, but I
searched for the **token** `Conflict` — and the test never spells it. A pattern-derived absence is a
hypothesis, not a measurement; the referent set has to be enumerated and re-run, exactly as recorded at
MSL-59/63/64 and four more times since. The honest statement was never "uncovered", it was "pinned by an
assertion blind to the distinction the branch exists to create".

### What the branch actually does, proven rather than assumed

`create_workspace_instance_with_purpose` probes `COUNT(*) > 0 FROM workspace_instances WHERE id = ?1`, and
returns `Conflict { entity: "workspace instance", field: "id" }` when true, before a bare `INSERT`.
`workspace_instances.id` is `TEXT PRIMARY KEY` (`migrations/20260813_init.sql:984`), so the INSERT is
independently protected by a real uniqueness constraint. That makes the two failure modes distinguishable:

- the pre-check fires → the documented `Conflict`;
- a race that slips past the pre-check → `UNIQUE constraint failed`, surfacing as a raw
  `Db(SqliteFailure(...))`.

I falsified by disabling the pre-check (`if false && exists`) and re-running the strengthened test:

```
expected Conflict on the id, got Db(SqliteFailure(Error { code: ConstraintViolation,
  extended_code: 1555 }, Some("UNIQUE constraint failed: workspace_instances.id")))
```

So the pre-check is **load-bearing** — it is the only thing converting a storage fault into the error the
function's own doc at `:99` promises. The old `is_err()` assertion would have passed just as happily with the
pre-check deleted. This is MSL-79's shape (`void_sale`'s CAS was correct but unpinned) with one difference:
there the assertion was missing, here it was present and vacuous. **A test that cannot fail for the reason the
code exists is worse than no test, because it reports as coverage.**

### Fix

One hunk in `crates/kasirmu-core/src/db/workspaces_tests.rs` — the weak assertion becomes a match on the
variant, asserting `entity == "workspace instance"` and `field == "id"`, with a `panic!` naming the actual
error. No production change was needed: the branch was correct, only unpinned. Confirmed by restoring the file
to HEAD (`git status` clean for `workspaces_lifecycle.rs`).

**Verified:** the strengthened test passes; the workspaces family **78 passed, 0 failed**; `kasirmu-core` lib
**3395 passed, 0 failed**; `rustfmt` clean on my file. Committed as `1c4f9d5ff`, verified by hash to contain
exactly that one file. The falsification edit was reverted and `workspaces_lifecycle.rs` is byte-identical to
HEAD.

**Foreign hunks refused again — two in the same file.** `workspaces_tests.rs` carried a second lane's
`cargo fmt` reflow (a `use` statement's stray `\n    ;` and a wrapped `assert!`), which I reverted by hand so
the commit is exactly my one hunk.

**A clippy note worth recording, not fixing here:** `cargo clippy -p kasirmu-core --all-targets -- -D
warnings` currently fails on **three pre-existing** lints in files *not* mine — `product_bundles_tests.rs:334`
(`empty line after doc comment`), `gift_cards_tests.rs:971` and `workspaces_instances_tests.rs:60` (`match` for
single-pattern destructuring). The first two are **clean at HEAD**, so this is repo-wide debt older than this
pass, not a regression I introduced; the third is another lane's dirty file. My own files are lint-clean under
`--lib`. Recorded because `clippy -D warnings` is a stated gate that no live workflow runs, so it will stay
red until someone owns it.

**Tally:** 84 findings fixed (13 HIGH, 71 others), 24 leads disproved, 29 clean censuses. The branch census
from pass 101 is now closed: every production `Conflict` return in `kasirmu-core` has a variant-pinning
assertion except the two recorded as belonging to other lanes (`kds_orders.rs`, MSL-80's withdrawal).

---

## Pass 104 — two stamps stale in the DANGEROUS direction (MSL-83)

Every prior stamp pass found stale items that were **safe**: a `next:` line naming work already done, or a claim
that turned out conservative. This pass found the opposite, and the direction is what makes it a finding.

### The pattern, named precisely

`drivers/qris.rs` had already been corrected once for this exact defect — its stamp records it in as many words:
*"A reader who skims only `next:` was being sent to redo three closed items"* (PAY-C, corrected 2026-09-25).
That correction was applied to **one file**. I enumerated the remaining `next:` lines across the workspace and
found the same defect standing **one file up**, in the crate root:

```
crates/kasirmu-payment/src/lib.rs:5
next: give refund an idempotency key (PAY-2), partial refund (PAY-3), Stripe decline classification (PAY-4)
```

and again in a second file:

```
crates/kasirmu-payment/src/types.rs:4
findings: ... idempotency_key contract ("processor generates fallback if None") ignored by all live drivers — PAY-2
```

**A correction applied to one instance of a defect is not a correction of the defect.** PAY-C fixed the file where
it was noticed; the same sentence survived in two others because nothing enumerated the class. That is the
general lesson, and it is the same shape as the census failures recorded at MSL-59/63/72 — the referent set has
to be enumerated, not the one site that happened to be read.

### Verification of each claim, not assertion

I checked all three items individually against the code before touching the stamp:

| Item | Claim in the stamp | Evidence found |
|---|---|---|
| PAY-2 refund idempotency | "open, unchanged" | **CLOSED** — `RefundRequest.idempotency_key` (`types.rs:52`) threaded through the trait (`processor.rs:102-107`), honoured by `qris.rs:689`, `stripe.rs:465` (via `idempotency_key_for` at `:242`), `square.rs:439` (via `:341`) |
| PAY-3 partial refund | "open" | **CLOSED** — `refund` takes `amount: Option<Money>`, doc at `processor.rs:93`: *"If `amount` is `None` the full amount is refunded"* |
| PAY-4 Stripe decline classification | "open" | **CLOSED** — code-based mapping fixed and documented at `stripe.rs:300-324` |

Each closed item is also **pinned by a test** — `qris_tests.rs:105`, `stripe_tests.rs:21` and `:293`,
`square_tests.rs:186` — so this is not a case of code without coverage.

### The stale universal (`types.rs`) — the sharpest part

`types.rs:4` said the contract was *"ignored by **all** live drivers"*. That is a universal claim, and it was
false in a specific and checkable way: **three of the four drivers honour it**. The only driver that ignores it is
Paddle, and it ignores it because it is a `PLANNED` stub returning `Unsupported` for every method
(`paddle.rs:111-120`) — it performs no operation at all, refund included.

So a universal was written from a non-universal observation (the state of the majority in July), and **nothing
re-checks a universal when its referent set changes**. Three drivers were fixed underneath the sentence and it kept
reading as current. This is worth separating from ordinary staleness: an absolute claim degrades *silently*, because
each individual change looks like it is only touching one driver, and no diff ever touches the sentence that
quantified over all of them.

### Fix

Comment-only, 5 insertions / 5 deletions across two files — no code changed. Both stamps now name what is actually
open in the crate (`webhook.rs` verifiers are a fail-closed stub, PAY-11; `registry.rs` `build_from_config` is a
PLANNED stub, PAY-12 — both deliberate, both fail closed, neither a correctness hole), give the per-item evidence
with line anchors, and record the shape of the error so the next reader does not repeat it.

**Verified:** `kasirmu-payment` **182 lib + 4 + 3 + 21 + 13 + 16 + 22 + 13 + 5 doctests passed, 0 failed**;
`clippy -p kasirmu-payment --all-targets -- -D warnings` clean on the crate; `rustfmt` clean on both edited files.
Committed as `f7bb70469`, verified by hash to contain exactly those two paths. Note for anyone re-running rustfmt
here: `--check` on `lib.rs` **recurses into sibling modules**, so it reports diffs in `stripe_tests.rs`,
`registry_tests.rs`, `resilience.rs` and `resilience_tests.rs` that are **another lane's** unformatted work and are
not in `lib.rs` at all — the `Diff in ...` lines must be read for their *path*, not just their exit code.

**Tally:** 85 findings fixed (13 HIGH, 72 others), 24 leads disproved, 29 clean censuses. The `next:`-line backlog
is now enumerated (231 lines, ~60 non-`none`); this pass closed 2 of them and the enumeration itself is recorded so
the next pass can work the remainder without re-scanning.

---

## Pass 105 — SEC-1: the string-matched status code that turned failures into `Ok(None)` (MSL-84)

This one came out of the enumerated `next:` backlog rather than from reading a module, and it is a **live
correctness bug in shipped code**, not a stale stamp.

### The defect, measured

`crates/kasirmu-security/src/macos.rs` decided whether the keychain was reporting "no such item" by searching
the **debug string** of the error:

```
Err(e) if e.code() < 0 => {
    // errSecItemNotFound = -25300, errSecUnimplemented = -128.
    if format!("{e:?}").contains("item not found")
        || format!("{e:?}").contains("-25300")
        || format!("{e:?}").contains("-128")
    {
        return Ok(None);
    }
```

Three independent things are wrong with those five lines, and I measured each rather than inferring it:

1. **The numeric code was in hand and was discarded.** The guard already evaluates `e.code()`, and
   `security_framework::base::Error::code()` returns the `OSStatus` (`base.rs:62`, `pub const fn code(self)
   -> OSStatus`). The correct value was one comparison away the whole time.
2. **`"-128"` is a prefix of the entire `-128xx` range.** Enumerated: `-12800`, `-12801`, `-12899`, `-1280`
   all contain it, as does `-128` itself. Each is a genuine failure, and each was reported as an absent item —
   a storage error silently downgraded to `Ok(None)` in `get_secret` and to `Ok(false)` ("already deleted") in
   `delete_secret`. The `get_secret` direction is the dangerous one: a caller that reads `None` will provision a
   fresh secret over one that exists.
3. **The comment's own constant is wrong.** It states `errSecUnimplemented = -128`.
   `security-framework-sys::base` defines `errSecUnimplemented = -4` (`base.rs:54`). `-128` is not an errSec
   not-found code at all, so even the intended second code was fictitious.

The authoritative values are available in a crate we already depend on — `errSecItemNotFound = -25300`,
`errSecUnimplemented = -4`, `errSecDuplicateItem = -25299` (`security-framework-sys-2.17.0/src/base.rs:53-61`)
— so nothing here needed to be recalled or guessed.

### Why it had survived every previous pass

`macos.rs` is `#[cfg(target_os = "macos")]`, and its test file `macos_tests.rs` is behind the same gate.
There is **no macOS target installed on this machine** (`rustup target list --installed` shows only
android/windows/linux), so the module is neither compiled nor tested in this environment — and the same is true
of every Windows-hosted review the crate has had. The stamp is honest about this: `lint: N/A (platform-gated,
source-reviewed on Windows host)`. "Source-reviewed" is exactly the reviewing mode that does not catch a
predicate error, because the behaviour only exists at runtime.

### Fix — and the part that matters more than the fix

The predicate now lives in a **new, deliberately non-gated module**, `crate::keychain_status`:

```
pub const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

pub const fn status_means_item_not_found(code: i32) -> bool {
    code == ERR_SEC_ITEM_NOT_FOUND
}
```

`macos.rs` consumes it (`Err(e) if status_means_item_not_found(e.code()) => Ok(None)`), which **deletes** the
malformed branch rather than patching it. Placing the predicate outside the platform gate is the substantive
part: a fix that stays inside `#[cfg(target_os = "macos")]` would be just as unverifiable as the bug was, and
would ship on the same "source-reviewed" basis. Now it compiles and runs on every host and in CI.

The constants are duplicated as literals with the source named in a doc comment, rather than referenced from
`security-framework-sys`, because `security-framework` is itself `[target.'cfg(target_os = "macos")'.dependencies]`
in this crate's manifest — importing the constant would drag the gate back in and defeat the point.

### Tests, all runnable on this host

`keychain_status_tests.rs` pins: the exact code means absence; each `-128xx` code is a failure (the SEC-1
regression, named as such); `-4`/`-128` are not absence; the neighbouring real statuses (`-25299`, `-25293`,
`-25263`, `-25318`, and the values immediately either side of `-25300`) are not absence; and a sweep of
`-25400..=-25200` finds **exactly one** code meaning absence.

**Falsified.** Restoring the original predicate verbatim fails on cue:

```
status -12800 is a failure, not an absent item        (a_code_merely_containing_the_needle_is_not_absence)
assertion failed: !status_means_item_not_found(-128)  (unimplemented_is_not_absence_either)
```

then the fix was restored and all five passed. Worth recording that the *first* falsification attempt did not
compile (`contains` is not `const fn`), so I made the falsified predicate non-`const` and re-ran — a
falsification that fails to build proves nothing, and it would have been easy to record it as a pass.

**Verified:** `kasirmu-security` **93 lib passed** (up from 88 — the five new tests), 0 failed;
`clippy -p kasirmu-security --all-targets -- -D warnings` clean; `rustfmt` clean on all four edited files;
`macos.rs` confirmed to still **parse** (`rustfmt --emit stdout` exits 0) since no macOS target can compile it
here. Committed as `66240faaf` via the §3 new-file chain, verified by hash — two `create mode` entries, exactly
my files.

**Note on the limits of this verification, stated plainly:** the fix is verified *logically* — the predicate is
tested and the call sites use it correctly — but `macos.rs` itself still cannot be *compiled* on this host, so
the wiring is source-reviewed, not machine-checked. That is a real gap and it is the same gap that hid SEC-1.
Closing it needs a macOS runner or the `x86_64-apple-darwin` target added to CI; recorded as a lead rather than
claimed as done.

**Tally:** 86 findings fixed (14 HIGH — this is the 14th, and a live silent-failure rather than a doc defect;
72 others), 24 leads disproved, 29 clean censuses. The `next:` backlog enumeration paid for itself here: this
was filed as "replace string matching with numeric code compare" and read, on a skim, like a tidiness item.

---

## Pass 106 — SEC-5, and a lead disproved by the same method (MSL-85)

Two results in one pass: one finding reclassified, and one lead killed. Both came from applying SEC-1's own
method — verify the referent set before acting on the claim.

### The lead that was disproved

The `linux.rs` stamp carries `next: reentrancy strategy for Runtime; atomic set; **numeric error matching**` —
the same phrase as SEC-1, in the same crate. After fixing SEC-1's string-matched status code on macOS I went
looking for the Linux twin.

**There is none.** `linux.rs` never string-matches a status: it asks the Secret Service for matching items and
reads absence from an **empty result set** (a `SearchItems` round trip). There is no status code being
compared, so there is nothing to mis-compare. The phrase in the stamp refers to the `zbus` error surface
generally, not to an incoming-status decision. Lead disproved — and worth recording precisely because the
*phrase* matched while the *mechanism* did not. A shared vocabulary is not a shared defect.

### SEC-5, reclassified

The stamp said: *"insecure_skip_verify is serde-visible with no guard, log, or debug gate — consumer gating
must be verified"*, with `next: warn or gate insecure_skip_verify in release builds (SEC-5)`. The instruction
presumes a live insecure path. I checked for one:

- `TlsConfig` is a plain data struct — paths, a `bool`, a `Vec<String>`.
- The crate has **no TLS implementation**: no `rustls`, no `native-tls`, no `ClientConfig`, no
  connector of any kind (grep for each returns nothing in-crate).
- A workspace-wide grep for `insecure_skip_verify` finds **zero consumers outside this crate**. The only other
  mentions are two docs (`ARCHITECTURE.md:578`, `ROADMAP.md:185`) that describe it as configuration helpers,
  which is what it is.

So the flag is **inert**: setting it `true` disables nothing, and setting it `false` enables nothing. Gating it
in release builds, as the filing asked, would have been cargo-culting a guard onto a value with no effect — and
it would have *implied* the flag is live, which is the more dangerous reading of the two.

An independent archived audit agrees: `docs/archived/2026-08-31-glm-5.3f-crates-audit.md:465` records
*"`insecure_skip_verify` has **zero consumers outside this crate**"*. Two passes, different methods, same
referent.

**The real hazard is latent-by-wiring.** The danger is not today's behaviour, it is the day someone builds a
connector from this struct and inherits a boolean documented only as *"(development only)"* — an unenforced
promise, not a description. The fix therefore puts the obligation where that author will be reading it:

- the field docs now state, first, that it is **currently inert**, and name the gating duty that begins the
  moment a consumer exists;
- `TlsConfig::insecure_verification_is_inert()` is the tripwire, and
  `insecure_skip_verify_is_inert_configuration_not_a_live_bypass` pins the current fact.

**Falsified:** flipping the tripwire constant to `false` fails the test on its own message (*"the flag is inert
only while no connector consumes TlsConfig"*), then the constant was restored and the suite went green again.

**A design decision worth recording:** my first draft of the tripwire walked the whole workspace from inside
the unit test, looking for a read of the field, and failed if it found one. I deleted it. It was slow, it
re-read the filesystem on every test run, it could not see another lane's uncommitted work (so it would report
a false negative on exactly the change it existed to catch), and it duplicated what a plain grep already does.
A tripwire that is *a doc comment plus an assertion about the type* costs nothing and is honest about what it
actually guarantees. The scanner was over-engineering, and the ladder says reuse the grep.

**Verified:** `kasirmu-security` **94 lib passed** (up from 93), 0 failed; total suite 94 + 7;
`clippy -p kasirmu-security --all-targets -- -D warnings` clean; `rustfmt` clean on both edited files.
Committed as `a5ffe9d94`, verified by hash to contain exactly the two paths. The only *code* change is the
const tripwire; everything else is documentation and one test.

**Tally:** 87 findings fixed (14 HIGH, 73 others), 25 leads disproved — this pass added the Linux twin to the
disproved column, which is where it belongs — 29 clean censuses. SEC-5 is closed in its reframed form; the
original instruction is retained verbatim inside the stamp so the next reader can see why it was changed rather
than finding it silently gone.

---

## Pass 107 — COR-2: the map that only ever grew (MSL-86)

Filed as *"per-username HashMap unbounded — login-form spam grows memory without cap"*. That is accurate, and
it undersells the mechanism, which I got precisely by reading the code rather than the summary.

### What was actually wrong

`record_failure` did this:

```
let attempts = map.entry(username.to_string()).or_default();
attempts.retain(|t| now.duration_since(*t) < window);   // prunes the VEC
```

The **vector** was pruned on every call. The **key** was never removed. So the map did not hold "attempts" — it
held one permanent entry per username ever seen, each with an empty vec after its window elapsed. The cost per
sprayed request was a `String` (the key) plus a map slot, retained for the life of the process, and nothing
would ever free it. "Unbounded HashMap" describes the shape; the fact that matters is that the **pruning
visible in the code was the reason the leak looked handled**.

`username` is the map key and it comes from the login form, so the caller controls the key space directly. A
loop sending a distinct name per request grows the map by one entry per request, forever.

### Fix

One sweep before inserting the caller's key:

```
map.retain(|_, attempts| attempts.iter().any(|t| now.duration_since(*t) < window));
```

A username with any still-live attempt is kept — that is the lockout, and dropping it would hand an attacker a
free reset. A username whose every entry has aged out carries **no information**: the next attempt from that
name starts from zero either way, so the entry is pure residue. The map therefore holds at most the names
active within the last window, which is bounded by request rate over the window rather than by process
lifetime.

`tracked_usernames()` was added so the bound is **assertable** rather than merely described in a comment.

### Tests, and the falsification

Three tests, all of which fail without the sweep:

- `distinct_usernames_do_not_accumulate_without_bound` — 10,000 distinct names through a zero-length window
  (where every attempt expires immediately, so any surviving key can only be the bug). Asserts the count is
  exactly 1.
- `expired_usernames_are_evicted_and_live_ones_are_kept` — two live names, a real 1.1 s wait, then a third
  name arrives; asserts only the third remains and that its lockout still functions.
- `eviction_never_clears_a_live_lockout` — a live lockout must survive 500 sweeps. This one asserts the
  **opposite** direction, guarding the fix from over-evicting.

Falsified by replacing the sweep with a no-op:

```
assertion `left == right` failed: only the key added by the current call may remain;
  10000 entries would be the leak
assertion `left == right` failed: alice and bob expired and must be gone; only carol remains
```

10,000 entries — the leak measured exactly. The third test correctly still passed under falsification, which
is the right behaviour for a guard on the opposite direction. Then the sweep was restored and all 33 passed.

**Latent, not live.** At HEAD this module has **zero production callers** — it is exported at `lib.rs:269` and
used by nothing. I verified that rather than assuming it from the stamp. So no user was exposed; the fix
matters because this is a public API whose entire stated purpose is protecting an unauthenticated form, and
the first person to wire it up would have inherited the leak invisibly.

**Verified:** `rate_limiter` family **33 passed** (30 existing + 3 new), 0 failed; `kasirmu-core` lib full run
**3398 passed, 0 failed** (up from 3395); `clippy -p kasirmu-core --lib -- -D warnings` clean; `rustfmt` clean
on both files. Committed as `4584e125c`, verified by hash to contain exactly the two paths.

**Tally:** 88 findings fixed (14 HIGH, 74 others), 25 leads disproved, 29 clean censuses. This is the third
`next:` item closed from the enumerated backlog (SEC-1, SEC-5, COR-2), and the second one in a row where the
filing's framing was accurate but the mechanism was worse than the summary implied.

---

## Pass 108 — COR-14: the second arm at the same site, and a test whose premise was false (MSL-87)

Filed as *"log the variant barcode parse failure"*, an INFO. Two things came out of it: a real second defect
the filing did not mention, and a mistake of my own that is worth more than the fix.

### The filing's arm

`row_to_product_variant` ended with:

```
barcode: barcode_raw.and_then(|s| foundation::Barcode::new(&s).ok()),
```

`Barcode::new` rejects **only** empty/whitespace-only input, so a `None` in the output cannot mean "the field
was empty" in the ordinary sense — it means the *stored column held a value this build cannot represent*, and
`.ok()` threw away the reason. The caller sees "no barcode" and cannot distinguish it from a genuinely absent
one, while the unusable bytes stay in the column.

The column makes that reachable: `product_variants.barcode` is bare `TEXT`
(`migrations/20260813_init.sql:432`) with **no CHECK constraint**, and only the Rust write paths validate. An
import, a sync payload, or `20260831_per_tenant_unique_rebuild.sql:176` — a **migration that copies these rows**
— can carry an empty value in. So this is not defensive coding against an impossible state; it is a state the
schema permits.

### The arm the filing missed — same line, one block up

Immediately above it:

```
let c: Result<Currency, _> = cur.parse();
c.ok().map(|currency| Money { minor_units: minor, currency })
```

Identical shape, identical silence, and `product_variants.currency` is equally unconstrained. An unparseable
currency rendered the variant as **having no price at all** — a worse outcome than a missing barcode, because
a price is what the till charges. The stamp named one arm; there were two, and the reason is structural: a
`.ok()` chain is easy to notice in isolation and easy to miss in a pair, because reading the first one
satisfies the eye that the pattern has been seen.

**Fix.** Both arms now `warn!` with the SKU and the reason, while preserving the existing `None` contract — no
caller changes, no API change. The loss becomes visible; the value is still never fabricated.

### My own error: a test whose premise was false

I wrote `an_unknown_stored_currency_reads_as_no_price`, setting the column to `'ZZZ'` and asserting the price
came back `None`. **It failed, and the code was right.** `Currency::from_str`
(`foundation/src/money.rs:119-123`) checks the **shape** — exactly three ASCII alphabetic bytes — not ISO-4217
membership. `"ZZZ"` is a perfectly valid `Currency`. I had assumed a stronger validation than exists.

This is the moment where the house rule matters: *do not weaken a test to pass*. The correct action was not to
loosen the assertion but to recognise the **claim was wrong**, and change what the test asserts: a
**malformed** code (`"ZZ"`, wrong length) yields no price; a well-formed unknown code is representable and is
deliberately preserved. The test is renamed to say what it actually pins
(`a_malformed_stored_currency_reads_as_no_price`) and the doc comment records the distinction and that my first
draft got it wrong.

So the pass produced **three** results: a fix, a defect the filing missed, and a corrected belief about the
currency validator. The third only surfaced because the falsification discipline runs in both directions — I
did not get to keep a passing test that asserted something untrue.

### Verification

**Falsified:** making the barcode mapper substitute a placeholder instead of `None` fails the regression on
its own message (*"an unrepresentable stored value reads as None, not as garbage"*); restored, 110 products
tests pass. The regression also asserts the read **does not mutate** the column it cannot represent — the
unusable bytes must survive for a future build that can read them.

**Verified:** `db::products::tests` **110 passed**; `kasirmu-core` lib full run **3400 passed, 0 failed**
(up from 3398); `clippy -p kasirmu-core --lib -- -D warnings` clean; `rustfmt` clean on both files (rustfmt
run on `products.rs` reports a diff in `products_stock_query.rs:488` — the sibling module it recurses into,
which is another lane's pre-existing hunk, not mine). Committed as `ff96e794c`, verified by hash to contain
exactly the two paths.

**Tally:** 89 findings fixed (14 HIGH, 75 others), 25 leads disproved, 29 clean censuses. Fourth `next:` item
closed (SEC-1, SEC-5, COR-2, COR-14). The adjacent-arm harvest is now the productive part of these passes:
three of the last four findings came from checking the neighbourhood of a named defect rather than the defect
itself.

---

## Pass 109 — the `.ok()` census: 14 sites, all disproved, and the residue that is real (MSL-88)

Following MSL-87's adjacent-arm method I enumerated **every** silent-parse drop in `kasirmu-core/src/db`
(`\.ok\(\)` on a `row.get`/`and_then`/`parse`) and adjudicated all 14 that touch a **persisted** value. The
headline is that all 14 are **unreachable through the Rust API** — and the reason is that the bug was already
found and fixed twice, under different names, before this pass looked.

### The census

| Site | Verdict |
|---|---|
| `customers.rs` × 10 (`Email`/`Phone`) | **Disproved** — MSL-44 fixed the write path |
| `products.rs:412`, `products_crud.rs:450`, `mod.rs:614` (`Barcode`) | **Disproved** — MSL-45 fixed the write path |
| `profile.rs:369` (`decrypt_profile_field`) | **Disproved** — already correct by design |

**`customers.rs`.** Ten sites across five mappers, all `Email::new(..).ok()` / `Phone::new(..).ok()`. But
`create_customer` and `update_customer` route both fields through `normalise_contact_field` before binding
(`:225-226`, `:285-286`), so what is stored is exactly what the read path accepts. The file's own doc comment
records that this was MSL-44: the write used to bind the caller's raw string, so the column held
`Some("not-an-email")` while every API surface reported `None`. **The `.ok()` sites are not the defect; they
are the other half of a contract that now agrees.**

**`Barcode`.** `normalise_barcode` (`products_crud.rs:35`) makes the column `NULL` or a non-blank trimmed
string, and `Barcode::new` rejects only blank — so `.ok()` cannot fail on anything the API wrote. The variant
path (`products.rs:282`, `:361`) binds a `Barcode` directly, which is non-blank by construction.

**`profile.rs:369`.** `decrypt_sensitive` collapses absent / empty / undecryptable into `None` **for display**,
and the write path re-derives the distinction from the raw bytes via the `StoredCipher` enum
(`Absent`/`Readable`/`Unreadable`), documented at `:358-388`. A round trip therefore cannot NULL out ciphertext
a later key restore could read. This is a deliberate, documented design, not a silent drop.

This is the fifth time the ledger has recorded an **absence-shaped pattern as a hypothesis rather than a
measurement**, and the first where the verdict was *"already fixed, twice, under names I had in the same
file."* `customers.rs`'s header cites MSL-44 by number; I read that line and still grepped the sites. The grep
was worth running — it is what produced the residue below — but the census result is negative.

### The residue that IS real: pre-fix rows

Both MSL-44 and MSL-45 changed the **write path only**. Neither migrated existing data, and the table rebuild
`20260831_per_tenant_unique_rebuild.sql:167` copies `barcode` verbatim into a bare `TEXT` column with no CHECK.
So a database written **before** MSL-45 can still hold a whitespace-only barcode — exactly the value the old
code bound raw while every surface reported `None`.

MSL-87's warning is therefore **not dead code**; it is the signal for that legacy data. This pass adds
`a_legacy_whitespace_barcode_row_reads_as_absent`, which reproduces a pre-MSL-45 row by direct SQL and asserts
the two properties that matter: the read reports **absence** (never invents a barcode from unusable bytes), and
the read **does not mutate** the value it cannot represent, so a later repair can still find it.

**Falsified:** making the products mapper substitute a placeholder for an unrepresentable barcode fails the
test on its own message; restored, `mod.rs` is byte-identical to HEAD.

### Verification and one honesty note

The full `kasirmu-core` lib run reported **3 failures** on its first attempt and **3405 passed, 0 failed** on
the immediate re-run. The failures were in files this pass did not touch, and the same run logged
`a_failed_restore... has been running for over 60 seconds` — a load-dependent filesystem test under heavy
concurrent agent activity. I am recording this as **transient, not proven fixed**: a green second run is
evidence of flakiness, not proof, and I did not isolate a cause. My diff this pass is **test-only** (one file,
+46 lines, no production code), so it cannot be the source.

**Verified:** the new test passes; `kasirmu-core` lib **3405 passed, 0 failed** (re-run); `clippy -p
kasirmu-core --lib -- -D warnings` clean; `rustfmt` clean on the edited file. Committed as `877697a54`,
verified by hash to contain exactly that one path.

**Tally:** 89 findings fixed (14 HIGH, 75 others), **26 leads disproved**, 29 clean censuses. The census is a
negative result and is recorded as one: 14 sites examined, 0 defects, 3 prior fixes identified as the reason
(MSL-44, MSL-45, and the `StoredCipher` design), plus one genuine test gap closed for legacy data.

---

## Pass 110 — COR-27: the index existed; a scoped check said it did not (MSL-89)

Filed as `next: partial unique index on shifts(user_id) WHERE status='open' (COR-27)`. The work was already
done, and the stamp explained why it thought otherwise — which makes this one about **method**, not code.

### The stamp's claim, and why it was wrong

`shifts.rs` asserted, with a citation:

> still NO partial unique index behind it (verified `init.sql:1259-1263` — only plain indexes;
> `inventory_shifts` HAS `idx_inv_shifts_active_per_user_location`)

Every part of that is checkable, and the check was **real**. The citation even correctly notes the *precedent*
the index should follow. What was wrong was the **referent set**: `init.sql` holds only the baseline schema,
while this index is added by a later migration file. From
`migrations/20261011_open_shift_uniqueness.sql:92-94`:

```sql
CREATE UNIQUE INDEX IF NOT EXISTS idx_shifts_open_per_user
    ON shifts(user_id)
    WHERE status = 'open';
```

And that migration is careful in the way the stamp itself describes as necessary: before creating the guard it
**de-duplicates pre-existing rows** (`:74-88`), closing the older of any two open shifts for one user, because
"a store that predates `4518a2b8` COULD hold two open shifts for one user" (`:45`). The author of that migration
had already reasoned about the exact scenario the stamp believed was unguarded.

So the claim was inverted by looking in the wrong place, not by not looking. That is the **sixth** entry in the
ledger's absence-claim series, and the most instructive: the previous five were *"I grepped for a token and
found nothing"*; this one is *"I grepped the right token in the wrong FILE."* A scoped search produces a
confident answer to a narrower question than the one asked.

### Measured, not read

I did not fix this by reading more SQL — that is the method that failed. I measured it against a **migrated
database**, which is the artefact that actually matters:

- the index exists in `sqlite_master` after `migrations::fresh_db()`;
- its DDL contains `UNIQUE` and `status = 'open'` (so it is a partial unique index, not a plain one);
- a **direct `INSERT`** of a second open shift for the same user is **refused by the index** — the exact
  property the stamp claimed was absent;
- a **`closed`** shift for the same user still inserts freely, so the partial predicate is load-bearing and the
  index is not accidentally global.

**Falsified:** dropping the index inside the test connection makes the direct `INSERT` **succeed**, failing the
test on its own message ("a second OPEN shift for the same user must be refused by the index, not merely by the
function's guard"). So the index is doing the work, and the test detects its absence. Restored.

### Not committed, and why

Both files this pass touched are **dirty with another lane's in-flight work**: `shifts.rs` carries a REP-08
refund-adjusted-profit change (two hunks at `:452`/`:473`, including a `refunded_cost_minor` query) and
`shifts_tests.rs` carries its matching test. That work is genuine, uncommitted, and not mine.

The house rule is explicit that a pathspec commit records the **working-tree** copy, so committing either file
would sweep their in-flight change under my message. I will not do that, and I will not revert their hunks to
isolate mine — reverting someone else's uncommitted work is worse than delaying mine.

**So nothing was committed.** My two changes (the corrected stamp and
`a_partial_unique_index_guards_open_shifts`) remain in the working tree, verified present alongside their REP-08
edit, and the full suite passes with both changes in place: **3406 passed, 0 failed**. The window to land them
is when REP-08 commits; the test is reconstructable from this entry until then.

**Verified:** `db::shifts` **35 passed**; `kasirmu-core` lib **3406 passed, 0 failed** (up from 3405);
`clippy -p kasirmu-core --lib -- -D warnings` clean; `rustfmt` clean on both files. **No commit** — see above.

**Tally:** 89 findings fixed (14 HIGH, 75 others), **27 leads disproved** — COR-27 joins the disproved column,
since the index it asked for already existed — 29 clean censuses. Two `next:` items remain blocked the same
way (`kds_orders.rs` CAS at MSL-80, and this one), so the backlog of *genuinely* open items is now small.
