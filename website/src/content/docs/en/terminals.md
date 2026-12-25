---
title: Terminals
description: "Register and configure kasir.mu terminals: device binding, feature overrides, preferences, terminal status, diagnostics, and topology."
category: guides
order: 5
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Re-audit of the Terminals guide. MINOR (a wrong menu pointer, the class this page has carried before): the Diagnostics section said "Settings → System → System Diagnostics". There is NO "System" group — the settings sidebar is one flat list of 14 items (ui/src/features/settings/SettingsNavTree.tsx:41-202) and `system-diagnostics` is a top-level entry at :194 labelled "System Diagnostics" (:195). Corrected to "Settings → System Diagnostics". · VERIFIED AND LEFT ALONE, all re-derived at HEAD: the Tools-section placement (terminals/register.tsx registers route 'terminals' AND a nav item with section: 'tools', requiredRole: 'manager'), the manager gate, the name + device-identifier model (terminals.rs:3-4 "Each POS device registers itself with a unique name and device identifier"; device binding via set/get/clear_device_binding_scoped at :108/:226/:239), the five override groups (FEATURE_GROUPS at TerminalManagementScreen.tsx:40), per-terminal sound volume / dark mode / auto-zero (TerminalPreferencesCard + HardwareSettingsDto), binding to a store and a workspace instance with clear-to-picker, and the multi-location dashboard's active/online/total counters with a 5-minute online threshold (MultiStoreDashboardScreen.tsx:166-167, ONLINE_THRESHOLD_MS = 5 * 60 * 1000 at :18). · NOT re-measured: a live register/deactivate/delete round-trip, a device binding honoured on a real boot, and the topology editor's terminal rendering (all need a running app plus hardwar

STAMP MERGED INTO THIS ONE — superseded stamp(s) kept verbatim as plain text (delimiters stripped so they cannot nest):

Audit stamp: 2026-09-09 · DSH · status: ACCURATE AFTER REPAIR (1 finding) · Finding: "Open the Terminals screen" — Terminals is not a Settings screen; it registers in the main navigation's Tools section (ui/src/features/terminals/register.tsx:8-16, section: 'tools', label nav-terminals = Terminals, i18nKey in shared.ftl:279; section label nav-section-tools = Tools shared.ftl:259). Added "from the main navigation's Tools section". · Verified true, left alone: name + device identifier with hostname-or-MAC placeholder (terminal-device-id-placeholder terminals.ftl:18-19; device_id hostname comment crates/kasirmu-bridge/src/terminals.rs:522-525), manager role required (register.tsx:8 requiredRole: 'manager'), optional shared secret for sync auth (terminal-secret-label terminals.ftl:20; TerminalManagementScreen.tsx:678), JSON metadata (form.metadata TerminalManagementScreen.tsx:124,132,230), deactivate via isActive toggle and permanent delete with confirm (isActive TerminalManagementScreen.tsx:133,440; deleteTerminalScoped :9; delete confirmation :178-179), feature-override inheritance with Reset all overrides (handleResetOverrides :403, terminal-reset-overrides :835-837), the five override groups and their members verbatim (FEATURE_GROUPS :38-96: Sales 9 features, Payments cash/card/multi-currency, Inventory & Products 4, Hardware printer/drawer/display/NFC, Staff & Security, System), per-terminal soundVolume/darkMode/scaleAutoZero + scaleZeroOnBoot following the device (api/settings.ts:110,116-118 HardwareSettingsDto), device binding to store + workspace instance with clear-to-picker (setDeviceBinding/getDeviceBinding/clearDeviceBinding api/terminals.ts; bindingStores+bindingInstances TerminalManagementScreen.tsx:192-193), multi-store dashboard Active/Online/Total Terminals stats per store (MultiStoreDashboardScreen.tsx:112-113 activeTerminals/onlineTerminals; multi-store-stat-active/online/total-terminals multi-location.ftl:6-8; 5-minute online threshold :17), terminals appear in the topology editor alongside stores and warehouses (NodeTopologyEditor.tsx), pull-on-reconnect (topology sync topologyBranchSync.ts, applyTopology.ts). · id/ counterpart repaired with the same one finding. -->

## What a terminal is

Terminals — the registers you see in the topology — are the devices that run
kasir.mu: a counter register, a tablet, or a kitchen screen. Each terminal has
a name and a device identifier (hostname or MAC address) that **you enter
yourself** — it is not detected automatically, and registration is refused
without it. Managing terminals requires the manager role.

## Registering a terminal

Open the Terminals screen from the main navigation's Tools section and
register the device. Give it a readable name
("Front Counter") and the device identifier (required — the form is rejected
until you supply one), and optionally a shared secret
for sync authentication and JSON metadata. Terminals can be deactivated or
deleted later; deleting is permanent.

## Feature overrides

By default a terminal inherits every feature your plan enables. Overrides
force a feature on or off for one device only. Overrides are grouped the way
the app organizes them:

- **Sales** — retail, restaurant, discount and tax engines, promotions,
  product bundles, loyalty, kitchen display, and table management
- **Payments** — cash, card, and multi-currency
- **Inventory & Products** — inventory tracking, product variants,
  categories, and barcode scanning
- **Hardware** — receipt printing, cash drawer, customer display, and NFC
  reader
- **Staff & Security** — staff login, staff roles, shift management, and
  audit log
- **System** — cloud sync, multi-store, and the remaining system toggles

Typical use: disable card payments on a self-service kiosk, or turn the
kitchen display on for a single screen. Reset all overrides to return a
terminal to plan defaults.

## Terminal preferences

Each terminal keeps its own preferences: **sound volume**, **dark mode**, and
**auto-zero the weight scale on boot**. These follow the device, not the
logged-in user, so a counter and a kitchen screen can each behave the way
their spot needs.

## Device binding

Bind a terminal to a location and a workspace instance so the device boots
straight into that screen instead of the picker — a kitchen screen that is
always the Kitchen Display, a counter that is always the Retail POS. Clearing
the binding returns the device to the workspace picker.

## Terminal status

The multi-location dashboard tracks **active**, **online**, and **total**
terminals and shows terminal status per location, so you can see at a glance
which devices are up and working. Devices report in when they reconnect, and
a terminal that has been offline shows up here before it causes a surprise
at the counter.

## Diagnostics

**Settings → System Diagnostics** shows why each feature is
available or locked for you right now — the same gates the app enforces,
with the reason named. It is read-only and works offline. If a feature is
silent or unavailable on a device, start there: it will say which gate is
blocking it rather than leaving you to guess.

Two gotchas worth knowing up front:

- **Test prints use the last-saved layout.** The test-print button lives in the
  **Store POS** settings card, under *Hardware Actions* — not in the Restaurant
  POS card, which has no test print. It prints your *saved* receipt settings
  (the command re-reads them from the store database at print time), so save
  your draft first or the test shows the old one.
- **A terminal that looks offline** (silent printer, no signal) almost
always needs a reconnect rather than a re-register. Check the terminal's
name and its device identifier (hostname or MAC) and its online/active
status in the dashboard before deleting and re-adding it.

## Terminals in the topology

Terminals appear in the topology editor alongside your locations and
warehouses, and the layout syncs to every device on reconnect. See
[Locations & Topology](../location/) and [Workspaces](../workspaces/).


<!--
### Re-verified 2026-12-08 — two minor corrections and a rotted coordinate list

**Corrected (minor, both twins).** (1) The test-print gotcha sent the reader to the
*Restaurant POS* receipt settings. There is exactly one test-print button in the app and it is in
the **Store POS** card under *Hardware Actions*; the Restaurant POS card has none. The mechanism the
page describes is right — the command re-reads receipt settings from the store database at print
time, so an unsaved draft is not what gets printed — but the place was wrong, which is the only part
a reader acts on. (2) "Overrides are grouped the way the app organizes them" was followed by five
bullets; `FEATURE_GROUPS` has **six** groups. *Staff & Security* and *System* were merged into one
bullet, so the page now lists all six with their members.

**What the coordinates had become.** `FEATURE_GROUPS` is still at
`ui/src/features/terminals/TerminalManagementScreen.tsx:40`, but three other citations in the older
stamps are no longer where they say: the device-binding commands are at
`crates/kasirmu-bridge/src/terminals.rs:398` (`get_device_binding_scoped`),
`:872` (`set_device_binding_scoped`) and `:943` (`clear_device_binding_scoped`), not `:108`/`:226`/`:239`;
the dashboard's three counters are at `activeTerminals` `:195` and `onlineTerminals` `:196` of
`ui/src/features/locations/MultiStoreDashboardScreen.tsx` (total terminals is `terminals.length` in
the markup), not `:166-167`; `ONLINE_THRESHOLD_MS = 5 * 60 * 1000` is at `:19`, not `:18`; and the
settings sidebar is **17** items today, not the 14 the stamp counted — still a flat list, with
`system-diagnostics` still a top-level entry at `SettingsNavTree.tsx:194`.

**Verified and unchanged:** terminals still register in the main navigation's Tools section with
`requiredRole: 'manager'` (`ui/src/features/terminals/register.tsx:7-15`); the device identifier is
still required and still typed by hand (`validate_not_empty("device_id", …)` in
`crates/kasirmu-bridge/src/terminals.rs`, placeholder "e.g. hostname or MAC address" in
`shared-ui/locales/terminals.ftl:18-19`); the shared secret is still optional and still labelled
"Optional shared secret for sync authentication"; the per-terminal preferences (sound volume, dark
mode, auto-zero on boot) still follow the device rather than the user; and the binding still clears
back to the workspace picker.

> last audited 08-12-26 by docs-auditor
-->
