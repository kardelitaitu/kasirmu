---
title: Installation
description: "Install kasir.mu step by step: system requirements, downloading and installing the app, first launch, updates, and where to go next."
category: gettingStarted
order: 3
updated: "2026-12-26"
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page. THE TABLE, CHECKED AGAINST A CONTRADICTION THAT LOOKS REAL AND IS NOT: `.github/workflows/release.yml` builds AND publishes macOS and Linux installers — the matrix includes desktop-linux (AppImage+deb), desktop-windows (NSIS+MSI) and desktop-macos (dmg) at :108-141, the publish job copies all three into release-assets, and an inventory gate HARD-FAILS if any of `.AppImage`, `.exe`, `.dmg` is absent (`for ext in AppImage exe dmg`). So the "Coming soon" row for macOS and Linux is not a claim that no installer is built, and the page is not wrong: the repo's own product stance is the same one this table states — README.md:329 ("Windows 10/11 ... is the only working production-ready build"; "Linux builds are in active development"), README.md:41 ("Supported platforms: Windows 10/11 (Production-ready); Android tablet APK & Linux (In active development)"), and docs/plans/_active/todo-beta-testing-january-2027.md:17 ("The Windows desktop engine is already production-ready"). Preview installers exist; supported platforms are narrower. Left exactly as written, and this stamp records why, because a future auditor who greps for `.dmg` in the release workflow will otherwise 'fix' a correct table. · VERIFIED: the download route and the GitHub-releases pointer both resolve; the Windows installer name `kasir.mu_<version>_x64-setup.exe` matches the NSIS bundle the workflow produces; "Settings → System Diagnostics → Check for Updates" matches the shipped nav (SettingsNavTree.tsx:195 'System Diagnostics' + AboutSection.tsx:138 'Check for Updates'); the update path is signature-verified (tauri.conf.json updater pubkey non-empty, release.yml verifies every manifest signature); the "no rollback button — reinstall from the releases page" wording matches the shipped single-direction updater; WebView2 and the 4 GB / 1 GB recommendations are consistent. · NOT re-measured: an actual install on Windows/macOS/Linux, and the installer silent-upgrade path. · Footer is an internal marker, stripped from the built site. -->

## System requirements

| Platform                              | Status      |
| ------------------------------------- | ----------- |
| macOS (Apple Silicon / arm64)         | Ready       |
| Windows 10 / 11 (64-bit)              | Coming soon |
| Linux (x86_64, glibc 2.31+ — Ubuntu 20.04 and newer) | Coming soon |
| Android (tablets & phones)            | Coming soon |

4 GB RAM and 1 GB of free disk space are recommended.

> **Note:** The macOS Apple Silicon build (v0.0.43) is the only download
> available today. There is no Intel Mac build, and no Windows, Linux, or
> Android download yet — those platforms are in progress and will appear
> here when their installers start publishing.

## Download and install

Download it from the [download page](../../download/) — no account is required.
The installer itself is published on
[GitHub Releases](https://github.com/kardelitaitu/kasirmu/releases).

**macOS (Apple Silicon)** — download both
`kasir.mu_0.0.43_aarch64.dmg` and its checksum file,
`kasir.mu_0.0.43_aarch64.dmg.sha256`, then verify the download before
opening it. In Terminal, from the folder you downloaded to:

```sh
shasum -a 256 kasir.mu_0.0.43_aarch64.dmg
cat kasir.mu_0.0.43_aarch64.dmg.sha256
```

The hash printed by `shasum` must match the hash in the `.dmg.sha256`
file. If it does not match, delete the `.dmg`, download it again, and do
not open the mismatched file.

Once the checksum matches, open the `.dmg`, drag **kasir.mu** into
**Applications**, and eject the disk image.

This build is unsigned (not notarized by Apple), so Gatekeeper will warn
on first launch that it cannot verify the developer. That warning is
expected for this download — but only bypass it for a file whose checksum
matched above and that came from the download page or GitHub Releases.
To open it the first time, Control-click (right-click) **kasir.mu** in
**Applications**, choose **Open**, and confirm **Open**. If macOS still
blocks it, open **System Settings**, go to **Privacy & Security**, scroll to the
message about kasir.mu, and choose **Open Anyway**.

**Windows** — coming soon. There is no Windows installer to download yet.

## First launch

The setup wizard asks for an account (or offline-only setup), the shop type,
and an owner login — see [Setup Wizard](../setup-wizard/). The free plan
starts on first launch; you can upgrade any time from Settings → License & Subscription.

## Updates

kasir.mu checks for updates at startup and shares one settled answer across the app,
and shows an **update banner** when a newer release exists. The banner also offers the
install, and it takes a database backup before it does (`ui/src/hooks/useUpdaterInstall.ts:179`).
Updates are signature-verified and installed through the platform installer, so
nothing is applied without your confirmation. There is no rollback button — a
previous version can be reinstalled manually from the releases page.

You can also check by hand from **Settings → System Diagnostics**. The desktop
card shows the running version, a **Check again** button and **Install update**
(the banner offers the same install without opening Settings), and the desktop
status bar's version pill re-runs the check when clicked. When the Android
build ships, the same page will host the APK updater — **Check for Updates**, a resumable download
and a handoff to Android's package installer — and the desktop version pill is
not shown there (the tablet shell has no desktop updater plugin).


## Next steps

[Ring up your first sale](../first-sale/), or see [activation](../activation/)
when you're ready to unlock more locations and cloud sync.

---

Keep reading · **Previous:** [Quickstart](../quickstart/) · **Next:** [Setup Wizard](../setup-wizard/)

<!--

<!--
### Re-verified 2026-12-08 — one control that does not exist in the shell this page describes

The platform table is deliberately UNTOUCHED, for the reason the 2026-10-11 pass recorded: it states
support, not build output. `release.yml` does build AppImage+deb, dmg and NSIS+MSI
(`.github/workflows/release.yml:121-168`; the `bundles` rows) and attaches all three to the
GitHub release (`softprops/action-gh-release` at `:850`), while README calls the Windows build the only
production-ready one. That is a consistent product decision, not a contradiction. The "macOS 12" floor
is left alone too: `apps/desktop-tauri/tauri.conf.json` declares no minimum macOS version at all (only
the mobile app carries `minimumSystemVersion`), and the download page states the same number, so it is
a product statement standing on its own.

**The defect.** "you can check any time from Settings → System Diagnostics → Check for Updates" sent a
desktop reader to a button the desktop shell never renders. The card is shell-guarded by
`isTabletShell` (`ui/src/features/settings/screens/SystemDiagnosticsScreen.tsx:41`), and the
 dead-ref: ok: coordinates below are the 2026-12-08 tree; the shells were split (2622605de) and the probe was reworked (97108244b) since 
command behind it is `check_app_update` (`apps/mobile-tauri/src/commands/updater.rs:175`),
 dead-ref: ok: same 2026-12-08 reading; the tablet commands moved to app_builder.rs:548 
registered in `apps/mobile-tauri/src/lib.rs:1508` only; the desktop shell has no such command
at all. The desktop
update surface is `useVersionStatus` (`ui/src/hooks/useVersionStatus.ts:4-14`, one `updater.check()`
probe per session) consumed by `ui/src/app/UpdateBanner.tsx`, and that banner takes a SQLite backup
before installing (`:62`). The section now separates the two.

**Verified and kept:** the installer name `kasir.mu_<version>_x64-setup.exe` matches `productName` in
`apps/desktop-tauri/tauri.conf.json:3` and the NSIS+MSI targets; signature verification is real (the
`pubkey` at `tauri.conf.json:68-77`, `scripts/verify/verify-updater-signature.mjs`); there is no rollback
button; WebView2 ships with Windows 10/11; the setup wizard and "the free plan starts on first launch"
still match `setup-wizard` and `activation`.

**Code drift flagged, not patched (historical).** The desktop shell has no manual update check at all — no command
and no button. That is a defensible design choice, but it means the only way a desktop user forces a
check is to restart the app; this audit records that and adds no UI. That reading was true on 2026-12-08
and was overtaken on 2026-12-14 by `025cb484f` (`DesktopUpdateCard`, mounted on the desktop diagnostics
page at `ui/src/features/settings/screens/SystemDiagnosticsScreen.tsx:48`).

### Re-verified 2026-12-17 — the desktop shell now HAS a manual update check

`DesktopUpdateCard` (`ui/src/features/settings/screens/DesktopUpdateCard.tsx`) is mounted on the
desktop shell by the same line that mounts the tablet card
(`ui/src/features/settings/screens/SystemDiagnosticsScreen.tsx:48`). It shows the running version
from the shared `useVersionStatus` probe, offers **Install update** while an update is available,
and **Check again** in every settled state; **Check again** calls `resetVersionStatus()`
(`ui/src/features/settings/screens/DesktopUpdateCard.tsx:63-65`, defined at
`ui/src/hooks/useVersionStatus.ts:362`), so a desktop user no longer has to restart the app to
force a check. The status bar's version pill also re-runs that probe
(`ui/src/components/StatusBar.tsx:260-266`).

**Why the page changed.** The previous version of this page said the manual check lived only in
the tablet app and that "the Windows desktop app has no such button: the startup check and its
banner are the whole surface". That stopped being true when the desktop card landed. The section
above now describes both shells in one paragraph.

**What did NOT change.** The tablet shell does not register the desktop updater plugin and the
status bar hides the version pill there (`ui/src/components/StatusBar.tsx:140,298`);
`UpdateBanner` returns null on that shell when `isTablet` is true (`ui/src/app/UpdateBanner.tsx:251`). The tablet's
manual surface remains the APK card with its `check_app_update` command
(`apps/mobile-tauri/src/app_builder.rs:548`). The Android-only wording is kept for that card.

> last audited 18-12-26 by docs-auditor
-->
