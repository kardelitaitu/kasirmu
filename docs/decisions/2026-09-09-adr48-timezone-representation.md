---
num: 48
area: regional
title: ADR #48: Location Timezone Representation & as_of Semantics
status: Implemented (accepted 2026-09-09; re-derived 2026-12-25)
---

<!-- Audited — full stamp history: docs/records/audits/decisions-2026-09-09-adr48-timezone-representation-audit-stamps.md -->

# ADR #48: Location Timezone Representation & as_of Semantics

**Status:** Implemented (accepted 2026-09-09; preset list (`crates/kasirmu-core/src/regional.rs:53`), write-boundary enforcement (`regional.rs:194`, `crates/kasirmu-bridge/src/locations.rs:387`, `crates/kasirmu-core/src/db/provisioning.rs:826` — all three also accept the `UTC` legacy sentinel; the regional axis additionally accepts blank = inherit) and `business_date_in_zone` (`crates/kasirmu-core/src/timezone.rs:214`) verified in tree 2026-12-25)
**Date:** 2026-09-09
**Author:** finisher-E (coder-6) on behalf of the Architecture Team
**Tags:** regional, timezone, iana, as_of, tax, business-date

---

## 1. Context & Motivation

The regional-configuration work (.agents/archived/done-todo-global-saas-2.md, "Regional configuration —
design") needs a location-level timezone. Three decisions are open and were
blocking slice-4 of the regional editor:

1. the **stored** representation of `locations.timezone`,
2. the **editor** format the admin uses to set it, and
3. the **as_of** semantics for the tax/exchange-rate lookups that currently pass
   `Utc::now()` as a placeholder business date.

Indonesia is the launch market. It spans three IANA zones — `Asia/Jakarta` (+07,
WIB), `Asia/Makassar` (+08, WITA), `Asia/Jayapura` (+09, WIT) — and has **never
observed DST**; the last DST-aligned offset change (UTC+7:30 → +07) occurred in
1964 and no seasonal offset has been reintroduced since. Any representation choice
must be honest about that: DST machinery is dead weight here, but political
offset changes remain possible and must be absorbed by zone-data updates rather
than by data migration.

---

## 2. Decision 1 — Stored format: IANA zone names, not fixed UTC offsets

**DECIDED: store `locations.timezone` (and the legal-entity override) as an IANA
zone name string.** Fixed-offset columns are rejected as the stored format.

Rationale:

- (a) **Geography is three-zone, not one-offset.** A fixed-offset picker cannot
  express WIB/WITA/WIT without hardcoding the mapping per row; an IANA name does,
  in one column, and survives a future fourth zone. `crates/kasirmu-core/migrations/20260813_init.sql:803`
  already declares `timezone TEXT NOT NULL DEFAULT 'UTC'`, and
  `crates/kasirmu-core/src/location_profile.rs:31` documents it as "IANA timezone
  (e.g. \"America/New_York\", \"Asia/Jakarta\")". The schema is already IANA-shaped;
  we ratify that rather than retrofit an offset column.
- (b) **No DST, so IANA's DST machinery is unused cost** — but that is not a reason
  to drop IANA. Indonesia's political offset changes (the 1964 +7:30→+07 shift, and
  any future decree) are handled by updating tzdata / the zone name, **not** by
  migrating every location row. A fixed offset would instead fossilize a snapshot
  and require a data migration on every political change.
- (c) **Display format is orthogonal.** Fixed offsets remain a legitimate *display*
  decision (e.g. show "+07:00" in the UI). Storage = IANA name; presentation =
  offset derived from the name at render time. `crates/kasirmu-core/src/regional.rs:244` defines the resolved axis as the
  effective value with its provenance (`RegionalConfig` timezone axis, `:346`).

Since Indonesia has no DST, `Utc::now().with_timezone(&tz)` yields a stable offset
for any stored name; the resolver in `crates/kasirmu-export/src/email_sender.rs:505`
(`resolve_now_in_timezone`) is the existing precedent for "name → instant",
falls back to UTC on an unknown name, and now shares the core offset table
via `crates/kasirmu-core/src/export.rs:166`.

> **Implementation note (2026-12-25).** Storage is IANA names as decided, but
> resolution is a hardcoded fixed-offset table
> (`crates/kasirmu-core/src/timezone.rs:71` `offset_for_zone`), not
> tzdata/`chrono-tz`; DST zones resolve at standard offset. A future political
> offset change is absorbed by editing that table — no data migration, but
> also no tzdata update. Unknown/empty names fall back to UTC
> (`timezone.rs:214`).

---

## 3. Decision 2 — Editor format: bounded IANA preset list

**DECIDED: the regional slice-4 editor presents a bounded preset list of the three
Indonesian IANA zones** (`Asia/Jakarta`, `Asia/Makassar`, `Asia/Jayapura`), with no
free-text offset field and no search box.

Rationale: fewer than five options, so a native dropdown/segmented control is
cheaper and less error-prone than an offset picker or a full IANA search. The
preset map is the authoritative enumerable set; a future non-Indonesian deployment
extends the same bounded list rather than opening free entry (which would let an
admin store an unparseable string the resolver must then fall back from). The
location row remains a full-overwrite surface
(`crates/kasirmu-core/src/db/regional.rs:3-9`), and the preset is now enforced
at every write boundary (see Status), fail-closed, with `UTC` accepted only
as the legacy unset sentinel.

---

## 4. Decision 3 — as_of semantics: business date in the location's zone

**DECIDED: `as_of` is a business date (YYYY-MM-DD) resolved in the location's IANA
zone**, not a raw UTC instant. Keep `Utc::now()` as the *instant* source and
convert: take the current UTC instant, apply the location's IANA zone, and take
the local calendar date as `as_of`.

The contract already expects this: `crates/kasirmu-core/src/db/tax/scopes.rs:497`
`resolve_tax_rate_for_location` rejects a non-`YYYY-MM-DD` `as_of` (`:503-506`,
`parse_effective_date` `:1058`), and the validity window is **exclusive** on
`effective_to` (`window_covers`, `as_of < d` at `:968`; `is_live` `:1021`), so a
boundary day must have exactly one answer. Both cart preview and checkout now
resolve through `business_date_in_zone` (`crates/kasirmu-bridge/src/pos.rs:58-71`,
`apps/mobile-tauri/src/commands/pos.rs:71-84`).

**Correction to the task brief:** the brief asserted "9 wired call sites" passing
`as_of: Utc::now()`. The grep shows **4** production sites that *construct* the
placeholder from `Utc::now().format("%Y-%m-%d")`:

| # | Site | Line |
|---|------|------|
| 1 | `apps/desktop-client/src/commands/pos.rs` | 44 |
| 2 | `apps/tablet-client/src/commands/pos.rs` | 42 |
| 3 | `apps/desktop-client/src/commands/exchange_rates.rs` | 238 |
| 4 | `apps/tablet-client/src/commands/exchange_rates.rs` | 274 |

The table above is the 2026-09-09 record (paths since renamed). **Conversion
record (2026-12-25): all four sites converted.** Desktop POS delegates to the
bridge `tax_scope_now` (`apps/desktop-tauri/src/commands/pos.rs:42,164-171`);
mobile POS `apps/mobile-tauri/src/commands/pos.rs:84`; exchange scoped create
`crates/kasirmu-bridge/src/currency.rs:268`, get-latest `:329`. Residual
deliberate UTC, not in the original four: legacy global `create_exchange_rate`
(`currency.rs:195`, documented contract `:188-194`, no store in scope; the
shell doors were deleted 2026-12-31 — mobile `39523374e`, desktop
`c638a8eed` — so the residual is the bridge function alone) and
`crates/kasirmu-api/src/routes/exchange_rates.rs:181`. `TaxEffectiveDate` no
longer exists; replaced by `TaxSaleScope` (`scopes.rs:921`, `as_of` `:928`) and
`crates/kasirmu-core/src/db/sales_tax.rs:608`.

---

## 5. Status & Follow-ups

- Stored format ratified IANA-shaped; no migration was needed.
- Bounded preset list and write-boundary enforcement landed (see Status).
- Placeholder sites converted (conversion record in §4). Residuals: `UTC`
  sentinel acceptance at write boundaries, the fixed-offset resolution table
  (implementation note in §2), and legacy global exchange-rate UTC.

> last audited 25-12-26 by docs-auditor
