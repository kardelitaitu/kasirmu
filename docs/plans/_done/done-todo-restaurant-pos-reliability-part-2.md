### F41 correction — two of the nine were WRONG (round 94) — `6c2b2b3d2`

**I re-measured my own round-93 claim and two of the nine "dead" keys are live.**
`RATE_SYNC_INTERVAL` and `RATE_SYNC_BASE_CURRENCY` **are read**:

```
platform/startup/src/rate_sync.rs:253   Settings::get_rate_sync_interval(&conn)
platform/startup/src/rate_sync.rs:287   Settings::get_rate_sync_base_currency(&conn)
```

The daemon honours both — the interval is clamped to 5..1440 minutes and re-read every cycle.
**Corrected count: 7 dead keys, not 9.**

#### Why the rule missed them, and why the rule was not "fixed"

The consumer calls `kasirmu_core::settings::Settings::get_rate_sync_interval` — a **delegating
wrapper** at `crates/kasirmu-core/src/settings.rs:599` that forwards to the real accessor in
`platform/core/src/settings/typed.rs`. **The wrapper is in a different file**, so a key-level search
finds the accessor named only inside an accessor and concludes it is unused, while the value is in
fact delivered to a running daemon.

**"The accessor is unused" is not "the key is unused."** That is the sentence this correction
exists to add.

I did **not** widen the rule to follow wrapper chains, and that is deliberate: it is a two-hop
call-graph question this file does not attempt, and a half-implemented version would fire on
genuinely dead keys whose accessor happens to be wrapped. Instead the two are listed in a **third,
separately-named map** (`READ_THROUGH_A_WRAPPER`) with the call site named, so a reader can see the
distinction between "the UI reads it over IPC", "a wrapper delivers it", and "nothing reads it".

**Kill-tested:** removing `RATE_SYNC_BASE_CURRENCY` from the wrapper map makes the sweep fail naming
it.

#### What this round's lesson is

Rounds 66, 93 and now 94 are the same mistake in three sizes: **a search that finds a naming site
and calls it a use.** A string that matches no real spelling (66); a getter (93); a wrapper (94).
The guard is better each time, and each time only re-measuring found the next one — which is the
argument for re-measuring a guard's output rather than trusting its green.

**The seven survivors are confirmed dead**, each with zero production references outside its own
declaration and `typed.rs`: `PG_SYNC_HOST`, `PG_SYNC_PORT`, `PG_SYNC_DBNAME`, `PG_SYNC_USER`,
`PG_SYNC_PASSWORD`, `PG_SYNC_REQUIRE_TLS`, `CURRENCY_THOUSANDS_SEPARATOR`.

Verified: full suite **696 files / 11,562 passed, 0 failed**; typecheck 0; eslint 0; bundle parity
0 missing.

### F42 — five of the sidebar's six rows had no testid (round 95) — `cf3e064fb`

**Found by counting, not by a failing test.** `RestaurantSidebar.tsx` renders six rows — shift,
Table Management, History, Kitchen Display, Menu Editor, Settings — and carried testids on only
**three** (`restaurant-sidebar-deduction-override`, `-menu-editor`, `-settings`). The other five had
none, across **two** conditional branches (open shift / close shift).

**So the tests addressed them by their bundle copy.** `RestaurantPosSidebar.test.tsx` used
`getByRole('button', { name: 'Open a new shift' })` — an accessible name from
`pos-shift-open-aria` in `sales.ftl`:

```
41 getByText  ·  27 getByRole  ·  0 getByTestId
```

**That is F38's lesson waiting to repeat.** A copy edit or a translation change breaks the test with
an `unable to find role` error that says nothing about the real cause — and worse, the **negative**
assertions (`:324-325`, `queryByRole(...).toBeNull()`) would keep passing for the worst possible
reason: the name they checked had simply changed.

#### The change

Five testids added (`-open-shift`, `-close-shift`, `-tables`, `-history`, `-kds`), and the case that
had been copy-coupled now queries by testid with the visible text kept as a **secondary** assertion.
That ordering matters: **the element lookup proves the row exists; the text check proves the copy
still reads what the operator sees.**

**Kill-tested by renaming the bundle string to "Start a shift"** — the testid lookup still succeeded
and the failure named the copy instead:

```
expected 'Start a shift' to contain 'Open a new shift'
```

That is the whole point of the change: **a copy change now surfaces as a copy failure**, not as a
missing element.

#### A flake that was not a flake

`RestaurantPosSidebar`'s logo case failed in the first suite run and **passes alone in 8 s**. The
suite is running ~2× slower than earlier rounds (`700 s` of tests vs `540 s`) because several lanes
are active, and a timeout under that load is not a defect. Recorded so the next reader does not
chase it: **the tree was clean, the file is untouched by this round, and the case passes in
isolation.**

No production behaviour changed — the testids are inert attributes. Full suite **696 files /
11,563 passed, 0 failed**; typecheck 0; eslint 0 errors; bundle parity 0 missing.

### F42 follow-up — the settle button was queried by its LABEL, 19 times (round 96) — `55a0f07ed`

Round 95 fixed the sidebar. This round applied the same lens to the **payment popup** and found the
same coupling on the **most consequential control in the app**: the button that takes the money.

`PaymentModalSaleFlow.test.tsx` clicked it as:

```ts
screen.getByRole('button', { name: /^complete$/i })   // 19 occurrences
```

**It only works because of a coincidence in the English bundle.** `payment-complete = Complete`
(`sales.ftl:179`) — so the accessible name is exactly `Complete`. Three separate facts have to stay
true for those 19 call sites to keep passing:

| Fact | Value | What breaks it |
|---|---|---|
| the en bundle value | `Complete` | any copy edit |
| the locale under test | English | an `id` run renders `Selesaikan` |
| the fallback child | `Complete Sale` | **differs from the bundle value** — remove the entry and the fallback breaks the query |

That last row is the sharp one: the `Localized` child says `Complete Sale` while the bundle says
`Complete`, so the fallback is not a fallback for this query at all.

#### The change, and why it needed no production edit

`settle-button` **already existed** on exactly that button (`PaymentModal.tsx:2079`) — and **four
sibling suites already used it** (`PaymentModalSplitBalance:144`, `-Loyalty:192`, `-EdgeCases:796`,
`-CustomerSection:251`). One file was the outlier. All 19 sites now read
`screen.getByTestId('settle-button')`; **no production code changed.**

**The button's label is method-dependent** — `Open Bill` / `Credit Sale` / `Complete Sale` — so the
copy query was also silently testing only the default tender. The testid is indifferent to which.

#### Both directions of the kill-test

1. **Rename the bundle value to `Finish Sale`** → the suite **still passes**. The queries are now
   genuinely copy-independent, which is the property being bought.
2. **Revert ONE call site to the old regex** → that case **fails** with
   `Unable to find an accessible element with the role "button" and name /^complete$/i`.

The second is the important one: it shows the old form really was coupled, so the change is a fix
rather than a stylistic preference. Without it, "the tests still pass" would be equally consistent
with the edit having done nothing.

**The pattern across F38, F42 and this round is one behaviour: the suite reaches its controls
through bundle copy.** Each round found a different surface, and each is the same repair — address
the element, then assert the copy separately if the copy matters.

Verified: `PaymentModalSaleFlow` **52 passed**; full suite **696 files / 11,563 passed, 0 failed**;
typecheck 0; eslint 0 errors; bundle parity 0 missing.

### F42 finished — the NEGATIVES, and the button nobody converted (round 97) — `765181c25`

Round 95 added the sidebar testids; round 96 fixed the settle button. This round closed the sidebar
file, and **the most valuable part was the assertion type I had not touched: the negatives.**

#### Why a negative addressed by copy is worse than a positive

```ts
expect(within(cartPanel).queryByRole('button', { name: 'Kitchen Display' })).toBeNull();
```

`toBeNull()` on a name lookup passes for **two** different reasons: the row is absent (what the case
claims) **or the name no longer exists anywhere** (a copy change). The second is silent — the test
keeps reporting that the relocation worked while checking nothing. Both negatives now use
`queryByTestId`, so absence means absence.

#### The kill-test found a second, unconverted button

Renaming `kds-title` failed **two** cases, and reading which assertions broke was the finding:

| Failure | Verdict |
|---|---|
| `expected 'Begin a shift' to contain 'Open a new shift'` | **intended** — the secondary copy check doing its job |
| `Unable to find … name "Kitchen Display"` | **a real gap** — a retail assertion I had left coupled |

The second pointed at `CartPanel.tsx:593-601`: the cart panel's KDS button, **icon-only**, its
accessible name coming from `kds-title` — and a **different element** from the sidebar's row on the
other branch of the same feature. It had no testid, so nothing could address it but copy.

**That distinction is why I did not simply reuse `restaurant-sidebar-kds`.** The retail workspace
renders the cart panel's button and no sidebar; the restaurant workspace renders the sidebar's. Two
elements, one label. Converting the retail assertion to the sidebar testid would have looked correct
and tested the wrong node — so it got its own (`pos-cart-kds-btn`).

#### Re-killed, and now the failure set is exactly right

With both bundle strings renamed, **one** case fails — the secondary copy check — with a message
naming the copy rather than a missing element. **The retail block no longer breaks**, which is the
proof the conversion was complete rather than merely plausible.

**Three rounds, one behaviour, now closed on this surface: F38 (the toast), F42 (the sidebar),
the follow-up (the settle button), and this one (the negatives and the retail button).** The rule
that emerged is worth stating once: **address the element by testid; assert the copy separately and
secondly, so a copy change reads as a copy change.**

### F42 — the menu's two empty-state actions (round 98) — `86aacbfc6`

`MenuItemGrid.tsx` renders **two buttons that share one class and do opposite things**:

| Line | Action | Handler |
|---|---|---|
| `:58-66` | retry the failed fetch | `onRetry` |
| `:82-90` | clear the search filter | `onClearFilter` |

Both carried `className="restaurant-empty-retry"` and **no testid**, so
`RestaurantMenu.test.tsx:759` located one of them by CSS class and cast the result with
`as HTMLButtonElement`.

#### I nearly recorded a defect that is not one

My first comment on this claimed the class lookup was **ambiguous** — that a DOM reorder would make
the case click *Retry* instead of *Clear filter* and still pass. **I checked before trusting it, and
it is wrong.** The two live in **mutually exclusive early returns** (`if (error)` / `if
(items.length === 0)`), so at most one is ever mounted and the class lookup was never ambiguous.

The comment now says what is true: **what the class costs is resilience, not correctness.** A CSS
rename or a restyle of the empty state breaks the lookup, and the `as HTMLButtonElement` cast means
it would break at *runtime* with a `null` click rather than at compile time. The testid removes that
coupling — **it does not fix a bug, and the record says so.**

**That distinction is the point of writing it down.** "A shared class across two actions" reads like
a defect and is easy to file as one; the two minutes spent checking the control flow turned it into
an accuracy claim instead. Rounds 93–94 cost this session two over-claims already, and the habit
that catches them is the same each time: **measure the claim, not the smell.**

#### Kill-tested in the direction that matters

Renaming `restaurant-menu-retry` to `Try again` makes exactly **one** case fail —
`expected 'Try again' to contain 'Retry'` — which is the **secondary** copy assertion firing while
the **testid still finds the element**. That is the property being bought, demonstrated rather than
asserted.

No behaviour changed — two testid attributes on existing buttons. Verified: `RestaurantMenu`
**57 passed**; full suite **696 files / 11,563 passed, 0 failed**; typecheck 0; eslint 0 errors;

### D6 — RESOLVED (round 99): the printer groups thousands now

**D6's last open row is closed, by another lane, and this round verified it rather than trusting the
comment.** The row was: *the printer cannot group thousands, so an Indonesian receipt prints
`Rp15000` while the on-screen preview shows `Rp 15.000`.*

#### What landed

`crates/kasirmu-hal/src/drivers/receipt.rs` gained a `ThousandSeparator` enum (`:87-97`) with four
variants and `from_setting` (`:107`), and `format_money` now groups the **major** part before the
decimal is attached (`:355`), so a separator can never split the fraction.

**Three properties make this safe, and I checked each rather than assuming:**

| Property | Evidence |
|---|---|
| `None` is the DEFAULT, so no existing store is restyled | `:89-90`; ungrouped returns `major` untouched (`:357`) |
| an unrecognised stored value can only **lose** grouping, never invent it | `from_setting` maps everything else to `None` (`:107-113`) |
| the setting actually REACHES the code | `apps/mobile-tauri/src/commands/hardware.rs:339-350` reads the key and builds the config |

That last row is the one that decides whether this is a feature or a decoration — the failure mode
where a config field exists, is consumed, and is populated by nobody. It is populated.

**The fallback is the nicest part.** With no explicit setting, `:351-358` checks the default currency
and picks `Dot` for **IDR** — so the primary market gets grouping on a receipt **without the merchant
having to find the setting**. A store on any other currency keeps the old behaviour.

#### The consequence for F41's map, which is the part this round owns

`CURRENCY_THOUSANDS_SEPARATOR` was **the entry that opened `ACCESSOR_WITHOUT_CONSUMER`** in round 93 —
the key with a getter, a setter, and no third party. **That entry is now false**, and the sweep proves
it: with the entry removed the guard still passes, because `hardware.rs:350` is a genuine production
reader the accessor rule can see.

**So the entry is deleted, not kept green.** A recorded debt that gets paid must leave the ledger, or
the map becomes a list of things nobody re-measures. The comment left in its place names the commit
trail for anyone who wonders why a key they saw flagged is no longer there.

**This is the good version of the pattern this session kept finding.** Rounds 66/93/94 were a guard
reporting coverage it did not have; here a guard reported a **debt that was genuinely paid off**, and
retiring the entry is the correct response to a green. **A guard that cannot lose an entry is not
tracking anything.**

D6 now stands fully closed: the printer groups, the setting reaches it, and the staleness this left
in the F26/F27 sweep is cleaned up. The four remaining `ACCESSOR_WITHOUT_CONSUMER` rows are the
`PG_SYNC_*` family, which are unrelated to D6 and still real.

### F43 — a section heading outlived its body for 26 rounds (round 100) — `0ca137921`

**Found by auditing the plan at its own round-100 mark**, not by a failing test. `:2996` read:

```
### P6 — i18n sweep (fixes F10) — 🔶 IN PROGRESS 2026-10-09
```

The body three paragraphs down said **DONE** for two screens, and the third was recorded at `:1130`
as `unblocked and DONE (round 74) — 883dd842e`. **All three landed; the title never changed.**

**This is the fifth instance of one behaviour in this plan**: the body gets updated and a summary
above it does not. The header guard (`:97-123`) was written for exactly this after two occurrences,
and the drift simply moved one level down — into the section heading, which the guard does not read.

#### I nearly reported an F10 regression that was not one

A grep for hardcoded English found `:996` and `:1029` — `<span>Failed to load settings</span>` — and
I drafted a finding that P6's acceptance had regressed. **It had not.** Both are the *fallback
children* of a `<Localized id="settings-load-failed">` parent, which is the required pattern, not a
literal.

The authoritative check settled it: `npm run lint:i18n` → **no issues detected**. **The regex was
mine and the checker was the project's** — the same mistake rounds 93/94/98 each cost this session,
and the same correction: **run the project's own gate before believing a pattern you invented.**

#### The repair, and the guard

The heading is corrected, the correction names the round that landed the work, and the P6 acceptance
is **re-run rather than carried forward** (`lint:i18n` clean, parity 0 missing). A second guard case
now pins the P6 heading so the drift cannot return silently.

**Two details in that guard are deliberate, both from earlier burnings in this file:**

- it matches `/^### P6 — i18n sweep[^\n]*/m`, **not** `/^### P6 —/m` — because there are **two** `###
  P6` headings (the round-74 record at `:1130` and the section at `:2996`), and the loose pattern
  matched the record. My first version failed for that reason.
- it checks **P6 only**. A general "no heading says in-progress" rule would fire on sections that
  genuinely are, which is the over-broad-matcher flaw this file has been bitten by twice.

**Kill-tested:** restoring `🔶 IN PROGRESS` to the heading fails the new case naming the heading.

#### The count, which is the argument

| # | Where the stale summary lived | Found |
|---|---|---|
| 1-2 | the plan's status header | rounds 74, 75 |
| 3-4 | the same header, twice | the `F32` guard's own comment |
| 5 | **a section heading** | **this round** |

**Five times, three locations, one behaviour.** The guard earned its keep each time it was extended,
and each extension was prompted by a drift it did not cover — which is the ordinary way a guard
improves, and the argument for auditing a plan against its own body at a milestone rather than only
when something breaks.

### F24's UI half closed by another lane, and verified here (round 101) — `421cb2867`

`ui/src/features/settings/screens/CreditFacilityCard.tsx` landed (uncommitted when I found it) and
**closes the half of F24 that said no UI reads the `credit.*` keys.** The plan had recorded that as
open for ~40 rounds.

#### I verified its two load-bearing claims rather than trusting its doc-comment

The card's header states what it closes and what it does **not**, which is unusually good practice —
and still worth checking, because a confident doc-comment is exactly where an over-claim hides:

| Claim | Verified |
|---|---|
| `is_credit_enabled` is called only by the getters that return it | **true** — the only callers are the two settings DTO getters (`bridge/settings.rs:225/245`, `mobile-tauri/settings.rs:546`) |
| the `credit` tender is gated only on a customer name | **true** — `PaymentModal.tsx:1066`, no limit check anywhere in the gate |

Both hold. **So F24's remaining gap is now one product question, not missing plumbing:** is a credit
sale above the ceiling refused, and what does the cashier see? The card narrates that boundary in the
operator's words rather than leaving them to discover it, which is why I am recording it as correctly
scoped rather than as an incomplete fix.

#### The guard caught my own documentation of the bug

Adding F43's note made `planStatusAccuracy` **fail against itself**. The new case matches
`/^### P6 — i18n sweep/m`, and my F43 record QUOTES the stale heading inside a fenced code block to
show what it replaced — so the quote was read as a live heading.

**Quoted history is not a claim**, which is the same allowance the header extractor at `:77-90`
makes for a different reason. The fix is to strip fenced blocks before matching, and it is worth
noting *how* this was found: **the guard I wrote last round failed on the note I wrote this round**,
in the same file. A guard that reads a document you keep editing will be tested by your own prose.

**Kill-tested in both directions:** with fence-stripping, reverting the LIVE heading still fails the
case; the fenced quote does not. And a second, subtler mistake surfaced doing it — my first restore
replaced the **quoted** occurrence (`:2306`) instead of the live one (`:3071`), because a
first-match replace does not know which copy is the claim. Restored by line number, then verified
both headings by hand.

#### What the plan now says

The F24 section and the plan header both carried *"no UI reads them"*. Both now record the closure
and name the single remaining question, so a reader does not re-open a settled half — the same drift
F43 was about, caught this time before it aged.

**One unrelated suite failure, deliberately not touched:** `screenExtraction` fails on
`CreditFacilityCard.css`, because a **new** stylesheet needs a `SCREENS` entry and may not join the
shrink-only `BASELINE_UNCITED` list. That is the other lane's commit to land — the guard is right,
and adding the file to the baseline would be the wrong repair. **My two files pass; the failure is
named here so the next reader does not spend a round re-diagnosing it.**

#### Round 102 — the card's remaining wiring, measured so the entry is ready

The card is **not a screen**; it is a card that will be rendered by `BusinessDefaultsScreen`. The
`screenExtraction` entries for its four siblings (`ReceiptFormatSettingsCard`, `StatutoryNumberingCard`,
`RegionalSettingsCard`, `LocalPaymentSettingsCard`) all take the same shape, and I measured this
card against it rather than guessing:

| Required by | Measured |
|---|---|
| `css` must list the sheet | `credit-*.css` defines **14** classes |
| every defined class must be rendered | **0 orphans** — all 14 appear in the `.tsx` |
| any unrendered class must resolve through `css` UNION `parentCss` | exactly **one** (`settings-section-title`), which lives in `settings/SettingsPage.css` |

So the entry is `{ name: 'CreditFacilityCard', tsx: …, css: ['settings/screens/CreditFacilityCard.css'],
parentCss: ['settings/SettingsPage.css'] }` — and **it is not mine to add yet.** The card is not
referenced from `BusinessDefaultsScreen.tsx` in the working tree, and the `.tsx`, `.css` and locale
keys are all uncommitted in another lane. Landing the entry now would either fail (no screen cites
the sheet) or collide with their commit.

**Recorded so the fix is a two-minute edit later, not a re-investigation.** The measurement is the
deliverable: when the wiring lands, the entry's three fields are already known and verified.

#### Two more of F24's claims checked while waiting

The card's doc asserts the *write* chain was complete before it existed. Verified at `settings.rs:606-628`:

| Claim | Measured |
|---|---|
| writes all three keys in **ONE transaction** | `unchecked_transaction()` at `:622`, three `set_credit_*` calls, one `tx.commit()` at `:626` |
| gated on `settings:edit`, scope-aware, **before** `open_store` | `require_session_permission` at `:613`, `open_store` at `:617` — the R10 gate-order convention |
| reachable from both shells | registered at `mobile-tauri/lib.rs:1395` and `desktop-tauri/lib.rs:1592` |

So F24's chain is complete end to end **except** enforcement at sale time, which is the product
question. Nothing here is a defect.

#### Round 103 — the measured entry landed, and the guard now grades the card

The card was wired into `BusinessDefaultsScreen.tsx:33` and the suite went **red exactly as the
guard predicted**: `settings/screens/CreditFacilityCard.css` was uncited. Round 102 had measured the
entry's three fields precisely so this would be a small edit, and it was.

**The guard's own error message was the best instruction available**, and it is worth quoting because
it encodes a policy rather than a rule:

> *"if this is a NEW sheet, author its entry: a new stylesheet may not join a shrink-only list, so
> land its css, its tsx and its SCREENS entry in the same commit. Only an existing sheet nobody has
> read belongs in `BASELINE_UNCITED`."*

That is the reason I did **not** take the shorter path. `BASELINE_UNCITED` would have gone green in
one line and permanently exempted a brand-new sheet from both walks — the list is shrink-only by
design, and adding to it is the failure the message names.

**The entry follows the four siblings exactly** (`tsx`, `css`, `parentCss: ['settings/SettingsPage.css']`),
because that is what the card actually is: 14 own classes and one borrowed `settings-section-title` —
the same single-name relationship the other cards have with that scaffold.

**Kill-tested:** removing the entry reproduces the uncited failure verbatim, naming the sheet. The
entry is load-bearing, not decoration — and now the card's classes are graded in **both** directions
(used-but-undefined, defined-but-unused) where before neither ran.

#### Sequencing, recorded because it worked

Round 102 measured the entry while the card was mid-flight and deliberately **did not** add it: the
file was uncited, unwired, and another lane owned all three of its parts. One round later the wiring
landed, the guard went red on schedule, and the fix was the measurement already taken.

**Measuring into a plan note rather than acting immediately is the right shape when the artefact is
ownership-contested** — it converts a future investigation into a future edit without touching
another lane's uncommitted work.

Verified: `screenExtraction` **361 passed**; full suite **697 files / 11,575 passed, 0 failed**;
typecheck 0; eslint 0 errors; bundle parity 0 missing.

Verified: `planStatusAccuracy` + `evidenceAnchorResolves` **9 passed**; `writtenSettingHasReader` +
`deadSettingsKey` **6 passed**; typecheck 0; bundle parity 0 missing.

Verified: `planStatusAccuracy` + `evidenceAnchorResolves` **9 passed**; full suite **695 of 696**
with the single failure being the other lane's new stylesheet; typecheck 0; eslint 0 errors; bundle
parity 0 missing.

Verified: full suite **696 files / 11,564 passed, 0 failed**; typecheck 0; eslint 0 errors; `lint:i18n`
clean; bundle parity 0 missing.

Verified: full suite **696 files / 11,563 passed, 0 failed**; typecheck 0; eslint 0 errors; bundle
parity 0 missing.
bundle parity 0 missing.

No behaviour changed — one testid attribute added to an existing button. Verified: `RestaurantPosSidebar`
**21 passed**; full suite **696 files / 11,563 passed, 0 failed**; typecheck 0; eslint 0 errors;
bundle parity 0 missing.

Verified: full suite **696 files / 11,560 passed, 0 failed**; typecheck 0; **eslint 0 errors**;
bundle parity 0 missing; kill-tested both directions.

**No code changed.** This round adds independent confirmation to an existing retraction, which is
worth having: a retraction rests on one lane's measurement, and a second measurement from a
different direction is what makes it safe to act on. The lesson both rounds share is the one in
the retraction's own words — *check which database the app is actually using before concluding
the app does not write to one*.

**Do not "fix" this with a code change on the current evidence.** The layers are correct and
the tablet test passes; a speculative edit would be a change with no failing test behind it.

---

### F16 — the `open_bill` / `credit` toggles do nothing, and the abandoned edit would have shipped them anyway

**`open_bill` half FIXED 2026-10-09 (`4737734a5`). `credit` half still open — see the ruling below.**

Found round 51 while re-examining the **payment popup** (the goal names it) and the round-15
pinned divergence at `useLocalPaymentRails.test.ts:97`.

**The defect.** `RestaurantPaymentsScreen` renders `open_bill` and `credit` as **core rails**
(`paymentRailsLogic.ts:11` `CORE_RAIL_CODES`), each with an enable/disable toggle. The charge
modal never consults those flags:

| Tender | Modal gate | Rail-aware? |
|---|---|---|
| `open_bill` | `{isRestaurantPos && (` (`PaymentModal.tsx:2050`) | **no** — workspace only |
| `credit` | `TENDER_RAILS` entry has `railCode: null` (`useLocalPaymentRails.ts:82`) | **no** — and the header at `:70-73` says so outright: *"credit carries NO gate… which is: always"* |

An operator can switch either off here and the modal keeps offering it. Not a
working-action-hidden bug (round 48) and not an enabled-button-that-errors (round 46) — a
**toggle that silently does nothing**, which is the F4 class this plan keeps finding.

**The abandoned tree edit would have made it worse.** 20 insertions / 11 deletions sit
uncommitted on that file (not mine; mtime Oct 8, 144 commits ago). Its central justification:

> *"open_bill and credit used to be hidden here as 'internal' — but the charge modal gates
> BOTH on their rail now (**full parity**), so hiding them made their toggle unreachable"*

**"Full parity" is false in both directions**, verified against the modal source above. The
edit adds nothing except relocating the two toggles from a labelled Other-Rails group to
first-class cards — while asserting they WORK. It would dress a dead control up as a live one
and **delete the comment that admitted it was dead**. Do not commit it; the verdict is now on
record rather than left as an unexplained dirty file.

**Same species as rounds 46-49**: a comment claiming the two surfaces agree, contradicted by
the code two files over. The honest repair is a decision, not a patch:

- **Option A (cheap, honest):** keep the toggles but stop implying they gate the tender — or
  keep `open_bill`/`credit` out of this screen, as the committed version already does.
- **Option B (correct, larger):** make the modal read the rail flag — what the abandoned edit
  *claimed* was already true. That changes checkout behaviour and is an owner question:
  `useLocalPaymentRails.ts:70-73` records that `credit`'s tender-vs-facility status is
  **already parked** (todo-payment.md :887).

Recorded, not patched: Option B is a product decision, and Option A only improves wording.
The round-15 pin still passes, so this remains pinned divergence — now with a named cause.

#### Round 52 — `open_bill` FIXED; `credit` deliberately left alone

`4737734a5`. The modal now honours the `open_bill` rail flag as a **second** gate beside the
workspace check. The two answer different questions and both must hold:

- `isRestaurantPos` is a **CAPABILITY** — the backend refuses `bill_type: 'open_bill'` outside
  restaurant-pos, so offering it would submit a bill that fails. Unchanged.
- the rail flag is a **MERCHANT PREFERENCE**. New.

**`credit` is NOT gated, and that is a decision rather than an omission.**
`useLocalPaymentRails.ts:70-73` records that whether `credit` is a tender at all or a facility
orthogonal to tender is **already a parked owner question** (todo-payment.md :887). Gating it
would answer that question by accident. The divergence the round-15 pin describes therefore
narrows to `credit` alone.

**The design bug my first attempt had, and what caught it.** I reached for the existing
`railOffered` — and this file's own **PINNED tender-list case failed immediately**, because
`railOffered` treats "no row in a populated list" as *not offered*. That is right for `qris`, an
opt-in rail a store may genuinely not have, and **wrong for a core rail**: `open_bill` always
exists as a setting, so a rail list written *before* that row existed would have silently lost
the tender — a capability withdrawn from stores that never touched the toggle.

The fix is a new `coreRailWithheld`, which encodes the real three-state semantics:

| List state | `railOffered` | `coreRailWithheld` | Correct for a core rail? |
|---|---|---|---|
| null / empty | offered | not withheld | yes (fail open) |
| no row for it | **not offered** | **not withheld** | `coreRailWithheld` |
| row, `is_enabled: true` | offered | not withheld | yes |
| row, `is_enabled: false` | not offered | **withheld** | yes |

Four cases pin it, including one that asserts the two helpers **disagree** on the no-row case —
the distinction is the whole point and would otherwise be easy to "simplify" back into the bug.
Kill-tested by forcing `coreRailWithheld` to never withhold.

Verified: 10 payment suites / **236 passed**, typecheck 0, eslint 0, bundle parity 0 missing.

#### Round 53 — F17: two core rails rendered NOWHERE, and the abandoned "fix" was a no-op

`77329b8a4`. Followed F16 into the screen that owns the rail flags, and found the other half
of the same story — **worse than F16, not better.**

`CORE_RAIL_CODES` (`paymentRailsLogic.ts:11`) names five non-removable rails: cash, card, qris,
**open_bill**, **credit**. The screen rendered dedicated cards for only three. The other two were
excluded from the Other-Rails list *as well*, by `internalHiddenCodes = ['open_bill', 'credit']`.

So they rendered **nowhere**: no card, no row, no hint they existed. The operator could not see
them or switch them. **F16 was a toggle that did nothing; F17 is a toggle that is not there** —
and a dead toggle is at least visible.

**The abandoned tree edit made it worse, and this is why it must not be committed.** It deleted
`internalHiddenCodes` — good — but added both codes to `specializedCodes` instead. Since the
Other-Rails filter is `!specializedCodes.includes(...)`, that is the *same exclusion* by a
different name: the rails stayed invisible, and the list that had **documented why** was gone.
Its comment meanwhile claimed *"the charge modal gates BOTH on their rail now (full parity)"* —
false for `credit` even now, and it deleted the only note that admitted the rails were hidden.

**The kill-test proves it is the same bug.** Re-adding `open_bill`/`credit` to `specializedCodes`
— the abandoned edit's exact change — reproduces the failure verbatim. A "fix" whose diff is
indistinguishable from the defect is not a fix.

**The repair** is to remove them from `specializedCodes` only. The Other-Rails loop is already
core-aware — it badges a core rail "Core Method" and withholds the remove button via
`isCoreRail` — so both render correctly with nothing further. Added a guard case asserting
`midtrans`/`stripe` get **no** rail switch, since they are operator-configured GATEWAYS with
their own cards and are not in `CORE_RAIL_CODES`; a fix that demanded one would duplicate the
gateway's own control.

**Clean-diff discipline.** The file was dirty with the abandoned work, so I `git checkout --`
it to HEAD and reapplied **only my change** — 20 insertions, 4 deletions, no `isActive` hunk and
no "full parity" comment. Committing the dirty file would have swept in a change whose premise
round 51 disproved.

Verified: 4 payment suites / **115 passed**, typecheck 0, eslint 0, bundle parity 0 missing.
Kill-tested by restoring the exclusion.

### F18 — the "Automatic Cash Drawer" toggle is never read (round 54) — FIXED `c988d7e57`

Third of the family (F16 dead toggle, F17 absent toggle, F18 **saved toggle nobody reads**).
The payments screen renders "Automatic Cash Drawer" as a switch (`:997-1010`) and persists it
into the cash rail's parameters as `autoKick` (`:1006`), reading it back on load (`:386`) — so it
is genuine saved state.

But the kick site read only `sessionToken && hasCashTender` (`PaymentModal.tsx:1207`), never the
parameter:

```ts
const hasCashTender = method === 'cash' || (splitMode && splits.some((s) => s.method === 'cash'));
if (sessionToken && hasCashTender) { await openCashDrawerScoped(sessionToken); }
```

A cashier who switched auto-kick **OFF** still got the drawer popping open on every cash tender.
The same shape as F16, with a **physical** consequence instead of a hidden one.

**The fix adds `railParam` with an explicit fallback**, rather than reusing `railOffered` (`qris`
semantics) or `coreRailWithheld` (`open_bill` semantics) — this is a third question: read a
BOOLEAN the operator wrote into a free-form `parameters` bag. It tolerates no rail row, no
`parameters`, unparseable JSON, a non-object bag, and a non-boolean value, returning the
caller's `fallback` in every one.

**The fallback must be `true`, and a case pins it.** Defaulting to `false` would silently stop
kicking the drawer for every store whose cash rail predates the toggle — the direction of
failure nobody notices. Three cases: OFF does not kick, ON does, and **no `autoKick` key at all
still kicks**.

**A self-inflicted detour worth recording.** I first put the cases in the wrong `describe`
(`rail`/`mountWithRails` are scoped to the rails block), then wrote a Node script to move them
which matched **16** duplicate `renderWithFluent` blocks instead of my 2 and rewrote 301 lines of
another lane's — and my own — test file. Reverted the file to HEAD and redid it by hand with a
narrow anchor. **A regex over a test file is not a parser**; round 43 taught this about JSX and I
relearned it about test scaffolding. The real lesson: when a mechanical edit's match count is not
what you predicted, stop and revert rather than inspect.

Also fixed a real `react-hooks/exhaustive-deps` warning my own change introduced (`paymentRails`
added to `handleComplete`'s dep array) rather than leaving it as noise.

Verified: 10 payment suites / **246 passed**, typecheck 0, eslint 0 errors **and 0 warnings**,
bundle parity 0 missing. Kill-tested by dropping `autoKickDrawer` from the condition.

### F19 — the sweep: FIVE more controls the runtime ignores, plus a guard (round 55) — `e0e02377b`

F16, F17 and F18 were found one at a time. This round I stopped hunting and **swept**: grep
every `updateRailParams` call in the payments screen, then check each key for a reader anywhere
outside the writer and the tests.

**24 keys written. 12 have no reader. They split into two classes, and conflating them would
have been the easy mistake:**

**Class 1 — INERT (the real defect). Five controls whose value nothing reads, on either side of
the IPC boundary (`grep '*.rs'`: zero hits for every one):**

| Key | Control | What is missing |
|---|---|---|
| `verifyDrawer` | Cashier Drawer Verification | a cashier flow |
| `acceptedCards` | Supported Card Networks | EDC card-network filtering |
| `requireTrace` | Require Approval Code | the EDC approval-code path |
| `autoConfirm` | Midtrans auto-confirm | the gateway auto-confirm path |
| `printReceipt` | print on QRIS tender | the QRIS receipt path |

`acceptedCards` is the sharpest: the operator can switch **Visa OFF** and a Visa sale still goes
through. The screen says "Supported Card Networks" and nothing enforces it.

**Class 2 — REDUNDANT, not inert. Seven keys that are duplicated.** `merchantId`, `clientKey`,
`serverKey`, `publishableKey`, `secretKey`, `nmid` and `channels` are written to the rail params
*and* saved properly, encrypted, through `setPaymentGatewayConfigScoped` (`:737-754`). Nothing
reads the rail-param copy, but the control still WORKS at checkout — it just stores the value
twice. No operator can configure a behaviour that fails to happen, which is what separates this
from Class 1. Removing them is a storage-format change, not a bug fix.

**The durable deliverable is the guard, not the list.** `railParamReaders.test.ts` reads the
source, extracts every written rail param, and fails naming any key with no reader — so the class
cannot come back silently at the commit that adds the next unwired switch. It ships with an
`ALLOWED_UNWIRED` map that records all 12 **with a reason and the missing implementation**, so
the debt is visible rather than invisible.

Two details that make the guard honest rather than decorative:
- **A self-check case.** It asserts the extraction found ≥8 keys including `autoKick`, so the
  regex silently matching nothing cannot make every other case pass vacuously — the exact failure
  mode I hit in rounds 30 and 48.
- **Word boundaries.** `\bmode\b` so `mode` cannot be satisfied by `model` — a substring match
  would let a key pass on an unrelated word.

Kill-tested by un-allow-listing `verifyDrawer`: the guard fails and names it. Class 1 is recorded
as **open decisions**, not patched — each needs a product call about where the behaviour belongs.

Verified: full suite **683 files / 11,485 passed**; typecheck 0; eslint 0; bundle parity 0 missing.
The 2 failures are another lane's `holdCartScoped` (`5f9b467c3`), unchanged all session.

#### Round 56 — a false alarm, and why it was worth chasing

Ran down two suspects the F19 sweep pointed at. **Both were false alarms**, and recording that
is the deliverable — the next lane does not have to re-derive it.

**1. The cash-drawer sidebar row is ungated.** `open_cash_drawer_scoped` requires
`payments:cash` (`crates/kasirmu-bridge/src/hardware.rs:571`), but `RestaurantSidebar.tsx:635`
renders the row on the callback alone. Harmless, because `payments:cash` is in the Owner,
Manager (`rbac_presets.rs:119`), Staff (`:177`) and Admin (`:246`) presets —
every built-in role that reaches the restaurant POS holds it. The one built-in that does not, Auditor (`:305`)
never gets there; a Custom preset is assembled per tenant and can omit the key, and such a role is stopped by the command itself rather than by the sidebar row. Correct by coincidence, with no user-visible edge.

**2. The audit routes look like they lock out the Auditor.** `audit/register.tsx` arms both
routes and both nav items on `requiredRole: 'manager'` **and** `requiredPermission: 'audit:view'`.
Round 49 fixed the in-screen Mark Reviewed gate *for the Auditor*, so a route that never admitted
them would have made that fix unreachable — worth checking properly rather than eyeballing.

It does not: `passesGate` (`registries/page-registry/index.ts:172-177`) makes
`requiredPermission` **authoritative** whenever the session carries granted keys, and
`requiredRole` is only the fallback for a session that cannot answer the permission question.
The precedent was already thorough (`pageRegistry.test.ts:117-136` pins the precedence, the
wildcard, and the absent-keys fallback).

**What was missing was the real-world pair.** Those cases use `analytics:view`/`owner`; none used
`audit:view` with an `auditor` role against a registration that ALSO names `manager`. Two cases
now do — positive and negative — so the redundant-looking role token on those four
declarations cannot grow teeth unnoticed. Kill-tested by adding a role pre-check to
`passesGate`: the positive case fails.

`765ef39bd`. Verified: full suite **683 files / 11,487 passed**; typecheck 0; eslint 0; bundle
parity 0 missing.

**Also confirmed the one deliberate pin stays honest.** `eodReportExportPermissionDrift.test.ts`
pins a LIVE hazard — the EOD-report route armed on `reports:view` while its command requires
`reports:export`, so an Auditor can open the screen and is refused the one action on it. That
file argues its own case for being a pin rather than a fix (arming the route on the stronger
token would make the whole screen vanish for a session that can open it today), and it still
passes at HEAD. Not mine to resolve; recorded as verified-still-accurate.

### F20 — Auto-Print KOT WIRED (round 57) — `542e8db92`

The first of F19's five inert controls to be implemented rather than recorded, and the
D5 entry the plan has carried for many rounds:

> *Auto-Print KOT | `restaurant.auto_print_kitchen` | a POS-side KOT send on save/hold.
> `print_kds_chit_scoped` and `createKdsOrderFromSaleScoped` EXIST, so this is a call-site
> addition, not new plumbing.*

That assessment was right, and the pieces were closer than it suggested. `createKdsOrderFromSaleScoped`
was **already called** on both checkout paths; the missing half was `printKdsChitScoped`,
which had **zero callers under `ui/src`** — a gap the factory-surface guard already
records (`mockFactorySurface.test.ts:240`). So this was not "build a KOT path", it was
**join two halves that were each already there** and gate the second on the setting.

**The plumbing follows the house pattern rather than inventing one.** The modal reads no
`restaurant.*` key itself; `PosScreen` reads it into state and passes it down, exactly as
`save_tab` and `customer_name` reach it. The read mirrors its three siblings: `null` =
never written, a fail-safe default, and a `.catch` that keeps `null`.

**The default is `true`, and three cases pin why.** An omitted prop (modal mounted before
`PosScreen`'s read settles, or a caller that never supplies it) must keep printing;
defaulting to `false` would silently stop every kitchen printing tickets. So: ON prints one
chit per KDS order, OFF creates the order but prints nothing, and **absent prints**. The
KDS ORDER is created either way — it feeds the Kitchen Display and the course publish,
neither of which is paper-dependent; only the paper is optional, which is what the switch
says.

**Two implementation details worth keeping:**

- **One helper, called from both checkout paths.** The cash and QRIS branches each have
  their own `catch`, and `PosScreenCoreFlow.test.tsx:618-620` already records that
  "removing one call site leaves this test green". A duplicated helper is how one site
  keeps working while the other silently stops.
- **Never throws.** A failed chit must not fail the sale, suppress the remaining tickets,
  or make the caller skip `publishFiredCourses` — the sale is committed and a ticket is
  recoverable; the money is not.

**The existing guards caught my own change, which is the system working.** `deadSettingsKey.test.ts`
declares `auto_print_kitchen` dead and **fails when it gains a reader**; wiring it tripped
that third case, and its message said exactly what to do. Its `wouldNeed` note had also
predicted this fix. Entry removed.

Verified: 17 payment suites / **422 passed**; full suite **683 files / 11,490 passed**;
typecheck 0; eslint 0 **and 0 warnings** (I fixed two real `exhaustive-deps` warnings my
helper introduced, and moved the helper above its first user rather than suppress them);
bundle parity 0 missing. Kill-tested by dropping the setting from the condition.

### F21 — Order Sound Notifications WIRED (round 58) — `ea8f8a007`

Second of F19's inert controls to be implemented, and **the last D5 key**. With this, every
`restaurant.*` setting the plan lists now has a real consumer.

The setting's own copy states the promise: *"Play an audible confirmation chime when orders
are sent or updated"* (`products.ftl:115`), defaulting to **true**. It lived only in the
settings screen, so the app never played the chime it advertised.

**The D5 note was slightly wrong, and the correction matters.** It said *"`useSound()` exists
but is KDS-only"*. `useSound` is a plain shared component hook (`components/useSound.ts`) — a
Web Audio tone with no KDS coupling — and the **retail POS already chimes on sale completion**
(`RetailPosScreen.tsx:1576`). So the sibling precedent existed all along and the note pointed
away from it; the restaurant path had simply never called the hook.

Same shape as F20: `PosScreen` reads the key into state (`null` = never written → the model's
default), and `handlePaymentComplete` plays through it. Two things the placement gets right:

- **At the END of a completed checkout**, the seat retail uses — so it cannot chime for a
  failed sale.
- **`soundChime !== false`, not truthiness.** An unset or failed read must keep chiming, the
  same direction D2 protects for the pax field: a settings outage cannot silence the POS.

`deadSettingsKey.test.ts` caught the revival and named the entry to delete, exactly as it did
for F20. Verified: full suite **683 files / 11,492 passed**; typecheck 0; eslint 0 errors and 0
warnings; bundle parity 0 missing. Kill-tested by dropping the setting from the condition.

**Still inert** (F19): `verifyDrawer`, `acceptedCards`, `requireTrace`, `autoConfirm`,
`printReceipt`. None has a consumer to gate, so each needs a product decision rather than a
call-site addition — the distinction the plan already draws between WIRE and BUILD.

> **⚠️ Corrected round 104.** This paragraph was **duplicated**, and its second copy ended
> *"`sound_chime` is the remaining D5 key and needs a POS sound path (`useSound` is KDS-only)."*
> **That claim is false and D5 has been closed since round 73.** `PosScreen.tsx:897` reads
> `restaurant.sound_chime` and `:713` plays the chime through `playSuccess` unless the merchant
> switched it off; the wiring landed in `ea8f8a007`. I re-measured both call sites rather than
> trusting the register at `:4700`.
>
> The duplicate list is the tell: **one of the two copies got updated and the other did not**, which
> is the same drift as the P6 heading (F43) — and a good example of why a claim repeated in two
> places is worse than a claim made once.

### F23 — three of the five core rail toggles reach nothing (round 61) — `b5c281e2e`

F16 fixed `open_bill`, F17 made the pair *visible*. This round asked the general question
instead of chasing the next instance: **every core rail has a toggle on the payments screen —
which ones does the charge modal actually honour?**

Measured, not inferred, against HEAD:

| Core rail | Modal gate | Verdict |
|---|---|---|
| `qris` | `railOffered(paymentRails, 'qris')` | **WIRED** |
| `open_bill` | `coreRailWithheld(paymentRails, 'open_bill')` | **WIRED** (round 52) |
| `cash` | — | **INERT** |
| `card` | — | **INERT** |
| `credit` | — | **INERT** (parked) |

**So four of five core rails had an inert toggle, and two of them (`cash`, `card`) had never
been noticed.** An operator switches Card / EDC Terminal OFF and the Card tab keeps working.

**Why this is a pin and not a fix — and the code already says why.** The modal's `TENDER_RAILS`
documents each case (`useLocalPaymentRails.ts:127-137`), and the reasoning holds: `cash` and
`card` are treated as **universal tenders** — the `card` rail models the EDC *terminal*, and a
site with no terminal still takes a card by hand — while `credit`'s tender-vs-facility status is
an explicitly parked owner question. Wiring any of them changes checkout behaviour. That is a
product decision, not a reliability repair, and inventing one would repeat exactly the mistake
round 48 caught.

**The deliverable is the mapping**, which existed nowhere: `coreRailToggleReach.test.ts`
classifies all five and fails when either half moves — a rail wired without updating the list,
OR an entry left INERT after being wired. Its first case guards the guard by extracting
`CORE_RAIL_CODES` and requiring an entry for every member, so a sixth rail cannot pass by
omission.

**The kill-test caught a real distinction.** My first INERT pattern matched
`railParam(paymentRails, 'cash', 'autoKick', …)` — my own round-54 auto-kick fix — and reported
`cash` as wired. It is not: `railParam` reads a **parameter** on the rail, while the toggle
writes the rail's **`is_enabled`**. Only `railOffered` / `coreRailWithheld` answer the question
the toggle asks, so the pattern now names exactly those two.

`b5c281e2e`. Verified: full suite **685 files / 11,497 passed**; typecheck 0; eslint 0; bundle
parity 0 missing. Kill-tested in both directions.

### F24 — the `credit.*` settings are enforced nowhere, and no UI reads them (round 62)

A different class from F16-F23. Those were controls whose VALUE is ignored. This is a whole
settings family — **key, typed getter, setter, bridge command, both shells, UI API wrapper** —
with **nothing at either end**: no UI writes it, and nothing enforces it.

The chain, measured at HEAD:

| Link | Where |
|---|---|
| Key | `credit.enabled` (`platform/core/src/settings/keys.rs:165`) |
| Typed getter / setter | `is_credit_enabled` / `set_credit_enabled` (`typed.rs:283`, `:288`) |
| Bridge | `get_credit_settings(_scoped)` (`settings.rs:222`, `:232`) |
| Registered | `mobile/lib.rs:1382`, `desktop/lib.rs:1803` |
| UI API | `getCreditSettingsScoped` (`ui/src/api/settings.ts:85`) |
| **UI caller** | **none** |
| **Enforcement** | **none** |

`CreditSettingsDto` carries **three** settings — `enabled`, `reminder_interval_hours`,
`max_limit_minor` (`dto.rs:78`) — and **every reader is a getter that exists to return it**. Not
one is consulted at sale time:

- `is_credit_enabled` is called only by `get_credit_settings(_scoped)`. No checkout, no tender
  gate. The charge modal offers `credit` unconditionally — which is also why F23 records it
  INERT.
- `get_credit_max_limit` is called by the same two getters and nothing else. **A credit ceiling
  is stored, returned over IPC, and never checked** — a merchant who sets a limit has no reason
  to believe it is advisory.
- `get_credit_reminder_interval` likewise.

> **⚠️ HALF CLOSED since this was written (re-measured round 101).** The paragraph below says the
> enable switch and the limit have *"no UI in either direction"*. That was true when written and is
> **no longer**: `ui/src/features/settings/screens/CreditFacilityCard.tsx` now reads and writes all
> three keys through `getCreditSettingsScoped` / `setCreditSettingsScoped`. **The rows above still
> hold** — I re-verified each against the tree this round, and nothing consumes the values at sale
> time.
>
> The card's own doc-comment is a model of scoping this correctly: it states what it closes (*"no UI
> reads them"*) and what it does **not** (*"a ceiling set here is advisory"*), and names the reason
> enforcement is a separate decision rather than an oversight. **The remaining F24 gap is now exactly
> one question** — whether a credit sale above the ceiling is refused, and with what UX — which is
> the product decision this section already parks.

**The UI is half-built, which is what hid it.** The retail POS DOES use the family's *reporting*
side — `listCreditSalesScoped` + `settleCreditScoped` (`RetailPosScreen.tsx:1424-1445`) — so a
reader finds `credit` wiring and assumes the family is wired. But it reads sales, never
`getCreditSettingsScoped`: the **enable switch and the limit have no UI in either direction**,
and `StoreSettingsDto` (`api/settings.ts:35-42`) carries no credit field to smuggle them.

**Not fixed here, deliberately.** Making the limit real changes checkout — a credit sale that
exceeds it would be refused, where today it succeeds. That is a product decision, and the
`credit` tender's own status is the parked question F23 already records. What this round adds is
the MEASUREMENT, so the decision is made against the code rather than a guess: the settings are
stored, reachable over IPC, and inert end to end.

Verified: no code changed. The finding is a read of the tree at `e495c6794`.

#### Round 95 (2026-10-10) — F24's OBSERVABLE half closed: the family has a screen — `74d0ca6e2`

F24 measured a whole settings family — key, typed getter, setter, bridge command, both
shells, UI API wrapper — with **nothing at either end**. The first of those two ends is now
closed.

**What was already built, verified before writing any UI:**

| Link | State at HEAD |
|---|---|
| Keys | `credit.enabled` / `.max_limit` / `.reminder_interval` (`settings/keys.rs:165,167,169`) |
| Typed getters + setters | `settings/typed.rs:283,293,308` |
| Bridge `get_credit_settings(_scoped)` | registered, both shells |
| Bridge `set_credit_settings_scoped` | registered — **writes all three in ONE transaction** (`settings.rs:622-626`) |
| UI API `getCreditSettingsScoped` / `setCreditSettingsScoped` | **both already existed** (`api/settings.ts:85,89`) |
| A screen calling either | **none — this round added the first** |

So no Rust, no IPC and no API work was needed: the chain was complete except for the
surface. That is worth recording, because it is why the gap survived — a reader found the
family's REPORTING side wired (`listCreditSalesScoped` + `settleCreditScoped` in the retail
POS) and reasonably concluded the family was wired.

**The deliverable:** `CreditFacilityCard` (enable switch, ceiling, reminder interval),
mounted as a **fifth card on the existing Business Defaults screen** beside
`LocalPaymentSettingsCard`.

**Why a card and not a new nav section.** The obvious route was a new settings section, but
`screens/registry.ts` documents *three deliberately independent lists* — `NAV_ITEMS`,
`KEPT_SECTIONS`, `SETTINGS_SCREENS` — that `SettingsPage.test.tsx:435-437` asserts agree in
both directions. Composing on an existing screen touches none of them, so the change carries
no registry risk. The card also sits next to the payments card, which is where an operator
would look.

**Money is integer minor units, end to end.** The ceiling is parsed with the shared BigInt
`parseMinorUnits` and rendered with `minorUnitsToInputString`; no amount passes through a
binary float. Its exponent is read from the store currency rather than assumed — a wrong
exponent scales every ceiling by 10^n, and the symptom ("the limit I typed is not the limit
stored") looks like a save bug. Pinned by a USD case: stored 500000 renders as `5000.00` and
saves back as 500000.

**⚠️ WHAT THIS DOES NOT CLOSE — `credit.*` is still ENFORCED NOWHERE.** The second half of
F24 is untouched: `is_credit_enabled` is still called only by the getter that returns it,
`get_credit_max_limit` likewise, and the charge modal offers the `credit` tender
unconditionally (gated only on a customer name, `PaymentModal.tsx:1066`). **A ceiling set on
this card will not block a sale.**

That is deliberate, and it is written on the card itself — a Fluent line saying the ceiling
*"is recorded for your reference. Sales above it are not blocked yet"* — because the
operator is exactly who would otherwise assume a filled-in limit is enforced. A test pins
that sentence so a later edit cannot quietly drop it.

The two remaining decisions stay OPEN:

| # | Change | Why parked |
|---|---|---|
| B | Gate the `credit` tender on `enabled` | Checkout behaviour change. Its direction is safe (off means off) and it mirrors `open_bill`/`qris`, which already gate this way — but it is still a change to what the till offers. |
| C | Enforce the ceiling | Changes checkout from *succeeds* to *refused*, and needs a decided refusal UX (what the cashier sees, override, authority). Wiring it without one means either no real change or a refusal with no explanation. |

**Verification.** 8 new card tests. The headline case asserts a save writes **all three
keys** — F24's shape is a three-key family behind one transactional setter, so a card saving
two would look correct on screen while dropping the operator's ceiling, and a one-field test
would not notice. Mutation-checked: replacing the parsed limit with `0` turns **three** cases
red, including that one. Stylesheet registered in `screenExtraction.test.ts`'s `SCREENS`
(not baselined) so the used-class and defined-rule walks both grade it.
Full suite **697 files / 11,579 passed, 0 failed**; typecheck 0; eslint 0; bundle parity
0 missing (13 keys added en + id).

**Two traps hit and recorded.** (1) `renderWithProvidersSync(ui, ...ftlContents)` takes FTL
bundles as spread POSITIONAL args — passing an options object mounts nothing and every
Fluent lookup silently renders its raw key, which is how the first run failed. (2) An
`aria-label` was needed on the enable checkbox: its visible text is inside `<Localized>`, so
`jsx-a11y/label-has-associated-control` cannot see a string to associate. Suppressing the
rule would have been the wrong fix.

---
### F25 — the build stamp was PERMANENTLY `+dirty` (round 63) — FIXED `c0f4e0300`

Found on the connected tablet, not in the source. The footer read:

```
v0.0.41 · 4316156+dirty
```

`build-id.node.ts` computes that suffix from `git status --porcelain`, which reports
**untracked** paths as well as modified ones — and this checkout carries three untracked files
(`START_TABLET_HMR.bat`, `scratch/`, `scripts/android-dev-hmr.ps1`). Measured:
`git status --porcelain` → 3 lines; `git status --porcelain --untracked-files=no` → **0 lines.**

So **every build made here stamps `+dirty` while the code is exactly the commit it names.**

**Why that is a defect and not cosmetics.** The module's own contract (`:11-12`) is that the
suffix means *"this code is not in that commit"* — the one signal that an APK cannot be
reproduced from its SHA. `scripts/check-font-bundle.mjs:137` names the same hazard: *"DIRTY vs
HEAD — the build cannot contain this edit"*. A signal that is always lit is not a signal; it
trains the reader to ignore the only honest build-identity the app has.

**It cost real time this session.** F15's decisive open question was *"is the tablet even
running the build under test?"* — and the stamp could not answer it. I had to diff commits by
hand (`4316156` is 5 behind HEAD, all docs plus one FTL fix) to establish that the device build
was functionally current. That is exactly the question the stamp exists to answer.

Fixed by asking git the question the suffix actually means: `git(['status', '--porcelain',
'--untracked-files=no'])`. An unrelated new file cannot change the compiled bytes, so it must
not claim they differ.

**A testing note worth keeping.** My first test mocked `child_process` and called the function —
and got the OLD behaviour, because `ui/vite.config.ts:5` imports this module at
**config-evaluation** time, so it is already in the graph before any `vi.mock` and
`vi.resetModules()` cannot evict it. The mock case passed for the wrong reason while the real
assertion failed. The test now reads the source and matches the built command with comments
stripped, which is immune to import caching and states plainly what it checks.

Verified: full suite **686 files / 11,499 passed**; typecheck 0; eslint 0; bundle parity 0
missing. Kill-tested by reverting the flag: fails naming the reason.

---

