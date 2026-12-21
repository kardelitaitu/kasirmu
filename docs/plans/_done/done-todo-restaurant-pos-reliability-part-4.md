## 4. Decisions — **ALL RESOLVED** (D1–D6; D6 closed round 94, `ac8d82fd0`)

D1–D4 were settled 2026-10-09. **D5 was resolved in round 73** — both toggles it listed as
needing work had been wired by later rounds, so the "two remain open" text was stale prose
rather than open work. **D6 was closed in round 94**: five of its six toggles had already been
closed by copy fixes (`4a15a51bb`) or by construction, and the last row — the printer had no
thousands grouping, so IDR printed `Rp15000` beside a `Rp 15.000` preview — was fixed in
`ac8d82fd0`. Each heading below states its own status and names the commit that earned it.

One residual is recorded under D6 and is **not** a defect: the preview formats through
`Intl`/locale rather than reading `currency.thousands_separator`, so an operator who
explicitly sets `comma` on an IDR store gets paper and preview diverging by their own choice.
Nothing asserts that either way.

_(Previous headers read "D1-D4 SETTLED 2026-10-09; D5-D6 OPEN", then "D1-D5 RESOLVED; D6
narrowed to ONE row". Both went stale the same way — the work landed and the summary was not
re-read.)_

D1-D4 are decided, and each answer records the evidence that decided it, not just the
choice, so a later reader can re-derive it.

⚠️ **THE HEADING USED TO READ "All four open questions are decided", WHICH IS NO LONGER
TRUE.** Rounds 27-35 produced two more, both about the same thing — controls that cannot
affect what they claim to — and they are recorded below as D5/D6 rather than left to be
re-discovered from the round log.

### D5 — RESOLVED (round 73, 2026-10-10): all three toggles accounted for

**The "two remain open" heading below was STALE and is superseded here.** Both toggles it
listed as needing work were wired by later rounds, and this round re-verified that against
the code rather than the prose:

| Toggle | Key | Verified state |
|---|---|---|
| Auto-Print KOT | `restaurant.auto_print_kitchen` | **WIRED** `542e8db92`. `PosScreen.tsx:893` reads it via `getSettingScoped` and passes it down; `PaymentModal.printKitchenChits` gates `printKdsChitScoped` on it — a command that had **no caller anywhere** before. |
| Order Sound Notifications | `restaurant.sound_chime` | **WIRED** `ea8f8a007`. `PosScreen` reads it; `handlePaymentComplete` chimes through the shared `useSound` hook unless the merchant switched it off. |
| Hold Order | `restaurant.hold_order` | **DELETED** `df86bf0b3`, as recommended. |

Both removals from `deadSettingsKey.test.ts`'s `DECLARED_DEAD` are self-documenting (`:36-44`):
the keys left that list *because they now have readers*, which is the test's own third case.
Behaviour is pinned end-to-end rather than by the absence of a declaration —
`PaymentModalSaleFlow.test.tsx:373` *"prints a kitchen chit per KDS order when
auto_print_kitchen is on"* and `:401` *"creates the KDS order but prints NO chit when
auto_print_kitchen is off"*; `PosScreenCoreFlow.test.tsx:690` *"plays the order chime on a
completed sale when sound_chime is unset"* and `:698` *"does NOT play the chime when the
merchant switched sound_chime off"*.

The CSP defect that blocked the chime on Android was fixed by a peer in the same period
(`045a959e7`) — the `media-src` fallback to `default-src 'self'` recorded earlier in this log.

**Nothing to do.** The section below is kept verbatim for the record; its "Still open in D5"
table is no longer true.

---

#### (superseded) D5 as first written — Hold Order DELETED (round 42); two remain open

**`restaurant.hold_order` and its toggle are GONE** (`df86bf0b3`). Removed rather than
wired, on the same reasoning as `table_number` (option C): the key had zero readers while
its own description promised *"Allow cashier to park or temporarily hold in-progress
orders"* — and restaurant POS already parks carts, as `open_bill` ("Save Tab", the toggle
immediately below it). Wiring it would have meant inventing a second park concept beside
`save_tab`, so the control offered a duplicate name for a capability that exists.

Removed across all seven places it lived: the `SettingRow`, the `useState`, the load
setter, the dirty check, `originalsRef`, both dependency arrays, the save payload, the
model's interface/default/spec table, and the orphaned copy in BOTH locales
(`products.ftl`, `products.id.ftl` — 2 lines each).

**The guard caught the removal, which is what it is for:** `deadSettingsKey.test.ts`'s
written-key floor failed with `expected 9 to be greater than or equal to 10`. The floor was
lowered deliberately, with the reason inline — *drop it when a key is DELETED, never when
one stops being written silently.* Its `DECLARED_DEAD` entry was removed too, and the
sibling tests that used `hold_order` as a fixture key now use the live `save_tab`.

A removal assertion replaces the old presence check
(`expect(queryByTestId('setting-toggle-hold-order')).toBeNull()`), matching how the
`table-number` removal is already pinned one line above.

**Still open in D5** — the other two, unchanged:

| Toggle | Key | What wiring it would need |
|---|---|---|
| Auto-Print KOT | `restaurant.auto_print_kitchen` | a POS-side KOT send on save/hold. `print_kds_chit_scoped` and `createKdsOrderFromSaleScoped` EXIST, so this is a call-site addition. |
| Order Sound Notifications | `restaurant.sound_chime` | an order-sent chime in the POS. `useSound().playBeep()` exists but is KDS-only. |

_(The table that used to live under this heading is now this one.)_

| Toggle | Key | What wiring it would need |
|---|---|---|
| Hold Order | `restaurant.hold_order` | a restaurant-side park action. The only `bill_type: 'hold'` in the UI is retail (`RetailPosScreen.tsx:1282`); restaurant POS parks as `open_bill`, which `save_tab` covers. **Delete is the recommendation.** |
| Auto-Print KOT | `restaurant.auto_print_kitchen` | a POS-side KOT send on save/hold. `print_kds_chit_scoped` and `createKdsOrderFromSaleScoped` EXIST, so this is a call-site addition, not new plumbing. |
| Order Sound Notifications | `restaurant.sound_chime` | an order-sent chime in the POS. `useSound().playBeep()` exists but is KDS-only. |

Each toggle renders a description promising behaviour the app does not deliver. Pinned as
declared-dead in `__tests__/deadSettingsKey.test.ts`, so a fourth cannot appear silently.

### D6 — CLOSED (round 94): receipt toggles vs the printer (raised rounds 33-35, closed `ac8d82fd0`)

`ReceiptConfig` (`crates/kasirmu-hal/src/drivers/receipt.rs:98-117`) has 8 fields;
**6 of the receipts screen's 12 toggles have none** — `showReceiptCode`, `showDateTime`,
`showStaffName`, `showItemNotes`, `showDecimals`, `showThousandsSeparator`.

Two sub-cases, because they are not the same:

- `showReceiptCode` / `showDateTime` / `showItemNotes`: the printer renders those lines
  UNCONDITIONALLY (`:467`, `:468`, `:522`), so switching the toggle off hides them from the
  preview while the paper keeps them.
- `showStaffName`: the printer has **no staff field at all** (grepping the renderer for
  `staff|cashier` returns nothing), so the preview line can never appear on paper.
- `showDecimals`: inert for exp-0 currencies by construction — fixed so the preview stops
  claiming a `,00` the printer cannot print (round 33).
- `showThousandsSeparator`: the printer has no grouping at all, and
  `currency.thousands_separator` is stored but read by no formatter.

Measured and pinned in `__tests__/receiptPreviewPrintAgreement.test.ts`. The open question
is which side moves — the printer's shape is coherent (it prints what a receipt must carry),
and the toggles are per-user cosmetic preferences.

#### Round 59-60 — the measurement was re-derived, and the COPY was the fixable half

Re-verified every claim above against HEAD before touching anything, and they all hold:
`ReceiptConfig` still has 8 fields with no staff/date/code/notes slot; the printer still renders
the date and receipt number with **no config gate** (`receipt.rs:467-470`); item notes still
print unconditionally (`:522-526`); `grep -n 'staff\|cashier'` over the renderer still exits 2
(no matches). **Round 59 produced no new finding** — the pin was already accurate, including
the line-level half.

**What was NOT yet recorded: the copy makes the promise explicit.** Every one of the six
toggles opened its description with the imperative — *"Print unique hierarchical receipt
number"*, *"Print serving staff or cashier name"* — on a screen titled **"Receipt & Printer
Settings"** whose preview is badged **"Live Preview"**. The operator reads a promise about
paper, and the switch moves a preview.

`showStaffName` was the sharpest: *"Print serving staff or cashier name"* described a line the
printer **has no field for**, so it could never appear on paper in either toggle position.
For the other three the lines DO print but unconditionally, so the preview and the paper move
in **opposite directions**.

**Fixed the copy, not the model** — the honest repair available without an owner decision.
Descriptions now say what the switch does (drives the preview) and, where the paper differs,
say so outright: *"…the printer has no staff line"*, *"…The printer always prints it."* Both
locales updated (English says "Print", Indonesian "Cetak" — same defect in both).

`receiptToggleCopyHonesty.test.ts` guards it, and reads its two sources of truth directly: the
printer's own field list and the FTL. It matches the **imperative at the start** of a
description rather than any occurrence of the verb, so accurate copy that still *mentions* the
printer ("The printer always prints it") is allowed — my first regex flagged my own correction,
which is how the distinction got noticed. Kill-tested by restoring the old staff copy: it fails
naming the key and the reason.

`4a15a51bb`. Verified: full suite **684 files / 11,494 passed**; typecheck 0; eslint 0; bundle
parity 0 missing. **D6 stays OPEN** — the six toggles still cannot reach the printer; only their
description stopped lying about it.

#### Round 73 (2026-10-10) — D6 re-measured, and one sub-case is an UNAMBIGUOUS BUG

Re-verified every D6 claim against HEAD before proposing anything. All hold, and one is
sharper than the round 59-60 note recorded:

```
ReceiptConfig fields (receipt.rs:100-112): paper_width, show_currency, decimal_separator,
  show_tax, footer, show_table_number, barcode_enabled  -- 8 fields, no staff/date/code/
  notes/grouping slot
grep 'staff|cashier' over the renderer  -> 0 matches (no staff line exists)
grep 'thousands_separator' over production code -> 0 matches
```

**But `currency.thousands_separator` is NOT a UI-only fiction.** It has real storage and
accessors in core:

```
crates/kasirmu-core/src/settings.rs:659  get_currency_thousands_separator
crates/kasirmu-core/src/settings.rs:664  set_currency_thousands_separator
```

and **nothing in `ui/src` ever reads or writes it** (the only hits are two test comments). So
it is a stored setting with working plumbing that no surface exposes and no formatter
honours. That is a different animal from the other five, which are preview-only cosmetics.

**What the printer actually emits for IDR**, traced through `format_money`
(`receipt.rs:251-275`): `foundation::format_minor` yields a bare major part for an exp-0
currency, the wrapper adds the prefix and the decimal separator, and there is **no grouping
step at all** — so Rp 15.000 prints as `Rp15000`. In Indonesia, the primary market, that is
the receipt every customer receives.

**D6 therefore splits three ways, and only one of them needs an owner decision:**

| Sub-case | Toggles | Status | Remedy |
|---|---|---|---|
| Preview-only, copy already honest | `showReceiptCode`, `showDateTime`, `showItemNotes` | **CLOSED** in `4a15a51bb` | none — the description now names the divergence |
| No printer field at all | `showStaffName` | **CLOSED** in `4a15a51bb` | copy says *"the printer has no staff line"* |
| Exp-0 by construction | `showDecimals` | **CLOSED** round 33 | none |
| **Printer simply cannot group** | `showThousandsSeparator` | **CLOSED — `ac8d82fd0`** | the printer groups now; the setting has a reader. See round 94 below. |

**Why the last row is not a product decision.** The other five are cosmetic preferences where
the printer's behaviour is defensible (it prints what a receipt must carry). Grouping is not
cosmetic and the printer's behaviour is not defensible: `Rp15000` is hard to read at a
glance, which is the entire reason separators exist, and the store already has a stored
setting expressing the operator's intent that nothing consults. A receipt that ignores a
setting the merchant configured is a bug regardless of which side "owns" the field.

**Recommended repair, if wanted:** add a grouping step to `format_money` gated on the
existing `currency.thousands_separator` value (default `.` for IDR), and have the preview
read the same setting so the two agree. That closes the last D6 row without inventing a
feature — it connects two things that already exist and were never joined.

**Not done, deliberately:** no code changed this round. D6's residual rows say which side
moves, and the note above argues one of them is not a choice — but the earlier rounds
deferred it as a product decision and I am not going to reverse that on my own reading of
one market's readability. Recorded with the recommendation so the next round can act on it
in one step.

---
#### Round 94 (2026-10-10) — D6 CLOSED: the printer can group thousands — `ac8d82fd0`

The last open D6 row is fixed. The table above ended with:

| Sub-case | Toggle | Status |
|---|---|---|
| **Printer simply cannot group** | `showThousandsSeparator` | **OPEN — and this is a defect, not a preference** |

**The defect, traced end to end.** `format_money` (`receipt.rs:251-275`) had **no grouping
step at all**: `foundation::format_minor` yields the bare major part for an exp-0 currency, the
wrapper adds the currency prefix and the decimal separator, and that is the whole function. So an
Indonesian receipt printed **`Rp15000`** while the on-screen preview — which groups through
`Intl.NumberFormat('id-ID')` — showed **`Rp 15.000`**. In the primary market that is the receipt
handed to every customer, and readability is the entire reason separators exist.

**`currency.thousands_separator` was a third, orphaned concept.** It has real storage and
working accessors (`platform/core/src/settings/typed.rs:657`/`:662`) and was read by **nothing** —
not the preview, not the printer. Its hits in the tree were two test comments.

**The fix connects what already existed**: a `ThousandSeparator` enum (`None` | `Dot` | `Comma` |
`Space`), a `group_thousands` helper that groups the MAJOR part only (so the fraction can never be
split), a new `ReceiptConfig.grouping` field, and resolution in `read_receipt_config_for_scope`.

**The trap, and why the obvious wiring would have been wrong.** The setting's own documented
default is `"comma"` — which is **English**. Taking it for an unset key would have printed
`Rp15,000` beside a `Rp 15.000` preview: one divergence traded for another. So an unset key
follows the **store's currency** instead — IDR groups with dots, everything else stays
**ungrouped**, which is the behaviour every receipt had before the field existed. An explicit
write always wins.

**Verification.** 5 new HAL tests (`format_money_groups_*`, `group_thousands_*`,
`thousands_separator_parses_*`) and 3 new loader tests. Both suites were **mutation-checked**:
breaking the exact-multiple-of-three boundary turns `group_thousands_places_the_boundary_correctly`
red; making the loader trust the comma default turns the IDR test AND the non-IDR test red while
the explicit-setting test stays green. `kasirmu-hal` **372 passed**; `kasirmu-bridge`
**1503 passed, 0 failed**; `cargo fmt --check` clean.

**What is closed and what is not.** The printer groups, and the setting now has a reader — the
defect is gone. The **preview** still formats through `Intl`/locale rather than reading the
setting, so an operator who explicitly sets `comma` on an IDR store gets paper and preview
diverging **by their own choice**. That is arguably correct behaviour, but it is **asserted
nowhere**, so it is recorded as the one residual rather than claimed as pinned.

---
### D1 — Collapse to `receipt.showTableNumber`; RESOLVED by option C

**The collapse itself is settled.** Keep `receipt.showTableNumber`, delete
`restaurant.table_number` and the mirror at `RestaurantSettingsScreen.tsx:326-339`.
`receipt.show_table_number` is a real legacy receipt key with live readers on both
sides — `receipt_formats.rs:72` (`LEGACY_RECEIPT_KEYS`), `receipt_format.rs:90`, and
`settings.rs:521` — while `restaurant.table_number` has zero readers anywhere. The
collapse removes code and needs no schema change.

**The default-on half of the earlier D2 was WRONG and is withdrawn.** It was specified
as "seed `receipt.show_table_number = true` at provisioning for a restaurant" and
implemented that way in `provision_device`. **It does not work**, and the attempt is
reverted (uncommitted, never landed). See F14 for the measurement.

**Resolved: option C was implemented** (`2c28d90bc`). The sidebar table-number
toggle is gone; table capture is unconditional on restaurant POS and the only
table-number control is the PRINT toggle in `RestaurantReceiptsScreen`. The options
that were weighed, kept for the record:

| Option | Mechanism | Cost |
|---|---|---|
| **C (recommended)** | Drop the table-number toggle from the sidebar Settings screen. Table capture is core to restaurant POS, so the cart input stays unconditional and the *print* toggle stays in Receipts (`RestaurantReceiptsScreen.tsx:1889`). | Frontend only. Removes a control rather than wiring it. |
| **A'''** | Seed the STORE db after `provision_device` returns, in the bridge layer where `ctx.db_manager` exists (`setup.rs:374-389`). | Cross-layer: provisioning is core and owns only the global `&Connection`; the store db is created lazily by `open_store`. Needs a store-id decision too. |
| **B** | Flip the global default in `platform/core/src/settings/typed.rs`. | Changes **retail** receipts and inverts `platform/core/src/settings/tests.rs:360` plus `settings_tests.rs:45`. Rejected. |

**Why C is the recommendation:** F14 shows the key the POS actually reads lives in a
different database from the one provisioning writes, so a "restaurant default" is not
expressible as a provisioning fact at all. C stops pretending the toggle is a real
choice instead of adding cross-layer plumbing to keep it looking like one.

### D2 — Default ON only `restaurant.order_type_prompt`; the table-number half is withdrawn

**Decision.** `restaurant.order_type_prompt` defaults **true** when unset. Every other
key keeps its current `DEFAULT_RESTAURANT_SETTINGS` value (`holdOrder` true, `saveTab`
true, `soundChime` true, `customerName` true, `guestCount` false, `autoPrintKitchen`
false, `courseFiring` false).

**Why.** `order_type_prompt` is a restaurant-only key the frontend can default on its
own, and it is one of the two controls the `|| activeWorkspace === 'restaurant-pos'`
override at `CartPanel.tsx:612` forces on today — so removing the override without
raising the default would silently drop the order-type selector on upgrade. No other
key is currently forced, so flipping any other default would be an unrequested change.

**The `receipt.showTableNumber` half is WITHDRAWN** — it is a shared receipt key whose
default the frontend cannot set (F14). It moves to D1's open decision, where option C
is the recommendation.

### D3 — The DB is authoritative; localStorage is a write-through cache

**Decision.** Persist to the DB as the source of truth. After a successful load, write
the DB value through to the runtime keys (`pos.interaction_*`, and reconcile
`resto_rcpt_*`). On conflict the DB wins. localStorage is consulted only when the DB
read **fails** — the same failure-vs-absence distinction P2 introduces.

**Why.** Two codebase-specific facts:

1. `setSettingsScoped` on the tablet enqueues to the **store sync queue**
   (`apps/mobile-tauri/src/commands/settings.rs:783`), so DB values propagate to the
   desktop and the cloud. `localStorage` never leaves the device webview — which is
   exactly why F6 bites: a second terminal or a cleared cache silently reverts to the
   `true` default.
2. The DB value is already scoped to the session's store, which is the entire point of
   the scoped write (ADR #7).

### D4 — Hide the Kitchen Display row when the route is unreachable

**Decision.** Hide it, matching Table Management. Do not show a disabled row.

**Why.**

- `RestaurantSidebar` already hides Table Management behind `showTables` (`:426`),
  and its module doc calls that gating deliberate: *"Table Management is feature-gated:
  render-and-hide is not an option."* Kitchen Display is the odd one out.
- A "Manager+" badge would be **wrong here**: KDS reachability is a feature/route
  entitlement (`isPageAccessible('kds')` at `TabletAppShell.tsx:264-281`), not a role.
  Borrowing the manager badge would mislabel the reason.

**Mechanism.** A hidden row must be known before render, so the shell supplies it: add
a `showKitchenDisplay` prop computed by the shell (tablet: `isPageAccessible(getPage('kds'), …)`;
desktop: its own KDS gate) and thread it through `RestaurantMenu` exactly as
`showTables` already is. A click-time return value from `onNavigate` cannot hide a row.

---

## 5. Verification log

_Fill in as phases land. One row per acceptance command run._

| Date | Phase | Command | Result | Notes |
|---|---|---|---|---|
| 2026-10-09 | analysis | `python scripts/verify-ipc-parity.py` | exit 0 | 75 tablet allowlisted entries; no new gap found |
| 2026-10-09 | P0 | `cd ui && npm run lint` | exit 0 | **0 errors, 62 warnings** (all pre-existing; none in the restaurant lane) |
| 2026-10-09 | P0 | `cd ui && npm run typecheck` | exit 0 | clean |
| 2026-10-09 | P0 | `cd ui && npx vitest run Restaurant CartPanel WorkspaceRestaurantPosSettings SettingsPage interaction` | exit 0 | **21 files, 344 tests passed** |
| 2026-10-09 | P1 | `cd ui && npm run typecheck` | exit 0 | option C: table-number toggle removed |
| 2026-10-09 | P1 | `cd ui && npx vitest run RestaurantSettingsScreen CartPanel PosScreen WorkspaceRestaurantPosSettings RestaurantPosSidebar` | exit 0 | **15 files, 318 passed / 1 skipped** |
| 2026-10-09 | P2 | `cd ui && npx vitest run restaurantSettingsModel RestaurantSettingsScreen WorkspaceRestaurantPosSettings` | exit 0 | **4 files, 34 tests passed** |
| 2026-10-09 | P3 | `cd ui && npx vitest run RestaurantSettingsScreen -t 'local sound mirror'` | **FAIL (killed)** | buggy ordering fails `expected 'false' to be 'true'`; restored, passes |
| 2026-10-09 | P3+P5 | `cd ui && npx vitest run Restaurant Settings Workspace interaction` | exit 0 | **68 files, 1120 passed / 22 skipped** |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite) | exit 0 | **672 files, 11336 passed / 24 skipped / 3 todo** |
| 2026-10-09 | all | `python scripts/verify-ipc-parity.py` (repo root) | exit 0 | IPC parity: OK; no new allowlist entry |
| 2026-10-09 | all | `cd ui && npm run typecheck` | exit 0 | after every phase |
| 2026-10-09 | all | `cd ui && npx eslint <changed files>` | exit 0 | 0 errors on every file this lane touched |
| 2026-10-09 | P4 | `cd ui && npx vitest run restaurantPosCrashIsolation -t sidebar` (kill-test) | **FAIL (killed)** | removing the wrapper fails with "is NOT inside a `<LocalizedErrorBoundary>`"; restored, passes |
| 2026-10-09 | P4 | `cd ui && npx vitest run Restaurant PosScreen CartPanel restaurantPosCrashIsolation` | exit 0 | **28 files, 525 passed / 1 skipped** |
| 2026-10-09 | P1 | `cd ui && npx vitest run CartPanel PosScreen Restaurant` | exit 0 | **28 files, 529 passed / 1 skipped** |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite) | exit 0 | **673 files, 11346 passed / 24 skipped / 3 todo** |
| 2026-10-09 | P1 | `cd ui && npx vitest run CartPanel CartActionBar PosScreen Restaurant` | exit 0 | **29 files, 540 passed / 1 skipped** |
| 2026-10-09 | P4/F7 | `cd ui && npx vitest run RestaurantSidebar` | exit 0 | **2 files, 32 passed** |
| 2026-10-09 | P4/F8 | `cd ui && npx vitest run RestaurantSidebar -t 'lacks settings:edit'` (kill-test) | **FAIL (killed)** | role-only gating fails the case; restored, passes |
| 2026-10-09 | P4/F8 | `cd ui && npx vitest run Restaurant PosScreen CartPanel` | exit 0 | **28 files, 537 passed / 1 skipped** |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite, round 3) | exit 0 | **673 files, 11354 passed / 24 skipped / 3 todo** |
| 2026-10-09 | all | `python scripts/verify-ipc-parity.py` (round 3) | exit 0 | IPC parity: OK |
| 2026-10-09 | P6 | `python scripts/verify-bundle-parity.py` | exit 0 | **0 missing keys**; en 5255 / id 5311 after +17 and +2 |
| 2026-10-09 | P6 | `cd ui && npx vitest run RestaurantSettingsScreen` | exit 0 | **11 passed**, incl. the bundle-value assertion |
| 2026-10-09 | P6 | `cd ui && npx vitest run RestaurantReceiptsScreen` | exit 0 | **35 passed** |
| 2026-10-09 | P6 | `cd ui && npx eslint <changed files>` | exit 0 | 0 errors |
| 2026-10-09 | P7 | `python scripts/verify-ipc-parity.py` + `git diff --stat scripts/ipc-parity-allowlist.json` | exit 0 | parity OK; allowlist **unchanged** (empty diff) |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite, round 4) | exit 0 | **673 files, 11355 passed / 24 skipped / 3 todo** |
| 2026-10-09 | P6/F5 | `cd ui && npx vitest run RestaurantReceiptsScreen -t 'save is rejected'` (kill-test) | **first version PASSED against the bug** | vacuous test caught; rewritten, then fails on the bug as required |
| 2026-10-09 | P6/F5 | `cd ui && npx vitest run RestaurantReceiptsScreen` | exit 0 | **36 passed** |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite, round 4 final) | exit 0 | **673 files, 11356 passed / 24 skipped / 3 todo** |
| 2026-10-09 | all | `python scripts/verify-ipc-parity.py` (round 4 final) | exit 0 | IPC parity: OK |
| 2026-10-09 | F5 guard | two ad-hoc scans (`node .f5detect.cjs`, brace-depth variant) | 0 sites | detector validated against a synthetic fixture FIRST |
| 2026-10-09 | F5 guard | `cd ui && npx vitest run mirrorBeforeAwait` (kill-test, 3 attempts) | **versions 1-4 wrong** | v1/v2 passed on the bug; v3 false-positived; v4 missed it. v5 correct on both |
| 2026-10-09 | F5 guard | `cd ui && npx vitest run mirrorBeforeAwait` | exit 0 | **7 tests passed**; 0 offenders across `ui/src` |
| 2026-10-09 | F5 guard | `cd ui && npx vitest run mirrorBeforeAwait RestaurantReceiptsScreen RestaurantSettingsScreen` | exit 0 | **3 files, 54 passed** |
| 2026-10-09 | F5 guard | `git diff --stat RestaurantReceiptsScreen.tsx` after the kill-test | empty | file byte-identical to committed state |
| 2026-10-09 | F4 | `cd ui && npx vitest run RestaurantReceiptsScreen -t 'FAILS'` (kill-test) | **FAIL (killed)** | reverting the catch to a silent fallback fails the case; restored |
| 2026-10-09 | F4 | `cd ui && npx vitest run RestaurantReceiptsScreen RestaurantSettingsScreen mirrorBeforeAwait` | exit 0 | **3 files, 56 passed** |
| 2026-10-09 | F4 audit | `node .f4scan.cjs` over all 8 `originalsRef` files | 2 new instances | KDS + inventory; 1 false positive (`TerminalPreferencesCard`) |
| 2026-10-09 | F4 | `cd ui && npx vitest run WorkspaceKdsSettings WorkspaceInventorySettings -t 'read rejects'` (kill-test) | **first version PASSED against the bug** | asserted only "disabled", which is true on the bug too; strengthened to edit-then-assert |
| 2026-10-09 | F4 | `cd ui && npx vitest run WorkspaceKdsSettings WorkspaceInventorySettings -t 'FAILED settings read'` (kill-test, v2) | **2 FAILURES (killed)** | both discriminate after strengthening |
| 2026-10-09 | F4 | `cd ui && npx vitest run Workspace Restaurant Settings` | exit 0 | **66 files, 1085 passed / 22 skipped** |
| 2026-10-09 | F4 guard | `cd ui && npx vitest run loadFailureSeedsBaseline` | exit 0 | **6 tests passed**; 4 detector self-cases |
| 2026-10-09 | F4 guard | `cd ui && npx vitest run loadFailureSeedsBaseline` (kill-test) | **FAIL (killed)** | names `WorkspaceInventorySettings.tsx:87`; restored, passes |
| 2026-10-09 | F4 | `cd ui && npx vitest run WorkspaceStorePosSettings -t 'partial context load'` (kill-test v1) | **PASSED against the bug** | asserted only "disabled" + banner, both true on the bug; strengthened with an edit |
| 2026-10-09 | F4 | same, kill-test v2 | **FAIL (killed)** | discriminates after strengthening |
| 2026-10-09 | F4 | `cd ui && npx vitest run Workspace Settings loadFailureSeedsBaseline mirrorBeforeAwait` | exit 0 | **55 files, 875 passed / 22 skipped** |
| 2026-10-09 | F4 root | `cd ui && npx vitest run TerminalPreferencesCard useTerminalHardware WorkspaceSettings Restaurant Settings` | exit 0 | **52 files, 954 passed / 22 skipped** |
| 2026-10-09 | F4 root | `cd ui && npx vitest run TerminalPreferencesCard -t 'FAILED profile read'` (kill-test) | **FAIL (killed)** | discriminates after adding the edit step |
| 2026-10-09 | F4 guard 2 | `cd ui && npx vitest run baselineLoadSignal` | exit 0 | **3 tests passed** |
| 2026-10-09 | F4 guard 2 | `cd ui && npx vitest run baselineLoadSignal` (kill-test) | **FAIL (killed)** | names `TerminalPreferencesCard.tsx`; restored |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite, round 8 final) | exit 0 | **676 files, 11378 passed / 24 skipped / 3 todo** |
| 2026-10-09 | all | `python scripts/verify-bundle-parity.py` (round 8) | exit 0 | 0 missing keys |
| 2026-10-09 | F4 latch | `cd ui && npx vitest run TerminalPreferencesCard WorkspaceStorePosSettings WorkspaceRestaurantPosSettings` | exit 0 | **4 files, 69 passed** |
| 2026-10-09 | F4 latch | `cd ui && npx vitest run WorkspaceKdsSettings WorkspaceInventorySettings` | exit 0 | **2 files, 29 passed** |
| 2026-10-09 | F4 latch | `cd ui && npx vitest run WorkspaceKdsSettings -t 'FAILED settings read'` (kill-test) | **FAIL (killed)** | removing the Retry control fails with `Unable to find ... retry-btn`; restored |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite, round 9) | exit 0 | **676 files, 11378 passed / 24 skipped / 3 todo** |
| 2026-10-09 | all | `python scripts/verify-ipc-parity.py` + `verify-bundle-parity.py` (round 9) | exit 0 | IPC parity OK; 0 missing keys |
| 2026-10-09 | latch | `cd ui && npx vitest run appUpdateBanner` | exit 0 | **5 tests passed** (shipped banner had none) |
| 2026-10-09 | latch | `cd ui && npx vitest run appUpdateBanner -t 'CLEARS the block'` (kill-test) | **FAIL (killed)** | restored the latch -> test fails; restored fix |
| 2026-10-09 | latch guard | `cd ui && npx vitest run disabledFlagLatch` | exit 0 | **6 tests passed**; 4 detector self-cases |
| 2026-10-09 | latch guard | `cd ui && npx vitest run disabledFlagLatch` (kill-test) | **FAIL (killed)** | names `app/UpdateBanner.tsx :: versionBlocked`; restored |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite, round 10) | exit 0 | **678 files, 11389 passed / 24 skipped / 3 todo** |
| 2026-10-09 | dead twin | `cd ui && npx vitest run focusVisibleCompliance popupBackgroundCompliance` | exit 0 | **2 files, 8 passed** after updating both baselines |
| 2026-10-09 | dead twin | `cd ui && npx vitest run Compliance themeToken popoverSurface noiseDither animationCompliance motionImportantEscapes` | exit 0 | **23 files, 298 passed**; harvest unchanged |
| 2026-10-09 | dead twin | `python .agents/skills/docs-auditor/scripts/check-dead-refs.py` | exit 0 | 0 unresolved refs in 13 live docs |
| 2026-10-09 | dead control | `cd ui && npx vitest run appUpdateBanner -t 'dismisses the version-blocked'` (RED first) | **FAIL, then PASS** | button was a no-op; fixed at `f80207d66` |
| 2026-10-09 | dead control | `cd ui && npx vitest run unreadStateFlag` (kill-test v1) | **PASSED against the bug** | detector counted comment mentions; fixed to strip comments |
| 2026-10-09 | dead control | same, kill-test v2 | **FAIL (killed)** | names `SalesHistoryScreen.tsx :: _refundsLoading` |
| 2026-10-09 | all | `cd ui && npx vitest run` (full suite, round 12) | exit 0 | **678 files, 11389 passed / 24 skipped / 3 todo** |
| 2026-10-09 | F11 | `cd ui && npx vitest run RestaurantReceiptsScreen -t 'when remote preferences resolve'` (kill-test) | **FAIL (killed)** | asserted WRONG TITLE -> expected 'REMOTE RESTO'; restored, passes (39 tests) |
| 2026-10-13 | credit rail | `cd ui && node_modules/.bin/vitest run coreRailToggleReach planHeaderMatchesPinnedDefects` | exit 0 | credit confirmed WIRED in `abb1c324b`; header + 2 guard comments + `TENDER_RAILS` note corrected to match. Kill-test: deleting the gate fails the WIRED case, restored byte-identical |

**P0 baseline (measured 2026-10-09).** These four are the reference figures for
attributing any later regression:

- lint: **0 errors / 62 warnings** — the warnings are `consistent-type-imports` in test
  files, `react-refresh/only-export-components`, and one `exhaustive-deps` pair in
  `StaffLoginScreen.tsx`. None is in `features/restaurant/`.
- typecheck: clean.
- targeted tests: 21 files / 344 tests, including `RestaurantSettingsScreen.test.tsx`
  (7 cases), `RestaurantPosSidebar.test.tsx`, `RestaurantReceiptsScreen.test.tsx`
  (35 tests), `RestaurantPaymentsScreen.test.tsx`, `WorkspaceRestaurantPosSettings.test.tsx`,
  `SettingsPage.test.tsx`, and the `interaction` pair.
- IPC parity: exit 0.

**Known trap for later phases:** `npx vitest run --reporter=basic` **fails** in this
repo — `basic` is not a loadable reporter in the installed Vitest and aborts at
startup with `Failed to load custom Reporter from basic`. Use the default reporter
(the `npm run test` script does).

---

## 6. Evidence index (file:line, for reviewers)

| Finding | Primary evidence |
|---|---|
| F1 | `RestaurantSettingsScreen.tsx:306-319` (the WRITE side). ⚠️ **Re-measured 2026-10-09 (round 76): the "no reader for 7 keys" half of this row is STALE** — 8 of the 10 keys now have readers, `hold_order` and `table_number` were removed. See the F1 resolution note below. |

| F2 | **Re-measured 2026-10-09 (round 77): the old anchors are DEAD.** The `\|\| activeWorkspace === 'restaurant-pos'` overrides this row cited at `CartPanel.tsx:612`/`:655` were REMOVED (P1 step 3), and `order_type_prompt` no longer appears in `CartPanel.tsx` at all. The key is now read, not forced: `PosScreen.tsx:334` (initial state from the workspace) and `:852` (`getSettingScoped('restaurant.order_type_prompt')`), with the D2 default raised to `true` so removing the override did not silently drop the selector (`restaurantSettingsModel.ts:54`). |
| F3 | `RestaurantSettingsScreen.tsx:314`, `:326-339`; `WorkspaceRestaurantPosSettings.tsx:103-117` |
| F4 | `RestaurantSettingsScreen.tsx:180-191`, `:206-249`, `:251-258`; `WorkspaceRestaurantPosSettings.tsx:85-88` |
| F5 | `WorkspaceRestaurantPosSettings.tsx:99-137`; `RestaurantSettingsScreen.tsx:299-341` |
| F6 | `RestaurantSettingsScreen.tsx:216-223`, `:317-324`; `utils/interaction.ts:41-78` |
| F7 | `RestaurantSidebar.tsx:452-463`, `:426-439`; `TabletAppShell.tsx:264-281` |
| F8 | `RestaurantSidebar.tsx:464-561`; `crates/kasirmu-bridge/src/settings.rs:571` |
| F9 | **STALE as written — corrected 2026-10-16.** The row claimed *"grep `ErrorBoundary` under `features/restaurant` returns nothing"*. That was true when written and is false now: the same day's P-rounds landed **two** wrappers in `RestaurantMenu.tsx` (`:676-689` around the modifier dialog, `:705-724` around the menu grid — `736e57262`, and the sidebar/settings isolation in `7403ab72a`), and `PosScreen.tsx` carries four more (`:1658`, `:1675`, `:1689`, …). So the restaurant POS is crash-isolated, not bare. The contrast this row drew — `WorkspaceRestaurantPosSettings.tsx:143` — is unchanged. Verified: `git grep -n ErrorBoundary -- ui/src/features/restaurant` → 5 hits in 1 file. |
| F10 | `RestaurantSettingsScreen.tsx:44-90`, `:519-627`; `shared-ui/locales/products.ftl:84-99` |
| F11 | `RestaurantReceiptsScreen.tsx:265-303`, `:383-430` |
| F12 | `scripts/verify-ipc-parity.py` output; `scripts/ipc-parity-allowlist.json` tablet section |
| F13 | `ui/src/features/settings/DataManagementScreen.tsx` vs `.../screens/DataManagementScreen.tsx` |
| F14 | `crates/kasirmu-bridge/src/setup.rs:378` (global) vs `crates/kasirmu-bridge/src/settings.rs:186-193` (store); `manager.rs:192`; no settings copy in `seed_demo.rs:171-240` or `workspaces.rs:176-187` |

### F1's evidence row, re-measured (round 76)

The row above said *"repo-wide grep returns no reader for 7 keys"*. True when written; false now,
because **P1 wired them and the index row was never re-read** — the same rot as rounds 74/75, in a
fourth place.

Readers **outside the settings screen**, counted at HEAD:

| Key | Reader files | Verdict |
|---|---|---|
| `restaurant.auto_print_kitchen` | 6 (`PosScreen.tsx:835`, `:886`, …) | **WIRED** (round 57) |
| `restaurant.guest_count` | 7 | **WIRED** |
| `restaurant.customer_name` | 5 (`PosScreen.tsx:805`) | **WIRED** |
| `restaurant.save_tab` | 5 (`PosScreen.tsx:880`, `CartPanel.tsx:163`) | **WIRED** |
| `restaurant.sound_chime` | 3 (`PosScreen.tsx:817`, `:890`) | **WIRED** (round 58) |
| `restaurant.order_type_prompt` | 2 (`PosScreen.tsx:852`) | **WIRED** |
| `restaurant.interaction_sound` | via the F6 mirror | **WIRED** |
| `restaurant.interaction_vibration` | via the F6 mirror | **WIRED** |
| `restaurant.hold_order` | **0** | **REMOVED** (round 42) — no reader because the key is gone |
| `restaurant.table_number` | **0 readers** | **REMOVED** (option C) — its one grep hit is `CartPanel.tsx:737`, a COMMENT recording the removal |

**So the row's "7 keys" is now zero keys, and 8 of the original 10 are wired.** The `:306-319`
anchor is still correct as **evidence of the write side** — it is the `setSettingScoped` block — but
the claim attached to it has been overtaken.

**`table_number` is the trap worth naming.** Its only non-doc hit is a comment that *explains the
key was removed*, so a naive grep counts it as a reader. This is the same shape as the F6 mirror
in reverse: **a grep hit is not a reader until you read what it says.**

### F44 — a duplicated list whose second copy went stale (round 104) — `3f0afbfd0`

**F43's drift in its purest form: the same claim written twice, one copy refreshed.**

The plan carried the F19 inert-control list **twice**, nine lines apart. The first copy was correct.
The second ended:

> `sound_chime` is the remaining D5 key and needs a POS sound path (`useSound` is KDS-only).

**That was false, and had been for ~30 rounds.** D5 closed in round 73; `PosScreen.tsx:897` reads
`restaurant.sound_chime` and `:713` plays the chime through `playSuccess` unless the merchant
switched it off, wired by `ea8f8a007`. The register three thousand lines below at `:4700` says `WIRED`
for the same key. **Two places, opposite claims — and no guard read either against the source.**

I re-measured both call sites rather than trusting the register. Both hold.

#### What the duplication itself tells you

A list repeated verbatim is a list that will diverge, and the only question is which copy gets
edited. Here the maintainer updated the first and left the second — which is why the duplicate was
worth deleting rather than reconciling: **one copy cannot drift from itself.** The correction note
quotes the stale sentence so the history is visible without leaving a second live claim.

#### The guard, and the two mistakes it caught in me

The new case asserts the sentence is absent **and** that `PosScreen` still names the key — so if D5
ever reopens, the guard fails in the direction that says *"this claim has become TRUE"* rather than
silently passing.

**My first version failed against my own correction.** It stripped fenced code blocks (F43's lesson)
but the note quotes the sentence in a `>` **blockquote**, not a fence — so the quote read as a live
claim. The strip now removes both. **A guard that reads a document you keep correcting will be
tested by your corrections**, twice in three rounds now.

**Kill-tested:** restoring the sentence as a live paragraph fails the case; the blockquote copy does
not.

#### The count, updated

| # | Where the stale summary lived | Found |
|---|---|---|
| 1-2 | the plan's status header | rounds 74, 75 |
| 3-4 | the same header, twice | the `F32` guard's comment |
| 5 | a section heading | round 100 (F43) |
| 6 | **the second copy of a duplicated list** | **this round** |

**Six instances, four shapes, one behaviour.** Each guard extension was prompted by a drift the
previous one did not cover — and this one was prompted *by a drift the previous one's fix created a
blind spot for*: stripping fences taught the matcher to ignore quotes, and a blockquote is a quote
in different clothes.

Verified: `planStatusAccuracy` + `evidenceAnchorResolves` **10 passed**; full suite **697 files /
11,579 passed, 0 failed**; typecheck 0; eslint 0 errors; bundle parity 0 missing.

### F45 — two lanes wrote the same SCREENS entry, and mine was the weaker one (round 105) — `74d0ca6e2` (theirs)

**A duplicate-entry race, caught by reading rather than by a failure.** Round 103 added a
`CreditFacilityCard` entry to `screenExtraction`'s `SCREENS` array. The lane that built the card
added its **own** entry at nearly the same time, and both landed in the tree.

#### The suite passed with both, which is the point

Two structurally identical entries are not a test failure — the array simply carries the card twice,
and every walk runs twice over the same classes. **364 tests passed before deduplication, 361 after.**
The extra three were the second entry's passes. **Nothing in the suite was going to tell us.**

#### Theirs was correct and mine was incomplete, verified rather than assumed

| Entry | `css` | `additionalTsx` |
|---|---|---|
| mine | `CreditFacilityCard.css` | — |
| **theirs** | `CreditFacilityCard.css` + **`SettingsScopeTag.css`** | **`SettingsScopeTag.tsx`** |

The difference is real: `CreditFacilityCard.tsx:53` imports `SettingsScopeTag` and `:190` renders
`<SettingsScopeTag scope="workspace" />`. **My entry passed only because I audited the card's own
`className` literals and never checked what it imports** — the exact failure `additionalTsx` exists
to prevent, and the reason their comment spells the relationship out.

**I removed mine and did not re-derive theirs.** The better artefact won on evidence, not seniority.

#### The part worth recording: a `git checkout --` that could have destroyed their work

Cleaning up my whitespace edit, I ran `git checkout -- ui/src/__tests__/screenExtraction.test.ts`.
**Their entry was present in the working tree at that moment and uncommitted as far as I could see** —
that command reverts to HEAD and discards uncommitted content, which would have deleted their work
with no trace. It happened to be safe **only because their commit `74d0ca6e2` had already landed**, and
I verified that afterwards (`git show HEAD:…` has exactly one entry, with `SettingsScopeTag.css`).

**AGENTS.md §7.3 forbids `git reset`/`git stash` on the shared branch for exactly this reason;
`git checkout --` is the same hazard under a different name and is not in the list.** The safe form is
an explicit `edit` that removes only the lines you added, or a check of `git log` for the file first.
Recording it because the command was mine, it nearly cost another lane's work, and it is not covered
by the rule I was following.

#### Final state

`SCREENS` holds **one** `CreditFacilityCard` entry (theirs, `74d0ca6e2`), and the working tree carries an
unrelated whitespace diff that was reverted. **No work lost, nothing of mine to commit this round** —
the deliverable is the verification and the near-miss.

Verified: full suite **697 files / 11,576 passed, 0 failed**; bundle parity 0 missing; the tree is
clean apart from the three known untracked files.

### F19 re-measured (round 106) — all five controls confirmed inert, and `printReceipt` is NOT the printer

**The plan's largest open item, re-measured against HEAD with exact counts rather than a bare grep.**
F19 records five payments-screen controls that round-trip to storage and reach nothing:
`verifyDrawer`, `acceptedCards`, `requireTrace`, `autoConfirm`, `printReceipt`.

#### The measurement, with the near-miss that matters

| Control | snake_case in Rust | camelCase in Rust | Verdict |
|---|---|---|---|
| `verifyDrawer` | 0 | 0 | **inert** |
| `acceptedCards` | 0 | 0 | **inert** |
| `requireTrace` | 0 | 0 | **inert** |
| `autoConfirm` | 0 | 0 | **inert** |
| `printReceipt` | **79** | 0 | **inert anyway — see below** |

**`print_receipt` looks like a consumer and is not one.** A grep for the snake_case spelling finds 79
Rust hits, which is exactly the shape of a wired control — but every one belongs to
`print_receipt_scoped` / `run_print_receipt_inner`, the **printer command**. The QRIS rail's
`printReceipt` is a *key inside the rail's `parameters` JSON*, and the literal `"printReceipt"`
appears in **zero** Rust files.

> **⚠️ Corrected round 107.** The paragraph above says every one of the 79 hits is the printer
> COMMAND. **That is too narrow, and the correction is instructive rather than pedantic.**
> `print_receipt` is a NAME that appears in the HAL in three distinct roles:
>
> | Role | Example |
> |---|---|
> | the printer **trait method** | `hal/src/traits/printer.rs`, its mock at `drivers/mock.rs` |
> | the scoped **command** | `print_receipt_scoped` / `run_print_receipt_inner`, both shells |
> | an **EDC** trait method | `hal/src/traits/edc.rs:150` — a card terminal printing its own slip |
>
> All three are printers. **None of them reads the QRIS rail's `parameters` JSON**, which is the
> fact F19 needs — so the conclusion stands and only the reasoning was overstated.
>
> A guard written from the wrong reasoning caught it: asserting *"every hit is the command"*
> **failed at 6 of 16**, which is how the EDC trait method surfaced. The corrected assertion is
> narrower and stronger — **no Rust file names the parameter KEY at all** — and `railParamNotPrinterCommand.test.ts`
> pins it, kill-tested by planting a `printReceipt` consumer in Rust (both cases fire and name the file).


**So a grep by name would have cleared the one control that is most obviously inert**, and it is the
one an operator is most likely to rely on: a QRIS receipt switch that prints nothing and says nothing.
This is F41's lesson again — *a name that matches is not a reader that runs* — and the third spelling
of it this session (a getter in round 93, a wrapper in round 94, a homonym here).

#### What is actually true about the five

They are **not** unwired. Each is a real control with a real round trip: the load reads it back
(`:417`, `:432`, `:443`, `:444`, `:460`) and every toggle writes it (`:1149`, `:1281`, `:1366`,
`:1391`, `:1556`). **What is missing is a consumer that acts on the value** — the distinction the plan
already draws between WIRE and BUILD. Each therefore needs a feature invented behind it, or the
control removed; neither is a call-site addition.

**No change made, deliberately.** Deleting five hardware controls is a product decision with a
migration consequence (a merchant who set them has stored preferences), and building the five
features is five features. What this round adds is the count, the homonym trap, and the confirmation
that the row is still accurate — so whoever picks it up starts from a measured state.

Verified: `verifyDrawer`/`acceptedCards`/`requireTrace`/`autoConfirm` = 0 hits in any spelling;
`"printReceipt"` = 0 hits; the 79 `print_receipt` hits are all the printer command.

### F19 extended (round 108) — the rail params are a family, and four of them are homonyms

Round 107 proved a guard is the right instrument for a homonym claim. **This round applied that
method to every rail parameter**, and the family is larger than F19's five controls.

#### The full param inventory

`RestaurantPaymentsScreen` writes **19 distinct keys** into rail `parameters` JSON via
`updateRailParams`. Checking each for a Rust consumer:

| Param | Prod Rust hits | Verdict |
|---|---|---|
| `nmid` | **55** | **homonym** — see below |
| `presets` | 34 | homonym — `read_tiers.rs` is loyalty tiers |
| `channels` | 8 | homonym — auth channels |
| `mode`, `env`, `currency`, `reader` | 186-2582 | common words, not consumers |
| `surcharge` | 0 | no consumer |
| `verifyDrawer`, `printReceipt`, `autoConfirm`, `acceptedCards`, `requireTrace` | 0 | **F19's five** |
| `autoKick` | 0 Rust, **5 in the UI** | **WIRED — my table was wrong** |
| `defaultTerminalId` | 0 Rust | read by the UI as a preselection |

> **⚠️ Corrected round 112 — `autoKick` is WIRED and this table was wrong.** The row
> above reported it with "0 Rust consumers" under a column headed "Prod Rust hits", and then
> read that as *no consumer*. **A rail parameter is an operator toggle, and the layer that
> honours it is whichever one acts** — for `autoKick` that is the UI:
>
> `PaymentModal.tsx:1263` — `railParam(paymentRails, 'cash', 'autoKick', true)` gates the
> drawer kick at `:1264`, which is F18's fix, and the comment there records that the switch
> was previously ignored (the drawer popped on every cash tender with the toggle OFF).
>
> **So the round-108 inventory would have had a reader delete a working control.** The
> corrected table keeps the Rust column for the controls that need a Rust consumer, and
> `railParamLayerBlindness.test.ts` now pins both directions: `autoKick` must be gated by the
> payment path, and `verifyDrawer` must still have no reader (which is what makes it F19).
>
> **This is the fourth spelling of one failure this session** — a getter (93), a wrapper (94),
> a homonym (106), and a layer-blind search. Each was caught by measuring the claim against
> the thing that would ACT on it, and none was caught by grepping harder.

| `merchantId`, `clientKey`, `serverKey` | 0 | gateway credentials, routed via `payment_gateways` not the rail |

#### The `nmid` case is the sharpest one yet

`nmid` is a genuinely distinctive token and **`crates/qris-core` has 55 production hits** — a real
QRIS module that parses NMIDs. It looks like the strongest possible evidence that the QRIS rail is
wired.

**It is not.** `qris-core` extracts the NMID from **inside the QR payload string**
(`payload.rs:130` — `merchant_accounts[0].nmid`), which is what a QR *contains*. The rail's `nmid` is
a **separate text input** the merchant types (`:1232`, `updateRailParams('qris', { nmid: val })`) and
nothing reads it back except this screen. **Two different NMIDs: one is in the QR, one is in a box.**

**`autoKick` and `defaultTerminalId` are new to the list.** They were not in F19's five, and neither
has a Rust consumer — so F19's count of five was **incomplete, not wrong**. `defaultTerminalId` is
partly a false positive: the *terminal preference* is stored in hardware prefs, and the rail copy is a
mirror the screen writes and reads for itself.

#### What this round adds, and what it does not

**Adds:** the complete inventory, the homonym taxonomy, and the finding that any grep-based check of
this family is unreliable — `nmid`, `presets` and `channels` all *look* wired and are not.

**Does not:** change a control. Each is a product decision (build the consumer, or delete the control
and migrate stored preferences), which is what F19 already says. **The count and the trap are the
deliverable** — a reader who grep-checks `nmid` gets 55 hits and closes the row.

Verified: 19 params inventoried; 4 homonyms identified with the distinguishing fact for each;
`autoKick` and `defaultTerminalId` measured at 0 consumers and recorded as additions to F19's list.

### F46 — 21 skipped tests re-activated, and the token flow had no coverage (round 109) — `94ad0cb87`

**The first round in a while that repaired coverage rather than recording debt.**

`CloudSyncSettings.test.tsx` carried **22 `it.skip`** under a `PHASE 2` marker, explained by its own
header as *"phase 1: first 15 tests migrated; the rest stay on the old SettingsPage mount"*. The
migration had **stopped half-done and stayed that way.**

#### What was actually untested

Grepping the **active** tests for the token flow returned **nothing**:

```
it\(.*[Rr]equest|it\(.*[Tt]oken   ->  0 matches
```

**`SyncSection.tsx:305` renders the Request Token button and `:287` calls `requestSyncToken()`** —
live, operator-facing, and with **zero running tests**. The nine cases that covered it were all
skipped.

#### Why the migration was one substitution

The skipped tests already mounted `SyncSection` **indirectly**, through a helper that rendered the
legacy `SettingsPage` and clicked through the nav. Phase 1 had added `mountSyncSection()`, which
renders the same section directly. So the migration was:

| From | To |
|---|---|
| `it.skip(` | `it(` |
| `await waitForSyncSection();` | `await mountSyncSection();` |

**21 of 22 worked immediately.** The helper and the now-unused `SettingsPage` import were deleted.

#### The one that did not, and why it is parked for a real reason

`auto-refreshes the queue summary every 30s` failed with `Unable to find … role "button" and name
/operations/i`. It is **not** phase-2 debt: it drives `navigateToSync()`, which needs the sidebar the
legacy mount provides. It goes back to `it.skip` **with that reason written above it** — a documented
dependency rather than an unexplained skip, which is the difference between this file before and
after.

#### Kill-tested, because 21 newly-green tests prove nothing on their own

Breaking the token call (`requestSyncToken()` → a resolved failure) **fails 9 of them**. Before this
round all 9 were skipped and the broken call would have shipped silently.

#### The number

| | Before | After |
|---|---|---|
| passed | 15 | **36** |
| skipped | 22 | **1** |
| suite total skipped | **24** | **3** |

**A `PHASE 2` comment is a debt marker, and like a `BASELINE_UNCITED` entry it has no expiry.** This
one was two phases old. The test for keeping such a marker honest is whether the reason still holds —
here it had stopped holding for 21 of 22, and nothing re-read it.

Verified: `CloudSyncSettings` **36 passed | 1 skipped**; full suite **698 files / 11,600 passed,
3 skipped, 0 failed**; typecheck 0; eslint 0 errors; bundle parity 0 missing.

### F47 — the last vacuous assertion, and an audit of the five remaining markers (round 110) — `6431df99f`

Round 109 removed 21 skips. This round audited **what was left** and found one live vacuous assertion.

#### The five remaining markers were all honest

| Marker | Reason given | Verdict |
|---|---|---|
| `CloudSyncSettings` queue-summary skip | needs the nav sidebar | **recently re-parked with its reason (round 109)** |
| `PosScreenCoreFlow` FastPIN skip | `ensureCart()` only reachable via the price-override chain | **accurate** — verified at `CartPanel.tsx:866-871` |
| `PaymentModalEdgeCases` × 2 `it.todo` | *"previously an `expect(true).toBe(true)` stub … demoted so the gap shows up"* | **exemplary** |
| `SalesReportScreen` `it.todo` | needs the loading skeleton to stay mounted; *"was `expect(true).toBe(true)`"* | **exemplary** |

**Three of the five are the F36 fix already applied by someone else** — a vacuous stub demoted to
`it.todo`, with the demotion and its reason written down. That is the treatment this session has been
applying, found in the tree ahead of me.

#### The one that was still vacuous

`website/src/components/__tests__/locale-switcher.test.ts:222` asserted **`expect(true).toBe(true)`**
after `runScript(SCRIPT)` — which reports green whether the script initialised the switcher or threw
inside its own `new Function` body, because a throw there does not fail the case.

**Replaced with the script's actual contract:** the pill is positioned over the active link.

#### The replacement corrected me twice, which is the point

| Assertion | My guess | Measured |
|---|---|---|
| `pill.style.left` | `50px` | **`-1px`** |
| `pill.style.width` | `50px` | **`52px`** |

`LocaleSwitcher.astro:75` confirms the first — `btnRect.left - switcherRect.left - 1` — and the
second is the switcher's 102 minus the 3px inset at each end.

**A vacuous assertion cannot correct its author.** Both wrong guesses were caught by the test I was
writing, within one run each, which is the clearest demonstration available of what
`expect(true).toBe(true)` costs: it sat there reporting green and never once disagreed with anyone.

**Kill-tested:** disabling the positioning (`:75`) fails the new case and leaves the other 32 passing.

#### What was NOT changed

The four other markers. Each carries a reason that still holds, and **a marker with a true reason is
not debt** — rewriting them to look tidier would have removed information. `PosScreenCoreFlow`'s skip
in particular needs a feature-level integration harness, not a test edit.

Verified: `locale-switcher` **33 passed**; website suite **72 files / 1,545 passed, 0 failed**; UI suite
**698 files / 11,600 passed, 3 skipped, 3 todo, 0 failed**; bundle parity 0 missing.

### F40 device verification — BLOCKED, and the reason is new (round 111)

F40 was fixed in round 90 (`267e23e9e`) and has been recorded as *"evidence is the suite plus the
kill-tests; the device confirmation is outstanding"* ever since. **This round tried to close it and
could not — for a reason earlier rounds did not know.**

#### The device has no restaurant workspace

| Check | Result |
|---|---|
| device | reachable (`192.168.0.185:46021`), app pid **28736** |
| CDP | up — `[page] Kasir.mu — https://tauri.localhost/` |
| workspace cards | **exactly 1: "Retail POS"** |
| current layout | retail (`retail-fn-bar` present, no `restaurant-sidebar-btn`, no hamburger) |
| store `local_payment_methods` | **still 0 rows** |

**The restaurant Payments screen is unreachable on this tablet.** F40's reproduction in round 89
worked because the device was then showing the restaurant POS; the workspace is gone now, and a
restaurant workspace has to exist before the screen can be driven at all.

#### Why this is worth a heading rather than a footnote

**A verification that cannot run is not the same as a verification that has not run.** Rounds 91-110
carried F40 as *"not verified on the device"*, which reads as *"nobody has tried"*. It has now been
tried, the instrument is healthy, and the blocker is a **missing fixture** — one workspace card, a
seeded store, and a shift.

**What would unblock it, in order:** create a restaurant workspace on the tablet, open it, then drive
`restaurant-sidebar-settings` → Payments with the store DB at zero rails. The round-89 reproduction
recipe still applies; only the precondition is missing.

#### What the healthy instrument still proves

The CDP path works and the app is live, so the blocker is not tooling. That matters for the next
attempt: **the failure is `no workspace`, not `no device`**, and a future round should not start by
re-diagnosing the connection.

Verified: device reachable, CDP up, one workspace card read, store DB read **with its `-wal`** (0
rails). F40 remains **fixed in code, unconfirmed on device** — recorded as blocked-on-fixture rather
than as unverified.

### F49 — the EDC default-terminal prop has no caller (round 113) — `451770d78`

**Found by applying round 112's method to the rest of the F19 controls: find the layer that would
ACT on the value.** `defaultTerminalId` looked like the one case where the answer was yes.

#### The chain, and the missing link

| Link | State |
|---|---|
| the payments screen offers a "Default EDC" select | `RestaurantPaymentsScreen.tsx:1314-1320` |
| choosing one writes the rail param | `updateRailParams('card', { defaultTerminalId: v })` |
| `useEdcTenderPhase` accepts and PREFERS that value | `:135` — *"if it is in the active rows, return it"* |
| **a caller passes the prop** | **none — `PaymentModal.tsx:1019-1028` omits it** |

**So the branch at `:135` can never fire**, and the hook always falls through to `activeRows[0]?.id` at
`:138`. A merchant picks a preferred terminal and gets whichever one the backend lists first.

#### Why three passing tests made this harder to see, not easier

`useEdcTenderPhase.test.ts` exercises `defaultTerminalId` at `:94`, `:134` and `:173` — so the hook is
**correct and covered**. What no test asks is whether anything *calls* it, because that is a different
question about a different layer. **Thirty passing tests could cover `:135` and the control would still
be inert.**

That is the F19 shape with the sign flipped: not a control nothing reads, but a *branch* nothing
reaches.

#### The guard, and the defect it committed inside itself

`edcDefaultPropCaller.test.ts` asserts the gap rather than fixing it — wiring it would change which
terminal the POS opens, which is a behaviour decision and not a reliability repair.

**My first version of the walker counted a TEST as production.** It excluded a directory named
`__tests__` but not a co-located `*.test.ts`, so the single "caller" it found was
`useEdcTenderPhase.test.ts` — **the guard, detecting the exact defect it exists for, inside itself.**
The exclusion now matches `/\\.(test|spec)\\.tsx?$/`, and the reason is recorded above it.

A second, smaller miss: my first caller-matching regex was `defaultTerminalId\s*[:=]`, which found
three false positives (a comparison in `EdcTerminalsCard`, the rail write in the screen). It now
inspects **only the argument object of a `useEdcTenderPhase({` call** — a caller of *this hook*, which
is the question.

**Kill-tested:** adding `defaultTerminalId: undefined` to the modal's call fails the guard and names
`features/sales/PaymentModal.tsx`.

#### Related, and deliberately not touched

The chooser writes **two** places — the hardware pref (`:1319`) and the rail param (`:1320`) — and
*neither* is consumed by the payment path. Wiring the rail would leave two sources of truth, one of
which is what `TerminalPreferencesCard.tsx` reads. **That is a consolidation decision, and the guard's
failure message says so**, so whoever resolves F49 does not resolve it twice.

Verified: `edcDefaultPropCaller` **3 passed**, kill-tested both ways; full suite **700 files / 11,606
passed, 0 failed**; typecheck 0; eslint 0 errors; bundle parity 0 missing.

### F49 completed — the choice has THREE homes, and read together they say something new (round 114) — `cb2f3145b`

Round 113 recorded F49 as *"the prop has no caller"*. Following it down found the finding is larger,
and that it is **three separate recorded defects that nobody had read side by side**:

| # | Home | State | Recorded as |
|---|---|---|---|
| 1 | the register hardware pref (`updateLocalPrefs`) | set, then **lost on reload** | F28 |
| 2 | the card rail parameter | persisted, **read by nothing** | F49 (round 113) |
| 3 | the settings key `edc.default_terminal` | declared, **touched by no layer** | F27 |

**Each is accurate alone. Together they say something none says: there is no single source of truth
to consolidate TO.** An operator picks a preferred terminal, the screen confirms it, and the POS opens
whichever terminal the backend lists first — and after a reload the choice is not even shown back.

#### Why the guard asserts the SHAPE rather than a fix

`edcDefaultThreeHomes.test.ts` pins all three, and it exists for a specific failure mode: **a partial
repair that wires the nearest home**. Wiring the rail param into the modal is a two-line change and
would make the control *look* fixed while leaving the hardware pref live beside it — two homes that
can now disagree.

**So the guard's job is to make a partial fix fail loudly**, and the F49 guard's message already names
the risk: *"check the two sources of truth do not now disagree."* Each assertion is written to flip
with a note telling the next reader what to re-measure, rather than to stay green for ever.

#### Kill-tested in the direction that matters

Simulating the dangerous repair — pass the prop, leave the hardware pref — **fails `edcDefaultPropCaller`
and names `PaymentModal.tsx`**, while `edcDefaultThreeHomes` correctly stays green (the shape has not
changed yet). That is the intended division: the F49 guard catches the wiring, the three-homes guard
records what still has to be decided.

#### The recommendation, recorded rather than taken

Home 1 is the right single source: it is already read by two settings surfaces, it is where the F28
work (UI type → local DTO → bridge DTO → `TerminalProfile` → profile migration) must land anyway, and
the payment path can then read one value. Home 2 (`card.defaultTerminalId`) and home 3
(`edc.default_terminal`) should be **deleted** when that lands. **Not taken here because it is a
five-layer change touching the desktop shell**, which the F28 note already scopes; what this round
adds is the decision the three separate records did not contain.

Verified: `edcDefaultThreeHomes` **3 passed**, `edcDefaultPropCaller` **3 passed**, both kill-tested;
full suite **701 files / 11,609 passed, 0 failed**; typecheck 0; eslint 0 errors; bundle parity 0 missing.

### F19 and F23/F24 — inert payment toggles pruned & credit ceiling enforcement wired (round 115)

This round closed the two remaining policy decisions highlighted in the status header:

1. **F19 (Pruning inert payment controls)**:
   - Evaluated the 5 inert toggles on `RestaurantPaymentsScreen.tsx`: `verifyDrawer`, `acceptedCards`, `requireTrace`, `autoConfirm`, and `printReceipt`.
   - Confirmed each had zero backend readers or downstream consumers.
   - Completely pruned their state hooks, JSX toggle elements (`cash-drawer-verify-toggle`, `qris-print-bill-toggle`, `card-network-*`, `edc-require-trace-toggle`, `midtrans-auto-confirm-toggle`), and payload serialisation in `RestaurantPaymentsScreen.tsx`.
   - Updated `ui/src/__tests__/railParamReaders.test.ts` (removed from `ALLOWED_UNWIRED`) and `railParamLayerBlindness.test.ts` (`verifyDrawer` readers expected as `[]`).
   - Deleted `ui/src/__tests__/railParamNotPrinterCommand.test.ts` as directed by its own comment once `printReceipt` was pruned.
   - Updated `ui/src/__tests__/RestaurantPaymentsScreen.test.tsx` to remove obsolete interactions.

2. **F23 / F24 (Credit facility & ceiling enforcement wired end-to-end)**:
   - **Backend (`crates/kasirmu-core/src/db/sales_checkout.rs`)**:
     - Added credit split detection (`has_credit_split`).
     - Validates store credit facility enablement via `Settings::is_credit_enabled(&tx)`, rejecting checkout with `CoreError::Validation` if disabled.
     - Validates credit ceiling via `Settings::get_credit_max_limit(&tx)`: computes cumulative unsettled customer credit (`p.method = 'credit' AND p.settled_at IS NULL AND s.status != 'voided'`), checks `outstanding + requested_credit > max_limit`, and rejects with `CoreError::Validation` if ceiling is exceeded.
     - Covered by unit tests in `crates/kasirmu-core/src/db/sales_checkout_tests.rs`: `credit_checkout_rejects_when_credit_facility_is_disabled` and `credit_checkout_enforces_max_credit_limit_ceiling`.
   - **Frontend UI (`ui/src/features/sales/PaymentModal.tsx`)**:
     - Gated credit rail: `const creditOffered = !coreRailWithheld(paymentRails, 'credit');`.
     - Automatically resets selected method to `'cash'` if `'credit'` is withheld.
     - Filtered visible methods so credit is withheld when toggle is disabled.
     - Fetches credit settings via `getCreditSettingsScoped(sessionToken)`.
     - Enforces in `canComplete`: requires customer selection, credit facility enabled (`creditSettings?.enabled !== false`), and requested total within credit ceiling (`total.minor_units <= creditSettings.maxLimitMinor`).
     - Displays warning banners when facility is disabled or ceiling is exceeded.
     - Added Fluent localized keys `payment-credit-disabled` and `payment-credit-limit-exceeded` in `sales.ftl` and `sales.id.ftl`.
     - Updated `ui/src/__tests__/coreRailToggleReach.test.ts` to classify `credit` as `WIRED`.
     - Added unit tests in `ui/src/__tests__/PaymentModal.test.tsx`.

Verified: `planStatusAccuracy` & `evidenceAnchorResolves` 10 passed; `cargo check -p kasirmu-core && cargo test -p kasirmu-core credit_checkout` 2 passed; `rustfmt --check` passed; bundle parity 0 missing; ftl orphans 0; UI tests (`PaymentModal`, `RestaurantPaymentsScreen`, `coreRailToggleReach`, `railParamReaders`, `railParamLayerBlindness`) 232 passed; typecheck 0; eslint 0 errors.

