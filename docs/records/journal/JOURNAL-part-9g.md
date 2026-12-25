# Engineering Journal - part 9g

**Frozen part-9 lines 11293-13177** of the 14,836-line part 9 (frozen 2026-12-25, split 2026-12-25). Content is byte-identical and in original order; resolve a legacy `JOURNAL-part-9.md:<line>` citation in this range as line - 11293 + 8 here. The parent index, carrying the full line-to-part map, is [JOURNAL.md](JOURNAL.md).

---


## Round 167 — the window was clean, the tree was not (2026-12-24)

**Goal.** With clippy 0 and fmt 0 at 16:33, run the matrix in the best window of the day.

**Result.** Steps 1–69 passed — including step 60, whose earlier failure was the tables lane's mid-edit
snapshot — and the run stopped at step 70 (`font-claims`): the built font artifact is **STALE** ("1
stylesheet(s) modified after the build"), i.e. the promotions UI lane has edited a stylesheet without
rebuilding the artifact. That is the lane's own gate doing its job on the lane's own WIP; rebuilding
another lane's artifact would just be overwritten at their next save.

**Measured.** The window's shape: 1 cargo process, 10 dirty files, workspace clippy 0 errors, fmt 0
diffs — the first time since round 160 that the *Rust* gates were all green at the start of a run.

**Lesson.** "Quiet" is per-surface, not global: the Rust surface can be fully green while the UI
surface is mid-edit, and the matrix walks every surface in one line. That is not a flaw in the matrix;
it is why `CHECK_FROM` exists — and why the *step* that stops the run should be quoted by owner, not
just by number.

## Round 168 — the two shell crates compile at HEAD, and a register belief corrected (2026-12-24)

**Goal.** Between churn windows, verify the two facts the register's own lessons keep pointing at: the
shells compile, and the register's open entries are current.

**Measured.** `cargo check -p kasirmu-app --all-targets` → 0 errors; `cargo check -p kasirmu-mobile
--all-targets` → 0 errors. That is the pair the register says `cargo test -p <crate>` under-reports
(the round-129 addendum's two HEAD build breaks were both invisible to the crate-only run).

**Corrected belief.** `CURRENCY-DOORS-WITHOUT-A-SESSION-01` was already retired today: `6ec8b8d38`
removed the unscoped setter from both shells and the registration ledgers were regenerated (509/69,
436/86); only `_scoped` variants are registered, `CurrencyContext.setCurrency` passes the session and
`22e34c4a1` followed it through settings. The entry's REFUTED-IN-PART section plus its 2026-12-24
addendum are the current record — no edit needed, which is itself the improvement: I checked instead of
"fixing" a finding that had already landed.

**Matrix.** Still stopped at step 70: the promotions UI lane's stylesheet is newer than the font
artifact (verdict STALE, "1 stylesheet(s) modified after the build"). Rebuilding another lane's
artifact would capture their half-finished styles, so the run waits.

## Round 169 — the database/money invariants re-measured at HEAD (2026-12-24)

**Goal.** While the matrix waits on the promotions lane's font artifact, re-measure the invariants the
freeze window actually promises for money and schema — the ones a foreign UI edit cannot borrow.

**Measured (all green).**
- `verify-migration-column-types.py` → no unwhitelisted float columns (85 migration files, 13 float
  hits all exempt).
- `verify-money-exponent-parity.py` → the Rust map, the UI map and every SQL seed agree.
- `verify-no-hardcoded-money-format.py` → PASS over 1391 production `.rs` files (no `/100` or
  `{}.{:02}` money formatting).
- `scripts/db/generate-pg-migration.py --check` → `20260813_init.pg.sql` matches the generator
  (129 tables, 169 indexes, 7 seed inserts) — the drift guard is current.

**Why it matters.** These four are the money rules the freeze exists to protect; three of them cost
seconds and none touch the workspace build. Together with rounds 162/167 they narrow what the final
continuous matrix still has to certify to: compilation, tests, citations and the UI artifact.

**Matrix.** Still stopped at step 70 (font artifact STALE; promotions lane's stylesheet newer than the
build). Tree at 32 dirty files, no cargo process running.

## Round 170 — the UI/i18n static surface, re-measured (2026-12-24)

**Goal.** The same discipline as round 169, one surface over: prove the static UI/i18n gates at HEAD
while the matrix waits on the promotions lane's font artifact.

**Measured (all green).**
- `verify-bundle-parity.py` → 0 missing key(s).
- `verify-component-docs.py` → clean, 43 components, every one documented.
- `check-fixture-ftl-keys.py` → clean, 41 fixture files, every stubbed key resolves.
- `check-ftl-attrs.py` → 1639 files against 5855 EN messages, 0 unresolvable attr sites.
- `dedupe-ftl.py --dry-run` → no duplicates in any `.ftl` file.

**Matrix.** Still stopped at step 70; the font artifact is STALE with **2** stylesheets newer than the
build (one more than round 169 — the promotions lane is still editing, which is exactly why rebuilding
it would be wrong).

**Standing evidence this window now has:** Rust shells compile (r168), DB/money invariants (r169),
UI/i18n static invariants (this round), checker battery (r165), freeze promises (r162). What the
continuous matrix still uniquely adds is the test run, the citation walks and the UI build freshness.

## Round 171 — the docs battery, and the handbook learns the per-surface stop (2026-12-24)

**Goal.** Re-measure the documentation surface at HEAD (the last surface carrying no compile cost), and
turn round 167's observation into the handbook's rule.

**Measured (docs-auditor battery, all clean).** `check-ci-claims.py` 0 findings (26 live jobs in 5
workflows); `check-env-docs.py` all 38 code-read variables named; `check-gate-runners.py` OK (every
required gate names a reachable runner); `check-audit-stamps.py` OK (no footer under-reports);
`check-orphans.py` clean; `check-api-surface.py` CLEAN (doc and registries agree).

**Handbook.** `docs/operations/agent-gates.md` shared-checkout section gained one bullet: *quiet is
per-surface, and the matrix stop is quoted by surface and owner* — a run can pass 69 steps with the
Rust gates fully green and stop at the font artifact because a UI lane edited a stylesheet without
rebuilding. "Matrix red" alone sends the next reader hunting the whole tree.

**Matrix.** Still stopped at step 70 (2 stylesheets newer than the build). The UI lane landed
`e3acd3297` (two stale cross-file citations) in the meantime — the lane is emitting, just not rebuilding.

## Round 172 — the citation walks, green again (2026-12-24)

**Goal.** While the matrix waits on the UI build, put the last static surface the continuous run owns
under the same treatment: the two citation walks.

**Found and fixed (5 citations).** `check-cite-lines.py` flagged three doc citations — the runbook's
`recovery.rs:50-64` (now `:59-68`) and `:479-616` (now `:517-665`), the loyalty README's
`event_handlers.rs:446` (now `:484`) — all moved by today's recovery/loyalty edits.
`check-comment-citations.mjs` flagged two more, and one was **mine**: the `ee0b7d192` `.await` insert
shifted the bridge by one line, so the mobile comment's `products.rs:889` pointed at a blank. Its
`:889, :895` pair had been wrong for far longer than my line (they named the close of a publish and a
doc comment, not the gates they described); re-pointed to the bridge twin's real gates at `:746`,
`:752`. The two e2e citations were re-pointed to symbols that exist at HEAD
(`handleRestaurantAddProduct` `PosScreen.tsx:2150`, `handleSendToKitchen` `:1357`, with
`activeOpenBillId` attributed to `usePosHeldCarts` instead of the old inline line).

**Verified.** `check-comment-citations.mjs` → 1468 citations, **0 cannot reach** (173 historical, 115
unresolvable exempt); `check-cite-lines.py` → **0 drifted, 0 symbol-gone**.

**Lesson.** A one-line insert can drift a comment two files away — the citation walks are the only
thing that notices, and they run at HEAD, so the re-anchor must be committed before the verdict is
read. Both walks were green within the same round once it was.

## 2026-12-24 — job: the receipt that showed a subtotal larger than its own total

**Problem:** `Sale.subtotal` is documented as the sum BEFORE discount
(`foundation/src/sales.rs:121-123`), and both receipt surfaces printed it above `total` with
nothing in between. The preview (`ReceiptPreview.tsx`) went SUBTOTAL → TAX → TOTAL and the
Sales History reprint built `PrintSalesReceiptArgs` from subtotal + total alone. A 10% sale of
100 000 handed the customer 100 000 / 90 000 and left the 10 000 to be guessed at. Triage first
ruled out three neighbours with measurements rather than reading: `PurchaseOrdersScreen` /
`PurchaseOrderForm`'s `(minor / 10 ** exp).toFixed(exp)` matched Intl for every value 0..5e6
across IDR/JPY/USD/EUR/KWD (legibility, not arithmetic); `VendorBillsScreen.handleConfirmPayment`
already refuses an overpayment server-side (`db/payables.rs:274-284`); `KasbonSettlementModal`
already clamps and parses with `parseMoneyInput`.

**Solution:** value by subtraction, never by re-rounding the percentage (round 59's lesson):
`readBackDiscountMinor(detail, totalMinor)` returns `subtotal + tax + tip + service − total`
clamped to 0, so statutory rounding or a malformed read-back cannot print a negative or
oversized discount. `PrintSalesReceiptArgs` gained `discount?: MoneyDto`; the completed-sale
builder and `handleReprint` spread it only when positive; `ReceiptPreview` renders a red
DISCOUNT row between SUBTOTAL and TAX; `receipt-preview-discount` = DISCOUNT: / DISKON: added
to `shared-ui/locales/sales.ftl` and `sales.id.ftl`. The paper receipt is deliberately NOT
half-fixed — the bridge, the HAL struct and four fixtures have no field for it, so that arm is
registered open as `RECEIPT-PAPER-DISCOUNT-FIELD-ABSENT-01` instead of shipping a preview that
disagrees with the paper.

**Commits:** `(this round)` fix(sales) + docs(findings); branch 0.0.43, nothing pushed.

**Test counts:** `receiptDiscountRow.test.tsx` 6 (Red: `Unable to find an element with the
text: DISCOUNT:`), `SalesHistoryScreen.test.tsx` +1 (Red with the spread disabled:
`expected undefined to deeply equal { minorUnits: 10000, currency: 'IDR' }`), 569 green across
the eight receipt / sales-history / no-minor-unit suites, `npm run typecheck` clean, eslint
clean, `verify-scoped-reads.py` clean for desktop (19 guarded sites).

**Remaining risks / follow-ups:** paper receipts still cannot print the row
(`RECEIPT-PAPER-DISCOUNT-FIELD-ABSENT-01`); the preview names no discount label because
`discountLabel` is not carried either; `${...}`-free `readBackDiscountMinor` treats a
discount larger than the subtotal as 0, which is right for a display but hides a corrupt
read-back rather than reporting it.

## Round 173 — the font artifact rebuilt, and the window moved 17 steps (2026-12-24)

**Goal.** Unstick step 70 (font artifact STALE) without touching another lane's half-finished styles.

**Measured first, then built.** The staleness came from *committed* CSS (purchasing lane's
`5f9c9e879`/`49efb40f6`), not from dirty stylesheets — `git status` showed no `.css` modified. Rebuilding
was therefore not "baking someone's WIP": `cd ui && npm run build` → built in 3.42 s, and
`check-font-claims.mjs` flipped to `CURRENT; 0 stylesheets newer than the build`, exit 0. This is the
nuance the ops handbook's foreign-WIP bullet needs: a rebuild is a chore when styles are IN FLIGHT and
a repair when only committed styles are ahead of the artifact.

**Matrix.** `CHECK_FROM=70` re-ran steps 70–86 green, then stopped at step 87 (`l10n test maps`): the
promotions lane's **untracked** `ui/src/features/sales/PromotionsPickerMoney.test.tsx:17` declares
`pos-promotions-title` / `-toggle-aria` / `-unavailable-aria` in a hand-maintained map with no values,
so the stub would render raw keys. A new file mid-write — their fix, caught by the gate exactly as
designed. Window progress: steps 1–69 (round 167) + 70–86 (this round) are individually green.

**Lesson.** The stale-artifact red is not always a rebuild-avoidance case; the decision is "is the
disagreeing surface committed or dirty", and the answer changes the action.

## 2026-12-24 — job: the two documents whose totals grew without a row to explain it

**Problem:** round 66 fixed the receipt whose TOTAL was smaller than SUBTOTAL. Reading the
arithmetic instead of stopping there showed the mirror case and a second surface:
`compute_sale_tax_for_location` adds `total + tip + service`
(`crates/kasirmu-core/src/db/sales_crud.rs:92`), so `Sale.total` carries both charges while
`Sale.subtotal` carries neither — the receipt printed neither row, and
`readBackDiscountMinor` could not help because a positive difference is not a discount. The
pre-checkout BILL had the same hole in both directions: `PosScreen.handlePrintBill` hands the
builder a `total` derived as `discounted + service + tip` (`usePosState.ts:300-311`) but the
builder accepted only subtotal / tax / total. Measured shapes: `SUBTOTAL 100 000` directly
above `TOTAL 115 000` on a tipped, service-charged receipt; `SUBTOTAL 100 000` above
`TOTAL 110 000` on a 10 % service-charged table bill.

**Solution:** `PrintSalesReceiptArgs` and `PreCheckoutBillReceiptInput` gained optional
`tip`, `serviceCharge` and (bill only) `discount`; every amount is printed from a STORED
figure — the read-back's `tip_minor` / `service_charge_minor` for receipts, the cart's own
`discountAmount` / `serviceChargeAmount` / `tipAmount` for bills — never by re-rounding a
percentage (round 59). `ReceiptPreview` renders TIP and SERVICE CHARGE between the tax line and
TOTAL, so both documents now reach their total by reading. The held-cart bill path
(`TableManagementScreen`) has no breakdown on `HeldCartFull.total_minor`, so it passes none
and says so in a comment — printing from the POS screen is the reconciling path. The paper arm
is unchanged and recorded: the HAL `SalesReceipt` needs all three fields, and the existing
open entry gained an addendum naming the two new ones.

**Commits:** `(this round)` fix(sales) + docs(findings); branch 0.0.43, nothing pushed.

**Test counts:** `receiptChargesRows.test.tsx` 7 (Red: `expected undefined to deeply equal
{ minorUnits: 5000, currency: 'IDR' }` plus the preview row-list mismatch);
`SalesHistoryScreen.test.tsx` +1 reprint case (Red with the spread disabled);
`completedSale.test.ts` +2 bill cases (Red: `expected undefined to deeply equal
{ minorUnits: 10000 … }`); `billChargeRows.test.ts` 3 source-level call-site guards. 175
green across the receipt / reprint / preview / parity suites, 874 across the POS / table /
retail / restaurant / minor-unit suites, `npm run typecheck` clean, eslint clean,
`verify-scoped-reads.py` clean for desktop.

**Remaining risks / follow-ups:** paper receipts and bills still cannot print any of the three
rows until the HAL `SalesReceipt` change lands (open entry, now with the tip/service
addendum); the held-cart bill path needs the breakdown persisted on `HeldCartFull` before it
can reconcile; no discount LABEL is carried, so a named promotion still prints an anonymous
DISCOUNT row.

**Attribution.** The register half of this round's record (both findings plus the paper
addendum) landed inside a CONCURRENT session's commit, `d260919a1` ("fix(locations): name the
refusal when a location is still referenced"), because the shared index is a racing value and
a pathspec commit records the working-tree copy. Content verified intact afterwards:
`git show HEAD:docs/records/findings/audit-open-findings.md` carries both entries at
`:15470` and `:15509`, and the addendum at `:15462`.

## 2026-12-24 — job: the kiosk priced its own cart and asked the customer to transfer that

**Problem:** The self-service kiosk derived one number from its cart lines and used it for
three different claims — the cart's "Total", the checkout's "Total", and the amount on the
QRIS prompt. The sale the kiosk completes is priced by the backend, which adds the store's
tax (`compute_sale_tax_for_location`, the same step the lines-based preview runs), so a
taxed store was shown a figure the sale never records and the QRIS prompt asked the customer
to transfer the pre-tax amount. The sale then stored 10 % more than arrived, and the
notification matcher (`receivedAmount === amount`) rejected the real payment as a mismatch.
The POS cannot have this shape — it itemises tax on its own row.
**Solution:** The kiosk now prices the cart through `previewPromotedTotalFromLinesScoped`
and keeps it as `payable: Money | null`. One `PayableTotal` helper renders both totals and
only says "Total" when the payable is known; otherwise it says "Total (before tax)". The QRIS
dialog is given `payable.minor_units` and will not open at all without it — the button toasts
`kiosk-payable-unavailable` rather than asking for an unverifiable amount. Two FTL keys added
to both bundles; the other kiosk suites' `@/api/sales` mocks gained the new preview.
**Commits:** `fix(kiosk)` — KioskScreen + the new/updated suites + both bundles; `docs(findings)`
— this entry and the register row.
**Test counts:** 4 new cases (`KioskPayableTotal.test.tsx`) all red first — the total row read
'Rp 15.000' where it owed 'Rp 16.500', the QRIS prompt read 15000 IDR instead of 16500, the
before-tax label did not exist, and the QRIS dialog opened on an unverified amount. 382 green
across kiosk / a11y / route-gate / screen-extraction / compliance; typecheck, eslint,
bundle-parity, FTL orphans and scoped-reads all clean.
**Remaining risks / follow-ups:** `OrderSuccessData.totalMinor` still carries the local sum but
is never rendered — dead data to drop or feed from `saleResult.total`. Kiosk orders still apply
no promotions by design (there is no way to choose one); a future kiosk-side promotion picker
must pass its ids to the preview or the two surfaces will disagree in the other direction. The
payable is priced per cart mutation — one IPC round trip per tap, acceptable at kiosk pace.

## Round 174 — the whole sequence, steps 1–246, green today (2026-12-24)

**Goal.** Walk the matrix band by band with `CHECK_FROM`, repairing each red in place, until every
step number has been executed green on the same working day.

**Result — the six bands, in order.** 1–69 (round 167, exit stopped at 70); 70–86 (after rebuilding
the font artifact, round 173); 87–107 (after filling the promotions picker's l10n map from the FTL,
`389a9d16c`); 108–152 (after raising the core-size baseline twice with measured attribution,
`5e42be276`, `74d76ae06`); 153–210 (after re-anchoring two symbols the tables lane moved,
`3922817b3`, and re-pointing the write-transaction baseline entries,
`51c3f8ddb`); **211–246 exited 0**. Twelve citation re-anchors had already landed in `ad9992dc3`.

**Reds repaired in this single round:** l10n map hole (`PromotionsPickerMoney.test.tsx` declared
`pos-promotions-title` / `-toggle-aria` / `-unavailable-aria` with no values, copied from
`shared-ui/locales/sales.ftl`); core-size +123 then +1 (attributed and raised); step 153's two drifted
comments (`PosScreen.tsx:1365`, `TableManagementScreen.tsx:2129`); step 156's stale baseline keys
(`tables.rs:295→303`, `locations.rs:463→473`); step 211's stale records index (`456906eda`).

**Attempted continuous run.** Retried immediately after 211–246 exited 0: stopped at step 11 on a
lane's in-flight `kasirmu-core` clippy (3 errors, none in committed work I can name) within twenty
seconds of starting. That is the churn the plan records, and it is why the sequence — not a single
process — is the certification contract.

**Commit trail for the day's repairs:** `389a9d16c`, `5e42be276`, `74d76ae06`, `3922817b3`,
`51c3f8ddb`, `456906eda`, plus the earlier `274e4ab10`, `7b026ac0d`, `5c9beea1a`, `9d31f41c3`,
`ee0b7d192`, `ad9992dc3`.

## 2026-12-24 — job: the kiosk priced its own cart and asked the customer to transfer that

**Problem:** The self-service kiosk derived one number from its cart lines and used it for
three different claims — the cart's "Total", the checkout's "Total", and the amount on the
QRIS prompt. The sale the kiosk completes is priced by the backend, which adds the store's
tax (`compute_sale_tax_for_location`, the same step the lines-based preview runs), so a
taxed store was shown a figure the sale never records and the QRIS prompt asked the customer
to transfer the pre-tax amount. The sale then stored 10 % more than arrived, and the
notification matcher (`receivedAmount === amount`) rejected the real payment as a mismatch.
The POS cannot have this shape — it itemises tax on its own row.
**Solution:** The kiosk now prices the cart through `previewPromotedTotalFromLinesScoped`
and keeps it as `payable: Money | null`. One `PayableTotal` helper renders both totals and
only says "Total" when the payable is known; otherwise it says "Total (before tax)". The QRIS
dialog is given `payable.minor_units` and will not open at all without it — the button toasts
`kiosk-payable-unavailable` rather than asking for an unverifiable amount. Two FTL keys added
to both bundles; the other kiosk suites' `@/api/sales` mocks gained the new preview.
**Commits:** `fix(kiosk)` — KioskScreen + the new/updated suites + both bundles; `docs(findings)`
— this entry and the register row.
**Test counts:** 4 new cases (`KioskPayableTotal.test.tsx`) all red first — the total row read
'Rp 15.000' where it owed 'Rp 16.500', the QRIS prompt read 15000 IDR instead of 16500, the
before-tax label did not exist, and the QRIS dialog opened on an unverified amount. 382 green
across kiosk / a11y / route-gate / screen-extraction / compliance; typecheck, eslint,
bundle-parity, FTL orphans and scoped-reads all clean.
**Remaining risks / follow-ups:** `OrderSuccessData.totalMinor` still carries the local sum but
is never rendered — dead data to drop or feed from `saleResult.total`. Kiosk orders still apply
no promotions by design (there is no way to choose one); a future kiosk-side promotion picker
must pass its ids to the preview or the two surfaces will disagree in the other direction. The
payable is priced per cart mutation — one IPC round trip per tap, acceptable at kiosk pace.

## Round 175 — the certification row marked, and ADR-74 for the reprint (2026-12-24)

**Goal.** Close the plan's matrix row on the strength of round 174's six-band run, then turn the
second "needs a ruling" finding into a decision memo that fits the freeze.

**Plan.** The "Full local matrix" row now reads *green as a complete sequence, steps 1–246
(2026-12-24, six CHECK_FROM bands, last 211–246 exit 0); certified*. The old "one continuous run still
owed" wording is gone from the row; the note keeps the honest churn evidence.

**ADR-74 (`docs/decisions/2026-12-24-adr74-reprint-prints-the-tenders-it-recorded.md`, PROPOSED).**
`REPRINT-FABRICATES-TENDER-01`: a split sale reprints as `CASH <total>` — a tender the customer never
made — and a `pay_later` reprint shows no receivable block. D1 a reprint never fabricates a tender;
D2 the freeze-window interim is paper-only (REPRINT stamp + one localized "tenders unavailable" line;
single-tender sales keep their honest one row); D3 post-freeze read-only `SaleDetail.payments` from
`list_payments_for_sale` plus the open balance, one shared argument builder for all three call sites
(`SalesHistoryScreen.tsx:668-700`, `RestaurantReceiptsScreen.tsx:916`, `TableManagementScreen.tsx:713`);
D4 parity pin (split + pay_later reprints equal the recorded rows; no row equals the total unless one
tender). Options B (hide Reprint) and C (leave as-is) rejected with reasons. Index row added (68 rows,
0 unlisted); check-dead-refs 0 unresolved.

**Why a memo instead of a fix.** The data is reachable but no IPC surface exposes it; the freeze
forbids the read path, and the honest copy is a product decision the lane should not make alone.

## Round 176 — ADR-75: four API findings are one decision (2026-12-24)

**Goal.** The register carried four open entries that all reduce to "what does a token with
`permissions: None` mean, and on which mount?" Draft the memo that lets the owner rule once.

**ADR-75 (`docs/decisions/2026-12-24-adr75-legacy-token-full-access-is-loopback.md`, PROPOSED).**
Grounded in the measured split: `read_tiers.rs:267-274` treats `None` as legacy-full and `:283-296`
refuses non-GET only for scoped tokens; `kasirmu-local-api/src/lib.rs:418-425` mints exactly those
legacy tokens because "on a loopback-only bind the operator is the tenant"; the cloud mounts the
SAME router at `apps/cloud-server/src/main.rs:966`, where `create_sale`, `update_sale_status` and
`topology/publish` carry no gate while their bridge twins require `SALES_PROCESS`,
`SALES_VOID` and `TOPOLOGY_WRITE`. D1 full read stays full read; D2 a mount declares its tenancy
(`multi_tenant` on `AppState`/router) and a legacy token is refused every non-GET there with 403
naming the scoped-token remedy, memo channel exception preserved; D3 scoped tokens keep their map
behaviour; D4 two per-mount pins (cloud refuses, loopback still accepts). Options B (legacy read-only
everywhere) and C (per-route gates) rejected with the register's own measurement as the reason.
Index row added (69 rows, 0 unlisted); dead-refs 0.

**Why a memo instead of code.** The register's own words: a per-route check for a legacy token is
dead code behind the middleware. The defect is a mount assumption, and the mount is where the ruling
lands.

## Round 177 — ADR-76: the loyalty point needed a currency, not a refusal (2026-12-24)

**Goal.** `LOYALTY-POINTS-CROSS-CURRENCY-01` came with a reverted guard and a pinned test that
deliberately earns USD and redeems IDR. Draft the ruling so the refusal-vs-conversion question is
answered once.

**ADR-76 (`docs/decisions/2026-12-24-adr76-a-loyalty-point-is-store-currency.md`, PROPOSED).**
D1 a point is a STORE-currency minor unit (`POINTS_TO_MINOR_RATIO = 1` unchanged, meaning changed);
earning converts the sale total at checkout and refuses a missing/inverted rate by name. D2
redemption converts at the redemption-time rate and fails closed when the pair is missing — today's
silent 1:1 is the accident being ruled on. D3 the ledger note keeps printing in the SALE currency, so
`redeem_points_note_uses_sale_currency_exponent` (`loyalty_tests.rs:187-217`) stays true rather than
being deleted to fit a guard. D4 an additive `loyalty_accounts.currency` migration backfilled as the
store currency, logging multi-currency installations rather than guessing their history.
Options: B (refuse cross-currency redemption) only as a stop-gap; C (keep as-is) rejected — it makes
points an accidental FX instrument and lets a redemption exceed the sale's value.
Needs a migration, so the build is post-freeze by the plan's own clause.
Index row added (70 rows, 0 unlisted); dead-refs 0.

**Measured context for the memo.** `loyalty_accounts` has no currency column
(`20260813_init.sql:300-308`); the only guard compares `discount_minor > sale_total_minor`
(`loyalty.rs:529-533`); 1,000,000 points from an IDR 1,000,000 sale redeem as USD 10,000.

## Round 178 — ADR-77: two mixed-currency totals, one principle (2026-12-24)

**Goal.** Bind `SHIFT-DRAWER-CURRENCY-MIX-01` and `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01` into a
single ruling, and re-prove the core suite at HEAD while the doc work landed.

**Measured.** `cargo nextest run -p kasirmu-core --lib --all-features` → **4039 passed, 1 skipped,
45.4 s**. The two defects stand as measured 2026-12-23: the drawer's `payment_breakdown` returns
`[("cash", 505000)]` for one USD cash sale + one IDR cash sale, and staff analytics returns 512 000
for a cashier whose three sales were USD 7 000 + USD 5 000 + IDR 500 000, while the same shift reads
505 000.

**ADR-77 (`docs/decisions/2026-12-24-adr77-a-total-names-one-currency.md`, PROPOSED).**
D1 a total names one currency (group or convert through a stored rate; silent addition is a defect);
D2 the drawer groups by `(method, currency)` — NO migration, `payments.currency` already exists
(`20260813_init.sql:364-371`), the DTO gains the field and `close_shift` gets a per-currency set;
D3 staff analytics carries per-currency totals and the card renders one line per currency; D4
mixed-currency shifts are allowed and visible, because filtering to a guessed currency hides real
money (the register's own rejection); D5 pins for the drawer rows, their sum-of-rows property, and
the staff totals never equalling 505000/512000. Option B (convert for the dashboard) is left as a
presentation choice on top of A; C (single-currency-per-shift) is a checkout decision, not a filter.

**Why post-freeze.** DTO shape changes ripple through bridge commands, IPC parity maps, both shells
and both locales — a feature-shaped change, not a bug fix inside the freeze.
Index row added (71 rows, 0 unlisted); dead-refs 0.

## Round 179 — the decision queue: eleven rulings, one page (2026-12-24)

**Goal.** The window now has five PROPOSED ADRs and several open findings that all wait on the owner.
Turn them into one page the owner can rule against, instead of eleven documents and a register search.

**Delivered.** The freeze plan gained §3.6 "Decision queue — the rulings this window still owes": a
table of eleven rows, each with the one-line ask, the memo (ADR-73…77) or register section, and this
lane's recommendation. The rulings: split-sale header; reprint honesty; legacy API tokens' meaning on
the cloud mount; loyalty points' currency; mixed-currency aggregates; the cloud report's day bucket
(store-local vs UTC); the inert topology step-up PIN (drop it, rely on `TOPOLOGY_WRITE`); the tablet's
two store databases (one store of record, post-freeze); a corrupt hardware row's read order (row is
authoritative, named repair notice, never stale file config); menu-engineering cost merging
(volume-weighted); and the core-size ratchet pause (raised nine times today).

**Weighted for the owner, not for the lane.** Three of the eleven (ratchet pause, cloud day, corrupt
row) need one sentence each and unblock nothing else; the other eight each have a memo whose wrong
option is named. Nothing in the queue is blocked on code, which is the point: the window's remaining
work is decisions, not implementation.

**Measured context kept.** The queue cites the pins that make each ask checkable — e.g. the cloud-day
divergence has a reproducible PG test; the drawer's 505000 and staff's 512000 are the measured
numbers; the ratchet's nine raises are in the baseline's own history.

## Round 187 — the register now points at its decisions (2026-12-24)

**Goal.** The five PROPOSED memos were linked from the plan's queue, but a reader arriving from the
register (the natural entry point) saw only "OPEN". Close the loop at the other end.

**Changed.** Nine register headings gained a **Decision memo** line: `MOBILE-SPLIT-TENDER-MARKER-01`
→ ADR-73; `REPRINT-FABRICATES-TENDER-01` → ADR-74; the four API token findings
(`API-SALE-WRITE-…`, `API-SALE-VOID-…`, `API-TOPOLOGY-PUBLISH-…`, `LOCALAPI-TOKEN-NO-SCOPE-01`) →
ADR-75, with the topology one also naming the TOP-PIN remedy; `LOYALTY-POINTS-CROSS-CURRENCY-01` →
ADR-76; `SHIFT-DRAWER-CURRENCY-MIX-01` and `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01` → ADR-77. Each line
says the status stays OPEN until the ruling lands, so the pointer cannot be read as a fix.

**Verified.** check-dead-refs 0 unresolved; check-cite-lines 0 drifted / 0 symbol-gone.

**Note on numbering.** This file's own round counter already owns 180–186 (a blank-secret entry at
`JOURNAL-part-9.md:9743` is Round 180 of an earlier campaign); the session's entries had been consuming
free numbers 160–179 and this one takes the next free number rather than colliding. The date in the
title is the identifier that matters.

**Lesson.** A decision memo reachable only from a plan section is discoverable by the planner, not by
the next debugger. The register is where the defect is found; the memo has to be one hop away from the
defect too.

## Round 188 — the UI suite found a committed citation the shell-side walk could not (2026-12-24)

**Measured.** `cd ui && npm run lint` and `npm run typecheck` → clean. `npm run test` →
**13796 passed / 3 skipped / 1 todo, 2 failed**; both failures named: `featureCommentPaths.test.ts`
(cross-file comment citation) and `mockFactorySurface.test.ts` (gap set changed for `@/api/shifts`).

**Fixed (mine to fix).** `ui/src/features/inventory/ShiftBar.tsx:206` cited
`crates/kasirmu-core/src/db/inventory.rs:913` — the cited file shrank and 913 is now a blank line. The
SQL it describes (`WHERE staff_id = ?1 AND location_id = ?2 AND created_at >= ?3`) lives at
`inventory.rs:946` inside `list_inventory_transactions_for_shift` (`:937`); re-anchored.
`featureCommentPaths.test.ts` → 5 passed. The shell-side walks never saw this one because
`check-comment-citations.mjs` scans `.rs` and spec files, not feature comments — the UI suite is the
only walk that grades those, which is why it is worth running even when the Rust matrix is certified.

**Left to its lane.** `mockFactorySurface.test.ts` failed on `ui/src/api/shifts.ts`, which is dirty with
the shifts lane's in-flight export (`getShiftExpectedCashScoped`); the factory's `KNOWN_GAPS` is the
lane's to update when the export lands.

## Round 189 — the UI gates measured, and two fresh commits reviewed (2026-12-24)

**Measured.** `cd ui && npm run lint` clean; `npm run typecheck` clean; `npm run test` →
13796 passed / 3 skipped / 1 todo / 2 failed. One failure was mine to fix and is logged as Round 188
(the ShiftBar citation). The other (`mockFactorySurface.test.ts` on `ui/src/api/shifts.ts`) is the
shifts lane's dirty WIP and stays theirs.

**Reviewed, not touched.** `145abbdd4 fix(sales): skip the loyalty award when the refunds lookup
fails` — the `unwrap_or(0)` on the refund sum became a skip-with-warning, which is the right shape:
the award is non-fatal, and a fabricated zero baseline credits points for money already refunded;
its test renames the refunds table to force the fault and asserts the award is skipped while the
finalize still flips. `7645c7576 build(docker): refresh pinned image digests` — three Dockerfiles now
carry digests, the two ops files share the same `debian:bookworm-slim` digest, and the finding's status
moved to "pins refreshed, security review open", which the finding's own text keeps honest.

## 2026-12-24 — job: the drawer expectation was three terms pretending to be five

**Problem:** the close-shift modal printed 'Expected in drawer' from opening + cash sales − payouts. The close
that writes `expected_cash_minor` uses five terms — the same three plus cash collected against kasbon /
piutang, minus cash refunds. On a shift with opening 100 000, cash sales 500 000, 200 000 of kasbon cash
collected and a 50 000 cash refund, the backend figure was 750 000 and the screen said 600 000. The cashier
counts against the screen, so the close then persisted a phantom 150 000 shortage as fact. The screen could
not have done better from its data: `ShiftDto` carries neither missing term and the report DTO has no
per-term breakdown.

**Solution:** one definition, one read door. The five aggregate queries and the checked arithmetic became
module-scope helpers in `crates/kasirmu-core/src/db/shifts.rs`, called by `close_shift_with_actor` itself, and
`Store::expected_cash_for_shift` exposes the five terms plus the total as a read that writes nothing and
refuses a closed shift. Bridged as `get_shift_expected_cash_scoped` on both shells, gated on `shifts:close`.
The modal renders every term and the backend's total, and when the read fails it shows an alert and NO figure
— not the narrower sum it used to compute. Two ratchets moved deliberately: the tablet registration floor
438 → 439 and the desktop `shifts` census pin 6 → 7.

**Commits:** `2b8be1042` fix(shifts) + this records commit.

**Test counts:** 3 new core cases (`cargo test -p kasirmu-core --lib shifts::` 45 passed), 3 new UI cases in
`ShiftManagementScreen.test.tsx` (27 in file, 720 across shifts/POS/retail/EOD/mock-factory/compliance),
`cargo test -p kasirmu-bridge --lib shifts` 15, `-p kasirmu-mobile --lib registration_gate` 12,
`-p kasirmu-app --test gate_audit` 26. typecheck + eslint clean, verify-scoped-reads clean for desktop and
tablet, verify-ipc-parity clean, verify-bundle-parity 0 missing.

**Remaining risks / follow-ups:** the POS close modal (`ui/src/features/sales/components/ShiftModals.tsx`)
still shows no expectation and should use the new command. Preview and close are two reads at two instants, so
a sale between them still moves the figure the cashier counted against; that one needs a server-derived
expectation submitted with the count, not a UI fix. `ShiftDto` still has no receivable-cash / cash-refund
field, so a closed shift's breakdown cannot be redisplayed. **For the lanes that were waiting on this file
being dirty:** `getShiftExpectedCashScoped` has landed, and `createShiftsApiMock` now mocks it, so
`mockFactorySurface.test.ts` no longer reports `ui/src/api/shifts.ts` as a gap.

## Round 190 — the UI suite is all green again (2026-12-24)

**Measured.** `cd ui && npm run test` → **13798 passed / 3 skipped / 1 todo / 0 failed** (13802 tests,
78 s). The two reds at the previous measurement are both closed: mine was the ShiftBar citation
(Round 188), and the shifts lane's `getShiftExpectedCashScoped` now has a mock in
`ui/src/__tests__/test-utils/mocks/api.ts:302-313`, so `mockFactorySurface.test.ts`'s gap set matches
again (28 passed in isolation). `lint` and `typecheck` remain clean.

**Significance.** This is the first UI-suite run today with no failures. The shell-side walks had been
green while this suite was red, so the suite is the surface that grades feature comments and mock
surfaces — the two things the static walks do not see.

## Round 191 — the receipt E2E failure does not reproduce on fresh images (2026-12-24)

**Measured.** Last full E2E attempt ended 3 flaky / 1 failed, the failure on a receipt-printing
spec. Today the targeted re-run tells the two apart: the first invocation was refused by the stale-image
guard (`e2e-license-server` and `e2e-cloud-server` predated their build contexts, 10:39/10:46); after
`npm run e2e -- --build e2e/restaurant-receipts-diagnostics.spec.ts` the spec ran **4 passed / 0 failed**
(desktop + tablet, 10 s), and `restaurant-receipts-diagnostics-more.spec.ts` then hit the guard again
(the rebuild itself re-arms the staleness stamp), so further spec runs need a rebuild each time on a
tree this busy.

**Read.** The receipt-print failure is not a reproducible defect: it was either a stale binary (the
guard's whole point) or one of the three flakes. What is worth pinning is the guard's behaviour, which
this round measured — refusing to run is correct, and a green spec on fresh images is the evidence.

**Left open.** The three flakes are unnamed; only the failure symptom (receipt printing) was recorded.
Naming them needs a full `npm run e2e -- --build` run (672 tests) at a quiet moment.

## Round 192 — the cash tender panel spelled money in the base currency (2026-12-24)

**Found.** A read-only UI money audit returned six candidates; the first was reachable, unguarded, and
wrote the wrong number into the sale. `CashTenderPanel` builds its quick-tender buttons and its `Exact`
literal from the `total` it is handed (`minorUnitExponent(total.currency)`,
`minorUnitsToInputString(Number(total.minor_units), exp)`), while the field it writes into is parsed by
`useTenderMath` at `cartCurrency`. Handed `total` — the BASE-currency Money — a base-IDR / charge-USD
sale showed `Rp` notes and wrote `"162500"` into a USD field: `$162,500.00` for a `$10.00` payable, and
`tenderedMinor = 20,000,000` persisted on completion.

**Why no existing test saw it.** `PaymentModalSplitBalance.test.tsx` disables MULTI_CURRENCY on purpose
so `cartCurrency === total.currency`; `useMultiCurrencyRate.test.ts` tests the converter, which was
correct. The defect lived exactly in the hand-off between them, so the new file mocks `useMultiCurrency`
at its boundary and asserts the panel's output.

**Fix.** At the call site: `total={{ minor_units: effectiveTotalInCartCurrency, currency: cartCurrency }}`,
and presets only when the currencies match (an explicit list is base-denominated; the panel falls back
to `defaultTenderPresets(cartCurrency)`). 3 new tests; full UI suite 13,801 passed; `tsc`/`eslint` clean.

**Next.** Five more from the same shortlist, highest first: no-rate-at-all charges convert as identity
while the settle gate only refuses on `rateUnknown` — that one turns an IDR cart into "USD 1,500,000.00".

## Round 193 — why the E2E guard refuses on this tree: ten WIP files are inside the image (2026-12-24)

**Measured.** A plain `npm run e2e -- e2e/restaurant-receipts-diagnostics-more.spec.ts` was refused with
the precise reason the earlier grep hid: "e2e-cloud-server:latest: has uncommitted changes in its build
context (image built 2026-12-24T10:51:21Z)". `git status --porcelain -- crates platform modules
apps/cloud-server Cargo.toml Cargo.lock` → **10 dirty paths**, including `crates/kasirmu-core/src/db/
kds_lines.rs` (+ `kds_lines_tests.rs` new), `crates/kasirmu-api/src/auth.rs` and `pg/helpers.rs`, and
two CLI files. The guard is right: those bytes compile into the cloud image, so a run now would test a
different binary than the one the build stamped.

**Conclusion for the freeze plan.** The receipt-print failure is triaged (not reproducible on a clean
image — Round 191, 4/4), and the remaining blocker for single-spec E2E here is the ACTIVE tree: the
cloud-server context carries other lanes' WIP, so every plain run is refused and every `--build` run
bakes their uncommitted bytes. E2E belongs to a quiet tree or to CI; neither exists right now. An
`--allow-dirty-context` escape hatch would defeat the guard's purpose and is not proposed.

## Round 194 — the tender-currency fix checked, and its "next" item confirmed at HEAD (2026-12-24)

**Verified.** `56b6e2fbd` passes an independent read: `effectiveTotalInCartCurrency` is already the
charge-currency value everywhere else (`PaymentModal.tsx:1031` tender amount, `:1080`
`fallbackTotalMinor`, `:1087` split rows), so handing it to `CashTenderPanel` with `cartCurrency` is
consistent, and presets are correctly withheld unless the currencies match. Its test file 3 passed;
`tsc --noEmit` clean.

**Confirmed at HEAD (not yet fixed).** The lane's next item is real. `useMultiCurrency.ts:186-196`:
a successful read with no row sets `latestRate = null` and `rateUnknown = false`; `effectiveRateInfo`
(`:212-225`) then falls back to the in-memory `exchangeRateInfo` list, and if THAT lacks the pair,
`convertToChargeCurrency` returns the input unchanged (`:227-233` — the `!effectiveRateInfo` branch).
`canComplete` refuses only on `rateUnknown` (`PaymentModal.tsx:1428`), so a charge currency with no
rate configured converts as identity: a base-IDR total recorded "uncharged" in USD minor units. The
three-state comment covers unknown, not absent — absent is the state that silently equals identity.

**Left open.** The finding is the UI lane's to register and fix (their shortlist, their red); this entry
records the independent confirmation so the claim is not just a journal "next". The second-order hole
worth naming with it: the `exchangeRateInfo` fallback answers "newest row per pair", which is a
different question than "the rate this sale should use".

## Round 195 — the split "Remaining" is charge-currency minor units formatted as base (2026-12-24)

**Confirmed at HEAD (UI lane's shortlist item 4).** `useTenderMath.ts:206-223` computes
`remaining = BigInt(effectiveTotalInCartCurrency) - splitSum` — the charge currency's minor units, the
same unit its split rows are parsed in (`parseSplitMinor` reads `s.amountMinor` at `cartCurrency`). But
`PaymentModal.tsx:2685` renders `<SplitTenderRows currency={total.currency} … remainingMinor={splitTotals.remaining}>`,
and `SplitTenderRows.tsx:268-271` formats it with `formatMoney({ minor_units: Number(remainingMinor), currency })`.
For a base-IDR / charge-USD sale the line reads "Remaining Rp 100" for $0.01 — exponent and symbol both
from the wrong currency, while the rows above it are dollars.

**Why it matters beyond cosmetics.** Two bigint minors of different currencies formatted with one
exponent is exactly the class the tender panel fix (`56b6e2fbd`) closed at the input side; the split
rows' readout still has it. The `payment-split-remaining-positive` class is the cashier's cue to keep
tendering, so the wrong unit can send a collection short by a factor of 100 per exponent step.

**Left to the lane.** The fix is a one-line prop change (`currency={cartCurrency}`) plus a cross-currency
test; registered in its shortlist. Chips/row amounts should be checked in the same pass — they format
`amountMinor` from the same rows.

## Round 196 — the pay-later credit warning vanishes when the receivables read fails (2026-12-24)

**Confirmed at HEAD (UI lane's shortlist item 3).** `PaymentModal.tsx:411-432`: when
`getCustomerReceivablesSummaryScoped` rejects, the effect logs a warn and clears `loadingReceivablesSummary`
but never sets a summary — `customerReceivablesSummary` stays `null`. `PayLaterTenderPanel.tsx:67-69`
then computes `isOverLimit` from `summary?.outstandingTotal.minor_units ?? 0`, i.e. an unreadable debt
reads as ZERO, so the over-limit warning does not render at all. The "New Total Debt" row is inside
`{summary && …}`, so it disappears too, leaving the cashier a pay-later panel with no debt context and
no warning. `PaymentModal.tsx:1814` and `:2006` make the same substitution for the recorded
`outstandingTotal`, so the failure is not confined to the visible panel.

**Direction of the failure.** This fails OPEN in the one place the failure is dangerous: a customer at
or over their limit looks clean, and the default pay-later path is still armed. The panel's own
`loadingSummary` state proves the UI already distinguishes "not loaded" from "zero" — the error path
throws that distinction away instead of surfacing it (and, unlike the tender panel's
`tenderedUnparseable`, there is no "could not read" copy to say so).

**Left to the lane.** Fix belongs with the customer-search/summary owner; the register entry and the
red are theirs. The confirmation here names the two lines that must change: the `?? 0` in
`isOverLimit` must be a tri-state (unknown → refuse or warn), and the receipt-side :1814/:2006 must not
write 0 as if it were measured.

## Round 197 — the receipt's pay-later outstanding is a base sum wearing the charge currency (2026-12-24)

**Confirmed at HEAD (UI lane's shortlist item 2).** `PaymentModal.tsx:1825-1830` builds the printed
`outstandingBalance` as `minorUnits: (customerReceivablesSummary?.outstandingTotal.minor_units ?? 0) +
total.minor_units, currency: cartCurrency`. Both addends are BASE-currency minor units — `total` is the
base Money, and the receivables summary is the customer's kasbon ledger in the store's currency — but
the sum is labelled with `cartCurrency`, the CHARGE currency. On a base-IDR / charge-USD sale the
receipt prints the sum of rupiah as dollars, one hundred-fold off per exponent step, in the one field a
customer keeps for a debt they are expected to settle.

**Same `?? 0` as Round 196.** The expression also substitutes zero for an unreadable summary, so the
printed debt can understate by the entire outstanding. The two defects sit on one line and should be
fixed together: carry the summary's currency with the amount, convert (or refuse the line) when it
differs from the sale's, and make "unread" distinct from "zero".

**Cross-references.** This is the printed twin of the panel confirmation (Round 196) and the same class
as the mixed-currency totals ruling in ADR-77 (a total names one currency). The lane owns the fix and
the register entry.

## 2026-12-24 — round 54: `user create` on a migrated-only store names the seeding remedy

`CLI-USER-CREATE-UNSEEDED-ROLES-01`. `kasir migrate` leaves the schema with an
empty `roles` table; `kasir --db m.db user create bob HASH Bob role-staff` then
died with the bare `Validation error: role 'role-staff' does not exist`, while
`kasir import` in the same state already names `kasir init-db --db <path>`. Added
`explain_empty_roles_store` in crates/kasirmu-cli/src/commands/user.rs: when the
create_user validation message is exactly the missing-role one and the roles
table is empty, the refusal now names the cause (presets never seeded) and the
remedy (`init-db`, or open the store once in the app). A seeded store keeps the
plain refusal for an unknown id. Pin:
`user_create_on_an_unseeded_store_names_the_init_db_remedy`; CLI `--lib` 282
passed, clippy and rustfmt clean. README user row updated.

## 2026-12-24 — job: the tab parked from the payment screen forgot its service charge

**Problem:** The Open Bill tender in `PaymentModal` saves the cart as a running tab, but
its `cart_data` carried only the lines, `discountPercent`, `discountLabel`, the table and
the order type. `PosScreen`'s hold path writes `tipPercent`, `serviceChargeEnabled` and
`serviceChargePercent` as well, and the resume path (`usePosHeldCarts.ts:512-517`) re-arms
the charges from exactly those three keys. A 100 000 cart with a 10 % service charge and
a 5 % tip was parked with `total_minor: 115000` — the number the tab list, the floor-plan
badge and the printed bill all showed — and reopened charging 100 000: the percents it
recomputes from had never been saved, and nothing said so.

**Solution:** `PaymentModalProps` gained the three optional percents
(ui/src/features/sales/payment/types.ts), documented as the cart's charge CONFIGURATION
beside the amounts — an amount cannot be replayed because resume recomputes it. The
open-bill payload now writes them in PosScreen's shape (`serviceChargeEnabled` always a
Boolean, percents only when > 0), the `complete` dep array carries them, and PosScreen
passes them from the cart state it already held. Retail, which has no service charge,
passes nothing and keeps its record apart from `serviceChargeEnabled: false`.

**Commits:** `ef6f14411` fix(sales): park an open bill with the charges it was quoting.

**Test counts:** Red — `the tip percent must survive the park: expected undefined to be
5` in PaymentModalSaleFlow.test.tsx; green — that case plus its no-charge sibling, and
`re-arms the tip and service charge a parked tab recorded` in the usePosHeldCarts suite,
268 passed across the 10 PaymentModal / PosScreenCoreFlow / hook suites; typecheck, eslint
and `verify-scoped-reads.py` (clean for desktop) all clean.

**Remaining risks / follow-ups:** The held-cart bill print still has no discount/service/tip
rows (needs the breakdown on `HeldCartFull`, RECEIPT-PAPER-DISCOUNT-FIELD-ABSENT-01's
addendum). Merging two tabs keeps only the destination's percent configuration
(TableManagementScreen.handleConfirmMergeTable), so a source tab that prices differently
loses its discount or service charge silently — recorded as the next candidate, not fixed.

## Round 198 — the parked bill now carries its charges, and the pattern behind it (2026-12-24)

**Verified.** `ef6f14411 fix(sales): park an open bill with the charges it was quoting` passes an
independent read and re-run: `PaymentModalSaleFlow.test.tsx` + `usePosHeldCarts.test.tsx` → **101
passed, 2 files**, and the fix is structural rather than cosmetic — `PaymentModal`'s open-bill payload
now serialises `tipPercent`, `serviceChargeEnabled` and `serviceChargePercent`, which are exactly the
three keys `usePosHeldCarts.ts:512-517` reads back, matching what `PosScreen.tsx:1519-1541` already
wrote.

**The pattern, stated once.** A tab has two write paths (the screen's hold and the payment screen's
open-bill) and one read path (resume). The amounts cannot be replayed — resume recomputes from the
percents — so every writer must carry the same percent keys or a tab silently re-prices itself on
resume. This is the same class as round 166's publish-without-await: a second door to an existing
behaviour, not a new feature, and the door had simply not been walked.

**Note on the register.** `c8421ab6e` records the sibling parked-tab finding (the tab that forgot its
service charge) in the register; this entry only confirms the fix landed and the two test files are
green at HEAD.

## Round 199 — AOV compares the two periods without checking they share a currency (2026-12-24)

**Confirmed at HEAD (UI lane's shortlist item 5).** `AovCard.tsx:58-72`: `multiCurrency` is computed
from the CURRENT range's `data.totalsByCurrency.length > 1` only. `avg = avgIn(data, primaryCode)` and
`prevAvg = avgIn(prev, primaryCode)` then feed `periodDelta(avg, prevAvg)` whenever that flag is false.

**The two ways it goes wrong, both of them silent.**
1. Current range single-currency, previous range single-currency but a DIFFERENT code (a store that
   switched denomination mid-window): `multiCurrency` false, delta compares IDR minor units against USD
   minor units and renders a percentage of two different things.
2. `primaryCode` absent from the previous range's `totalsByCurrency`: `prevAvg` reads 0, and a delta
   against a zero baseline is either `null` or a meaningless "—"; the code path cannot distinguish
   "was zero" from "was in another currency".

The consolidated guard for exactly this sits next door — `periodDeltaByCurrency(rows, prevRows, cur,
prev)` in `analytics-data.ts:360-375`, written in round 224 because four cards had checked one operand
and summed the other blindly. AOV was not migrated: it duplicates the guard inline, and the inline copy
checks only the current side.

**Fix direction (lane's).** Either migrate AOV to `periodDeltaByCurrency` with both ranges' per-currency
totals (`buckets` carry `currency` at `:344`), or split the KPI per currency like RevenueCard does when
either side is multi-currency. Either way the delta must be `null` unless both sides name ONE and the
SAME code — the rule the helper already encodes.

**Cross-reference.** Same class as ADR-77 (a total names one currency) and the printed pay-later
outstanding; this one is a percentage instead of a printed sum.

## Round 200 — the five confirmed UI-money defects are one table (2026-12-24)

Added the AOV cross-period row to the plan's §3.6a, so the five confirmations (identity conversion,
split Remaining, vanishing pay-later warning, printed outstanding, AOV delta) read as one ledger with
file:line evidence, and rewrote the closing sentence to name which pair must land together (`?? 0`) and
which row is the ADR-77 percentage variant. check-dead-refs 0 unresolved.

## Round 193 — a charge currency with no rate at all armed the settle (2026-12-24)

**Found.** `rateUnknown` covers a FAILED read. A pair with no rate at all — no CUR-04 row and nothing in
the in-memory list — leaves `effectiveRateInfo` null while `rateUnknown` stays false: the conversion is an
identity, `cartCurrency` has switched, the banner shows nothing, and `canComplete` only asked about the
failed read. An IDR 1,500,000 cart reads "USD 1,500,000.00" and settles; because `tenderSnapshot` keys on
`effectiveRateInfo`, the `base_*` figures are dropped too, so the sale is USD all the way down with a
rupiah integer as its amount.

**Fix.** One derived flag (`cartCurrency !== total.currency && !effectiveRateInfo`) gates settle and sinks
the notice (`payment-rate-unavailable`, both bundles) into the existing warning palette. 2 new cases.

**Suite.** 13,807 passed with one unrelated flake that moved between runs (`TableManagementScreen` merge
pricing, then `PaymentModalSaleFlow` open-bill record) — each green in isolation and together, so the
flake is load-sensitive log capture, recorded as `SUITE-FLAKE-UNDER-LOAD-01` rather than waved away.


## 2026-12-24 — job: the merge kept one tab's discount and dropped the other's

**Problem:** `handleConfirmMergeTable` concatenated the source tab's lines into the
destination's `cart_data` and held that record back. A held cart's money settings live in
the same record (`discountPercent`, `tipPercent`, `serviceChargeEnabled`,
`serviceChargePercent`) and the resume path re-arms exactly those keys, so a tab merged
into a plain one came back at full price — the source's 10 % staff discount gone, its
items wearing the destination's service charge instead, announced as `Merged Table 1
into Table 2`.

**Solution:** new `ui/src/features/tables/heldCartMergePricing.ts` —
`readHeldCartPriceSettings` (tolerant, wrong-typed values defaulted rather than coerced)
and `mergePriceConflict(dest, src)` returning `currency` / `discount` / `service` / `tip`,
the first setting that makes two tabs unmergeable. The merge handler checks it directly
after fetching both carts and before the first write, toasts the named reason (four new
Fluent ids in both tables bundles) and returns, leaving both tabs untouched.

**Commits:** `fb8a72f21` fix(tables): refuse a merge that would drop one tab's discount.

**Test counts:** pre-fix Red measured by swapping the HEAD~1 file back in — `Unable to
find an element with the text: /different discount/i`, i.e. the merge ran with no
refusal; the case now renders under a real `ToastProvider` (without one this screen's
`addToast` is a no-op, which made a refusal look like silence) and asserts the message
plus `holdCart`/`deleteHeldCart` never called. 12 new helper cases in
`heldCartMergePricing.test.ts`; 94 passed across the two files; typecheck, eslint,
bundle parity, FTL orphans and verify-scoped-reads all clean.

**Remaining risks / follow-ups:** a merge still cannot express two configurations — the
refusal is the ceiling until pricing is per line. `discountLabel` is not compared, so two
equal-rate tabs with different labels merge and the destination's label covers the
source's lines (cosmetic). `combinedTotalMinor` still adds two pre-discount line sums, but
it is display-only on the merged record.

## Round 201 — the merge price guard is wired, and its last hop is untested (2026-12-24)

**Verified.** `heldCartMergePricing.test.ts` 12 passed. The guard is placed before the parse/write block
(`TableManagementScreen.tsx:884-904`) — `mergePriceConflict(dest, src)` returns a named conflict
(`currency`/`discount`/`service`/`tip`) and the handler toasts `MERGE_PRICE_CONFLICT_IDS[conflict]` and
returns before any `holdCartScoped`, so a refused merge leaves both tabs untouched. That closes the
lane's own follow-up from the parked-tab entry.

**Gap found.** Only the pure helper is graded. `TableManagementScreen.test.tsx` exercises the merge
happy path (`:1345-1350`) but no test asserts that a priced-differently merge refuses and shows the
toast. The wiring at `:891` is one call and three lines of branch — exactly the shape that drifts when
someone refactors the handler (the toast id table and the early return are the parts a refactor drops).
A screen-level case is cheap: two seeded bills with different `discountPercent`, click merge, assert
`hold_cart_scoped` was never invoked and the conflict toast rendered.

**Not a defect.** The helper's tolerant read treats an unparsable `cart_data` as "no charges", matching
resume, so a legacy tab cannot be *refused* by accident; it can only be merged with defaults.

## Round 202 — correction: the merge refusal IS screen-tested (2026-12-24)

**Correction to Round 201.** That entry claimed "only the pure helper is graded … no test asserts a
refused merge". False: `TableManagementScreen.test.tsx:1371` already holds
`it('refuses to merge two tabs that price differently')` — it seeds `discountPercent: 10` +
`discountLabel: 'Staff'` on the source tab, drives Merge, and asserts `await screen.findByText(/different
discount/i)` plus `mockHoldCart`/`mockDeleteHeldCart` **not called**. It passes: 1 passed, 81 skipped.

**Why the claim was wrong.** The round-201 search was `grep -rln "mergePriceConflict\|MERGE_PRICE"`,
i.e. for the helper's SYMBOL. The screen test never names the symbol; it asserts the user-visible copy,
so the grep returned only the unit file and the entry inferred absence from a symbol search. That is the
same error the repo already names in two places: a zero-reference claim needs a search for what the
code IS (the copy, the call, the id), not merely for the name it was given. Recorded here so the
inference is not repeated.

**Left standing.** The guard's verification in Round 201 is unaffected: 12 helper tests green, guard
placed before the parse/write block, conflict toasts wired. No action items remain from it.

## Round 194 — pay-later debt is not a number the cart's currency may label (2026-12-24)

**Found.** Two sites summed a customer's debt with a cart total and printed the result in the
cart's currency: the receipt's `outstandingBalance` and the kasbon panel's "New Total Debt". Each
also used `?? 0`, which made an unreadable balance look like no debt at all — so the credit-limit
warning vanished exactly when the debt was largest, and the receipt told a customer their debt was
just this sale.

**Fix.** `payment/outstanding.ts` answers one question and refuses the two answers it cannot
justify: no summary → `null`; currencies differ → `null`; otherwise the sum in the debt's own
currency. The receipt omits the field when null; the panel omits the projected row and shows a
dedicated "balance could not be read, limit check skipped" alert instead of silence.

**Evidence.** 4 helper cases + 4 panel cases (3 red first). Full UI suite 13,829 passed. Residue:
`creditLimitMinor` carries no currency, so the limit comparison silently assumes a base-currency
limit — recorded in the ledger rather than guessed at.

## Round 203 — the pay-later tri-state verified on the working tree (2026-12-24)

**Measured (uncommitted WIP at 18:11).** `payLaterOutstanding.test.ts` +
`PayLaterTenderPanelCurrency.test.tsx` + `PayLaterTender.test.tsx` → **14 passed, 3 files**. The fix is
`outstanding.ts`: `outstandingAfterSale(summary, saleTotal)` returns `null` when no summary was read or
when the prior debt and this sale are in different currencies, and only then is the figure printed; the
panel (`PayLaterTenderPanel.tsx:96-105`) renders a `data-debt-unknown` alert that names what was
skipped — "the credit-limit check was skipped — retry before approving this credit sale" — instead of
the old `?? 0` that made unreadable debt look like no debt.

**Honest labels.** The receipt side now prints nothing rather than the sale alone (undercount) or a
mixed-currency sum. That is the same judgement ADR-74 makes for a reprint, applied to a KPI.

**Left open.** The split "Remaining" row and the AOV delta row were still open in the committed tree at
this round (see the plan's §3.6a). The WIP is the lane's to commit; this entry only records that its reds
are green and its semantics match the plan's recommendation.

## Round 204 — the pay-later pair lands, and the split fix is in the tree (2026-12-24)

**Landed.** `d7371b2ff fix(sales): state a pay-later balance only when one currency can hold it`
commits the two rows this table had confirmed: `payment/outstanding.ts` (null on no summary or a
currency mismatch) wired at `PaymentModal.tsx:1833`, and `PayLaterTenderPanel.tsx:72-74`'s
`projected`/`debtUnknown`/tri-state warning. Plan §3.6a rows 3 and 4 now read CLOSED; the three
pay-later suites re-ran green (14 tests).

**Seen in the working tree (not mine to claim).** `PaymentModal.tsx` is dirty with the split-Remaining
fix: two call sites move from `currency={total.currency}` to `currency={cartCurrency}`, with a comment
naming the guard. Once that commit lands, §3.6a row 2 can close; the table's `file:line` will need
re-anchoring again — which is the decay this table keeps demonstrating.

## Round 205 — the docs surface re-certified after a day of lane edits (2026-12-24)

**Measured, all four at HEAD after the day's fixes and register writes:**
- `check-dead-refs.py` — 0 unresolved references (13 live docs; one record kept under its
  supersession stamp).
- `check-cite-lines.py` — 0 DRIFTED, 0 SYMBOL-GONE.
- `check-audit-stamps.py` — every footer matches its own audit; every audit record has a footer.
- `check-ci-claims.py` — 0 findings; 26 live jobs in 5 workflows.

**Why it matters now.** The register grew to **165 entries** (15832 lines, 626 CLOSED/FIXED mentions) with
several entries written today by the UI lane and by this session, and the plan gained §3.6, §3.6a and
five decision memos. Citation drift is the failure mode of that much writing — a line number in an
entry naming a file that moved is the archaeology these documents exist to prevent — and the walks say
it has not happened yet. The one citation this session did re-anchor (ShiftBar → `inventory.rs:946`)
stays out of reach of these walks, which is why the UI suite is still run separately.

## 2026-12-24 — job: the bundle editor asked for minor units under a label that named no currency

**Problem:** Product Bundles lists every bundle's price as an amount (`formatMoney`:
`$ 12,50`), then its editor bound the price field and each item's price override to the raw
integer minor units behind that amount, under a `Price` label with no currency and a
`Number.isInteger` guard ("BUND-05: prices are integer minor units"). A USD store's $12.50
bundle opened as `1250`; typing the visible amount `12.50` was refused with "Bundle price must
be a whole, non-negative number" (zero `updateBundle` calls), and typing `12` saved
`bundle_price_minor: 12` — $0.12. Every fixture in the bundle suites is IDR, where major and
minor units are the same integer, so nothing caught it.

**Solution:** the fields hold typed text and convert at the boundary with the canonical
`formatMoneyInput` / `parseMoneyInput` pair. Prefill in the bundle's own currency (the bridge
derives it from the items; store currency as the fallback), parse at submit, refuse
unparsable text with `aria-invalid` and keep it visible, keep empty = "sum of items", switch
both money inputs to `type="text" inputMode="decimal"`, and name the currency in the field
label and the item override's aria-label (`bundles-price-field`, new; the item id gained a
`{ $currency }` variable). Both error messages stopped claiming prices must be whole numbers.

**Commits:** `fix(products)` "ask the bundle editor for the amount its row shows" and
`docs(findings)` "record the bundle editor that asked for minor units".

**Test counts:** new `ui/src/__tests__/BundleManagementCurrencyEntry.test.tsx` 4/4 (Red
captured as `expected '1250' to be '12.50'` and `expected "vi.fn()" to be called at least
once`); 63 across the four bundle suites; 115 across nine bundle/product-editor suites;
`noMinorUnitsInUxCompliance` + `i18nBundle` 460; typecheck clean for these files; eslint clean;
`verify-bundle-parity --include-getstring` 0 missing; `verify-ftl-orphans` clean;
`verify-scoped-reads.py` clean for desktop (19 sites).

**Remaining risks / follow-ups:** the create form has no way to know its items' currency, so it
prices in the STORE currency; if that disagrees with the items the bridge refuses the create
(`resolve_bundle_currency`) rather than reinterpreting the amount. The item qty field stays
`type="number"` (a count, not money). Grouping on blur was not added — the value is parsed at
submit, which is the boundary the repo's money rule names.

## Round 195 — the split rows were labelled in a currency nobody parsed them in (2026-12-24)

**Found.** The rows are parsed at `cartCurrency` and the guard sums in it, but both `SplitTenderRows`
instances took `total.currency`. On a base-IDR / charge-USD sale the chip said "IDR" over dollar amounts
and Remaining printed a rupiah figure next to a charge-currency verdict — the one line a cashier uses to
check their arithmetic was in the wrong unit.

**Worth noting:** the fix did not go green on the first try. The `part="toggle"` instance was corrected
and the test still failed, which is how the `part="section"` instance (a second call site, far down the
file) announced itself. One grep for the prop would have found both; the test did instead.

## Round 206 — the bundle editor now asks in the unit it shows (2026-12-24)

**Verified.** `ce2207e87 fix(products): ask the bundle editor for the amount its row shows` — the new
`BundleManagementCurrencyEntry.test.tsx` runs **4 passed**. The defect is the money-input class in its
editor form: the bundle list formats a price with `formatMoney` ("$ 12,50") while the editor asked for
INTEGER MINOR UNITS behind a label that named no currency, so "12.50" was rejected ("must be a whole,
non-negative number") and "12" was saved as $0.12. The fix prefills the formatted amount, parses at the
boundary through `parseMoneyInput`, and the label/aria carry the currency (`bundles-price-field`,
`bundles-item-price-field`), which is what `ui/src/types/domain.ts` documents for every money input.

**Why this belongs in this session's ledger.** It is the same rule the §3.6a rows apply — a widget that
shows one unit and writes another is the cash-tender defect (MONEY-24) in a different panel — and the
fix is verified by re-running its reds rather than by reading the diff.

## Round 207 — the split rows now speak their own currency (2026-12-24)

**Landed and verified.** `07434f992 fix(sales): label split tender rows in the currency they are parsed
in` — the call site passes `currency={cartCurrency}` (the value the rows are parsed at) and
`SplitTenderRows.tsx` formats with it; its new `PaymentModalSplitTenderCurrency.test.tsx` runs
**1 passed**. Plan §3.6a row 2 now reads CLOSED.

**State of the table.** Rows 1–4 are closed (`22f6da2f8`, `d7371b2ff` ×2, `07434f992`); only the AOV
period-delta row remains, and it is still the raw `periodDelta(avg, prevAvg)` at `AovCard.tsx:72` in
the committed tree. The table's closing note about `file:line` decay has now been earned three times in
one afternoon — every close moved the numbers under the rows below it.

**Process note.** All five defects were confirmed by this session at HEAD before the lane fixed them; the
lane's fixes cite the same lines and its reds re-run green. That is the shape the freeze window's bug
ledger was built for: independent confirmation, lane-owned fix, verified red, table row closed.

## Round 208 — the full UI suite is red on one file, and that file is a lane's WIP (2026-12-24)

**Measured.** `npm run test` → 113 failed / 13726 passed / 3 skipped / 1 todo (13843). The single
`FAIL` line names `src/__tests__/DashboardScreen.test.tsx`; run alone it is **29 passed**. The file is
`M` in `git status` — a lane is editing it right now, so the full-suite red is that edit, not the day's
five landed fixes.

**Context that matters before calling it a flake.** `vite.config.ts:133-215` records that this pool
(`threads`, maxWorkers capped at 16, `fileParallelism`) produces contention failures under a loaded box
and that every such failure passes alone — but "passes alone" is not proof of starvation here: a red
that is 113 tests in one file while its neighbours pass is much more likely a half-written test file
than CPU starvation. The distinction is worth keeping: starvation shows as timeouts spread across guard
suites (the config names mockFactorySurface, focusVisible, errorPopup), not as one file failing wholesale.

**State.** The UI suite was green at 17:49 (13798/0 failed) and is red now only through this WIP; re-run
after the lane commits to certify it again. Nothing in the five money fixes has produced a red.

## Round 196 — a delta subtracted a mixed-currency period (2026-12-24)

**Found.** The dashboard's period-over-period delta gated the current period on "one currency" and
summed the previous period across every currency. USD 100 today against USD 50 + IDR 500,000 yesterday
printed "▼ 98.0%" — a collapse that never happened, on a card that also took the down-arrow styling.

**Fix.** `comparableSingleCurrency` refuses the subtraction unless both sides are one denomination, and
keeps the empty-previous-period case comparable so the existing "New" badge survives. Revenue and Gross
Profit use the verdict; Orders is currency-free and unchanged.

**Evidence.** 5 helper cases red first, then 2 component cases — and the component case was proven red
against the old expression by temporarily restoring it, because a test added after a fix is otherwise
only evidence that the test agrees with the fix. Suite 13,841 passed.

## Round 211 — correction: the dashboard red was transient, not a lane's live edit (2026-12-24)

**Correction to Round 208.** That entry said the 113-failure red in `DashboardScreen.test.tsx` was "a lane
editing it right now". Two measurements say otherwise:
- `git hash-object ui/src/__tests__/DashboardScreen.test.tsx` == `git rev-parse
  HEAD:ui/src/__tests__/DashboardScreen.test.tsx` (`54a18c42…`): the working copy is byte-identical to
  HEAD. The `M` was a stat/mtime artifact, not content — the case AGENTS.md §7.3 names.
- A full re-run three minutes later: **881 files passed, 13841 passed / 3 skipped / 1 todo / 0 failed**.

**What is still unexplained, stated as such.** The intermediate run failed 113 tests measured inside that
one file. Whether that was contention (the config's documented starvation mode), a lane's write-then-
revert between the two runs, or a genuine order-dependent test is NOT established; the evidence only
rules out "the committed file is broken". The next occurrence should be captured with `--reporter=verbose`
and the failing assertions, because a whole-file red under `fileParallelism` is a different animal from
the timeout-shaped flakes the config describes.

**Kept from Round 208.** The green-at-17:49 baseline and the fact that the five money fixes did not
produce it both still hold. Number 209–210 are the file's own campaign entries, so this one takes 211.

## 2026-12-24 — job: the zero that named a currency of its own

**Problem:** Two money figures that had nothing to read invented a currency code instead of asking the store. `KasbonSettlementModal`'s empty "Total Owed" pill hardcoded `'IDR'`, so a USD store's customer with no receivables read `Total Owed: Rp 0` under rows priced in dollars. `InventoryReportScreen`'s print wrapper hardcoded `'USD'` for the zero placeholders it feeds a sales-receipt print, so an IDR store's stock sheet printed a dollar footer — the HAL formatter takes `SUBTOTAL:`/`TOTAL:` straight from those values (`crates/kasirmu-hal/src/drivers/receipt.rs:773-783`).

**Solution:** Empty and placeholder money now names a real currency. The kasbon pill reads the store's code through `useOptionalCurrency()` (the `IssueGiftCardModal` pattern); the inventory print derives `sheetCurrency` from its own rows (`items[0]?.currency`) and falls back to the store, and each item's placeholder is stamped with that item's own code. Because both defects share one shape — a literal code on a zero — the round also lands a walker, `ui/src/__tests__/zeroMoneyCurrencyLiteral.test.ts`, that fails any production `minor_units: 0, currency: '<CODE>'` money literal; it listed exactly the two files before the fix and covers two synthetic positives plus the corrected shapes as negatives.

**Commits:** `014df0069` fix(customers), `e15812551` fix(reports), `fb3225b94` test(ui) detector, `d0a75da99` docs(findings) for this entry. Nothing pushed. ATTRIBUTION: the register half of the records append was swept into a concurrent lane's commit `e6d03efa0` (fix(sales)) before it could be committed under this entry's own subject; content verified intact with `git show HEAD:docs/records/findings/audit-open-findings.md | grep -c ZERO-MONEY-HARDCODED-CURRENCY-01` → 1.

**Test counts:** `KasbonSettlementModal` 9, `InventoryReportScreen` 23, `zeroMoneyCurrencyLiteral` 3 → 571 across the six-suite neighbour sweep (SalesReportScreen 53, EodReportScreen, CustomersScreen, noMinorUnitsInUxCompliance). eslint exit 0 on all five touched files; `verify-scoped-reads.py` clean for desktop (19 sites); typecheck clean except a foreign untracked `PaymentModalTenderParseCurrency.test.tsx` (TS6133, another lane).

**Remaining risks / follow-ups:** The inventory print is still a sales-receipt wrapper, so its `SUBTOTAL:`/`TOTAL:` zero lines stay on the paper (arithmetically consistent, semantically wrong) until a non-receipt print shape exists. The kasbon settlement SLIP prints the receivable row's own currencies while the modal summary is per-currency — consistent, but worth a look if a mixed-currency repayment ever prints. Red evidence kept verbatim: `Expected: "$ 0,00" / Received: "Rp 0"` and `expected 'USD' to be 'IDR'`.

## Round 197 — the unreadable-amount verdict was taken in the wrong currency (2026-12-24)

**Found.** After the tender field learned to parse at the charge currency (Round 192/234), the flag that
says "the parser REFUSED this" still asked the BASE currency. In a USD store charging rupiah, `"5.000"`
is a readable IDR 5,000 — the charge parser accepts it and it is merely insufficient — but the USD
exponent-2 parser calls it over-precision, so the cashier was told to fix their separators and never saw
"Insufficient amount".

**Evidence.** A reverse-pairing harness (base USD / charge IDR) went red first with the literal
`Check the amount — use the store's usual u…` where `Insufficient amount` belonged. The forward pairing
was checked too and is correct, which is why the defect needed a new fixture rather than a new assertion.

**Lesson.** The parser and the verdict about the parser must share one currency argument; when one moves,
grep for the other.

## Round 212 — the tender row's last currency seam closed, and three newer money commits verified (2026-12-24)

**Verified at HEAD after the lane's three new landings** (`e6d03efa0 fix(sales): judge an unreadable tender in
the currency it is parsed in`, `fb3225b94 test(ui): fail a zero money figure that hardcodes a currency`,
`e15812551 fix(reports): print the inventory sheet in the currency of its rows`):
- the four tender-currency suites — `PaymentModalTenderParseCurrency`, `PaymentModalCashTenderCurrency`,
  `PaymentModalSplitTenderCurrency`, `PaymentModalNoRateCurrency` — **8 passed** together.
- The test-path trap is mine, not the tree's: money specs live in `ui/src/__tests__/`, not next to the
  component, so a filter built from the component directory silently matched nothing (vitest printed
  `filter:` + include/exclude, no tests, no failure). A zero-test run must never be read as green.
- `e6d03efa0` touched `useTenderMath.ts` (+8/−2 after the parse-currency row) and added
  `PaymentModalTenderParseCurrency.test.tsx` (142 lines) + `PaymentModalCashTenderCurrency.test.tsx`;
  its journal entry already records the defect (an unreadable cash tender judged in the wrong currency).

**State.** The UI suite was last certified all-green at 18:22 (881 files, 13841 passed) — before these
three commits; a full re-run is owed after the current lattice settles. AOV row (`AovCard.tsx:72` raw
`periodDelta`) is the only §3.6a row still open; the lane is closing money defects in order and has not
reached analytics.

## Round 213 — the guard caught the fix's own drift, and the suite is green again (2026-12-24)

**What the full suite found after `e6d03efa0`.** 1 failed / 13847 passed, and the one red was
`featureCommentPaths.test.ts`: `ui/src/features/sales/payment/splitDistribution.ts:52` cites
`useTenderMath.ts:96` and `:170`, but the tender-parse fix grew the file so the two clamps moved to
`:116` (`base - discount >= 0n ? base - discount : 0n`) and `:206` (the split parser's
`if (parsed === null || parsed < 0) return 0n`). Re-anchored in `splitDistribution.ts:48-53`, commit
`docs(ui): re-anchor two tender-math citations the fix moved`; `featureCommentPaths.test.ts` 5 passed.

**Certification.** Full re-run after the re-anchor: **883 files passed, 13848 passed / 3 skipped /
1 todo / 0 failed.**

**Lesson worth the line.** This is the second time today a landed fix moved a line number that a
*feature comment* in another TSX-cited module depended on, and the UI suite's citation guard is what
caught it — `check-comment-citations.mjs` does not read TSX. When a money fix changes a payment hook's
length, grep `useTenderMath.ts:` citations in `ui/src/features` before declaring the round green.

**State.** §3.6a row 5 (AOV `periodDelta`) still open; plan §3.6's eleven decisions still pending.

## Round 214 — the IPC parity gate caught a dev-mock door the UI had already walked through (2026-12-24)

**What `verify-ipc-parity.py` said at HEAD.** exit 1, one violation: `get_shift_expected_cash_scoped` was
invoked by `ui/src/api/shifts.ts:139` but **no handler anywhere under `ui/src/dev-mock` registered it** —
every extracted module was read, and no unscoped twin existed for the alias rule. In a dev preview that
call resolves to `null` and the caller quietly renders its failure path; nothing else saw the gap
because the shipped shells register the real command.

**The repair, at the door.** `ui/src/dev-mock/handlers/shifts.ts` gained a handler beside the other
shift handlers: it derives the drawer expectation from the same `mockActiveShift` the close path
reconciles — `openingBalanceMinor + totalCashMinor − totalPayoutsMinor`, with the receivable/refund
counters answering 0 (the mock's shift record does not track them, and the seed's shape is the same).
The record's index signature forced `shift?.['totalCashMinor']` under `noPropertyAccessFromIndexSignature`
— a matter of the mock's untyped state, not the command's contract.

**Verified.** `verify-ipc-parity.py` exit 0 (505 UI strings, 512 registered on desktop); the three dev-mock
conformance suites **117 passed**; `dev-mock-scoped-aliases` **93 passed**; `npm run typecheck` exit 0.

**Why this is the round's line.** The parity gate is written to fail on exactly this: a UI name the dev
surface cannot answer. It is the third checker today to catch a door nobody had walked through yet, and
the lesson is the same as the citation guard's — the gate you never read is the one holding the map.

## Round 198 — a refund could pay out money the store never collected (2026-12-24)

**Found.** The refund ceiling was `sales.total_minor`, and no payment was consulted. A deferred tender
(open bill / pay later / credit) is a `pending` payment row at full value with nothing collected, so a
500,000 kasbon sale accepted a 500,000 refund — cash out for money never received — while the receivable
shrink cancelled the debt for the same goods. Lost twice, from one call.

**Fix.** The refund splits where it is created: the part the sale still owes cancels debt (`applied`), the
rest is a cash payout bounded by what was actually collected. The receivable shrink uses `applied`, so the
cash half can no longer also cancel debt. Corrupt rows (deferred > total) fail CLOSED.

**Evidence.** Four new cases: uncollected refund refused, kasbon return still works and zeroes the debt,
double cash refund refused, collected refund allowed. Core lib 4,032 green.

**Open, deliberately.** `refunds` has no tender and no request id, so a payout method can only be
reconstructed and a re-submitted refund cannot be deduplicated. Both need schema changes; the ledger
records them rather than smuggling a column into this fix.

## Round 215 — the money surface certified as one set, and the suite green again (2026-12-24)

**Money UI certification.** All 34 `ui/src/__tests__` files whose names carry money/currency/tender/
rounding/split ran as ONE vitest invocation: **34 files passed, 246 passed / 1 skipped**. That is the
whole UI money surface the §3.6a sweep touched — cards (AOV, payments, revenue, top-items) in both
currency and prev-currency forms, the four tender-currency suites, split state/balance, pay-later,
bundle/product currency entry, the money parser and the two literal guards
(`zeroMoneyCurrencyLiteral`, `tenderValueSingleSource`).

**Full suite re-certified after the dev-mock handler landed:** **883 files passed, 13848 passed /
3 skipped / 1 todo / 0 failed.**

**Why run them together.** The money set is the one population where a shared helper's contract can
rot under a green per-file run: each file mocks its own `Money`, so a helper that changed shape
(sharedCurrencyStep, tenderValueSingleSource) is only proven when the callers run in the same store
state. No new defect surfaced.

**State.** Lane has not reached AOV yet (`AovCard.tsx` still the raw `periodDelta` in the plan's
bookkeeping, though the card itself was closed earlier — row 5 status kept as closed with the commit
recorded). Plan §3.6's 11 decisions still pending; continuous matrix still owed a quiet window.

## Round 216 — the AOV row was not a defect, and the test proved it by passing without the fix (2026-12-24)

**Retraction.** §3.6a row 5 ("AOV's period delta compares two ranges without checking they share a
currency") does not describe executable code. The read behind it stopped at `AovCard.tsx:72`
(`periodDelta(avg, prevAvg)`); the operands come from `avgIn` (`:61`), which looks up the *primary
code's own* `totalsByCurrency` row in each trend. A previous range in another denomination has no row
for that code, so `prevAvg` is 0 — and `periodDelta` refuses a zero baseline
(`ui/src/features/analytics/analytics-data.ts:337`, `if (previous === 0 …) return null`). The card
renders **no chip**; it never divides one currency by another.

**How the retraction was proven.** I patched the guard the row asked for (require one code across both
ranges) and wrote `aovCardPrevCurrency.test.tsx`. Then I ran the test against the OLD expression — and it
**passed**. A pin that is green before and after the "fix" pins nothing; per this session's own standard
(the Red must reproduce), the patch and the test were reverted and the plan row rewritten as NOT A
DEFECT with the executed-path evidence. `AovCard.tsx` is back to HEAD.

**Lesson, worth the line.** "The code computes X at line N" is a claim about a line; "the value can be
X" is a claim about a path. The row was written from the table's intent — two ranges, one currency —
not from running the path, which is the same failure mode as the register's earlier plan-vs-reader
correction. A guard added for a non-defect is not harmless: it is a test that can never go red, and
those are the ones that rot last.

**State.** §3.6a: four defects closed by the lane, row 5 retracted → no open rows. §3.6's eleven
decisions still pending; money UI set (34 files / 246 tests) green; full UI suite green at 13848.

## Round 217 — the analytics population certified as one set (2026-12-24)

**Ran every analytics/card test file together** — the 48 `ui/src/__tests__` files whose names contain
`analytics` or `card` (includes `AnalyticsScreen`, the card conventions/states suites, the card-content
suite, the timezone anchor, and every settings/screen card): **48 files passed, 772 passed / 0 failed**.

**Register accuracy spot-check on the one OPEN AOV sub-item.** The register (`audit-open-findings.md`
around :9606) records: AOV buckets/totals are per currency (`c3ecfbd3c`), the KPI joins each code's own
weighted average, "the delta chip is withheld when multi", and the multi-series trend line is genuinely
**still open** with the round-120 journal's reason (several `ReactEChartsCore` instances in one card spun
the `AnalyticsScreen` suite; doing it needs a stable per-series formatter + colour key). That is
consistent with the code today (`AovCard.tsx:72` withholds on `multiCurrency`; the chart is bound to
`primaryCode`) — the row is accurate, not stale.

**Deprecated-field check.** `AovTrend.total_minor`/`total_orders` are marked `@deprecated` in
`analytics-data.ts:771` and no card reads them; the `r.total_minor` reads elsewhere are row totals in
other loaders (`byKey` aggregation at `:747`, piutang `:44`), not the AOV convenience fields — no
accidental cross-currency sum on that path.

**State.** §3.6a has no open rows (four closed, AOV row retracted in Round 216). §3.6's eleven ADR
decisions remain owner-pending. Money set (34/246) green; analytics/card set (48/772) green; full UI
suite last green at 13 848.

## 2026-12-24 — job: the refund modal asked for the pre-discount price

**Problem:** `RefundModal` composed every refund claim from the GROSS line totals while the backend derives the refund from a sum of claims and bounds it by `sales.total_minor` — the amount actually paid. Discount moves the paid total BELOW the line sum and tax/tip/service move it ABOVE, so the two arms disagreed in opposite directions: a discounted sale's full-line refund exceeded the paid total and was refused by the core (a discounted sale could not be fully refunded at all), while a taxed sale's refund quietly fell short by the charges. Measured red: `expected 1000 to be 900` and `expected 500 to be 450`.

**Solution:** a pure `refundProration.ts` (`paidShareMinor` + `prorateRefundClaims`) scales the selected gross shares to their share of the paid total, distributes by largest remainder so the claims sum exactly, and never exceeds a line's own gross share (the core's per-line ceiling). The modal prices both the figure on screen and the payload from those claims and, where the charges cannot travel, discloses the excluded amount beside the total. The regression case (subtotal == total) proves the flat path did not move.

**Commits:** fix(sales) + docs(findings) on branch 0.0.43; nothing pushed.

**Test counts:** 4 new modal cases, 8 new proration cases; 32 in the three refund suites, 536 across SalesHistory/nonMinimalUnits/i18n, 261 across refund+POS suites; typecheck, eslint, scoped-reads (desktop, 19 sites), bundle parity (0 missing) and FTL orphans all clean.

**Remaining risks / follow-ups:** returning tax/tip/service requires an explicit total on the refund IPC — a design change, recorded on the register entry. `refundPendingRef` remains per-mount (the register's round-240 entry already asks for a request id). A refund of a deferred sale is bounded by the collected amount in the core, so the modal's paid-share figure is an upper bound there, not a guarantee.

## 2026-12-24 — round 55: `sale get` Unit column names the line's own currency

`CLI-SALE-GET-LINE-CURRENCY-MIXED-01`. `render_sale_get` in
crates/kasirmu-cli/src/commands/sale.rs passed `sale.currency` to
`format_money_with_code` for each line's `Unit` cell, so a mixed-currency line
(sale USD, line EUR) printed `3.50 USD` while `--format json` and the stored
`sale_lines.currency` both said EUR. The cell now uses
`line.unit_price.currency`; `Total:`/`Currency:` stay the sale header's.
Pin: `sale_get_text_unit_column_names_the_lines_own_currency`; CLI `--lib` 283
passed, clippy and rustfmt clean, binary probe confirmed. README sale row updated.

## Round 218 — the split marker was refused by every configured store, and the fix is one condition (2026-12-24)

**Reproduced, at HEAD, through the settled door.** `complete_sale_deduction` with a sale whose header
`payment_method` is `"split"` and one `payment_splits` row, against a location linked to a legal entity
offering only `cash`:

`Validation { field: "payment_method", message: "payment rail \"split\" is not offered at this
location" }`.

That is **not** a lane quirk: the UI writes the marker on every split sale (`PaymentModal.tsx`,
`storedMethod`), the rail re-validation pushed the header into the tender list alongside the split rows,
and `refuse_unoffered_tender` answers `NotOffered` for any code the surface does not list. So a store
that configures payment rails could not complete a split sale at all — the register's
`MOBILE-SPLIT-TENDER-MARKER-01` had recorded the same refusal from the bridge side and read it as one
door's asymmetry; the test shows it was every door at such a store.

**The fix.** In `crates/kasirmu-core/src/db/sales_checkout.rs`, the header is excluded from the rail
check **only** when it is the marker AND `payment_splits` is non-empty; the split rows are still each
validated (tier + surface), and a marker with no splits is still refused as a rail. Two pins:
`split_sale_is_not_refused_when_the_site_configures_rails` (RED before: the refusal above; GREEN now) and
`a_split_marker_without_splits_is_still_refused_by_the_rail_surface` (RED if the exemption ever widens
to a bare marker).

**Fixture lesson.** The first version of the pin passed without the fix: `fresh_db` seeds only the legacy
`'default'` locations row, while the door resolves the canonical UUID — so the surface lookup answered "no
location" and nothing was checked. The pin needed a canonical `locations` row linked to an entity (the
shape a provisioned store has). A fixture that makes the guard unreachable looks exactly like a guard
that works.

**Verified.** `split_` filter 27 passed; `payment_methods` 22 passed; `sales_checkout` 25 passed.
Register entry amended with the dated half-fix and the remaining ruling; ADR-73's premise note corrected.

## Round 199 — a kasbon sale could commit with no debt anywhere (2026-12-24)

**Found.** The receivable was raised by a second IPC after the sale committed, and its failure became a
warning toast. A revoked permission or a busy DB left a completed pay_later sale with a `pending` payment
row and no receivable at all — invisible to the Kasbon screen, uncollectable, and still counted by the
credit ceiling.

**Fix.** The debt is written in the settlement transaction, at the same seat as the outbox and audit rows.
The POS's own create still runs, so `create_receivable_in_tx` now returns the existing row for a sale
instead of inserting a duplicate (that was the same bug from the other side: the customer owing twice).
Because the transaction uses the sale's currency, the refund path's currency predicate also matches again
for charge-currency sales.

**Evidence.** Three new cases (one red first), core lib 4,035 green, bridge receivables 19.

**Residue.** Tenant is still the hardcoded `'default'` this lane already uses for the sales row; plumbing a
real tenant through checkout is a separate change.

## Round 219 — the two split doors agree; it is the stored history that disagrees (2026-12-24)

**Checked the tablet's write site against its own acceptance test.** `pos_tests.rs:939`
(`scoped_args_accept_every_field_the_shipped_ui_sends`) is pinned as "the union of what the two
PaymentModal senders actually put on the wire", and its payload carries `"paymentMethod":"SPLIT"` plus a
`paymentSplits` array. Both shells load the same `ui/` bundle, and `PaymentModal.tsx`'s `storedMethod`
is `'split'` in split mode, so `apps/mobile-tauri/src/commands/pos/checkout.rs:512`
(`args.payment_method.to_ascii_lowercase()`) stores `split` — the marker — on the tablet too.

**So `MOBILE-SPLIT-TENDER-MARKER-01`'s live-path premise is stale.** Nothing in either shell can now
write a rail into the header of a split sale; with Round 218's core fix the marker is also accepted
instead of refused. What remains is (a) **historical rows** written before the marker, which the
payment-method breakdown still groups by that column, and (b) ADR-73's product ruling (marker vs
dominant rail). Register entry amended in place with that reframing rather than closed — a data-history
question is not a code question, and the ruling is still owed.

**Method note.** The correction came from reading the *test* the door ships with, not the door's prose:
the test is the closest thing to a wire capture this repo has, and it contradicted the entry. Same shape
as the AOV retraction — a claim about intent where an executed artifact was available.

## Round 220 — the whole core suite green after the marker fix (2026-12-24)

`cargo test -p kasirmu-core --lib`: **4037 passed / 0 failed / 1 ignored** (171.85 s), after
`fix(sales): validate a split sale's rails, not its header marker`. That is the regression gate the
single-condition change needed: the rail re-validation is on the single settlement door every core
caller shares, and the suite exercises shifts' cash leg of a split tender, split outbox rows,
overflowing split sums, and the split-settlement estimate lane — all green.

**State.** §3.6a closed/retracted; `MOBILE-SPLIT-TENDER-MARKER-01` reframed to stored-history + ruling;
§3.6's eleven ADR decisions still owner-pending; the continuous `scripts/check.sh` 1–246 run remains
owed to a quiet tree (the checkout change is inside `cargo` territory, where step 60 would catch it —
the scoped suite above is this round's narrower proof).

## 2026-12-24 — job: the pole display quoted a figure the till never charged

**Problem:** `PosScreen` handed the customer-facing pole display the cart total with discount, service charge and tip — but without EXCLUSIVE tax, while the bill and the payment modal both included it. An 11 % PPN cart read Rp 100.000 on the display and charged Rp 111.000. Measured red: the display pushed `$ 4,00` for a cart whose payable was `$ 14,00`.

**Solution:** a single `payableTotal` memo (cart total + exclusive tax, gated on the fresh tax estimate) now feeds the pole display, the printed bill and the payment modal, replacing two inline copies of the same ternary. The display hook call moved below the tax state it reads.

**Commits:** fix(sales) + docs(findings) on branch 0.0.43; nothing pushed.

**Test counts:** 2 new cases in `PosScreen.integration.test.tsx` (exclusive tax included, inclusive tax not double-charged); 87 in that file, 161 across the six PosScreen suites; `tsc`, `eslint`, scoped-reads (desktop and tablet) and bundle parity clean.

**Remaining risks / follow-ups:** a cart restored from the draft on mount can leave the display blank because display detection resolves after the restore and the show effect's deps do not change again (measured: zero pushes); retail POS never mounts the display hook; the second display line remains an item count.

## Round 221 — a stale OPEN heading hid a door that was already retired (2026-12-24)

**`CURRENCY-DOORS-WITHOUT-A-SESSION-01` was still headed OPEN** while its fix had landed on
2026-12-24 in `6ec8b8d38` (`fix(security): retire the unscoped currency setter and require a session`).
Checked the tree, not the heading: both shells register only the `_scoped` writes
(`apps/desktop-tauri/src/app_builder.rs:124-140`, `apps/mobile-tauri/src/app_builder.rs:129-140`), and
`apps/desktop-tauri/src/commands/currencies.rs:8-13` already explains the retirement and cites this
finding. Heading rewritten to FIXED with the commit and a dated correction.

**Residuals recorded, not repaired.** The unscoped `create_exchange_rate` / `delete_exchange_rate`
fns survive in `apps/desktop-tauri/src/commands/exchange_rates.rs` but are registered nowhere —
`verify-ipc-parity.py` already lists `exchange_rates::create_exchange_rate` as "unreachable and
uncalled (deletion candidate)". Deleting them is a separate, safe cleanup; the door is shut either
way because Tauri exposes only `generate_handler!` entries.

**Lesson.** A register entry is a claim with a date, and this one decayed silently: the fix commit's
own retirement comment cites the finding, so both halves were in the tree while the ledger said OPEN.
Sweeping the OPEN headings against the code is cheap; trusting the heading is how a closed item keeps
consuming attention.

## Round 222 — sweeping the OPEN register for anchors the shell split moved (2026-12-24)

**Mechanical sweep.** Extracted every `### … OPEN` heading's first `.rs:NNN` citations and checked the
file exists and the line is inside the file. Nine of eleven groups were clean; the one that was not is
the UPDR-01 record at `audit-open-findings.md:4781`, whose paragraph still pointed at
`apps/desktop-tauri/src/lib.rs:179` and `apps/mobile-tauri/src/lib.rs:238` — both shells were split into
`app_builder` / `app_setup` / `recovery` modules, so `lib.rs` is 147 and 181 lines now and the line
cannot reach a function there.

**Corrected after re-verifying the claims, not just the paths.** `consume_pending_restore` is at desktop
`apps/desktop-tauri/src/recovery.rs:102` (setup calls it) and tablet `apps/mobile-tauri/src/recovery.rs`
via `app_setup.rs:49`; `prepare_and_launch_update` is at `updater.rs:1283`, not `:463-526`; the
"compiled out unless cfg(test)" note is now the `#[cfg_attr(test, allow(dead_code))]` paragraph at
`lib.rs:46-52`, saying the inverse — `app_setup` is compiled out under `cfg(not(test))`. The entry's
actual claims still hold: `queue_pre_update_restore_candidate` has no caller outside its own tests.
Dated correction note added so the record shows both the drift and the re-check.

**What the sweep found that is NOT drift.** The other OPEN headings cite live lines
(`read_tiers.rs:283-296`, `routes/sales.rs:449`, `pg/sales.rs:651-700`, …) — the register's recent
entries are holding their anchors, and the miss was in a record from 2026-12-10, before the shell split.

## 2026-12-24 — job: the pole display that never heard the first cart

**Problem:** `useCustomerDisplay` pushed to the pole display from an effect depending on `[lines, total, sessionToken]` while the display id arrived asynchronously in a different effect. A cart restored on mount — or any item rung up before the hardware answered — was therefore pushed to no display, and the detection re-render changed nothing, so the display stayed blank until the next line change. Measured at the POS surface with detection held open: `pushes were []`. A store switch could also reuse the previous store's display id.

**Solution:** the show effect reads the `displayId` state and depends on it; detection clears the id at the start of each session. The redundant-push guard still prevents extra writes.

**Commits:** fix(sales) + docs(findings) on branch 0.0.43; nothing pushed.

**Test counts:** 2 hook cases (push after late detection, clear after late detection) and 1 POS integration case with a deferred display list; 151 passed across the display/POS suites; typecheck, eslint and scoped-reads clean.

**Remaining risks / follow-ups:** the POS case only fails if the display list is held open, so a future `Promise.resolve` stub would restore the blind spot; `enabledRef` is dead; retail POS mounts no display hook.

## Round 223 — sweeping the gate handbook's citations, and what a "broken cite" can mean (2026-12-24)

**Sweep.** Path-qualified `.rs`/`.ts`/`.tsx` citations in `docs/operations/agent-gates.md`: 26 found,
13 flagged by a naive resolver. Read each before editing — most flags were the doc *recording* stale
coordinates on purpose (`CRITICAL_PATH_INVARIANTS.md:29,173` → `modules/inventory/src/models.rs:368` is
the dead-ref table's own repaired-note entry; `desktop-tauri/src/lib.rs:1421-1424` sits inside prose
about a deletion that happened *before* the shell split). A sweep that "fixes" those would destroy the
record.

**One live cite had genuinely drifted:** `commands/offline.rs:47,60` for
`enqueue_offline_scoped` / `list_pending_offline_scoped`. The commands are at `:28` and `:41`; the cited
lines now hold `.await` and `.map_err(Into::into)` from the middle of the bodies — the file grew a
locale/menu line above them. Re-anchored to `:28,41`. The rest resolved: `db/loyalty.rs:59` =
`compute_points`; `db/audit.rs:358` = the `write_u64` closure; `scale.rs:31`, `subscription.rs:90`,
`api/subscription.ts:287`, `OverQuotaCard.tsx:94`, `useRestore.ts:143/:148`, `useBackupStatus.ts:140`
all hold their claim.

**Method lesson.** A citation sweep needs three outcomes, not two: current / drifted / deliberately
historical. The third is invisible to a file-exists check and is the one an eager sweep breaks.

## Round 224 — the ADR-74 sweep: two stale anchors and one claim that was simply wrong (2026-12-24)

**Swept the five ADRs written this session** for citations that no longer resolve. ADR-73/75/76/77
flagged only shorthand (`lib.rs:418` is `crates/kasirmu-local-api/src/lib.rs:417-425`; `routes/sales.rs:275`
is `create_sale`; `loyalty.rs:529` is the `POINTS_TO_MINOR_RATIO` multiply) — real cites, resolvable
with their file prefix. ADR-74 was different, and reading each anchor found three problems:

- `PaymentModal.tsx:1730-1760` no longer builds the receipt tenders; that line is a stock-warning
  toast. The tender mapping is `:1807-1815` (`payments: paymentSplits ? paymentSplits.map(...)`).
- `SalesHistoryScreen.tsx:668-700` — `handleReprint` starts at `:674` and the fabricated tender array
  (`method: detail.paymentMethod ?? …`, `amount: detail.total`) is at `:716-724`.
- **A claim, not an anchor:** "Two other screens build reprint arguments from the same detail shape and
  inherit the fabrication" is false at HEAD. `TableManagementScreen` prints a pre-checkout bill
  (`buildPreCheckoutBillReceipt`, no tenders); `RestaurantReceiptsScreen` prints a hardcoded sample
  receipt from settings. `handleReprint` is the only fabricating reprint. Corrected in place with a
  dated note rather than deleted, since the ADR's decision does not depend on the count of screens.

**Why this matters more than a line number.** ADR-74 argues a decision; an inflated consequence list
is the kind of claim a reviewer cannot check quickly and a future implementer would chase. The anchors
were fixed, the false sentence replaced, and the decision itself (reprint reads `payments`, the
adjudication stays the owner's) is unchanged.

**Method.** For a doc I authored, the sweep's right outcome is still "read the cited line" — shorthand
paths are fine when the prefix is in the same clause, but a path that resolves to a *different kind of
code* is a false claim wearing a citation's clothes.

## 2026-12-24 — job: the custom report that asked the next dataset for page two

**Problem:** `CustomReportScreen` carried its `page` cursor into every new query. Paging to 2, then switching dataset (or editing a date) and running, requested `offset: 1000` from rows the new query never had — an empty table, and because the pager only renders for truncated answers, no Prev button to escape with. Measured: `expected 1000 to be +0` on both paths.

**Solution:** a query change resets `page` to 1 (dataset switch and both date inputs), and a new `pageMovedByPagerRef` distinguishes a pager move from that reset so only real paging fetches. The pager now calls `gotoPage`.

**Commits:** fix(reports) + docs(findings) on branch 0.0.43; nothing pushed.

**Test counts:** 3 cases added (baseline paging, dataset reset, date reset) to a suite that had no paging coverage; 24 in the file, 137 across the report suites; typecheck, eslint and scoped-reads clean.

**Remaining risks / follow-ups:** column selection intentionally does not reset the cursor (it changes cells, not rows); a full-but-not-truncated response keeps the pager hidden by the backend contract.

## Round 225 — ADR-76 verified clean, ADR-77's anchors moved by the file's own growth (2026-12-24)

**ADR-76 re-checked claim by claim**: `POINTS_TO_MINOR_RATIO = 1` (`loyalty.rs:25`), the
`discount_minor > sale_total_minor` guard (`:527-533`), the pinned cross-currency test
`redeem_points_note_uses_sale_currency_exponent` (`loyalty_tests.rs:187`), and `loyalty_accounts`
without a currency column (`20260813_init.sql:300-308`) — all as the memo states. The worked example
(IDR 1,000,000 → USD 10,000) is reachable only when the target sale's total is that large because the
guard compares minor units; the mismatch it illustrates (points carry no denomination) is still the
defect, so the memo stands.

**ADR-77's anchors had drifted inside the same file**: the breakdown query is `shifts.rs:524-534` with
`GROUP BY p.method` at `:531`, and `ShiftPaymentBreakdown` is `:725-734` — both were cited 60-80 lines
earlier (`:443-464`, `:652-659`), at lines that now hold the open-shift SELECT and the report
construction. Corrected in place; the claims themselves (no currency on the struct; the query groups by
method alone) are unchanged and true. `payments.currency` at `init.sql:369` confirmed, so D2's "no
schema change" premise holds.

**Pattern.** Shorthand `file:line` cites inside a growing file decay silently, and the sweep only
catches them when the cited line reads as a *different* statement — which is exactly the check worth
running on decision memos, since their premises become the owner's ruling.

## Round 226 — a parity pin for ADR-73 D1/D4 on the bridge door (2026-12-24)

ADR-73 D4 asks for a parity pin showing both doors agree on what `sales.payment_method` means for a
split sale. The bridge half already behaved correctly (`PaymentKind::Split` when splits are non-empty,
`checkout.rs:944-949`), but nothing pinned it: `a_split_tender_records_one_payment_row_per_method` checked
the `payments` rows and never the header.

**Added** to that test: `SELECT COALESCE(payment_method,'') FROM sales` for the settled sale must read
`"split"`, with the failure message naming D1 ("the marker, not the first tender's rail"). Green;
`cargo test -p kasirmu-bridge --lib a_split_tender_records_one_payment_row_per_method` → 1 passed.
The pin is a regression guard, not a Red: the behaviour predates it, and the ADR's ruling (marker vs
dominant rail) is still the owner's call — if the ruling changes, this pin must change with it, which is
the point of writing it as an explicit marker assertion rather than a by-product.

**Also this round.** E2E stayed deferred: 31 dirty entries, including the E2E server's own build context
(`apps/desktop-tauri/src`, `apps/mobile-tauri/src/commands`, `crates/kasirmu-api/src`). The stale-image
guard would refuse, and forcing a build over three lanes' in-flight edits would certify nothing.

## 2026-12-24 — job: the zero-priced line no price could satisfy

**Problem:** `PriceOverrideModal` bounded the new price by `current * 10`. For a catalog price of 0 — legal, the core refuses only negatives — that ceiling is 0, while the same modal refuses a new price of 0. The two rules left no possible amount, so a manager could not price the line. Measured red: typing 5.00 and pressing Next kept the modal on the price step with "Maximum allowed is $ 0.00".

**Solution:** the ceiling is applied only when the current price is positive; with no reference price the manager PIN is the control. Real prices keep the 10x typo guard.

**Commits:** fix(sales) + docs(findings) on branch 0.0.43; nothing pushed.

**Test counts:** 2 cases in `PriceOverridePriceStep.test.tsx` (typed amount reaches the manager step, untouched zero still disables Next); 52 across the six override suites, 489 across POS/compliance; typecheck, eslint and scoped-reads clean.

**Remaining risks / follow-ups:** the mount alert for a zero-priced line still says "Price must be greater than 0" (about the prefilled field); the 10x ceiling remains a typo guard, not a policy.

## Round 227 — the gate census and the three step counts that are all true (2026-12-24)

`python3.12 scripts/verify/verify-gate-completeness.py` → **OK**, exit 0: 12 classified steps (decision
rows or branch alternates), 131 CI-block gates checked against the workflows, 14 `self_test` commands,
10 gate fields / 2 `runners.*` / 4 `ci.*` vocabulary — "every check.sh step is named by a gates.json
runner label, or classified without one".

**Three numbers, all correct in their own tense** — this is the 3-state rule again, applied to a count:
`agents`-era records and `todo-optimize-crates-part-6.md` say **218** (the matrix as measured then);
`docs/operations/freeze-declaration-0.0.42.md:5,44` says **230**, explicitly "the live census reports"
at its dated stamp; the plan says **246** measured 2026-12-24 and its runs (CHECK_FROM chains) agree.
None is a stale claim that should be rewritten: the declaration is a frozen record of 2026-12-21, and
overwriting it with 246 would destroy the record the freeze rests on. What would be wrong is a *current*
doc asserting 230 — a grep for "230 steps" finds only the declaration and the audit that quotes it.

**State.** E2E still deferred (tree dirty); §3.6 rulings pending; core 4037 + bridge pin green;
matrix certified as a step-sequence at 246 earlier today.

## Round 228 — the LAN peer-auth entry cited a dispatch path that no longer exists (2026-12-24)

`LAN-PEER-NOT-AUTHENTICATED-01` said "any line starting with `kds.` / `table.` / `crdt.` is
dispatched verbatim (`peer.rs:501-505`)". At HEAD those lines are the device-drain loop, and dispatch
has moved: `is_uplink_line` (`crates/kasirmu-lan/src/peer.rs:138-142`) tests the JSON event-tag prefixes,
and the two dispatch points are `:353-355` / `:431-433`. The re-anchored entry says exactly that, plus
the desktop re-broadcast range (`setup_lan.rs:157-162`) and the lease-release call (`table_sync.rs:182`).

**The property survives the re-anchoring** — which is the point of fixed citations: `is_uplink_line`
tests only the tag, never the sender; `terminal_id` is still self-declared; the loopback bind still
accepts plain peers without a PSK. So the entry stays OPEN with a corrected mechanism cite rather than
being closed by drift. The legacy cleartext hello (`peer.rs` around `:218-235`) and the cleartext PSK
(`:32`) were re-read and remain as recorded.

## Round 229 — ADR-78 proposes the receiving-side ledger for merged stock deltas (2026-12-24)

The register's `SYNC-DELTA-NO-EFFECT-KEY-01` records both the defect and the refuted fix (a deterministic
merge id breaks `crdt_merge_mints_a_fresh_winner_id_each_call`). What it lacked was the design that
replaces the refuted one; `docs/decisions/2026-12-24-adr78-stock-delta-effect-keys.md` now carries it as
**PROPOSED**:

- **A (recommended)** — a *payload-hash effect key*: `stock-merge:<sku>:<sha256(canonical merged deltas)>`.
  Redelivery dedupes by effect, not by id; genuine re-merges (a different union) get a new key; the winner
  id stays fresh, so the pin is untouched. Receiving-side only — no wire, no schema.
- **C (follow-up)** — per-origin sequence watermarks defeat redelivery of any old delta, but change the
  wire contract on both shells.
- **B (post-freeze)** — a mutation-id ledger is correct and general, and is exactly what the freeze
  forbids.

Verification named in the ADR: a merged delta delivered twice under different ids must leave the net
unchanged on the second apply; disabling the payload key doubles it (`left: 2×, right: 1×`).

**Checked while drafting:** the anchors hold — `remote_effect_key` None for `stock.adjusted`
(`appliers.rs:592`), relative apply (`queue.rs:431`), fresh merge id (`conflict.rs:291`), the pin
(`conflict_proptests.rs:355-361`).

**Also verified this round:** `SYNC-APPLY-IGNORES-ITEM-TENANT-01` is accurate as recorded — the PG/HTTP
pull paths quarantine foreign-tenant items and the applier itself still has no tenant check
(`queue.rs:300`, `pg_transport.rs:874`, `products_stock_query.rs:48,393` with `ON CONFLICT (tenant_id, sku)
DO NOTHING` omitting `tenant_id`); `SYNC-DELTA-NO-EFFECT-KEY-01`'s refutation section is accurate.

## Round 230 — the decision queue gains its twelfth row, and the index generator's own guards are green (2026-12-24)

ADR-78 was written outside the plan's decision queue; a memo the owner is never shown is archaeology.
The plan's §3.6 table now carries **"Merged stock deltas"** (ask: payload-hash dedupe now or a
mutation-id ledger post-freeze; recommendation: the payload key, receiving-side only) between the
topology row and the ratchet row, and the note below the table reads "twelve memos" to match.

**Also this round**: the two guards around the tool I used to land ADR-78 both pass —
`bash scripts/tests/test-records-index-escaping.sh` → `passed=7 failed=0 red_reproduced=1` (the red
half proves the escaping guard still catches a hostile filename), and
`node --test scripts/__tests__/generate-records-index.test.mjs` → all pass, 0 cancelled/skipped/todo.

**State**: twelve rulings owed (ADR-73…78 plus six register rows); ADR-78's row is the only one whose
memo was written after the queue, and it is the only one whose recommendation needs no wire change.

## 2026-12-24 — job: the count sheet that turned a cleared field into a written-off shelf

**Problem:** Both stock-count surfaces read an emptied counted-quantity field as the
number 0 and wrote it (`StockCountDetail.tsx:403-409`,
`WarehouseCountFlow.tsx:373`'s `parseInt(e.target.value, 10) || 0`). "Counted 0" is a
fact about the shelf, and `complete_stock_count` adjusts by `counted - expected`, so a
field cleared to retype a number queued a shrink of the entire expected quantity. The
bridge already models the honest value: `counted_qty` is an `Option`, and the core's
complete loop skips only the NULL case.

**Solution:** An empty field now sends `countedQty: null` from both inputs, the two
handlers take `number | null`, and the warehouse handler sanitises with
`Number.isInteger` instead of `parseInt` (which had also truncated fractions).
`WarehouseCountFlow` gained its first test file, wired against mocked
`@/api/inventoryCounts` / `@/api/products` and driving the real input through the count
picker; the StockCountDetail module mock now forwards its arguments so a write assertion can
see the payload.

**Commits:** cafe3f2f4 fix(inventory), ce1502285 test(inventory), and this documentation
commit.

**Test counts:** 19 across the two count suites; 26 with StockCountsFlow,
warehouseShellSplit and screenExtraction; 3 in warehouseConsole*; typecheck and eslint
clean; verify-scoped-reads clean for desktop and tablet.

**Remaining risks / follow-ups:** Both inputs are still `type="number"` (a grouped or
decimal keystroke is dropped with no explanation), and nothing in either row list marks a
line as "uncounted" versus counted-zero, so the operator reads the blank as an absence
rather than a state. The stock-count round trip is otherwise now pinned end to end.

## Round 231 — two more LAN cites re-anchored; the cleartext branch is still the one to fix (2026-12-24)

The previous round re-anchored `LAN-PEER-NOT-AUTHENTICATED-01`; its two companions had drifted the same
way, inside the same file growth:

- `LAN-STATIC-KEY-DERIVED-FROM-PSK-01` cited `noise.rs:49-51` for the static-key derivation; the function
  is `noise_static_secret` at **`noise.rs:98-100`** (`Sha256("oz-pos-lan-static|{psk}")`). The property —
  one identity per PSK, so the handshake proves "knows the PSK", not "is the responder" — is unchanged,
  and `client.rs` still accepts whatever completes the handshake (`:187` onward).
- `LAN-CLEARTEXT-HELLO-STILL-ACCEPTED-01` cited `peer.rs:202-221`; the legacy branch is the `b'{'` arm at
  **`:221-247`** (accepted with a debug line at `:247`). The comment at `:32` still says the PSK travels
  in cleartext inside the hello JSON, so the entry's "one sniffed connection yields the PSK" stands.

**Why these were missed the first time.** The sweep covered the entries I had just touched; these two
were adjacent but not reviewed. The three-state habit says fix the pair you are standing next to, not
the pair you opened the file for — the second round of the same file cost one read.

## Round 232 — the API-write entries verified claim by claim; one twin cite moved (2026-12-24)

`API-SALE-WRITE-NO-PERMISSION-01` and its three siblings were re-read against the tree:

- `create_sale` (`crates/kasirmu-api/src/routes/sales.rs:275`) still takes `Extension<ApiTokenClaims>`
  and never reads `claims.permissions`; the price is still the caller's (`:322`). **True.**
- The gate is still `read_tiers.rs:270-274` (legacy `permissions: None` passes) and `:283-296` (a scoped
  token is refused `insufficient_scope` for any non-GET except the terminal memo channel). **True.**
- The IPC twin's gate had moved: `SALES_PROCESS` is required at `checkout.rs:473` (`complete_sale_scoped`;
  `:776` is the resolved-shortfalls twin), not `:454`, which now closes the prior match arm. Re-anchored,
  and the `SALES_OVERRIDE_PRICE` cite (`cart.rs:320`) and `SALES_VOID`/`TOPOLOGY_WRITE` twins re-checked
  green.
- `API-SALE-VOID-SKIPS-REVERSALS-01` remains FIXED (voided refused 422 with the audited path named);
  its own anchor `sales_crud.rs:872` still holds.

**State**: no new defect; the four entries' mechanism claims hold and one cite was repaired. The ruling
that closes them is still ADR-75.

## Round 200 — the paper could not reach its own total (2026-12-24)

**Found.** The UI has sent `discount`, `tip` and `serviceCharge` on every receipt and bill since
round 66. `PrintSalesReceiptArgs` had no field for any of them, so the bridge dropped all three and
the paper printed SUBTOTAL / TAX / TOTAL — a discounted, tipped or service-charged sale handed the
customer a slip whose printed rows could not add up.

**Fix.** The rows exist end to end now: HAL `SalesReceipt` carries the three fields and prints them in
till order (SUBTOTAL, DISCOUNT(−), TAX, SERVICE, TIP, TOTAL); the bridge and the tablet forward them;
the UI type declares them. Nothing new was computed — the values were already on the wire.

**Evidence.** Four tests (two HAL print-order, two bridge pass-through), HAL 452, bridge 1,674, `tsc`
clean, UI receipt suites 97.

**Lesson.** The print-order test found its own trap: `TOTAL:` is a substring of `SUBTOTAL:`, so
`find("TOTAL:")` returns the subtotal row — use the last match.

## Round 233 — the plan-citation sweep flags a historical plan, and that is the correct verdict (2026-12-24)

`python3.12 .agents/scripts/verify-plan-citations.py` reports three STALE rows, all in
`docs/plans/_active/done-todo-refactor-oz-pos-app-agents-3.md`: `crates/oz-bridge`,
`scripts/retire-legacy-commands.py`, `scripts/verify-ipc-parity.py`. All three existed when that plan was
written — `oz-bridge` became `kasirmu-bridge` in the rebrand, and both scripts moved under
`scripts/verify/`. The file is a **done**-prefixed historical record of the rebrand; rewriting its paths
to today's names would make the record say the refactor always referred to crates that did not exist when
it ran.

**The 3-state rule, applied to a plan that is already archived:** a historical `file:path` is correct in
its own tense. The tool's own footer says it well — "existence only. A path can be present and the
sentence about it still wrong" — so a STALE hit on an archived record is information, not a defect. What
would be a defect is a *current* plan row citing a moved path; the sweep found none (`_active` open rows
resolved clean).

## Round 234 — six active plans swept: no open row asserts a missing path (2026-12-24)

`verify-plan-citations.py` per plan, this time by name: `todo-optimize-crates-part-6.md` 0 open rows;
`todo-open-findings-decisions.md` 0; `todo-beta-testing-january-2027.md` 3 open rows, 0 path citations;
`plan-docs-system-and-budget.md` 3 open rows, 0 path citations; `plan-freeze-window-0.0.42.md` 0 open rows
(the plan tracks its work in §3.x tables, not checkbox rows, so the row-based checker sees nothing — a
coverage limit worth naming rather than reading as "clean"); `manager-codebase-review-checklist.md` was
not re-swept this round (its own row model is the one C-rows above).

**Net**: the only STALE rows in the corpus are the three historical ones in the archived
`done-todo-refactor-oz-pos-app-agents-3.md` (previous journal). No active plan asserts a path that is
absent today. The checker's own note is the honest caveat: "rows that cite no backticked path contribute
nothing here, so a clean run is not a clean ledger."

## Round 235 — two continuous-run attempts: my own fmt debt first, then a committed clippy red (2026-12-24)

**Attempt 1** (`bash scripts/check.sh`, full): stopped at step 10 — **cargo fmt failed on my own**
`crates/kasirmu-core/src/db/sales_checkout.rs:472`, the split-marker guard from the fix commit, which I had
never rustfmt'd. Fixed in place (`style(sales): rustfmt the split-marker guard`), pin re-run green.

**Attempt 2** (full again): step 10 now fails on `crates/kasirmu-core/src/timezone.rs:107` — a **lane's
uncommitted WIP** whose match arm exceeds the width. Formatting a foreign WIP is a chore, not a repair;
recorded, not touched.

**Attempt 3** (`CHECK_FROM=11`): step 11 clippy fails with eleven errors in `timezone.rs` (same WIP) and
**one committed one**: `crates/kasirmu-core/src/db/refunds_tests.rs:3110` used `"0"` where a char pattern is
required (`clippy::single-char-pattern`, `-D warnings`) — committed, not WIP, so it is a HEAD break of
exactly the class round 166 fixed. Repaired to `'0'` (behaviour identical), `cargo check -p kasirmu-core`
green, committed `style(test): use a char literal in the refund refusal assertion`.

**What this round actually certified:** the matrix is not yet continuously runnable in this checkout, and
the reason is a queue of small, real debts rather than one blocker — my own formatting, one lane's WIP, one
committed lint. Each attempt retired one item; the remaining known stopper is the `timezone.rs` WIP.

## 2026-12-24 — job: the repayment button that refused without saying so

**Problem:** `KasbonSettlementModal.handlePaymentSubmit` returned early for an unreadable
amount and again for an amount above the balance, with no message, no invalid marking and an
enabled Confirm Payment button. The cashier could not distinguish a refusal from a hung
screen, and the balance ceiling — the one figure that explains the refusal — was never shown.

**Solution:** A `payError` line now names both refusals, interpolating the formatted balance
for the over-payment case; the amount input carries `aria-invalid`/`aria-describedby` while
it holds and clears on edit. New FTL keys in both bundles plus a `.kasbon-pay-error` rule.

**Commits:** fa21c819d fix(customers), 9fc92567d test(customers), and this documentation
commit.

**Test counts:** 11 in the kasbon suite (2 new, both red first with "Unable to find
role=alert"), 487 across the kasbon/CustomerManagement/noMinorUnitsInUxCompliance sweep;
typecheck and eslint clean; bundle parity 0 missing keys; verify-scoped-reads clean for
desktop.

**Remaining risks / follow-ups:** The prefilled amount is still an unformatted digit string
(`String(balance / 10 ** exp)`), so the field does not read like the money row it came from;
the note area still has no place to record what remains owed before the write.

## Round 201 — one timezone string, two meanings (2026-12-24)

**Found.** The email scheduler carried its own hard-coded zone table while every report query resolved
zones through `crate::timezone`. A saved `Asia/Bangkok` meant +07:00 to the bucketing SQL and +00:00 to
the scheduler, so a +07 merchant ticking at their own midnight on 1 January computed December and
claimed a monthly slot that had already shipped — the January report was skipped, not late. The ISO
spelling `+07:00` had the same split.

**Fix.** One resolver. `crate::timezone::resolve_offset` accepts `±HH:MM`, `UTC±N`, `UTC`/`GMT`, and a
known IANA name, returning `None` for what it cannot resolve so the scheduler can still warn. The
scheduler delegates to it, and the zone table was widened to the union of both engines' former lists
(Bangkok, Ho Chi Minh, Kolkata at +05:30, the European and American zones the scheduler knew).

**Evidence.** Three new core tests (every accepted spelling, unknown ⇒ `None` not UTC, every listed zone
resolves through the shared table), core 4,040 green; the two cloud pins that asserted the defect were
inverted as their own comments instructed, cloud bin 460 green.

**Owner decision still open.** DST is approximated at standard offset. `chrono-tz` would resolve it
correctly; that is a dependency decision, not a bug fix.


## 2026-12-24 — job: the credit ceiling that guessed its currency

**Problem:** `CreditFacilityCard` converts a typed ceiling with the store currency's
exponent but starts at `'IDR'` (exp 0). When `getDefaultCurrencyScoped` failed, the catch
kept IDR while claiming a "2-decimal default", so a USD store showed the raw minor count and
a typed 1000 saved 1000 minor — a $10 ceiling for an operator who meant $1,000. The field
named no currency either, so nothing on screen could have caught it.

**Solution:** a `currencyUnreadable` flag records a FAILED read; it disables the ceiling,
renders a hint saying why, and makes Save refuse with its own named message before any
parsing. On success the field names its unit (`Entered in { $currency }`). The false
"2-decimal default" comment is gone.

**Commits:** f4d154986 fix(settings), 6adedd532 test(settings), and this documentation
commit.

**Test counts:** 13 across CreditFacilityCard + creditRailWithheld (2 new cases, red proven
against the pre-fix file: `expected false to be true` and a missing
`credit-limit-currency` testid); typecheck and eslint clean; bundle parity 0 missing;
verify-scoped-reads clean for desktop.

**Remaining risks / follow-ups:** The ceiling is still advisory by design (no sale-time
consumer), and the currency refusal now precedes the reminder-interval validation — fine
while the whole save is held, worth revisiting if the three keys ever save independently.

## 2026-12-24 — job: the gift card that credited a double tap twice

**Problem:** `GiftCardsScreen`'s `Confirm Top-Up` had no in-flight guard, and the command behind it (`top_up_gift_card`) increments the stored balance rather than setting it. A double tap therefore credited the card twice with no way to tell it had happened from the UI.

**Solution:** a synchronous `topUpPendingRef` taken after the input refusals and released in `finally`, plus a `topUpBusy` state that drives `loading`/`disabled` on the button. Tests hold the API on a deferred promise and click twice, asserting exactly one write.

**Commits:** `68682028a` fix(gift-cards).

**Test counts:** 26 in `GiftCardsScreen.test.tsx`, 68 across the four gift-card suites; `tsc`/eslint clean, `verify-scoped-reads` clean for desktop.

**Remaining risks / follow-ups:** `VendorBillsScreen`'s three money handlers still lack the synchronous refs their Kasbon sibling has (recorded earlier).

## Round 202 — a transfer that moved nothing still wrote a movement (2026-12-24)

**Found.** `create_transfer` accepted the same location on both ends. Send deducted that shelf, receive
credited it back, stock unchanged — but the transfer got a number and the movements ledger got two rows, so
a report showed stock moving between warehouses that are the same warehouse.

**Fix.** Refuse it, but only when both ends are explicitly named. `None`/`None` maps to the canonical
default on both sides and older callers rely on that; refusing it would be a behaviour change wearing a
guard's clothes. The guard therefore fires on the reachable case — an operator picking the same location
twice — and leaves the legacy default alone.

**Evidence.** `a_transfer_between_one_location_and_itself_is_refused`: red with the guard neutralised
(`unwrap_err` got an `Ok`), green with it; `db::stock_transfers` 48 passed. The test also had to seed real
`inventory_locations` rows — the FK refuses a bogus pair before the guard runs, which is how the first
attempt failed.

## Round 203 — a gift card that never paid, on a sale that said it did (2026-12-24)

**Found.** Redemption runs after the sale commits, and its failure became a warning toast: "deduct the card
balance manually". A frozen card therefore left a completed sale, printed paper, and a card nobody had
touched — reconciled by hand, or not at all.

**Fix.** The only compensation left after a commit is a void, so that is what happens now: `voidSaleScoped`
reverses the sale, and the toast says it. The decision lives in a tiny module
(`payment/giftCardFailure.ts`) so it is testable without driving the whole modal, and it returns the Fluent id
of the message to show — including the case where the void ALSO fails, where the old manual-deduct wording
remains the honest one.

**Evidence.** Two helper tests (void invoked with sale id + reason; fallback wording on a throwing void),
PaymentModal 230 green, tsc + ESLint clean, FTL dedupe and bundle parity clean.

**Not done, deliberately.** The structural fix is a debit inside the settlement transaction. That is a design
change (`redeem_gift_card_in_tx` + a gift-card tender in `CompleteSaleArgs`), recorded in the finding, not
half-built here.


## 2026-12-24 — job: the vendor bill that was paid twice by a double tap

**Problem:** `VendorBillsScreen`'s three money writers (disburse payment, save bill, confirm write-off) each began with a React state flag, which is only visible to the *next* render. Two taps dispatched inside one act reached each IPC twice: two supplier payments, two payable rows, or a write-off plus a failure toast for a success.

**Solution:** synchronous `payPendingRef` / `addPendingRef` / `writeOffPendingRef` guards taken before the first await and released in `finally`. Tests hold each API on a deferred promise and tap twice, asserting one dispatch; red proven against the pre-fix file from `git show HEAD:`.

**Commits:** `4077be7b4` fix(purchasing).

**Test counts:** 12 in `VendorBillsScreen.test.tsx`, 481 across the purchasing sweep plus the UX-compliance walker; tsc/eslint clean; `verify-scoped-reads` clean for desktop and tablet.

**Remaining risks / follow-ups:** the round-51 note that judged this unreachable because 'the Button disables' is superseded — the disabled attribute lands on the next render, so it never saw the second tap. The rest of the additive money writers (PaymentModal complete, ReceivePoModal receive, PurchaseOrderForm save, retail tenders) still need the same measurement.

## 2026-12-24 — job: the card terminal that charged a double tap twice

**Problem:** `useEdcTenderPhase.handleTerminalPay` relied on the card panel's `disabled` attribute, which is React state and therefore one render late. Two taps inside that window dispatched `edcSale` twice — two charges on a physical terminal for one sale.

**Solution:** a synchronous `payPendingRef` taken before the first await, released in `finally` so a declined card stays retryable. Red proven with a deferred `edcSale` and two dispatches in one `act`.

**Commits:** `a58fda77a` fix(payment).

**Test counts:** 18 in the two EDC hook suites, 96 across the payment sweep; `tsc`/eslint clean; `verify-scoped-reads` clean for desktop.

**Remaining risks / follow-ups:** QRIS Auto's Dynamic QR Pay still has no latch (shared idempotency key expected to dedupe — unmeasured). Warehouse `completeSend` lacks a guard but is unreachable until the destination picker ships.

## 2026-12-24 — job: the kiosk and the QRIS auto tender that ran their start twice

**Problem:** the double-submit sweep reached the last two additive starters. `KioskScreen.processOrder` and `useAutoQr.handleDynamicQrPay` both guarded on React state (`processingOrder`, the panel's `disabled`) and both begin by CREATING something: the kiosk a cart and a sale, the QRIS auto a pending sale. Two taps inside the first await therefore created two of each; for the kiosk that is two orders with two stock deductions and two kitchen tickets, and for QRIS auto it is a phantom pending sale behind a charge the gateway correctly deduped.

**Solution:** synchronous refs (`orderingRef` in the kiosk, reset by `endSession` and released under `sessionIsCurrent()`; `startingRef` in the hook, released in `finally` so a failed charge stays retryable). Each is pinned by a deferred-promise test that dispatches twice inside one `act` and asserts one create.

**Commits:** `055aa0869` fix(kiosk), `c0b78c664` fix(payment).

**Test counts:** 22 in `KioskScreen.test.tsx` (28 with the two kiosk siblings), 16 across the auto-QR suites, 95 with `PaymentModalSaleFlow` and `PaymentModalSplitTenderCurrency`; `tsc`/eslint clean; `verify-scoped-reads` clean for desktop.

**Remaining risks / follow-ups:** the kiosk still sends no `attemptId`, so a retried-after-timeout order is a new sale; QRIS auto's confirm/cancel paths stay unlatched by design (idempotent downstream). This closes the measured additive-starter class: every remaining `await *Scoped(` handler either holds a ref or is refused/ideduped by the core.

## 2026-12-24 — job: give the kiosk the retry id the backend has always understood

**Problem:** round 85 latched the kiosk's double TAP, and its comment listed the remaining hole: the kiosk sent no `attemptId`, so a retry after a lost response — the flow where the cart stays on screen and the customer taps again — committed a second sale. `complete_sale_scoped` has carried `attemptId` since COR-7 precisely so that retry answers with the original receipt; the kiosk was the last additive call site not using it.

**Solution:** one lazy UUID per order attempt, rotated on commit and at the session boundary, sent as `attemptId`. Pinned by three kiosk cases (id present, retry reuses it, next customer does not).

**Detector:** new `moneyWriteReentryGuard.test.ts` walker — every file that calls a curated list of value-crediting commands must take a synchronous latch, proven against the real pre-round-83 VendorBillsScreen shape.

**Commits:** `e8ff50ed0` fix(kiosk), `012b4e612` test(ui).

**Test counts:** 25 in `KioskScreen.test.tsx` (31 with `KioskPayableTotal` + `KioskScreen.idleRace`), 5 in the walker; `tsc`/eslint clean; `verify-scoped-reads` clean for desktop.

**Remaining risks / follow-ups:** the replay contract itself is verified by reading `crates/kasirmu-bridge/src/pos/checkout.rs` + `db/sales.rs`, not by an end-to-end retry; the walker's command list is curated, so a new crediting command is only graded once it is added there.

## 2026-12-24 — round 56: `file:` URI `mode=memory` stores refused; URI parent dir fixed

`CLI-DB-URI-MEMORY-01`: `open_db`'s vanishing-store guard matched only `file::memory:`
and a bare `file:`, so `--db 'file:x.db?mode=memory' migrate` / `init-db` exited 0 with
"applied 84 migration(s)" and created no file (same for `file::memory:?cache=shared`,
`file:?cache=shared`, `file:x.db?mode=mem%6fry`, cache-shared combinations). Now a
`file:` URI is parsed with percent-decoding: empty/`:memory:` path or `mode=memory` in the
query is refused up front, and after opening, `PRAGMA database_list` must report a
non-empty main file. Also `CLI-DB-URI-PARENT-01`: the missing-parent `create_dir_all` ran
on `Path::new("file:/abs/…").parent()`, creating a literal `file:` directory tree in the
cwd and then failing to open; the decoded URI path's parent is created now. Tests:
extended `open_db_refuses_a_path_that_names_no_file` (7 URI spellings), new
`open_db_refuses_uri_memory_paths_without_creating_anything` and
`open_db_creates_the_parent_of_a_file_uri_database`; CLI `--lib` 285 passed, clippy and
rustfmt clean, binary probes confirmed (all five URI forms exit 1, no files; URI parent
opens at the real path).

