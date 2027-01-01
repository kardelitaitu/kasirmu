# Specta IPC pilot — currency + categories

Approved by the owner 2026-12-25 (reverses the 2026-09-16 no-codegen ruling for this pilot scope). Exact pins: specta =2.0.0-rc.28, tauri-specta =2.0.0-rc.28, specta-typescript 0.0.15. (The prep pinned rc.27 / 0.0.14, but tauri-specta rc.27 is absent/yanked on crates.io as of 2026-12-25, so the nearest available exact pin is used; specta-typescript 0.0.15 is the version pairing specta rc.28.)

## Exit criteria (written before implementation)

1. Pilot commands (currency, exchange-rates scoped, categories scoped) are collected by a tauri-specta Builder in each shell and dispatched through its invoke handler; all other commands keep dispatching through the existing generate_handler! list unchanged.
2. Generated bindings are committed at ui/src/api/generated/desktop.ts and ui/src/api/generated/tablet.ts, header-marked do-not-edit, one file per shell (tablet must not promise desktop-only commands).
3. **Make-or-break:** every generated command function calls loggedInvoke (timing + ERR-06 normalization + IPC timeout), never raw @tauri-apps/api/core invoke. If this cannot be achieved, the pilot is reverted and ts-rs is the fallback.
4. Money/integer fields crossing IPC are TS number (dangerously_cast_bigints_to_number); values must stay within the JS safe-integer bound (|v| <= 2^53 - 1), which POS minor-unit amounts satisfy by construction. Dates remain ISO strings.
5. Hand-written interfaces in ui/src/api/currency.ts that the generator now owns are deleted and re-exported from the generated bindings; no call-site behaviour changes.
6. Drift gate scripts/verify/verify-ipc-bindings.py is wired required (gates.json + check.sh + dev-ci), regenerates via scripts/dev/gen-ipc-bindings.sh, byte-diffs committed bindings, and its self-test plants drift (renamed field / dropped command / raw-invoke import) and proves red.
7. Existing gates stay green: ipc-parity, shell-registration, invoke-parity, shell-size ratchet (growth offset or attributed), UI typecheck + currency/category tests, both shells cargo check.

## Status addendum 2026-12-25 (Doc Auditor)

Pilot scope outgrown same day: audit, customers, products and MoneyDto domains
also migrated; registry is 42 desktop / 41 tablet commands across five domains
(currency, categories, audit, customers, products) plus KDS events.
`verify-ipc-bindings.py` passes with its planted-drift self-test and is wired
required. Exit criteria 1-6 appear met; criterion 7 (existing gates green)
needs the acceptance pass before this plan archives as earned. Expansion
beyond the migrated domains still needs an owner ruling / ADR.

## Status addendum 2026-12-25 (Doc Auditor, 12h plan H2)

Registry is now 93 desktop / 92 tablet commands: analytics, inventory and
reports domains landed after the addendum above (reports `af8693dd7`,
band shims `819916370`), plus finalize_sale/void_pending_sale. The
"expansion needs a ruling" line above is overtaken by those landings;
criterion 7 acceptance pass still owed before archive-as-earned.

## Criterion-7 acceptance addendum 2026-12-25 (Doc Auditor)

Registry is now **115 desktop / 113 tablet** commands across currency,
categories, audit, customers, products, analytics, inventory, reports, edc,
qris and local-payment domains plus KDS events (edc/qris/local-payment
`996428604` landed after the 93/92 addendum; desktop-only
`currency_info_scoped`, `edc_terminal_status`). Generated bindings are
committed, header-marked, `loggedInvoke`-routed with zero raw
`@tauri-apps/api/core` references; drift gate `verify-ipc-bindings.py` is
required (gates.json + check.sh + dev-ci).

Criterion-7 legs run 2026-12-25, all green (working tree, unrelated dirty
files in license-server/foundation/journal paths — acceptance stamp carries
that caveat): verify-ipc-bindings ok (115+113) with 13 planted-drift
self-test cases caught and `--regen` byte-identical; ipc-parity OK (needs
python3.12); shell-registration OK (107 documented divergences);
invoke-parity 421 invokes / 0 violations; shell-size ratchet exactly at
ceiling (bridge 26667, desktop_commands 7224, mobile_commands 11085) with
**22 lines of extraction-pairing debt attributed, not offset** — criterion 7
permits "offset or attributed", the debt is named here; UI typecheck exit 0;
currency/category tests 6 files / 83 passed; both shells cargo check exit 0.

Gap is documentary only: expansion past the original pilot scope has in fact
occurred (through local-payment). Archive-as-earned needs the maintainer to
ratify that scope or split a successor plan for remaining domains.

## Export-refusal addendum 2027-01-01

A refused bindings export must never leave raw-invoke bindings at the destination. On the desktop this now holds by construction: the generator writes a unique scratch sibling (destination name plus a non-`.ts` suffix, removed afterwards, so even an orphaned scratch file is never picked up as bindings), the `loggedInvoke` routing guard judges that text, and only routed text is written to the destination — a routing refusal leaves the previous bindings untouched, and a destination path with no file name is refused before anything is written (`export_bindings`/`scratch_path`/`publish_routed`, `apps/desktop-tauri/src/ipc_specta_export.rs:15,35,57`). The tablet exporter has the same shape (`export_bindings`/`scratch_path`/`publish_routed`, `apps/mobile-tauri/src/ipc_specta.rs:519,539,561`), so criterion 3 holds for the export failure path on both shells, not only for committed bindings.
