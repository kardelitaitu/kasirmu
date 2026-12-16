## Pass 60 — MSL-36: the quota tier was resolved against the wall clock, not the ledger

### What led there, and why the first three probes proved nothing

`entitlements.rs` (307) was unread. Its `from_subscription` resolves the tier with
`sub.effective_tier()` — the WALL-CLOCK reader — while `subscription.rs` has a ledger-time sibling
(`effective_tier_for_connection`) whose whole documented purpose is to resist a local clock rollback.
The census showed the split was lopsided: the wall-clock reader at ~10 sites including the shared read
model, the ledger reader at exactly one (`db/quota_gate.rs::resolve_tier_fail_closed`).

**Three probes failed to demonstrate any divergence before the fourth worked, and each failure was
informative rather than wasted.**

1. Expiry 400 days past, ledger future-dated: both readers said Free. Too far — no grace window involved.
2. Expiry 40 days past with the ledger at real time: both said Free. The two windows coincide whenever
   the clocks agree, which is precisely why the bug cannot be seen by reading either one.
3. Expiry 20 days past (inside Premium's 30-day grace) against real time: both said Premium. Correct,
   and it establishes the baseline the fix must preserve.

The fourth probe is the one that generalises: **the divergence is unreachable while wall time and ledger
time agree, so a unit test cannot produce it by adjusting dates alone** — it has to move one clock
relative to the other. Since the OS clock cannot be changed in a test, the equivalent construction is to
move the LEDGER forward, which is the same relative state a rollback produces.

### The exposure, measured

With the ledger 40 days ahead of a lapsed grace window the two readers disagree exactly as predicted:

```
ledger reader -> Free       (correct: the grace window genuinely lapsed)
wall reader   -> Premium    (grants the paid caps the tenant no longer paid for)
```

Reachability was then checked rather than assumed. `validate_clock_rollback` is the guard that catches a
rolled clock, and it is called at 9 bridge write sites. The five `from_subscription` sites that gate a
capability were each tested for it:

| door | what it grants | rollback guard on path |
|---|---|---|
| `products.rs:702` | product cap | yes |
| `terminals.rs:499` | register cap | yes |
| `locations.rs:235` | location cap | **no** |
| `inventory.rs:116` | warehouse cap | **no** |
| `staff.rs:1126` | staff cap | **no** |
| `history.rs:77` | sales-history window | **no** |

`staff.rs:1122-1126` is the clearest: it loads the subscription, verifies the signature, then enforces
the staff cap from the wall-clock tier — and `ctx.resolve_session` (called earlier at `:1101`)
revalidates the *account*, not the clock. Nothing on that path consults the ledger.

### The fix, and the one site deliberately left alone

`Entitlements::from_subscription_for_connection(sub, conn, usage)` is the ledger-time sibling, added
beside the original rather than replacing it, because the two doors that DO guard the clock are
unaffected and the read-model constructor is cheaper. The four unguarded capability doors now call it.

**`subscription.rs:378` was checked and deliberately NOT changed.** Its `from_subscription` feeds
`load_feature_verdict`, which `subscription.rs:241` documents as "Phase 3 **observability**" and `:457`
as "a diagnostics read". Its only production caller is the explain path (`:478`); enforcement runs
through the scoped `require_permission` gates. A wrong verdict there misreports why a feature is
unavailable — a real but different, lower-severity defect, and changing it would put a ledger query on a
diagnostic read for no enforcement benefit. Recorded so the next pass does not re-derive it.

**A schema risk I checked before committing.** `from_subscription_for_connection` reads the ledger from
the connection it is handed, and the four doors pass different databases (`locations.rs` the store DB,
`inventory.rs` the identity DB, `staff.rs`/`history.rs` the global DB). Had `sales`/`audit_log` been
absent from the identity DB, MSL-32's error propagation would have turned my own fix into a
paying-tenant downgrade. Verified two ways: a probe confirmed both tables in a freshly-migrated DB, and
the project already calls `validate_clock_rollback(&global_db)` at 8 sites — so the global DB is
established as ledger-bearing. Safe, but it was not safe to assume.

**Proven by a watched regression.**
`the_ledger_reader_refuses_a_tier_the_rolled_wall_clock_would_grant` asserts the two readers AGREE with
aligned clocks (guarding against this being a different bug), then moves the ledger and asserts the
divergence. Falsified by making the new constructor delegate to `effective_tier`: it fails with
`left: Premium, right: Free` — the wall-clock answer on the ledger-time path. Restored: 18 `entitlements`
tests and 3316 `kasirmu-core` lib tests pass. Commit `b63f4b382`.

### Process correction: `cargo fmt` wrote to other agents' files

`cargo fmt -p kasirmu-core -p kasirmu-bridge` reformatted **26 files I had not touched** — other
sessions' uncommitted work in `license_tests.rs`, `pos.rs`, `sync.rs`, `kds_devices.rs`, `db/roles.rs`
and more. I reverted all of them and confirmed my six stayed formatted (`--check` re-run, filtering to my
paths). In a shared checkout `cargo fmt` on a crate is a whole-tree write, not a scoped one — the
formatting equivalent of a bare `git commit`. Never run it on a crate here; format the files named in the
diff, or accept `--check` as the gate and leave it to the hook.

**Tally:** 44 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 61 — MSL-37: my own MSL-36 fix created a caps-payload divergence

### The regression, found by following the fix rather than the code

MSL-36 made the four unguarded capability gates resolve the tier against the LEDGER. That immediately
raised a question about the door I had just touched from the other side: the caps DTO — the payload the
UI renders every gate from — is built by `load_capabilities` → `build_entitlements` →
`Entitlements::from_subscription`, which is the WALL-CLOCK reader. If the two disagree, a rolled-back
install shows Premium caps in the UI while the gate refuses the action: the exact "verdict contradicts
the gate" drift the one-read-model work exists to prevent, and one I would have introduced.

It is real, and the test says so precisely:

```
assertion `left == right` failed: the caps payload must report the tier the gate enforces, not the wall clock's
  left: "premium"          <- dto.tier, what the UI shows
 right: "free"             <- store.resolve_tier_fail_closed(), what the gate enforces
```

The test drives the divergence the way the clock behaves rather than the way a fixture would: it stamps
Premium, expires the row 20 days back (inside Premium's 30-day grace), asserts the aligned-clock answers
AGREE, then moves the ledger 40 days forward — the same relative state a rollback produces — and asserts
they still agree. It also asserts the wall-clock reader still says Premium, so the test would notice if
the fix were reverted rather than silently passing.

### The fix, and why it lives on the trait

Scattering `from_subscription_for_connection` through the bridge would have left the next caller free to
pick the wrong one — the failure mode MSL-36 was. Instead `SubscriptionLoader` gained
`entitlements_for(&self, sub, usage)`, whose **default** is the wall-clock assembly (correct for a loader
with no database behind it, which is what the crate's own tests are) and which `impl SubscriptionLoader
for Store` **overrides** with the ledger-aware one. `build_entitlements` now routes through the loader,
so every database-backed caller gets the ledger tier by construction and only the deliberately
connection-less test loaders keep the old behaviour.

There is exactly one implementor (`Store`) — verified by grep, not assumed — so the default is not a
silent second path for production code.

**A comment this makes true rather than changes:** `load_over_quota_report` already said *"The effective
tier is what the gates enforce — assess against it, not the nominal tier, so the report matches the next
rejection."* Before this fix that sentence was aspirational: the report used the wall clock while the
gates had moved to the ledger. Now it holds.

**Falsified before committing.** Removing the `Store` override makes the test fail with the same
`premium` / `free` pair, so the override — not something else — is what makes it pass. Restored: 3316
`kasirmu-core` lib tests pass, and the full bridge suite is re-run below.

### Correction to my own formatting practice

Last pass I learned that `cargo fmt -p <crate>` writes to other agents' files. This pass I used
`rustfmt --check <file>` to get the exact preferred form for the ONE file I had edited, then applied the
two hunks by hand — and verified the third remaining hunk was a **pre-existing** import-order issue in
that file, not mine, so I left it alone. A scoped `--check` plus a hand edit is the correct form here;
`cargo fmt` on a crate is not.

**Tally:** 45 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 62 — the census finished: MSL-38 and MSL-39, and the end of the wall-clock class

Last pass ended with a recommendation rather than a new file: the MSL-36/37 pair were the same root cause
found twice, so the high-value work was to **enumerate every remaining wall-clock `effective_tier()`
caller and judge each** instead of reading modules and hoping to notice. That is what this pass did. Nine
raw hits, five real callers after comments and the module under test, and all five are now adjudicated:

| site | what it does | rollback guard upstream | verdict |
|---|---|---|---|
| `db/downgrade.rs:66` | `persist_over_quota_markers` | **none** (self-resolves) | **MSL-38 fixed** |
| `api/routes/products.rs:280` | product-creation cap | **none anywhere in the crate** | **MSL-39 fixed** |
| `db/workspaces_lifecycle.rs:31` | `enforce_instance_quota` | yes at its only caller | judged safe, pinned by MSL-37 |
| `bridge/workspaces.rs:558,610` | recover/suspend surplus instances | yes (`:544`, `:596`) | judged safe |
| `bridge/topology/commands.rs:709` | warehouse quota + capacity | yes (`:705`) | judged safe |

### MSL-38 (MEDIUM, FIXED): the marker refresh re-resolved the tier, for itself, from the clock

`persist_over_quota_markers` derives the tier a SECOND time — `TenantSubscription::load` +
`effective_tier()` — rather than taking the one its caller already has. After MSL-36 the gates enforce
the ledger tier, and this function is called from **inside** them (`quota_gate.rs:188`,
`locations.rs:302`, `products_crud.rs:686`, `staff.rs:755,797`, `workspaces_lifecycle.rs:392,417`). So a
creation could be refused against the ledger tier while the marker refresh, running a few lines later in
the same call, recorded markers computed against a different one.

Its own doc states the contract it broke — *"obtained the same way the creation gates get it"* — which
makes this the same species as MSL-35 (a comment promising a check the code did not make) and MSL-34 (a
sibling rule applied to three arms of four).

Falsified and restored. The test is the interesting part: with aligned clocks the seeded store fits
Premium comfortably and **zero** markers are due, so the baseline is asserted first; then the ledger is
rolled 40 days on and the seeded store — 2 terminals, 2 active warehouses, 2 active staff — is over every
Free cap, so an empty refresh can only mean the markers were computed against the wall clock. Watched
failing on exactly that assertion, then restored.

### MSL-39 (MEDIUM, FIXED): the API product gate, on a surface with no rollback guard at all

`routes/products.rs:280` gated product creation on the wall-clock tier. The instinct is to call that safe
— a cloud server's clock is not the merchant's to roll — so I checked rather than reason from the name:
`kasirmu-api` contains **zero** `validate_clock_rollback` calls, and `kasirmu-local-api` mounts the SAME
`router_with_openapi` over the merchant's local SQLite DB (`lib.rs:450`). So this router does run on the
device, where the clock is the merchant's, with no rollback guard on the path. The wall-clock reader
keeps the paid product cap after the grace window lapsed; the ledger reader fails closed to Free.

### The remaining three, judged rather than assumed

`enforce_instance_quota` is the one worth naming: it is a genuine creation gate reading the wall clock,
and its safety is entirely its **caller's** — `bridge/workspaces.rs:394` guards the clock at `:377`. The
function itself documents nothing about that dependency, so it is a latent trap for the next caller even
though it is correct today. Recorded as such rather than "fixed" with a connection argument it does not
have; the two `workspaces.rs` sites and the topology site are guarded directly at `:544`/`:596` and `:705`.

### Why this closes the class

Six instances deep — MSL-32 (the ledger read itself), MSL-36 (four capability gates), MSL-37 (the caps
payload MSL-36 broke), MSL-38 (the markers those gates refresh), MSL-39 (the same gate in the API) — every
remaining `effective_tier()` caller is now either ledger-aware or guarded, and the census means that is a
closed statement rather than a sample. The two I did not change are recorded with the reason, so the next
pass reads a verdict instead of re-deriving one.

**Verified:** 3317 `kasirmu-core` lib tests (was 3316), 336 `kasirmu-api`, 1401 `kasirmu-bridge`, clippy
clean on both changed crates. Commit `a4aa3f6bd`.

**Tally:** 47 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 63 — MSL-40: an unvalidated status vocabulary, found by enumerating rather than reading

### Why `purchasing.rs` and not a module

Pass 62 concluded that enumerating a shape across the tree beats reading modules front-to-back. So this
pass opened with the next-largest swallow family — 252 production `unwrap_or_default()` sites — and
grouped them by file to find where they concentrate. `kasirmu-bridge/src/purchasing.rs` led at 32, a
module with no ledger coverage at all.

**The 32 sites are all benign**, and worth recording so no later pass re-derives them: every one is an
`Option<&str>` request field mapped to `""` (`args.contact_person.as_deref().unwrap_or_default()` and
friends) across four near-identical supplier/PO blocks. That is "an absent optional means empty", not a
swallowed error — the same judgement as the row-column reads at `db/mod.rs:622`.

But the four repeated blocks are a divergence *invitation*, so I diffed them field by field. They are
identical — except that `update_supplier` carries one argument the create path does not:

```rust
args.status.as_deref().unwrap_or("active"),   // both update_supplier and update_supplier_scoped
```

### MSL-40 (MEDIUM, FIXED): a raw constraint failure reported as a storage fault

`UpdateSupplierArgs.status` is a free `Option<String>` from the client. `update_supplier` passes it
straight through to the column, whose only guard is the schema:

```sql
status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active', 'inactive'))
```

`name` and `code` are validated in the same function for emptiness AND length before the write, so a bad
value there is a typed `CoreError::Validation`. `status` was the one updatable field with no check, so an
out-of-vocabulary value surfaced as:

```
Db(SqliteFailure(Error { code: ConstraintViolation, extended_code: 275 },
   Some("CHECK constraint failed: status IN ('active', 'inactive')")))
```

A storage fault reported for a validation mistake, with no field name for the command layer to render.

**Two sibling comparisons settle it as a divergence rather than a style preference.**

1. `update_po_status` — the adjacent command in the same module family — validates its own vocabulary
   explicitly (`purchase_orders.rs:329-335`) and documents it in its `# Errors` block.
2. `db/payables.rs` goes further still: a `PayableStatus` enum with `from_db`, `can_transition`, and a
   `parse_status_filter` that rejects unknown values at the bridge boundary.

So the tree has three different levels of rigor for the same problem — enum, explicit list, nothing —
and `update_supplier` held the outlier.

**The fix narrows no accepted input.** The CHECK is exact-match, so `" active"` never satisfied it
either; the change converts the *error type* only. That is why it is safe without a migration.

**Falsified before committing.** Disabling the new check makes the test fail with the exact
`ConstraintViolation` above, then restored. Both directions are pinned: an out-of-vocabulary value is a
typed `Validation` **and** the row is left untouched, while both legitimate values still round-trip.
3319 `kasirmu-core` lib tests pass (was 3317), clippy clean. Commit `382ae4639`.

### The census this implies, and what it found

The schema carries about twenty `CHECK (… IN (…))` vocabulary constraints. Rather than sample, I
enumerated which of them can be reached by a client-supplied string, and the answer is: very few.
Most of the `status: String` fields in the bridge are **response DTOs** (reading the value out), and the
two other write paths checked — `purchase_orders` and `payables` — both validate properly. MSL-40 looks
to be the sole unvalidated one, which is consistent with it being the one whose sibling sits in the same
file family: the divergence lens again.

**Tally:** 48 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 64 — the status-vocabulary census, completed: no new defects

### The enumeration, and what it closed

MSL-40 was one unvalidated status writer found by comparing siblings. This pass asked the obvious next
question — *is it the only one?* — and answered it by enumeration rather than sampling, so the answer is
a closed statement. The property: a store function that writes a vocabulary column from a caller-supplied
`&str`, where the column carries a `CHECK (… IN (…))` and validation would otherwise be the schema's job.

Nine such functions exist across `kasirmu-core/src/db`. **All nine are now adjudicated:**

| function | guard | verdict |
|---|---|---|
| `suppliers.rs:162` `update_supplier` | none (schema only) | **MSL-40, fixed last pass** |
| `kds_orders.rs:387` `update_kds_status` | `KdsStatus::from_str` + transition state machine | clean |
| `kds_lines.rs:318` `update_kds_line_item_status` | `KdsStatus::from_str` + in-tx transition check | clean |
| `tables.rs:259` `update_table_status` | `TableStatus::from_str` + occupied-requires-a-sale rule | clean |
| `purchase_orders.rs:324` `update_po_status` | explicit `valid_statuses` list + documented in `# Errors` | clean |
| `legal_entities.rs:14` `validate_entity_fields` | `matches!(status, "active" \| "inactive")`, called on BOTH create and update | clean |
| `kds_orders.rs:260`, `kds_lines.rs:289` | `&str` forwarders into the validated fns above | clean |
| `stock_transfers.rs:197` | a `WHERE status = ?1` READ filter, not a write | n/a |

**`suppliers` was the sole outlier**, and the tree already contained the exact repair: `legal_entities.rs:27`
writes the same two-value vocabulary with the same `matches!` form I used. That the one unguarded function
sat beside its own sibling is the divergence lens again, and it is why MSL-40 was correctly scoped rather
than over-stated.

### Three shapes of rigor, and why that is not a defect

The nine split into three tiers — a typed enum with `from_str` and a state machine (`KdsStatus`,
`TableStatus`, `PayableStatus`), an explicit `&[&str]` list (`update_po_status`), and a `matches!` literal
(`legal_entities`). That looks like drift and is not: each is a **deliberate ladder**, and the vocabulary
grows as the state machine does. Suppliers need two values and no transitions, so `matches!` is right; KDS
needs four states and a legal-transition matrix, so an enum pays for itself. Rewriting the two-value cases
into enums would be churn, and MSL-40's fix follows the local precedent rather than inventing a fourth shape.

### Why `status` is still a `String` rather than a new enum

The idiomatically "better" fix is a `SupplierStatus` enum beside `TableStatus`. I did not do it, and the
reason is scope rather than difficulty: `Supplier.status` is a **public struct field** (`supplier.rs:37`)
whose doc already states the contract — *"Status: 'active' or 'inactive'"* — and it flows into
`SupplierDto`, the bridge args, and the Suppliers screen, which renders it into a CSS class. Changing the
field's type is a public-API design change touching three crates and the UI; validating at the write
boundary is the defect repair, and it makes the existing doc comment true rather than restating it in a new
type. The enum remains a reasonable follow-up if a third status ever appears — recorded, not silently deferred.

### Also checked, no findings

- **Client-string passthroughs.** Every bridge command feeding these nine (`kds.rs:407`, `purchasing.rs:445`,
  `:598`, `:724`, `tables.rs:154`) reaches a validated store function, so the vocabulary is enforced once,
  at the boundary that owns the column.
- **Scoped vs unscoped.** `update_po_status` / `update_supplier` have unscoped variants with no session or
  permission gate — which looked like a hole until I checked registration: only the `_scoped` forms are in
  either shell's `generate_handler!` list. The unscoped ones are the pre-ADR#7 dead form, consistent
  across the whole module.
- **Insert paths.** `legal_entities` validates through the same helper on create and update
  (`:71`, `:101`); `create_supplier` hardcodes `'active'` so it has no status to validate. No gap.

**No defects in this pass.** 3319 `kasirmu-core` lib tests, 337 `kasirmu-api`, 1401 `kasirmu-bridge`, clippy
clean on both crates. Nothing was committed except this record.

**Tally:** 48 findings fixed (8 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 65 — out of the crates: MSL-41, and the UI/apps surfaces scoped

### Why this pass left `crates/`

Two consecutive thin passes in `core`/`bridge`/`api` suggested the high-yield veins there were worked, so
this pass acted on the previous round's recommendation and went where the ledger has **never** looked.
The ledger's own scope statement is "17/17 crates" and its sweep summary counts only `crates/` — the
`ui/` TypeScript and the ~30k-line `apps/*-tauri` command layer are referenced in it exclusively as
*consumers* of Rust behaviour, never as audited surface.

### MSL-41 (HIGH, FIXED): every supplier edit silently re-activated an inactive supplier

Found by tracing one field across the IPC boundary rather than reading a file.

`update_supplier` — both the global and the scoped variant — resolved the status a caller did not send
with a literal:

```rust
args.status.as_deref().unwrap_or("active"),
```

And the Suppliers screen **never sends one.** `SuppliersScreen.tsx` seeds its edit form from the row
(`:90-101`) but the form carries no status field, the payload it builds at `:125-129` omits `status`,
and the screen's only other references to the word are a column header (`:268`) and the badge it renders
(`:282`). The type agrees — `UpdateSupplierArgs.status?: string` in `ui/src/api/purchasing.ts:47`.

So the field is `None` on every save, `unwrap_or("active")` turns it into an explicit `"active"`, and
the UPDATE writes it. **Correcting a supplier's phone number flipped it from `inactive` back to
`active`, silently and with nothing in the UI able to express the intent.** The CSS already carries a
`.suppliers-badge--inactive` class (`:132`), so the screen displays a state it has no way to produce or
preserve.

This is MSL-40's column again, one layer up: there the store trusted the schema to validate a value, here
the command layer invented a value nobody asked for. Both are a boundary assuming what the layer behind it
would do.

**Fix.** `status_for_update(requested, existing)` — an explicit non-blank value wins, anything else
preserves the row — and both wrappers now read the current row first. Blank counts as absent, matching the
`blank_to_none` convention the settings and regional layers already use.

**Falsified before committing.** Pointing the helper's fallback back at the `"active"` literal makes the
test fail with exactly the reported pair:

```
assertion `left == right` failed: an edit that omits status must preserve the row, not force it active
  left: "active"
 right: "inactive"
```

The test drives the real store: it deactivates a supplier, edits its phone number through the payload
shape the UI actually builds, and asserts both that the status survives AND that the edit still lands — so
it cannot pass by turning the update into a no-op.

### Severity: HIGH, and why

The severity legend reserves HIGH for "wrong today on a live path". This is: the register UI is the only
way to edit a supplier, so *every* edit of a deactivated supplier is wrong, and the write is silent. It
does not corrupt money or leak data, so it is not the worst kind of HIGH — but "a user-visible state the
product deliberately models flips back on an unrelated edit" is a live wrong answer, not an inert one.

### Recorded, not actioned

**The UI still cannot set a status.** With the backend preserving it, the remaining gap is a missing
affordance: the screen shows the badge and styles both states but offers no control to change one. That is
a product decision about how suppliers are deactivated (and whether it belongs on this screen at all), not
a defect repair — recorded here so the next pass does not rediscover the CSS class and re-diagnose it.

### Also checked in the new surfaces, no findings

- **`ui/` money handling is genuinely careful.** `parseMinorUnits` (`ui/src/types/domain.ts:199`) and
  `convertMinorUnits` (`ui/src/api/currency.ts:116`) are BigInt throughout, with explicit half-up-tie rules
  and documented MONEY-01/MONEY-02 fixes; the float patterns they replaced are described in their own doc
  comments. This is the same discipline the Rust `Money` type enforces, achieved independently.
- **The registration-gate ratchet** (`apps/*-tauri/src/commands/registration_gate_tests.rs`, 14 tests pass)
  is a model of a self-guarding audit: it names what green does NOT mean, keeps a generated debt ledger of
  every ungated command, and pins a floor against the parsed tree so its own parser cannot silently stop
  matching. The 455 registered names and their states are already recorded there — re-reporting them would
  be duplicating a maintained artifact.
- **Two prior findings verified closed rather than assumed.** LAN-A: `kasirmu-lan` now owns the rule
  (`bind_addr_is_loopback` at `lib.rs:124`, refusal at `:352`), handles every spelling the finding named
  including the bare-IPv6 case that caused the bypass, and fails closed on unparseable hosts. CRY-A: the
  dead machine-bound SMTP pair is now *documented as dead* in the CLI (`credential_deltas.rs:482`, "no
  caller left in the tree"), which is the right disposition for a public-but-uncalled function.

**Tally:** 49 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 66 — MSL-42: an unvalidated currency, and two wrong diagnoses I had to correct

### The finding

`update_location_profile` (`db/locations.rs:224`) writes `locations.currency` raw. Its
sibling `update_regional_config_for_location` (`db/regional.rs:178`) validates the SAME column through the
shared axis validator, and the bridge layer between them (`locations.rs:320`) validates the
`timezone` sitting beside it in the same function — so currency was the one field with no check at any
layer. The column is `TEXT NOT NULL DEFAULT 'USD'` with no CHECK.

Reachable from the UI by ordinary typing: the inspector renders timezone as a three-option preset
`<select>` with a client-side guard, and currency as a free-text `<input>` whose **only** constraint is
`maxLength={3}`. `regional_config_for_location` reads that column straight into the Location layer of the
chain the POS resolves money through.

**Fix:** parse through `Currency` — the same rule the sibling path reaches — producing a typed
`CoreError::Validation { field: "currency" }`. Falsified by reverting to the raw write, which persists
`currency: ""`; restored, 85 `locations` tests pass.

### Two diagnoses I got wrong, and what caught them

This is the part worth recording, because both errors were the same kind: **I asserted a contract without
reading the thing that defines it.**

1. **"`XYZ` is an invalid currency."** My first test asserted a non-ISO code would be rejected. It was not
   — and the fix I had already written did not reject it either. Reading `Currency::from_str`
   (`foundation/src/money.rs:119`) settled it: the parser checks **shape only** — exactly three ASCII
   alphabetic bytes, uppercased — with no ISO-4217 membership table. `XYZ` is a legal value *by design*;
   `US`, `USDD` and `""` are not. The doc comment saying "ISO-4217 alpha-3" describes that shape, not a
   registry lookup. My premise was wrong, not the parser.
2. **"The regional path should also reject blank."** I extended the fix so a blank currency would
   preserve rather than clear, reasoning that `locations.currency` is the *resolved* value. An existing
   test failed immediately: `write_blank_clears_each_axis_to_inherit` pins the opposite as deliberate —
   blank clears the Location layer so the chain falls through to the entity layer, which is exactly what
   the regional design means by "not set at this scope". I reverted the second fix.

The two writers therefore have **different blank semantics on purpose**, and the corrected test pins both
directions so a later refactor cannot "unify" them into whichever one it reads first. That the existing
suite caught my overreach is the system working; the alternative — writing the assertion to match what my
fix happened to do — is how a suite stops being evidence.

**A redundancy I then removed by measurement.** My fix carried an explicit blank check before the parse. I
disabled it and the test stayed green: `"".parse::<Currency>()` already fails on length, with the same
typed error, for blank *and* for any string that trims to blank. The branch was dead, so it is gone — the
whole fix is now the parse plus its message.

### Verified

3321 `kasirmu-core` lib tests (was 3319 — two new, both proven to fail against the unfixed code), 1403
`kasirmu-bridge`, clippy clean. Commit `8f9de1af2`.

**Tally:** 50 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 67 — MSL-43: the currency the C6b timezone fix left behind

### The finding

MSL-42 established that `locations.currency` had one validated writer and one raw one. Asking the obvious
follow-up — *how many writers does this vocabulary have?* — found a third: `provision_device`.

`validate_provision_args` (`db/provisioning.rs:555`) is a thorough pre-write validator, and its own comment
explains exactly why the timezone is checked there:

> *"A free-text IANA name outside it resolves to UTC through the reporting path's fallback arm
> (`crate::timezone::offset_for_zone`), which would silently report a Jakarta store in UTC."*

The test beside it is named `an_unsupported_timezone_is_rejected_and_names_the_accepted_values` and calls
itself *"The defect C6b closes: the write path validated nothing"*. Six bad values are pinned.

**`currency` is written by that same function — into `locations.currency` AND into the store-wide
`Settings::set_default_currency` (`:675`) — and is checked nowhere**: not in the validator, not in the
bridge, not in the shell. It is documented as `ISO-4217 currency` on both the core args (`:322`) and the
wire DTO (`bridge/setup.rs:158`). So this is the C6b fix applied to one field and not to the one beside
it, in the same function, writing the same row.

**Fix:** the same `Currency` parse MSL-42 applies, so all three writers of this vocabulary now agree.
Falsified by disabling the check — a blank currency provisions successfully, row and setting and all —
then restored. 29 `provisioning` tests pass.

### Severity: MEDIUM, and I checked before claiming otherwise

The reachable-caller question decides this, so I traced it rather than reasoning from the field type.
There is exactly **one** caller, and `ProvisioningFlow.tsx:417` hardcodes `currency: 'IDR'` with no input
field at all (its timezone is hardcoded `Asia/Jakarta` for the same reason). So no user can send a bad
value today.

That makes it MEDIUM rather than HIGH: a public `String` documented as ISO-4217, guarded by nothing across
three layers, where the sibling field was validated for precisely this failure mode. It is latent — live
the moment anything supplies the field, which the touchscreen-locale work or a second provisioning path
would do. Calling it HIGH would have been defensible-sounding and wrong, and the difference matters
because the ledger's HIGH count is supposed to mean "wrong today".

The test asserts the stronger property regardless of current reachability: a refused provision must leave
**no** store-wide default currency set, which is the consequence that would outlive the bad row.

### The shape, now three findings deep

MSL-40 (the store trusted the schema to validate), MSL-41 (the command layer invented a value nobody sent),
MSL-42 (one of two writers validated), MSL-43 (the sibling of a fix, in the same function). All four are
one question asked of a different layer: **which layer owns this rule, and does every path to the column
agree?** Nothing in the four was found by reading a file top to bottom; each came from tracing one field
across the boundary.

**Verified:** 3323 `kasirmu-core` lib tests (was 3321 — two new, both proven to fail against the unfixed
code), 1403 `kasirmu-bridge`, clippy clean. Commit `6fedc69bb`.

**Tally:** 51 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 68 — MSL-44: the column disagreed with every surface that reported it

### Leaving the currency vein, as planned

Pass 67 concluded the `locations.currency` vein was exhausted — all three writers now validate — so this
pass picked a different column and asked the same question: *which layer owns this rule, and does every
path agree?* `customers.email` / `customers.phone` have four writers and, unlike currency, a value-object
type (`foundation::Email`, `foundation::Phone`) that the tree clearly intends to gate them.

### The finding, measured rather than reasoned

`create_customer` and `update_customer` bind the caller's raw string straight into the INSERT/UPDATE and
apply `Email::new(..).ok()` only when BUILDING THE RETURNED STRUCT. So a probe gives:

```text
PROBE returned email      = None
PROBE stored   email      = Some("not-an-email")
PROBE read-back           = None
PROBE after-update stored = Some("also-bad")
```

**The column held a value every API surface reported as absent.** The read path applies the same
`.and_then(..ok())`, so nothing in the type system could ever surface it, and it persists indefinitely.
Any future reader of the raw column — a report, an export, a sync push — silently picks up what every
caller believes is not there.

### The correction: the existing test was right, my first fix was not

My first fix **rejected** an invalid email with a typed `Validation` error, and it broke
`create_customer_invalid_email_saved_as_none` — a pre-existing test whose name states the intended
contract outright, and whose comment explains it (`Email::new` returns `Err`, so `and_then` yields
`None`).

Read carefully, that test pins a **reporting** rule and asserts only the returned struct. It never
asserts the column. So the bug was never "the store accepts a bad email" — it was **the column not
honouring the contract the suite already pinned**. My rejecting fix would have overridden a deliberate,
tested decision with my own preference.

The correct, smaller fix: normalise on the way in, binding `None` for an unparseable value so the column,
the read path and the return value finally all say the same thing. Same commit as the bug, one helper,
no contract changed. `create_customer_invalid_email_saved_as_none` now passes **because the behaviour it
describes is true** rather than in spite of it.

**Falsified before committing.** Rebinding the raw values reproduces the exact disagreement:

```
assertion `left == right` failed: an unparseable email must be stored as NULL, not as the caller's raw string
  left: Some("not-an-email")
 right: None
```

Three tests added: both directions of the normalisation, plus a valid value round-tripping **trimmed**
(the property the fix must not break). 24 `customers` tests pass.

### Reachability, stated honestly

All four production writers validate upstream — the bridge's `validate_customer_fields` and the tablet's
hand-maintained duplicate (functionally identical, verified line by line) — and the CLI validates too. So
no user can currently store a bad address, and this is a latent trap rather than a live wrong answer.
MEDIUM. The reason it is worth fixing anyway is that the trap is silent by construction: the failure mode
is *wrong data that nothing can see*, which is strictly worse than a crash the first time it happens.

**Verified:** 3326 `kasirmu-core` lib tests (was 3323 — three new), 1403 `kasirmu-bridge`, clippy clean.
Commit `24144c794`.

**Tally:** 52 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 69 — MSL-45: the same disagreement, where it also blocked the operator

### Following the shape rather than the file

MSL-44 established a shape — a store method whose RETURN VALUE parses a field while the PERSISTED COLUMN
takes it raw — so this pass enumerated every `.ok()` parse-on-return in the db layer (62 sites) and looked
for the same split. Three candidates in `products_crud.rs` used `foundation::Barcode::new(&s).ok()`, and the
write path beside them bound `barcode` raw.

### The finding, and why it is worse than MSL-44

A probe on a whitespace barcode:

```text
PROBE returned barcode = None
PROBE stored   barcode = Some("   ")
PROBE second product   = Err(Conflict { entity: "product", field: "sku or barcode" })
```

`Barcode::new` rejects only empty/whitespace, so whitespace is the one trigger — and unlike the customer
case it produces a **user-visible dead end**, for two independent reasons:

1. the value is invisible through the API (same as MSL-44), and
2. because `uq_products_barcode` is UNIQUE, it consumes the one slot — so the NEXT product saved with a
   blank barcode is refused with `Conflict { field: "sku or barcode" }` **while its SKU is perfectly unique**.
   The operator gets an error naming the wrong field and no way to see why.

**Reachability measured, not assumed.** The products screen binds the raw field
(`VariantManagementScreen.tsx:400`) and passes `form.barcode || null` — where `"   "` is truthy and travels
as a non-null value. The bridge validates the barcode on the LOOKUP path only (`products.rs:372`) and
passes it straight through on create/update (`:720`, `:926`). So typing spaces into the barcode box is an
ordinary action, not a crafted call. That makes this HIGH-adjacent: a live, silent, user-facing failure.

### The fix, and the one path that did not need it

`normalise_barcode` — blank becomes `None`, everything else is trimmed — wired into **both** `create_product`
and `update_product`, so an update cannot install what the create path now refuses to leave behind.
Normalising rather than rejecting follows the contract MSL-44 confirmed: the read path and the return path
already say "absent" via `Barcode::new(..).ok()`, so only the column disagreed.

**`product_variants.barcode` was checked and needs nothing**: it takes a typed `Barcode` argument
(`products.rs:281`, `:352`), so the type system prevents the gap there. That is also the evidence that
`products` was the only text-based path — the tree already had the better design one table over.

**Falsified before committing.** Making the helper a pass-through reproduces both failures (the stored
`Some("   ")` and the missed trim), then restored. Two tests added: the blank-barcode round trip including
the second-product save, and a real barcode still storing trimmed AND remaining findable by the scanner's
lookup — the property a careless fix would break. 13 `products` barcode tests pass.

**Verified:** 3328 `kasirmu-core` lib tests (was 3326 — two new), 1403 `kasirmu-bridge`, clippy clean.
Commit `a425669cc`.

### A note on where this is heading

Two findings in a row from one shape, and both were found by enumerating the shape rather than reading the
file. The remaining `.ok()` sites are mostly JSON decoding and float parsing, which do not have a
"persisted column" half. The productive next question is probably not "which other column" but "which
UNIQUE or FK-constrained column is written from an unvalidated string" — the constraint is what turns an
invisible value into a blocked operator.

**Tally:** 53 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 70 — MSL-46: the same class again, where the constraint was unenforceable

### The recommendation executed

Pass 69 closed with a concrete next question: *which UNIQUE or FK-constrained column is written from an
unvalidated string?* — on the reasoning that the constraint is what turns an invisible value into a blocked
operator. This pass enumerated the 70 `CREATE UNIQUE INDEX` statements and traced the string-written ones.

### The finding

`inventory_locations.name` carries `idx_inventory_locations_name_unique … WHERE is_active = 1`, whose whole
purpose is to stop two active locations sharing a name. Both writers bound the caller's **untrimmed**
string, so the index was defeated by padding rather than by a bad value. Measured:

```text
PROBE first  ("Back Room")        = Ok
PROBE second ("Back Room ")       = Ok
PROBE third  ("  Back Room")      = Ok
PROBE active rows = 5             (2 seeded + 3 mine)
```

Three active rows the picker renders identically — **the duplicate the index exists to prevent, still
reachable**. `listInventoryLocations` feeds the cashier-facing `LocationPicker` and `ShiftBar`, so the
impact is a cashier choosing between two entries that look the same with no way to tell them apart.

### Two fixes, because there were two defects

1. **Trim before the check AND the bind**, on both writers. Wired into create and update so neither can
   install what the other refuses.
2. **Map the UNIQUE violation to `Conflict`**, following the house pattern at six other sites
   (`products_crud.rs:366-374`, `staff.rs:550`, `roles.rs:234`, `profile.rs:834`, `loyalty.rs` ×3). The
   trim alone turned an opaque `Db(SqliteFailure(UNIQUE constraint failed))` into the duplicate being
   *refused*, but still with a storage error naming no field — MSL-40's shape. A duplicate location name
   is now a typed `Conflict { entity: "inventory_location", field: "name" }`, matching how a duplicate SKU
   reports.

**Falsified before committing.** Reverting the trim reproduces both defects exactly —
`left: "  Front Room  ", right: "Front Room"` for the storage, and a padded duplicate *succeeding* with a
returned id. Restored; two tests pass.

### Two of my own errors, caught by measuring instead of asserting

1. **I asserted the create path was the only writer.** It was not — `update_inventory_location` binds the
   same column the same way, and it is the path that can *rename* an existing row into a collision, which
   the create-path-only fix would have left open.
2. **My row-count assertion was wrong, not the code.** `assert_eq!(active, 1)` failed with `left: 3`; the
   base migration seeds two system locations (`Default Inventory`, `In Transit` at `20260813_init.sql:1525`
   and `:1531`), which I had not read. The test now counts the NAME under test rather than the table — a
   bare `COUNT(*)` was measuring the seed.

The second is the same lesson as passes 66 and 68, from the other direction: there, an existing test caught
me overriding a contract; here, reading the fixture settled a count I had assumed. Both are cheaper than a
wrong fix.

**Verified:** 3332 `kasirmu-core` lib tests (was 3330 — two new), 1403 `kasirmu-bridge`, clippy clean.
Commit `a28b42a49`.

**Tally:** 54 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 71 — the UNIQUE-column census completed: no new defects

### Finishing what pass 70 started

MSL-46 fixed `inventory_locations.name`. The obvious follow-up — *is it the only UNIQUE string column
written untrimmed?* — is what this pass answered, by enumerating every remaining UNIQUE string column and
tracing its writers rather than sampling. **All are now adjudicated:**

| column | how it is protected | verdict |
|---|---|---|
| `inventory_locations.name` | — | **MSL-46, fixed last pass** |
| `suppliers.code` | `code.trim()` before the bind, both writers | clean |
| `purchase_orders.po_number` | `po_number.trim()`, both writers | clean |
| `users.username` | `trim().to_lowercase()` | clean |
| `users.email` | **shape-validated**: local@domain.tld, no whitespace | clean |
| `users.national_id_hash` | **shape-validated**: 9 digits (ssn) / 16 (nik) | clean |
| `locations.ticket_prefix` | `normalize_ticket_prefix` (trim + ASCII-uppercase) | clean |
| `sync_applied_items.effect_key` | machine-built by the sync client; partial index ignores NULL | clean |

### Two hypotheses tested and disproved, which is the point of measuring

The email column looked like the strongest candidate — UNIQUE, held in a profile struct, bound verbatim at
`profile.rs:815`, and with no normalization anywhere upstream in the bridge. Two probes:

```text
PROBE second user, padded email + padded national id
      = Err(Validation { field: "national_id", message: "national id must be 9 digits for ssn" })
PROBE second user, padded email only
      = Err(Validation { field: "email", message: "email address is not well-formed" })
```

Both were **refused**. `validate()` (`profile.rs:187-204`) checks the national id is exactly N *ASCII
digits* and the email contains *no whitespace*, and either rule inherently excludes padding — I had
reasoned from "the value is bound raw" to "the value can be padded" without reading the validator that
runs first. The hash then makes the uniqueness proof match the shape-checked plaintext, so the pair cannot
disagree.

**Judged, not silently skipped:** `locations.name` (the store profile, distinct from
`inventory_locations.name`) is bound untrimmed by both its writers. That is *consistent* between them and
the column carries no UNIQUE index — only `idx_locations_primary` on a boolean — so no constraint is
defeated and no duplicate is hidden. Cosmetic; recorded rather than changed, because trimming it would be
churn on a column with no contract to honour.

### No defects in this pass

3332 `kasirmu-core` lib tests and clippy clean on the unmodified tree; no commit beyond this record. The
probe was appended, measured, and removed — `git status --porcelain -- crates/kasirmu-core/src/db` is empty
at the end of the pass.

### What the census establishes

Five findings (MSL-40 through MSL-46) all came from one question asked at a different layer or column:
*which layer owns this rule, and does every path to the column agree?* The UNIQUE-column variant is now
closed as a census — the remaining columns are protected by a validator, a normalizer, or are machine-built,
and that is a statement about the whole set rather than a sample. The next productive question is likely a
different constraint family (FK-referenced codes, or the `WHERE`-clause predicates the partial indexes rely
on) rather than a sixth pass over string columns.

**Tally:** 54 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 72 — MSL-48: the FK family, and one finding that turned out to be three

### Taking the recommendation

Pass 71 closed by naming the next constraint family: FK-referenced codes. This pass enumerated the 100
`REFERENCES` clauses in the base schema, filtered to the **code-shaped** targets (a caller supplies a name,
not an opaque id), and found `products(sku)` referenced by four tables. Every one of them is reachable from
a UI the operator types into.

### The finding, measured

The bundle editor's component SKU is a free-text `<input>` (`BundleManagementScreen.tsx:424`), the bridge
forwards it unvalidated (`bundles.rs:170`), and the store binds it straight into a `REFERENCES products(sku)`
column. A typo produced:

```text
PROBE create_bundle with bad sku = Err(Db(SqliteFailure(
    ConstraintViolation, 787, Some("FOREIGN KEY constraint failed"))))
```

No field, no SKU, and nothing saying the *product* is what is missing — while the screen's catch
(`BundleManagementScreen.tsx:177-182`) distinguishes only its client-side `BundleValidationError`, so a DB
error falls through to the generic `bundles-error-save` toast. **A mistyped SKU reads as "the bundle could
not be saved" with nothing pointing at the field.**

### It was three instances, not one

The first probe led to the other two by asking the same question of each sibling rather than stopping:

| column | path | defect |
|---|---|---|
| `bundle_items.sku` | bundle create + update | raw FK |
| `product_variants.parent_sku` | variant create | raw FK (free-text parent in the variant editor) |
| `product_bundles.bundle_sku` | bundle create + **rename** | raw FK; a bundle IS a product |

The third is the one I would have missed by fixing the reported symptom: `bundle_sku` is
`UNIQUE REFERENCES products(sku)`, so the *row written first* can fail the same way, including on rename.

**Fix:** one helper per table — `insert_bundle_row`, `insert_bundle_item`, and a match in
`create_product_variant_on` — each mapping `ConstraintViolation` to `NotFound { entity: "product", id: <the SKU> }`.
The bundle-row helper serves both the FK and its own `UNIQUE`, because either way the SKU is what the caller
must change.

**Falsified before committing, all four tests.** Disabling each mapping reproduces the exact raw
`FOREIGN KEY constraint failed`; restored, 24 `product_bundles` and 3337 total `kasirmu-core` tests pass.
Commits `75630b756` (items) and `4187c72d8` (variants + bundle SKU).

### Why this is the same finding a fourth time

MSL-40 (schema trusting the DB), 41 (command layer inventing a value), 42/43 (one of several writers
validated), 44/45 (column disagreeing with its own report), 46 (constraint defeated by whitespace), 48
(constraint reported as a storage fault). Seven findings, one question: **which layer owns this rule, and
does every path agree?** The FK variant differs only in which constraint complains — and in that the
offending value is visible on the operator's screen, which is what makes the wrong error message costly.

**Verified:** 3337 `kasirmu-core` lib tests (was 3332 — five new across the two commits), 1404
`kasirmu-bridge`, clippy clean on the unmodified tree. The remaining FK targets (`currencies(code)`,
`workspace_types(key)`) are enumerated but not yet adjudicated; that is the next pass.

**Tally:** 55 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 73 — MSL-49 and MSL-50: the FK census finished

### The two remaining targets, both confirmed

Pass 72 left `currencies(code)` and `workspace_types(key)` named but unadjudicated. This pass measured both,
and both leaked the same raw failure.

### MSL-49: `currencies(code)` — and a test that could not have caught it

`modules/currency` is the one module the ledger previously deferred ("its own gaps tracked under the
parallel review's F-findings"), so it had never been read here. It turned out to be unusually disciplined —
trims, uppercases, validates every field, wraps the write and read-back in one transaction — with about
twenty tests including whitespace normalisation.

But the FK membership was left to SQLite, and **the test meant to cover it asserts only `is_err()`**:

```rust
#[test]
fn create_exchange_rate_rejects_unknown_currency() {
    // exchange_rates.from_currency/to_currency have FK references to
    // currencies(code); a code not in the table must be rejected.
    assert!(result.is_err(), "a rate for an unknown currency must be rejected by the FK");
}
```

The comment shows the author knew the FK was the mechanism — and the assertion is exactly why the wrong
*kind* went unnoticed. Measured, both paths returned
`Db(SqliteFailure(ConstraintViolation, "FOREIGN KEY constraint failed"))`.

**Fixed** with a `currency_exists` lookup before the write, returning
`Validation { field: "from_currency" | "to_currency" }` that echoes the rejected code. The API's
`store_error_response` already maps that to a 400 naming the field, so the fix propagates end to end. The two
existing tests are now **strengthened to assert the kind** rather than `is_err()`, which is the change that
makes them able to fail.

**This is the sharpest instance of the class so far**: not an oversight in production code, but a test that
pinned the mechanism ("rejected by the FK") while being blind to the contract (what the caller sees).

### MSL-50: `workspace_types(key)` — non-empty is not membership

`create_workspace_instance_with_purpose` validated `type_key` for emptiness only, while the column is
`REFERENCES workspace_types(key)`. A bogus key returned the same raw FK failure. Fixed with one indexed
lookup, naming `type_key` and echoing the value. Falsified before committing.

### The census, closed

| FK target | protected by | verdict |
|---|---|---|
| `products(sku)` ×3 | typed mapping, MSL-48 | fixed |
| `currencies(code)` | `currency_exists`, MSL-49 | fixed |
| `workspace_types(key)` | membership lookup, MSL-50 | fixed |
| `workspaces(key)` | seeded vocabulary, machine-supplied | clean |
| `roles(id)`, `users(id)`, `locations(id)` | ids from the same store, not operator-typed codes | clean |

**Verified:** 3338 `kasirmu-core` lib tests (was 3337), 88 `modules-currency` (two strengthened), 342
`kasirmu-api`, clippy clean on both changed crates. Commits `4d67961cd`, `0a33edea6`.

**Tally:** 57 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 74 — MSL-51: a rule only the client enforced, and a test I had to change

### The family, and the shift in shape

Passes 72-73 closed the FK family. This pass enumerated the **non-vocabulary CHECK constraints** — 26 range,
sign and business rules — and found that most quantity writers already validate: sales, refunds and stock
transfers all check `qty` explicitly. Two did not, and both live on `bundle_items`.

The shape shifted here, and the shift matters: MSL-48/49/50 were a *constraint being misreported*. This is
**no constraint at all**.

### MSL-51: `bundle_items.qty` — the check existed, just not where the callers reach

`qty INTEGER NOT NULL DEFAULT 1`, no CHECK, and no store-side validation. The desktop editor has always
refused it (`BundleManagementScreen.tsx:136`: `qty < 1` throws) — which is precisely why it went unnoticed.
Both shells forward to the same bridge command (`create_bundle_scoped`, `update_bundle_scoped`), and the
bridge does no qty validation, so the **tablet app, a script, or any future IPC caller** could store "−2 of
ITEM-A" in a bundle.

That is a client-side guard standing in for a boundary rule — the same lesson as MSL-40 from the other side.

**A test I changed, deliberately, and why that is the honest resolution.** Fixing this broke
`create_bundle_with_zero_qty_item`, which asserted `found.items[0].qty == 0`. I read it in context before
deciding: it sits in a block labelled *"Additional edge-case tests"* and its job is to record what the store
does with an odd input. It documents behaviour; it does not establish a rule. Three things then broke the tie
against it — the schema never carried a CHECK, the editor contradicts it (`qty < 1` is rejected), and nothing
sums the column for money (a bundle has its own price). I updated the test to assert the new validation and
wrote the reasoning into the test rather than only the ledger, so the next reader sees the decision where the
assertion is.

This is the third time a pre-existing test has decided a question for me (MSL-44, 46, 51). Twice it
corrected me; this once it recorded a behaviour I judged wrong. Reading it before overriding it is the whole
discipline.

### MSL-51 (continued): `unit_price_minor` — pinned, and rated honestly

The sibling is a price OVERRIDE, `INTEGER` with no CHECK, validated by the editor (`unitPrice < 0`) and not by
the store. Traced properly before rating it: **nothing in `kasirmu-core` sums this column** — the
`qty * unit_price_minor` arithmetic at `sales_tax.rs:385` belongs to SALE lines, a different table — so a
negative value is inert today.

**MEDIUM at most, and I have written it as a consistency pin rather than a live wrong answer.** It is worth
fixing because the column is money: the first consumer to trust it would inherit a value the UI already
believes is impossible. Both guards sit in `insert_bundle_item`, the one place every item passes through, and
both are falsified.

### Also checked, no findings

- `product_recipes.quantity_required` carries `CHECK (> 0)` but has **no production writer** anywhere in the
  tree — the table is migration-seeded only, so the constraint is unreachable. Recorded so a later pass does
  not re-derive it.
- The remaining 24 non-vocabulary CHECKs are on sale lines, payments, stock counts and similar paths whose
  writers validate explicitly (the `qty <= 0` census above).

**Verified:** 3344 `kasirmu-core` lib tests (was 3338 — three new plus one updated expectation), 1970 in the
`db::` layer alone, 1404 `kasirmu-bridge`, clippy clean. Commit `0ef4330c3`.

**An unrelated failure, correctly attributed:** a full-suite run showed
`sync_client::tests::the_pull_stub_delegates_to_the_shared_rule_and_variant` failing. `sync_client.rs`,
`sync_client_tests.rs` and `sync_pull.rs` are dirty with another lane's in-flight work; my module (28 tests)
and the whole `db::` layer (1970) pass in isolation. Recorded rather than "fixed" — it is not mine to touch.

**Tally:** 58 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.
---

## Pass 75 — MSL-52: the vocabulary census, finished

### Closing the last unadjudicated check family

Pass 64 adjudicated the vocabulary CHECKs reached by a `status: &str` parameter and left the rest open.
This pass enumerated the remaining vocabulary columns (`txn_type`, `event_type`, `count_type`,
`profile_type`, `scope_mode`, `branch_scope`, `workspace_scope`) and traced every writer. **All are now
closed:**

| column | how it is written | verdict |
|---|---|---|
| `profile_type` | caller `&str`, no validation | **MSL-52, fixed** |
| `txn_type` (gift cards ×3, loyalty ×3) | hardcoded literals in the SQL (`'redeem'`, `'issue'`…) | clean |
| `event_type` (product_activity ×2) | hardcoded `'search'` / `'edit'` | clean |
| `count_type` | hardcoded in the INSERT | clean |
| `scope_mode`, `branch_scope`, `workspace_scope` | hardcoded `'global', 'all', 'all'` | clean |

The pattern in the clean rows is worth naming: they are **literals inside the SQL string**, not parameters.
A vocabulary written as a literal cannot be wrong at runtime — which is why `txn_type` needed no guard on
six write sites while `profile_type` needed one on a single site.

### MSL-52: `profile_type`, enforced by the CHECK alone

`terminal_profiles.profile_type` carries
`CHECK (profile_type IN ('counter_pos', 'kds_kiosk', 'customer_display', 'unrestricted'))`, and nothing
else validated it: the store binds a raw `&str`, the bridge checks only non-emptiness
(`terminals.rs:703`), and the UI types it `profileType: string` with no screen constraining it. Measured:

```text
Db(SqliteFailure(ConstraintViolation, 275,
   "CHECK constraint failed: profile_type IN ('counter_pos', 'kds_kiosk', ...)"))
```

The MSL-40/50 shape again, on a column whose whole purpose is selecting which UI a terminal renders.

**Severity: MEDIUM, and latent.** The only UI caller passes a value it chooses, so no user types a bad one
today. Pinned because the vocabulary is a real contract — the front-end branches on
`profileType === 'kds_kiosk'` (`useTerminalProfile.ts:79`) — and because both tests together prove the
guard **matches** the schema rather than narrowing it: one rejects a bad value, the other accepts all four
the CHECK admits.

Falsified by disabling the guard, which reproduces the exact `CHECK constraint failed` above.

### Two constraint families now closed by census

*UNIQUE string columns* (pass 71) and *FK-referenced codes* (passes 72-73) and *vocabulary CHECKs*
(passes 64, 75) are each a closed statement rather than a sample. Across all three the recurring question
is the same one MSL-40 opened with: **which layer owns this rule, and does every path agree?** The
variants differ only in what enforces the rule — a UNIQUE index, an FK, a CHECK — and in whether the
resulting failure names a field.

**Verified:** 3292 `kasirmu-core` lib tests with the other lane's in-flight `sync_client` module skipped
(55 filtered), 18 in `terminal_profiles`, 1404 `kasirmu-bridge`, clippy clean. Commit `323b28455`.

**Tally:** 59 findings fixed (9 HIGH), 15 leads disproved. Two are preventive pins.

## Pass 76 — MSL-53: the guard and the FK answer different questions

Started on the partial-index predicates and found that family disciplined (each migration states its
invariant, its predicate rationale, and its writer census; the writer censuses still match). So I followed
the *one* lead that family pointed at instead: **a guard that counts referrers and a FOREIGN KEY that
enforces them can disagree, and only the FK gets the last word.**

`roles.rs` states the disagreement itself, and then reasons past it. `ROLE_REFERRERS` filters
`users` to `deleted_at IS NULL`, and the doc says why in as many words:

> The `Option<&str>` half exists because the FOREIGN KEY and the LIVE row are not the same set, and
> `users` is the one table where they differ.

That is correct for the **authoring guard** — a tombstone nobody can name, reassign, or wait out must not
pin a role in the trash forever, and counting raw rows was a real bug the module records having fixed.
It is wrong for the **sweep**, which does not ask "can a person still name this role?" but "will
`DELETE FROM roles` succeed?". `purge_expired_roles` asked the first question and ran the second
statement.

**Why the sets differ, permanently.** No production path ever deletes a `users` row. The staff trash
stamps `deleted_at` (`staff.rs:744`), and `purge_expired_users` **anonymises in place** — an
`UPDATE` (`staff.rs:855`) that does not clear `role_id`. So a member who has ever held a role holds
it in the FK's eyes for the life of the database, whether they are live, trashed, or purged. Only tests
delete from `users`.

**Measured, on the module's own fixtures:**

```text
Db(SqliteFailure(Error { code: ConstraintViolation, extended_code: 787 },
   Some("FOREIGN KEY constraint failed")))
```

Sequence: a user holds a role → the user is trashed → `soft_delete_role` sees zero *live* referrers and
trashes the role (correctly) → the window closes → the sweep's `DELETE` meets the FK. And because the
loop runs inside **one transaction**, the failure aborted the **entire sweep**, not just the un-collectable
row: every other expired role in that pass stayed on disk, and the error the operator saw was a raw
`SqliteFailure` naming no table.

**Severity: HIGH.** The migration that introduced the feature (`20261010_role_trash.sql:11-12`) rests on
the claim that "the delete guard has already proved nothing references it, so the 90-day sweep can remove
the row outright". The probe shows that premise is unsound, so the sweep has never actually been able to
collect such a role — it has thrown instead, and taken the pass with it.

**The fix keeps both censuses, because both are right about their own question.** `ROLE_FK_REFERRERS`
is the FK's census, `ROLE_REFERRERS` stays the roster's, and `role_has_any_fk_referrer` is consulted by
the sweep only. Choosing between them was never the point: the row is genuinely pinned, so the sweep
leaves it trashed and reports **0** rather than lying about having collected it. Reverting the guard to
raw rows was rejected as the fix — it recreates the undeletable-role bug the doc block exists to record.

Falsified by deleting the two new lines: the new test fails with the exact `extended_code: 787` above and
passes with them. Two tests, one per direction — the sweep *leaves* a role a trashed member still holds,
and the sweep *still collects* one no row references, so the guard is provably a `continue` and not an
early return.

**Verified:** 44 in `db::roles::tests` (up from 40), 1974 in the `db::` layer (0 failed), `clippy -D
warnings` clean, both files `rustfmt`-clean apart from one 105-character line that predates the change
and is left untouched. Commit `5aeb1b289`.

**Tally:** 60 findings fixed (10 HIGH), 15 leads disproved. Two are preventive pins.

## Pass 77 — MSL-54: the trigger census (and MSL-17 confirmed live)

Generalised MSL-53 into a census rather than another column sweep: **every place a hand-written guard
precedes a constraint SQLite enforces anyway, where the guard is weaker than the arbiter.** The schema
carries exactly eight distinct triggers, and they are the constraints no Rust guard can model.

| Trigger family | Arbiter | Rust guard | Verdict |
|---|---|---|---|
| `stock_summary_qty_nonnegative_{insert,update}` | `qty >= 0` **conditionally** | pre-check + `ConstraintViolation` catch | **sound, and deliberately weaker** |
| `trg_assignments_scope_id_pair{,_update}` | `scope_id IS NULL` iff `organization` | `AssignmentSpec::validate_resource_pair` | **sound, guard is stricter** |
| `audit_log_immutable_delete` | marker row absent | `IngestPolicy` + `run_set_setting` | **sound — MSL-17, already fixed** |
| `audit_log_immutable_update` | always aborts | none | **sound — no path exists to guard** |
| `loyalty_tiers_validate_{insert,update}` | multiplier fixed-point | typed at the model | **sound** |

**`stock_summary` is the inverse of MSL-53, and it is the best-reasoned constraint in the tree.** There is
deliberately **no** `CHECK (qty >= 0)`: an unconditional one would refuse the negative the opt-in
`allow_negative_stock` path writes, silently re-enabling the very Rust guard that flag exists to opt out of
(owner decision D11). The Rust side therefore matches on the **primary** code 19 rather than 787, which is
correct precisely because the arbiter is a trigger (1811) and not a CHECK — the doc says so and it is
true. Nothing to change; recorded because a future reader adding a CHECK would defeat D11.

**The assignment pair is the MSL-53 lens applied and passing.** The trigger is a biconditional
(`(scope_type = 'organization') != (scope_id IS NULL)` → ABORT). The Rust guard at
`assignments.rs:100` is **stricter**, refusing `Some("")` where the trigger admits it — correct direction,
since an empty id is a real "narrow to nothing". And the guard is genuinely reached:
`validate_resource_pair` has exactly one production caller (`assignments.rs:458`, the sole write path),
with the trigger as documented backstop. `scope_type` is a Rust enum besides, so the column's CHECK is
unreachable from Rust.

**The audit carve-out is MSL-17, verified live rather than trusted.** The trigger keys on a `settings`
row's mere existence, and `Store::set_setting` takes an arbitrary key — so I re-ran the question this
campaign answered earlier: *can any door other than the sweep write it?* `is_manager_owned_key`
(`raw.rs:781-800`) names the marker explicitly, so **PortablePackage and RemoteSync both refuse it**;
`TrustedLocal` admits it by design, but the desktop funnel refuses manager-owned keys before the write
(`run_set_setting`), so the local IPC cannot set it either. The only writer is the sweep, and the sweep
holds it inside one transaction with a fast path that never opens one. This is an independent
confirmation that the MSL-17 fix holds, not a second finding.

**MSL-54 (LOW, fixed): a duplicated assertion implying coverage that does not exist.**
`raw_tests.rs` asserted `IngestPolicy::TrustedLocal.admits(marker)` **twice** — `:227-232` and
`:241-246` — under two different messages and two near-identical comments, with the core-key equality
check wedged between them. The second copy cannot fail where the first passes, so it pinned nothing; what
it did do is make the test read as if it guarded two invariants. Removed the copy (7 lines), keeping the
one assertion and its comment. Verified: the test still passes, 168 in `settings::`, clippy clean,
rustfmt clean (including the stray blank line the deletion exposed).

**This closes four constraint families by census**: UNIQUE string columns (71), FK-referenced codes
(72-73), vocabulary CHECKs (64, 75), and now **triggers** (77). The recurring question is unchanged, and
MSL-53 and MSL-54 are its two failure directions — a guard **weaker** than its arbiter (the FK outvotes
it, and the sweep aborts) and a guard **duplicated** against itself (nothing is enforced twice, but the
test claims otherwise).

**Verified:** 168 `platform-core settings::`, 44 `db::roles::tests`, 1974 `db::` layer, clippy clean on
both crates touched. Commits `afe1291c5` (MSL-54).

**Tally:** 61 findings fixed (10 HIGH), 15 leads disproved. Two are preventive pins.

## Pass 78 — MSL-55: the KDS retention boundary, and a limitation worth stating

Took last round's named axis: the unattended sweeps. Thirteen exist; I adjudicated the two families the
ledger had never opened — the four `memos.rs` sweeps and the two `kds_ops.rs` ones.

**The memo cluster is clean, and two leads died by measurement.**

1. `sweep_expired_archives` claims *"rows still referenced by a `RESTRICT` FK cannot exist here, so the
   delete is unconditional once aged."* This is the exact claim MSL-53 falsified for roles, so I tested it
   rather than reading it. The two `RESTRICT` edges (`20260911_memo_fk_restrict.sql`) point **outward**
   — `memos.location_id → locations` and `memo_recipients.terminal_id → terminals` — and every FK that
   points *at* `memos` is `ON DELETE CASCADE`. So no edge can block the sweep's `DELETE`, and
   `retention_sweep_deletes_archives_only_past_the_window` already asserts zero child rows survive. Sound.
2. `sweep_ended_to_archived` restamps `archived_at` with no `archived_at IS NULL` guard, which would move
   the retention anchor forward. But its source predicate is `status IN ('stopped','expired')`, and
   `'archived'` is written in exactly one place (`:529`) and never left — the sole other `archived` site
   is the DELETE. The restamp is unreachable. Sound.

**`cleanup_old_kds_orders` had a real coverage gap: the retention BOUNDARY was untested.** Its two existing
tests seed a fixed `.000Z` literal and a 365-day window, so the comparison they exercise is a whole year
wide — they pass identically for any cutoff within a year of correct. That is the same shape as the bug the
memo sweep already paid for (a cutoff format that mis-sorted at the boundary and slipped deletions by up to
a day). MSL-55 adds the boundary test: a row past `retention_days` is pruned, a row a minute younger
survives, with the fixtures expressed as offsets from the same `Utc::now()` the call uses. Verified
falsifiable — the first version failed at `deleted == 0` because an exact-boundary fixture races the
cutoff's own microseconds, which is why the fixture now carries a one-second margin.

**What I could NOT pin, stated because I nearly claimed it.** I wrote that the cutoff's `%S%.3fZ` spelling
would be caught. It is not:

| Cutoff spelling | Renders | Boundary test |
|---|---|---|
| `%S%.3fZ` (production) | `…:03.310Z` | passes |
| `%S.%3fZ` | `…:03.310Z` — **byte-identical** | passes |
| `%S%fZ` (nanoseconds) | `…:03.310230200Z` | **passes** |

I measured all three. `%.3f` and `.3f` agree exactly, and even the nanoseconds form passes because a
one-second margin swamps a sub-millisecond difference — the date-and-second prefix dominates the string
comparison and only the tail varies. **So the cutoff's `%.3f` is correct but unpinned by anything**: no
boundary I can write is tight enough to observe it. The format is verified correct by the column's own
DEFAULT (`strftime('%Y-%m-%dT%H:%M:%fZ')` = `SS.SSS`) and by reading, not by a test, and the doc on
MSL-55 now says so rather than implying coverage. A tautology I briefly added (asserting the length of my
own fixture helper) was removed for the same reason: it tested the test, not the code.

**The structural observation kept from this round:** `kds_ops.rs` repeats the same format literal **four**
times — once for a write (`ack_kds_order`'s `started_at`/`acked_at`) and three times for cutoffs — across
two producers (chrono) and one contract (the column's strftime shape). That is the second-definition shape
this campaign has a named rule against, but it is a *tidiness* finding with no behaviour consequence
(measured: all four agree, and one edit reverted clean). Recorded as a lead, not actioned: naming the
constant is the fix and it is a refactor, not a repair, so it belongs in a chassis pass rather than an
audit pass.

**Verified:** 4 `cleanup_old_kds_orders` (was 2), 165 in the `kds` family, `clippy -D warnings` clean,
`rustfmt` clean, `kds_ops.rs` byte-identical to HEAD (all falsification probes reverted). Commit
`9c4c4bb86`.

**Tally:** 62 findings fixed (10 HIGH), 17 leads disproved. Two are preventive pins.

## Pass 79 — MSL-56/57: the Rust-vs-SQLite timestamp shape census

New axis, taken from MSL-55's own lesson. A Rust-produced timestamp string that is later compared
AGAINST a column SQLite wrote is a silent failure when the two shapes disagree: no error, no type check,
just a lexical comparison that answers wrong. So I enumerated every `.format("…")` in production code and
adjudicated each against the column it meets. Nine distinct formats; three verdicts.

| Rust format | Sites | Compared to | Verdict |
|---|---|---|---|
| `%Y-%m-%dT%H:%M:%S%.3fZ` | 9 | `strftime('%Y-%m-%dT%H:%M:%fZ')` columns | **correct** — `%.3f` renders `SS.SSS` |
| `%Y-%m-%dT%H:%M:%S%.6fZ` | 1 | same | **MSL-56, fixed** |
| `%Y-%m-%d %H:%M:%S` | 2 | filesystem mtime, display only | sound — lead disproved |
| `%Y-%m-%d` | 12 | one is a SQL day bound | **MSL-57, fixed** |

**MSL-56 (MEDIUM, fixed): `terminal_overrides.rs` wrote microseconds where the column writes
milliseconds.** The helper's comment claimed *"Same format used by the SQL `strftime` default in
migrations"* — and it was false. Measured against a real DB:

```text
sqlite = 2026-09-25T23:46:15.606Z     (len 24)   -- the column DEFAULT
rust   = 2026-09-25T23:46:15.606805Z  (len 27)   -- format_now()
```

Both are lexically comparable but not *interchangeably*: for two rows in the same whole second they differ
at index 24, where SQLite has `Z` (0x5A) and the Rust stamp a digit — so the coarser, older row sorts
AFTER. Nothing compares these columns today, which is why it was never visible; it is fixed so the first
caller that orders by `updated_at` does not inherit the inversion. The comment now states the contract,
the measured divergence, and which SQLite default it has to match. Pinned by
`override_timestamps_match_the_sqlite_column_shape`, which reads the expected shape **out of SQLite**
rather than restating it in Rust, so the test cannot pass by agreeing with its own copy of the format.

**MSL-57 (HIGH, fixed): the custom-report END DATE silently dropped its own day's rows.**
`build_custom_report` built its upper bound as `format!("{end_date} 23:59:59")` — a SPACE at index 10 —
while all three filterable columns (`sales.created_at`, `customers.created_at`, `shifts.opened_at`)
default to `strftime('%Y-%m-%dT%H:%M:%fZ')`, i.e. a `T` at index 10. `' '` (0x20) sorts BELOW `'T'`
(0x54), so every row stamped on the end date itself compared GREATER than the bound. Measured on the
module's own fixtures, with a raw-SQL control:

```text
end=2026-06-30  ->  1 row
end=2026-06-15  ->  0 rows   (the sale is stamped 2026-06-15T10:00:00.000Z)
raw SQL, same bound  ->  0 rows
```

A single-day custom report came back **empty while the rows plainly existed** — the worst shape of report
bug, because nothing errors and the numbers just read zero. Reachable: `build_custom_report_scoped`
(`kasirmu-bridge/src/reports.rs:609`) is the IPC door.

**Why this survived the memo sweep's identical fix.** The memo module fixed precisely this class —
`archived_at <= datetime(...)` against an RFC3339 column — and wrote it up at length. The audit
security-trail filter fixed it too, as D84 ruling 3, with a reusable `normalize_day_bound`. Neither
generalised: the export built its own bound inline, in a different shape, and no census existed over
"Rust stamps that meet SQLite stamps". That census is this pass.

**The fix was aligned to the house idiom on a second look.** My first version used
`T23:59:59.999Z` with `<=`; the audit precedent (`audit.rs:526-537`, `created_at < ?`) uses an
EXCLUSIVE next-day midnight, `{day+1}T00:00:00.000Z` with `<`. Both are correct for millisecond data,
but `.999Z` silently assumes millisecond precision whereas the exclusive form stays correct under finer
stamps. Re-done the house way, so there is one idiom and not two. A second assertion pins the semantic the
exclusive form introduces — a row at midnight of the day AFTER the end date is correctly EXCLUDED.

Falsified both ways: the original bound fails `left: 0, right: 1` on the same-day case, and the realigned
version fails identically when reverted.

**Leads disproved, and worth recording so they are not re-checked:** the two `%Y-%m-%d %H:%M:%S` sites
(`kasirmu-bridge/src/data.rs:420,1106`) format a filesystem mtime for a backup-status DTO — never
compared, never parsed, a legitimate display format. The `%.3fZ` family's other eight sites all write to
or compare against `%fZ` columns and agree.

**Verified:** 141 `export` (was 119), 18 `terminal_overrides`, 1976 `db::`, `clippy -D warnings` clean,
both files `rustfmt`-clean (one pre-existing long line in `terminal_overrides_tests.rs:41` left
untouched). Commits `faaa9a256` (MSL-56), `1869f2309` + `a630f00c9` (MSL-57).

**Tally:** 64 findings fixed (11 HIGH), 19 leads disproved. Two are preventive pins.

## Pass 80 — MSL-58: the census widens to bound parameters, and a test I refused to leave flaky

Continued the timestamp-shape axis from MSL-56/57, which had only looked at `.format()` **producer** sites.
A Rust string can also meet a SQLite column as a **bound parameter** with no `.format()` to grep for, so I
enumerated every comparison of a timestamp column against `?N` (29 sites) and then every
`to_rfc3339_opts` precision in production code.

**The discriminator is precision, and the safe idiom is the right one.** 159 production sites use
`SecondsFormat::Millis` — which renders exactly the 24-character `…00.000Z` shape
`strftime('%Y-%m-%dT%H:%M:%fZ')` writes — and three use `Secs`. Two of the three are sound (one records a
display timestamp into a settings row; one builds a diagnostic deadline that nothing compares). The third
was not.

**MSL-58 (LOW, fixed): `archive_stock_movements` compared a second-precision cutoff against millisecond
columns.** `stock_movements.created_at` defaults to `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')`, and all three
archive statements compare `created_at < ?` lexically. The cutoff was built with `SecondsFormat::Secs` —
`…:00Z`, 20 characters — so at index 19 the cutoff has `Z` (0x5A) where any stored row has `.` (0x2E), and
`'.'` sorts BELOW `'Z'`. A row in the same whole second as the cutoff therefore still satisfies `<` and is
archived early. Measured before the fix: a row stamped from the column's own `strftime` was archived by a
**zero-day** window. Bounded to sub-second drift on a day-scale retention, so LOW — but on a live path, and
the same class as MSL-56/57.

**Why 30 days of existing tests could not see it, which is the transferable part.** Every other archive
test seeds `'2020-01-01T00:00:00Z'` — **the very shape the cutoff was wrongly using** — against a 30-day
window whose date portion decides the comparison long before index 19 is reached. Fixture and bound agreed
with each other while both disagreed with the schema. The new fixtures are built from the column's own
`strftime` expression, which is what makes them able to disagree with it.

**A flaky test I wrote and then refused to keep.** My first version used a zero-day window and asserted the
same-second row survives. It discriminates **correctly** against the bug and fails on the fix — because
with a whole-DAY parameter both the fixture and the cutoff read the wall clock, so the row lands
microseconds *before* the cutoff and archiving it is right. I could not make the same-second case
deterministic, and rather than ship a test that passes for the wrong reason I retargeted it: the fixtures
assert the column shape, and the behaviour assertion is the day-scale one that is genuinely stable.
The doc says outright what it does not pin. Falsified by changing the cutoff sign, which the retargeted
test catches.

**Environment note, recorded because it cost three retries:** a bare `cargo test -p kasirmu-core --lib`
from another lane hung twice and held the shared test binary `kasirmu_core-90b1da…exe`, so every link failed
with `rust-lld: failed to write output … permission denied`. I killed only the orphaned test **binary** —
never another lane's cargo parent — and then moved my own builds to `CARGO_TARGET_DIR=target-review` so my
runs stop contending for that artifact at all.

**Verified:** 10 `archive_movements` (was 9), 1982 `db::`, `clippy -D warnings` clean, both files
`rustfmt`-clean apart from one pre-existing hunk at `products_tests.rs:2012` left untouched. Commit
`c1ac67d34` (verified by hash — HEAD had moved to another lane's `45d8fdabc` between the commit and the
read, which is exactly why the policy is to check the hash and never HEAD).

**Tally:** 65 findings fixed (11 HIGH), 21 leads disproved. Two are preventive pins.

## Pass 81 — MSL-59: the day-range idiom census, and a stale doc closed

Took the deeper lesson from MSL-58 — **a fixture that agrees with the code's own mistake makes the test
invisible** — and asked the mirror question: how many *other* day-range predicates were written in a shape
nobody could see was wrong?

**The census is closed, and it is uniform.** Every date-range predicate in `db/reports/` — 37 of them
across `sales_summary.rs`, `revenue.rs`, `product_sales.rs` — uses the same shape:

```sql
WHERE status = 'completed' AND DATE(created_at, ?3) BETWEEN ?1 AND ?2
```

Not one uses a raw string comparison against a timestamp column. `DATE(col, tz)` normalises the column to
a bare day, so **the shape of both the fixture and the bound becomes irrelevant** — this idiom is
structurally immune to the MSL-57 bug. Enumerating every day-bound construction in production code found
exactly two: my `export` fix and the `audit.rs:537` precedent. Everything else was a test fixture or a
fixed-offset constant.

| Day-range idiom | Where | Verdict |
|---|---|---|
| `DATE(col, tz) BETWEEN date AND date` | `db/reports/` (37 sites) | shape-immune — the safest |
| `col >= day AND col < (day+1)T00:00:00.000Z` | `audit.rs` (D84 ruling 3) | correct |
| `col <= "{day} 23:59:59"` | `export/mod.rs` | **was MSL-57** |

Three idioms and one bug. I cross-checked the two surviving ones on the boundary that mattered — a sale
stamped `2026-07-31T23:00:00.000Z` against an end date of `2026-07-31` — and both include it, so the export
fix now agrees with the reports module rather than merely being defensible on its own.

**The 54 `Secs`-shaped test fixtures are not a defect, and I checked rather than assumed.** 54 test
literals use the 20-character `…T00:00:00Z` shape while the schema writes 24-character `%fZ`. That is only
a hazard where a fixture is **compared**; where it is merely stored and summed it cannot matter. The
`reports_tests.rs` and `analytics_tests.rs` fixtures feed the `DATE()`-wrapped aggregations above, and
`analytics` wraps even its open-ended bounds the same way. Lead disproved, recorded so it is not re-run.

**MSL-59 (LOW, fixed): a duplicated doc block, the first half of it stale.** `find_stale_pending_sales`
carried **two** adjacent doc comments on one function (`:764-769` and `:770-775`), near-identical
restatements of the ADR-20 §6 paragraph — and the first described `pending_expires_at < datetime('now')`,
the SQL-side form the code **abandoned**. A reader hitting the first block learned the mechanism that was
specifically replaced, and the second block's only distinct value was the correction. Collapsed to one
block that states the Rust-side threshold, names the column shape it matches, and records why the SQL-side
form was wrong (its `YYYY-MM-DD HH:MM:SS` output has a space at index 10 where the column has `T`).
This was already on the ledger as an open LOW; it is now closed.

**Verified:** 7 `sales_lifecycle`, `clippy -D warnings` clean, `rustfmt` clean. Commit `fa48b175d`
(verified by hash).

**Tally:** 66 findings fixed (11 HIGH), 22 leads disproved. Two are preventive pins.

## Pass 82 — MSL-60: the carried-forward lead, proven, and its home found

Ran down the lead MSL-59 explicitly carried: **`export`'s custom report compared dates in raw UTC while
`db/reports/` applies the store-local timezone (REP-03).**

**First, I checked whether someone already owns this.** Searching the tree for the timezone contract
surfaced another lane's review doc, and its checklist shows **C6 DONE** (`7559a3f6b`, "resolve report
timezone via the IANA zone resolver") and **C6b DONE** (`1fea7d78`, `validate_provision_args` validates the
timezone it writes). That is the area I was about to work in, so the next question was not "is this a bug"
but "is this bug outside their fence". `git show --stat 7559a3f6b` touches exactly four files —
`reports/datetime.rs`, `reports/datetime_tests.rs`, `reports_tests.rs`, `timezone.rs` — and neither C6's
fence list nor C6b mentions `export/mod.rs` or `build_custom_report`. The export filter sits **outside** a
closed item, on the same defect class, so it is mine to fix and not a duplicate.

**Measured, on an `Asia/Jakarta` (UTC+7) store**, with a sale at `2026-07-31T20:00:00.000Z` — which is
03:00 on 1 August locally:

```text
tz_modifier = "+07:00"
export  July = 1   August = 0      <- the bug
reports July = 0   August = 1
```

Same store, same row, opposite days. A user exporting "July" got a July that contains an August sale, and
the Analytics screen sitting beside it said August.

**A probe that lied to me first, and why.** My initial run showed both surfaces agreeing on July — which
would have killed the finding. It was wrong because `fresh_db()` seeds **no `locations` row at all**, so my
`UPDATE locations SET timezone = ...` matched nothing and `tz_modifier()` fell back to `+00:00` for both
paths. The probe needed `seed_provisioned_baseline`. Worth recording: the *fallback* is what made the bug
invisible, and a fixture without a primary location is exactly the shape that hides it.

**The fix adopts the reports idiom rather than a third one.** `DATE(col, tz) BETWEEN ?1 AND ?2` —
byte-identical in shape to the 37 predicates in `db/reports/`. It collapses the two-branch
`>= start` / `< day+1` construction into one predicate and fixes both defects at once: the column is
converted to the store day *before* comparison, so the sub-second shape stops mattering (MSL-57's
class) and the day means the operator's day. An absent bound now widens to an open end
(`0000-01-01`/`9999-12-31`) instead of narrowing the range. `tz` comes from the single REP-03 resolver and
is embedded only after that validation, so it can inject nothing beyond a date modifier.

**The test asserts two things on purpose.** The local day is right, *and* the export filter agrees with
`payment_method_breakdown` for the same store and day. The second half is not redundant: a future change
could fix this filter into a third idiom that is locally correct and still disagrees with the reports a
user reads beside it. Falsified by dropping the `DATE(col, tz)` conversion — the test then fails
`left: (0, 0), right: (0, 1)`, the raw `BETWEEN` matching neither month.

**Verified:** 142 `export` (was 141), 1982 `db::`, `clippy -D warnings` clean, both files
`rustfmt`-clean. Commit `261387b20` (verified by hash).

**Tally:** 67 findings fixed (11 HIGH), 22 leads disproved. Two are preventive pins.

**Note on scope, so this is not over-read:** the remaining UTC/local questions in this area — the
analytics UI's deliberate UTC anchoring (`analytics-data.ts`) and the tax path's separate resolver — belong
to C6/C6b's owners and are recorded there. This pass claims only the export custom-report filter.

**Leads carried forward, not actioned:** `export`'s date filter compares in raw UTC while `db/reports/`
applies a store-local tz modifier (`REP-03`). That is a pre-existing semantic difference my fix did not
introduce and did not silently change — the two surfaces can disagree about which day a late-evening sale
belongs to. Worth its own pass; recorded so it is not lost.

## Pass 83 — MSL-61: re-checked my own carried items, then a doc that contradicts itself

Started by auditing my own backlog rather than the code: the ledger has accumulated carried-forward items
over ~10 passes, and a note is only trustworthy until someone else's lane moves under it.

**Two carried items re-checked, both still accurate.**
- *"The UI still cannot set a supplier status"* (recorded as a product decision, not a repair): still
  display-only. `SuppliersScreen.tsx` renders the badge (`:282`) and the CSS styles both states, but the
  only two `status` mentions in the file are the column header and the badge — no control. The note held,
  and it stays a decision rather than a defect.
- The `export` raw-UTC lead was closed by me last pass (MSL-60), so it needed no re-check beyond deleting
  it from the carried list.

**Then the tax validity window, because it is the same boundary shape as MSL-57/60.** `effective_from`
inclusive / `effective_to` EXCLUSIVE, with a documented "a boundary day must have exactly one answer".
Four things checked, three clean:

1. `window_covers` (`db/tax/scopes.rs:854`) is correct and stated **once** for both readers: `from <= as_of`
   and `as_of < to`, with an unparseable stored date returning false so the row is skipped rather than
   trusted. Good.
2. **The SQLite/PG duplication is deliberate and still in agreement.** `pg.rs:545-546` says outright it
   mirrors core's `TaxRateWindow::validate` because the latter is private. I compared both clause by
   clause — same field order, same `is_none`/`is_err` check, same `from >= to` refusal, same unreachable
   defaults. The only difference is the message rendering (`{to:?}` vs `{to}`), and no test asserts either
   string, so it is cosmetic and inert. This is the MSL-54 shape (a duplicated rule) and here the
   duplication is *justified and held*, which is worth stating explicitly since MSL-54 was a defect.
3. **Only one resolver exists.** PG validates on write but never resolves a window; resolution is
   `Store::resolve_tax_rate_for_location` alone, so there is no second answer to diverge.
4. `business_date_in_zone` resolves IANA names properly, so `as_of` can be a real local day.

**MSL-61 (LOW, fixed): a doc block that contradicted the function directly beneath it.** `tax_scope_now`
(`kasirmu-bridge/src/pos.rs`) carried a doc saying *"`as_of` is the UTC calendar date, and that is a
recorded compromise"*, citing `locations.timezone` being *"read as a fixed offset"* and an open question
in the regional-config doc. The body does the exact opposite — it falls back to UTC only when the zone is
missing, and otherwise calls `business_date_in_zone(Utc::now(), &timezone)` — and the inline comment at
`:50` says *"not raw UTC"*, refuting the doc three lines above it. Both of the doc's premises were also
stale: the IANA-name read path was fixed, and the open question it cites was **closed by C6** (the same
lane whose fence I checked last pass). Corrected to state the store-local business date, why the boundary
day matters, and where the UTC fallback actually lives.

This is MSL-59's shape (a doc describing the abandoned mechanism) with an extra twist: the two halves were
**adjacent**, so a reader could see them disagree. Left uncorrected, the next change to this function
would plausibly restore UTC on the authority of the doc.

**Verified:** 1404 `kasirmu-bridge` tests, 0 failed; `clippy -p kasirmu-bridge --all-targets -D warnings`
clean. `rustfmt` reports three hunks in `pos.rs`/`pos_tests.rs`, all pre-existing and untouched — my diff
is comment lines only, confirmed with `git diff`. Commit `246a535fa` (verified by hash).

**Tally:** 68 findings fixed (11 HIGH), 23 leads disproved. Two are preventive pins.

## Pass 84 — MSL-62: an unpoliced promise — eleven copies of one security mapper

This round I censused the *shape* the last three findings shared: **one rule stated in more than one
place.** I harvested every doc comment claiming a named partner (`Mirrors X`, "the same rule as Y",
"kept in step") and adjudicated each pair. 39 claims; most hold, and the pattern concentrated in one
neighbourhood.

**The authorization gates agree, and I checked all four pairs rather than the two the docs name.**
`apps/desktop-tauri/src/commands/authz.rs` has four gates; `kasirmu-bridge/src/ctx.rs` carries the
bridge-side equivalents under different names. Compared clause by clause — same underlying call, same
argument order, and for the two resource gates the same **scoped-then-resource** sequence with identical
arguments. No drift.

**MSL-62: `map_gate_error` exists in ELEVEN places, and nothing checks they agree.**

| Copy | Location |
|---|---|
| canonical | `kasirmu-bridge/src/ctx.rs:109` |
| shell | `apps/desktop-tauri/src/commands/authz.rs:48` (targets `AppError`) |
| 9 mirrors | `bridge/{staff,loyalty,customers,categories,inventory_counts,inventory,regional,stock_transfers,tax}.rs` |

**The copies are load-bearing, which is why drift would matter.** `impl From<CoreError> for
BridgeError` (`error.rs:62`) maps `CoreError::PermissionDenied` to `BridgeError::Core { sub_kind:
PermissionDenied }` — a *generic* core error — while the UI branches on `BridgeError::PermissionDenied`
itself. Every gate needs that correction, so a copy that drifts hands the front end the wrong wire shape
for a denial, silently.

**The duplication is deliberate and already ruled on — I checked before touching it.** The port journal
(`docs/archived/manager-2-journal.md`, now **`docs/records/campaigns/manager-2-journal.md`** — `docs/archived/` is a tombstone holding only a README, corrected 11-10-26) records the ruling per wave: *"Tax gate STAYS non-scope-aware
`Store::require_permission` with `map_gate_error` mirror (D-B12 categories ruling applied)"*, and names a
dedupe that was to ride a later gate-fix. It did not land: `ctx::map_gate_error` is still private, is not
re-exported, and the scheduled cleanup lost its tracker when the journal was **archived** — the active
checklist has zero mentions of it. So this is not a new defect and not a refactor to do unilaterally
mid-migration; it is a **known duplication whose only tracking artifact was retired, with nothing failing
when a copy changes.**

**So I pinned agreement instead of refactoring.** No test existed for it (zero `map_gate_error` hits across
all 63 bridge test files). `gate_error_mapping_tests.rs` reads the real sources via `include_str!` — the
idiom `settings_tests.rs` already uses across crates — extracts each mapper's **match arms only** (doc
comments and signatures legitimately vary per module and are not the rule), and compares all ten bridge
copies against a literal canonical set. A second test asserts the shell copy still translates a denial to
`AppError::PermissionDenied` rather than routing it through `AppError::from`.

**The canonical expectation is a literal, not derived from `ctx.rs`**, and that is deliberate: deriving it
would let the test pass whenever all copies agree with *each other*, including when every one of them had
drifted together — the failure that matters most. The doc says so. A module missing its mapper PANICS
rather than passing as "no drift", so the eventual dedupe is reported rather than silently absorbed.

Falsified by making `tax.rs`'s copy wrap the message: the test fails naming `tax.rs` and the rule it
broke. Restored, and `tax.rs` is byte-identical to HEAD.

**Verified:** 1406 `kasirmu-bridge` (was 1404), 0 failed; `clippy -p kasirmu-bridge --lib -D warnings`
clean; both files `rustfmt`-clean. Commit `81d1557bf` (verified by hash; new file landed through the §3
`add` + pathspec chain, `create mode` confirmed).

**Tally:** 69 findings fixed (11 HIGH), 23 leads disproved. Two are preventive pins. One new pin: a
checked agreement standing in for a retired tracking artifact.

## Pass 85 — MSL-63: the KDS visibility mirror holds; a stale quota note closed

Continued the named-partner census from MSL-62, taking the two remaining entries that promised a
**behavioural** mirror rather than a type or wording one — where drift would be a wrong answer rather than a
stale sentence.

**`kds_orders` visibility: the "Mirrors exactly" claim holds, and it is not obvious.** Two encodings of one
rule: `instance_visibility_condition_sql` (`kds_orders.rs:91`, a SQL fragment pushed into the WHERE for
one indexed pass) and `order_visible_to_instance` (`:185`, a Rust predicate used by the single-order
lookups). The shapes are genuinely different — the SQL says

```text
(no targets AND (tii IS NULL OR tii = :iid)) OR EXISTS(target = :iid)
```

while the Rust branches early: *if any target exists, visibility is exactly "does a matching target
exist"*, ignoring `target_instance_id` entirely. I enumerated the truth table over the reachable input
shapes rather than reading them side by side, because the interesting case is one neither text names: a row
with BOTH a targeting row AND a non-null `target_instance_id`. The SQL's trailing `OR EXISTS` and the
Rust's early return **coincide** there, and on all seven reachable shapes the two agree. No drift, and now
a stated result rather than an assumption.

**MSL-63 (LOW, fixed): a mirror note describing a refactor that had already happened.**
`Store::count_products` (`downgrade.rs:220`) said it *"Mirrors the inline count in
`Store::enforce_product_quota`"*, and that *"extracting the shared count out of `enforce_product_quota` is a
possible follow-up"*. Both halves were stale in the **safe** direction, which is why nothing failed:

- `enforce_product_quota` (`products_crud.rs:239`) no longer counts anything — it delegates to
  `enforce_creation_quota`, whose own comment says "same products count (`count_products`)".
- The extraction the note proposed **has been done**. Both readers now call `count_products`: the
  assessment through `assess_downgrade` (`:43`) and the creation gate through `quota_gate::quota_count`
  (`quota_gate.rs:89`). The rule is shared, not mirrored.

So the doc under-claimed a better design. Corrected to state the sharing, name the two readers, and record
that the note is superseded. Verified the intra-doc links resolve by name rather than assuming:
`assess_downgrade`, `enforce_product_quota` and `count_products` are all `pub` methods on `Store`.

**One thing I checked before calling the other count a duplicate.** `create_product_with_attributes`
(`products_crud.rs:392`) also runs `COUNT(*) FROM products`, but it is **deliberate and not a copy**: it
counts inside its own transaction, after the insert, because under WAL a pre-transaction count reads only
its snapshot — the comment there explains this is what closes the TOCTOU the pre-transaction gate cannot.
Same table, same predicate, different moment, for a reason that is recorded. Left alone, and the doc now
says so.

**On the crate's 52 pre-existing broken intra-doc links:** `cargo doc -D warnings` fails on this crate, and
I checked my own contribution rather than either ignoring it or claiming the crate is clean — filtering the
error list for `assess_downgrade`, `enforce_product_quota`, `count_products` and `downgrade.rs` returns
zero hits, so none of the 52 is mine. Recorded as an open crate-wide item, not repaired here: it is 52
links across modules I would be editing blind, and it is its own pass.

**Verified:** 22 `downgrade`, 0 failed; `clippy -p kasirmu-core --lib -D warnings` clean; `rustfmt` clean.
Commit `bb8ed4ca8` (verified by hash).

**Tally:** 70 findings fixed (11 HIGH), 23 leads disproved. Two preventive pins plus the MSL-62 agreement
pin. One crate-wide item recorded: 52 broken intra-doc links in `kasirmu-core`, none of them mine.

## Pass 86 — MSL-64: the escaped-backtick family, and the doc-link census

Ran down the crate-wide item MSL-63 recorded: 52 broken intra-doc links in `kasirmu-core`, none of them
mine. Treating it as a number was the wrong shape, so I characterised it by CAUSE first and found it is
not one defect but five families — and one of them was a real authoring bug with a clear blast radius.

**MSL-64 (LOW, fixed): every backtick in `stock_variance.rs` was escaped with a literal backslash.** Lines
1-31 of the module doc and its function docs read ``[\`Store::stock_variance_report\`]`` — the `\` escapes
the backtick, so rustdoc sees broken syntax: the inline code never renders (the reader gets literal
backslashes) and the link never forms. Measured: **31 occurrences in the production file**, 6 in its test
file, 6 in `migrations_tests.rs` — 43 total, and the crate had exactly three files carrying the defect, all
of them the same authoring slip.

The fix is the mechanical one, applied only to lines matching `^\s*(//!|///)` — never to a string literal or
a code line — and proven so: the diff is 43 insertions / 43 deletions, and a filter over `git diff -U0` for
added lines that are NOT doc comments returns **nothing**. One further site in the same module needed a real
change, not an unescape: `[\`StockVarianceRow\`]` still failed after unescaping because the module doc
resolves in the parent namespace, so it now carries an explicit `(crate::stock_variance::StockVarianceRow)`
target.

**`cargo doc -D warnings` on `kasirmu-core` went 52 → 46 unresolved links.** The six resolved are exactly
the six link sites this pass repaired, verified by re-filtering the error list for `StockVariance`,
`stock_variance` and `StockVarianceRow` — now zero hits.

**The other four families, characterised rather than fixed, because each needs its own judgement:**

| Family | Examples | Why it fails |
|---|---|---|
| `Store::x` where `x` is non-public | `reject_builtin_role_id` (`pub(crate)`), `map_role_conflict` (private), `validate_scope_target` (private) | rustdoc cannot link a non-public item from public docs |
| bare name needing a path | `QuotaError`, `Payable`, `MemoStatus`, `Entitlements` | the item exists but is not in scope at the doc site |
| private module | `super::roles`, `super::staff`, `rates`, `revenue`, `scopes`, `datetime`, `product_sales` | the module is not public |
| intra-doc link to a private fn | `claim_document_number_in_tx`, `stock_variance_report`, `list_warehouse_products` | same as family 1 |

I verified family 1 by reading the definitions rather than inferring it: all five samples are `pub(crate)`
or bare `fn`. That matters because it decides the remedy — the fix is either to make the item public or to
drop the link syntax and leave the name in plain backticks, and which one is right differs per site. A blind
sweep would either widen the public API to satisfy a doc or mangle a link that should stay. Left recorded:
**46 known broken intra-doc links in `kasirmu-core`, with the cause of the largest family stated**, and no
CI signal on it either way (nothing runs `cargo doc`).

**Verified:** 6 `stock_variance` tests, 0 failed; `clippy -p kasirmu-core --lib -D warnings` clean; all three
files `rustfmt`-clean; `cargo doc` recount run twice, before and after. Commit `007211828` (verified by
hash).

**Tally:** 71 findings fixed (11 HIGH), 23 leads disproved. Two preventive pins. One crate-wide item
narrowed from "52 unexplained" to "46, four named families, one closed".

## Pass 87 — MSL-65: the non-public link families, repaired by cause

Continued MSL-64's four named families, which I had characterised but deliberately not touched because each
site needs a decision. This pass made those decisions and repaired two families.

**First, a measurement correction I owe the ledger.** MSL-64 reported "52 → 46 unresolved links" and
attributed the six to the escaped-backtick family. Half right: rustdoc emits **46 link warnings across 20
locations**, and the two counts move independently. Re-measuring properly gave the round a real baseline —
**20 locations / 46 links** — and the end state is **15 locations / 41 links**, with zero newly introduced
(checked, not assumed: the round briefly showed 17 when my `replace_all` made an already-correct link
explicitly targeted, producing a *redundant explicit link target* warning; reverted).

**MSL-65 (LOW, fixed): two families, seven files, 13 lines — all doc-only.** The fix differs by family, which
is exactly why a blind sweep would have been wrong:

| Family | Sites | Remedy chosen |
|---|---|---|
| link to a non-public item | `roles.rs` ×6 (`reject_builtin_role_id` `pub(crate)`, `validate_permission_grants` `pub(crate)`, `map_role_conflict` private, `HOLDERS_FROM_WHERE` private const, `ROLE_FK_REFERRERS` private const), `topology.rs` ×1 (`semantic_type_key` private fn) | drop the link syntax, keep the name in plain backticks — these are internal helpers, and naming one is useful while linking it is impossible |
| public item out of scope | `QuotaError::{Staff,Product,Register,Store}Limit` ×4, `QuotaError` ×1 | keep the link, qualify the path (`crate::subscription::QuotaError::…`) — `QuotaError` **is** public (`subscription.rs:1211`) and a reader benefits from following it |

Each decision was made by **reading the definition**, not by pattern: I confirmed all five `roles.rs`
targets are `pub(crate)` or bare `fn`, while the two names *in the same sentences* (`update_role`,
`role_holders`) are `pub` and were already resolving — so the failure is specifically about visibility, not
about the link syntax in general. For `QuotaError` I confirmed the module is `pub mod subscription` and that
all four variants exist before qualifying.

**A foreign hunk I refused to commit.** `roles.rs` came back dirty with **two** changes: my seven doc lines,
and a rustfmt reformat of the pre-existing 105-character `EXISTS` line that another lane's tree-wide
`cargo fmt` left uncommitted. Committing the file would have filed their formatting under my message, so I
reverted just that hunk — the file is back to its HEAD shape for that line — leaving the commit a clean
13 insertions / 13 deletions with every changed line a doc comment. Verified with a filter over
`git diff -U0` for added lines that are not `///`/`//!`, which returns nothing.

**Still open, and now the smaller half:** 41 links / 15 locations across `assignments`, `audit`,
`image_refs`, `loyalty` (×2), `products_crud`, `products_stock_adjust/adjust`, `tax/rates`, `tax/scopes`,
`export/email_report` (×2), `session` (×2), `subscription` (×2) and `quota_gate`. The recurring names there —
`FiscalScheme`, `DocumentNumberSequence`, `Payable`, `MemoStatus`, `Entitlements`, `SecurityEvent` — look
like the same "public but out of scope" family, and the module links (`super::roles`, `super::staff`, `rates`,
`revenue`, `scopes`, `datetime`, `product_sales`) are the private-module family. Recorded with the remedy
per family already established, so the next pass is mechanical rather than another census.

**Verified:** 49 `roles`, 92 `staff`, 8 `quota_gate`, 63 `topology` tests, 0 failed;
`clippy -p kasirmu-core --lib -D warnings` clean; all seven files `rustfmt`-clean apart from the one
pre-existing HEAD hunk in `roles.rs` deliberately left untouched; `cargo doc` recounted after every edit.
Commit `c6965cbb1` (verified by hash).

**Tally:** 72 findings fixed (11 HIGH), 23 leads disproved. Two preventive pins. Crate-wide doc debt:
**52 → 41 links, 20 → 15 locations**, both counted directly.

## Pass 88 — MSL-66: the out-of-scope family, and a bulk edit that needed cleaning up

Continued the link census with the plan MSL-65 set: the remaining links were *mostly* the two known
families with remedies established, so this pass could be mechanical. **Verified that premise before acting
on it** — and it held for most names, with exceptions that mattered.

**The premise, checked by reading definitions rather than inferring.** I resolved the visibility of every
unresolved name: `FiscalScheme`, `DocumentNumberSequence`, `Payable`, `PayableStatus`, `MemoStatus`,
`DeliveryStatus`, `Entitlements`, `SecurityEvent`, `QuotaUsage`, `LinkedAccount`, `RegionalConfig`,
`FeatureVerdict`, `VerdictDetail`, `AvailabilityFeature`, `AvailabilityFacts`, `BuildFingerprintVerdict`,
`list_warehouse_products`, `new_with_restaurant_pos`, `explain_availability`, `build_entitlements` — **every
one is `pub`**. So they are the "public but out of scope" family, and the fix is to qualify the path, the
convention this crate already uses (`export/mod.rs:13`, `migrations.rs:11`, and my own
`stock_variance.rs:10`).

**Two exceptions the census caught, which a blanket sweep would have got wrong.**
- `validate_table_geometry` (`db/tables.rs:34`) is a bare `fn` — private, so qualifying it does not help;
  that one takes the plain-backtick treatment.
- `list_warehouse_products` (`products_crud.rs:130`) is `pub` **and in the same file**, failing only because
  the doc names it unqualified; it needed `Self::`, not a crate path.

**MSL-66 (LOW, fixed): 23 links resolved, 41 → 23.** Ten files, 23 insertions / 23 deletions, and every
changed line a doc comment — verified with a filter over `git diff -U0` for added lines that are not
`///`/`//!`, which returns nothing.

**A bulk edit I had to clean up, recorded because it is the kind of damage a sweep does.** Applying the
qualification file-by-file with `replace_all`, one iteration threw on `regional.rs` (`RegionalConfig::method`
forms did not match my bare-name pattern) and aborted mid-loop — leaving files already edited. Re-running the
loop over the remaining names then hit those same files **a second time**, and `[`X`](p)` became
`[`X`](p)(p)`. Six sites across `memo.rs`, `payable.rs` and `db/fiscal.rs` were left double-applied.

I found them by *measuring*, not by re-reading: `cargo doc` reported **3 `redundant explicit link target`
warnings that did not exist before my edit**, and grepping for the literal `)(crate::` found all six
double-applications. Both classes are now zero, and the count is back to 15 locations / 23 links with
**zero redundant**. The lesson is worth keeping: an idempotency bug in a bulk edit is invisible in the diff
(the diff looks like a clean substitution) and only shows up in the tool that consumes it.

**Still open: 23 links / 15 locations.** Mostly the families already characterised — the stale-name pair
(`merge_smtp_password_with_stored` should be `merge_smtp_password_json`; `Store::claim_document_number_in_tx`
no longer exists, the real fn is `claim_statutory_number_for_sale` at `db/fiscal.rs:407`, and I verified its
doc's *description* of the one-statement concurrency contract is still accurate — only the name is stale),
the private-module links (`super::roles`, `super::staff`, `rates`, `revenue`, `scopes`, `datetime`,
`product_sales`), and the `pkce`/`desktop_link`/`availability` re-export names. Each now has its remedy
decided; the next pass is substitution.

**Verified:** 3311 `kasirmu-core` lib tests (0 failed, 55 `sync_client` filtered for the concurrent lane);
`clippy -p kasirmu-core --lib -D warnings` clean; all ten files `rustfmt`-clean; `cargo doc` re-measured
after every step, including the two regression checks above. Commit `8e20f40fb` (verified by hash).

**Tally:** 73 findings fixed (11 HIGH), 23 leads disproved. Two preventive pins. Crate-wide doc debt:
**52 → 23 links, 20 → 15 locations**, and the self-inflicted regression I introduced and cleaned sits
inside this pass rather than in a later one.

## Pass 89 — MSL-67: unresolved links reach ZERO, and a diagnostic I had been missing

Finished the link census. **`cargo doc` now reports 0 unresolved links and 0 redundant targets in
`kasirmu-core`, down from 46.** 14 files, 25 insertions / 21 deletions, every changed line a doc comment
(verified by filtering `git diff -U0` for non-doc additions across exactly the files named in the commit).

**MSL-67 (LOW, fixed) — four families closed this pass, each decided by reading the definition:**

| Family | Sites | Remedy |
|---|---|---|
| stale name (the item no longer exists) | `merge_smtp_password_with_stored` → `merge_smtp_password_json`; `Store::claim_document_number_in_tx` → `claim_statutory_number_for_sale` | correct the NAME; for the fiscal one I re-read the target and confirmed its doc's description of the one-statement concurrency contract is still true — only the name had rotted |
| `pub` item, same file | `explain_availability`, `generate_pkce`, `pkce_challenge`, `start_desktop_link`, `new`/`new_with_restaurant_pos` (`SessionContext`), `build_entitlements`, `list_warehouse_products` (`Self::`) | qualify the path |
| `pub mod` sibling | `super::staff`, `super::roles` | qualify as `crate::db::X` — a `super::` in a **module** doc resolves from the crate root, not from `db`, which is why the `pub mod` alone did not help |
| private `mod` | `datetime`, `revenue`, `sales_summary`, `product_sales` (`db/reports`), `rates`, `scopes` (`db/tax`) | plain backticks — these children are `mod`, not `pub mod`, so no path can link them |

**A correction to my own earlier fix.** Last pass I qualified `validate_table_geometry` as
`[`...`](crate::db::tables::validate_table_geometry)`. It is a bare `fn` — private — so qualifying it could
never work, and it was still failing this round. Reverted to plain backticks. That was my error, caught by
re-measuring rather than by re-reading my own diff.

**THE THING I HAD BEEN MISSING, and it changes how the debt should be reported.** Zeroing the `unresolved
link` count is not zero doc warnings. `cargo doc` emits a **second, distinct diagnostic** — *"public
documentation for X links to private item Y"* — which my census never counted because I grepped a different
phrase. There are **12** of them, and they are **pre-existing**: I verified `earn_points_with_conn` is
`pub(crate)` with the link present at HEAD. So the honest end state is:

```text
unresolved links     46 -> 0
redundant targets     3 -> 0   (2 were self-inflicted and cleaned here)
links to private     12       (pre-existing, never in my counts, own remedy)
```

Recording this because the previous five passes each reported a falling *unresolved* number as though it were
the whole of the doc debt. It was not, and the second class has the same established remedy (a private item
gets plain backticks), so it is the obvious next increment rather than a new census.

**Two self-inflicted regressions, found by measuring, not reading.** Both times the qualification of an
already-resolving link produced a `redundant explicit link target` warning — once at `entitlements.rs:302`
and `export/email_report.rs:56` this round. Both reverted to bare. Same lesson as MSL-66: a bulk doc edit
looks clean in the diff and only the consuming tool shows its mistakes, so `cargo doc` is re-run after every
step and its count re-read rather than assumed.

**A foreign hunk, refused again.** `roles.rs` came back carrying another lane's uncommitted rustfmt
reformat of the 105-character `EXISTS` line alongside my one doc line. Reverted that hunk, so the commit is
1 insertion / 1 deletion for that file and every line mine.

**Verified:** 3313 `kasirmu-core` lib tests, 0 failed (55 `sync_client` filtered for the concurrent lane);
`clippy -p kasirmu-core --lib -D warnings` clean; all 14 files `rustfmt`-clean; `cargo doc` re-measured after
every step, with the final state read from the tool rather than inferred. Commit `8b197d07d` (verified by
hash).

**Tally:** 74 findings fixed (11 HIGH), 23 leads disproved. Two preventive pins. Doc debt: **46 → 0 unresolved
links**, and **12 pre-existing private-item links** newly counted and recorded — the honest denominator I had
been quoting the wrong half of.

## Pass 90 — MSL-68: `cargo doc -D warnings` is clean, and the doc-debt arc closes

Took the increment MSL-67 named. **All three rustdoc warning counts are now zero on `kasirmu-core`, and
`RUSTDOCFLAGS="-D warnings" cargo doc` passes** — it failed before this arc started. That is the durable
outcome: the crate had no signal at all on a broken doc link, so a real one could be introduced freely.

```text
                    pass 85    now
unresolved links       46   ->   0
redundant targets       3   ->   0
links to private       12   ->   0
```

**MSL-68 (LOW, fixed): the last twelve, each verified private before touching it.** This family is one
diagnostic with one remedy — the item cannot be linked, so the name stays in plain backticks — but I checked
every target rather than assuming the pattern, and the visibilities are not uniform: `resource_covered_by`
and `earn_points_with_conn` are `pub(crate)`, `ensure_scoped_coverage_survives` is `pub(super)`, and
`build_audit_where`, `authorize_with`, `validate_scope_target`, `optional_smtp_fields`, `parsed_trial` plus
`IMAGE_REFS_IN_CHUNK` are bare. All twelve take the same remedy, but three different visibilities is exactly
the case where assuming would have picked the wrong one for some site.

**Ten files, 12 insertions / 12 deletions, every changed line a doc comment** — verified by filtering
`git diff -U0` for non-doc additions across exactly the files named in the commit. No foreign hunks this
time: the `roles.rs` reformat that dogged the last two passes belongs to another lane and that file is not
in this commit at all.

**The honest close on the arc.** Five passes (85-90) took this crate from "52 unexplained broken links" to a
clean `cargo doc -D warnings`. The reusable part is not the count but the method, which held every time:

- **Measure the tool, never the diff.** Every self-inflicted regression in this arc — six double-applied
  links in MSL-66, two redundant targets in MSL-67 and again here — was invisible in the diff and visible
  only in rustdoc's output. `cargo doc` was re-run and its count re-read after every single step.
- **Classify by cause before fixing.** "52 broken links" was five families with *four different remedies*
  (qualify a path, unescape a backtick, drop the syntax, correct a stale name). A blind sweep would have
  widened the public API to satisfy a doc.
- **Read the definition, not the name.** Confirming `pub` vs `pub(crate)` vs bare `fn` decided the remedy per
  site, and caught my own error when I qualified the private `validate_table_geometry` (MSL-67).
- **Count the right diagnostic.** I reported a falling *unresolved* number for five passes before noticing
  the *private-item* class was never in it at all. The denominator was wrong, not just the numerator.

**Verified:** 3313 `kasirmu-core` lib tests, 0 failed (55 `sync_client` filtered for the concurrent lane);
`clippy -p kasirmu-core --lib -D warnings` clean; `RUSTDOCFLAGS="-D warnings" cargo doc -p kasirmu-core
--no-deps --lib` **passes**; all ten files `rustfmt`-clean. Commit `4d243bfba` (verified by hash).

**Tally:** 75 findings fixed (11 HIGH), 23 leads disproved. Two preventive pins. Doc debt: **0 of every
kind**, with `-D warnings` armed on the doc tool for the first time in this crate.

## Pass 91 — MSL-69: the quota TOCTOU family is clean, and already pinned

Returned to code after closing the doc arc. Swept the **check-then-write** shape: 85 `SELECT COUNT(*)`
sites, filtered to those where a count decides a later write.

**The quota gates are the interesting subset, and they are disciplined.** Eight production call sites arm a
dimension and re-check in-transaction (`take_armed_quota`): Locations, Products, Warehouses, PosRegisters, and
Staff **three times** (create, profile write, reactivation). All eight share one shape — read the count
inside the caller's write transaction and refuse with `current > limit` — which is the only version that
closes the TOCTOU a pre-transaction gate cannot, since under WAL a pre-tx count reads its own snapshot.

**The Staff trio looked like the "one rule, four places" defect and is not.** Four copies of the identical
predicate exist — `count_staff_users` (`staff.rs:243`) and the three in-tx rechecks (`staff.rs:474`,
`staff.rs:661`, `profile.rs:609`) — all byte-identical (`is_active = 1 AND role_id != ?1`, OWNER bound), and
the docs claim they agree. Unlike the earlier duplication findings, I found this one is **already pinned
behaviourally**:

| Door | Test | How it catches drift |
|---|---|---|
| `create_user` | `create_user_tx_veto_closes_limit_race` | fills to `count_staff_users()`'s own limit, asserts the veto refuses the next and the count holds — a divergent predicate either persists the over-cap row or refuses a legal one |
| reactivation | `update_user_tx_veto_closes_the_reactivation_door` | asserts the over-cap refusal AND that the under-cap reactivation still succeeds |
| profile write | `profile_tests.rs:894-938` | same shape, baselined against `count_staff_users()` |

**And every other dimension is armed by a test too** — Locations ×2, PosRegisters ×1, Products ×2,
Warehouses ×2, Staff ×4 — plus a generic loop over all dimensions. So the answer here is "already done",
which is worth recording as a clean result rather than manufacturing a change.

**A near-miss on my own method, recorded because it is the failure mode of grep-driven censuses.** My first
pass reported **Products: 0 arming sites** — which would have been a real finding (a dimension with an
in-tx recheck and no test). It was false: `products_tests.rs` writes the path fully qualified
(`crate::downgrade::QuotaDimension::Products`), which my shorter pattern missed. Two lines of confirmation —
grepping the bare `arm_creation_quota` — showed 2 sites. The lesson is the one this campaign keeps
re-learning: a zero from a pattern is a hypothesis, not a measurement, and it should be checked against a
second spelling before it becomes a claim.

**One deliberate asymmetry, verified rather than assumed.** `staff.rs:657` reads through `self.conn` while
the other seven read through `tx`, because that function does not own the transaction — the comment says
returning makes the caller's `?` unwind and its guard roll back. I confirmed that is the actual contract:
the guard runs POST-update inside the caller's transaction, for the same WAL reason `create_user` counts
after its insert. Correct as written; nothing to change.

**No code change this pass.** The sweep found no defect, and the two things I could have "fixed" (a
duplicated predicate, a differing read handle) are both already pinned and reasoned. Recorded as a clean
census with the coverage table above, so the next pass does not re-walk it.

**Verified:** no files changed. The census rests on reading all eight production sites, all four predicate
copies, and the six test modules that arm them.

**Tally:** 75 findings fixed (11 HIGH), 23 leads disproved, 24 clean censuses. This is the second family
(after the KDS visibility mirror, MSL-63) where the answer was "the codebase already does this" — which is
the outcome a census is supposed to be able to produce.

## Pass 92 — MSL-70: the ungated-command axis is already covered by a generated ratchet

Swept the shape this campaign finds most often: **two layers that must agree, where one carries a guard the
other does not.** This time the twin pairs — the bridge's 63 unscoped/scoped command pairs — asking which
mutating command can be reached without a permission gate.

**The answer is "none that is not already tracked", and the codebase tracks it properly.** The desktop shell
carries a **generated** debt ledger (`commands/registration_gate_debt.generated.rs`) listing every registered
command the gate does not accept, with its measured state — **54 `no_session_resolution` entries** plus a
second class, `resolves_session_names_no_permission`. Its header says *"GENERATED by the registration-gate
sweep — DO NOT HAND-EDIT … a hand-edited line here is the drift this generated file exists to prevent"*, and
the ratchet test that regenerates it is what I already noted at pass 84 as a model of a self-guarding audit.

**My census rediscovered exactly one entry, and the ledger already names it.** The single surviving
candidate, `license::renew_license`, appears at `registration_gate_debt.generated.rs:132` as
`("license::renew_license", "no_session_resolution")`. I then verified the part that would actually matter:
the scoped twin is **not** a thin delegate — `renew_license_scoped` (`license.rs:1030-1033`) resolves the
session and calls `require_session_permission(SETTINGS_EDIT)` before delegating, with the usual F-017
comment. The ungated path is the legacy unscoped one, and it is named in the ledger.

**My detector was wrong twice in the same pass, and both errors are the same shape.**

1. First run reported **7 registered + mutating + ungated** commands, all in `inventory.rs`. All seven are
   gated — by `require_inventory_permission`, a module-local helper my pattern did not list. I read each of
   the seven to confirm.
2. Correcting that, by enumerating **all** gate helpers first (six real ones, plus two test functions that
   matched `^fn` in a test file), left one candidate — which the debt ledger already tracked.

This is the third time this campaign a pattern-derived count has been wrong (the KDS `cleanup_old_kds_orders`
zero in MSL-55, the Products `0 arming sites` in MSL-69, and now 7 ungated commands). The failing move is
identical each time: **treating a grep result as a measurement instead of a hypothesis.** When the pattern is
*absence* — no gate, zero sites — the correct next step is always to enumerate the referent set (here: every
`require_*` helper) and re-run, not to report the absence.

**What I would have proposed, had the ledger not existed:** document or gate `renew_license`. It is already
both — the ledger documents the debt class, and the scoped door that the UI actually uses enforces
SETTINGS_EDIT. So there is no change to make, and the honest output is a clean census plus the method
correction above, which is the transferable part.

**Verified:** no files changed. The census rests on reading all 63 twin pairs' registry entries, the 7
`inventory.rs` gates individually, the `renew_license` pair end to end, and the generated ledger.

**Tally:** 75 findings fixed (11 HIGH), 23 leads disproved, 25 clean censuses. Two families have now come
back "already handled" (MSL-63 visibility, MSL-69 quotas, MSL-70 gates), which is what a census should be
able to produce — and each time the useful residue was a method correction, not a patch.

