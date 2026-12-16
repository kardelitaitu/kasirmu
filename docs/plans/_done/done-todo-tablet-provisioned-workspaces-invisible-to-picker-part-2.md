## ROUND 26: the read-repair is MEASURED — it returns the row but does not persist it

Round 25 reviewed the in-flight read-repair by reading it and predicted that its swallowed error
(`let _ = db.execute(...)`) could leave the store DB empty while the call reported success. **That
prediction is now reproduced**, by a test written for the branch the fix exists for.

### The measurement

A test was added that builds the production state exactly — a row in the global DB, an empty store DB
— and calls the function the picker actually uses:

```
assertion 1: the repair must return the global row for an empty store db   -> PASSES
assertion 2: the repair must persist the row into the store db             -> FAILS
  left: 0
 right: 1
```

So `list_workspaces` **returns** the global rows (the picker shows workspaces) while the store DB stays
**empty**. On the next boot the repair runs again against the same empty file. That is not a crash and
not a wrong screen — it is a repair that never lands, which is why reading the code alone could only
suggest it.

### Why it does not persist, and how the prediction was confirmed

The INSERT is `INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name, description,
status)`, and `location_id` is `REFERENCES locations(id)` (`20260813_init.sql:986-988`, after
`20260906_rename_store_to_location.sql:18` renamed the column). When the target row is absent the FK
rejects the insert — and `let _ =` discards the error, so nothing surfaces. The test's fixture deletes
the `locations` row to reach that state; the store DB is consequently empty and stays empty.

### The finding that came out of building it: the repair is on ONE of two entry points

Writing the test surfaced something the file-level read had hidden. The repair is in
**`list_workspaces` (`workspaces.rs:109`)**, not in `list_workspaces_for_store_scoped` (`:733`). The
first attempt called the sibling and got `[]`, which is the honest result: **that function has no
repair at all.**

Which one matters was then checked rather than assumed. The picker calls the repaired one:
`ui/src/contexts/WorkspaceContext.tsx:329` -> `listWorkspaces()` (`ui/src/api/workspaces.ts:179-187`)
-> the `list_workspaces` command. So the fix **does** reach the reported defect. The sibling is the
terminal-management screen's cross-store picker (`apps/desktop-tauri/src/commands/workspaces.rs:261`),
and a terminal opened through **that** path still shows an empty grid.

**Not fixed here.** Both the repair and its gap are in another session's uncommitted hunk, which
`AGENTS.md` §7.3 keeps out of this session's commits. What this round adds is the measurement the
review could not make, and the two entry points it identified.

### ROUND 27: the asymmetry is now measured, not read

Round 26 identified the two entry points by reading them and asserted the sibling had no repair. That
is now a test rather than a claim — same fixture, both functions:

```
list_workspaces_repairs_from_global_when_the_store_db_is_empty   -> returns the global row
list_workspaces_for_store_scoped_has_no_read_repair              -> returns []
```

The second passes, which is the point: it pins the divergence. Its message says what to do if it ever
fails — *"If this ever returns the global row, the repair was extended here too — good, and this test
should then assert the repair instead."* So it is a fence against the gap silently persisting, not an
endorsement of it.

Suite state after this: **26 passed, 1 ignored** in `kasirmu-bridge`.

**Why the sibling matters, restated precisely:** the picker path is repaired (so the reported defect is
addressed for the flow it was measured on), and the cross-store picker used by the terminal-management
screen is not. A merchant who opens a terminal through that screen still sees an empty grid, and would
report the same defect again.

### The fix direction, checked rather than assumed

Round 26 named the cause (an FK-rejected write whose error is discarded) without proving the repair
would work once the error is surfaced. Two things settle that:

1. **The fixture is realistic.** Deleting the store DB's `locations` row is the right way to model the
   missing target, and it is what a store DB for an unprovisioned location would hold. The fixture's
   own `INSERT INTO locations (id, name) VALUES (...)` matches the idiom this repo already uses for the
   same fixture (`migrations_tests.rs:1011`, `:1587`).
2. **`locations` is the right table.** `20260906_rename_store_to_location.sql:14` is
   `ALTER TABLE store_profiles RENAME TO locations` — so the FK target is the renamed table, not a
   missing one. My first fixture attempt failed with `no such table: store_profiles` for exactly this
   reason, which is what prompted the check.

So the repair has two defects, and they need different fixes:

| Defect | Fix |
|---|---|
| The write's error is discarded (`let _ =`) | propagate it, so a failed repair is visible rather than silent |
| The write can fail on a missing FK target | ensure the `locations` row exists in the store DB first, or write only the columns that need no target |

Surfacing the error alone would turn a silent no-op into a loudly failing repair; it does not make the
rows land. Both are needed, and the second is why `INSERT OR IGNORE` does not save it — `OR IGNORE`
covers uniqueness conflicts, not foreign-key violations.

### The `OR IGNORE` claim, measured

The paragraph above says `INSERT OR IGNORE` does not save the write. That is a claim about SQLite, so
it was run rather than reasoned about:

```python
c.execute('PRAGMA foreign_keys = ON')
c.execute('CREATE TABLE parent (id TEXT PRIMARY KEY)')
c.execute('CREATE TABLE child (id TEXT PRIMARY KEY, pid TEXT NOT NULL REFERENCES parent(id))')
c.execute("INSERT OR IGNORE INTO child (id, pid) VALUES ('c1','missing')")
```

```
ERROR RAISED: IntegrityError FOREIGN KEY constraint failed
child rows after OR IGNORE: 0
```

So `OR IGNORE` covers uniqueness conflicts and **not** foreign-key violations — the statement still
raises, and the table is still empty. That matches the read-repair's measured `left: 0` exactly, and it
is why the repair cannot be fixed by surfacing the error alone: the write will keep failing until its
FK target exists.

## ROUND 28: the read-repair's failure is PRODUCTION behaviour, not a fixture artefact

Round 26 measured that the repair does not persist its rows, then had to allow that the fixture might
be modelling a state production never reaches — its doc said the consequence "follows from the FK
being enforced… but it was **not** reproduced against a database". That caveat is now closed, and the
answer is the worse one.

### Nothing in production writes a `locations` row into a store db

The repair inserts into `store-<id>.sqlite`, where `workspace_instances.location_id` is
`REFERENCES locations(id)`. For that to succeed, the store db must already hold the row. It does not:

| Evidence | Finding |
|---|---|
| `kasirmu-bridge/src/setup.rs:370` | `let db = ctx.lock_global().await;` — provisioning is handed the **global** db |
| `provisioning.rs:486-499` | the `INSERT INTO locations` runs on that connection, so the row lands **globally** |
| `create_location_profile` callers | **not** all tests — `kasirmu-bridge/src/locations.rs:235,278,304` are production, and they write via `resolve_scope` |

**That last row corrects an overstatement made earlier in this section.** Those production callers go
through `ctx.resolve_scope`, which returns the **store** db (`ctx.rs:389-392`, `open_store`), so
`create_location_profile_scoped` *does* write a `locations` row into a store db — when a merchant
creates a location through Settings, which the command gates on `permissions::SETTINGS_EDIT`.

So the failure is **conditional**, not universal:

| Terminal | Store-db `locations` row | Repair's FK |
|---|---|---|
| freshly provisioned, Settings never opened | absent | **fails** — rows returned, none cached |
| merchant has created a location through Settings | present | succeeds |

The first case is the one this whole defect is about — the freshly provisioned terminal that lands on
an empty picker — so the repair is broken for exactly the terminals it was written for, and works for
ones that had already been past the problem. Stated that way it is a narrower claim than the first
draft's, and it is the one the evidence supports.

This is the split-brain restated from the other side: the defect is not only that the picker reads a
different file, it is that the two files' schemas disagree about what a workspace row's location even
*is* — and the repair tries to translate between them without creating the row it depends on.

### Pinned where the premise is created

Added a test at the provisioning end rather than at the repair end, so the fact is asserted where it
originates:

```
test db::provisioning::tests::provisioning_writes_its_location_to_the_global_db_not_a_store_db ... ok
test result: ok. 32 passed; 0 failed; 1 ignored
```

It asserts both halves — the location exists in the global db with the id the result names, **and** the
workspaces are written there too. Between this and round 26's ignored tripwire, the defect now has an
assertion at each end.

**Still not fixed**: the repair is another session's uncommitted hunk. But the finding is no longer
hedged — the fix has to create the FK target (or write only columns that need none) *and* stop
discarding the result, and the reason it must do both is now measured rather than argued.

## ROUND 29: the cause is isolated by a controlled comparison

Rounds 26-28 established the failure and the reason, but as two separate observations: the repair does
not persist, and its INSERT needs a `locations` row the store db lacks. A diagnosis built that way can
be consistent without being causal — the write might have failed for some other reason that happened to
correlate. This round removes that doubt.

### One variable, two outcomes

Added the complement of round 26's test. The two fixtures are identical except for a single line:

| Test | `DELETE FROM locations` | Persisted rows |
|---|---|---|
| `list_workspaces_repairs_from_global_when_the_store_db_is_empty` | yes | **0** |
| `the_read_repair_persists_when_its_fk_target_exists` | no | **1** |

Same global row, same emptied `workspace_instances`, same `list_workspaces` call, same picker ticket.
The only difference is whether the FK target exists — and it flips the outcome. That identifies the
missing target as the cause rather than a correlate.

```
the_read_repair_persists_when_its_fk_target_exists ... ok
test result: ok. 27 passed; 0 failed; 1 ignored   (kasirmu-bridge, workspaces)
```

The new test is un-ignored because it passes: it describes behaviour that is correct. The round-26
test stays ignored because it describes behaviour that is not.

### It also describes a state a real merchant has

Not a contrived fixture: `create_location_profile_scoped` writes a store-db `locations` row (via
`ctx.resolve_scope`, `ctx.rs:389-392`), so a merchant who created a location through Settings has
exactly this row and the repair works for them. That is the round-28 conditional, now demonstrated on
both sides of the condition.

**What the pair now says, in one sentence:** the read-repair caches its rows exactly when the store db
already has the location — that is, for terminals that had already worked around the defect — and
silently does nothing for the freshly provisioned ones it was written for.

## ROUND 30: every remaining path is blocked, and this is what unblocks each

Rounds 16-29 were productive without hardware: five defects were characterised, four of them with tests,
and the two that were measured rather than read (the read-repair's swallowed write, the linked-path
tenant mismatch) are the ones most likely to have been missed by inspection alone. But every remaining
path now needs something this session does not have, and the situation will not improve by continuing.

### The inventory, exhaustively

| Path | Blocked by | Blocked since round |
|---|---|---|
| Device verification (CDP, screenshots, `kasir.db` reads) | tablet off the LAN | 15 |
| The notice's JSX (implemented, device-verified, tested) | `WorkspaceHome.tsx` contested | 12 |
| Step 5b's `args.mode` guard | `provisioning.rs` contested | 17 |
| The quick cards' four defects | `WorkspaceHome.tsx` contested | 23 |
| The read-repair's two defects | `workspaces.rs` contested | 25 |

Nothing tablet-related is outside this list. What remained reachable — tests and analysis *of* those
items — is what rounds 16-29 spent, and each round has less left to add than the one before.

### The concrete condition, stated so it can be acted on

**Three files carry 128 uncommitted insertions between them, all last written between 08:17 and 08:56,
and all under this repository's own commit identity.** They are not another user's work-in-flight that
might resume; they are finished-looking changes that stopped. `AGENTS.md` §7.3 forbids committing a path
whose working-tree content is not wholly yours, and its instruction for exactly this case is unambiguous:
*"A path that is dirty with content that is not yours: stop and say so."* That is what this section is.

**What unblocks each item, precisely:**

| File | Insertions | Land it and you unblock |
|---|---|---|
| `crates/kasirmu-core/src/db/provisioning.rs` | 11 | Step 5b — add an `args.mode == Local` guard while landing it (rounds 17-20); the ignored tripwire in `provisioning_tests.rs` tells you when you have |
| `crates/kasirmu-bridge/src/workspaces.rs` | 40 | The read-repair — it needs its FK target created and its discarded `Result` surfaced (rounds 25-29); two tests in `workspaces_tests.rs` bracket it |
| `ui/src/features/workspaces/WorkspaceHome.tsx` | 83 | This session's notice JSX (39 of those lines) plus the quick cards, which bypass `activateWorkspace`, ignore the disabled-card contract, ship a hardcoded English `aria-label`, and use a class with no CSS rule (rounds 12-23) |

### What is already secure, and does not need a rescue

Stated because a reader seeing "blocked" may assume more is at risk than is. Everything of this
session's that *can* be committed, is:

- the notice's Fluent strings (`bcb4a5452`) and its tests (`ba69f826f`);
- the provisioning tests (`e8b2726f8`, `31c0526db`);
- the linked-provision tripwire, consolidated and self-describing (`d8dade5dc`, `67c1fe483`, `37bce3c9e`);
- the read-repair's three tests, including the controlled comparison that isolates its cause
  (`4c190e704`, `f9a685618`, `6b54c7e55`);
- and the notice's CSS, swept into a peer's `268440251`.

The only artefact that exists **solely** in the working tree is the 39-line notice JSX, and it is also
recorded verbatim in this file ("ROUND 15: the uncommitted block is now recorded verbatim"), so it is
recoverable even if that file is discarded.

## ROUND 31: DEVICE RESULTS — the lock-out is a STALE CONTEXT, not a missing row

The tablet came back this round and the whole chain was walked on hardware. **It overturns the model
this document has carried since round 4**, so read this section before any of the root-cause sections
above.

### What was done

A genuinely fresh install (`kasir.db` recreated 09:59; `provisioning`, `tenant_subscription`,
`workspace_instances`, `users` all zero rows). The dev server was started and reachability proved from
the tablet (`curl` -> `200`). The app was driven through the shipping first-run flow over CDP:
**"Offline only"** (the `local` path), store type retail, owner `budi` / PIN `1234`, then Finish setup.

Provisioning succeeded and the app advanced to `staff-login-screen` — the correct ADR-56 order.

### The rows ARE written, and the backend agrees

```
get_subscription_capabilities: {state: "active", status: "active", tier: "free",
                                 expiresAt: null, isExpired: false, ...}
get_license_status:           {isActive: true, status: "valid", tier: "free"}
```

So `provision_device`'s Step 5b writes the row, the capabilities read *finds* it, and **both** commands
report an active licence. Round 4's premise — "the capabilities read requires a `tenant_subscription`
row and fails closed without one, and no tablet path can write it" — no longer holds, and had already
stopped holding when the two-halves fix landed.

### But the UI still locked all 17 tools — and the reason is a STALE PROVIDER

Immediately after provisioning, with no reload:

```
caps (direct command call): active, tier free        <- backend is correct
home screen:                17 locked, notice SHOWN  <- UI disagrees
```

After a reload and a fresh login, the same screen, same terminal:

| Reading | Before reload | After fresh context fetch |
|---|---|---|
| locked tool cards | **17** | **7** |
| this document's notice | **shown** | **hidden** |

The 7 that stay locked say *"Requires Pro"*, *"Requires Premium plan"*, *"Requires Plus plan"* — the
correct Free-tier outcome. The other 10 are the ones that were falsely locked.

**The cause is `SubscriptionProvider`.** It fetches once on mount and never refreshes
(`ui/src/contexts/SubscriptionContext.tsx:70-72`, `useEffect(() => { refresh(); }, [refresh])` with an
empty-dependency `useCallback`). During first-run the provider mounts **before** `provision_device` has
written the subscription row, so it caches `state: 'unavailable'` — and nothing invalidates it when
provisioning later succeeds. The flow's success path sets `hasCompletedSetup` to move past onboarding,
but no code path calls `refresh()`, so the app runs on a verdict that was true only during setup.

### Reproduced, and the causal chain closed

A second independent run (`pm clear` -> fresh install -> provision `local` -> login) produced the same
figures, and this time the disagreement was read in a **single evaluation** — backend and DOM at the
same instant:

```json
{"cmd_state": "active", "cmd_status": "active", "cmd_tier": "free",
 "dom_locked": 17, "dom_notice": true}
```

Then, with no other change than a reload:

| | Immediately after provisioning | After a fresh context fetch |
|---|---|---|
| locked cards | **17** | **7** |
| notice | shown | hidden |

Same terminal, same database, same code. The only variable is whether `SubscriptionProvider` fetched
before or after `provision_device` wrote the row — which is what makes this the cause rather than a
correlate.

The 7 remaining locks are correct: they read *"Requires Pro"*, *"Requires Premium plan"*, *"Requires
Plus plan"*.

**Also measured, and it identifies the cached value directly:** on a fresh install *before* provisioning,
`get_subscription_capabilities` returns `state: "unavailable"`. That is precisely what the provider
caches at mount, and precisely what it keeps reporting after the row appears.

### What this changes about everything above

- **The `tenant_subscription` row is fine.** The two-halves fix (`d35555bca` + Step 5b) works; the row
  exists on this device and reads active.
- **The 17-lock home screen is real, but its cause was mis-attributed.** It is not "no row, fail
  closed" — it is "row written after the provider cached its verdict".
- **This document's notice is correct but now serves the stale case.** It fires on the stale
  `unavailable` — so it explains the lock-out accurately — but the underlying fault is the missing
  refresh, and the notice is a symptom-level mitigation for it.
- **Rounds 4-20's root-cause sections remain as history.** They describe a defect that was real at the
  time and has since been fixed; they do not describe this device's current state.

### Confirmed from the code as well as the device

The stale-provider claim was checked in the source, not left as an inference from behaviour. `git grep`
over `ui/src` for `refresh()` finds exactly **one** call belonging to this context —
`SubscriptionContext.tsx:71`, the mount effect. Every other hit is a different context's own
`refresh` (`CurrencyContext`, `OverQuotaCard`, `LocalApiSection`, and so on).

Nothing in `ui/src/features/setup/` mentions `useSubscription` or `refresh` at all. So the provisioning
success path cannot invalidate the cached verdict, and the device measurement above is what that looks
like from the outside.

### The defect, stated plainly for a fix

`provision_device` succeeding must invalidate the cached subscription. The narrowest correct fix is for
the provisioning flow's success path to call `useSubscription().refresh()` — the same call the provider
already exposes — so the 10 falsely-locked tools unlock without a reload. A merchant who provisions and
then sees 10 dead cards has no way to know a reload would fix it.

Not fixed here: `WorkspaceHome.tsx` and the flow's files are the contested paths recorded in the round-30
blocker section, and this measurement does not change that. What it changes is *what* should be fixed.

## ROUND 32: Google device-link now works on RELEASE builds (loopback cleartext)

The user reported that Google sign-in does not work on Android, and asked for it to work in
**production release** builds. It was a release-configuration gap, not a logic bug, and it is now fixed
and verified on the device.

### The flow, and the exact hop that failed

`Continue with Google` (`ProvisioningFlow.tsx:967`) -> `linkDeviceGoogle()` (`ui/src/api/license.ts:88`)
-> `kasirmu_bridge::desktop_link::link_device`, which:

1. binds a loopback HTTP listener — `TcpListener::bind("127.0.0.1:0")` (`desktop_link.rs:54`),
2. hands the licence server `redirect_uri = http://127.0.0.1:<port>` (`:74`),
3. opens the system browser at the consent screen, and
4. waits up to 300 s (`desktop_link.rs:18`) for the browser to **redirect back to that plain-HTTP
   loopback address**.

Step 4 is cleartext, and Android blocks cleartext by default from API 28+ (`targetSdk = 36` here). The
manifest carried a placeholder resolved by build type:

| Build | `usesCleartextTraffic` | Where |
|---|---|---|
| `defaultConfig` | `"false"` | `build.gradle.kts:33` |
| `debug` | `"true"` | `:52` (for the LAN Vite dev server) |
| `release` | inherits `"false"` | — |

So on a release build Chrome refuses the redirect, the callback never arrives, and the wizard shows
only *"Could not link this device"*. Confirmed on the tablet that the installed APK is release
(`flags=0x0`, no `DEBUGGABLE`), and that Chrome **is** installed and is the default browser — so the
browser handoff was never the problem.

### The fix: a loopback-only exception, not a global one

Setting `usesCleartextTraffic="true"` would have fixed one loopback hop by permitting cleartext to
**every** host, including the licence and sync servers. Instead:

- **new** `res/xml/network_security_config.xml` — a `domain-config cleartextTrafficPermitted="true"`
  scoped to `127.0.0.1` alone, with the reasoning in the file;
- **one attribute** on `<application>`: `android:networkSecurityConfig="@xml/network_security_config"`.

The two mechanisms are **additive, not exclusive**: release keeps `usesCleartextTraffic=false` globally
while the config carves out the loopback address. `localhost` is deliberately not listed — the bridge
sends the literal `127.0.0.1` (`desktop_link.rs:71-72`), and a hosts-file entry cannot re-point it.

### Verified on the artifact and on the device

Built a signed release APK (a local throwaway keystore at `%TEMP%`, plus the gitignored
`keystore.properties`; neither is committed) and installed it. `aapt2` on the **installed** APK:

```
usesCleartextTraffic  = false
networkSecurityConfig = @0x7f120004   (resolves to xml/network_security_config)
```

And the resource's own binary-XML string pool, decoded from the APK on the device:

```
[0] '127.0.0.1'
[1] 'cleartextTrafficPermitted'
[3] 'domain-config'
[5] 'network-security-config'
```

So the exception is live in release, scoped to loopback, with global cleartext still off. Both XML
files are well-formed.

### One thing NOT verified, stated plainly

The end-to-end sign-in was not completed, because that needs a real Google consent from a browser and
a live licence server. What is proven is the hop that was broken: the app on the device now ships a
network policy that permits cleartext to `127.0.0.1` in a release build. A tap-through remains the
final confirmation.

## ROUND 34: Warehouse and admin routed to the wrong screen on the tablet

Reported: retail POS and other workspaces cannot be opened on the Android tablet. Analysed from
code (the installed build is RELEASE, so CDP cannot attach — no DOM read and no testid taps;
`uiautomator` sees a single opaque WebView node. Coordinate taps DO work, which is how the setup
screen was reached, but provisioning requires a phone, a Google consent or a mailbox code).

### Two defects, both real, both fixed

**1. `warehouse` mapped to the wrong route.** `TabletAppShell.tsx` sent `warehouse` to `products`,
so the Warehouse workspace rendered `ProductLookupScreen` instead of the `WarehouseConsole` that
`ui/src/features/warehouse/register.tsx:8` registers at `route: 'warehouse'`. The desktop
(`AppShell.tsx:340`) has always named `warehouse`; the tablet was the outlier. This matters because
a Retail provision creates exactly three workspaces — `store-pos`, `warehouse`, `admin`
(`crates/kasirmu-core/src/db/provisioning.rs:90`) — so Warehouse is one of the few a retail tablet
can open at all.

**2. The empty-hash fallback discarded the workspace's route.** `TabletAppShell.tsx`'s hash effect
was:

```ts
if (!raw) {
  if (!activeWorkspaceRef.current) setCurrentRoute('products');
  else setCurrentRoute('pos');        // <- unconditional, ignores WHICH workspace
}
```

That effect is declared AFTER the workspace-rebind effect, so it ran last and won. The rebind
effect mapped `admin -> settings`, but the hash effect overwrote it with `pos` whenever any
workspace was active; and because the rebind effect is guarded on a *change*, a shell mounting with
a workspace already active (device-bound auto-boot) had no other source for its route. The two
effects contradicted each other and the loser was the correct one.

Fixed by extracting one `WORKSPACE_ROUTE` map, correcting `warehouse`, and making the fallback read
that same map instead of the hardcoded `pos`.

`restaurant-pos` and `store-pos` deliberately keep their tablet value (`pos`) even though the
desktop names `sales` and `products`: both have fullscreen branches that render a hardcoded screen
and never read the route. The new test file pins that as a CONTROL so nobody 'fixes' it into a
regression.

### Tests

New `ui/src/__tests__/TabletAppShellWorkspaceRoute.test.tsx` (4 cases): warehouse on mount, warehouse
on a later rebind, admin on mount, and the store-pos CONTROL. **The first two failed before the
fix** — the render showed `data-testid="pos-page"` where the warehouse console was expected, which
is the defect reproduced in a test rather than inferred.

Three existing tests had to be corrected, and the reason is the same in each: they asserted the
buggy outcome.

- `TabletAppShell.test.tsx` — two cases set `activeWorkspace: 'admin'` but registered only a `pos`
  page, and passed *because* everything landed on `pos`. They now register the route `admin` truly
  opens. Their assertions are otherwise unchanged; the role-gate case in particular would otherwise
  have passed vacuously, since an unregistered route yields no registration and therefore no
  `PermissionDenied`.
- `pageLayoutRender.test.ts` — its tablet block registers a layout probe and says in a comment that
  it is on "the tablet shell's initial route". Retargeted to `settings`, the route `admin` opens.
  Its layout assertions are byte-identical; only WHERE the probe mounts changed.

### Verification

- `TabletAppShellWorkspaceRoute` 4/4, `TabletAppShell` 36/36, `TabletAppShellFeatureGateRoute` 9/9,
  `pageLayoutRender` 11/11 — 60 green across the four files that exercise the shell.
- `npm run lint` — 0 errors (61 pre-existing warnings, none in the changed files).
- Full suite 10,900 passed / 10 failed. **None of the 10 is from this change**: they are
  `nativeTooltipCompliance`, `screenExtraction`, `storageKeyPins`, `themeTokenCompliance` and
  `SettingsPage.a11y`. `screenExtraction`'s single failure names
  `settings/SyncConflictsPanel.css`, and the one `tsc` error names the same file's `.tsx` — both are
  another session's uncommitted in-flight work on `SyncConflictsPanel`, which neither imports nor
  is imported by the tablet shell.

### Not verified on device — stated plainly

The fix was shipped on code evidence alone, as agreed, so nothing here was watched failing on the
tablet. What is proven is the routing logic and that the previous code could not reach
`WarehouseConsole`. A tap-through on a provisioned terminal remains the final confirmation.

### Landed

`d4545ff1d fix(tablet): align warehouse and admin workspace routes and empty-hash fallback` — a peer
session's commit swept these four files in; the message describes the change accurately and all four
are intact in HEAD.

## Evidence retention

Device-side files pulled during this pass: `kasir.db` (+wal) and `store-default.sqlite` (+wal) in
the host temp dir, and the CDP evaluation transcripts quoted above.

---

# Re-verified live, with the ROLE axis measured (2026-10-03 ~08:12, round 12)

<!-- Audit stamp: 2026-10-03 · Budak-Korporat · status: MEASURED ON DEVICE · no source modified
     Round 6 established the tier lock-out on the true provisioned state. This pass adds the one
     axis the report never measured — ROLE — and it is CORRECT. The user-visible report that "it
     does not detect roles AND subscription tier" is therefore ONE defect, not two: the
     subscription-state gate blanks the whole grid, which erases the evidence that the role and
     tier gates behind it are working. Everything below was read off the live device. -->

The report has measured the tier axis four times and the role axis never. A report that says
"every card is locked" cannot distinguish "the gate is broken" from "the gate is right and the
state is wrong" — so this pass measured the role directly.

Device: Redmi `23073RPBFG` (Android 15), `mu.kasir.mobile` `0.0.41`, **debuggable** APK
(`dumpsys package … flags=[ DEBUGGABLE HAS_CODE ALLOW_CLEAR_USER_DATA ]`), pid `29127`,
`topResumedActivity=…/.MainActivity`, `Display State=ON`. Read over CDP (`adb forward
tcp:9222 localabstract:webview_devtools_remote_29127` → `Runtime.evaluate`), logged in as `budi`.

| Reading | Value |
|---|---|
| `.workspace-home-user-role` textContent | **`owner`** — role detected correctly |
| `[data-testid=workspace-tool-card]` (unlocked) | **0** |
| `[data-testid=workspace-tool-card-locked]` | **17** |
| the 17 lock badges | **all identical: `Subscription inactive`** |
| `.workspace-grid > *` | **1** (the Add Workspace card; Defect 1 unchanged) |
| `get_subscription_capabilities` | `{"tier":"free","status":"unavailable","state":"unavailable","isTrial":false,"trialEndsAt":null,"features":{},"maxLocations":1,"maxPosInstances":1,"maxWarehouses":0,"maxKdsScreens":0,"maxStaffUsers":1,"salesHistoryDays":90,"supportsQris":false,"supportsAnalytics":false,"addons":[],"supportsLoyalty":false,"supportsDailyDashboard":false,"supportsCloudSync":false,"offlineGraceDays":7,"expiresAt":null,"graceUntil":null,"isExpired":false,"locationCount":1,"staffCount":0,"terminalCount":0}` |

**Why 17 and not fewer — the role gate is working.** `roleAtLeast(roleName, access.minimumRole)`
(`WorkspaceHome.tsx:396-399`) runs FIRST and correctly admits all 17 for `owner`: the owner-only
tools (`features`, `data-management`) and the admin-only ones (`topology-editor`, `analytics`,
`cloud-sync`) are all legitimately visible to this role. Derived from the catalogue (not measured —
no manager login was taken), a `manager` would see **12** cards: 11 open plus the single locked
Settings card, which is the one entry carrying `lockBelowRole` (`tools.tsx:245`). So there is no
role defect on this screen.

**Why every caption is the generic one.** `unavailable` is not in the open set
(`WorkspaceHome.tsx:419-423`), so the first gate rejects before the tier check at `:425` is ever
reached. That is why no card reads "Requires Pro plan" / "Requires Premium plan" — the per-tier
captions are unreachable while the state gate is shut, and their absence is itself the proof that
the lock is the state gate and not the tier gate.

## Instrument note — `scripts/android-cdp.mjs` is dead on this host (cost 3 round trips)

Worth recording because the failure is *misleading*. `node scripts/android-cdp.mjs targets` fails
with:

```
android-cdp: mu.kasir.mobile is not running — launch it first
```

The app **is** running (`adb shell pidof mu.kasir.mobile` → `29127`; `ps -A | grep -i kasir` agrees).
The real cause is that Node cannot spawn `adb` in this sandbox: `execFileSync("adb", …)` throws
`EBUSY spawnSync adb EBUSY`, identically for `adb` and `adb.exe`, and with the SDK platform-tools
first on `PATH` — so it is the spawn, not the resolution. The script's `adbTolerant` converts that
throw into `""`, and `""` is then reported as "not running" *and* as "the installed APK is a release
build". Two wrong diagnoses from one swallowed error.

Working path: **do the forward from bash, then speak CDP from Node** — Node 22's global `fetch` and
`WebSocket` need no child process.

```bash
A="C:/Users/Dika/AppData/Local/Android/Sdk/platform-tools/adb.exe"
export MSYS_NO_PATHCONV=1
PID=$("$A" shell pidof mu.kasir.mobile | tr -d '\r')
"$A" forward --remove-all; "$A" forward tcp:9222 "localabstract:webview_devtools_remote_$PID"
curl -s http://127.0.0.1:9222/json      # targets, then ws://127.0.0.1:9222/devtools/page/<id>
```

then ~40 lines of Node: `fetch` the target list → pick `type === 'page'` → open the
`webSocketDebuggerUrl` → `Runtime.evaluate {expression, awaitPromise: true, returnByValue: true}`.
`awaitPromise` is what makes the decisive call usable, because the IPC returns a promise:
`window.__TAURI_INTERNALS__.invoke('get_subscription_capabilities')`.

The repo skill `android-ui-automation` points at `scripts/android-cdp.mjs` as the way to drive the
DOM; on this host that entry point is dead and should carry this note.

## Status after this pass

## Status after this pass

**Both defects are fixed, and most of the source in this report is committed.** The line above this
section is retained because it was true when written and this file keeps its corrections rather than
overwriting them; it is not the current state. The stamp at the top of the file is.

Committed by this session: the Fluent strings (`bcb4a5452`), the notice's tests (`ba69f826f`), the
provisioning tests (`e8b2726f8`), the linked-provision tripwire (`d8dade5dc`, consolidated in
`67c1fe483`, made self-describing in `37bce3c9e`), and the analysis in each round's section. Committed
by peers: the reconcile (`d35555bca`), the notice's CSS (swept into `268440251`), and the whole of
defect 1.

Outstanding: the notice JSX (blocked by another session's hunk in the same file), the `args.mode`
guard for the uncommitted Step 5b (same), and the quick-card defects (`d2b8e30e4`, `9daf8e795`, same).
One file and one hunk carry all three.

## ROUND 33: Subscription refresh wired on provisioning & license activation (committed in `bc8f06fd4`)

`useSubscription().refresh()` is now called upon:
1. `ProvisioningFlow.handleSubmit` success
2. `TabletAppShell.onProvisioned` & `AppShell.onProvisioned`
3. `LicenseActivationScreen` Google link, email code verification, email login, QR pair claiming, and license key activation
4. `TabletAppShell.onActivated` & `AppShell.ActivationFlow.onActivated`

## ROUND 34: Local provisioning subscription guard landed & linked tripwire unignored

`crates/kasirmu-core/src/db/provisioning.rs` now explicitly guards Step 5b subscription insertion with `if args.mode == ProvisioningMode::Local`. Linked provisioning leaves zero subscription rows, conforming to ADR-56. `a_linked_provision_leaves_no_bootstrap_subscription_row` in `crates/kasirmu-core/src/db/provisioning_tests.rs` is now unignored and passes. Acceptance command `cargo test -p kasirmu-core db::provisioning::tests` passed cleanly.

> last audited 05-10-26 by BK
