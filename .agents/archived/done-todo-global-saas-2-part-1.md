## Memo lifecycle (adopted §C, merged with former §14)

Two Memo types, adopted 2026-09-05 — Organization Memo (owner/admin, every
registered terminal) and Location Memo (owner/admin/manager, every terminal of
one selected location; v1 rule — multi-location targeting has since landed,
2026-09-07, `4df091d3` + `b40593a0`, see todo-global-saas-3.md). Proposed rules:

- managers may create and edit Location Memo drafts within their assignment
  scope; only owner/admin create Organization Memos;
- publishing requires the same scoped write permission as creation;
- published content is immutable; corrections create a new revision;
- the author picks a duration of 12h, 24h, 3d, 7d, or 30d; 24 hours is the
  default;
- the author or a holder of the `memo:stop` permission may stop a published
  Memo before its duration ends; stopping is a first-class state, distinct
  from natural expiry; *(ruled 2026-09-07: option A2 — `memo:stop` granted to
  the Owner and Admin presets, author short-circuit preserved, everything
  else deny-by-default; fallback A1 reuse `memo:write`. Rationale in the
  ruling section at the end of this file.)*
- authoring, stopping, and archiving lock at `expiresAt` like other
  administrative features; Memos already active keep displaying until their
  duration ends (at most 30 days);
- acknowledgement is optional by default, with a future per-Memo required flag;
- the target terminal is read-only and may acknowledge receipt;
- the author or a scoped admin/owner may archive a Memo;
- stopped and expired Memos remain archived for 30 days before deletion or
  anonymization *(ruled 2026-09-07: fixed 30-day window — the `archived` sweep
  is unblocked)*; the draft-expiry clause this bullet used to carry was
  dropped the same day — a draft is visible only to its author (`memo.rs:61`),
  so a stale draft leaks nothing and no `Draft → Expired` arm is added;
- active Memos display on the staff login screen and lock screen, plus a
  dismissible chat-bubble overlay pinned bottom-left every 15 minutes
  (30s per cycle; on KDS
  the interval doubles to 30 minutes — kitchen traffic cannot afford a
  15-minute interruption — and the cadence must be implemented as 2× the
  shared base interval, never a second independently-tuned constant);
  when both types are active they stack with Location above Organization
  *(ruled 2026-09-07: "staff login screen" means once the staff PIN pad is
  up — after authentication, via the existing session-scoped read; no
  pre-auth Memo read will exist; amended 2026-09-07, `eef79ebd`: the
  notification surface was redesigned from a top-sliding bar to a
  bottom-left chat bubble at the owner's direction)*;
- stopping or expiry removes the Memo from every surface immediately;
- the notification's visual design is TBD — the working candidate is the
  tooltip treatment with a close button revealed on hover or first click, so
  dismissal on a no-mouse (touch) environment takes two interactions and
  cannot happen accidentally.

Memos use the states `draft`, `published`, `queued`, `delivered`,
`acknowledged`, `stopped`, `expired`, and `archived` (`stopped` records a
deliberate early end, distinct from natural expiry). There is no `read` state:
the display surfaces are passive, so only terminal receipt and explicit
acknowledgement are measurable. Memo delivery is confirmed when the target
terminal reports receipt (`delivered`); operator acknowledgement
(`acknowledged`) is optional and tracked as a separate state (from former
§12's Memo clause).

> **Implemented as two orthogonal machines, not one 8-state list — the spec
> above is now stale and should be read as superseded on this point.**
> `cf69ec3c`/`7fed26cc`/`ebddda1f` landed:
>
> - `MemoStatus` (5): `draft → published → {expired | stopped} → archived`
> - `DeliveryStatus` (3), **per recipient, per terminal**: `pending →
>   delivered → acknowledged`
>
> `queued` became `DeliveryStatus::Pending`; `delivered`/`acknowledged` moved
> onto the recipient row, not the memo. The module doc at `memo.rs:13-17`
> gives the reason, and it is the right one: *"conflating them
> is the classic memo bug"* — a Published memo legitimately has Pending
> recipients while a terminal is offline, which a single linear machine cannot
> express. The schema CHECK constraints mirror the enums exactly
> (`20260909_memos.sql:26-27,73-74`), so code and storage agree.
>
> **Why this is recorded rather than fixed in place:** the 8-state list above
> is adopted policy §C, so rewriting it is the owner's call, not a
> drive-by. But leaving it as-is is the worse option — the next agent to read
> "Memos use the states … `queued` … `acknowledged`" may well "correct" the
> working two-machine design to match the spec and break offline delivery.
> Anyone picking up Memo work should read the two enums as normative.
>
> Verified 2026-09-06: no inconsistency between the domain enums and the
> schema — all 5 + 3 states are persistable and nothing in the enums lacks a
> CHECK arm.

## Shifts (adopted §D)

Keep Shifts in Operations with `manager+` access for active tiers. Scope all
reads and mutations to assigned locations. Basic open/close, break, handover,
and shift history remain role-only. Advanced scheduling, forecasting, or
labor analytics may become a Pro+ entitlement later, but should not block the
first operational implementation.

## Downgrade behavior (adopted §J, merged with former §11)

A downgrade must not interrupt an active sale or delete customer data. Mark
resources above the new quota as `over_quota`, keep existing data readable, and
block new creation, registration, expansion, or premium mutations. Show owners
which resources are affected and offer archive-or-upgrade remediation. Retain
historical records according to the tenant's retention policy. Active sales
are not interrupted mid-transaction; premium data remains retained under the
data-retention policy.

## Entitlements beyond tiers (from former §10)

The server returns features, quotas, add-ons, billing state, trial state,
expiry, grace policy, and Enterprise overrides. UI `minimumTier` values are
configuration hints; final access uses server-issued feature entitlements.

## Offline synchronization (from former §12)

Use an outbox with `pending`, `sending`, `delivered`, retryable-failure, and
permanent-failure states. Every mutation carries a tenant/scope, aggregate ID,
and idempotency key. Retries use backoff; aggregate ordering is preserved;
conflicts are visible rather than silently overwritten. Offline Queue visibility
is available to all active tiers; Cloud Sync and advanced conflict tools are
Plus+.

## Audit baseline (from former §13)

Premium and Enterprise receive full business audit logging. Paid tiers
retain basic security events: failed login, role changes, terminal
registration, topology Apply, license changes, and destructive actions. Full
plans add longer retention, filtering, export, and compliance views. Free has
no tenant-facing audit logs and no audit-log retention entitlement.

Adopted default retention schedule:

- **Free:** no audit logs.
- **Plus:** 90 days.
- **Pro:** 180 days.
- **Premium:** 1 year.
- **Enterprise:** 3 years by default, with a configurable retention period for
  contracted compliance requirements.

Retention is measured from the event timestamp. Expired audit data is deleted
or irreversibly anonymized according to the tenant's data-retention policy;
legal holds and compliance exports must be handled separately.

## Locations and Topology navigation (from former §15)

Locations remains a status-oriented page with `View details` and
`Configure topology` actions. Location creation begins from Locations for
discoverability, then opens the scoped Topology Editor for workspace, terminal,
KDS, warehouse, and routing configuration. Topology remains the owner of the
actual relationship mutation.

## P1 — required for a mature global product

- [x] **Implement regional configuration.** Support locale, language, timezone,
      currency, tax regime, fiscalization, receipt format, numbering, and local
      payment settings at the decided organization/legal-entity/location scopes.
      — **closed 2026-09-10.** Every named axis has a landing cited in the
      amendments below (ADR #48 timezone/locale/language, scoped currency +
      local payment methods, fiscalization + numbering including the location
      ticket prefix, receipt format in both halves, tax regime in its own box),
      and the one thing that was holding the checkbox — the suspected
      currency minor-unit disagreement — turned out not to exist on
      inspection; see the final paragraph below. The three items then recorded as
      gaps stay OPEN as follow-up improvements, not as missing halves of this
      box's wording. — **amended 2026-09-10, same day:** two of those three have
      since landed (**G1** readers, `74639639e`; **G2** `document_kind` enum +
      schema CHECK, `c3f5920cf`) — struck in place below, evidence there. Only
      **G3**, the legacy `receipt.*` print repoint, is still open, and it is
      sequenced behind an external settings-rebuild stream rather than
      unimplemented. The closure stands either way: none of the three was ever a
      missing half of what this box asks for.
      — **Unblocked 2026-09-08** (§G closed by `20260908_legal_entities.sql`).
      **Design written:** see §"Regional configuration — design" below — nine
      axes, six of which already exist somewhere with no stated precedence, three
      (`fiscalization`, `numbering`, any entity-level default) that do not exist
      at all, and one live defect the inventory surfaced: `locations.timezone` is
      written as an IANA name and read as a fixed UTC offset, so a Jakarta
      location buckets its own business dates in UTC. **Slice 1** (schema +
      `oz_core::regional` resolver, core-only) is the one landing this round;
      slices 2–7 are queued below. Box stays open until the axis set is
      complete.
      — **AXIS STATUS 2026-09-09 (slices 1–6 landed; PARTIAL — box stays open):**
      ✓ locale, language, timezone (ADR #48: IANA storage, 3-zone preset editor,
      business-date as_of — `87114abf6`, `b223de6bf`, `08faea6f0`, `a4ed7a511`),
      currency, local payment settings (dedicated `local_payment_methods` table,
      entity→location inheritance with disable-as-fact — `13b042037`),
      ✓ fiscalization + numbering CORE-ONLY (fiscal_schemes +
      document_number_sequences, statutory numbers stamped inside BOTH checkout
      transactions race-free — `12c55c8ad`; management surfaces + the numbering
      row's location-ticket-prefix half outstanding). Tax regime → deliberately
      routed to the adjacent tax box (L180). **RECEIPT FORMAT: absent** *(this
      clause predates the landing — read the slice-7 amendment below before
      acting on it)* — principal remaining blocker with the location ticket
      prefix.
      Residency (§K) is outside this box's axis set. Box stays open per its own
      clause.
      — **SLICE 7 LANDED 2026-09-09 (amends the RECEIPT FORMAT clause above,
      which was accurate when `c7e1e5eb3` wrote it):** `aa69f8ca7`
      *feat(regional): add receipt formats with entity content and workspace
      layout (slice 7)* shipped exactly the scoped-KV slice the design called
      for — `crates/oz-core/src/db/receipt_formats.rs` behind
      `20260925_receipt_formats.sql` (PG-mirrored, registry wired), statutory
      entity content and workspace/terminal layout kept separate as the design
      specified, `ui/src/api/receipt-format.ts` +
      `ui/src/features/settings/screens/ReceiptFormatSettingsCard.tsx` + the
      `settings.ftl` pair as the surface. `d62de45a9` *fix(regional): register
      receipt-format commands in both client handlers* followed the same day:
      the first commit declared `get_receipt_format_scoped` /
      `set_receipt_layout_scoped` and wired `commands/mod.rs`, but never added
      them to either `invoke_handler`, so the surface was unreachable until
      that fix. **Receipt format is no longer a blocker.** Still outstanding,
      so the box stays open *(both items below moved on 2026-09-10 — read the
      dated note under this one before repeating either claim)*: the numbering
      row's **location-ticket-prefix**
      half (`git grep ticket_prefix` → zero source hits at HEAD) and the
      fiscal/numbering **management surfaces** (core-only today —
      `upsert_document_number_sequence` and `claim_statutory_number_for_sale`
      have no command or settings card; *(no longer — both are tracked at HEAD
      as of 2026-09-10; see the numbering-slice note below)*). Within slice 7 the two halves also
      landed unevenly (verified 16:05): the **workspace/terminal layout** half
      has its surface (`ReceiptFormatSettingsCard.tsx` +
      `ui/src/api/receipt-format.ts` + the two registered commands), while the
      **statutory entity content** half is core-only —
      `Store::set_receipt_content_for_entity` (`receipt_formats.rs:271`) has no
      command and no card, so entity receipt content is not authorable from
      the UI yet *(no longer true: `2be251ce2` landed
      `set_receipt_content_scoped` on both clients with a statutory-content
      card, 13 key pairs, and fixed a latent read bug where `ReceiptContent`
      snake_case met core camelCase serde, so the dev-mock content was always
      null)*.
      — **TICKET PREFIX: STORED AND AUTHORABLE, ~~NOT YET STAMPED~~ (2026-09-10; the stamping, render and UI halves have since landed — see the NUMBERING SLICE COMPLETE block below).**
      The claim above that `ticket_prefix` greps zero is superseded.
      `5a460a87d` added `20260926_location_ticket_prefix.sql` — a `locations`
      column with the tenant-keyed partial unique index, deliberately NOT a row
      in the statutory `document_number_sequences` table — plus the core pair
      (`db/locations.rs:83` getter, `:106` setter, `normalize_ticket_prefix`
      :372), with the tenancy pinned by
      `ticket_prefix_duplicate_within_tenant_refused_by_index`.
      `fd047cbd5` put it over IPC: `get_location_ticket_prefix_scoped`
      (desktop `commands/locations.rs:336`) and `set_…_scoped` (:359),
      registered in the desktop handler with a dev-mock twin; there is no
      tablet `locations.rs` at all, so ipc-parity accepts the single side
      rather than this being a parity hole. What kept the numbering row open
      was the consumer — *(2026-09-10: this paragraph's claim that `db/kds.rs`
      carries no `ticket_prefix` is superseded; the stamping half has since
      landed, in full, below)*.
      — **NUMBERING SLICE COMPLETE BOTH ENDS 2026-09-10; ALL BOXES OF THIS AXIS
      NOW HAVE LANDINGS, WITH THREE NAMED GAPS.**
      - **Ticket prefix, end to end** — `5a460a87d` (config column) →
        `fd047cbd5` (scoped IPC) → `949dd1ab8` *feat(core): freeze the location
        ticket prefix onto each KDS ticket* (`20260927_kds_ticket_prefix_stamp.sql`
        `ADD COLUMN`, no index and no backfill, read through the getter inside
        the insert transaction, `db/kds.rs:164-185`) → `d2ac1a2f3` (carries
        `ticket_prefix` through the read path on `KdsOrder`, 8 SELECT lists)
        → `c10b36295` (chit render: `#{prefix}{n}` when the ticket carries one,
        plain `#{n}` otherwise, `kds_chit.rs:56-57`). The migration's own header
        states why the value is frozen rather than resolved: renaming a branch
        tomorrow must not retitle tickets the kitchen already cooked from,
        which is exactly the relabelling this axis's ruling forbade — so the
        **stamping-path half the todo asked for is DONE**, and no retro-stamp is
        possible or wanted for pre-existing tickets.
      - **UI half landed 2026-09-10 — CHAIN END-TO-END CLOSED.**
          `c53eb4421` *feat(ui): add location ticket-prefix editor and
          retire its allowlist entries*: the editor lives in the
          multi-store dashboard's view-details modal with a
          frozen-at-stamping warning (the stamping ruling made visible),
          9 ftl pairs mirrored into both locales, 15 tests; the
          `get/set_location_ticket_prefix_scoped`
          `ipc-parity-allowlist.json` entries were retired 27→25 in the
          same commit — self-enforcing, because the gate auto-fails a
          stale allowlist entry once a real caller exists, so the orphan
          record could not quietly outlive the feature. Full chain:
          `5a460a87d` (core column) → `fd047cbd5` (scoped IPC) →
          `949dd1ab8` (stamping schema) → `d2ac1a2f3` (read path) →
          `c10b36295` (chit render) → `c53eb4421` (UI editor). Cosmetic
          follow-up: the `multi-store-prefix-*` classes are unstyled
          (stylesheet owner's file).
      - **Fiscal/numbering management surfaces** — `b81ac5356`
        `get_document_number_sequence_scoped` + `upsert_document_number_sequence_scoped`
        in both clients + `ui/src/api/fiscal.ts` + a stateful dev-mock, then
        `6e188ff86`'s `StatutoryNumberingCard.tsx` wired into
        `BusinessDefaultsScreen` (21 key pairs mirrored into
        `settings.id.ftl`, 6 card tests). Upsert is keyed
        `(legal_entity_id, document_kind)` — its `UNIQUE` pair is the schema's
        own (`20260923_fiscal_numbering.sql`), which is what makes
        reconfigure-never-gaps true: editing a series cannot strand it.
      - **Gap 1, recorded not fixed:** the card edits ONE pointed pair only,
        because core has no list-all reader — `db/fiscal.rs` exposes
        `upsert_document_number_sequence` (:145), `document_number_sequence`
        (:187, by entity+kind) and `claim_statutory_number_for_sale` (:250),
        and nothing that enumerates sequences. There is also **no fiscal-scheme
        reader at all**: `fiscal_schemes` is created by
        `20260923_fiscal_numbering.sql` and touched in the committed tree only
        by raw SQL inside `fiscal_tests.rs`, so an entity's statutory
        configuration has no API and no surface. An overview table needs that
        core slice first. — **CLOSED 2026-09-10 by `74639639e`** *feat(core):
        add fiscal scheme and sequence management readers* (`db/fiscal.rs` only,
        +tests): `list_document_number_sequences` (:226),
        `document_number_sequences_for_entity` (:254) and `list_fiscal_schemes`
        (:290), so both halves of this gap are now core readers; what remains is
        an IPC/UI surface to show them, not a missing predicate. Recorded the
        same day it was found, two passes later — the gap text above is left as
        written because it is what the card was built against.
        **And the surface followed the same day:** `006e13488` *feat(fiscal):
        expose scheme and series readers over IPC and ui client*
        (`list_document_number_sequences_scoped`,
        `…_for_entity_scoped`, `list_fiscal_schemes_scoped` in
        `commands/fiscal.rs` both clients + both `lib.rs` registries +
        `fiscal.ts` + dev-mock), then `ce582c748` *feat(ui): show all configured
        statutory series on the numbering card* — the overview table the card
        could not show before, 7 key pairs mirrored in both locales. Gap 1 is
        therefore closed end to end, not just in core.
      - ~~**Gap 2:**~~ **CLOSED 2026-09-10 by `c3f5920cf`** *feat(core): close
        document_kind as a parsed enum and a schema CHECK* (6 files, verified at
        HEAD). The original claim — reproduced below as written — is now
        history:
        `document_kind` is `TEXT NOT NULL` with no core enum, so the card's
        closed `DOCUMENT_KINDS = ['receipt', 'invoice']` (card :41) is a
        **UI-layer** guard doing a core job. The failure it prevents is real and
        silent: a typo'd kind satisfies the pair-UNIQUE by opening a SECOND
        series at zero. Moving the set into core is the follow-up.
      - **What landed:** `pub enum DocumentKind { Receipt, Invoice }` in
        `db/fiscal.rs:97` with `parse` (:107) and a canonical `as_str`, and
        `20260928_document_kind_check.sql` adds
        `CHECK (document_kind IN ('receipt','invoice'))` **via table rebuild**
        (new table carries the CHECK *and* the same
        `UNIQUE (legal_entity_id, document_kind)`, under
        `PRAGMA defer_foreign_keys`), with `20260813_init.pg.sql` regenerated,
        `migrations.rs` registered and `migrations_tests.rs` pinned. So the
        guard now exists at all three layers a caller can reach: the type, the
        write path, and the schema — a bad kind can no longer be persisted by
        anyone, including a client that skips core.
      - **The honest shape of it:** the enum did **not** widen the wire.
        `upsert_document_number_sequence` still takes `&str` and
        normalises through `DocumentKind::parse(document_kind)?.as_str()`
        (:205) before writing, so the IPC contract, `fiscal.ts` and the card are
        untouched — core validates rather than re-typing the boundary. A
        migration-date deviation is worth knowing about when reading the SHA: the
        file is `20260928_…`, not the date of the work, because registry order is
        canonical and a 2026-09-10 stamp would sort **before** the migration that
        creates the table it rebuilds.
      - **Two defects found and pinned on the way**, both the same statutory
        failure class the card's select was invented to prevent:
        1. **A capitalised kind was a second series.** `'Receipt'` and `'receipt'`
           are distinct strings, so they satisfy the pair-UNIQUE and each gets
           its own counter from zero — silently, with no error. The write path
           now lower-cases through `parse` before persisting.
        2. **The getter reported a typo as "unconfigured".** A stored-but-invalid
           kind fell into the `Ok(None)` branch, i.e. "this entity has no
           series", which is a *different fact* and the one an operator would
           act on by creating one. `document_number_sequence` (:246) parses too,
           and the code says so directly: "A bad kind is refused, not reported as
           `\"unconfigured\"`."
      Gap 1 and Gap 2 are both struck; **only Gap 3 (the legacy `receipt.*`
      print repoint) remains listed here**, and it stays open by design — it is
      sequenced behind an external settings-rebuild stream, not unimplemented
      work.
      - **Gap 3:** the 10 legacy `receipt.*` keys are still a live fallback and
        the print path still reads them (below), so receipt-format work is not
        finished even though the axis landed.
      **Axis verdict:** every axis this box names — locale, language, timezone,
      currency, local payment settings, fiscalization, numbering (including the
      location ticket prefix), receipt format — now has a landing with the
      evidence cited above, and the tax-regime axis is closed in its own box.
      Residency stays outside this box's axis set by its own clause.
      — **CURRENCY MINOR-UNIT QUESTION: RESOLVED 2026-09-10 — THE DISAGREEMENT
      NEVER EXISTED, and the box is flipped on that reading.** The design
      section below flagged `currencies.minor_exponent` and
      `Currency::minor_unit_exponent` as "two answers to the same question";
      checked against HEAD they are not two answers, because only one of them
      is ever consulted. The compiled table
      (`foundation/src/money.rs:75-81`: IDR/JPY/KRW/VND/CLP/ISK/HUF = 0,
      KWD/OMR/BHD/JOD/TND = 3, everything else 2) matches the seed exactly —
      `20260813_init.sql:1395-1397` inserts precisely two rows, USD = 2 and
      IDR = 0 — and it matches the third copy in the frontend map
      (`ui/src/types/domain.ts:151-158`), so all three agree on every code
      that has a value. The money path uses the compiled table exclusively:
      `format_minor` (:90-91) and `from_major` (:161-162) both call
      `minor_unit_exponent()`, and checkout arithmetic operates on `Money`
      minor units and never reads the table at all. The column has **no
      production writer** — every `INSERT INTO currencies` is a seed
      (the init migration, its PG mirror at :1997, and the `oz-cli` init-db
      mirror at `crates/oz-cli/src/commands/db.rs:57`) or a test fixture — and
      exactly **two readers, both display-only**: `db/settings.rs:200`
      (currency list) and `ui/src/api/currency.ts:15` (the `CurrencyDto`
      type). Note the IPC exponent does NOT come from the column either:
      `commands/currencies.rs:33` fills `CurrencyInfo.exponent` from the
      compiled table, so even the client's decimal places bypass the DB.
      **Verdict for the record: `currencies.minor_exponent` is inert display
      metadata.** That clears the last stated blocker, so the checkbox flips;
      if the owner ever wants the column gone, dropping it is optional tidy-up,
      not owed work. Doc nit found on the way: `money.rs:71` tells the reader
      to keep in sync with `crates/oz-core/migrations/006_currencies.sql`, a
      pre-squash filename that no longer exists in the tree (the seed lives in
      `20260813_init.sql`), so the pointer leads nowhere — worth fixing in the
      comment, not in the code. The three gaps above stay listed as
      improvements. One trap for whoever continues this
      axis: the 10 legacy `receipt.*` keys are a LIVE fallback by design
      (`LEGACY_RECEIPT_KEYS`, `receipt_formats.rs:66`; the migration backfills
      nothing) and the print path still reads them, so retiring those keys
      before repointing the print paths silently loses receipt configuration.
- [x] **Separate business tax configuration from application defaults.** Tax
      rules, effective dates, tax-inclusive behavior, and fiscal requirements
      should be location-aware; display currency and UI preferences should not
      accidentally change tax calculation.
      — **closed 2026-09-10, end to end** (`f4a763aca` → `5ef8a8a70` /
      `7a8d7e01e` → `d621bdad1` → `b8479f475` → `56e7ed941` → `447a5feb3` →
      `a9bcb1fd9` / `96635d049`); the clause-by-clause record is the three
      amendments below, kept in order because each one supersedes a claim the
      earlier one made truthfully at its own date.
      — **READ HALF LANDED / WRITE HALF OPEN (2026-09-09, W1 sweep, verified
      against `crates/oz-core/src/db/tax.rs` at HEAD):** the location- and
      date-aware *resolution* side exists — scope+window schema
      (`dbb3aabe6` *feat(core): scope tax rates by legal entity, location and
      date*), `resolve_tax_rate_for_location` (`cf935edb5`, tax.rs:485) with
      `tax_rate_scope` (:558) and `window_covers` (:757), carried through the
      sync snapshot (`4c41f5c3a` *fix(sync): carry tax rate scope and window
      through the snapshot*), and sales priced by entity/location/business-date
      (`f5c64bf49`, then `1cf9d7ef8` *feat(pos): price sales at the signed-in
      location*), with the as_of date resolved in the location's IANA zone per
      ADR #48 (`b223de6bf`). **What the box still asks for and does not exist:
      authoring** *(true on 2026-09-09; superseded by the 2026-09-10 amendment
      below — scoped authoring has since landed through core, IPC and the hub,
      and what remains is the client and the screen)*.
      `create_tax_rate` (tax.rs:135) and `update_tax_rate` (:177)
      still take five arguments and INSERT seven columns — `id, name, rate_bps,
      is_default, is_inclusive, created_at, updated_at` — with no
      entity/location scope and no effective window, so nothing an operator
      can create is location-aware; the scoped columns are reachable only by
      migration/sync, never by the write path. Consequence recorded rather
      than glossed: both writes clear the previous default with an UNSCOPED
      `UPDATE tax_rates SET is_default = 0 WHERE is_default = 1` (tax.rs:150
      and :193), which un-defaults the tenant-global rate as soon as scoped
      rows exist. The adjacent regional box's tax-regime axis routes here, so
      this stays the owner of that axis; box stays open.
      — **WRITE-SIDE GUARD LANDED 2026-09-09 (`f4a763aca`** *feat(core): add
      tax_rate scoped-authoring guard and per-tier default indexes*`), THE
      AUTHORING PATH HAS NOT.** `20260926_tax_rate_scoped_authoring.sql` does
      two things `20260921_tax_rate_scoping.sql` had recorded as owed here
      rather than skipped there: a `CHECK (legal_entity_id IS NULL OR
      location_id IS NULL)` so a row cannot set both scope columns — attached
      by table rebuild, because SQLite cannot add a CHECK by `ALTER`, and the
      rebuild also covers the sync upsert shape a trigger would miss — and
      default uniqueness that means something once scope exists. **A real bug
      this surfaced, recorded because nothing else would:** the legacy
      `idx_tax_rates_single_default` was `UNIQUE (is_default) WHERE
      is_default = 1` with no tenant column (`20260813_init.sql:1334-1336`),
      i.e. one default row for the whole table ACROSS TENANTS — in the shared
      cloud database tenant B's default rate was refused because tenant A
      already had one. The scoping slice did not catch it. It is now dropped
      and deliberately not recreated, replaced by three per-tier partial
      unique indexes keyed on `tenant_id`: `idx_tax_rates_default_tenant_global`
      `(tenant_id)`, `idx_tax_rates_default_entity (tenant_id,
      legal_entity_id)`, `idx_tax_rates_default_location (tenant_id,
      location_id)`. Strictly looser than the index it replaces, so no
      existing row can fail the migration. Two consequences to carry forward:
      the device write path still authors tenant-global-only rows (the scoped
      columns remain unreachable until `create_tax_rate_scoped` /
      `update_tax_rate_scoped` ship, and hub-only authoring is the current
      ruling), and until that slice scopes the default-clear the
      tax.rs:150/:193 behaviour is unchanged — the migration's own header says
      so. The dev PostgreSQL mirror needs `scripts/reset-dev-pg.sh` (Docker)
      before it has the CHECK or the new indexes. Box stays open.
      — **CORE + IPC + HUB CHAIN COMPLETE 2026-09-10 (one amendment, supersedes
      both "authoring does not exist" claims above, including this note's own
      last sentence about the default-clear).** The write path is built end to
      end below the UI:
      - **A2 scoped authoring** — `5ef8a8a70` *feat(core): author tax rates at
        a scope, clearing defaults per tier* puts `create_tax_rate_scoped`
        (tax.rs:260) and `update_tax_rate_scoped` (:326) beside
        `tax_rate_window` (:476) and `list_tax_rate_scopes` (:506), the last
        existing because scope+window per row is 2N queries otherwise.
      - **A2 bonus, the D5 bug closed** — `7a8d7e01e` *fix(core): stop the
        tenant-global tax writer clearing scoped tiers* found that the bug was
        worse than the line above records: `create_tax_rate` was IPC-reachable,
        so an operator authoring a global default could wipe out EVERY entity
        and location default at once. Both legacy writers now route through the
        global arm of `clear_tier_default` (tax.rs:155 and :201), pinned by
        test — so the tax.rs:150/:193 claim in the 09-09 note is no longer true
        and `tax.rs` numbers after that note have moved.
      - **A3 coverage guard** — `d621bdad1` *feat(core): refuse to archive the
        last tax rate covering a location*, `ensure_scoped_coverage_survives`
        (tax.rs:603). Two deliberate semantic limits, both test-pinned: the
        tenant-global tier is NOT guarded (`Ok(None)` is the legitimate "no
        tax" answer, and guarding it would make tax unremovable for a
        single-rate tenant), and validity windows are NOT consulted (an expired
        row still covers other dates).
      - **B1 IPC** — `b8479f475` *feat(tax): expose scoped tax authoring and
        scope/window join over IPC*, both `commands/tax.rs` + test files
        (+910/−44). Additive on names that already existed per ADR #7: the
        optional `legal_entity_id` / `location_id` / `effective_from` /
        `effective_to` args route to the tier-scoped core functions when
        present and to the legacy global arm when absent, so there is no wire
        break and no `lib.rs` change.
      - **Hub door** — `56e7ed941` *feat(api): scoped tax-rate authoring door*
        (`pg.rs` +402, `routes/tax_rates.rs` +274, 15 `#[tokio::test]`s in
        `tax_rates_tests.rs`). Boundary check is `pg::validate_tax_rate_write`
        (`crates/oz-api/src/pg.rs:419`, called at `routes/tax_rates.rs:206`),
        and a per-tier default clash returns a typed 409 via
        `default_conflict_response` (:140), which keys its match on the
        `tenant_id`-prefixed constraint name — the same tenancy A1's three
        partial indexes introduced.
      - **D1 derived seam** (adjacent, same chain): `20274d803` puts
        `TaxRegime` + provenance on `RegionalConfig` as a pure function over
        the landed resolver, never touching `db/tax.rs`. Consumers import
        `oz_core::regional::TaxRegime` — it is not re-exported at the lib root.
      **Remaining for this box** *(both items below have since landed — see
      the closure paragraph immediately after)*: B2, the client half —
      `ui/src/api/tax.ts` exported `createTaxRateScoped` but its
      `CreateTaxRateArgs` / `UpdateTaxRateArgs` carried no scope or window
      fields as written, so nothing a UI could send was scoped. Fixed by
      `447a5feb3`: those interfaces now take optional
      `legalEntityId` / `locationId` / `effectiveFrom` / `effectiveTo` with the
      XOR documented at the type (`tax.ts:46`), plus a stateful dev-mock.
      Then F1, the real `features/tax/TaxConfigurationScreen.tsx`
      (not the 32-line placeholder in `settings/screens`; both are registered,
      which is why a routing grep alone is not evidence), surfacing scope
      badges and the effective-period editor plus the two debts the core chain
      left documented — delete-refusal needs a message on the authoring path,
      and changing a row's tier silently empties the tier it vacates, which
       only A3's guard would catch too late. ~~**Still parked for an owner
       ruling, not open work:**~~ *(superseded 2026-09-10 — the owner ruled on
       both; see the OWNER RULINGS paragraph closing this box)* whether tax
       rounding mode is statutory or a preference, and whether a failed tax IPC
       should block or warn (a caught failure currently looks exactly like zero
       tax).
      — **F1 LANDED 2026-09-10, ON THE REAL SCREEN — BOX CLOSED.** Two commits
      on `ui/src/features/tax/TaxConfigurationScreen.tsx` (not the 32-line
      `settings/screens` placeholder; `register.tsx` wires this one). `a9bcb1fd9`
      puts a provenance `Badge` on every rate row off the Option-B side-channel
      join — `tax-config-scope-location` / `tax-config-scope-legal-entity` /
      `tax-config-scope-global`, screen :429-443. `96635d049` adds the
      authoring: the two scope arms are **mutually exclusive by construction**,
      since typing one clears the other (:688, :704) under the hint key
      `tax-config-scope-hint` ("Fill one scope arm — or neither for the
      tenant-global tier", :707); two `type="date"` arms drive the window
      (:720, :735); a tier-change guard warns BEFORE the move, because the
      backend otherwise leaves the vacated tier default-less silently
      (`tax-config-tier-change-warning`, :207, with the same text re-shown
      inline as `role="alert"` at :742); and the delete-refusal dialog carries
      the backend's own remedy — author a replacement — straight into the
      create dialog (:264-281). So the two debts the core chain documented are
      surfaced on the authoring path, which is what the box's "should not
      accidentally change tax calculation" clause turns on. Verification on
      this file's own terms: `TaxConfigurationScreen.test.tsx` runs 25 tests at
      HEAD, and the 14 new keys are mirrored 1:1 into `tax.id.ftl` (69 keys in
      each, zero one-sided either way).
      Known follow-ups, recorded and not blocking the flip: scope ids are
      entered as **free text** — no entity/location pickers yet, so a typo
      travels to the backend's scope-target check instead of being prevented in
      the form; and the tier-change confirm is a bare `window.confirm` (:207),
      serviceable but removable if the house settles on its own dialog
       component. ~~E1 (rounding mode statutory vs preference) and F2
       (block-or-warn on a failed tax IPC) remain **parked for the owner**, not
       open work — the flip rests on those being decisions, not unclaimed code.~~
       — **OWNER RULINGS RECEIVED 2026-09-10, ADOPTED VERBATIM — designs
       adopted, ~~implementation queued~~ **implementation UNDER WAY — ten of
       the eighteen queued slices have landed (E1-1, E1-2, E1-3, E1-4, E1-5,
       E1-7; F2-1, F2-2, F2-3, F2-4), plus one extra half that was never in the
       count (E1-2b, the snapshot emit side). Both chains are recorded
       immediately after the design text below, which stays exactly as it was
       adopted.**
       - **E1 — statutory rounding always wins over store preference.**
         Per-rate column design (T1 dossier adopted in full):
         `tax_rates.rounding_mode` (`TEXT DEFAULT ''` + inline CHECK) —
         the resolver's winning row supplies rate_bps AND rounding;
         effective mode = the row's value else the store preference;
         slices E1-1..E1-10 are per-line per-rate; the breakdown JSON
         stamps `rounding` + `rounding_source` so each ticket freezes its
         rounding provenance audibly; the provenance badge gains
         `Option<RoundingMode>`. Binding on the briefs: ~~E1-2 MUST close
         the sync-wire gap (`SnapshotTaxRate` serde default + pull SELECT
         + `upsert_tax_rates` column list) or a hub-authored mode lands
         `''` silently at branches~~ **(both bindings honored — the gap is
         closed end to end by E1-2 + E1-2b, and the `updated_at` bump is
         pinned, both recorded below)**; E1-4 must keep UPDATE bumping
         `updated_at` (the snapshot-cache fingerprint).
       - **F2 — cached-tax warn + flag, NEVER a silent zero.** A
         renderer-level cache hook `useCartTax` (module Map keyed by
         sessionToken; signature match=caution, differ=warn+estimated,
         none=unknown; invalidated on every tax-config write). Binding
         double-charge mitigation: a signature-differ renders the display
         tax WITHOUT adding it to tender unless the cache is fresh;
         F2-2 closes the third silent-zero door (a `null` sessionToken
         resolving 0 at `ui/src/api/tax.ts:127-134`); core stamps
         `sales.tax_estimate_note` with the client claim plus the
         core-verified delta. ~~Slices F2-1..F2-8.~~ **(F2-1, F2-2, F2-3 and
         F2-4 landed; F2-5..F2-8 are the live queue — the stamp column exists
         and nothing populates it yet. See below.)**
       - **NEW PARKED ITEM, born of E1 — do Lua plugins outrank statute?**
         `lua_overrides` replaces DB tax rates and would silently skip
         statutory rounding once E1 exists. ~~Minimum now: `tracing::warn`
         per override line (warning-only)~~ — **that minimum LANDED with E1-2
         (`3f9e6e20e`: `first_statutory_directive_for_sku`, sales_tax.rs:48,
         warning at :177 — advisory only, errors folded to `None`);** whether
         an override may EXCEED a statutory rounding mode stays parked for the
         owner, and the code now says so out loud on every line it skips.
       — **E1 CHAIN LANDED THROUGH THE WIRE AND THE READ SURFACE 2026-09-10
       (E1-1, E1-2, E1-2b, E1-3, E1-4, E1-5, E1-7 DONE; E1-6, E1-8, E1-9, E1-10
       queued or in flight).** The box above stays flipped — these slices extend
       a closed box rather than re-opening it, and none of them touches the
       downgrade box, whose flip belongs to `1299ab8a7`.
       - **E1-1 — `ad167c44b`** *feat(core): add the statutory rounding_mode
         column to tax_rates (E1-1)* (4 files, +115/−1):
         `20260929_tax_rate_rounding_mode.sql` —
         `ADD COLUMN rounding_mode TEXT NOT NULL DEFAULT ''` with the inline
         `CHECK (rounding_mode IN ('', 'half_up', 'truncate'))`. A CHECK can
         ride a NEWLY added column directly (SQLite only refuses to ALTER one
         onto a column that already holds data, which is why the 20260928
         document_kind change needed a rebuild), so: no rebuild, no backfill,
         no index. The accepted spellings are exactly
         `modules_tax::models::RoundingMode`'s serde snake_case names, so no
         translation layer exists between storage and wire.
         **The date is the finding, and it is a trap for the next migration
         here.** The file is `20260929`, not the date of the work, because
         `20260926_tax_rate_scoped_authoring.sql` REBUILDS `tax_rates` and its
         `INSERT..SELECT` enumerates the columns it copies — a column added
         under an earlier stamp is applied and then SILENTLY ERASED by the
         rebuild. Registry order is canonical, so this sorts after the last
         `tax_rates` DDL writer; the rule is written into the migration header
         AND the `migrations.rs:247-252` registry comment, and
         `migrations_tests.rs:2110`
         (`tax_rate_rounding_mode_column_pins_the_statutory_set`) plus the
         ordered-list pin at :595 enforce the obligation on any FUTURE rebuild.
         Standing lesson for whoever writes the next one: **never date a
         migration before the last DDL writer of the table it touches.**
       - **E1-2 — `37208bdc5` (read door) + `3f9e6e20e` (compute + branch
         sync)** (2 files +120/−2, then 4 files +331/−5; core 2918 green, 9 new
         pins). `Store::list_tax_rate_rounding_modes` (`db/tax.rs:561`) is the
         batch door: ids chunked at 500 (SQLite's bind limit, the PROD-12
         bound), `is_active = 1` so an archived row's directive can never steer
         a live computation, `''` and an unmatched id both read `None` — "the
         preference applies" — because a caller that resolved those rates from
         live rows a moment earlier must not meet a second failure mode from
         the lookup, and a value outside the alphabet is a HARD
         `CoreError::Validation`, not a guess (the schema CHECK means such a
         row is hand-edited data). `Store::tax_rate_rounding_mode` (:607) is
         the one-row convenience over it.
       - **The ruling shape, per rate and not per line:**
         `effective_rounding_for_rate` (`db/sales_tax.rs:30`) returns the
         row's directive when it carries one, else the `mode` argument — which
         is the store preference — i.e. `directive.unwrap_or(preference)`
         applied per RATE, so two rates with different directives on one line
         each round their own contribution. That is what makes "statutory
         always wins" true at the row level without deleting the preference
         for every other rate.
       - **Freeze-at-write audit:** the per-line breakdown JSON now stamps
         `"rounding"` + `"rounding_source"` (`sales_tax.rs:256` per-rate arm,
         :216 the preference-only cart-preview arm), so a ticket's rounding
         provenance is recorded when the sale is written and cannot be
         re-interpreted after someone edits the rate. Rows written before E1
         carry neither key and read as `preference`, which was the only mode
         that existed when they were computed. **The money is pinned the other
         way:** the pre-E1 monetary tests run UNMODIFIED — a line whose rates
         carry no directive rounds byte-identically to before.
       - **D64(d) minimum landed:** `first_statutory_directive_for_sku`
         (sales_tax.rs:48) + a `tracing::warn!` per `lua_overrides` line
         (:177), advisory only (errors folded to `None`, deliberately NOT the
         full resolver since the override branch never priced from the DB).
         The warning makes a statutory skip visible; whether a plugin may
         OUTRANK a statute is still the owner's, and stays parked.
       - **Sync branch half (in `3f9e6e20e`):** `SnapshotTaxRate.rounding_mode`
         with `#[serde(default)]` — absence IS the `''` sentinel, the same
         back-compat ruling the scope columns carry — and
         `upsert_tax_rates` gained the column plus
         `rounding_mode = excluded.rounding_mode` (`sync_pull.rs:403`), an
         UNCONDITIONAL conflict assignment: server-authoritative, so removing a
         directive at the hub clears it at the branch instead of stranding a
         stale one (the same non-COALESCE decision as the scope columns). A
         value outside the statutory alphabet is SKIPPED per row and warned
         (:415), never flattened to `''` — flattening would round a statutory
         rate with the store preference, which is the exact thing the ruling
         forbids.
       - **E1-2b — `5b352820b`** *feat(sync): carry the statutory rounding
         mode across the snapshot wire (E1-2b)* (5 files, +25/−4;
         platform-sync 306 green): the EMIT side, which is what closes D64's
         binding condition (a) end to end — hub `SELECT`
         (`platform/sync/src/pg_transport.rs:401`, read as
         `Option<String>` → `unwrap_or_default()` at :424 so a hub database
         that predates E1-1 keeps pulling instead of erroring on a missing
         column) → wire `serde(default)` (`transport.rs:225`) → branch
         upsert (`lib.rs:346`/`:359`/`:387`, column-for-column with
         `oz-core`'s own pull path, the other end of the same contract) →
         compute loops. Named gap, not blocking: the PG test fixture at
         `pg_transport_tests.rs:487` creates `tax_rates` WITHOUT the column,
         so the Docker-gated hub path is unproven until that one line is added
         (fixture owner's file).
       - **E1-3 + E1-7 + E1-4 — `f643b262f`** (4 files, +128/−17):
         `RegionalConfig::tax_regime` input widened to the triple
         `(rate, scope, Option<RoundingMode>)` (`regional.rs:371`) and
         `TaxRegimeRate.rounding` added (:427), read from the SAME column the
         money path consults — so a provenance badge and a sale can never
         disagree about what the row says. **E1-7 is a closed-by-deletion
         window, worth recording as one:** `37208bdc5` briefly carried
         `rounding_mode` on `TaxRateCandidate` and in the resolver's SELECT,
         and this commit REVERTS that, because a second copy of the value
         inside the walk is a second source of truth; the provenance now re-reads
         through the batch door instead. Every caller of `tax_regime` in the
         tree is in `regional_tests` (5 call sites, zero production ones), so
         the widened signature cost no churn outside the fence.
         **E1-4 is pin-only, and honest about it:** every writer already
         stamped `updated_at`; `tax_rate_writers_bump_updated_at_for_the_snapshot_fingerprint`
         (`tax_tests.rs`) freezes that against regression, because the branch
         snapshot-cache fingerprint is `(COUNT, MAX(updated_at))` on
         `tax_rates` — a writer that stopped bumping would silently stop
         invalidating the pull cache (D64(e) satisfied).
       - **E1-5 — `03714f55e`** (9 files, +315/−3):
         `list_tax_rate_rounding_modes_scoped` in BOTH clients
         (`apps/desktop-tauri/src/commands/tax.rs:595`,
         `apps/mobile-tauri/src/commands/tax.rs:586`), `SETTINGS_READ`-gated
         with the store resolved from the session token, registered in both
         `lib.rs` handler lists; client side
         `ui/src/api/tax.ts:154` `RoundingModeKey` + :162
         `listTaxRateRoundingModesScoped` returning
         `Record<string, RoundingModeKey | null>` (a `null` is never a claimed
         directive), a stateful dev-mock handler and a contract pin. Parity
         EXIT=0 with 451 UI command strings counted at this HEAD. Deviation worth knowing: the
         `list_tax_rate_scopes` precedent it was told to mirror has NO
         standalone IPC command (that join lives inside `list_tax_rates`), so
         a batch door needed its own.
       - **E1 remainder — queued / in flight, recorded as unfinished:**
         **E1-6** + **E1-8** — the tax screen's rate select and provenance
         badge consuming the new read; **E1-9** — the hub authoring door, which
         does NOT exist yet (`git grep rounding_mode` over `crates/oz-api` is
         zero at this record's HEAD, so a statutory directive can be stored,
         synced and read but not yet authored from the server side); **E1-10** —
         the tail of the dossier queue. Until E1-9 lands, the column's only
         authors are the branch DB and the sync pull.
       — **F2 CHAIN LANDED THROUGH SCREEN ADOPTION AND THE STAMP COLUMN
       2026-09-10 (F2-1, F2-2, F2-3, F2-4 DONE; F2-5..F2-8 queued or in
       flight).**
       - **F2-1 — `812223844`** *feat(ui): add useCartTax hook with
         failure-window cache* (2 files, +316): `ui/src/hooks/useCartTax.ts`
         (164 lines) + 7 tests. A module-level, in-memory-ONLY `Map` keyed by
         `sessionToken` (never persisted — it exists to survive one IPC failure
         window in one session), holding the last SUCCESSFUL result plus the
         canonical signature of the cart it answered for
         (`cartTaxSignature`: sorted `sku:qty:unit_price_minor` + currency,
         so line order cannot fork a cache entry). Severity: `ok` /
         `caution` (signature matches → cached tax, tender-eligible, no flag)
         / `warn` (differs → shown, `estimated: true`) / `unknown` (nothing
         cached → zero SHOWN, zero NOT CLAIMED). `invalidateCartTaxCache()` is
         exported for the tax-config writers, and it has **no production caller
         yet** — F2-8's wiring, recorded as open.
       - **The binding condition is the field, not a comment:** `cacheFresh`
         is true exactly when the shown tax may be ADDED to the tender
         (fresh compute, or a matching-signature cache hit), false in `warn`
         and `unknown`.
       - **F2-2 — `4288b7a9f`** *feat(ui): reject null session tokens in
         computeCartTax* (2 files, +29/−2): the THIRD silent-zero door closed.
         `computeCartTax(null, …)` used to RESOLVE `{ taxMinor: 0 }` — a
         claimed zero it had no basis for; it now REJECTS with the exported
         `CART_TAX_NO_SESSION_MESSAGE` before any IPC attempt, and the
         contract test pins that `invoke` was never called. Additive on the
         resolved shape, so the failure lands in callers' existing catch
         paths, which is what lets F2-1 classify it instead of trusting it.
         (`ui/src/api/client/tax.ts` untouched — that is the REST
         `TaxClient`, and it has no cart surface.)
       - **F2-3 — `aab591083`** (2 files, +131/−52): adoption in
         `ui/src/features/sales/PosScreen.tsx` and
         `ui/src/features/retail/RetailPosScreen.tsx`. The R36-19 doors —
         `.catch(() => setCartTax(0))`, a caught failure rendering as a real
         zero — are GONE from both screens, and **D64(b) is enforced where the
         money is: `&& cartTaxFresh` gates the tax add at both PaymentModal
         total sites** (`PosScreen.tsx:2019`,
         `RetailPosScreen.tsx:1422`), so a stale or unknown estimate is
         displayed and never added to the amount due. `taxEstimated`
         (`PosScreen.tsx:880`) is derived from the same freshness and already
         drives the visible "estimated" styling on the cart's tax row
         (:1914), so the operator can see the difference; the SALE-side stamp is
         what F2-6 still owes. The one surviving
         `.catch(() => setCartTax(0))` text in the tree is now a comment inside
         `useCartTax.ts:5` describing the defect it replaces — the pattern is
         gone from both screens. Named follow-ups, not hidden: the
         retail-side banner (its panel file is outside that slice's fence),
         PaymentModal prop threading, and a screen-level 3-case vitest (the
         severities are pinned by the hook's 7 tests in the meantime).
       - **F2-4 — `f28f18af9`** *feat(core): add sales.tax_estimate_note
         audit-stamp column (F2-4)* (4 files, +120/−1):
         `20260930_sales_tax_estimate_note.sql` —
         `ALTER TABLE sales ADD COLUMN tax_estimate_note TEXT`, NULLABLE with
         NO default and NO backfill, because NULL means *unstamped* — legacy
         rows were computed live, and a missing stamp must never read as a
         claim. The migration header carries E1-1's ordering rule as binding
         (dated after the last sales DDL writer, `20260923_fiscal_numbering`,
         and a future sales rebuild must carry the column through both its
         column lists — pinned at `migrations_tests.rs:2179`), the ordered
         registry-list pin at :596 grew to name the new file in place, and
         `20260813_init.pg.sql` was regenerated rather than hand-edited.
       - **F2 remainder — queued / in flight, recorded as unfinished:**
         **F2-5**/**F2-6** — the core writer of the stamp (client claim +
         core-verified delta) and its IPC thread through the submit call sites
         — so the COLUMN exists and NOTHING POPULATES IT YET; **F2-7** — the
         history badge and the sale read; **F2-8** — calling
         `invalidateCartTaxCache()` from every tax-config write, without which
         a cached answer computed under an old configuration can still surface
         in a failure window under a new one. The design's promise — "a sale
         flagged for recompute" — is therefore DISPLAY-complete and
         RECORD-INCOMPLETE as of this record.
       **Census unchanged by this pass: saas-2 stays 0 open boxes** — E1 and F2
       extend the already-closed tax box, and the downgrade box belongs to
       `1299ab8a7`.
- [x] **Implement entitlements beyond tier comparison.** Model plan, add-ons,
      quotas, billing state, trial state, expiry, grace policy, and server-issued
      feature entitlements. Tiers alone are not enough for custom Enterprise
      contracts.
      — **DONE 2026-09-09 (four phases, verified in-tree):** read model + one
      limit table (`1b3e71798`, `a5479ff11`), trial state server-published and
      client-visible (`8a13dece7`, `2eb37045a`), per-feature grants D1/D2
      (`1eb5b753`, `abda8574`, `12443a1e`, `1aa67b745`), precedence pinned
      (`80a2168c`). Custom Enterprise contracts closed by custom roles
      (`7948344e`, `9aa5a846`). Enforcement consolidated onto the entitlements
      source at the caller layer (`815ed1ba`, `e3f0a9ad`; parity test 5-tier ×
      4-dim + lifecycle fail-closed, 16/16) — gate signatures unchanged, db
      files untouched; this is SOURCE consolidation, not call-graph rewiring.
       Caps-DTO projection of trial/features onto the client payload ~~remains
       a known dev-mock-queued item~~ — **re-verified 2026-09-10 by R1b: the
       phases above were ALREADY LANDED by the concurrent session (11 SHAs
       confirmed ancestors — including `8a13dece7` + `2eb37045a` for the
       trial phase and `1eb5b753` / `abda8574` / `12443a1e` / `1aa67b745`
       for per-feature grants, with `80a2168c` the precedence pin), so the
       only remainder is the caps-DTO projection itself: `is_trial` /
       `trial_ends_at` / per-feature grants onto the `project_capabilities`
       payload (both clients' `commands/subscription.rs` +
       `ui/src/api/subscription.ts` types + the contract test + dev-mock)
       — small, additive, no migration; IN FLIGHT.** RES-2 (the "trial N
       days left" UI) is parked pending a trial-policy scope ruling; not
       blocking.
      — **⚠️ Read `todo-global-saas-3.md` §"Feature-flag observability" before
      starting — much of this vocabulary already exists, and a second model
      would sit beside it.** `oz_core::availability` (landed `869de0ce`)
      already names and resolves six of the axes listed above —
      `server_policy`, `lifecycle` (billing state), `tier` (plan), `quota`,
      `role`, `scope` — under a fixed precedence with 13 tests, and both
      clients' `explain_feature_availability_scoped` returns a verdict
      carrying `expiresAt`/`graceUntil`. But it models *explanation*, not
      *enforcement*: the gates still read the caps DTO independently. So this
      item's real remaining work is consolidating enforcement onto one
      entitlement source, not re-deriving a reason taxonomy. — **Design
      written 2026-09-08:** see §"Entitlement enforcement consolidation"
      below (four phases: one read model, one limit table, trial state,
      server-issued per-feature grants).

      Genuine gaps the resolver does NOT close: **trial state** exists only
      server-side (`license_keys.is_trial`) and the client collapses it away
      (`SubscriptionTier::from_db("trial") => Free`, `subscription.rs:98`), so
      there is no client-visible trial flag and no trial end date anywhere in
      the local model; **custom Enterprise contracts** depend on ADR #47's
      key-set roles, where the `assignments` scope model has landed
      (`94e8a100`, `453c629f`) but custom-role authoring has not; and
      `server_policy` has exactly one denial producer today
      (`TenantSubscription::allows_workspace_type`), so most server-issued
      entitlements remain unrepresented.
- [x] **Publish the numeric plan limits.** ~~Put the real quota numbers~~
      — **premise was stale**: the pricing page has carried the full §3
      numeric matrix since 2026-08-17. What was actually missing was the §E
      verification half, delivered 2026-09-06 in `883386f4`:
      - `pricing-content-invariants` now pins all nine quota rows in both
        locales to the canonical enforcement values (`tierQuotas()` ↔
        `SubscriptionTier::max_*()`), so pricing ↔ code drift fails CI;
      - the adopted audit retention schedule is published (Free none, Plus
        90d, Pro 180d, Premium 1y, Enterprise 3y);
      - Enterprise grace published as 60 days per adopted §B;
      - §3 footnotes the two published-but-unenforced numbers (KDS screen
        count, product quota) as the contract Phase 1 "centralize quota
        enforcement" must match — **these remain open work, tracked there**;
      - QRIS docs row split static-vs-dynamic to resolve the apparent
        docs↔pricing contradiction (both were right about different things).
      Remaining sub-decisions this surfaced, NOT resolved here: whether
      staff/KDS/products quotas become server-issued payload fields
      (Phase 1 §E says they must), and whether Free keeps the "QRIS
      payments" marketing label while `supports_qris()` is dynamic-only.
- [x] **Implement downgrade behavior.** Preserve over-limit locations,
      terminals, staff, KDS screens, history, and topology nodes as
      readable/marked `over_quota`; block new creation and provide
      archive-or-upgrade remediation.
      **PARTIAL (2026-09-08, `869de0ce`): the tenant-level detection layer
      landed** — `oz_core::downgrade` (`evaluate` + `OverQuotaReport`) and
      `Store::assess_downgrade` answer "which resources are above the
      (downgraded) tier's quota, and by how much," reusing the exact
      `count_*` the creation gates consult so over-quota ⟺ the next
      creation is blocked. "Block new creation" was already true (the
      `enforce_*_quota` gates + POS `suspend_surplus_instances`). Still
      open, so the box stays unchecked: the owner-facing remediation view
      ("show which, offer archive-or-upgrade"), a persisted per-resource
      `over_quota` marker, and the per-location dimensions (KDS screens,
      topology nodes) which `assess_downgrade` deliberately excludes.
      See §"Downgrade detection slice".
      — ~~**TWO OF THOSE THREE HAVE SINCE LANDED**~~ **ALL THREE HAVE SINCE
      LANDED (recorded 2026-09-10; the list above is kept as written, because
      all three of its items are now false — see the LANDED record at the end
      of this box).**
      - **persisted `over_quota` marker → CLOSED by `006add29b`** *feat(core):
        persist over-quota markers on every quota-dim create/archive/delete*
        (2026-09-08 — it pre-dates this session's wave and was missing from the
        ledger, not from the tree). `20260922_over_quota_markers.sql` owns the
        table; `Store::persist_over_quota_markers` (`db/downgrade.rs:64`) is a
        clear-then-insert full refresh inside `SAVEPOINT
        over_quota_markers_refresh` (:74, delete scoped by `tenant_id` :78) so
        it nests safely under a caller's transaction, and it fires on every
        quota-dimension create/archive/delete **and on the report read path in
        both clients** (`commands/subscription.rs` desktop :468, tablet :423).
        Refresh-on-read is the load-bearing part: it makes a stale marker
        structurally impossible after a restore, rather than merely unlikely.
      - **owner-facing remediation view → LANDED** as
        `ui/src/features/settings/OverQuotaCard.tsx` (402 lines, its own doc
        comment names this box as its spec), reading the live assessment
        through `getOverQuotaReport` / `isOverQuota` / `excessOf` and deriving
        per-location rows via `perLocationMarkers`. It is not display-only: it
        wires the two workspace-instance remediation actions
        (`suspend_surplus_workspace_instances_scoped`,
        `recover_workspace_instances_scoped`), which were registered,
        permission-checked and allowlisted orphans with no call site before it.
        Two honest limits recorded by the card itself: register archiving still
        lives in the resource screens and the upgrade CTA still rides the
        pricing flow (so "offer archive-or-upgrade" is partly a navigation,
        not an action), and it is desktop-only — neither command is registered
        in the tablet shell, a recorded product choice.
      - **dimensions → widened, but not as the bullet above assumed.**
        `QuotaDimension` is now Locations / PosRegisters / Warehouses / Staff /
        Products / KdsScreens: warehouses were added, and KDS screens are
        deliberately ABSENT from `DIMENSION_ORDER` (5 entries) because they are
        capped per location and summing them against a per-store cap would
        report a tenant over quota for something no single store exceeded
        (`downgrade.rs:59-70`) — they exist as per-location markers instead.
        **Topology nodes are still not a dimension at all**
        (`downgrade.rs:36-37`: owned by the workspace/topology path).
      **So what genuinely keeps this box open is the last clause of the
      original wording — the creation path.** Markers are persisted and shown,
      but the box asks that over-limit resources stay *readable/marked*
      alongside blocking new creation and remediation for every dimension;
      ~~topology-node capacity is not represented in the assessment, and KDS
      coverage is marker-level rather than evaluated. NOT flipped; the
      remaining slice is create-path gating plus whatever the owner wants for
      topology nodes.~~ *(both halves superseded 2026-09-10: create-path
      gating landed in wave 4, KDS coverage was corrected further below, and
      the topology-node marker chain completed the last clause — see the
      LANDED record at the end of this box.)*
      — **CREATE-PATH GATING: LANDED 2026-09-10 (wave 4, four commits). That
      sentence is now the false half of the note above, so the box is down to
      ONE item; see the verdict at the end.**
      - **`b11f7b4ed`** *refactor(core): centralize creation-quota gates behind
        quota_gate* — new `crates/oz-core/src/db/quota_gate.rs` (200 lines) is
        the single decision point: `enforce_creation_quota` (:160) keeps the
        exact legacy predicate, `ensure_quota_allows` (:132) is the
        batch-aware variant, `resolve_tier_fail_closed` (:53) makes a missing
        subscription row fail CLOSED to Free on the `Entitlements::fail_closed`
        precedent rather than erroring or proceeding. At HEAD **five** gates
        delegate to it — `locations.rs:158`, `terminals.rs:71`,
        `staff.rs:183`, `products_crud.rs:216`, `inventory.rs:62` (Warehouses).
        The sixth door is **deliberately not routed**: the per-location instance
        gate stays bespoke in `workspaces_lifecycle.rs`, because summing
        `KdsScreens` tenant-globally would answer 0 from `QuotaCounts::get` and
        a generic loop would then report KDS as allowed everywhere — asking this
        gate for KDS is an `Internal` error by design, not a wrong answer
        (`quota_gate.rs:26-34`). Equivalence was proven the honest way: the
        ~40 existing per-gate tests passed **unmodified**.
      - **`b5758c571`** *fix(data): gate import_data product batch behind tier
        quota* — closes the one door no gate guarded: `commands/data.rs:384`
        calls `ensure_quota_allows(Products, tier, n)` on the count of
        not-yet-existing SKUs **before** the transaction, so a Free tenant can
        no longer import 10k rows in one shot that nothing ever counted against
        `max_products`. Duplicate-SKU overcounting errs on the rejecting side.
      - **`6bbf0f8c8`** — the two product doors in the clients now read the
        entitlements read model for the tier like the other doors, so there is
        one limit source instead of two that could disagree. (Measured at the
        time: no `effective_tier` divergence, because `from_subscription` already
        set `tier: effective_tier()` — this removes the *possibility*, not an
        observed mismatch.)
      - **`9264b8f67`** *fix(core): close quota TOCTOU with an in-tx creation
        veto* — worth reading carefully, because it does **not** do what the
        slice was framed as doing. Folding count-then-insert into one
        transaction cannot work under WAL: the pre-insert count sees the
        pre-commit snapshot, so two concurrent callers both pass at limit-1
        regardless. The shipped shape is `arm_creation_quota` (:177) at the gate
        and a **post-insert** veto that rolls the transaction back — the legacy
         predicate, with the race closed, and without widening ~150 call
         sites. **Hardening widened 2026-09-10 to ALL quota dimensions**:
         `202af4066` *fix(core): fold terminals, staff and warehouses into
         the in-tx quota veto* (+218/−1, 5 veto tests, suites unmodified —
         54/61/47/6) folded the veto into terminal, staff and warehouse
         creation; the `create_terminal` INSERT moved INTO its transaction
         (nested-BEGIN risk verified at all 6 call sites); the warehouse
         arm fires only when `location_type='warehouse'` (pinned); the
         staff veto uses the literal `count_staff_users` predicate so the
         import-users owner nuance (gate counts `is_active=1`, import
         inserts `is_active=0` → overcounts fails-closed) stands. The
         last uncovered door — `profile.rs` `create_user_with_profile`,
         the ACTUAL staff door (`commands/staff.rs:942`) — is folding
         in flight. Combined with `9264b8f67` (locations, products,
         instances) and the batch door `b5758c571`, no creation path
         escapes the veto.
      - Gate evidence at `9264b8f67`: core 2892 passed / 0 failed, `cargo check`
        on app + tablet + oz-api 0 errors, `commands::data` 20,
        tablet `commands::products` 19.
      **KDS correction to the note above:** KDS screens are no longer
      marker-only. `QuotaDimension::KdsScreens` is a real variant with its own
      `limit_for` → `tier.max_kds_screens()` (`downgrade.rs:106`, documented
      "in one location" :59) and the per-location cap is enforced at creation in
      `workspaces_lifecycle.rs:77-90` against `count_active_kds_instances(
      store_id)`, including the bundle case where a signed payload unlocks the
      `kds` type on a tier whose static cap is 0.
       ~~**Still the one open item, precisely:**~~ *(superseded 2026-09-10 —
       the owner ruled topology nodes = marker-only dimension riding the
       existing per-location caps; the marker slices LANDED the same day
       and this record's paragraph below carries the design (the LANDED
       record at the end of the box carries the flip)*
       — see the OWNER RULING + CLOSURE paragraph at the end of
       this box). The pre-ruling text: the box's own list names
      readable/marked `over_quota`, and nothing marks them. There is no
      topology-node quota dimension, `assess_downgrade` does not count them
      (`downgrade.rs:34-38` assigns them to the workspace/topology path), and no
      marker row is ever written for one. Nodes are *constrained* today — type
      allowlisting, the per-location caps above, `suspend_surplus_instances` —
      but ~~constrained is not marked, and the box asks for marked~~
      *(superseded 2026-09-10 — they are marked now; see the LANDED record
      at the end of this box)*. Cheap to
      close, not free: `over_quota_markers` was built for it (`resource_type` /
      `resource_id` are documented in `20260922_over_quota_markers.sql` as wide
      enough to carry per-resource rows, `resource_id` = tenant id for a
      dimension marker, = the resource for a specific one), so the shape exists
      and the missing part is the writer plus a decided limit. ~~**Box NOT
      flipped** on that single clause.~~ *(superseded 2026-09-10 — the
      writer landed and the limit was decided; see the LANDED record below.)*
      **Two rulings parked for the owner, both live in this box's subject
      matter and both verified at HEAD** — recorded here so the next reader
      does not re-find them as bugs:
      1. **Recover-as-expansion.** `recover_workspace_instances_scoped`
         (desktop `commands/workspaces.rs:451`, registered `lib.rs:1099`) has no
         quota veto, so recovering previously-suspended instances can put a
         downgraded tenant back over its cap. Whether that is legitimate
         restoration or a creation in disguise is a product ruling, not an
         oversight to fix locally.
      2. **Archived terminals keep consuming slots.** `count_terminals` is
         `SELECT COUNT(*) FROM terminals` (`terminals.rs:78`) with no
         `is_active` filter, while `count_staff_users` is
         `WHERE is_active = 1 AND role_id != ?1` (`staff.rs:165`) — the two feed
         the same assessment (`downgrade.rs:40` and `:42`). So one dimension
         counts archived rows and its neighbour does not. Tightening either side
         changes who is reported over quota after a downgrade, hence parked.
       — **OWNER RULING + CLOSURE (2026-09-10; the flip belonged to S4+S5,
        not to this record — both have since landed).** The owner ruled
        topology nodes = **a
       marker-only dimension riding the existing per-location
       caps/suspension — NOT a new cap.** Adopted micro-design: anchor on
       the READ FAN-OUT (`per_location_over_quota_rows`), not events —
       event writes are wiped by `persist_over_quota_markers`'
       clear-then-insert (`downgrade.rs:78`), and topology counts live in
       per-store DBs unreachable from the tenant Store. The marker is one
       row per (store, aggregate): `resource_type='topology_node'`,
       `resource_id` = the store id, dimension `TopologyNodes` (absent
       from `DIMENSION_ORDER`, the same deliberate shape as `KdsScreens`);
       severity `'over'` iff ≥1 quota-suspended node or current > limit;
       limit = the SUM of finite per-location caps (max_pos +
       max_warehouses + max_kds); current = the non-archived count;
       read-computed, so staleness is structurally impossible;
       `quota_gate::quota_count` refuses `TopologyNodes` loudly (the
       `KdsScreens` `Internal` precedent). Slices: S1 core enum + refusal,
       S2 core counters, S3 desktop fan-out, S4 UI map (`OverQuotaCard`'s
       hardcoded ternary MUST become a map — changing the array alone
       would mislabel topology as warehouses), S5 records. **S1–S5 all
        LANDED — BOX FLIPPED [x] (2026-09-10). The chain, in order:**
        1. **Owner ruling (2026-09-10):** topology nodes are a marker-only
           dimension riding the EXISTING per-location caps/suspension — no
           new cap was invented, none needed.
        2. **T2 micro-design (adopted):** anchor = the READ FAN-OUT
           (`per_location_over_quota_rows`), NOT event persistence — event
           writes would be wiped by `persist_over_quota_markers`'
           clear-then-insert (`downgrade.rs:78`), topology counts live in
           per-store DBs unreachable from the tenant Store, and
           `apply_topology_diff` REJECTS rather than over-creates, so there
           is no overflow hook for an event writer to hang on.
        3. **S1+S2 core `8bae644e0`** (6 files, +230): `TopologyNodes` exists
           (`downgrade.rs:87`) deliberately absent from `DIMENSION_ORDER`
           exactly like `KdsScreens`; `limit_for` → `None` (no honest
           tenant-global limit exists to report); `quota_gate::quota_count`
           refuses it LOUDLY with `Internal` (`quota_gate.rs:88`, the
           `KdsScreens` precedent — never a silent 0); read counters
           `count_topology_nodes` + `count_quota_suspended_instances`
           (`workspaces_instances.rs:360/:374`).
        4. **S3 desktop fan-out `fe8df912c`** (2 files, +105/−6): one
           aggregate row per store in the scoped report — limit = SUM of the
           finite per-location caps (max_pos + max_warehouses + max_kds),
           all-None → NO row at all, severity `Over` iff ≥1 quota-suspended
           node or current > limit.
        5. **S4 UI `28a0dc815`** (5 files, +62/−13): `PER_LOCATION_LABEL_IDS`
           (`OverQuotaCard.tsx:38`) replaces the hardcoded two-way ternary
           the design demanded, plus the topology-nodes ftl pair — topology
           rows render under their own label instead of masquerading as
           warehouses.
        6. **S5 script half `5280b6fab`**: the grep-gate's
           `apply_topology_diff` KNOWN-GAP reason records the adopted
           resolution; the entry STAYS as the rejection-only door tripwire
           (self-stales the day that fn grows an INSERT).
        7. **S5 record + flip — this commit.** Companion parity repair
           `2341bdea6` re-allowlisted the desktop-only
           `get/set_location_ticket_prefix_scoped` pair in the tablet shell
           array with a dated reason (inverse staleness — it fails only if
           tablet ever registers them), restoring parity EXIT=0 honestly.
        Gate evidence: core 2907 green at the S1+S2 gate (`8bae644e0`);
        re-run at the flip: core 2909 passed / 0 failed, desktop
        `commands::subscription` 29 passed, OverQuotaCard suite 14 passed,
        `verify-ipc-parity.py` OK (EXIT=0), `verify-quota-coverage.sh` PASS
        (12 sites / 10 covered / 2 KNOWN-GAP / 0 violations). The box's
        clauses now all hold: over-limit resources are readable AND marked
        (markers + card rows, topology included), new creation is blocked on
        every door (wave 4's gates + the in-tx veto), and remediation is
        offered (the card's suspend/recover actions, with archive living in
        the resource screens and the upgrade CTA in the pricing flow — the
        card's own recorded limits).
- [x] **Implement offline synchronization guarantees.** Add durable outbox
      states, retries, conflict handling, idempotency, ordering, clock handling,
      and visible failure states. — **verified complete 2026-09-06** across
      rounds 3–5 against the live code (not the todo's stale premise). Each
      spec clause maps to existing, tested behaviour:
      - **durable outbox states** — `offline_queue.status` pending/synced/failed
        + a `sync_remote_failures` dead-letter side table (pull side). The
        spec's 5-name enumeration is covered semantically: `sending` is
        deliberately absent (at-least-once + idempotency make an in-flight
        state unnecessary and crash-stuck-prone), and retryable-failure folds
        into `pending` (transient failures stay pending and re-drive next
        cycle). Assessed, not an oversight.
      - **retries** — daemon cycle-level exponential backoff with full jitter
        (`compute_backoff`, capped 60s, 60–120s rhythm) + pull-side retry
        budget 3 → dead-letter.
      - **conflict handling** — ADR #21 shared resolver (`apply_push_conflict`);
        a remote product update that disagrees with the local row returns
        `CoreError::Conflict` and dead-letters visibly rather than overwriting.
      - **idempotency** — client-generated item id + server `ON CONFLICT (id)
        DO NOTHING` + `sync_applied_items` receipts; `09c9d0f1` fixed the one
        real gap (a `duplicate id:` replay was stranded as terminal-failed
        instead of synced).
      - **ordering** — strict `created_at ASC` FIFO on every pending query.
      - **clock handling** — durable pull anchor (SYNC-01), operator-rewind
        detection (SYNC-09), AnchorExpired→snapshot recovery.
      - **visible failure states** — daemon status (`backoff_ms`,
        `consecutive_failures`, `last_error`), summary (`failed_count`,
        `conflict_count`), `8dad239c` COR-20 made degraded reads log, and
        dead-lettering stays surfaced in status after the page advances.
      Commits this session: `8dad239c` (COR-20), `09c9d0f1` (duplicate-id),
      `3901b5e3` (unblock platform-sync), `e0a1d7f3` (correct the misleading
      pull-path validation stamp). Remaining outbox ideas (per-item
      `next_attempt_at`, non-retryable fast-fail) are enhancements beyond the
      spec, each needing a migration or a highest-risk-path behavior change —
      deferred, not dropped.
- [x] **Implement the audit baseline and retention schedule.** Paid tiers
      retain basic security events; Plus defaults to 90 days, Pro to 180 days,
      Premium to one year, and Enterprise to three years with a configurable
      contract override. Free has no tenant-facing audit logs. Premium and
      Enterprise also receive full business audit logging, filtering, export,
      and compliance views.
      — **complete except the Enterprise contract override (2026-09-09, S-A
      `6e598c648`):** clause by clause against HEAD — retention windows are
      implemented AND swept (`sweep_audit_retention`, wired in both daemons;
      values match this sentence exactly), security events are logged and now
      have a screen (`security-trail` route, closing the command's zero-caller
      gap), filtering is server-side (outcome / query / keyset cursor), export is
      landed (AUD-09, RFC-4180 CSV with BOM, filter-aware, self-logging), the
      review-checkpoint mechanism is the "compliance views" clause, and the
      Free-tier refusal is enforced as a refusal rather than an empty list.
      **`docs/security/data-residency-and-retention.md` contradicted all of this
      until 09-09** (it claimed "no purge exists" and "decided but not
      implemented" while the sweep was wired — its own 09-09 audit stamp had
      verified `prune.rs:20`, a different table's retention constant). Read that
      page for policy, this one for status.
      **Two sentences the box text needs but did not have.** (1) *Retained is not
      visible*: the read gate is Premium-or-above, so Plus and Pro rows age out on
      a window those tenants can never inspect. Consistent with the wording here,
      and the first time it was written down. (2) The four Premium+ clauses share
      exactly ONE gate: `require_audit_tier` admits Premium and Enterprise to the
      whole surface at once, so there is no way to sell export or the compliance
      views separately from reading the log — and nothing below Premium gets any of
      them, Pro included. If the box text ever means these as separable
      entitlements, the gate has to become per-capability first.
      **Open remainder:** (a) the Enterprise per-contract override — no seam at all
      (`Entitlements::audit_retention_days` is a pure tier delegation), and the fix
      is a signed-payload change owned by `apps/license-server`, so it needs a
      payload-schema owner's ruling, not a local edit; an unsigned local override
      would let a tenant widen the window their own compliance story relies on.
      (b) security-event EXPORT — not a format question: the trail reads the global
      identity DB while `export_audit_log_scoped` opens a store DB, so it needs an
      org-wide-vs-per-store scope decision first.
       — **OWNER RULINGS RECEIVED 2026-09-10 (adopted verbatim):** (a)
       **Enterprise audit-retention: FIXED — the per-contract override will
       never exist.** `Entitlements::audit_retention_days` stays a pure tier
       delegation and the license-server payload seam is not owed; the
       unsigned-override rejection above is the standing rationale, not a
       placeholder for later work. (b) **security-event EXPORT =
       admin-gated, minimal actor + date-range filters** (implementation
       queued). The org-wide-vs-per-store scope question is answered in its
       minimal form — no org-wide export surface; the trail's existing
       admin gate carries.
- [x] **Implement the Memo lifecycle.** Ship both Memo types — Organization
      Memo (owner/admin, all registered terminals) and Location Memo
      (owner/admin/manager, one selected location — since widened to multiple
      locations, `4df091d3`) — with author-chosen
      duration (12h/24h/3d/7d/30d, default 24h), early stop by author or
      higher role, immutable published revisions, delivery and acknowledgement
      states, offline delivery, and retention. Display: staff login screen,
      lock screen, and a dismissible chat-bubble overlay pinned bottom-left
      (redesigned from the top-sliding bar, `eef79ebd`) every 15 minutes
      (30s per cycle; KDS doubles the interval to 30 min, coded as 2× the
      base interval); Location stacks above Organization.
      — **complete except offline delivery and the cloud data path
      (2026-09-07):** schema, state machine, store, desktop authoring IPC +
      screen, banner mounts, server-issued cadence, early stop (`memo:stop`,
      A2), 30-day retention sweep, and revisions all landed
      (`cf69ec3c` → `9062a7c1`; rulings recorded inline below and in the
      ruling journal). "Early stop by higher role" is now author-or-`memo:stop`
      (registry grant, no rank map); "staff login screen" means once the PIN
      pad is up (no pre-auth read); "drafts expire after 30 days" was dropped.
      Open: (a) offline delivery (rides the outbox; needs the tablet data
      path below to matter); (b) the KDS/tablet cloud-read data path —
      memos authored on desktop must reach the cloud DB and the tablet read
      a tenant-scoped endpoint (§"The tablet's Memo surface").
      **SUPERVISOR UPDATE 2026-09-07, HEAD `52af7f9b`: (b) is now COMPLETE
      - the item is functionally done end-to-end.** The full loop is
      committed: publish on desktop -> daemon push (`a009d3cf`) -> cloud
      serving (`eb71d071`/`9d125484`) -> tablet cloud-first read with local
      fallback (`2c5dde8a`) -> upstream ack with monotonic stale-push merge
      (`52af7f9b`, rank-merge integration test pins the downgrade scenario)
      -> retention, early stop, revisions, spec docs all previously landed.
      The only ruled-future sub-item is (a) offline delivery riding the
      outbox - future work, not an open defect. Supervisor recommends
      flipping this checkbox in the next journal pass.
      **FLIPPED 2026-09-07 (journal pass):** closed on that recommendation —
      the terminal ack half landed as `b9278fb0` (tablet cloud-first ack
      + local fallback, wire contract pinned), completing the loop's last
      open slice; offline delivery remains the recorded future-work item.
- [x] **Wire `revise_memo_scoped` (corrections).** The store path is fixed and
      TOCTOU-guarded (`e7b47b83`); this slice is the desktop IPC — gated
      `memo:write`, published-only, tenant-scoped — plus a revise control in
      `MemosScreen`. Ruled in scope 2026-09-07 (§"Separate, smaller point").
      **DONE, supervisor-verified 2026-09-07 at HEAD `315c1e6f`:** command
      registered in desktop `generate_handler!` (`lib.rs:1017`), wired in
      `ui/src/api/memos.ts` + dev-mock, `MemosScreen` revise control landed in
      `9062a7c1`. The checkbox had lagged the code; the journal below was
      already correct.
      **FLIPPED 2026-09-07 (journal pass):** closed on that verification —
      no code change; the box had simply lagged its landed work.
- [x] **Add the Locations-to-Topology entry point.** Keep Locations
      status-oriented, but route location creation/details into the relevant
      scoped Topology Editor graph.
      **DONE 2026-09-09:** per-location `Configure topology` deep-links into
      the scoped Topology Editor (`#/settings/topology?branch=<id>`, parsed
      by SettingsPage into TopologyScreen mount hints — stale branch ids fall
      back to the default branch); per-location `View details` opens a
      read-only profile modal; a header `Add location` action arms the
      editor's Add Branch form (`?create=1`) so creation begins from
      Locations and the editor keeps owning the mutation. AppShell's
      hashchange sync now lands `settings/<section>` deep links when the
      admin workspace is already active. Evidence: `feat(ui): add
      Locations-to-Topology entry point` + 4 test suites (101 tests green,
      typecheck/lint/i18n gates green).
- [x] **Version and publish topology changes.** Preserve validation, optimistic
      concurrency, diff review, rollback/recovery, and an explicit Apply/publish
      boundary for location/workspace/device relationships.
      **CLOSED 2026-09-08 (supervisor round 1)** by ADR #46 Phase 2 — commits
      `af09ff15` (restore-to-draft + pruned-snapshot messaging) and `baecb7d8`
      (the ADR record), logged as Amendment 7 in `todo-global-saas-3.md:32`.
      Validation, optimistic concurrency and the Apply/publish boundary pre-date
      that work; revision history (`315c1e6f`) and the restore-to-draft browser
      UI (`TopologyRevisionBrowser.tsx`, `TopologyScreen.tsx`) are landed.
      **Still open, recorded so it is not dropped: the re-Apply rollback remains
      Phase 3 future work behind its own ADR** (ADR #46 §Phase 3 — taken up only
      on evidence that Phase 2 is insufficient).
      **SUPERVISOR NOTE 2026-09-07: this item is partially unblocked and
      partially delivered by ADR #46** (accepted, see
      `docs/decisions/2026-09-07-adr46-topology-revision-history-and-restore.md`):
      revision history (`315c1e6f`) + the revision INSERT in Apply's
      transaction satisfy the history/rollback half; validation, optimistic
      concurrency and the publish boundary already exist in Apply. Remaining
      when ADR #46 lands: browse/restore UI (Phase 2) and re-Apply rollback
      (Phase 3, own ADR).
- [x] **Scale navigation.** Preserve Operations, Insights, and Configuration;
      add search, stable page registration, favorites, or recent pages before the
      home screen becomes an unstructured card grid. — **verified complete
      2026-09-06** (round 6). The spec's list is disjunctive ("or"); three of the
      four affordances already ship, and the fourth is premature:
      - **stable page registration** — `platform/ui/page-registry` + <!-- dead-ref: ok: page-registry and menu-registry are the crates this item proposes to build -->
        `menu-registry` are the single source of truth; `AppLayout` renders the
        sidebar from `getNavItems()` grouped by a canonical `SECTION_ORDER`
        accordion (Operations/Insights/Configuration preserved), never a
        hardcoded list.
      - **favorites** — `WorkspaceHome` pins by `type_key` (`pinnedKeys`,
        `togglePin`, persisted via `savePins`/`loadPins`), pinned cards sort
        first.
      - **recent pages** — `WorkspaceContext.lastWorkspace` + `WorkspaceHome`
        `lastUsedMap` (`recordLastUsed`/`saveLastUsed`) sort unpinned cards by
        recency.
      - **search** — deliberately NOT added: the picker keys one card per
        workspace *type* (~6-8, bounded regardless of location count because
        `availableWorkspaces` is consumed by `type_key`), so the grid never
        becomes the "unstructured card grid" the clause guards against; a search
        box over 6-8 pinned/recency-sorted cards is gold-plating. Revisit only
        if the picker is ever changed to one-card-per-location-instance.

## Entitlement enforcement consolidation — design (2026-09-08, DSH)

The design for the "Implement entitlements beyond tier comparison" item,
written against HEAD `98cd2b62` and building on the warning recorded on
that item. The resolver (`oz_core::availability`) and the down-grade
detection layer (`oz_core::downgrade` + `Store::assess_downgrade`)
already *explain* and *detect*; this plan makes them the same source the
*enforcement* reads, so a verdict, a gate, and a remediation report
cannot disagree. Nothing here re-derives the reason taxonomy — it exists,
it is tested, and it wins.

**The drift this design closes, measured today:** the tier limit for a
quota family is resolved in three independent places — the creation gates
call `tier.max_*` inline (`enforce_location_quota` at
`db/locations.rs:97`, `enforce_product_quota` at `db/products_crud.rs:212`,
and their three siblings), `QuotaDimension::limit_for` resolves it for
`downgrade::evaluate`, and `AvailabilityFeature::tier_limit` resolves it
for verdicts. All three agree today because they all delegate to the same
`SubscriptionTier::max_*` methods — but "three callers agree by calling
the same four functions" is convention, not structure. The caps DTO adds
a fourth surface: desktop's applies the debug Free→Premium upgrade while
tablet's does not (the gap `dfbc41b2` recorded as unowned), so the two
clients' caps payloads already diverge by construction in dev builds.

**Phase A — one read model per client (`Entitlements`).** New
`oz_core::entitlements`: `Entitlements::from_subscription(&TenantSubscription,
usage: UsageCounts)` builds the session's entitlement facts once — tier
(effective), lifecycle state, add-ons, allowed workspace types, quota
limits, usage counts. Each client's `load_capabilities` becomes a
projection of that struct into its DTO, and `load_feature_verdict`
gathers its `AvailabilityFacts` from the same instance. The per-client
divergence is preserved deliberately: desktop's builder applies the dev
upgrade, tablet's does not (until tablet's caps owner closes that gap),
because the invariant is per-client agreement, not cross-client equality.
Deliverable: caps and verdict share one gather; a new entitlement axis
lands in one place, not four.

**Phase B — one limit table.** `QuotaDimension::limit_for` becomes the
single limit lookup; the five `enforce_*_quota` gates take their limit
from it instead of calling `tier.max_*` inline (signature unchanged —
they already receive the tier). The mapping is verified by a
correspondence test asserting `limit_for(d) ==` the gate's current
lookup for every dimension, so consolidation cannot silently change a
limit. After this, a tier-limit change surfaces identically in a gate
rejection, an `OverQuotaReport` row, and a `quota` verdict.

**Phase C — trial state, client-visible.** The server adds `is_trial` and
`trial_ends_at` to the signed payload (JSON — no schema migration; the
signature covers the payload). The client parses them into
`Entitlements`; `SubscriptionTier::from_db("trial") => Free` remains the
quota answer, with trial-ness carried as a flag and an end date instead
of collapsed away. This unblocks trial-specific UI ("N days left") and
trial-specific policy without a new wire surface.

**Phase D — server-issued per-feature grants.** `server_policy` has one
producer today (`allows_workspace_type`). The signed payload gains an
optional `features` block (`{"analytics": false}` for withhold, true for
grant-beyond-tier), consumed as additional `server_grant` producers in
the verdict path — the resolver's `Some(false)`/`Some(true)` semantics
already cover both directions and their precedence. Enterprise custom
contracts then become payload authoring rather than tier proliferation,
and depend only on custom-role authoring (todo-global-saas-3.md) for the
role half.

**Sequencing and gates.** A and B are client-core-only (no migration, no
wire change) and can land independently; C and D each need a
license-server change to author the payload fields and belong behind a
supervisor go. UI consumers are untouched throughout: the caps DTO keeps
its wire shape, so the parity gate and FTL surfaces stay quiet. The
`scope` axis joins through the same `Entitlements` instance once the
ruling recorded in todo-global-saas-3.md Amendment 4 lands.

## Phases A+B landed — implementation journal (2026-09-08, DSH)

Both client-core phases are in, per the sequencing note above (no
migration, no wire change, UI untouched):

**Phase A — one read model.** `oz_core::entitlements`:
`Entitlements::from_subscription` assembles tier (effective), §B state,
add-ons, and usage once; `build_entitlements` wraps the shared
fail-closed loader (missing/tampered/unreadable → `fail_closed`, never
an error) and takes `debug_upgrade` as a named decision — desktop passes
`true`, tablet `false`, so the per-client divergence the design
preserves is a builder argument rather than an inline `cfg` block that
reads like an accident. Both clients' `load_capabilities` are now
projections (`project_capabilities`) of that instance, and both
`load_feature_verdict`s gather their `AvailabilityFacts` through
`ent.availability_facts(...)` from the same shape — the desktop dev
upgrade runs through `Entitlements::apply_debug_upgrade`, shared with
caps, so a verdict and the payload beside it cannot disagree
(`dfbc41b2`'s rule, now structural instead of two parallel comments).

**Phase B — one limit table.** The five `enforce_*_quota` gates
(locations, terminals, warehouses, staff, products) now take their limit
from `QuotaDimension::limit_for(tier)` instead of calling `tier.max_*`
inline, signatures unchanged, and `AvailabilityFeature::tier_limit`
routes through the same table — the three-callers-agree-by-convention
drift the design measured is closed by structure. `Entitlements`'
limit projections (`max_locations` etc.) read the table too, so a
tier-limit change surfaces identically in a gate rejection, an
`OverQuotaReport` row, a caps payload, and a verdict.

**Correspondence tests** (`entitlements_tests.rs`, 7): the limit
identity is pinned per dimension across every tier from the read-model
side — `limit_for(d) == tier.max_x()` — so consolidation cannot
silently change a limit; plus fail-closed projection identity, usage
in/out identity, the analytics add-on flowing only while active or in
grace, the named dev upgrade promoting only a genuinely active Free row,
and the tablet path (`debug_upgrade: false`) never promoting even in
dev. Both clients' existing subscription suites (24 desktop / 5 tablet)
are the regression proof that the projection is behavior-preserving:
wire shape, numbers, and the `dfbc41b2` fail-closed invariant all pin
unchanged.

**Deliberately left:** `supports_analytics_with_addons`' nominal-Plus
requirement lives on in `Entitlements::supports_analytics` via the
`addon_grant_flows` + advanced_analytics check against the projected
tier — a Free row with the add-on gets analytics in caps exactly as
before, and the verdict's addon server-grant keeps its (pre-existing,
unowned) no-nominal-check shape, recorded here so nobody "unifies" the
two without a ruling.

## Remediation surface landed — journal (2026-09-08, DSH)

The §J item's remaining open halves (owner-facing remediation view) are
now in, commit `aa420395`:

**IPC** — `get_over_quota_report` in both clients, gated
`settings:read` (a diagnostics read echoing quota numbers, same band as
the verdict command), read-only, registered in both `generate_handler!`
lists so the shared UI can invoke it from either shell. It assesses
against the **effective tier** (`build_entitlements(..., debug_upgrade)`
→ `assess_downgrade(&ent.tier)`) — the tier the creation gates actually
enforce — so a dimension reported over quota is exactly one whose next
creation the gate rejects, the detection-layer contract. Desktop splits
the body into `load_over_quota_report` so tests run the production path
synchronously.

**View** — `OverQuotaCard` mounted in LicenseSettings: all-clear line
when nothing is over (`aria-live="polite"`), otherwise each over
dimension renders current/limit/excess with the archive-or-upgrade
guidance. Archiving itself stays in the resource screens — this card
deliberately does not delete anything, matching the §J rule that a
downgrade never silently removes resources. Upgrade CTA rides the
existing pricing flow (C2.2 banners already link it).

**Deliberately deferred, per the detection-slice note:** the persisted
per-resource `over_quota` marker. The live report is computed from the
same `count_*` the gates consult, so it cannot lie about a dimension's
state; a marker would add a migration competing with the rename/ADR
agents' hot files for a number the live assessment already answers. If
an offline-first audit trail of over-quota states is ever needed, that
is the slice that adds it.

**Tests:** desktop 2 (effective-tier assessment incl. the
at-cap-not-over distinction; post-downgrade excess arithmetic — 3
locations / 2 staff / 2 terminals on Free → excess 2/1/1, total 4),
tablet mirror 1 (assesses the same effective tier; 6/6 suite), desktop
suite 26/26, i18nBundle 20/20, `tsc` clean, parity + orphan gates green
on the commit.

## Phase 2 execution plan (2026-09-06)

Phase 1 gates this file, so the P1 list was dependency-triaged against the
Phase 1 checkboxes rather than taken in order. Triage result:

- **Unblocked now:** publish numeric plan limits ✅; offline outbox hardening
  ✅; scale navigation ✅. **All three are now verified complete (2026-09-06)**
  — the migration-free, non-Phase-1-blocked work is exhausted. Everything
  remaining is either migration-gated with an ambiguous window (Memo schema,
  Shifts) or blocked on Phase 1 P0 (entitlements, downgrade, audit baseline,
  regional config, topology entry/versioning).
- **Partially startable:** Memo lifecycle (schema, state machine, and
  owner/admin paths work under today's role checks; manager Location-Memo
  scoping waits for Phase 1 scoped authorization and the §F `memo:write`
  constant); Shifts scope validation (commands exist, per-location scoping
  waits).
- **Blocked:** entitlements beyond tiers (§B), downgrade behavior (centralized
  quotas), audit baseline (entitlement plumbing), regional configuration (§G
  Legal Entity, in flight), Locations→Topology entry and topology
  versioning/publish (rename completion + §I).

Execution order agreed 2026-09-06:

1. **Publish numeric plan limits.** ✅ DONE 2026-09-06 (`883386f4`) — see the
   P1 checkbox above for findings; the enforcement gaps it surfaced are
   recorded there and belong to Phase 1's quota-centralization item. Truth sources: `tierQuotas()` in
   `apps/license-server/paddle_webhook.go` (server-issued stores/POS
   instances/workspace types per tier), `SubscriptionTier::max_locations()` /
   `max_warehouses()` in `crates/oz-core/src/subscription.rs` (client mirror),
   §B grace days (Free/OneTime 7 · Plus 14 · Pro 14 · Premium 30 · Enterprise
   60), and the audit retention schedule above. Render into the website
   pricing table (en + id), `docs/guides/subscription-tiers.md`, and pin the
   numbers with `pricing-content-invariants` assertions. Known gap to surface
   as a decision, not invent: staff identities and KDS screens have no
   server-issued quota field today.
2. **Offline outbox hardening** — queue states, idempotency keys, aggregate
   ordering, visible failure surface. ✅ CLOSED 2026-09-06 — all seven spec clauses
    verified against live code; delivered 8dad239c (COR-20 visibility),
    09c9d0f1 (duplicate-id replay to synced), 3901b5e3 (unblock suite),
    e0a1d7f3 (correct pull-path stamp). See the checked P1 entry + Step 2 status.
3. **Memo groundwork** — `memo:write` constant → schema + 8-state machine →
   owner/admin IPC → deferred manager scoping → display surfaces (KDS cadence
   coded as 2× the shared base interval).
   - Checkpoint (2026-09-06): `728b1598` registered `memo:write` (Manager +
     Admin) and `topology:write` (Admin) through the full inventory contract
     (rbac.rs constant, REGISTRY 83→85, ALL_ENFORCED, preset grants);
     platform-core 330/330. Grants land ahead of enforcement so the §I
     staff:update→topology:write switch cannot lock Admin out.
4. **Scale navigation** after the rename churn settles.

Step 2 (outbox) status: audit closed 2026-09-06 (the delegated audit agent
was stopped after 3 rounds without a report; its scope was fully covered by
direct evidence gathered in rounds 1-2, recorded below). Findings: client
queue is `pending|synced|failed` with no CHECK constraint; permanent-failure
exists as the `sync_remote_failures` side table (attempts/max_attempts/
dead_lettered, atomic requeue); idempotency = item id + server
`ON CONFLICT (id) DO NOTHING` with per-item outcomes; push ordering is
strict `created_at ASC` FIFO (priority column deliberately not honored in
push — priority-jumping would break aggregate ordering); conflicts are
server-wins with a `resolved: conflict` marker counted in the status summary
(OFF-11); tier gating holds (queue visible all tiers, sync gated via
PlanRequired 403 + supports_cloud_sync). The sync_client.rs audit stamp was
stale (its "next: COR-31 timeout" had already landed in sync_pull.rs
10s/120s) — corrected by the rename agent in `c1d14ce8`.

- Checkpoint (2026-09-06): `8dad239c` closed **COR-20**, the spec's
  "visible failure states" requirement for the queue's defensive paths:
  dedup EXISTS and the status summary keep their benign defaults but now
  log op + error via `log_degraded`, and `query_or_none` separates the
  normal `QueryReturnedNoRows` empty case from real DB errors that `.ok()`
  conflated. 5 new tests; offline 54/54, sync 59/59.
- Checkpoint (2026-09-06): deeper push-path read found a real state bug the
  spec's "correct outbox states" clause covers. The server's `push_batch`
  emits only Accepted/Rejected (never Conflict), and a `duplicate id:`
  Rejected means the server already holds the item — the crash-then-repush
  recovery signal. Both client handlers marked ALL Rejected as terminal
  `failed`, but push-side failed items have no requeue path, so an item that
  had actually synced was stranded as a permanent failure polluting
  `failed_count`. `09c9d0f1` routes duplicate-id rejections to
  `mark_offline_synced` (shared `is_duplicate_id_rejection` predicate used by
  both `apply_sync_outcomes` and the daemon's `apply_push_results`); genuine
  rejections still fail, pinned by a boundary test. 3 new tests; oz-core
  sync_client 35/35, platform-sync 299/299.
- Checkpoint (2026-09-06): `3901b5e3` repaired two platform-sync
  `import_snapshot` test fixtures still inserting into the pre-rename
  `store_profiles` table — red at HEAD since `10260a03` renamed it to
  `locations` (the migration preserves columns, so the fix is the table name
  alone). Unblocked the platform-sync suite needed to verify the fix above.
- Checkpoint (2026-09-06): traced the pull (apply_remote) path to settle the
  queue.rs stamp's open "payload validation parity" question. It was a
  non-issue: `create_product_if_absent_in_tx` already rejects blank/oversize
  sku+name, negative price/initial_stock, and returns `CoreError::Conflict` on
  a same-sku-different-data replay, so malformed/conflicting pull items fail
  closed and dead-letter rather than writing garbage. `e0a1d7f3` corrected the
  misleading stamp (comment-only). **Step 2 is now closed as a spec item** —
  all seven clauses verified against live code (see the checked P1 entry); the
  only residuals are beyond-spec enhancements below.

Remaining Step 2 candidates (both need a migration, so they collide with
the rename agent's hot files `migrations.rs`/`migrations_tests.rs`/PG init
while their Legal Entity work is in flight — deferred, not dropped):
client-side per-item retry backoff (no `next_attempt_at` on offline_queue;
note the daemon ALREADY has cycle-level exponential backoff with full jitter
— `compute_backoff`, capped 60s — so the gap is only per-item pacing, which
is lower-value than it first looked) and whether a `sending` in-flight state
is worth its crash-stuck risk given at-least-once + dedup + the
duplicate-id-synced fix now cover correctness. The push-side state model is
now: `pending` (incl. transient-retry), `synced` (delivered incl. replay),
`failed` (genuine server rejection = permanent), pull-side dead-letter.

Coordination: the concurrent Phase 1 rename agent owns the store→location
workstream and recently committed website pricing copy — every Step 1 commit
re-checks tree state first and uses an explicit pathspec.

## Assist-pass verification (2026-09-06, DSH)

- **Repo-wide sweep for the COR-31 defect class came back clean.** Every
  `findings:`/`next:` audit stamp under `crates/`, `apps/`, `platform/` and
  `modules/` was scanned for parenthesized line citations past its own file's
  EOF. One hit — and it was the quoted text inside the `c1d14ce8` correction.
  Nothing else of that kind outstanding.
- **Step 2's remaining starting claims are true as read**, so no phantom work:
  `offline_queue.status` is `TEXT NOT NULL DEFAULT 'pending'` with **no CHECK
  constraint** (`20260813_init.sql:357`), `retry_count` exists while
  `next_attempt_at` does not; and `priority` really is never honored in push —
  every pending-queue query orders by `created_at ASC`
  (`db/offline.rs:252,275,473`), none by `priority`.
- **Green baseline at `728b1598`, so any red from here is new:** website
  `npm run check` exits 0 (42 files / 758 tests; `astro check` 0 errors /
  0 warnings / 25 hints); UI `npm run test` exits 0 (494 files / **8781
  passed, 16 skipped**); UI `npm run typecheck` clean. The website suite's
  stderr is noisy **by design** — jsdom `Not implemented: navigation` and
  `checkout open failed` are failure paths a test provokes on purpose, not
  failures. `todo-global-saas-1.md` used to call these "known failures";
  corrected there so no agent dismisses a real red as expected noise.
- **Docs pointer repair** (`f86b5a72`): both `subscription-tiers.md` copies
  cited a `BUSINESS_PLAN.md` path that never existed; now point at
  `docs/guides/BUSINESS_PLAN.md`. The guides↔records *entitlement* divergence
  is **R36-14 and still open** — deliberately untouched, it needs a ruling,
  not a reformat.

## Memo technical design (2026-09-06, DSH) — ready-to-execute, migration pending

> Superseded 2026-09-07: the window opened and this design landed **as
> amended** — `memos.location_id` became the `memo_locations` join table
> (multi-location, `4df091d3`) and the wire shape carries
> `locationIds: string[]` (`b40593a0`). The single-location `location_id`
> column below is the pre-landing pin, kept for the record.

The migration window is ambiguous (rename agent past schema into dev-mock, but
the LE migration comment says `legal_entity_id` is "intentionally nullable in
this schema-only slice," implying a future NOT-NULL enforcement migration), so
the Memo schema is NOT written this round. This design pins it so the moment
the window opens the migration + state machine + owner/admin IPC is one clean
slice. Grounded in verified conventions: `tenant_id` scoping + RLS (fd7f2ebc),
`locations(id, …, legal_entity_id)` (20260908), `Money`/i64 minor units, the
offline outbox just hardened (delivery/ack ride it), `memo:write` already
registered (728b1598), `init.pg.sql` is generated not hand-edited.

**Two orthogonal state dimensions** (the spec's "delivery and acknowledgement
states" are per-recipient, not per-memo — conflating them is the trap):

- Memo lifecycle: `draft → published → {expired | stopped} → archived`.
  `expired` is set by a sweep comparing `expires_at` to now (no DB clock
  trigger); `stopped` is the early-stop path; `archived` is the retention sweep.
- Per-recipient: `pending → delivered → acknowledged`.

**Schema (three tables, one migration `2026xxxx_memos.sql`):**
- `memos(id, tenant_id→tenants, location_id NULL→locations, author_user_id,
  author_role, title, body, status, duration, published_at, expires_at,
  stopped_at, stopped_by, revision, created_at, updated_at)`. `location_id
  IS NULL` ⇒ Organization Memo (all locations); set ⇒ Location Memo. Index
  `memos(tenant_id,status)`, partial `memos(expires_at) WHERE status='published'`
  for the expiry sweep.
- `memo_revisions(id, memo_id→memos ON DELETE CASCADE, revision, title, body,
  published_at, published_by, UNIQUE(memo_id,revision))` — immutability: an
  edit after publish inserts a NEW revision row and bumps `memos.revision`;
  prior rows are never UPDATEd.
- `memo_recipients(id, memo_id→memos ON DELETE CASCADE, terminal_id,
  user_id NULL, delivery_status, delivered_at, acknowledged_at, acknowledged_by,
  UNIQUE(memo_id,terminal_id))` — `user_id NULL` ⇒ terminal-wide (any user at
  that terminal acks). Offline delivery = a `memo.deliver` pull item; an offline
  ack = a `memo.acknowledge` push item through the existing outbox.

**Guards (server-side, not just UI):**
- Org Memo author ∈ {owner, admin}; Location Memo author ∈ {owner, admin,
  manager} AND author has access to that location (Phase 1 scoped authz — the
  deferred manager half).
- Early stop allowed iff `actor == author_user_id` OR `role_rank(actor) >
  author_role` (author_role is the snapshot taken at publish, so a later role
  change can't retroactively lock the author out or grant a demoted user).
  *(Ruled 2026-09-07: ranks never materialized — early stop is author OR
  `memo:stop` holder; see the ruling section at the end of this file.)*
- All writes require `memo:write`; reads are tenant-scoped + location-scoped.

**Display cadence (spec-pinned constants, single source of truth):**
base notification interval 15 min, 30 s per cycle; KDS = `2 × base` = 30 min
(code the multiplier, not the literal 30, so the "2×" intent survives a base
change); Location Memos stack above Organization Memos. Surfaces: staff login
screen, lock screen, dismissible bottom-left chat-bubble overlay
(amended 2026-09-07, `eef79ebd` — was "top-left notification").

**Open decision to surface, not invent:** memo retention window — the spec says
memos have "retention" but gives no schedule (unlike audit's tier ladder).
Options: reuse the audit retention schedule, or a fixed window. Needs a ruling
before the `archived` sweep is written. — **Ruled 2026-09-07: fixed 30-day
window**, matching the promise the spec already makes ("stopped and expired
Memos remain archived for 30 days before deletion or anonymization"). The
`archived` sweep is unblocked; the exact stopped/expired → archived → deleted
staging is the slice's design work.

**A second open decision of the same kind, currently untracked:** stale-draft
expiry. The rule is stated twice as settled — here ("drafts expire after 30
days without activity") and at `todo-global-saas-1.md:775` — but the state
machine cannot express it. `MemoStatus::can_transition` (`memo.rs:121-131`)
allows `Draft → Published` and `Draft → Archived`, and the doc comment labels
the latter **"(discard)"**, i.e. an explicit author action. There is no
`Draft → Expired` arm, and the store's only sweep is `Published → Expired`
(`db/memos.rs:324`), so nothing ever touches a stale draft.

That is not a free omission, and the module says so itself one line lower: a
live `Published` memo may not go straight to `Archived` because "ending a live
memo is an explicit `Stopped` (early stop), never a silent archive, so the
reason for ending is always recorded." Routing stale drafts to `Archived` to
satisfy the 30-day rule performs exactly that conflation on the draft side —
discard and expiry become indistinguishable afterwards.

Options, none of them invented here:

1. Add `(Draft, Expired)`. Cheapest, but overloads `Expired` to mean both
   "published then elapsed" and "never published", which display and audit
   then cannot tell apart.
2. Add a distinct terminal status for stale drafts. Honest, but changes the
   enum, the schema CHECK, and the generated PG init.
3. Keep `Draft → Archived` and add an `archived_reason` column, which preserves
   the "reason is always recorded" principle the module already commits to.
4. Drop the rule. Genuinely defensible — a draft is visible only to its author
   (`memo.rs:61`), so an un-expired draft leaks nothing to anyone — but then
   amend both spec sentences rather than leaving them to be re-discovered as a
   bug.

Worth ruling on before step (4) builds UI that has to render whichever answer
wins. Unlike the retention window, nothing currently flags this as open, which
is precisely how a decided-sounding spec line goes missing unnoticed.

**Ruled 2026-09-07: option 4 — drop the rule.** A draft is visible only to its
author (`memo.rs:61`), so an un-expired draft leaks nothing and the nuisance
stays cosmetic. Both spec sentences are amended (§"Memo lifecycle" above and
todo-global-saas-1.md's decisions list), `can_transition` gains no
`Draft → Expired` arm, and no sweep touches drafts.

**Build order when the window opens:** (1) migration + `init.pg.sql` regen +
registry entry + column-type lint; (2) `oz-core` memo store + state machine
with tests (the transitions/guards above are pure logic, testable before any
IPC); (3) owner/admin scoped IPC (desktop + tablet, `*_scoped`, parity
allowlist); (4) display surfaces + cadence; (5) deferred manager Location-Memo
scoping after Phase 1 scoped authz lands.

### Step (3) status: ✅ RESOLVED — `verify-ipc-parity.py` is green at `86c278fd`

Kept in place because the reasoning still applies to the next slice, but the
state below is historical. **Resolved 2026-09-06 by `86c278fd`**: the read pair
was registered on tablet (285→287) rather than allowlisted, dev-mock handlers
added for both (508→510), and the two now-stale `scoped_orphans` entries
removed — which is the mechanism working as intended, since the allowlist
comment itself says "an entry that gains a caller fails the gate as stale".
`create_memo_scoped`/`publish_memo_scoped` remain allowlisted as genuinely
transient (no authoring UI yet). Re-run the script before calling any IPC slice
done; do not assume the pre-commit hook covers it.

Checked at `c9772415` with the memo commands registered: **4 violations, exit
1**, all from the new desktop commands having no UI caller yet —
`create_memo_scoped`, `publish_memo_scoped`, `list_active_memos_scoped`,
`acknowledge_memo_scoped`. This is the same trap that shipped Legal Entities
red (`bcd1f501`): the gate is **not** one of the ten `.githooks/pre-commit`
steps and `dev-ci.yml` has no `push` trigger, so it passes every local check
and first appears at PR time. Run the script directly before calling step (3)
done.

Most of it self-resolves once `ui/src/api/memos.ts` exists and invokes them —
that is the expected direction, and the remaining Legal Entity lesson applies:
the dev-mock needs a handler for each, or `invoke()` returns `null` and the
caller silently renders its failure path.

⚠️ **But do not "fix" the two read commands by adding a permission check.**
The gate reports `list_active_memos_scoped` and `acknowledge_memo_scoped` as
"enforces no permission, so it is a redundant twin", which reads like a defect
and is not one. Verified against the spec:

- Memos display on the **staff login screen and the lock screen** — surfaces
  reached before anyone has a role-bearing session. Requiring a permission here
  means staff cannot see the memo the feature exists to show them.
- "The target terminal is read-only and may acknowledge receipt" — an ack is a
  receipt confirmation, not an administrative act. `MEMO_WRITE` would be wrong.

Both correctly do `resolve_session` (authenticated) and nothing more, while
`create`/`publish` both require `MEMO_WRITE`. So the honest remedy is an
`ipc-parity-allowlist.json` `scoped_orphans` entry **with that reasoning**, not
a new check. The gate says as much in its own message; the risk is that the
path of least resistance looks like adding a permission.

Also note the gate now counts **10** "GATED DEAD SURFACE" entries, up from 8 —
`create_memo_scoped` and `publish_memo_scoped` joined. Those two are genuinely
transient (no UI yet); the other 8 predate this workstream.

⚠️ **`list_active_memos_scoped` and `acknowledge_memo_scoped` cannot be
allowlisted on tablet — they have to be registered there.** Checked at
`c9772415`: `apps/mobile-tauri/src/commands/` has **no `memo.rs` at all**
(every "memo" hit in that crate is the substring "mem**ory**"), so the tablet
currently has zero Memo surface. The tempting move is to add four `tablet`
allowlist entries and call the gate green — the file has 153 of them already,
which is exactly how a tablet gap becomes permanent. But the spec puts Memos on
tablet surfaces by name:

- "on **KDS** the interval doubles to 30 minutes" — KDS is served by
  `apps/mobile-tauri/src/commands/kds.rs`. Verified the UI actually reaches
  it on tablet: the tablet has its own entry `ui/src/main.mobile.tsx` (built by
  `npm run build:tablet` → `ui/dist-tablet`, a *separate* bundle from desktop's
  `ui/dist`, so "shared source" alone would not prove it) and that entry calls
  `registerAllFeatures()` at line 23 — no KDS exclusion. A KDS cadence that no
  tablet command can serve is unimplementable.
- The staff **login screen and lock screen** are named display surfaces, and
  the tablet has its own `commands/auth.rs` session path.

So: register `list_active_memos_scoped` + `acknowledge_memo_scoped` on tablet.
`create_memo_scoped` / `publish_memo_scoped` are authoring and *may* follow the
`legal_entities` precedent (desktop-only, allowlisted with a reason) — but that
is a product decision about whether a manager can author a Memo from the floor,
not a parity chore, and it should be written down as a choice rather than
inherited from whatever was convenient.

And the part that bit Legal Entities: the **dev-mock needs a handler for each
tablet command too**, or `invoke()` returns `null` in the browser and the KDS
screen renders its failure path with nothing in the CI logs to say why.

### Step (4) status: cadence + surfaces — what the spec pins, measured at `322c8cd5`

Step (4) is in flight (`MemoBanner.tsx`, `useMemos.ts`, `MemoBanner.test.tsx`,
the `memo-banner-*` FTL keys). Checked against the cadence rules above so the
remaining requirements are visible rather than assumed:

- ✅ **Backend cadence is exactly right.** `memo.rs:286-298` defines
  `NOTIFICATION_BASE_INTERVAL_SECS = 15 * 60`, `KDS_INTERVAL_MULTIPLIER = 2`,
  and *derives* `kds_notification_interval_secs()` from them — the spec's "code
  the multiplier, not the literal 30", implemented as written.
- ✅ **FTL keys are clean.** All five `memo-banner-*` keys have real Indonesian
  values (`Pemberitahuan Lokasi` / `Pemberitahuan Organisasi`, not
  byte-identical, so lint category 1 is satisfied), each is referenced by the
  component *and* a test, and `lint-i18n.sh` passes live. "Location notice" is
  not a substring of "Organization notice", so the unanchored-regex hazard
  flagged for Legal Entity labels does not bite here.
- ✅ **The new tests use exact accessible names, not loose regex** —
  `getByRole('button', { name: 'Acknowledge this memo' })`,
  `getByText('Location notice')`. That is precisely the fix the `/charge/i` bug
  needed in `PosScreen.integration.test.tsx` (see `563b23ac`), applied from the
  start rather than after three tests went vacuous.
- ⚠️ **KDS doubling has no client-side counterpart yet.** `useMemos.ts:17` is a
  single `MEMO_POLL_INTERVAL_MS = 900_000`, and there is no `kds`, multiplier or
  1800s path anywhere in `ui/src/features/memo/`. The banner therefore polls
  every 15 minutes on KDS too — the specific interruption the spec's rationale
  says kitchen traffic cannot afford. If it is planned for the mount step,
  fine; recorded because nothing enforces it.
- ⚠️ **`900_000` duplicates the literal the backend just declared a single
  source of truth.** The backend comment says the base exists "so the 'KDS
  doubles it' intent is expressed as a multiplier, not a duplicated literal" —
  and the UI duplicates it anyway. No TS↔Rust constant parity gate exists (the
  parity scripts cover IPC commands, topology and bundles, not consts), so a
  base change drifts silently. Deriving the UI value from a shared constant or
  from the server response is the fix; "mirrors X" in a comment is what is
  there now, and comments are not enforced.
- ❌ **This bullet was overtaken by a real defect while it was being written.**
  I noted `MemoBanner` was mounted nowhere; it is now being mounted in
  `AppLayout.tsx` and `TabletAppLayout.tsx` — and **neither of those renders on
  any of the three surfaces the spec names.** `AppShell.tsx` early-returns
  before `AppLayout` for every one of them:

  | `AppShell.tsx` | branch | reaches `AppLayout`? |
  |---|---|---|
  | `:367` | `return <SessionLockScreen/>` — **lock screen** | ✗ |
  | `:405` | `<StaffLoginScreen/>` — **staff login** | ✗ |
  | `:530` | `activeWorkspace === 'kds'` → `<KdsScreen/>` only | ✗ |
  | `:544` | other `pageRegistration.fullscreen` pages | ✗ |
  | `:560` | normal authenticated workspace | ✓ |

  Tablet is the same shape: `TabletAppShell.tsx:127` (login) and `:175` (KDS)
  both return before `TabletAppLayout` at `:192`.

  And `MemoBannerMount.test.tsx`, added in the same commit, **cannot catch
  this**: it renders `TabletAppLayout` *directly* (`:52`, `route="sales"`),
  bypassing `TabletAppShell` entirely. So it proves the banner appears when the
  layout is mounted by hand — true, and irrelevant to whether a real session
  ever reaches that layout. A mount test has to render the **shell** and drive
  it into each surface; otherwise it certifies the wiring of a component that
  ships invisible. This is the same vacuity shape as the `/charge/i` tests in
  `563b23ac`: green, technically correct, testing the wrong contract.

  So the chosen mount covers the ordinary POS/admin/inventory views — which the
  spec does **not** list as memo surfaces — and misses all three it does. The
  banner will be invisible on the login screen, the lock screen, and KDS.

  **Now proven empirically, not just structurally.** A throwaway probe rendered
  the real `TabletAppShell` with `activeWorkspace: 'kds'` and spied on
  `listActiveMemosScoped`, against a positive control that rendered
  `TabletAppLayout` directly (exactly what `MemoBannerMount.test.tsx` does).
  Same component, same mock, same token — the only variable is the route:

  | render path | `memoApiCalls` |
  |---|---|
  | `TabletAppLayout` mounted directly (the control) | **1** — spy works |
  | Real `TabletAppShell`, `activeWorkspace: 'kds'` | **0**, banner absent |

  Worth recording how the first two attempts were wrong, because the failure
  mode is easy to repeat: the initial probe reported `memoApiCalls=0` for KDS
  and looked like confirmation, but its *control* also read 0 — the number was
  meaningless. Cause: `useMemos` bails at `if (!token)` (`useMemos.ts:62`)
  before touching the API, and `mockWorkspaceValue` in
  `TabletAppShell.test.tsx:124` does not set `sessionToken`, so it defaulted
  null. Only after passing a token did the control go to 1 and the KDS reading
  become real. A negative result with a non-firing control is not evidence.
  Probe was reverted (`git checkout --`), nothing committed.
- ⚠️ **Which makes the KDS cadence question moot rather than merely missing.**
  The doubled interval could not be expressed today even if the banner did
  render: `MemoBanner()` takes no props (`MemoBanner.tsx:21`) and `useMemos()`
  takes no options (`useMemos.ts:44`), so there is no seam to tell a surface
  apart. But the mount is the blocking issue — fix that first, then the
  multiplier. Note the spec's own rationale ("kitchen traffic cannot afford a
  15-minute interruption") presumes the banner is *on* KDS at all.

### The staff-login surface is architecturally unreachable, not merely unmounted

Found while the Memo agent was idle at `f5d6482f`, checking whether round 17's
mount finding explains all three surfaces. **It does not** — two of the three
are fixed by mounting elsewhere, but the login screen cannot use the command
that exists, and that needs a different kind of decision.

`list_active_memos_scoped` (`commands/memo.rs:166-178`) does two things that
both require an authenticated session:

```rust
let session = state.resolve_session(&session_token)?;
... store.list_active_for_terminal(DEFAULT_TENANT_ID, &session.terminal_id, &now)
```

The terminal identity comes **out of the session**, so there is no way to ask
"what is active for this device" before anyone has logged in.

Checked whether the data even exists pre-auth, because that decides how hard the
fix is — **it does exist**:

- `WorkspaceContext.tsx:149-152` resolves `terminalId` once on mount from
  `getDeviceId()` (ADR #22), with no auth dependency; and
- `AppShell.tsx:81` already holds `terminalId` in scope for every branch,
  including the `StaffLoginScreen` one at `:405`.

So the only missing piece is a command that accepts a terminal id without a
session. The repo already has that exact shape: `get_brand_settings(state)` at
`commands/branding.rs:62` takes no `session_token` and calls no
`resolve_session`, because branding must render before login too.

| surface | session available? | what it needs |
|---|---|---|
| Lock screen | ✓ — `AppShell.tsx:366` reads `if (isLocked && session)` | a mount outside `AppLayout`, nothing more |
| KDS notification | ✓ | a mount outside `AppLayout`, nothing more |
| **Staff login** | ✗ by definition | **a new session-free, terminal-keyed read** |

⚠️ **That command should not be added casually.** Branding is public by
construction — a logo and a store name. A Memo is an internal operational
instruction. A session-free read keyed on `terminal_id` means any caller who can
reach the IPC surface (or the cloud HTTP surface once Memos sync) and knows or
guesses a terminal id can enumerate that tenant's active Memos. The existing
command also hardcodes `DEFAULT_TENANT_ID`, so tenancy is not a constraint there
yet either. Options for the owner to weigh explicitly: expose only a scoped
subset pre-auth (titles only, or Organization Memos only); require a device
handshake that is not a full session; or amend the spec so the login surface
means "once the staff PIN pad is up" rather than "before any authentication".

The third option is legitimate and may be what was already intended — but it
should be written down as a decision rather than discovered by the next agent
mid-implementation, which is how the Legal Entity IPC slice lost two days.

**Ruled 2026-09-07: option 3.** The spec's "staff login screen" is amended to
mean *once the staff PIN pad is up* — after authentication, where the existing
session-scoped `list_active_memos_scoped` already works. No session-free,
terminal-keyed read will be added; the enumeration risk is declined by
construction rather than mitigated. Remaining display work is the lock-screen
and KDS mounts ("a mount outside `AppLayout`, nothing more"), both unblocked.

