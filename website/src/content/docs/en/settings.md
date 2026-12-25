---
title: Settings & Data
description: "Configure kasir.mu settings and data: store branding and receipts, currencies, device preferences, staff security, and local data management."
category: reference
order: 2
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 1 minor) · Fourth pass; the 2026-10-11, 2026-10-08 and 2026-09-19 bodies are merged below as original evidence.

MAJOR — the sidebar is seventeen screens, not fourteen, and the page denied one of them outright. `NAV_ITEMS` is one flat array: it opens at `ui/src/features/settings/SettingsNavTree.tsx:41`, closes at `:232`, and holds SEVENTEEN entries — the fourteen the page already listed, then Email Reports, Appearance and Local API. All three are real screens, not leftovers: the registry mounts `EmailReportsScreen` (`ui/src/features/settings/screens/registry.ts:74`), `AppearanceScreen` (:75) and `LocalApiScreen` (:76), and none is filtered out by shell or plan — the only filter on the list is the search predicate at `ui/src/features/settings/SettingsNavTree.tsx:551`. So the page's own sentence "There is no Appearance screen" was false at the moment it was read, and a merchant looking for brand colour, logo or interface zoom would have concluded the build was missing a feature it ships.

Why the earlier pass missed it: the SENTENCE was true when the 2026-10-11 stamp was written, and APPEARANCE CAME BACK AFTERWARDS. The screen's own module doc records it (`ui/src/features/settings/screens/AppearanceScreen.tsx:9-13`) — ROUND 158 mounted the screen, because the 15-key settings rebuild had dropped the `appearance` entry the same way it had earlier dropped `email-reports`. A stamp recording "there is no X" ages in the opposite direction from one recording "X is at line N": a line number drifts and reads as wrong, while an absence looks stable right up until the feature lands. The count, the inline order list, "Two of the fourteen" and "The other twelve" were corrected together, since they are one claim.

MINOR — the theme sentence was right and its premise was gone. The theme really is per-device rather than per-user (`localStorage.setItem(STORAGE_KEY, theme)` at `ui/src/app/ThemeProvider.tsx:94`, not a settings key), but it hung off the denial of the Appearance screen. Re-anchored: the Appearance screen exists and carries brand colour, logo, store name, interface zoom and hardware acceleration (`AppearanceSettings`, mounted at `ui/src/features/settings/screens/AppearanceScreen.tsx:24-30`), while the THEME is what stays on the device.

VERIFIED AND LEFT ALONE: the two plan-gated screens are exactly right — `minimumTier` on data-management (`ui/src/features/settings/SettingsNavTree.tsx:123`) and sync-status (:136), both 'plus', badge copy unchanged; the five role presets (owner/admin/manager/staff/auditor) remain the five the staff picker offers, with Custom the sixth in `ROLE_PRESETS`; price overrides are PIN-verified while voids and refunds are role-permission-gated; the Audit Log is append-only; the export wizard and its dry-run import preview hold — but see the correction immediately below. The per-workspace receipt settings and the License tier/expiry/grace/limits blocks hold too.

CORRECTION 2026-12-08 (docs-auditor): the line above first recorded the export wizard as verified WITH the package extension the page printed, `.ozpkg`. That extension is wrong. The real one is `.kasirpkg` (`crates/kasirmu-bridge/src/data.rs:1-2`, `apps/desktop-tauri/src/commands/data.rs:1`, `apps/mobile-tauri/src/commands/data.rs:66`), and the payload carries products, categories, sales and customers — `KasirpkgPayload` (`crates/kasirmu-core/src/kasirpkg.rs:102-112`). The single surviving `.ozpkg` string is a stale doc comment at `apps/desktop-tauri/src/state.rs:13` and is flagged here rather than patched. Checking that the wizard exists is not the same as checking the filename it hands the user — two earlier stamps made the same substitution, which is why the wrong extension survived three passes.

NOT re-measured: the export/import round-trip on real data, the search and pin behaviour on a running settings screen, and the Email Reports and Local API screens' contents beyond the fact that they mount.


STAMP MERGED INTO THIS ONE (2026-12-08) — superseded bodies kept verbatim as plain text:

Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Third pass; the 2026-10-08 and 2026-09-19 stamps are merged below as original evidence. The 2026-10-08 repair is re-verified in full: Settings IS a single flat sidebar — SettingsNavTree.tsx:13 states it in the file's own words and NAV_ITEMS (:41-202) holds exactly FOURTEEN entries, in the order the page lists them (General, License & Subscription, Devices & Connectivity, Business Defaults, Features & Modules, Security & Account, Data Sync, Data Management, Sync Status, Sync Conflicts, Offline Queue, Tax Configuration, Exchange Rates, System Diagnostics). There is no About page and no Appearance page. MINOR REPAIRED — the page listed all fourteen as if they were equally available, but TWO carry a plan gate: data-management (:123 minimumTier 'plus') and sync-status (:136 minimumTier 'plus') render a tier badge and are unavailable on Free (renderTierBadge :264-279; the badge is announced as "Requires {tier} plan"). An unqualified list is the omission a Free-tier reader cannot detect — they would look for Data Management and Sync Status and conclude the build was wrong. A two-sentence note now names both and states that the other twelve ride every plan. VERIFIED AND LEFT ALONE: the "five presets" phrasing remains correct — ROLE_PRESETS (platform/core/src/rbac_presets.rs) holds six entries but the staff picker offers five, and the page's five (owner/admin/manager/staff/auditor) match; user-roles.md carries the same distinction and explains Custom as the sixth. Also verified: price overrides are PIN-verified while voids and refunds are role-permission-gated (the 2026-09-19 repair), Audit Log append-only, the encrypted .ozpkg export wizard, per-workspace receipt settings, and the per-device sound/dark-mode preferences. NOT re-measured: the export/import round-trip on real data, and the search/pin behaviour on a running settings screen.

Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major finding) · Supersedes the 2026-09-19 marker below, kept verbatim. The body's "## The settings sidebar" section described the sidebar as THREE CATEGORIES (Business / Operations / System, with pages Appearance, About, Receipt, Cloud Sync, Email Reports, Retail POS, Restaurant POS, Inventory, Diagnostics, Topology, Local API) — none of which describes the app any more. Verified: ui/src/features/settings/SettingsNavTree.tsx declares ONE FLAT list (its own comments at :13 and :807 say so), 14 pages in NAV_ITEMS (:41-202) — General, License & Subscription, Devices & Connectivity, Business Defaults, Features & Modules, Security & Account, Data Sync, Data Management, Sync Status, Sync Conflicts, Offline Queue, Tax Configuration, Exchange Rates, System Diagnostics. There is no About page and no Appearance page. The paragraph now names the flat list and drops the category framing. NOTE the prior marker below still quotes the three-category text as verified; it was accurate when written and the categories were removed afterwards — kept verbatim as the record. · Repaired against branch 0.0.41. -->

Audit stamp: 2026-09-19 · DSH · status: ACCURATE AFTER REPAIR (3 findings) · 2026-09-19 RE-AUDIT: Finding 1's enumeration named Staff and Roles among the screens that "live in the main navigation's Tools and Finance sections". They no longer live anywhere in the main navigation — `ui/src/features/staff/register.tsx:20-33` registers both routes with fullscreen: true and carries no registerNavItem, so AppShell renders them without AppLayout and the sidebar lists neither. The sentence now separates them from the genuinely Tools-section screens and points at the workspace picker's Tools grid instead. Verified in the running app: the Tools sidebar section lists Terminals, Features, Data, Audit Log, Security Trail, Offline Queue, Shifts, Memos. · 2026-09-09 · DSH · status: ACCURATE AFTER REPAIR (2 findings) · Finding 1, wrong sidebar enumeration: the page listed 18 "settings sidebar" screens, but Settings surfaces 13 children in three categories — SettingsNavTree.tsx NAV_ITEMS (18-171) and CATEGORIES (186-190): Business (General, Appearance), Operations (Receipt, Cloud Sync, Email Reports, Store POS, Restaurant POS, Inventory), System (About, License, Diagnostics, Topology, Local API). Features and Data register with section: 'tools' (`settings/register.tsx:27`,37), Shifts (`shifts/register.tsx:15`), Terminals (`terminals/register.tsx:14`), Staff and Roles (`staff/register.tsx:20`,36), Audit Log (`audit/register.tsx:15`), Offline Queue (`offline/register.tsx:14`), Locations — the app's nav label, not "Stores" — (`locations/register.tsx:15`), Tax Rates (`tax/register.tsx:15`), Exchange Rates (`currency/register.tsx:14`), Promotions (`promotions/register.tsx:14`). List rewritten to the real 13 with the app's own labels, plus one sentence pointing the rest at the main navigation's Tools and Finance sections. Finding 2, PIN overclaim: "price overrides, voids, refunds are PIN-verified" — only price overrides are PIN-verified (`PriceOverrideModal.tsx:65` four-digit PIN; FastPINOverlay manager override per ADR-19 §17 at `PosScreen.tsx:690`,2397); voids and refunds are role-permission-gated (SALES_VOID `void.rs:49`, SALES_REFUND `refunds.rs:84`, manager-only swipe `SalesHistoryScreen.tsx:71`,107) — no PIN step found in either path after three differently-worded searches. Reworded. · Verified true, left alone: pin-to-top (`SettingsNavTree.tsx:292-313`,743-780), five role presets (`StaffManagementScreen.tsx:65-72`), Audit Log append-only immutable with schema triggers (`audit.rs:1`,123,144), export wizard types + "no passwords" users row + dry-run import preview (`DataManagementScreen.tsx:38-43`,63-68,150), encrypted .ozpkg (`commands/data.rs:1`,10), receipt fields incl. paper width/footer/rounding per workspace (`ReceiptSection.tsx:108`,124-138; taxRoundingMode `WorkspaceStorePosSettings.tsx:62`), Appearance theme toggle (`settings.ftl:289-290`), license tier/expiry/grace/limits (`LicenseSettings.tsx:16-23`,75), per-device sound volume/dark mode (`api/settings.ts:116-118`). · id/ counterpart repaired with the same two findings using the app's own id labels.

## The settings sidebar

Settings is a single flat sidebar of **17** focused screens, in this order:
General, License & Subscription, Devices & Connectivity, Business Defaults,
Features & Modules, Security & Account, Data Sync, Data Management, Sync
Status, Sync Conflicts, Offline Queue, Tax Configuration, Exchange Rates,
System Diagnostics, Email Reports, Appearance, and Local API. There are no
categories — every screen is one entry in the same list. **Devices & Connectivity** covers hardware, receipts, and terminals;
**Business Defaults** covers store, receipt, and regional defaults. Pin the
screens you use often so they stay at the top.

Two of the seventeen are paid-plan screens and carry a tier badge below their
plan — **Data Management** and **Sync Status** need Plus or higher
(`minimumTier` in `ui/src/features/settings/SettingsNavTree.tsx`).
The other fifteen are present on every plan, including Free.

## Store settings

Business name, currency, receipt layout, and hardware defaults are configured
here and synced to every register. **Tax Rates** and **Exchange Rates** add
the rates the checkout and reports use. Receipt settings control paper
width, currency and tax display, rounding, the footer, and the printer —
per workspace, so each screen prints its own way. See
[Printer Setup](../printer-setup/) for connections and paper sizes.

## Device preferences

There **is** an Appearance screen: it carries brand colour, logo, store name,
interface zoom and hardware acceleration. The **theme**, though, stays a
per-device preference rather than a per-user one — it is stored on the device,
so it follows the till rather than the person signed in. Per-device preferences
such as sound volume are set on the terminal; see [Terminals](../terminals/)
for what follows the device rather than the user.

## Staff & security

Staff sign in with a PIN or password, and each account has a role — one of
five presets (**owner**, **admin**, **manager**, **staff**, or **auditor**)
— that decides what workspaces and actions are allowed. Price overrides are
PIN-verified, voids and refunds require a manager's role permission, and the
**Audit Log** keeps an immutable record of them. See [User Roles](../user-roles/) for the
full matrix, and [Shifts & Reconciliation](../shifts/) for how the same
trail reconciles cash.

## Data management

The **Data** screen exports, imports, and backs up your data. An export is a
wizard: pick the data types (products, categories, sales, customers, users,
settings) and a date range, and the result is written as an encrypted
`.kasirpkg` file — the same package the Import tab reads back, with a dry-run
preview before anything is replaced. Exports never include passwords, and imports are validated
before anything is replaced. Backups of the local database are the
disaster-recovery copy — see [Offline-First Mode](../offline-mode/) for how
data lives on the device.

## Sync, offline & license

**Cloud Sync** and **Offline Queue** show sync status and what is waiting to
reach the cloud — see [Cloud Sync](../cloud-sync/) and
[Offline-First Mode](../offline-mode/). **License** shows your tier, expiry,
grace period, and limits — see [Licensing & Plans](../licensing/).

The **Local API** screen is where scoped read access is managed; the token
shapes it mints are documented under [API Read Tiers](../api-read-tiers/).

<!--
> last audited 08-12-26 by docs-auditor
-->
