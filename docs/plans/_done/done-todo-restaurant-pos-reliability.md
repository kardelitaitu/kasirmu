# done-todo — Restaurant POS reliability: tauri-desktop + tauri-mobile

> **Created 2026-10-09 · status: COMPLETE (2026-10-23) — P0–P8 DONE. F19 and F23/F24 CLOSED. P1 is clean:
> all settings keys wired and active (including `restaurant.dispatch_on_tab_save` wired in
> commit 9377011c6). Acceptance verified: IPC parity, typecheck, vitest (30 files / 418 tests).**
>
> **NO open code defects — the two pinned items are both CLOSED (2026-10-14, docs-auditor).**
> The header previously read *"TWO open items are PINNED, not fixed"*, and both have since been
> resolved by explicit owner rulings rather than by drift:
>
>  · **item 1 (the two INERT core-rail toggles) — WIRED 2026-10-14, this commit.** The ruling
>    rejected the "universal by design" framing it was parked under; see below.
>  · **item 2 (the receipt preview and `currency.thousands_separator`) — CLOSED 2026-10-13**
>    by `e84ccdc62` + `e0ffa8213`. Recorded in full below.
>
> The enforcement pair now asserts the OPPOSITE claim and still fails if this header drifts:
> `ui/src/__tests__/planHeaderMatchesPinnedDefects.test.ts` compares this header against
> `coreRailToggleReach.test.ts`'s ledger, which is EMPTY of inert rails, and
> `ui/src/__tests__/planStatusAccuracy.test.ts` pins this file's stale-work class by name.
>
> 1. ~~**Two INERT core-rail toggles** — `cash`, `card`.~~ — **WIRED 2026-10-14 on an
>    owner ruling, in this commit.** `PaymentModal` now applies
>    `!coreRailWithheld(paymentRails, 'cash')` and `...'card'` in three places each: the
>    tender-list filter, a redirect that moves a withheld selection to another live rail,
>    and the Complete guard. `coreRailToggleReach.test.ts` moved both entries from INERT
>    to WIRED per its own INVERT-DO-NOT-DELETE instruction, and its INERT map is now empty.
>
>    **Why the ruling went this way, because the park's own reasoning argued otherwise.**
>    The text above said both rails are UNIVERSAL — a site with no EDC still takes a card by
>    hand — and concluded that wiring "changes checkout behaviour". That is true of
>    `railOffered` and false of `coreRailWithheld`, which is what the other three rails use
>    and why it exists: it distinguishes THREE states. No row -> offered. `is_enabled: true`
>    -> offered. Only an explicit `is_enabled: false` -> withheld. So the no-EDC site keeps
>    its hand-keyed card exactly as the note promised, and the only behaviour that changes is
>    the operator's OWN saved switch being honoured — which is the point: the switch was
>    persisting `is_enabled` to the rail row and the modal never read it, a control that
>    changed nothing. Four behavioural cases in `PaymentModalSaleFlow.test.tsx` pin it,
>    including the no-row case the reasoning depends on.
>
>    **`credit` was the third member and is now WIRED — corrected 2026-10-13.** The owner
>    answered the parked question by wiring it, in `abb1c324b` `feat(sales): enforce credit
>    ceiling and prune inert payment toggles`. `PaymentModal` now applies
>    `!coreRailWithheld(paymentRails, 'credit')` in three places: the tender-list filter
>    (`:2251`), a redirect that returns a withheld selection to cash (`:370`), and the
>    Complete guard (`:1160`). Verified by running the guard — 3 tests pass — and by reading
>    the four `creditOffered` sites. **This header, the guard's file comment and
>    `useLocalPaymentRails.ts`'s `TENDER_RAILS` note all still called it "parked" AFTER the
>    code stopped agreeing**, which is the same header-lag mechanism this file has corrected
>    five times; the three prose sites were fixed together. No code changed here: the wiring
>    landed in `abb1c324b` and this is the summary catching up to it.
>
> 2. ~~**The receipt preview cannot express `currency.thousands_separator`**~~ — **CLOSED
>    2026-10-13 (round 50, `d42d1e833`).** The printer honours the setting (two backend
>    readers) and `formatMoney` now does too.
>
>    **What the fix needed, and why it took 30 rounds.** The prose above was right that
>    `formatMoney` groups by locale only and that the value is behind IPC — and wrong that
>    this made it a design decision, because the obstacle was one hop wide:
>
>      1. `e84ccdc62` put `thousands_separator` on `StoreSettingsDto`, reading the core
>         accessor that already existed with **no caller in `ui/src`**.
>      2. `utils/storage.ts` gained `getThousandsSep` / `setThousandsSep` /
>         `thousandsSepFor` — the synchronous localStorage bridge `formatMoney` needs, the
>         same shape `getDecimalSep` already had for the decimal separator — and
>         `SettingsContext` writes through from the DTO on every store load.
>      3. `formatMoney` takes a `thousandsSep` argument and groups the integer part
>         itself, with `useGrouping: false` so `Intl` cannot also group.
>
>    The 149-call-site synchronous formatter was never the blocker; no value reached it.
>
>    `ReceiptPreviewGroupingParity.test.ts` retired its own ledger entry the moment the
>    change landed — "formatMoney no longer groups by locale alone — delete its
>    LOCALE_GROUPED_WITHOUT_SETTING entry" — and its assertion was flipped rather than
>    deleted, so a future locale-only formatter still fails. Two new suites pin it:
>    `formatMoneyThousandsSeparator.test.ts` (11 cases, incl. the separator never reaching
>    the fraction) and `thousandsSeparatorStorage.test.ts` (6 cases).
>
>
>    **MEASURED 2026-10-13 (rounds 39, 45) — the item above is half the picture, and the
>    half it omits is the one an operator actually touches.**
>    (`docs/records/audits/receipt-grouping-two-settings.md`)
>
>    There are TWO grouping settings and they have never been connected:
>
>      `currency.thousands_separator` — typed setting, read by the bridge (:429) and turned
>        into `ReceiptConfig.grouping`, but written by **no UI screen at all**.
>      `resto_rcpt_thousands_sep` — the TOGGLE the receipt settings screen offers (:1139),
>        saved, mirrored to localStorage, and driving the PREVIEW. Read by **no Rust**.
>
>    So the operator's experience is the MIRROR IMAGE of the wording above: they flip the
>    toggle that exists, the preview changes, and the paper does not. And the wording above
>    ("an operator who sets comma on an IDR store") describes a screen that does not exist.
>
>    Two things that narrowed this, both measured:
>
>      `receiptLogic.formatPrice` — the formatter the receipt SETTINGS screen uses — takes
>        `showThousandsSeparator` and honours it. Its doc claimed a blanket "cannot silently
>        diverge" while its body capped the fraction; corrected in round 45 to the measured
>        table, now pinned by `ReceiptPreviewPrinterKnobs.test.ts`. Of the three knobs,
>        `grouping` and `decimal_separator` ARE on `ReceiptConfig`; only fraction digits are
>        preview-only.
>      IDR cannot hit the coupling, because that screen pins the separator to `comma`
>        for IDR. Non-IDR with an explicit separator CAN diverge — but nothing writes it.
>
>    Wiring the toggle means deciding which of the two keys is the real one, and that
>    changes what prints — still an owner decision, now a *bounded* one.
>
> **Why the header went stale, again.** It has now been corrected five times (rounds 74, 75,
> twice in `planStatusAccuracy.test.ts`, and here) and every correction names the round that
> made it stale, because the mechanism is always the same: a pin lands, the summary is not
> re-read. The earlier wording was written when the pins did not exist and was never
> revisited. A summary that denies the debt its own guards record is worse than no summary —
> it is the first thing a reader sees and it sends them away from the work.
>
> **Header corrected again 2026-10-10 (round 115), and the reason it needed correcting is the
> point.** It read *"Remaining: D6, and the F19/F23/F24 owner calls."* **D6 is now closed** —
> its last open row (the printer had no thousands grouping, so IDR printed `Rp15000` beside a
> `Rp 15.000` preview) was fixed in `ac8d82fd0`; the other five rows had already been closed by
> copy fixes in `4a15a51bb` or by construction. **D5 was also already resolved** when the header
> named it: both remaining toggles had been wired by `542e8db92` and `ea8f8a007`, and the
> "two remain open" text was stale prose, not open work. F40 — the only finding marked OPEN in
> this file — was fixed by `267e23e9e` in a later round whose heading the earlier one did not
> supersede.
>
> In round 115, **F19** (5 inert payment controls pruned) and **F23/F24** (credit facility & ceiling
> enforcement wired end-to-end across backend transaction checks and PaymentModal UI) were fully
> resolved and verified.
>
> What is actually left, verified this round:
>
> 1. **D6 residual (unasserted, not broken)** — the printer now groups, but the preview formats
>    through `Intl`/locale and ignores the setting, so an operator who explicitly sets `comma`
>    on an IDR store gets paper and preview diverging **by their own choice**. Arguably correct;
>    nothing pins it either way.
>
>    **⚠️ UPDATE 2026-10-12 (round 21 of the current objective) — it IS pinned, in the
>    deadSettingsKey.test.ts pattern.** `ui/src/__tests__/ReceiptPreviewGroupingParity.test.ts`
>    records the divergence as a declared entry (`LOCALE_GROUPED_WITHOUT_SETTING`) with its
>    own `wouldNeed` clause, exactly as `DECLARED_DEAD` does for keys. The suite stays GREEN
>    (a gate against a red page gets muted — check-api-surface.py sat unwired seven weeks),
>    but the debt is now stated in code AND self-retiring:
>      - **fixing it fails** until the entry is deleted — verified by injecting a grouping
>        flag into `formatMoney` and watching the case go red, then restoring byte-identical;
>      - a **second** locale-grouped formatter acquiring the same divergence fails immediately;
>      - the file also asserts the PRINTER still honours the key, so it cannot outlive its own
>        premise — if the backend stops reading it, that case fails and says to reconsider.
>
>    What the sweep established, which the earlier note did not:
>      - readonly readers of `CURRENCY_THOUSANDS_SEPARATOR`: exactly two, both backend
>        (`apps/mobile-tauri/src/commands/hardware.rs:373`,
>        `crates/kasirmu-bridge/src/hardware.rs:429`). Zero UI readers.
>      - writers: only `crates/kasirmu-core/src/settings.rs:664` and Rust tests. **No UI
>        writer exists**, which is why the fix is not a localStorage read: the value lives
>        in the store DB behind IPC, while `formatMoney` is synchronous and called from
>        149 non-test sites in 40 files.
>    So the fix is a real design decision (async setting → synchronous formatter), not a
>    one-line change, and it is left to the owner. The guard exists so the decision cannot
>    be defaulted into.
>
>    **✅ CLOSED 2026-10-14 (docs-auditor) — the owner took BOTH decisions, and the two
>    paragraphs above went stale the day they landed.** Everything from "What is now left,
>    verified this round" down to this line is kept as the dated reasoning that produced the
>    fix; the outcome is these three commits:
>
>      **`e84ccdc62`** put `thousandsSeparator` on `StoreSettingsDto`, so the setting the
>      screen offered can actually be read by the front end.
>      **`e0ffa8213`** resolved it through the bridge `decimalSeparator` already used —
>      `utils/storage.ts` gained `getThousandsSep` / `setThousandsSep` / `thousandsSepFor`,
>      and `SettingsContext` writes through on **both** store-load paths
>      (`SettingsContext.tsx:392` and `:509`; the second path added by `443349a60`).
>      **`formatMoney`** takes a `thousandsSep` argument and groups the integer part itself
>      with `useGrouping: false` (`ui/src/types/domain.ts:525`, `:568`), so `Intl` cannot
>      also group — which is the "async setting → synchronous formatter" problem this block
>      named, solved by the bridge rather than by making the formatter async.
>
>    **The three specific claims that are now measurable and FALSE:** (a) *"No UI writer
>    exists"* — the writer is `utils/storage.ts:77` `setThousandsSep`, called from two places;
>    (b) *"the preview formats through Intl/locale and ignores the setting"* — it honours it,
>    which is why `ReceiptPreviewGroupingParity.test.ts` **EMPTIED its own ledger** and now
>    asserts the emptiness rather than a count; (c) the *"arguably correct; nothing pins it
>    either way"* reading was superseded when the pin landed, which this same block records
>    at the ⚠️ UPDATE above. **Only the 149-site figure still holds** (re-measured: 149).
>
>    **D6 residual is therefore closed, and the lesson is the file's own recurring one** — it
>    opens its header by noting the summary has been corrected five times for exactly this,
>    "a pin lands, the summary is not re-read". This is the sixth. The guard did not catch it
>    because `planStatusAccuracy.test.ts` pins **eight specific phrases** that went stale
>    before — P6's screens, P1's keys, `sound_chime`, the F1 evidence row — and the D6
>    residual was never one of them. The guard's own header says why: *"It does not attempt
>    to re-derive progress in general — that is not mechanical. It checks the specific
>    assertions that HAVE been wrong."* So the cost of each stale claim is a new pin, and
>    this one is now unpinned: **the next reader should re-measure this header rather than
>    trust it**, exactly as the guard's authors concluded about the header as a whole.
>
> **Header corrected 2026-10-09 (round 75):** it read *"P6 2 of 3 screens"* and *"P1's last
> two keys (owner decision: they have no consumer at all)"*. **Both went stale in the same
> way — the work landed and the summary was not re-read.** P6's third screen was unblocked
> and swept in round 74; P1's two "no consumer" keys were resolved by BUILDING the
> consumers in rounds 57-58, and `deadSettingsKey.test.ts` now holds an empty
> `DECLARED_DEAD` list. A header that summarises progress is the easiest thing in a plan to
> leave behind, which is why each correction here names the round that made it stale.
>
> **Header corrected AGAIN 2026-10-12 (round 50) — P1 is clean again.** In commit
> `9377011c6`, the owner decision was made and `restaurant.dispatch_on_tab_save` was
> implemented in `PosScreen.tsx`: uncommitted cart lines are tracked via `dispatchedQty`,
> delta items are fired to the kitchen on tab save/hold, and subsequent updates fire
> only new rounds. `deadSettingsKey.test.ts` caught that the key now has an active
> reader, so its `DECLARED_DEAD` entry was deleted. `DECLARED_DEAD` is empty again and
> P1 is 100% clean.

>
> **D1/D2 history:** the provisioning seed was WITHDRAWN after F14 (provisioning
> writes the global DB, the POS reads the store DB, so a restaurant default for
> `receipt.show_table_number` is not expressible as a provisioning fact). **Option C
> was then chosen and implemented:** the table-number toggle was removed from the
> sidebar screen and table capture is unconditional on restaurant POS.
> Owner surface: `ui/src/features/restaurant/**`, the restaurant settings screens
> reached from `RestaurantSidebar`, and the shared `WorkspaceRestaurantPosSettings`
> card both shells mount. Shells in scope: `apps/desktop-tauri` and `apps/mobile-tauri`.
>
> **Method.** Every finding below is a code read at HEAD, not an inference. Where a
> claim is *measured* it names the file and line that proves it; where it is
> *suspected* it is labelled OPEN. Two commands back the whole document and are the
> acceptance for the analysis phase:
>
> ```bash
> python scripts/verify-ipc-parity.py                       # exit 0 at time of writing
> cd ui && npm run typecheck && npm run test -- Restaurant  # baseline to be captured in P0
> ```
>
> **Why this file exists.** The restaurant POS is the one workspace whose settings
> are edited from **three** places that do not share a source of truth — the
> sidebar's full-screen Settings screen, the sidebar's Receipts/Payments screens,
> and the F10 `WorkspaceSettingsModal` card. The audit found controls that persist
> a key nothing reads, controls whose effect is overridden by a hardcoded workspace
> check, and a failed settings read that renders plausible defaults as if they were
> saved values. That last one can lose a merchant's configuration on the next Save.

---


---

**Index — this file was split into 4 parts on 2026-12-07**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./done-todo-restaurant-pos-reliability-part-1.md) | 241–2203 | 42 |
| [part-2](./done-todo-restaurant-pos-reliability-part-2.md) | 2204–3250 | 17 |
| [part-3](./done-todo-restaurant-pos-reliability-part-3.md) | 3251–4948 | 48 |
| [part-4](./done-todo-restaurant-pos-reliability-part-4.md) | 4949–5957 | 20 |

Preamble (original lines 1–240) is kept in this index above.
