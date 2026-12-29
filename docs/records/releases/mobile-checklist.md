<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 2 minor) · Full audit; the prior 2026-09-29 body is merged at the bottom as original evidence. · MAJOR — THE ANDROID TRIGGER IS LIVE AND THIS CHECKLIST TREATED IT AS RETIRED, IN THE ONE DIRECTION THAT STOPS A RELEASE. The prior stamp correctly recorded that iOS has no workflow and left the iOS half intact for an owner decision; the same stamp's framing implied Android was also dead. It is not: .github/workflows/android.yml was restored 2026-09-22, runs on v* tags + workflow_dispatch, and its own header says its secrets are OPTIONAL because an absent keystore yields an UNSIGNED apk that "still proves the build compiles, which is this job's actual assertion". The Android trigger line now says so, and notes that an unsigned artifact will still fail the signing check below — which is the checklist working as intended. · MINOR 1 — THE ARTIFACT NAME. The checklist verified and installed "oz-pos-tablet-aarch64.apk" in two commands. android.yml:197 uploads the artifact as "kasirmu-tablet-aarch64", and ops/packaging/mobile/README.md:155 gives the on-disk APK as kasirmu-mobile-arm64-v8a.apk. Both commands repointed, with a note to substitute your own name. · MINOR 2 — THE iOS TRIGGER now says plainly at the point of use that no live workflow exists and the IPA is a manual build, rather than only in a header a reader may skip. · VERIFIED AND LEFT ALONE: minSdkVersion 26 (tauri.conf.json + build.gradle.kts:35) and iOS minimumSystemVersion 16.0 are both exact; the 44px touch-target floor matches ADR-15 and the modal checklist; the size bands and functional test steps are operational, not code-falsifiable; the TestFlight, Dynamic Type, split-view and device-coverage sections are current work and are NOT deleted. · NOT re-measured: any on-device behaviour, the signing/TestFlight path, or whether a build produces an APK. The prior 2026-09-29 body follows. -->
<!-- PRIOR AUDIT BODY (2026-09-29, preserved as plain text; delimiters stripped) — Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE on its build claims, and one trigger is now dead. The 2026-08-31 docs-auditor stamp (retained below, re-labelled) verified the Android and iOS build parameters against HEAD, and that verification still stands. But the checklist's iOS BUILD TRIGGER no longer exists: it instructs the operator to trigger the GitHub Actions iOS Build workflow on a macOS runner, and there is no live iOS workflow. `.github/workflows/` now contains only `android.yml`, `dev-ci.yml`, `release.yml` and `website.yml`; `ios.yml` exists only as `.github/workflows/attic/ios.yml.bak`, which GitHub Actions does not execute. The release workflow says so itself — `release.yml:24` carries the comment naming mobile as `android.yml.bak / ios.yml.bak` and marking it as not part of the release. So Android builds are live and iOS builds are not, and this checklist still asks an operator to trigger an iOS build. NOT REPAIRED, and the reason is a judgement worth stating: this is an operational checklist, so the instinct is to fix the instruction. But the correct fix is not to delete the iOS half — the product ships an iOS target and the signing, TestFlight, device-coverage and Dynamic Type sections are all still correct work. It is to restore a build path, or to state plainly that iOS releases are currently manual. That is an owner decision about release capability, not a documentation repair, and guessing which would leave a release engineer with a checklist that quietly omits half the platforms the product targets. Flagged prominently for exactly that reason. · ALSO STALE, lower stakes: the artifact names `oz-pos-tablet-aarch64.apk` and the `adb install` line use the pre-restructure binary name; the current mobile app directory is `apps/mobile-tauri` (`apps/tablet-client` no longer exists). Left as written, because an operator substitutes their own build artifact name and the substantive checks — `apksigner verify --print-certs`, CN matching the release keystore DN, the ±5 MB size band, the 44px touch-target check — are what the checklist is for. · The accessibility item (Touch targets >= 44px on both platforms) is the same 44px floor ADR-15 and the modal checklist in this campaign both track, so the three agree. · Prior stamp retained as original evidence; footer bumped to match the new stamp. -->
# Mobile Release Checklist

<!-- Superseded audit marker (2026-08-31 · docs-auditor, body kept verbatim) · retained · status: ACCURATE (build claims verified) · verified against HEAD: Android minSdkVersion 26 (tauri.conf.json:34 + gen/android/app/build.gradle.kts:35); iOS minimumSystemVersion 16.0 (tauri.conf.json:37); APK artifact name oz-pos-tablet-aarch64.apk (android.yml:156); APPLE_TEAM_ID in ios.yml; Android Build + iOS Build workflows exist (android.yml/ios.yml). NFC removed (round-14 fix confirmed absent). QA targets (cold-start ≤5s, memory ≤200MB, touch ≥44px, iPad sizes) are test criteria, not code-falsifiable -->

> **Purpose:** Pre-release verification for Android APK and iOS IPA builds.
> Run through this checklist before every mobile release.
>
> **Estimated time:** 45–60 minutes

## Android

### Build Verification

- [ ] **APK builds without errors**
  - Trigger: GitHub Actions **Android Build** workflow (`android.yml` — ✅ LIVE, runs on a `v*`
    tag or `workflow_dispatch`; no PR trigger by design). On a `v*` tag the G7.2 pilot signing gate fails before building unless `ANDROID_KEYSTORE_BASE64`, `KEYSTORE_PASSWORD` and `KEY_ALIAS` are all set, and the built APK must pass `apksigner verify` without a debug certificate. Only a `workflow_dispatch` compile check may produce an unsigned APK from this workflow, and it must not be distributed; the separate manual `desktop-package-dev.yml` debug APK may appear only on the labelled `dev-builds` prerelease (ADR-79 amendment 2026-12-29) and is never a pilot APK.
  - Download the APK artifact
- [ ] **APK is signed**
  - `apksigner verify --print-certs kasirmu-v<v>-universal-release.apk`
    (`kasirmu-tablet-aarch64` is only the upload-artifact label in
    `android.yml`; the APK inside is `kasirmu-v<v>-universal-release.apk`,
    `-unsigned` when built without a keystore.)
  - CN matches the release keystore DN
- [ ] **APK size is reasonable**
  - Compare against previous release (±5 MB is normal)
  - If >100 MB, investigate debug symbols or unused assets

### Installation

- [ ] **APK installs cleanly**
  - `adb install kasirmu-v<v>-universal-release.apk`  <!-- substitute your own artifact name -->
  - No INSTALL_FAILED_* errors
- [ ] **App launches without crash**
  - Cold start ≤ 5 seconds on a mid-range device (e.g., Samsung A54)
- [ ] **Permissions granted correctly**
  - Camera (barcode scanning)
  - Storage (backup export)
  - Bluetooth (receipt printer, barcode scanner)

### Functional Testing

- [ ] **Staff login works** (PIN entry)
- [ ] **Barcode scanner** scans a test barcode
- [ ] **POS flow:** Add item → complete sale → receipt
- [ ] **Settings:** All tabs open without error
- [ ] **Offline mode:** Enable airplane mode → complete sale → reconnect → sync
- [ ] **Touch targets ≥ 44px** (all interactive elements)
- [ ] **Orientation:** App works in both portrait and landscape
- [ ] **Back button:** Does not accidentally close the app (uses in-app navigation)

---

## iOS

### Build Verification

- [ ] **IPA builds without errors**
  - Trigger: ⚠️ **no live workflow** — `ios.yml` is retired (`attic/ios.yml.bak`) and GitHub never
    executes it. Build the IPA by hand per `ops/packaging/mobile/README.md` (macOS runner).
  - Download the IPA artifact
- [ ] **IPA is signed**
  - `codesign -dv --verbose=4 kasir.mu.app`
  - Team ID matches `APPLE_TEAM_ID`
- [ ] **IPA size is reasonable**
  - Compare against previous release (typically 30–80 MB)

### Installation (TestFlight)

- [ ] **IPA passes App Store Connect validation**
  - No "Invalid Binary" or missing icon errors
- [ ] **Build appears in TestFlight** within 30 minutes of upload
- [ ] **Test invitation email received** by internal testers
- [ ] **App installs from TestFlight** without errors

### Functional Testing

- [ ] **Staff login works** (PIN entry)
- [ ] **Touch targets ≥ 44px** (all interactive elements)
- [ ] **Split-view multitasking:** App renders correctly in 1/2 and 1/3 width
- [ ] **Swipe gestures:** Swipe-left/right on cart panel works (P7-1)
- [ ] **Keyboard:** Hardware keyboard shortcuts work (F1–F12)
- [ ] **Orientation:** App works in both portrait and landscape
- [ ] **Home indicator:** Nothing is obscured by the home indicator or notch
- [ ] **Dynamic Type:** UI remains usable with larger accessibility text sizes

### Device Coverage

Test on at least these iPad sizes:

| iPad Model | Screen Size | Notes |
|-----------|-------------|-------|
| iPad Pro 12.9" | 2048×2732 | Full layout |
| iPad Air 10.9" | 1640×2360 | Mid-range |
| iPad Mini 8.3" | 1488×2266 | Compact layout |
| iPad (gen 10) 10.9" | 1620×2160 | Common enterprise device |

---

## Common Checklist

### Security & Compliance

- [ ] **No debug logs in release build**
  - Check Logcat (Android) / Console (iOS) for `DEBUG`, `TRACE`, or
    sensitive data exposure
- [ ] **okhttp3/NSURLSession logging disabled**
- [ ] **SSL pinning enabled** (if cloud sync is configured)
- [ ] **Minimum OS version verified**
  - Android: API 26 (Android 8.0)
  - iOS: 16.0

### Performance

- [ ] **Cold start ≤ 5 seconds**
- [ ] **Warm start ≤ 2 seconds**
- [ ] **Memory usage ≤ 200 MB** during normal POS operation
- [ ] **No jank / dropped frames** during cart operations

### Data Integrity

- [ ] **Offline queue** works: 10+ transactions queued, then synced
- [ ] **Backup & restore** works end-to-end
- [ ] **No data loss** after force-kill + relaunch

---

## Sign-off

| Role | Name | Date | Signature |
|------|------|------|-----------|
| QA Tester | | | |
| Developer | | | |
| Product Owner | | | |

> Once signed off, tag the release: `git tag v<version> && git push origin v<version>`

> last audited 11-10-26 by docs-auditor
