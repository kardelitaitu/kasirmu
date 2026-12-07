## 1. Scope

**In scope**

- `ui/src/features/restaurant/**` — sidebar, menu, and the four settings screens.
- `ui/src/features/settings/workspace-cards/WorkspaceRestaurantPosSettings.tsx` and
  the `WorkspaceSettingsModal` that mounts it on both shells.
- `ui/src/features/sales/PosScreen.tsx` + `components/CartPanel.tsx` where those
  settings are consumed.
- `ui/src/utils/interaction.ts` (sound/vibration prefs).
- Shell registration/parity for the commands these screens call.

**Out of scope**

- KDS routing semantics, table/floor-plan CRUD, payment-rail math (separate lanes).
- Anything requiring a push, a branch, or a version bump (§0 of AGENTS.md).
- Retail POS (`RetailPosScreen`) except where a shared component is the defect.

---

## 2. Findings

Severity is about **merchant-visible reliability**, not code smell.

### F1 — Seven restaurant toggles persist a key nothing reads (HIGH)

`RestaurantSettingsScreen` writes eleven `restaurant.*` keys on Save
(`RestaurantSettingsScreen.tsx:306-319`). A repo-wide search for readers of each key
returns **only the settings screen itself** for seven of them:

| Key | Written at | Reader |
|---|---|---|
| `restaurant.table_number` | :308 | **none** (PosScreen reads `receipt.showTableNumber`, :742-746) |
| `restaurant.customer_name` | :309 | **none** |
| `restaurant.guest_count` | :310 | **none** |
| `restaurant.hold_order` | :312 | **none** |
| `restaurant.save_tab` | :313 | **none** |
| `restaurant.auto_print_kitchen` | :315 | **none** |
| `restaurant.sound_chime` | :316 | **none** |

Evidence: `tools.grep 'restaurant\\.(table_number|customer_name|guest_count|hold_order|save_tab|auto_print_kitchen|sound_chime)'`
over `ui/src` returns hits only in `RestaurantSettingsScreen.tsx` (plus the two keys
PosScreen *does* read — see F2). The controls render, toggle, persist and reload
faithfully, so the operator has no signal that turning "Hold Order" off changes
nothing.

**Impact:** a merchant disables auto-print, sound chime or hold-order, sees the
switch stay off across restarts, and the behaviour never changes.

### F2 — Two toggles are overridden by a hardcoded workspace check (HIGH)

`CartPanel` gates both order-type and table-number on
`(setting || activeWorkspace === 'restaurant-pos')`
(`CartPanel.tsx:612` and `:655`). On the restaurant workspace the left operand is
irrelevant — the controls always render. The settings that are *supposed* to gate
them therefore cannot turn them off on the one workspace they exist for.

- `restaurant.order_type_prompt` is read by `PosScreen.tsx:783-797` and threaded to
  the panel, then discarded by the `||` at `:612`.
- `receipt.showTableNumber` is read by `PosScreen.tsx:738-754` and discarded by the
  same `||` at `:655`.

**Impact:** two live-looking toggles ("Table Number", "Order Type Selection") are
inert on restaurant POS.

### F3 — Split brain: two editors, one key, two storage models (HIGH)

`restaurant.course_firing` is written by **both** settings surfaces:

- `RestaurantSettingsScreen.tsx:314` (sidebar Settings) via `setSettingsScoped`.
- `WorkspaceRestaurantPosSettings.tsx:117` (F10 card) via `setSettingsScoped`.

They also disagree about table management: the sidebar screen writes
`restaurant.table_number` **and** mirrors `receipt.showTableNumber`
(`:326-339`), while the F10 card writes only `receipt.showTableNumber`
(`WorkspaceRestaurantPosSettings.tsx:103-114`). A merchant who turns table
management on in the F10 modal and off in the sidebar screen (or vice versa) gets a
state that depends on which screen saved last, with no reconciliation.

### F4 — A failed settings read renders defaults as saved values (HIGH — data loss)

`RestaurantSettingsScreen` loads all eleven keys with a per-key
`.catch(() => null)` (`:180-190`) and a `getReceiptSettingsScoped(...).catch(() => null)`
(`:191`). A transport failure is then indistinguishable from "key never written":

```ts
const resolvedHoldOrder =
  holdOrderRaw !== null ? holdOrderRaw === 'true' : DEFAULT_RESTAURANT_SETTINGS.holdOrder;
```

`:206-223` resolves every failure to the hardcoded default, and `:237-249` seeds
`originalsRef` from those defaults — so `dirty` (`:267-296`) reads **false**. The
operator sees a clean screen showing defaults; pressing Save writes those defaults
over the real stored values. The `catch` at `:251` only fires if `Promise.all`
itself rejects, which the per-key catches have already prevented.

The same shape exists in `WorkspaceRestaurantPosSettings.tsx:85-88`: a failed
`getSettingScoped` seeds `courseFiring: false` and marks the card clean.

**Impact:** a transient IPC failure during load silently offers to erase a
merchant's restaurant configuration.

### F5 — Partial-write save has no rollback and reports a generic failure (MEDIUM)

`WorkspaceRestaurantPosSettings.handleSave` fires three independent writes in
`Promise.all` (`:99-124`) and, on any rejection, shows
`settings-save-error` and leaves `originalsRef` untouched (`:133-137`). If
`setReceiptSettingsScoped` commits and `setSettingsScoped` fails, half the change
landed while the UI reports total failure and still shows dirty. The operator
retries and double-applies the half that succeeded.

`RestaurantSettingsScreen` has the same shape at `:299-341` with two extra side
effects that are not awaited with the write: `setInteractionSoundEnabled` /
`setInteractionVibrationEnabled` (`:323-324`) mutate localStorage **before** the DB
write resolves, so a rejected save leaves local and remote disagreeing.

**A THIRD instance, found in round 4:** `RestaurantReceiptsScreen` wrote its whole
localStorage cache (`resto_rcpt_*`, 14 keys) at `:1010-1028`, **before**
`await Promise.all(tasks)` at `:1030`. A rejected save therefore advanced the cache
while the DB kept the old values, and the next mount rendered the un-persisted edit
as saved. Fixed in `f0a2a8b25`.

**What the third instance says about the finding:** F5 was filed as two sites and
was actually three. All three are the same mistake — mutating a client-side mirror
before the durable write resolves — which suggests the pattern, not the file, is
the thing to watch for.

**The pattern is now guarded.** `ui/src/__tests__/mirrorBeforeAwait.test.ts` scans
production source for a `localStorage.setItem` that precedes a durable write in the
same function, and asserts there are none. **Verified zero across `ui/src`** on
2026-10-09.

**Building that guard took FOUR wrong detectors, and the lesson is the useful
part.** Each wrong version passed its own self-tests and was caught only by
reintroducing the real bug:

| Version | Why it was wrong | How it was caught |
|---|---|---|
| 1. brace depth | netted to zero across the mirror's own `try { }` | kill-test |
| 2. depth + transparent try/catch | same reason | kill-test |
| 3. "any await in the function" | 14 false positives — a later `await new Promise(setTimeout)` UI delay is an await, not a write | clean-tree run |
| 4. `await …Scoped(` / `.save(` | missed this very file: the durable calls are `tasks.push(setReceiptSettingsScoped(...))`, and the only awaited line is `await Promise.all(tasks)` | kill-test |
| 5. **`await Promise.all(tasks)` OR a direct scoped/save call** | correct on both the clean tree and the reintroduced bug | — |

**The transferable rule:** a test written before the fix proves nothing until it
has been shown to FAIL against the bug. Versions 1, 2 and 4 all passed on a clean
tree AND on the bug — the exact vacuous state. Only running the detector against a
deliberately reintroduced defect distinguishes a real guard from a comforting one.

### F6 — Interaction prefs are stored twice and only the local copy is honoured (MEDIUM)

`RestaurantSettingsScreen` persists `restaurant.interaction_sound` and
`restaurant.interaction_vibration` to the DB (`:317-318`) **and** to
`localStorage` (`:323-324`). The runtime reads **only** `localStorage`
(`utils/interaction.ts:41-60`, keys `pos.interaction_sound` /
`pos.interaction_vibration`). The loader reads the DB value into the switch
(`:216-223`) but never writes it back to localStorage on load.

**Impact:** a new device, a cleared webview cache, or a second terminal ignores the
saved preference and uses the `true` default. Cross-device the setting does not
travel at all.

### F7 — Sidebar "Kitchen Display" can silently do nothing (MEDIUM)

`RestaurantSidebar` renders the Kitchen Display row unconditionally
(`:452-463`) and calls `onNavigate?.('kds')`. On the tablet,
`TabletAppShell.handleNavigate` (`:264-281`) checks `isPageAccessible` and falls
back to `products` when the route is not reachable — so for a cashier without KDS
access the row either does nothing or jumps to Products, with no explanation. The
sibling Table Management row *is* gated (`showTables`, `:426`), which is the
pattern this row is missing.

### F8 — Manager rows gate on role, the backend gates on permission (MEDIUM)

Menu Editor / Receipts / Payments / Settings are `disabled` when
`!effectiveIsManager` (`RestaurantSidebar.tsx:464-561`), sourced from
`useAuth().isManager`. Every one of those screens writes through commands that
enforce `permissions::SETTINGS_EDIT` server-side (e.g.
`crates/kasirmu-bridge/src/settings.rs:571`). A user holding a manager *role* without
that permission gets an enabled control whose save is rejected at the IPC boundary.

### F9 — No crash isolation on the POS settings surface (MEDIUM)

`WorkspaceRestaurantPosSettings` and `WorkspaceSettingsModal` wrap their bodies in
`ErrorBoundary` (`WorkspaceRestaurantPosSettings.tsx:143`,
`WorkspaceSettingsModal.tsx:10`). `RestaurantSidebar`, `RestaurantSettingsScreen`,
`RestaurantReceiptsScreen` and `RestaurantPaymentsScreen` do **not** (grep for
`ErrorBoundary` under `features/restaurant` returns nothing). A render throw in any
of them takes down the POS screen itself, mid-sale, with no recovery affordance.

### F10 — Hardcoded English in the restaurant settings screens (MEDIUM, policy)

`RestaurantSettingsScreen.SettingRow` takes `label`/`description` as plain strings
and passes them straight to the DOM (`:44-90`); the call sites at `:519-627` are
literal English ("Table Number", "Prompt for table assignment when starting a new
dine-in order", …). `RestaurantPaymentsScreen` and `RestaurantReceiptsScreen` have
the same pattern. This violates §6.3 ("all user-visible strings via
`@fluent/react`"). The `restaurant-*` FTL keys that exist
(`shared-ui/locales/products.ftl:84-99`) cover headings and toasts, not these rows.

### F11 — Third storage model: receipt prefs in localStorage *and* user prefs (LOW-MEDIUM)

`RestaurantReceiptsScreen` seeds ~14 fields from `localStorage` (`:265-303`), then
overlays `getUserPreferencesScoped` (`:383-430`) for a subset. A device that has
never loaded remote prefs renders local-only values with no signal, and the two
stores can disagree. Same class as F6, larger surface.

### F12 — IPC parity observations (LOW, mostly recorded debt)

`python scripts/verify-ipc-parity.py` exits 0 at HEAD. Two items are worth folding
into this lane's verification rather than treating as new work:

- `edc_terminal_status` (unscoped) is registered on desktop and absent on tablet
  (`apps/desktop-tauri/src/lib.rs` vs `apps/mobile-tauri/src/lib.rs`); the shared
  `RestaurantPaymentsScreen` uses the *scoped* twin
  (`RestaurantPaymentsScreen.tsx:666`), so this is dead-on-one-shell, not a live gap.
  Confirm before touching.
- `pg_sync_status_scoped` is desktop-only and allowlisted for the tablet
  (`scripts/ipc-parity-allowlist.json`, tablet section); `SettingsPage.tsx:195`
  guards it with `if (!isTabletShell())`. Recorded, not fixed here.

### F13 — Duplicate settings modules (CLOSED: one is live composition, one is dead)

⚠️ **My first pass called both pairs "duplicates to resolve". That was half wrong,
and the three greps AGENTS.md §6.3 prescribes are what corrected it.**

**Pair 1 — `DataManagementScreen` — NOT a duplicate. Both halves are live and
intentionally split.**

- `features/settings/DataManagementScreen.tsx` is the real data-management body
  (tabs: Export / Import / Backup / Restore).
- `features/settings/screens/DataManagementScreen.tsx:24` **imports** it as
  `DataManagementBody` and renders it `embedded` (suppressing a duplicate `<h1>`),
  adding the settings-hub scaffold. Its header says so at `:3-11`.

So this is a composition shell over a feature screen — the documented pattern for
this hub (registry.ts's own header describes COMPOSITION as one of the three
shapes). Nothing to delete.

**Pair 2 — `AppearanceSection` — genuinely dead, and already marked so.**
`sections/AppearanceSection.tsx:1-6` carries a DEAD note dated 2026-09-15: no
`appearance` key exists in `SETTINGS_SCREENS`, so `renderSection` can never mount
it, and nothing in production imports it. `AppearanceSettings.tsx` IS registered
and live.

**Verdict: no change is warranted, and P8 is closed as a no-op.** The dead
`AppearanceSection` is a deliberate, dated, comment-only marker ("Comment only —
the code below is deliberately untouched"), not an oversight, and its own tests are
its tombstone. Deleting it is a separate refactor with no reliability payoff, and
it is outside this lane's scope. **Recorded rather than "fixed"** — the finding was
my misread, and the correction is the useful output.

### F14 — Provisioning and the POS read DIFFERENT databases (HIGH — blocks D1's seed)

Found while implementing option A, and it invalidates that approach.

`provision_device` writes the **global identity** database: the bridge locks it at
`crates/kasirmu-bridge/src/setup.rs:378` (`ctx.lock_global()`) and passes that one
`&Connection` into `kasirmu_core::db::provisioning::provision_device`.

`get_receipt_settings_scoped` — the command the POS reads on mount
(`PosScreen.tsx:742`) — reads the **store** database instead:
`crates/kasirmu-bridge/src/settings.rs:186-193` opens
`ctx.db_manager.open_store(&session.store_id)`, and the store file is
`store-<id>.sqlite` (`platform/core/src/database/manager.rs:192`).

Nothing bridges the two for settings: `copy_reference_data`
(`crates/kasirmu-cli/src/seed_demo.rs:171-240`) copies only categories, products,
inventory, customers, tax_rates, category_taxes and suppliers — never `settings`.
The workspace read-repair (`crates/kasirmu-bridge/src/workspaces.rs:176-187`) copies
`workspace_instances` only. **No code copies settings rows between the databases.**

**Measured, not inferred.** A temporary test provisioned a restaurant into one
in-memory connection and read the flag back from a second one:

```
global db after provision_device : show_table_number = TRUE   (the seed landed)
store  db (what the POS reads): show_table_number = FALSE  (no seed)
```

**Consequence.** Seeding the flag from `provision_device` is inert in production —
the POS would still read `false` from the store db. The change was reverted before
commit; the tree is clean and `kasirmu-core` is back to 37 provisioning tests.

**Why this is recorded rather than just fixed:** it is the same global/store split the
codebase already documents as a trap (`provisioning_tests.rs:493-539`, "the split-brain"),
and it is why D1's default cannot be a provisioning fact. Any future "default this
setting for a new install" idea has to answer where the store db is at that moment.

#### F14a — the same split also strands SAMPLE PRODUCTS (added 2026-10-09, found on the tablet)

F14 above is written about a *settings* row (`show_table_number`). The split is wider
than that: it strands the **catalog** too, and that one is visible to a beta tester on
their first screen rather than to a developer reading a flag.

Measured on the Redmi tablet, after provisioning a clean restaurant terminal with
"seed sample products" left CHECKED (its default, `ProvisioningFlow.tsx:222`):

```
kasir.db (global, where provision_device wrote)      products: 5
store-loc-0000…dcd55aac7fed21.sqlite (what POS reads) products: 0
```

The five rows are `SMPL-REST-01..05`, `product_type='restaurant'`, `is_active=1`,
`store_id` NULL — correct in every column. Running the production query
(`products_crud.rs:78` `list_products_for_store`) by hand against the **global** db
returns all five, which is why every layer looks right in isolation and the defect is
only visible from the store db.

The POS path that reads them: `RestaurantMenu.tsx:185` → `useProducts` →
`list_products_scoped` (`commands/products.rs:400`) → `state.resolve_scope`
(`state.rs:367`) → `db_manager.open_store(&session.store_id)` — the store db. So the
menu renders its empty state ("Menu is empty", the `products.length === 0` branch at
`useProducts.ts:184-188`) with **no error and no Retry**, because an empty store
catalog is indistinguishable from a legitimately empty one.

The one thing that *does* copy products across the split is `copy_reference_data`
(`kasirmu-cli/src/seed_demo.rs:171-183`, the only place `products` appears in a
cross-db copy). It is a **CLI dev seeder**, and `seed_demo` has **zero** callers under
`crates/kasirmu-bridge` or `apps/mobile-tauri` — so nothing runs it during
provisioning. That is the missing link, and it is the same missing link F14 names for
settings.

**Consequence for beta:** a freshly provisioned restaurant terminal shows an empty menu
it cannot fill, so every restaurant beta script has to start by hand-adding a product.

#### F14a — FIXED `117891ffa` (2026-10-09): the seed now runs at session creation

The missing step this finding named is now implemented. `provision_device` still writes
the global DB — that is correct and unchanged — and the replication happens where the
store DB is BORN: in `create_session`, immediately after `open_store` has created and
migrated the file, in **both** shells (`crates/kasirmu-bridge/src/auth.rs` and
`apps/mobile-tauri/src/commands/auth.rs`).

It sits directly beside `ensure_session_user_in_store`, because it is the same seam and
the same defect shape: that call already replicates the **user** row global→store for
exactly this reason (*"every scoped command authorizes the session user in the STORE DB,
and a store DB created by provisioning has an empty users table"*). The catalog was the
same hole with a more visible symptom.

**The new module:** `platform/core/src/database/starter_catalog.rs`,
`ensure_starter_catalog_in_store(global, store) -> Result<usize>`.

**Deliberately narrow, and the narrowing is the design:**

| Rule | Why |
|---|---|
| Only `sku LIKE 'SMPL-%'` rows | Matches what provisioning itself writes. A prefix, not a hard-coded list, so a sixth sample is covered without a second edit. |
| Only rows with `store_id IS NULL` | A sample that carries a store id already belongs to some store and is not ours to copy. |
| Skip entirely when `COUNT(*) FROM products > 0` | **This is the safe-on-every-login guard.** A store that has ever held a product is the operator's, not a fresh install — so a deliberately emptied catalog stays empty. |
| One transaction | A half-seeded catalog is a menu that is wrong in a way nothing reports. |
| Non-fatal at the call site | A catalogue seed is a convenience for a fresh terminal; it must not cost the operator their session. Logged at `warn` with the store id. |

**Why NOT `copy_reference_data`.** The obvious reach is the CLI's existing cross-db copier
(`kasirmu-cli/src/seed_demo.rs:171-183`). It is wrong here and the difference is the whole
point: it copies **ALL** rows of seven tables unconditionally, which is right for a demo
seeder and destructive at session time — it would re-inject rows an operator had changed
or deleted, on every login. The narrow version copies only what provisioning itself would
have written, and only into an empty store.

**Verification.** 5 unit tests in the module, mutation-checked: replacing the
`if existing > 0` guard with `if false` turns exactly the two guard tests red and leaves
the other three green, so the tests bite on the behaviour they name. Full
`cargo test -p platform-core` 462 passed; `cargo test -p kasirmu-bridge auth` 75 passed;
`cargo fmt --check` clean on both shells.

**⚠️ The first cut of this fix was wrong, and only the DEVICE caught it (`938d72f9f`).**

The module above was written, unit-tested (5 tests, mutation-checked) and committed as
`117891ffa`. It seeded `products` only. Verified on the tablet by deleting the store DB
and logging in, the menu then rendered all five items — every one of them Unavailable:

```
Americano (Hot/Iced)     Rp 2.500.000  Unavailable
Butter Croissant         Rp 2.800.000  Unavailable
Es Teh Manis             Rp 1.000.000  Unavailable
Mineral Water 600ml        Rp 800.000  Unavailable
Nasi Goreng Spesial      Rp 3.500.000  Unavailable
```

`provisioning.rs:642` writes BOTH a `products` row and an `inventory` row, and `in_stock` is
derived from a positive stock count (`apps/mobile-tauri/src/commands/products.rs:169`,
`pwd.stock_qty.is_some_and(|q| q > 0)`) — so a product without stock is one the POS refuses to
sell. The first cut had reproduced F14a for a different field: the menu was no longer *empty*,
it was *inert*, which is arguably worse because it looks stocked.

The fix LEFT JOINs `inventory` (so a sample with no stock row still reaches the store and
simply stays unavailable) and copies the opening qty in the same transaction. Two tests were
added and mutation-checked: binding `None` instead of the real qty turns
`carries_the_opening_stock_so_the_products_are_sellable` red and leaves the other six green.

**The lesson is the one this log keeps relearning:** the five green unit tests were written
against the same misunderstanding as the code, so they confirmed it. Only the device — which
renders the derived `in_stock`, not the stored row — could tell me the seed was inert. A test
asserting `COUNT(*) FROM products = 5` was satisfied by exactly the broken behaviour.

---

**⚠️ Serialization trap, recorded because it cost a round.** `Set-Content -NoNewline`
rewrote this file during the mutation test but cargo did **not** recompile — the
mtime granularity missed it — so a later run executed the MUTATED binary while the
source on disk was already correct, and two tests failed against source that could not
produce that failure. The contradiction (source says correct, binary says broken) is the
tell. `(Get-Item <f>).LastWriteTime = Get-Date` before re-testing, or touch the file.

---
**Where the fix CANNOT go (measured, so nobody re-tries it).** "Have `provision_device`
write the store db too" reads as the obvious repair and is not available: at provisioning
time **the store db does not exist and its id is not yet known**.

- `open_store` is what creates the file and runs migrations (`auth.rs:671-672`, "open the
  store db BEFORE taking the global lock: on a cache miss `open_store` creates the file
  and runs migrations").
- `store_id` is **caller-supplied to `create_session`** (`auth.rs:111-112`, "the resolved
  store ID") and is resolved earlier still by `resolve_boot_store`
  (`workspaces.rs:863`), documented as *"called once at boot time (before
  authentication)"*. Local installs land on the literal `"default"`
  (`workspaces.rs:168` `store_id == "default"`), which the picker remaps to a
  location-derived id before `open_store`.
- Device measurement agrees: `kasir.db` and `store-loc-…dcd55aac7fed21.sqlite` carry the
  **same** mtime, both created after the reinstall at the point the workspace picker ran
  — not at provisioning, which happened earlier.

So the seed has to run at **boot/workspace resolution** (or a first-open hook), which is
where F14's settings answer has to land too. Both are the same missing step: *the store db
is born at boot, and nothing seeds it*.

---

### F15 — RETRACTED: Restaurant Settings "Save" is NOT broken (was reported as HIGH — my error)

**This finding was wrong and is withdrawn the same day it was written. Correcting it here
rather than deleting it, because the mistake is instructive and the evidence still stands
in the tree.**

**What I claimed.** That Save reported "All changes saved" while writing nothing to any
database — a silent-data-loss bug affecting all nine restaurant toggles.

**What is actually true.** Save works. Read back through the app after a restart, the
settings screen shows **Course Firing = true**, and the live store database contains
**every key the save path is supposed to write**:

```
store-loc-…18dcd63b5a28b02d0000.sqlite
  restaurant.course_firing        | true    <- the toggle I flipped
  restaurant.guest_count          | false   <- the second toggle I flipped
  restaurant.customer_name        | true
  restaurant.order_type_prompt    | true
  restaurant.save_tab             | true
  restaurant.auto_print_kitchen   | false
  restaurant.sound_chime          | true
  restaurant.interaction_sound    | true
  restaurant.interaction_vibration| true
```

**How I got it wrong.** I assumed the device had ONE store database and read
`store-loc-…18dcd55aac7fed21.sqlite` (mtime 17:34) every time. A **second** store was
created at 18:04 when the tablet was re-provisioned under a different owner —
`store-loc-…18dcd63b5a28b02d0000.sqlite`. My pulls read the **stale, superseded** file, so
"the row is absent" was true of a database the POS had stopped using, and I reported it as
a defect in the write path. The app was reading the new store the whole time and the settings
were in it.

**The signals I ignored, all of which pointed away from a bug:**
- `RestaurantSettingsScreen.test.tsx` has 13 passing tests including *"saves settings with
  setSettingsScoped on clicking Save"* — the UI→API hop was already proven correct.
- The Save button's own gate is `disabled={!dirty || saving || loadFailed}` (:467), and I
  measured it **enabled**, which means `dirty` was true — the toggle had registered.
- `handleSave` awaits `setSettingsScoped` and only then clears dirty and toasts success
  (:313-351); a rejected write would have taken the `catch` at :354 and shown an error.
- A patch of `window.__TAURI_INTERNALS__.invoke` recorded **zero** settings calls. I wrote
  that off as blind instrumentation (true — `api/settings.ts` imports `invoke` at module
  scope) but did not treat it as the warning it was: I had no positive evidence of a failed
  write, only of an absent row in a file I had chosen.

**Lesson worth keeping.** "The row is not in the database I read" is only evidence about
that file. Before concluding a write path is broken, (a) enumerate every candidate store —
they are per-owner and accumulate across re-provisions — and (b) confirm the app's own
read-back, which is the authority. A DB pull is a snapshot of a guess.

The original text follows, preserved for the record. It described a real observation and
drew the wrong conclusion.

**Measured on the Redmi tablet, signed in as the OWNER (so the `settings:edit` gate is
satisfied — this is not a permission refusal).**

1. Opened the restaurant sidebar → Settings. The screen rendered all nine toggles with
   their labels, and the status line read **"All changes saved"**.
2. Flipped **Course Firing** `false → true`, confirmed the checkbox read `true`, pressed
   **Save** (enabled, not disabled). Status stayed **"All changes saved"**.
3. Repeated with **Guest Count (Pax)** `true → false` — same result.
4. Read both databases back:

```
store db  settings rows:              1        -> restaurant.unavailable|[]
store db  setting_updated audit rows: 12       -> every one of them restaurant.unavailable
          newest audit row:           10:30:41Z
          device clock at read time:  11:10:06Z   (39 minutes later)
global db restaurant.* rows:          0        (20 settings rows, none restaurant)
```

**Nothing was written — not the nine `restaurant.*` keys, and not even an audit row.**
`setting_updated` is the write-path audit table (`set_settings_scoped` bumps it per key), so
a save that reached the backend would have added rows. The newest row predates the test by
39 minutes, so that table is a clean control: it shows the write never arrived.

**Not an error that is being swallowed, on the evidence available.** The bridge denies a
session without `settings:edit` with a hard error
(`crates/kasirmu-bridge/src/settings.rs:869` `require_session_permission`, pinned by
`settings_tests.rs:1902` `set_settings_scoped_denies_a_session_without_settings_edit`), and
the screen's own handler awaits the write and only then mirrors to localStorage and clears
its dirty flag (`RestaurantSettingsScreen.tsx:292-324`). A rejection should therefore have
surfaced. It did not, and the handler includes `restaurant.course_firing` in the batch
(`:305`) — the key is in the payload the screen believes it sent.

**What is NOT yet established, and is the next step:**
- whether `set_settings_scoped` was reached at all. An attempt to observe it by patching
  `window.__TAURI_INTERNALS__.invoke` recorded **zero** settings calls while the UI still
  updated — so that instrumentation is blind here (the app's `api/settings.ts` wrapper does
  not route through the patched reference) and **says nothing** about the app either way.
  Do not read those empty calls as evidence.
- whether the dirty-state logic short-circuits `handleSave` — e.g. `originalsRef` already
  equal to the new values, which from the UI's seat is indistinguishable from a real save.

**Why it matters for beta.** Every restaurant toggle lives in this panel — Customer Name,
Guest Count, Order Type, Save Tab, **Course Firing**, Auto-Print, and the three interaction
prefs. If Save is inert then (a) testers cannot turn coursing on, so the course bar and the
per-line course chip stay unreachable however the rest of the flow behaves, and (b) a tester
who does change a setting is told it was saved and will report "the setting does not stick"
as a UI curiosity rather than as this. F14 is a store that is never seeded; F15 is a screen
that never writes.

**Reproduce.** Note the clock first, so the audit table can be read as a control:

```bash
# 1. note the device clock (UTC)
adb shell date -u +%Y-%m-%dT%H:%M:%SZ
# 2. toggle Course Firing in the UI, press Save, wait for "All changes saved"
# 3. pull the store db and read settings + setting_updated:
#    no restaurant.course_firing row and no NEW audit row  ===  F15 reproduced
```

#### F15 follow-up (round 50) — the write path is CLEAN; the cause is not in this code

Traced end to end rather than assumed. **Every layer is correct**, and one of them is
proven by an existing test that uses F15's own key and role:

| Layer | Finding |
|---|---|
| `RestaurantSettingsScreen.handleSave` (`:292-311`) | Sends all nine keys; `entries` matches the backend signature; awaits before clearing dirty. |
| `restaurantSettingsModel` | The nine spec keys equal the nine payload keys **exactly**. |
| `api/settings.ts:359` | Rejects a null token rather than resolving — so a missing token cannot read as success. |
| `utils/logged-invoke.ts` → `api/tauri.ts` | `invoke` settles exactly once, forwards rejections, preserves the 2-arg shape. |
| `mobile-tauri/commands/settings.rs:817` | Resolves the STORE db, requires `settings:edit`, propagates every error. |
| `settings/core.rs:255` batch funnel | Two batch-wide pre-flights, both `Err` (never a silent skip). |
| `is_manager_owned_key` / `is_secret_setting_key` | **Neither matches `restaurant.*`** — the batch cannot be refused. |

**The sharpest evidence: the tablet's own test already proves the write.**
`apps/mobile-tauri/src/commands/settings_tests.rs:1812`
`set_settings_scoped_writes_every_entry_and_queues_on_the_session_store` writes
**`restaurant.course_firing = "true"`** through `set_settings_scoped` as an **owner** — F15's
exact key and role — and asserts the row lands in the session's store DB (`:1844-1849`). A
unit-level reproduction of the reported flow passes.

**A correction to the F15 note.** Its hypothesis 1 said patching
`window.__TAURI_INTERNALS__.invoke` "says nothing about the app either way". It says a little
more than that: `logged-invoke.ts:1` imports `invoke` from **`@/api/tauri`**, a local module
that captures its own reference at `tauri.ts:32`. Patching the global therefore **cannot**
observe this app's calls — the blind instrument is explained, and the app is not implicated.

**So where is it?** Not in the UI or the bridge command. The remaining candidates are all
environmental, and the next step belongs on the DEVICE:

1. **Is the tablet running the build under test?** The repo is `0.0.41`; a stale APK would
   explain a UI whose code no longer matches its bundle. Check the installed version before
   anything else — this is cheap and would invalidate the rest.
2. **`require_permission_for_session` is SCOPE-AWARE** (`authz.rs:99-113`): it passes
   `session.store_id` and `session.type_key`, so a role holding `settings:edit` *globally* with
   no assignment **for that store/workspace** is denied. A denial should raise an error — but
   it is the one gate between the UI and a write that depends on device state, so it is the
   first thing to log.
3. **Watch the real call.** Instrument `api/tauri.ts:85` (the wrapper's `invoke`), not the
   `window` global, and re-run the tablet flow. That is the only observation point that can
   see the app's IPC.

#### Round 64 — CONFIRMED ON DEVICE, independently of the retraction above

The retraction at the top of F15 was written from the same tree by another lane. I reproduced it
from scratch this round by a **different route**, so the two agree without sharing a method:

- Pulled **both** store DBs off the tablet (`adb exec-out run-as … cat`), the step the original
  measurement got wrong by re-reading one stale file.
- Read `settings` **and** `setting_updated` — the write-path audit table F15 used as its control.

What the device holds (`store-loc-…18dcd63b5a28b02d0000.sqlite`):

- **11 `restaurant.*` rows in `settings`** — the nine saveable keys, plus `unavailable`, plus
  `table_management`. ⚠️ **That last one is NOT an app key.** Round 65 found it appears nowhere
  outside `scratch/seed_current_store.py:41`, no locale file, no reader — the code names the
  TABLE feature instead (`Feature::TableManagement`, `features.rs:106`, read at `:532`). The
  seed script invented a settings key for a subscription feature. **So 10 rows are the app's and
  the 11th is a scratch-script artefact**; the nine saveable keys are unaffected, and they are
  the ones that matter here.
- **36 rows in `setting_updated`**, in two complete batches: `11:07:26Z` (nine keys) and
  `11:09:14Z` (nine keys, with `guest_count` changing `true → false`).

**That second batch is F15's own reproduction step** — *"Repeated with Guest Count (Pax)
`true → false`"* — recorded in the write-path audit table with the value it was changed to. The
save the report claimed never arrived is there, twice, with timestamps.

The sibling store (`…18dcd55aac7fed210000`) has **0** settings rows and **0** `setting_updated`
rows. That is the stale, superseded database the original pull read, and it is exactly why "the
row is absent" was true of a file the POS had stopped using.

#### Round 65 — the same finding re-checked against seed data in the tree

`scratch/` turned out to hold **another lane's** on-device exploration kit: ~110 screenshots, six
pulled DBs, and **`seed_current_store.py`**, which writes settings rows **directly with SQL**.
That is a real threat to the round-64 conclusion — if a script had inserted the nine keys, the
rows would prove nothing about the app.

Checked, and it does not. The two scripts that touch `settings` between them write exactly
**two** `restaurant.*` keys:

```
scratch/seed_current_store.py:41  restaurant.table_management = 'true'
scratch/seed_current_store.py:42  restaurant.unavailable      = '[]'
```

Both are accounted for: `table_management` is a **seed-only key the app never reads** (confirmed
round 65 — it appears nowhere outside the seed script and a Rust feature test), and
`unavailable` is one the app **itself** writes (visible in `setting_updated` with app
terminal ids). **Not one of the nine saveable keys is seeded by any script.**

So the evidence that matters is untouched by it — and the strongest item is one no seed can
produce: **`setting_updated` holds 36 rows in two complete app-written batches, and the second
records `restaurant.guest_count` changing from `true` to `false`.** A seed writes values; it
cannot manufacture an app-side write-batch record with the previous value's history.

**The threat was worth checking rather than assuming.** A scratch directory full of seeded
databases is exactly the condition under which a device measurement proves nothing — and the
only way to know was to read what the scripts write.

### F26 — `store.preset` is written at provisioning and read by nothing (round 66) — `dafcb6789`

The write-side twin of the F1 dead-key class. F1 asked *"is this key the UI shows actually
read?"*; this asks *"is this key the backend WRITES actually read?"* — and it is invisible from
the UI, because a key with no control has no screen on which to notice it.

Found by listing every setting on the device. `store.preset` appears in the global DB holding
`'restaurant'`, alongside **ten explicit `feature.*` rows** — and it is the FEATURES the app
reads (`features.rs:289`). The preset is a label recording **how** the device was provisioned;
nothing derives behaviour from it.

| Link | Where |
|---|---|
| Declaration | `platform/core/src/settings/keys.rs:18` |
| **The only write** | `crates/kasirmu-core/src/db/provisioning.rs:825` |
| Production reads | **none** — every other reference is a `*_tests.rs` file |

**Not removed: pinned.** Dropping the write is a data-format change across provisioning, and the
key may be intended as a support record. What is wrong today is that **nothing says it is a
record rather than an input** — so the guard says it, and fails if either side moves.

**My own kill-test caught the guard being unfalsifiable, which is the part worth keeping.**
The first version searched for `store_preset` — a spelling that appears in **no** Rust file: the
constant is `STORE_PRESET` and the key literal is `"store.preset"`. I planted a production reader
and the guard **passed**. A check whose needle matches nothing can never fail, and it would have
sat there looking like coverage. Fixed to search every plausible spelling, plus a second
case asserting each needle occurs somewhere at all. Re-killed: it now fails naming the planted
file.

Same lesson as rounds 30 and 48, and worth stating plainly: **a test you have not watched fail is
not yet evidence.** Here the failure was in the test, not the code — which is exactly the case a
kill-test exists to find.

Verified: my four settings guards **10 passed**; typecheck 0; eslint 0. The full suite shows 6
failures in `tableLabel.*` from **another lane's in-flight edit** (both files dirty, untouched by
me — `git log` shows `c40ec0228` as the last commit there), so this commit carries only my file.

### F27 — the sweep: all 80 declared keys classified (round 67) — `df2eb7f0f`

F26 pinned one key. This round generalised it: walk every `pub const … : &str = "key"` in
`platform/core/src/settings/keys.rs` and require each to have a production reader **or** a
recorded reason it does not.

**All 80 keys swept. One live defect, one deliberate security exception, four intentional
stubs:**

| Class | Keys | Evidence |
|---|---|---|
| **STALE DECLARATION** | `EDC_DEFAULT_TERMINAL` | declared once and used nowhere |
| Deliberate security | `AUTH_TOKEN` | on the credential deny list; the test asserts the REFUSAL |
| Declared ahead of implementation | `MEDIA_*` (×4) | `media.rs:1-12` is `PLANNED` stubs |
| Written, not read | `store.preset` | F26 |

**`edc.default_terminal` is the live one, and it is a new class.** It is not merely unread — its
doc comment describes behaviour that **moved**: *"Default EDC terminal ID used when the cashier
flow picks a card terminal."* But the owner question of 2026-09-28 settled this differently
(`docs/plans/_active/owner-question-2026-09-28-r4-r6-r7.md:51`): the default lives in register
`LocalPrefs` / `terminal_profile.json` and is edited in `TerminalPreferencesCard`. The settings
key was left behind.

**`AUTH_TOKEN` looks like a gap and is the opposite of one.** Its readers are all tests asserting
`sync.auth_token` is REFUSED, and those tests carry the discovery in their own comment
(`settings_tests.rs:458-483`) — the round-trip claim was untestable because the reader never
existed. Classified as a deliberate exception, with that evidence.

**The media keys are why the sweep needed a classification at all.** `media.rs` is honest stubs
(`PLANNED, not implemented yet`), so its keys are declared ahead of their implementation. Without
an explicit exception the guard would flag four intentional omissions and become noise — and a
noisy guard is one people learn to ignore. The map says WHY, so it cannot rot into a blanket
suppression.

Kill-tested by un-classifying `EDC_DEFAULT_TERMINAL`: the sweep fails naming it. Same discipline
as round 66, where the first version of this file passed against a planted reader because its
needle matched no real spelling — **a guard you have not watched fail is not yet evidence.**

Verified: five settings guards / **13 passed**; typecheck 0; eslint 0.

### F28 — the EDC default is set, saved, and LOST (round 68) — `0a36da920`

F27 flagged `EDC_DEFAULT_TERMINAL` as a stale declaration. Following it down found something
worse: **the feature it names does not persist at all.**

`TerminalPreferencesCard:114-117` renders a **Default EDC** select with a *Test Connection*
button. Choosing one calls `updateLocalPrefs({ defaultEdcTerminalId })`, which sets the field in
memory — and then it is dropped at **every** layer on the way to storage:

| Layer | State |
|---|---|
| `toHardwareSettingsDto` (`useTerminalHardware.ts:110-128`) | **omits it** |
| `fromHardwareSettingsDto` (`:131-173`) | **does not restore it** |
| UI `HardwareSettingsDto` (`api/settings.ts:103-119`) | **no field** |
| Bridge `HardwareSettingsDto` (`dto.rs:147`) | **no field** |
| `TerminalProfile` (`terminal_profile.rs:55`) | **no field** |

So the operator picks a default terminal, **the connection test succeeds**, and the choice is
gone after a reload. A success toast over a value that was never stored.

**The documentation is wrong in the same direction.**
`docs/plans/_active/owner-question-2026-09-28-r4-r6-r7.md:51` states the value is *"stored in
register `LocalPrefs` (`terminal_profile.json`)"*. No layer implements that — `grep -i edc`
returns **zero** matches across both DTOs and the profile struct. The settings key that looks
like its storage, `edc.default_terminal`, is the stale declaration F27 recorded.

**Three layers disagreeing, and a doc asserting the one that does not exist** — the same shape
as rounds 46-49, where a comment described a mechanism the code had moved away from.

**PINNED, NOT FIXED, and the scope is why.** Carrying the value end to end is a five-layer change
(UI type, both DTOs, the profile struct, plus a migration for existing profiles), and it touches
the desktop shell whose hardware commands are already a flagged F-008/F-050 parity gap
(`api/settings.ts:128-132`). That is a planned change, not a drive-by repair. The pin makes the
loss visible and stops the doc being read as true; **each case flips to a round-trip assertion
when the fix lands**.

Kill-tested both ways — adding the UI DTO field, and adding the write-mapper line, each fails its
case. Verified: six settings guards / **17 passed**; full suite **688 files / 11,511 passed**
typecheck 0; eslint 0; bundle parity 0 missing. The 2 failures are the long-standing
`holdCartScoped` pair from another lane.

### F30 — a short sale read-back killed the receipt preview SILENTLY (round 70) — FIXED `bc222a977`

**Found 2026-10-09 completing a sale on the tablet.** Every sale was committing and every
sale was losing its receipt, with nothing on screen and nothing in the console.

**Measured.** Sale `01-01-261009-01-000007` (total 15000, tendered 999999, `status=completed`)
lived in the store db, but the operator saw only the bare **"Sale Complete"** checkmark and
then the modal closed. No `Print`/`Skip`, no receipt, no error. Reproduced with a clean
one-item sale, probing every 500ms after Complete:

```
0:DONE 1:DONE 2:DONE 3:DONE 4:DONE 5:DONE 6:DONE 7:closed
```

`DONE` — not `PREVIEW` — is the tell. The modal branches three ways
(`PaymentModal.tsx:1767-1795`): `done && receiptArgs` renders the receipt, `done` alone
renders the checkmark. So the checkmark proved `receiptArgs` was **null**.

**Cause (two halves, both required).**

1. `payment/completedSale.ts:138` dereferenced the read-back without guarding the field:

   ```ts
   subtotal: completedSale
     ? { minorUnits: completedSale.subtotal.minor_units, currency: cartCurrency }
   ```

   `completedSale` was checked, `completedSale.subtotal` was not. A read-back that is short at
   exactly that one field throws `TypeError: Cannot read properties of undefined (reading
   'minor_units')` — reproduced in a unit test before the fix.

   The type says `subtotal: Money` is required and the docstring four lines above claims a
   "short or absent read-back degrades to a receipt built from the cart". The docstring
   described the intent; the code did not implement it. `total` and `taxTotal` were already
   guarded — the subtotal was the single unguarded one.

2. `PaymentModal.tsx:1325` swallowed it:

   ```ts
   } catch {
     // Receipt/KDS may not be configured — non-blocking
   }
   ```

   `setReceiptArgs(receiptData)` sits inside that `try`. A bare `catch {}` with no binding
   meant the `TypeError` never reached the console. This is why the defect was INVISIBLE —
   not an intermittent failure but a silent one.

**Why the tests did not catch it.** `PaymentModalEdgeCases.test.tsx:396` asserted
`/sale complete/i` after a retry, and it PASSED — because the test's catch-all mock answers
`get_sale_scoped` with `{}`, which is precisely the short read-back that throws. The
assertion was pinning the bug. A passing test that only passes because a silent catch hid a
throw is not coverage; it is a second lock on the same door. Updated in the same commit to
assert `.receipt-preview` and its `Skip` control.

**Fix.** Guard the field (`completedSale?.subtotal != null`), and bind the catch so a future
throw is `console.error`-ed and surfaced as a warning toast
(`payment-toast-receipt-unavailable`) rather than eaten. The sale is already committed, so it
stays non-blocking — but "no receipt" is a real operator problem and must not be silent.

**Lesson.** A `catch {}` that swallows an error from a *cosmetic* path still destroys the
feature when the failure is structural. The receipt was dead on every Android sale and the
suite was green, because the only test that walked the path had already baked the broken
outcome into its expectation.

---
### F29 — the two SHELLS disagree over terminal local prefs (round 69) — `d8c89ae18`

Following F28 into the tablet's hardware command found a bigger defect with a sharper shape:
**desktop and tablet behave differently on the same DTO and the same table.**

`TerminalPreferencesCard` renders four operator controls — sound volume, dark mode, scale
auto-zero, and the EDC default. All four are lost, but by **different causes**:

| Field | Cause |
|---|---|
| `soundVolume`, `darkMode`, `scaleAutoZero` | the DTO carries them and the bridge persists them — **the tablet discards them** |
| `defaultEdcTerminalId` | absent from every layer (F28) |

**The tablet's WRITE replaces them with struct defaults.**
`apps/mobile-tauri/src/commands/settings.rs:685-692` hand-builds the profile from five fields
plus `..TerminalProfile::default()`, so the operator's values are silently replaced by
**volume 80, dark off, auto-zero on**. The bridge does not do this: its
`From<HardwareSettingsDto>` carries all three (`dto.rs:252-254`).

**The tablet's READ never consults the profile at all.**
`get_hardware_settings_scoped` (`:649-655`) returns five hardcoded store settings and never
touches `profile_json` — where the bridge reads the row and converts the WHOLE profile back
(`settings.rs:314`). So even a correctly-stored profile would not come back.

**This is the session's oldest pattern, in its clearest form yet:** two surfaces, one field, two
rules. Desktop keeps the values; tablet resets them.

**Why it is invisible, and this is the F18 shape exactly.** `handleSave` clears the dirty flag on
resolve (`TerminalPreferencesCard.tsx:146-147`), so the screen reports saved, the slider stays
where the operator put it, and the reset is only visible after a reload.

**PINNED, NOT FIXED.** Repairing it changes what the tablet persists, which needs an owner call
on whether register-local prefs belong in the terminal profile at all. Each case says
*"invert this pin"* so the fix flips them rather than deleting them.

The first case **guards the premise**: it asserts the bridge STILL carries the three fields. If
the bridge also stopped, the two shells would agree and this file would be pinning a shared bug
instead of a disagreement — a different finding with a different fix.

Kill-tested both ways: adding `sound_volume` to the tablet write, and to its read, each fails its
case. Verified: seven settings guards / **20 passed**; full suite **689 files / 11,514 passed**;
typecheck 0; eslint 0; bundle parity 0 missing.

#### Round 70 — F29 is a KNOWN defect, already filed and correctly blocked

Checking whether F29 was fixable found that **it is not mine to fix, and the reason is already
written down in two places** — one of them in the source.

**The code says it.** `apps/mobile-tauri/src/commands/settings.rs:60-72` documents the whole thing:

> *"`HardwareSettingsDto` is deliberately NOT on the list, and that is a defect being reported
> rather than a shortcut being taken: the bridge type carries fifteen keys … while this shell's
> type — and both of its command bodies — carry five. A re-export here would let
> `set_hardware_settings_scoped` ACCEPT ten keys it then never writes, **converting a visible
> absence into a silent drop.**"*

It even names the two blockers: *"a storage-source decision plus the `AppState` → `BridgeCtx`
seam T2 deferred."*

**The review record says it.** `.agents/reviews/done-todo-refactor-oz-pos-app-agents-3.md` files
it as **T4-3**, still `[ ]` open, blocked on exactly two owner decisions and explicitly prohibiting
the obvious fake-fix:

> *"Do NOT 'fix' it by re-exporting the DTO: that converts ten visible absences into ten silent
> drops."*

1. **Which store is canonical** — `settings` KV or `hardware_profiles`
2. **Whether the tablet should reach the bridge's path at all**, given T2 measured the seam at
   7/14 fields and recorded that `plugins` would drag the mlua Lua VM into the Android APK for a
   field that is permanently `None` there

**Re-verified at HEAD before recording:** tablet's local `HardwareSettingsDto` still carries
exactly **5** fields, the bridge's carries **15** — both figures the T4-3 note asserts.

**So rounds 69-70 are an independent rediscovery, and that is worth stating plainly.** I found
the same defect from the settings-key sweep without knowing T4-3 existed; the pin I added is
consistent with the prohibition rather than a violation of it (it asserts the ABSENCE and says
*"invert this pin"*). The value is that the finding now has a second, independently-derived
confirmation — and a `ui/`-side pin where the record only had Rust-side prose.

**The lesson is the one this session keeps relearning: search the plan corpus before calling
something new.** `grep -rn 'HardwareSettingsDto' .agents/` would have found T4-3 in round 68.

#### Round 70 — the corpus cross-check, applied to every open finding in this plan

Rather than only fixing the process for next time, I ran the search over every finding this plan
has recorded, to see which were already known elsewhere. **Six terms, four results:**

| Finding | Corpus result | Verdict |
|---|---|---|
| F29 (hardware prefs) | `.agents/reviews/done-todo-refactor-oz-pos-app-agents-3.md` **T4-3** | **KNOWN** — filed, open, correctly blocked |
| F24 (`credit.*` unenforced) | `.agents/planning/dto-door-replication.md:31` | **DIFFERENT QUESTION** — that doc inventories WRITE doors ("does this door enqueue?"), not readers. It names the three credit keys as *written silently*; F24 is that nothing READS them. Both can be true at once. |
| F16/F17 (rail toggles) | `.agents/planning/manager-journal-pos-screen-refactor-23.md` | **UNRELATED** — a CSS/panel-extraction journal; its `open_bill` hits are tender-panel progress notes |
| F26 (`store.preset`) | `.agents/planning/dto-door-replication.md:42` | **DIFFERENT QUESTION** — listed as a key `complete_setup` writes, not as one nothing reads |
| `edc.default_terminal` (F27/F28) | **0 hits** | NEW |
| `printKdsChitScoped` (F20) | **0 hits** | NEW |

**So one of six was a genuine duplicate, not six.** That ratio is the useful result: it says the
cross-check is worth running, and that its absence cost one round rather than invalidating the
others.

**`open_bill` deserves a note of its own.** The `mockFactorySurface` guard (round 57) already
records `printKdsChitScoped` as a known gap — *"unmocked and unreachable"* — which is the
downstream half of F20. The corpus search above did not surface it because it looks for the key,
not the command; **a second search axis, and a reminder that one query is not a sweep.**

### F30 — the resto-pos review was stale on its OWN subject (round 71) — `d06ed69c0`

The corpus search from round 70 turned up `.agents/reviews/resto-pos-ui-review.md` — a code
review of **exactly the surface this plan covers**. Its status block recorded F3 and F4 CLOSED
and F2 CLOSED, but F1 still read:

> *"**F1 — STILL OPEN, unchanged.** `ItemModifierModal`'s only production importer is still
> `RetailPosScreen`; the restaurant path still cannot attach modifiers."*

**Both halves of that sentence are now false, measured at HEAD:**

| The claim | The tree |
|---|---|
| "only production importer is `RetailPosScreen`" | **three** — `RestaurantMenu.tsx:9`, `RetailPosScreen.tsx:17`, `PosScreen.tsx:61` |
| "the restaurant path cannot attach modifiers" | `RestaurantMenu.tsx:245-249` opens the picker when `getProductModifierGroups` is non-empty, and `:230/:235-239` forwards `meta.modifiers` to `onAddProduct` |

F2 — the other half of the same seam, and the review's own §6 calls them *"one seam"* — is
recorded CLOSED with full detail. **So the file was inconsistent with itself**, and its F1 line
was the stale one.

**Why a stale status line is worse than a missing one.** This file is consulted as a work list,
and two source files still cite it by name (`RestaurantMenu.tsx:79`, `CartLineItem.test.tsx:30`).
A reader takes "STILL OPEN" at its word and rebuilds something that exists — and because the
claim is *specific* (a named importer, a named grep), it reads as re-measured rather than
remembered. That is the same failure mode as round 70's T4-3, from the opposite direction: there
the record was still true, here it had gone false.

**Corrected with the evidence inline**, and pinned by `restoPosReviewAccuracy.test.ts`, which
checks the structural facts the status block asserts (the three importers, the `meta.modifiers`
type, and both props on the SHARED panel — the distinction F2 turned on).

**The guard's first version was unfalsifiable, and the kill-test caught it.** It asked *"does the
F1 block contain `CLOSED`"* — and passed against a planted `- **F1 — STILL OPEN` because the rest
of that block still mentioned the closure further down. A status is a property of the HEADLINE,
so it now parses the token immediately after the em dash and matches `^CLOSED`.

**That is the third time this session a guard passed against a planted defect** (rounds 66, and
67's sweep). The pattern is consistent: **assertions about prose need a parser, not a search.**

Verified: eight settings/review guards **23 passed**; full suite **690 files / 11,517 passed**;
typecheck 0; eslint 0; bundle parity 0 missing. Kill-tested with the corrected extraction.

### F31 — the review's LAST open item was also closed (round 72) — `608ac68a2`

Round 71 fixed F1. This round checked the remaining four against the tree, and **the review is
now stale on three of five findings**:

| Finding | Review says | Tree says |
|---|---|---|
| F1 | STILL OPEN | closed (round 71) |
| F2 | CLOSED | closed — **accurate** |
| F3 | CLOSED | closed — accurate |
| F4 | CLOSED (moot) | closed — `workspaceType` gone from `PosScreen` (grep exit 1) |
| F5 | "still open as a product question" | **half of it closed** |

**F5's specific claim was that `unavailable` (86) "stays terminal-local".** It does not, and the
code says so while naming the finding:

> `RestaurantMenu.tsx:302-304` — *"Re-poll unavailable items from the backend when the tab regains
> visibility. This ensures that 86'd items from another terminal appear within seconds of
> refocusing, without a full page reload. **(Cross-terminal awareness gap — §F5.)**"*

- It rehydrates through `getSettingScoped` (`:281`) under a **location-scoped** key
  (`:228`, `restaurant.unavailable.<locationId>`).
- `unavailableKey` (`:128-129`) keys by **location, not terminal** — an 86 is a property of the
  kitchen, not of the screen that reported it. That is the promotion to Tier 1 the finding asked
  for, with the correct key.
- **Independently corroborated on the device in round 64**: `restaurant.unavailable` appears in
  the store DB with app-written `setting_updated` rows carrying the app's terminal id.

**What genuinely remains open is narrower than the line claimed** — `pinned`, `colors` and `pop`
are localStorage-only by design, and no ADR says whether that is intended. The code asks for that
decision honestly at `:75-79`.

**The kill-test caught the guard's SECOND unfalsifiable version.** I first asserted
`toContain('refetchUnavailable')` and it passed against a planted rename — because the name
survives at its call sites. A string check is not a structure check. It now anchors on the
`useCallback` **declaration** and on the **visibility listener** that makes the sync
cross-terminal, and the kill-test removes that listener rather than renaming anything.

**That is four unfalsifiable guards this session** (rounds 66, 67, 71, and this one). The
variants differ — a needle matching no real spelling, a status word read from prose, a comment
mention read as code — but the cause is identical: **asserting on text where the claim is about
structure.**

**Full suite GREEN for the first time this session: 692 files / 11,520 passed, 0 failed.** The
long-standing `holdCartScoped` pair was fixed by another lane during this round. typecheck 0;
eslint 0; bundle parity 0 missing.

### F4's last open instance — FIXED, not pinned (round 73) — `36ec26163`

Rounds 68-72 were pins and doc corrections. This round fixes the **one open instance this plan
had itself recorded**, and which sat blocked on another lane's uncommitted edit.

**That block is gone** — `git status --porcelain` on the file is empty — so the work was
available and had simply not been picked up.

**The bug.** `RestaurantPaymentsScreen.tsx:454-455` read the two gateway configs with
`.catch(() => null)` **independently**, and the setters sit behind `if (midtransGw)` /
`if (stripeGw)`. The drafts baseline is seeded at `:377`, **before** those reads. So a failed
gateway read left the screen showing **empty** fields while `dirty` was false — the header said
"All changes saved", Save was disabled, and **the first edit re-enabled Save over blanks**,
writing them over the stored credentials.

**The fix is the established signal-plus-recovery shape**, and the recovery half is not optional:
`loadFailed` set in both catches and the outer catch, Save gated on it, the header line changed
from "All changes saved" to the failure, and a **Retry control that clears the flag** — round 8 of
this campaign shipped four Save-gates with no way back and latched Save off for the session, so
the re-enable path ships in the same change.

**The assertion shape is the round-4 lesson applied.** "Save is disabled after a failure"
**passes against the bug**, because on the buggy path `dirty` is already false. Both failing cases
were therefore written to **edit first** — the edit is what re-enables Save on the bug — and a
third case asserts a SUCCESSFUL read shows no banner, so the first two cannot pass vacuously.

**A pre-existing guard caught my fix, and that is the best evidence in the round.**
`baselineLoadSignal.test.ts` holds a narrow, reasoned `EXEMPT` list for files that seed a baseline
without a failure signal, with a case that **fails when an exemption goes stale**. It failed the
moment this file stopped being exempt, forcing the entry's removal — the entry itself said
*"Remove this entry WITH the fix."* The list is now empty and kept, so the next INDIRECT spelling
has somewhere honest to go.

Kill-tested: restoring the two `.catch(() => null)` reads fails both new cases by name. Verified:
`RestaurantPaymentsScreen` **36 passed**; full suite **692 files / 11,523 passed, 0 failed**;
typecheck 0; eslint 0; bundle parity 0 missing.

### P6 — the i18n sweep's THIRD screen, unblocked and DONE (round 74) — `883dd842e`

Round 73's win came from noticing that a "blocked" item was not blocked any more. This round I
swept the plan for **every** blocking claim and checked each against the tree. `:3043` said:

> *"**Still open:** `RestaurantPaymentsScreen` (10 `aria-label`s). ⚠️ That file is currently
> DIRTY with another lane's uncommitted change… It must wait until the file is clean — **this is a
> coordination constraint, not a technical one.**"*

The file has been clean since round 73. **The constraint expired and nothing re-read it.**

**The scope was larger than the note.** The plan recorded *10 `aria-label`s*; the file actually
hardcoded **24 user-visible strings**:

| Kind | Count |
|---|---|
| `resto-compact-label` / `-block-title` text nodes | 14 ("Display Label", "Cash Suggestion Presets", …) |
| `aria-label` attributes | 10 |
| English placeholders (`"Cash"`, `"e.g. ovo…"`, `"e.g. OVO Wallet"`) | 3 |

**20 distinct keys** — `Mode` and `Connection` each appear twice, so five literals collapse onto
shared keys. All now read `restaurant-payment-*` from `products.ftl` / `products.id.ftl`, with
**real Indonesian, not English copies** — the i18n gate fails a byte-identical `.id.ftl`, and it
passes.

**Two placeholders were deliberately LEFT alone**, and that is a judgement worth recording: the
EMVCo payload, card-number, Midtrans key and Stripe key placeholders (`00020101…`, `G123456789`,
`SB-Mid-client-XXXXX`) are **format examples, not prose**. Translating them would make them wrong.

**The test asserts the bundle's VALUES, not that something rendered.** This is the round-15 lesson
applied: a regression to a hardcoded literal renders the **same visible text**, so an
"is it there" check passes on the bug. The case looks the expected string up **by key** from
`products.ftl` and asserts the DOM shows *that* — so it cannot drift into agreeing with a literal,
and it fails first if the key disappears. A second case reads the **source** and fails on any
reintroduced literal, since a literal can render correct words and still be a literal.

**Kill-tested twice, and the two prove different halves:** restoring one text node to its literal
fails the source case; renaming a key in the bundle fails both the existence and the rendering
case.

Verified: `RestaurantPaymentsScreen` **39 passed**; full suite **692 files / 11,526 passed,
0 failed**; `lint-i18n.sh` **no issues**; typecheck 0; eslint 0; bundle parity 0 missing and both
bundles +20 keys, 0 orphans.

### F32 — P1 is COMPLETE, and the plan said otherwise (round 75) — `58509694e`, `5d7cdf0b2`

Round 74 fixed a stale *blocking* claim. This round finished the job on the **progress** claim, and
the result is the same in a different key: **P1 has been done for rounds, and both the header and
its own table said two keys still needed an owner.**

| Row | The plan said | The tree says |
|---|---|---|
| `restaurant.hold_order` | DELETE | **removed** with its toggle (round 42) |
| `restaurant.auto_print_kitchen` | DELETE or BUILD | **BUILT** (round 57) |
| `restaurant.sound_chime` | DELETE or BUILD | **BUILT** (round 58) |

**Both "owner decision" rows were resolved by BUILDING the consumer**, and the evidence is live
code, not a note:

- `PaymentModal.tsx:732` — `if (!autoPrintKitchen || !sessionToken) return;` gates the KOT send.
- `PosScreen.tsx:705` — `if (soundChime !== false) playSuccess();` gates the chime.

**The load-bearing fact is that `deadSettingsKey.test.ts` holds an EMPTY `DECLARED_DEAD`.** That
list existed precisely to record keys with no reader, and its third case **fails if an entry gains
one** — so its emptiness is a measurement, not a claim. Three rounds of this campaign emptied it.

**The header was stale in the same two ways as round 74's, which is the pattern worth naming.**
Both times the work landed and the summary was not re-read. A progress header is the easiest thing
in a long plan to leave behind: it is read first, written in the same confident voice as the body,
and it sends the next reader to redo finished work. The header now names the round behind each
correction, and the guard pins it.

**The guard caught two over-broad matchers of my own before it was useful** — both recorded in the
file, because the pattern is this session's recurring one:

1. A bare `P6` mention test fired on my **correct** header, which legitimately says *"P6's third
   screen landed round 74"*. Scoped to the `Remaining:` clause.
2. Scanning every `> **` line read the **dated correction notes that QUOTE the stale text they
   replaced** as live claims. Extraction now stops at the first block — **quoted history is not a
   claim.**

**Kill-tested twice, proving different halves:** reinstating `P6 2 of 3 screens` fails the header
case; adding an entry to `DECLARED_DEAD` fails the completeness case.

Verified: `planStatusAccuracy` + `deadSettingsKey` **6 passed**; full suite **693 files /
11,535 passed, 0 failed**; eslint 0; bundle parity 0 missing.

### F33 — the evidence index's anchors, and a guard for the whole class (round 77) — `7ad64b3a3`, `417842d1c`

Round 76 checked F1's **claim** and found it stale. This round audited the **anchors** — the
`file:line` table a reviewer actually opens — and found **two more dead**, in the row I had just
corrected and the one next to it.

**F2's anchors were the worst kind of wrong.** The row cited `CartPanel.tsx:612` and `:655` for two
`|| activeWorkspace === 'restaurant-pos'` overrides. **P1 step 3 removed those overrides**, and
`order_type_prompt` no longer appears in that file **at all**. The line numbers now land on an
unrelated comment about the settings surface — which is exactly what a spotting-checker sees and
accepts.

| | The row said | The tree says |
|---|---|---|
| F2 anchor | `CartPanel.tsx:612`/`:655` (the overrides) | overrides **removed**; key read at `PosScreen.tsx:334`, `:852` |
| F1 anchor | `:306-319` = "no reader for 7 keys" | correct as the WRITE side; claim corrected round 76 |

**F2's replacement anchor is stronger than what it replaced**, and that is the point: the key is
now **read rather than forced** — `PosScreen.tsx:334` seeds state from the workspace, `:852` reads
`restaurant.order_type_prompt`, and the D2 default was raised to `true`
(`restaurantSettingsModel.ts:54`) so removing the override did not silently drop the selector.
Where the old evidence showed a workaround, the new evidence shows the setting working.

**Then the guard, because this is the third stale-anchor round in four.**
`evidenceAnchorResolves.test.ts` parses the index and requires every resolvable `path:NN` to point
at a line that exists — **21 anchors across 19 rows**, with a floor asserting the extraction found
something, so it cannot pass vacuously.

**What it deliberately does NOT do:** judge whether the line *proves* the claim. That is a reading,
not a check, and a guard that pretended otherwise would be the fifth unfalsifiable one this
session. What it catches is precisely the drift that made F2 wrong — **the file moved on and the
number stayed** — which is the mechanical half and the half worth automating.

Kill-tested: pointing an anchor at line 99999 of a real file fails it by name.

Verified: `evidenceAnchorResolves` + `planStatusAccuracy` **8 passed**; full suite **694 files /
11,542 passed, 0 failed**; typecheck 0; eslint 0; bundle parity 0 missing.

### F34 — the F19 allow-list had no stale rule, and one of my guards raced (round 78) — `148c5b310`

**First, what I did NOT do, and why.** I spent the start of this round on the open product items and
confirmed each is correctly parked rather than shy:

- **F23's inert core rails** — `acceptedCards` writes `railParams.card.acceptedCards`, and the Rust
  EDC path has **no concept of a card scheme** (`grep` for `network` in `edes/` returns only
  *transport* — Bluetooth/TCP — never Visa/Mastercard). Honouring it needs terminal-side filtering.
- **F19's `printReceipt`** — `printSalesReceipt` exists with 5+ real call sites, but **none on the
  QRIS path**, because QRIS is a manual reference tender (`PaymentModal.tsx:1068`) and the receipt
  prints from the checkout tail. The control promises a path that does not exist.

Both are product calls, as the plan says. **Reporting that accurately is worth a round**, because
the alternative is inventing a checkout behaviour to make a toggle look wired.

**Then the real find: the F19 guard had only half a rule.**
`railParamReaders.test.ts` checked that a written-but-unread key must be listed in
`ALLOWED_UNWIRED`. It **never checked the inverse** — so an entry could stay listed after its
control was wired, leaving the file asserting a defect that no longer exists.

**That is the exact rot this plan has been caught by four times** (rounds 74-77), and every sibling
guard already carries the rule: `baselineLoadSignal` fails a stale exemption, `deadSettingsKey`
fails an entry that gains a reader, `planStatusAccuracy` fails a stale header. **This one did not**,
and that asymmetry is how a defect list becomes a suppression list.

Added, plus a floor case asserting the allow-list is not empty-by-accident. **Kill-tested by
planting a real `requireTrace` reader in `PaymentModal.tsx` — it fails naming both the key and the
file**, then the plant was removed and `PaymentModal` verified clean.

**And one of my own guards raced.** The full suite failed once in `planStatusAccuracy` and passed
on re-run: another lane rewrote the plan header **between this test's read and its assertion**.
That is a race in the TEST, not a defect in the plan — so the case now carries a note saying so,
with the instruction to re-run before changing anything. **A guard that reads a shared document
must say what a concurrent edit looks like**, or the next reader "fixes" a plan that was never
wrong.

Verified: `railParamReaders` + `planStatusAccuracy` + `evidenceAnchorResolves` **12 passed**;
typecheck 0; eslint 0; bundle parity 0 missing. One full-suite failure this round,
`RestaurantMenuEditorScreen`, is the known flake — **22 passed in isolation**.

### Round 79 — the F4 campaign is CLOSED on all three settings screens, and a false alarm recorded

This round asked a question nobody had asked directly: **the round-8 `loadFailed` fix was applied
"at the source" and then patched per consumer — is it actually complete on this plan's surface,
or does one screen still lack it?**

Measured all three restaurant settings screens at HEAD:

| Screen | `loadFailed` | `reloadNonce` | Retry control |
|---|---|---|---|
| `RestaurantSettingsScreen` | `:173` | `:175` | `:506-509` |
| `RestaurantReceiptsScreen` | `:237` | `:238` | `:1314-1320` |
| `RestaurantPaymentsScreen` | `:341` | `:342` | `:1001` (round 73, mine) |

**All three have the full triplet** — the flag, the re-enable trigger, and the control. And the
receipts screen gates on a SECOND flag as well (`:1340`, `|| hw.loadFailed`), which is correct: its
values arrive from two independent reads and either can fail.

**So the F4 campaign is closed on this surface, verified rather than assumed.** That statement is
worth recording because the campaign was built in pieces across many rounds — five seeds, three
shells, four consumers — and a piece-wise fix is exactly the kind that leaves one site behind
without anyone noticing which.

#### A false alarm, recorded so the next reader does not chase it

I swept every guard in this suite for the missing-stale-rule asymmetry F34 found, and **four came
back without one** — `evidenceAnchorResolves`, `coreRailToggleReach`, `disabledFlagLatch`,
`unreadStateFlag`. **On inspection, three of those four have no allow-list at all**, so there is
nothing that can go stale:

- `coreRailToggleReach` **does have both directions** — one case asserts every rail is classified,
  one that WIRED rails are really gated, one that INERT rails are really unread. Complete.
- `disabledFlagLatch` and `unreadStateFlag` are **synthetic** — each carries explicit positive AND
  negative fixtures (`flags a latch` / `does NOT flag the same flag once it is also cleared`), so
  the rule is exercised rather than listed.
- `evidenceAnchorResolves` needs none: it has no list, it reads the document.

**The grep-shaped sweep was the wrong instrument, and saying so is the deliverable.** A guard with
no exemption list cannot have a stale one; "no `STALE` keyword" is not "no stale handling". **The
right test for this class is whether a guard's rule has both directions, not whether its source
contains a particular word** — the same lesson as the F6 mirror and the `table_number` comment, in
a third costume.

### F35 — a tested behaviour that the tests did not test (round 80) — `18dd1b4f8`

`usePosHeldCarts.ts:259-260` resumes an open bill: it strips a leading `Table <word>` from
`customer_name`, then **refuses a result that still reads `Table …`**, so a table name cannot become
the cart's customer. The case covering it set up exactly that input — `customer_name: 'Table T4'` —
**and never asserted the customer was left alone.**

**Kill-tested by deleting the guard: the suite stayed GREEN.** Twelve tests, all passing, over a
condition nothing checked. That is coverage that looks like coverage and is not — the input was
there, the outcome was not.

**Then the first fix failed the kill-test too, and that is the part worth recording.** I added
`expect(setCustomerName).not.toHaveBeenCalled()` against the SAME `'Table T4'` input — and deleting
the guard STILL passed. Tracing the code showed why: the regex on `:259` already reduces
`'Table T4'` to `''`, so `if (cust)` rejects it **independently of the `startsWith` guard**. On that
input the guard is unreachable; no assertion about it can discriminate.

**The load-bearing input had to be found empirically.** Probing eight candidates, exactly one
distinguishes: the regex strips the outer prefix but leaves a second one behind.

| `customer_name` | after the `:259` regex | `:260` guard reachable? |
|---|---|---|
| `'Table T4'` | `''` | **no** — `if (cust)` already rejects |
| `'Table 12'` | `''` | no |
| `'Table Table 5'` | `'5'` | no |
| **`'Table 5 (Table 7)'`** | **`'Table 7'`** | **YES — only the guard stops it** |

The case now uses that input, and the pair of directions finally holds: **green with the guard,
red without it, naming the line.**

**Two failures in one round, with different causes, is the lesson.** The first test checked nothing
because it asserted the wrong thing; the second checked nothing because it asserted the right thing
about an input where the branch cannot run. **A kill-test does not just validate a fix — it
validates that the input reaches the code.** That is a distinct failure mode from the four
unfalsifiable guards earlier in this session, and the only way to catch it is to run the revert and
be willing to conclude the test is wrong twice.

Verified: `usePosHeldCarts` **12 passed**; typecheck 0; eslint 0 errors. The one full-suite
failure is the known `RestaurantMenuEditorScreen` flake.

### F36 — a skip that claimed a safety net that was not there (round 81) — `7aa7192d8`

Round 80's lesson — *a kill-test validates that the input reaches the code* — applied to a SUSPENDED
test rather than a passing one.

`PaymentModalSplitBalance.test.tsx` carries `it.skip('C12 mixed-currency split …')`, and its
rationale ends by naming where the invariant IS pinned instead:

> *"That invariant is pinned instead at the source: the guard reads
> `effectiveTotalInCartCurrency` (:580-588)"*

**It was not.** The phrase appears in that comment and nowhere else in the file — no assertion, no
case. So the skip documented a gap AND a cover for it, and only the gap existed.

**Kill-tested before believing it:** swapping `effectiveTotalInCartCurrency` for `totalMinor` in
`useTenderMath.ts:180` — the exact money defect the comment says is guarded — left the suite
**GREEN**. In a mixed-currency cart that swap rings a balanced split as short by the whole rate
delta, so Complete could never enable, and nothing would have caught it.

**A stated safety net that is not there is worse than an acknowledged gap**, because it stops anyone
looking: the skip's own comment is what a reviewer would read instead of writing the case.

**Now pinned where the invariant actually lives** — the expression that computes `remaining`, since
runtime characterisation needs four currency mocks this file deliberately avoids. The case extracts
it and asserts `.toBe('effectiveTotalInCartCurrency')`.

**The file's own header was stale too, and the fix proves the contract works.** It placed
`splitComplete` at `PaymentModal.tsx:580-588`; the hook moved to `useTenderMath.ts:183-191` long
ago. That is recorded rather than silently corrected, because **the cases survived the move** — they
assert the CONTRACT ("remaining = total − Σ rows, exact BigInt"), not a location. It is the same
lesson as the C12 comment, from the opposite side: a line number is not a safety net, and a contract
is.

#### A coordination fact worth writing down

My commit reported **"nothing added to commit"** — because a concurrent lane had already landed my
exact change as `7aa7192d8`, under its own subject. AGENTS.md §7.3 predicted this ("your work may
already be in someone else's commit — check `git show --stat HEAD`"), and **verifying rather than
re-applying was the right call**: the published version carries my comment and my assertion verbatim,
and it still fails with the bug reintroduced. Re-applying would have produced a no-op diff or a
conflict over work already on the branch.

Verified: `PaymentModalSplitBalance` **13 passed / 1 skipped**; full suite **695 files /
11,549 passed, 0 failed**; typecheck 0; eslint 0; bundle parity 0 missing.

### F37 — the plan's one honestly-declared gap, now CLOSED (round 82) — `6e5acf148`

`PosScreen.integration.test.tsx:29-33` was the rare thing in this campaign: **a gap declared
accurately rather than papered over.** After removing 26 tautologies, it recorded what was still
missing —

> *"nothing asserts PosScreen's own wiring into PriceOverrideModal — i.e. that it renders when
> `overrideTarget` is set and forwards `lineDescription` / `currentPrice` … **Prefer a real test
> there over a new stub.**"*

**The advice was followable, and it was followed.** The override modal HAS broad coverage
(`PriceOverrideModal` `.test` / `-Sync` / `-KeyboardEdgeCases` / `-PriceStep`), but every case
renders it in **isolation** — and the one test that opens it through `PosScreen`
(`cart_panel_badge_click_opens_fastpin_overlay`) only **cancels** it, reading no prop. So
`PosScreen`'s own wiring was unguarded while looking covered from two directions at once.

**Kill-tested as a real gap, not a theoretical one.** Replacing the `lineDescription` argument
with a literal left the suite **GREEN** — while the modal rendered the literal in place of the
item name and price. The operator's only confirmation of **which line** they were overriding would
have been wrong, and nothing would have said so.

**Two cases now fail on that revert**: the behavioural one (opening the modal through `PosScreen`
and reading `.price-override-item`) and a source-level guard that the forwarded value still carries
both the item and its price.

**The case was added where the harness already existed, which is the note's own advice.**
`PosScreenDeductionLocation.test.tsx` already clicked the per-line Override button for an unrelated
assertion, so closing the gap needed no new manager-override setup — the missing half was four
lines of assertion, not a new fixture. **A declared gap with a harness one file over is cheaper to
close than to re-describe.**

**The note's line reference had drifted** (`:668-672` → `:1386-1392`), and the replacement records
both the drift and the closure so a later reader does not re-open it.

#### Two rounds, two shapes of the same defect

F36 was a skip whose comment **claimed** a pin that did not exist. F37 is a note that **declared**
a gap that did exist. Both were found by disbelieving the prose and running the revert — and only
the second was honest. **The distinguishing test is not how a comment reads but whether a bug
reintroduced at the place it names fails the suite.**

Verified: `PosScreenDeductionLocation` **7 passed**, with `PosScreen.integration` **86 across both**;
full suite **695 files / 11,551 passed, 0 failed**; typecheck 0; eslint 0; bundle parity 0 missing.

### Round 83 — F8's sidebar gate verified complete, and a grep-shaped false alarm recorded

Rounds 80-82 all found real defects by disbelieving prose and running reverts. This round applied
the same method to F8 and **found nothing** — which is the result worth recording, because both the
method and the negative outcome are reusable.

**F8's sidebar gate, verified at HEAD.** `RestaurantSidebar.tsx:268-272` derives
`canEditSettings` from `hasGrantedPermission(session.permissions, 'settings:edit')` when the session
carries grants, falling back to the role when it cannot answer — and `:288-289`
(`gateBlockedByPermission`) picks the badge wording by WHY the row is blocked. **Both halves are
pinned, and the second one deliberately:**

| What | Where |
|---|---|
| The gate disables on a missing grant | `RestaurantSidebar.logic.test.tsx:98-105` |
| The gate enables on a present grant | `:107-113` |
| The Owner wildcard `['*']` is accepted | `:115-121` |
| The badge does NOT say "Manager+" to a manager | `:124-137` |
| The role prop cannot bypass the gate | `:151-172` |

**Kill-tested by inverting the `gateBlockedByPermission` condition** — and the suite failed,
naming the case. So the branch is guarded, and the coverage is not decorative.

#### The false alarm, and why it was worth raising before dismissing

My first pass grepped for `"Needs permission"` and found **zero test hits**, which looked like the
F8 label branch was unasserted. **Two things were wrong with that:**

1. The tests assert the localized **key** and the DOM, not the English literal — the same
   `grep`-shaped error as F1's `table_number`, where the only hit was a comment recording a
   removal. **A search for a string is not a search for the behaviour.**
2. The label check was in `RestaurantSidebar.logic.test.tsx`, a file I had not opened because I
   grepped the two suites whose NAMES mention the sidebar.

**The instructive part is the test's own comment** (`:132-136`): it says the earlier F8 cases
*"assert disabled/enabled, never what the disabled row says"*, and closes that gap. So a previous
lane already found this exact hole, fixed it, and documented why. **The right outcome of
rediscovering it was to confirm and stop, not to add a second case.**

**And the 1,135 English fallback children repo-wide are the established Fluent idiom, not
defects** — `<Localized id=…>English</Localized>` supplies a fallback the real bundle overrides,
and `products.id.ftl:11` carries the Indonesian value. Checked because a hardcoded English string
inside a `Localized` reads like one.

**A round that verifies and reports "complete, here is the proof" is a real result.** The failure
mode it guards against is a lane that finds nothing, assumes it missed something, and edits code
that was already correct.

### Round 84 — the payment popup's money-safety invariants, verified at HEAD

The second consecutive audit round. Rounds 80-82 found three real defects on these surfaces; this
one found none, and the value is the **specific invariants now confirmed rather than assumed**.

#### The idempotency id has exactly the right lifetime

`attemptIdRef` guards against a double sale on replay, so its lifetime is money-critical. Every
assignment in the file:

| Line | Assignment | Correct? |
|---|---|---|
| `:233` | lazy init when `null` | yes — eager `useRef(crypto.randomUUID())` evaluates per render |
| `:382` | re-mint on the `open` transition | yes — a fresh basket needs a fresh id |
| **anywhere else** | **none** | yes — nothing re-mints mid-attempt |

That last row is the load-bearing one: the QR confirm callback **can legally fire more than once**
for one QR (a poll returning pending, then succeeding twice), and every firing carries the same id
so the backend's replay guard returns the FIRST receipt instead of ringing a second sale
(`:800-808`). A third assignment site anywhere would defeat it silently.

The doc comment above it is the best kind of defensive writing: it explains why the id is
attempt-scoped rather than mount-scoped, **and** why `useRef(crypto.randomUUID())` would read as a
bug waiting to be "fixed" by moving it into state. A future lane that simplifies it now has to argue
with the file.

#### The early return is a render short-circuit, and the doc says so

`:1539` `if (!open && !leaving) return null;` — **verified to sit AFTER the last hook** (`:1537`),
which is what makes the comment's claim true: the host keeps this component mounted and toggles
`open`, so refs survive Cancel and re-open. If the return ever moved above a hook, the id would
reset mid-attempt and the comment would be describing a mechanism that no longer exists.

#### The one `exhaustive-deps` disable is justified in writing

`:420` suppresses the rule, and `:411-419` says why: `onCustomerChange` is routed through
`notifyCustomerChangeRef` (assigned during render at `:193`, so it stays current), and the
`useState` dispatchers are declared BELOW the effect, making them a `use-before-declaration` error
if listed. **Both halves check out** — the ref really is render-assigned, and the setters really
are below. A suppression with the reasoning attached is not a debt; a suppression without one is.

#### What was checked and found clean

- **The reset effect** (`:378-421`) clears 18 pieces of per-attempt state on `open`, including
  `showQr` / `qrReference` (`:391-392`) — the comment's "stay off this list" refers to the DEP
  ARRAY, not the body, and both readings are correct.
- **`selectedCustomerProp`** is used only to initialise state (`:165`) and in the reset. That is
  correct here rather than a missing-sync bug: **only the retail screen passes it**
  (`RetailPosScreen.tsx:1572`, `:1740`), and the restaurant POS leaves it `undefined` so the modal
  manages the customer internally — the two modes the `:404-409` comment describes.

**Two consecutive rounds ending in "verified" rather than "fixed" is the expected shape near the
end of a campaign**: the cheap defects are gone, so the remaining work is confirming that the
subtle ones are actually held — and recording it so the next reader does not re-derive it.

### F38 — the shift-refusal toast was hardcoded English on FIVE sites (round 85) — `223b7a67f`

This round went to the **running tablet** instead of the source, and the device found what three
rounds of reading had not.

**Live evidence, all from the connected app** (`adb-e45e28d9-lFE6yH`, build at `0.0.41`):

- The restaurant POS renders with **order-type, Table #, Customer and Guests** all visible.
- **Both store DBs on the device hold ZERO `restaurant.*` rows** — so every one of those controls is
  rendering from the unset-key fallback. That is the F4/P1 **default trap working live**: the model
  default for `guest_count` is `false`, but the field shows, because the gate is `!== false` on an
  ABSENT prop. Verified against the real database rather than the test fixture.
- Tapping a product with no shift open produced **"Open a shift first"** — and that toast is where
  the defect was.

#### The defect

`retail-toast-open-shift-first` existed in **both** bundles (`sales.ftl:846`,
`sales.id.ftl:778`) and **retail already used it** — while **five production sites hardcoded the
English literal**:

| Site | Now |
|---|---|
| `PosScreen.tsx:528` (barcode guard) | `requiredLocalized(l10nRef.current, …)` |
| `PosScreen.tsx:592` (pay guard) | same |
| `usePosHeldCarts.ts:140` (open-bill guard) | same, via a new `l10nRef` param |
| `usePosCartActions.ts:138` | same, `l10nRef` already present |
| `CartActionBar.tsx:116` | same, `l10n` direct |

So an Indonesian operator read **English on the restaurant path and Indonesian on the retail one** —
the same "two surfaces, one string" shape as F6 and F29, in the i18n dimension.

#### The test already knew, and said so in the right words

`CartActionBar.test.tsx:180-182` carried this note above the assertion:

> *"Defect noted, not asserted as correct: the toast message is a hardcoded English literal
> (CartActionBar.tsx:72), the only string in this component with no Fluent key."*

**That is exactly how to record a defect you are not fixing** — the assertion does not pretend the
literal is correct, and the reason is written where the next reader will hit it. Correcting it was
then mechanical rather than archaeological.

#### The assertion had to change shape, and that is the finding's sharp edge

My first replacement asserted the toast carried the key — and **failed**, because this harness
builds a real bundle from production `sales.ftl` and
`retail-toast-open-shift-first = Open a shift first` is the **same sentence the literal was**.

**A value assertion could never have caught this defect, in either direction.** That is precisely
why the original note sat there: the toast reads identically whether the fix is present or not. The
discriminator had to be the **source** (no literal, key present), plus a shape assertion the
harness can see. For `usePosHeldCarts` the fix is provable behaviourally instead — its new
`l10nRef` stub **echoes the id**, so `«retail-toast-open-shift-first»` in the toast proves the
localized path ran. Kill-tested: restoring the literal fails it by name.

#### Recorded, not fixed — the empty state contradicts its own guard

The screenshot shows the cart empty state reading **"Tap a menu item to start the order"** while the
header reads **"No active shift"**, and tapping does nothing but warn. **`CartPanel` already
receives `activeShift`** (`:135`, `:269`, `:949`) so it could condition that line, but the empty
state does not mention the shift at all.

**Not changed here, deliberately.** The honest fix changes what the empty cart says in a product
surface, and the wording is an owner call — the same line the plan has drawn for F19/F23. It is
recorded with its evidence (the screenshot and the render state) so the decision is made against
the running app rather than a description of it.

Verified: full suite **695 files / 11,552 passed, 0 failed**; `lint-i18n.sh` **no issues**;
typecheck 0; eslint 0 errors; bundle parity 0 missing.

### Round 86 — the payment popup driven END TO END on the tablet

Round 85 used the device to find a defect. This round used it to **execute the goal's named happy
path** and confirm the money behaviour that three earlier rounds only read.

The run, on `adb-e45e28d9-lFE6yH` at `0.0.41`:

| Step | What happened |
|---|---|
| Sidebar popover | opened; shows owner identity, Table Management / History / Kitchen Display, and `Open Shift` |
| Shift open | header changed `No active shift` → **`1m`** elapsed |
| Add item | `1 × Americano (Hot/Iced) @ Rp 2.500.000` with Override / Remove |
| Charge | `payment-modal` opened, **Total Due `Rp 2.500.000`** |
| Tender grid | **Cash · Card · QRIS · Credit · Open Bill** all render, `cash` checked by default |
| Complete | **disabled** at `0.00` tendered |
| `Exact` | filled the amount, **Complete enabled**, `Change Rp 0` |

**The three money behaviours verified here are the ones this plan spent rounds pinning in tests:**

1. **The `sufficient` gate** (`useTenderMath.ts:157-165`, F37's neighbourhood) really does disable
   Complete on an un-tendered cash sale — observed, not inferred from a passing case.
2. **`Exact` fills the payable total** and the change resolves to **zero**, so the
   `effectiveTotalInCartCurrency` path that F36 pinned at the source is correct at runtime too.
3. **All five core rails render.** This is the live confirmation of **F23's** measurement: the
   `cash` / `card` / `credit` toggles are INERT, so the tenders appear regardless of their stored
   state. A reader who doubted the pinned classification now has the running app agreeing with it.

#### One false alarm, caught before it was reported

My first read of the tenders was that they had **`aria-label: null`** — which looked like an
accessibility defect on four buttons. **It is not.** They are `<label>` elements wrapping a radio
`input`, and the accessible name comes from the label's own text:

```
{ text: "Cash", type: "radio", checked: true, name: "payment-method" }
```

A proper radio group with accessible names, cash preselected. **Reporting it would have been a bug
report about correct markup** — the second false alarm this session (F8's badge was the first), and
both were caught by asking what the structure actually is rather than what one property reads as.

**This is what the device is for.** Three rounds of source-reading found the logic sound; the run
confirms the assembled app behaves that way, on a real shift, with a real cart, through the real
modal — and the screenshots are attached as evidence for the two claims above.

No code changed. Full suite unchanged at **695 files / 11,552 passed**, typecheck 0, eslint 0.

### Round 87 — the sidebar settings round-trip, and the WAL that hid it

Driving the sidebar's Settings surface end to end on the tablet — the goal's other named surface —
produced the first **confirmed write round-trip** this plan has had on real hardware.

#### The run

| Step | Observed |
|---|---|
| Sidebar popover | `Close current shift` · Table Management · History · Kitchen Display · **Menu Editor** · **Settings** — all enabled |
| Settings screen | 9 toggles, each `role="switch"` with a stable id |
| `Auto-Print KOT` | off → **tapped on** |
| After tap | header **"Unsaved changes"**, Save **enabled** |
| Save | header **"All changes saved"**, Save disabled again |

**The six toggles whose defaults this plan pinned render exactly as predicted**, and `guest_count`
is the interesting one: its model default is `false` (`restaurantSettingsModel.ts:57`) yet it renders
**ON**, because `PosScreen` maps an unset key to SHOW so the field cannot vanish for a merchant who
never saved — the D2 default trap, now **observed rather than argued**.

#### The write, proven at the database

```
key=restaurant.auto_print_kitchen value=true at=2026-10-09T17:37:02.446Z
terminal=android-8be93155b5cd4d43a23940e5a61c5d62
```

Nine keys written in one batch at `17:37:02`, plus **`shifts` = 1 row** (the shift opened last round)
and **12 `setting_updated` rows**. So this screen's save path, the batch write, the audit trail and
the shift lifecycle all work on the real device — not just in the suite.

#### ⚠️ The near-miss: I read "nothing was written" and it was my measurement

My first read said the save persisted **nothing** — 0 rows in `settings`, 0 in `setting_updated`,
and **0 in `shifts`** despite the app showing a running shift timer. The second fact is what exposed
the error: a shift that visibly exists cannot have zero rows.

**The cause: SQLite WAL mode.** The app writes to `store-…sqlite-wal` (4.1 MB, modified one minute
before I looked) and my `adb exec-out cat` pulled only the main `.sqlite` file. Reading that alone
shows the state as of the last checkpoint — which is why `shifts` was "empty" while the UI counted
minutes.

**This is round 64's lesson in a second costume.** Then, the mistake was reading a store database
the POS had stopped using; here it is reading a database **without its write-ahead log**. Both are
"the instrument lied, not the app", and both were caught by a fact that could not be explained
otherwise — there, an absent row that should have been written; here, a shift timer with no row.

**The rule worth keeping: a bare `.sqlite` pull is not a database.** Pull `-wal` and `-shm` with
it, or checkpoint first. Nothing was reported as a defect, and nothing should have been.

No code changed. Full suite unchanged at **695 files / 11,552 passed**, typecheck 0, eslint 0.

### F39 — the CSP blocked the audio the merchant had enabled (round 88) — `045a959e7`

**Found by reading the WebView console on the tablet — the only place it was visible.**

```
error [security]: Loading media from 'data:audio/mp3;base64,…' violates the following
Content Security Policy directive: "default-src 'self'". Note that 'media-src' was not
explicitly set, so 'default-src' is used as a fallback. The action has been blocked.
```

**The chain, end to end.** `utils/interaction.ts:44` builds its audio URL with
`new URL('../assets/sounds/' + filename, import.meta.url)`. `click.mp3` is **1,536 bytes** — under
Vite's 4 KB `assetsInlineLimit` — so **the bundler inlines it as a `data:` URL**. Both shells' CSPs
name `data:` for `img-src` and `font-src` but had **no `media-src`**, so audio fell back to
`default-src 'self'` and was **blocked**.

**It is a feature the merchant turned on.** `pos.interaction_sound` and `restaurant.sound_chime`
are both settings this plan *wired and verified as read* (rounds 58, F21). With this policy the tap
feedback and the order chime **cannot play in a shipped build** — and the failure is silent, a
console line nobody opens on a till.

**Why every source-reading round missed it:** the defect is in no `.ts` file. Each half is
individually correct — the code builds a valid URL, the asset exists, the setting is read — and the
policy is a build-config interaction between Vite's inlining and a Tauri key. **It took the running
app to see that the two correct halves compose into nothing.**

**The fix names the sources the audio actually needs**, mirroring `img-src` deliberately:

```
media-src 'self' data: asset: https://asset.localhost
```

`data:` is not a widening past what is already bundled — the 1.5 KB sound is *in* the app, so the
clause cannot fetch anything off-device. Pinned by `cspMediaSrcAllowsAudio.test.ts`, which reads all
two shells × `csp`/`devCsp` (with the floor `=== 4` so a reduced population cannot read clean) and
fails naming the shell and key when a clause is missing.

#### F23's inert rails, observed live

Before the console check, the run produced a second confirmation. The Payments screen rendered all
**11 rail toggles**, and — with the device's store DB holding **zero rows** — each core rail came
from `CORE_DEFAULTS` rather than a persisted row. Tapping **Card** and **Cash** off flipped the
switches and left the screen reporting **"All changes saved"** with **Save disabled**.

**That is F23's pinned hazard, seen rather than argued.** But the finding is narrower than it first
looked: a **non-core** rail (Midtrans) behaved identically, so the toggles are not merely inert in
the modal — **no rail toggle marks this screen dirty when the rails come from the defaults**, so the
change cannot be saved at all. The unit case for exactly this (`:225`, "toggling a rail onto a dirty
screen enables Save") passes, because its fixture supplies `card` as a **persisted** row and takes
the `match` branch of `mergeCoreRails` instead of the default branch.

**Recorded as an open defect with its reproduction, not fixed here.** The fix changes dirty-tracking
for a screen whose save semantics are the owner's call (F23 already parks the core-rail behaviour),
and it needs a fixture that mirrors the device — no persisted rails — which is a test-design change
worth making deliberately. What this round contributes is the reproduction and the reason the
existing case does not catch it.

**Two consecutive device rounds have now found what source-reading could not** (F38, F39). The
console and the live DOM are instruments the suite does not have.

Verified: full suite **696 files / 11,555 passed, 0 failed**; typecheck 0; eslint 0; bundle parity
0 missing; both JSON configs parse; the diff is exactly four lines, one `media-src` clause per
key.

### F40 — the payments screen's rail toggles do not persist on the tablet (round 89) — ✅ FIXED (round 90, `267e23e9e`)

<!-- ⚠️ CORRECTED 2026-10-18 (round 182). This heading read '— OPEN' for 92 rounds. F40 was
     FIXED one round after it was filed, and the fix's own block 50 lines below this heading
     says so in its title: 'F40 — CAUSE FOUND AND FIXED (round 90) — 267e23e9e'. The heading was
     never re-read. Re-verified this round against the tree rather than the prose: the finally
     seed is at RestaurantPaymentsScreen.tsx:542-545, and RestaurantPaymentsScreen.test.tsx:1425
     mocks getPrimary -> null (the device's exact condition) and asserts 'Unsaved changes'. -->

**Status re-verified 2026-10-18 (round 182): FIXED and COVERED.** The round-89 text below is kept
as the negative result that led to the fix. To confirm it rather than trust it, I read the tree:

  · the fix's conditional baseline seed is present at `RestaurantPaymentsScreen.tsx:542-545`
    (`if (originalsRef.current.drafts.length === 0)` … `draftsRef.current.map(...)`);
  · the regression cases exist at `RestaurantPaymentsScreen.test.tsx:1425+`, in a describe block
    named *'no primary location still tracks dirty (F40)'*, mocking `getPrimary -> null` — the
    device's condition that round 89's mocks had supplied a location for;
  · both suites run green (part of the 50 the payments screen carries).
A round that **did not close its finding**, recorded as such because the negative result is the
deliverable.

#### The device evidence

On `adb-e45e28d9-lFE6yH`, with the store's `local_payment_methods` table holding **zero rows**:

1. The Payments screen renders 8 rail cards — `cash`, `qris`, `card`, `midtrans`, `stripe`,
   `open_bill`, `credit`, plus the add-rail form.
2. Toggling **cash**, **card**, **open_bill** or **midtrans** off flips the switch.
3. The header stays on **"All changes saved"** and **Save stays disabled** — read from React's
   own props (`memoizedProps.disabled === true`), not only the DOM.
4. Re-reading the table **with its `-wal`** afterwards shows **still zero rows**.

**So the operator's change cannot be saved at all.** Every card's label is the `CORE_DEFAULTS`
string (`"Card / EDC Terminal"`), confirming the screen is on the defaulted branch.

#### What was checked, and ruled out

| Hypothesis | Result |
|---|---|
| The load effect re-runs and re-seeds the baseline | **ruled out** — a re-run would emit its failure toast; none appears |
| `handleToggleCode` never reaches `setDrafts` | **ruled out** — the collapsible card's `isExpanded` side effect fires, so React's `onChange` ran |
| The three fake cards I first saw | corrected — `"GoPay"` was the **add-rail placeholder**, not a card |
| My first DB read ("zero rows, so nothing writes") | corrected twice — first the missing WAL (round 87), then the misread placeholder |

#### What this round contributed, and what it did NOT

`RestaurantPaymentsScreen.test.tsx` gained three cases covering the **defaulted** branch, which
had no test: the pre-existing case supplies `card` as a **persisted** row and therefore exercises
`mergeCoreRails`'s `match` branch, while the tablet is on the `else` branch.

**They pass — and that is the honest problem.** They pass against the real component, so **they do
not reproduce the device bug.** jsdom and the device disagree on the same input, which means the
cause is not in this component's dirty logic *as the mocks exercise it*. The cases are committed
with that stated in their own header, so nobody reads them as proof the defect is covered.

**`Save` being unreachable for the operator is the real defect and it stays open.** The next step is
to find what the mocked load omits — the mock returns `[]` from `getLocalPaymentMethodsScoped`
while the device goes through the real IPC and a resolved location, and that gap is where to look.

**A round that ends `OPEN` with a reproduction, three ruled-out hypotheses and an admitted
non-reproduction is worth more than one that ships a speculative fix.** The alternative here was to
change dirty-tracking on a screen whose save semantics are already an owner question (F23) on the
strength of a mechanism I had not isolated.

Verified: full suite **696 files / 11,558 passed, 0 failed**; typecheck 0; eslint 0; bundle parity
0 missing.

### F40 — CAUSE FOUND AND FIXED (round 90) — `267e23e9e`

Round 89 left this OPEN because I could not isolate the mechanism. The next round found it, and the
answer was in the `dirty` guard all along.

#### The mechanism

```ts
originalsRef = useRef({ drafts: [], defaultEdcTerminalId: '' })   // :326
if (primary) { … originalsRef.current.drafts = fullDrafts.map(…) } // :377-395, the ONLY seed
dirty = (loading || originalsRef.current.drafts.length === 0) ? false : …  // :534
```

**When `primary` is falsy, the only seeding site never runs.** But the screen still renders rails,
because `drafts` comes from the **useState initializer** (`:248`), which builds the core set from
`CORE_DEFAULTS` independently of the load. So:

- rails **render** (initializer) — which is why this looked like a working screen;
- the baseline stays the initial **`[]`**;
- `dirty` short-circuits at `length === 0` and returns **false for ever**;
- Save is permanently disabled, and the operator's toggle **cannot be persisted at all**.

That is exactly the tablet state: an empty `local_payment_methods` table, rails visible, toggles
flipping, `Save` disabled, and zero rows after every attempt.

**Why `mergeCoreRails` was a red herring, and why round 89's cases passed.** I had focused on the
two `mergeCoreRails` branches (persisted vs defaulted). Both are fine — the defect is not in how
rails are *built* but in whether the **baseline is ever seeded**. jsdom passes because the test's
`getPrimary` mock returns `{ id: 'loc-1' }`, taking the `if (primary)` path; the device returns
nothing, taking neither. **The mocks were more generous than the device.**

#### The fix

The load's `finally` seeds the baseline from the **current drafts** when it was never seeded,
before clearing `loading`:

```ts
if (!cancelled) {
  if (originalsRef.current.drafts.length === 0) {
    originalsRef.current.drafts = draftsRef.current.map((d) => ({ ...d }));
    originalsRef.current.defaultEdcTerminalId = defaultEdcTerminalIdRef.current;
    setDirtyVersion((v) => v + 1);
  }
  setLoading(false);
}
```

Seeding from the shown list means the screen starts **clean** and every later edit is correctly
dirty — the behaviour the loaded path already has. Two refs carry the values in rather than adding
`drafts` to the dependency array, which would re-run the whole load on every toggle.

**Two lint errors in my first version, both real and both fixed rather than suppressed:**
`no-unsafe-finally` for a `return` inside `finally`, and `react-hooks/exhaustive-deps` for the two
values the finally block reads. The refs are the honest resolution — they express "read the current
value without depending on it", which is exactly the requirement.

#### Tests, and why round 89's were the wrong shape

Two cases now mock `getPrimary` → `null`, the device's condition, and assert Save becomes **enabled**
after a rail toggle and the header reads **"Unsaved changes"**. **Both fail with the fix disabled** —
verified twice, before and after the refactor.

Round 89's three cases passed because they varied the RAIL LIST while leaving `primary` truthy.
**They tested the wrong variable.** The corrected header note now says so, since a reader who trusted
them would think this surface was covered.

**The lesson is the one F35 taught, one layer out:** a kill-test proves the input reaches the code —
and a MOCK can stop the input reaching the code just as effectively as a wrong fixture value. Here
the mock supplied a location the device does not have.

#### Round 92 — the fix's own guard is load-bearing, proven by kill-test

The F40 fix seeds the baseline **conditionally** (`if (originalsRef.current.drafts.length === 0)`),
and that condition is not decoration. Removing it — re-seeding unconditionally in the `finally` —
**fails three existing tests**, which is how the reason was confirmed rather than assumed:

> `draftsRef.current` is assigned **during render**, so at `finally`-time it holds the **previous**
> render's drafts. When the loaded path has already queued `setDrafts(fullDrafts)` at `:406`, an
> unconditional re-seed would write the *pre-load* list into the baseline while `drafts` becomes the
> *loaded* list — and the screen reports **dirty the instant it finishes loading**.

The `length === 0` guard is what makes the fix touch only the path where the loaded seeding at
`:407` **never ran**. **A `finally` that reads a ref is reading a render-lagged value**, and the
guard is the thing that keeps that lag from mattering.

A fourth case now pins the sequence that would expose it: **load fails → Retry succeeds → the screen
comes back clean**, with Save disabled, and a subsequent edit still correctly dirty. It guards
against trading a **stuck-clean** screen for a **stuck-dirty** one, which is the plausible way a fix
for this defect goes wrong.

**The `:407` seeding being unconditional is what makes the whole thing safe**, and it was worth
checking rather than inferring: on the loaded path, drafts and baseline are always re-seeded
TOGETHER, so the two can never drift. My conditional seed only ever runs where that pair was never
written.

**Not verified on the device.** The tablet runs the installed APK, which predates the fix, and a
rebuild (or the HMR dev path) is a heavier, user-visible action than this round should take
unprompted. The evidence here is the suite plus the kill-tests; the device confirmation is recorded
as outstanding rather than claimed.

Verified: full suite **696 files / 11,561 passed, 0 failed**; typecheck 0; eslint 0 errors; bundle
parity 0 missing; the guard kill-tested in both directions.

### F41 — a typed accessor was counted as a reader (round 93) — `57cb01760`

The F26/F27 sweep has now been wrong twice in the same direction, and this round found the second
instance.

**The starting point was another lane's D6 narrowing**, which I verified rather than trusted: the
printer's `format_money` (`receipt.rs:251-275`) applies `show_currency` and `decimal_separator` and
has **no grouping step**, so `currency.thousands_separator` is stored, settable, and read by **no
formatter**. Their record holds.

**Then the question the sweep should have answered.** `CURRENCY_THOUSANDS_SEPARATOR` has
`get_`/`set_` in `typed.rs:657/662` — and my sweep counted that file as a **reader**, so it passed.

**The flaw: a definition is not a use.** `typed.rs` names the constant twice, inside an accessor
PAIR. A getter nobody calls and a setter nobody calls are the *shape of a dead key*, not evidence of
a live one — the same failure as F36 (a skipped test claiming a pin) and F29 (a comment counted as a
consumer), now in a third costume.

#### The fix, and the fix's own fix

My first version of the check was **per-file**: look for consumer-ish words (`format!`, `group`, …)
anywhere in the file and treat any hit as proof the key is live. **It did not fire** — because
`typed.rs` contains `format!` in an unrelated function for `redis.cache_ttl`, so the whole file was
judged a consumer.

**A kill-test caught it**, which is the only reason the check is per-FUNCTION now: it splits on the
`pub fn` boundary so a consumer elsewhere in a file cannot vouch for an accessor here.

#### What the corrected rule surfaced

With the rule working, the sweep went from **passing** to reporting **23** keys. Those needed
triage, not a blanket allow-list:

| Class | Keys | Verdict |
|---|---|---|
| **Genuinely dead** — a complete accessor pair, zero production references | `PG_SYNC_*` (6), `RATE_SYNC_INTERVAL`, `RATE_SYNC_BASE_CURRENCY`, `CURRENCY_THOUSANDS_SEPARATOR` | **9 recorded defections** |
| Read by the **UI over IPC**, never named in Rust | `STORE_*` (4), `CURRENCY_*` (3), `BRAND_*` (3), `SYNC_*` (2), `TAX_ROUNDING_MODE`, `CREDIT_*` (2) | **false positives of a Rust-only sweep** |
| Already classified | `CURRENCY_*` partial | covered |

**The second row is why this is a scoped map and not an allow-list.** The sweep scans Rust only,
while a renderer read arrives as a string over `get_setting_scoped` — `store.address`, for instance,
is rendered by `StoreInfoCard.tsx:43` and `TopologyScreen.tsx:673` and appears in **no** Rust file.
Blanket-listing all 23 would be exactly the anti-pattern this session has spent rounds removing, so
each entry names the UI consumer that proves the key live, and a key with no consumer in **either**
layer still fails.

**Nine dead keys is the real yield**, and every one has the same signature: **`grep` finds a getter,
and a getter reads like coverage.** The two sync families even carry defaults that are never
consulted (`"360"`, `"USD"`).

**Not fixed — recorded.** Wiring a sync interval or a Postgres connection string is a feature, not a
reliability repair; what this round establishes is that the storage API exists and nothing acts on
it. `ACCESSOR_WITHOUT_CONSUMER` now carries the evidence per key.

**Kill-tested twice:** the per-file version (which is how the per-function fix was found) and the
final rule, by removing `PG_SYNC_HOST` from the map and watching the sweep fail naming it.

Verified: full suite **696 files / 11,562 passed, 0 failed**; typecheck 0; eslint 0; bundle parity
0 missing.

