<!-- Audit stamp: 2026-12-20 · updater lane · status: ACCURATE AFTER REPAIR (2) · version lock: 0.0.42 · Repaired 2026-12-20: step 8 now also records that a tag run runs check-release-version.mjs before the build. Earlier:  the Android CI step list now includes the tag-only provenance attestation over the APK + latest-android.json, and notes release.yml attests only desktop assets; step 8 now also records that the generator cross-checks tauri.android.versionName against the tag version and refuses a mismatch. Earlier stamps kept below. -->
<!-- Audit stamp: 2026-12-18 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · Updater-lane pass over the CI section and the Android troubleshooting table. REPAIRED: the `Could not find tools.jar` row cited `.github/workflows/android.yml:79` for the JDK 21 pin; :79 is `jobs:`, the JDK step is :105-109 (`temurin`, `java-version: '21'`). The secrets table listed `KEY_PASSWORD` as though the workflow read it; the workflow does not (:33 says so), and the same fact was already recorded in `docs/guides/platform/android-keystore-guide.md`. The step list stopped at the artifact upload and omitted the tag-only `latest-android.json` generation and release attach that the updater depends on. VERIFIED: the trigger list (tag `v*` plus `workflow_dispatch`, no PR), the NDK 30.0.14904198 install, the optional keystore decode (an absent secret yields an unsigned APK), and the committed scaffold claim. NOT RE-MEASURED: no APK was built in this pass. -->
<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (4 major, 1 minor) · Supersedes the 2026-10-11 stamp below, kept verbatim. The Prerequisites tables had not been re-derived since the toolchain moved; the SAME file already documented the correct versions in its CI and Troubleshooting sections, so this was one document disagreeing with itself.
     REPAIRED — Rust floor: the table said 1.80+; the workspace declares a higher one, so a 1.80 toolchain cannot build this repo.
     REPAIRED — JDK: the table said 17+ and offered Android Studio's bundled JBR as an option, while the Troubleshooting rows below say 21 and name 17 the retired pin — and name the JBR as the thing that breaks Gradle.
     REPAIRED — NDK: the table said 27.x and both env examples pinned `27.0.12077973`; CI installs a much later revision and exports it, so following the page produced a build against a different NDK than the pipeline.
     REPAIRED — Android SDK: the table said 34+; the committed scaffold sets `compileSdk = 36` and `targetSdk = 36` (`apps/mobile-tauri/gen/android/app/build.gradle.kts:30`).
     VERIFIED — the Android CI section needed no change: JDK 21 (`.github/workflows/android.yml:76`), the explicit NDK install (`.github/workflows/android.yml:92`), and the tag-only trigger were all correct when the 2026-10-11 pass checked them and are still correct.
     VERIFIED — `minSdk = 26` (`apps/mobile-tauri/gen/android/app/build.gradle.kts:35`), which is the Android 8.0 floor the platform guides quote.
     NOT RE-MEASURED — no APK was built, so the versions are checked against the workflow, the scaffold and the workspace manifest, not against a completed build. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 2 minor) · Re-audit of the mobile build guide; the 2026-10-08 and 2026-07-22 stamps are merged at the bottom as original evidence, delimiters stripped so they cannot nest. · MINOR 1: the Resources list labelled its link 'ADR #4: Frontend Restructure' while the target file is docs/decisions/2026-03-01-frontend-restructure.md, whose front matter reads num: 3 and title 'ADR #3: Frontend Restructure'. ADR #4 is a DIFFERENT decision (Store-First Tenancy & Workspace Type/Instance Architecture, 2026-07-10), so a reader following the label lands on the wrong record. Corrected to #3. · MINOR 2: the troubleshooting row for INSTALL_FAILED_UPDATE_INCOMPATIBLE told the reader to run `adb uninstall mu.kasir.tablet`. No such applicationId exists: apps/mobile-tauri/tauri.conf.json:5 sets identifier mu.kasir.mobile, and apps/mobile-tauri/gen/android/app/build.gradle.kts:34 sets applicationId = mu.kasir.mobile. The tablet app was com.ozpos.tablet before the rebrand (recorded in-tree at apps/mobile-tauri/src/state.rs:472), so the row named a bundle id that has never been the post-rebrand one; the command would have failed with 'Failure [DELETE_FAILED_INTERNAL_ERROR]'. Corrected, with the pre-rebrand spelling recorded beside it. · VERIFIED AND LEFT ALONE (each re-derived at HEAD, not inherited): every cited path resolves — ui/vite.mobile.config.ts, ui/src/main.mobile.tsx, ui/src/app/tablet/, ui/src/hooks/{useOrientation,useSwipe,useKeyboardAvoidance}.ts, ui/index.mobile.html, apps/mobile-tauri/{Cargo.toml,AGENTS.md}, apps/mobile-tauri/gen/android/, docs/guides/platform/ios-build-guide.md, .github/workflows/attic/ios.yml.bak; the crate-type claim is exact (Cargo.toml:12 = ["staticlib", "cdylib", "rlib"]); the CI section was re-read against the live .github/workflows/android.yml and is correct in every particular — triggers are push tags ['v*'] plus workflow_dispatch with NO pull_request, JDK 21 (:79), NDK 30.0.14904198 installed explicitly (:92) with ANDROID_NDK_HOME exported (:93), cargo-ndk installed (:126), beforeBuildCommand 'npm run build:mobile --prefix ../ui' taken from apps/mobile-tauri/tauri.conf.json:9 (:109), the keystore.properties block is conditional on ANDROID_KEYSTORE_BASE64 (:138-148) so an absent keystore yields an unsigned APK, and the four named secrets match the workflow's own header (:31-34); the retired-iOS record matches .github/workflows/attic/ios.yml.bak:13-19 which lists exactly the six APPLE_* / KEYCHAIN_PASSWORD names the page cites. · THE TWO PAGES IN THIS BATCH CARRY A DELIBERATE-REBRAND POLICY and it was honoured: ops/packaging/README.md retains three legacy `oz-pos` strings ON PURPOSE, and I verified all three are genuinely load-bearing — NF_PROJECT_ID at .github/workflows/dev-ci.yml:1675 defaults to 'oz-pos' with an in-file comment confirming the project was never renamed, and PREFIX_ALLOWLIST in .agents/skills/skill-drift-guard/scripts/detect.sh:802 contains 'oz-pos oz-cloud' as deliberate exceptions. `ops/install/uninstall.sh` keeps the legacy binary and .desktop names at :63-65 and :87-88 as upgrade cleanup, which is correct: install.sh writes its own kasir.mu.desktop (:282, :304) and removing the legacy sweep would strand pre-rebrand installs. · AMBIGUOUS, NOT CLAIMED AS DRIFT: the APK/AAB output filenames (kasirmu-mobile-arm64-v8a.apk, kasirmu-mobile.aab) are Tauri-bundler-generated and cannot be falsified without running a mobile build; tauri.conf.json's productName is 'kasir.mu', so the exact artifact name is not derivable from the tree. Left as written. · NOT re-measured: any real device round-trip, an actual APK/AAB/IPA build, the Android toolchain versions resolving on a host, and the iOS scaffold (still ungenerated — gen/apple/ does not exist, exactly as the prerequisite banner states). -->

<!-- dead-ref-prefix-ok: apps/mobile-tauri/gen/ -->

> **Prerequisite — the iOS scaffold is not in this repository.** Verified 08-09-26:
> `apps/mobile-tauri/gen/` contains only `android/` (49 tracked files) and `schemas/`.
> There is no `apple/` directory, committed or on disk. `.gitignore` states the policy
> explicitly — *"the generated scaffold under `apps/*/gen/` is COMMITTED so CI and
> contributors don't need the Tauri CLI installed to build"* — and Android follows that
> policy while iOS has never been generated. So **every `gen/apple/...` path below
> describes output of `cargo tauri ios init`, which must be run on a macOS host first.**
> The project filename is also not stable: this guide says `kasirmu-mobile.xcodeproj`
> while `docs/guides/platform/ios-build-guide.md` says `kasir.mu.xcodeproj`, and neither can be
> verified until the scaffold exists. Prefer discovery over a hardcoded name:
> `find apps/mobile-tauri/gen/apple -maxdepth 1 -name "*.xcodeproj"`.

> **Out for beta (ADR-79, 2026-12-25).** iOS/iPad is not part of the beta or pilot: no build, no TestFlight track, no support promise. The iOS sections below are revival documentation only and describe no current pipeline. Pilot Android distribution is a signed APK via sideload or a closed track — not Play Store production.

# kasir.mu Mobile Build & Deployment Guide

> Build kasir.mu for Android tablets using Tauri v2 mobile. (iOS/iPad: out for beta, ADR-79 — revival sections only.)

---

## Table of Contents

1. [Prerequisites](#prerequisites)
2. [Quick Start](#quick-start)
3. [Android Setup & Build](#android-setup--build)
4. [iOS Setup & Build](#ios-setup--build)
5. [CI/CD Pipelines](#cicd-pipelines)
6. [Tablet App Architecture](#tablet-app-architecture)
7. [Orientation & Touch UX](#orientation--touch-ux)
8. [Signing & Distribution](#signing--distribution)
9. [Troubleshooting](#troubleshooting)

---

## Prerequisites

### General

| Tool | Version | Install |
|------|---------|---------|
| **Rust** | stable (1.88+) | `rustup install stable` |
| **Node.js** | 22+ | `winget install OpenJS.NodeJS.LTS` or [nodejs.org](https://nodejs.org) |
| **Tauri CLI** | ^2 | `cargo install tauri-cli --version "^2" --locked` |

### Android

| Tool | Version | Install |
|------|---------|---------|
| **JDK** | 21 | `winget install EclipseAdoptium.Temurin.21.JDK` (not Android Studio's bundled JBR — see Troubleshooting) |
| **Android SDK** | platform 36 (the scaffold sets `compileSdk = 36`) | Android Studio → SDK Manager |
| **Android NDK** | 30.0.14904198 | SDK Manager → SDK Tools → NDK (pin it to the revision CI installs) |
| **cargo-ndk** | latest | `cargo install cargo-ndk --locked` |
| **Rust targets** | 3 targets | `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android` |

Set these environment variables (or add to a `.env` file in the project root):

```env
ANDROID_HOME=C:\Users\YourUser\AppData\Local\Android\Sdk
ANDROID_NDK_HOME=C:\Users\YourUser\AppData\Local\Android\Sdk\ndk\30.0.14904198
JAVA_HOME=C:\Program Files\Eclipse Adoptium\jdk-21
```

### iOS (macOS only)

| Tool | Version | Install |
|------|---------|---------|
| **Xcode** | 16+ | Mac App Store |
| **iOS SDK** | 18+ | Included with Xcode |
| **Rust targets** | 3 targets | `rustup target add aarch64-apple-ios x86_64-apple-ios aarch64-apple-ios-sim` |
| **Apple Developer account** | — | [developer.apple.com](https://developer.apple.com) |

---

## Quick Start

### Android

```bash
# 1. Install prerequisites (see above)
# 2. Build the UI frontend
cd ui && npx vite build --config vite.mobile.config.ts

# 3. Initialize the Android project (one time)
cd apps/mobile-tauri && cargo tauri android init

# 4. Run on connected device / emulator
cargo tauri android dev

# 5. Build a release APK
cargo tauri android build --apk --target aarch64
```

### iOS

```bash
# 1. Install prerequisites (macOS + Xcode required)
# 2. Build the UI frontend
cd ui && npx vite build --config vite.mobile.config.ts

# 3. Initialize the iOS project (one time)
cd apps/mobile-tauri && cargo tauri ios init

# 4. Open in Xcode and configure signing
open "$(find apps/mobile-tauri/gen/apple -maxdepth 1 -name "*.xcodeproj" | head -1)"
#    Set Team + Bundle Identifier in Signing & Capabilities

# 5. Run in iOS simulator
cargo tauri ios dev

# 6. Build a release IPA
cargo tauri ios build --release
```

---

## Android Setup & Build

### Environment Variables

```bash
# Required for Android build tools
export ANDROID_HOME=$HOME/Android/Sdk
export ANDROID_NDK_HOME=$HOME/Android/Sdk/ndk/30.0.14904198
export JAVA_HOME=/usr/lib/jvm/java-21-openjdk
```

### Build Commands

```bash
# Debug build for testing
cd apps/mobile-tauri && cargo tauri android build --apk

# Release build (signed, requires keystore)
cd apps/mobile-tauri && cargo tauri android build --apk --target aarch64

# Android App Bundle (future Play option — pilot is signed-APK sideload/closed track, ADR-79 G7.3)
cd apps/mobile-tauri && cargo tauri android build --aab
```

### Common Flags

| Flag | Purpose |
|------|---------|
| `--apk` | Build APK (not AAB) |
| `--aab` | Build Android App Bundle |
| `--target aarch64` | Only build for arm64 (faster) |
| `--target armeabi-v7a` | 32-bit ARM |
| `--target x86_64` | Emulator |

### Output Locations

```
APK:  apps/mobile-tauri/gen/android/app/build/outputs/apk/universal/release/kasirmu-v<v>-universal-release.apk
AAB:  discover with `find apps/mobile-tauri/gen/android/app/build/outputs/bundle -name "*.aab"` (no live workflow builds one)
```

---

## iOS Setup & Build

### Build Commands

```bash
# Development (starts iOS simulator)
cd apps/mobile-tauri && cargo tauri ios dev

# Release IPA (for TestFlight / App Store)
cd apps/mobile-tauri && cargo tauri ios build --release
```

### Output Location

```
IPA:  discover with `find apps/mobile-tauri/gen/apple -name "*.ipa"` (iOS out for beta; revival only)
```

### Code Signing Setup

1. Open the Xcode project:
   ```bash
   open "$(find apps/mobile-tauri/gen/apple -maxdepth 1 -name "*.xcodeproj" | head -1)"
   ```
2. Select the target → **Signing & Capabilities**
3. Choose your **Team** from the dropdown
4. Use a unique **Bundle Identifier** (e.g., `com.yourcompany.kasir.tablet`)
5. Ensure the provisioning profile matches your distribution method

---

## CI/CD Pipelines

**One mobile workflow is live: `android.yml`.** This section previously described
two, including an iOS pipeline — that workflow is **retired** and GitHub never
executes it. Corrected 2026-10-08 against the live file.

### Android CI (`android.yml`) — LIVE

Triggered by **tag `v*`** and **manual `workflow_dispatch`** only. There is
**no PR trigger**, deliberately: a workflow nobody can exercise locally must not
be able to block a merge.

Pipeline steps (re-read from `.github/workflows/android.yml`, 2026-10-08):
1. Setup **JDK 21** (matching `apps/mobile-tauri/AGENTS.md` — the earlier text here said JDK 17, which the workflow's own comment records as the retired pin)
2. Setup Android SDK
3. Install **Android NDK 30.0.14904198** explicitly and export `ANDROID_NDK_HOME`
4. Install the `aarch64-linux-android` Rust target
5. Build via the Tauri CLI, which runs `npm run build:mobile --prefix ../ui` as its `beforeBuildCommand` — the tablet UI is **not** built as a separate step
6. On a `v*` tag the G7.2 gate fails pre-build without the keystore secrets and the APK must pass `apksigner verify` (no debug cert); only `workflow_dispatch` may build unsigned. Decode the keystore from `ANDROID_KEYSTORE_BASE64` (only when that secret is set; an absent keystore yields an **UNSIGNED** APK that still proves the target compiles)
7. Upload the artifact (`kasirmu-tablet-aarch64`)
8. On a `v*` tag only: first run `check-release-version.mjs` against the pushed tag
   (tag ↔ app versions ↔ CHANGELOG heading) so a mismatched tag fails before the
   build; then generate `latest-android.json` from the APK's digest and ABI
   (the generator refuses a `tauri.properties` whose `tauri.android.versionName`
   disagrees with the tag version, so a manifest cannot name a version the APK was
   not built as), attest build provenance over the APK and the manifest (`id-token` + `attestations`
   write on the job; `release.yml` attests only desktop assets), then
   attach the APK and the manifest to the draft GitHub Release that `release.yml`
   creates (`release.yml` waits for both before it publishes)

The project scaffold is **committed** (`apps/mobile-tauri/gen/android/`), so
there is no `cargo tauri android init` step — the earlier text here described one.

**Secrets:**

| Secret | Purpose |
|--------|---------|
| `ANDROID_KEYSTORE_BASE64` | Base64-encoded `.keystore` file |
| `KEYSTORE_PASSWORD` | Keystore master password, also written as the single `password` that `build.gradle.kts` uses for both key and store |
| `KEY_ALIAS` | Key alias in the keystore |

`KEY_PASSWORD` is **not** read by the workflow (`.github/workflows/android.yml:33`); a
secret with that name would do nothing. Generate the keystore with matching
`-storepass`/`-keypass`, as `docs/guides/platform/android-keystore-guide.md` says.

### iOS CI — RETIRED

There is **no live iOS workflow**. `.github/workflows/ios.yml` was renamed to
`.github/workflows/attic/ios.yml.bak` by `23c963303` (2026-09-02); GitHub never
executes a `.bak` file. Even if restored it could not run: no `gen/apple/`
scaffold is committed.

The manifest it consumed is kept as **revival documentation**, not today's
pipeline (`.github/workflows/attic/ios.yml.bak:13-19`): `APPLE_TEAM_ID`,
`APPLE_BUNDLE_ID`, `APPLE_PROV_PROFILE_BASE64`, `APPLE_CERT_BASE64`,
`APPLE_CERT_PASSWORD`, `KEYCHAIN_PASSWORD`. See
`docs/guides/platform/ios-build-guide.md` for the full retirement record.

---

## Tablet App Architecture

### Code Sharing

The tablet client (`apps/mobile-tauri`) shares most code with the desktop client:

| Layer | Shared? | Details |
|-------|---------|---------|
| Rust crates | ✅ Full | `kasirmu-core`, `kasirmu-payment`, `kasirmu-hal`, `kasirmu-security`, etc. |
| React components | ✅ Full | All feature screens, shared components |
| API layer | ✅ Full | `ui/src/api/*` — works with both desktop and tablet |
| Hooks | ✅ Full | `useOrientation`, `useSwipe`, `usePosState`, etc. |
| **Shell** | ❌ Tablet-only | `ui/src/app/tablet/` — bottom tab bar layout |
| **Entry point** | ❌ Tablet-only | `ui/src/main.mobile.tsx` |
| **Build config** | ❌ Tablet-only | `ui/vite.mobile.config.ts` → `ui/index.mobile.html` |

### Key Differences from Desktop

- **Bottom navigation bar** instead of sidebar
- **Touch targets ≥ 44×44px** (the WCAG 2.2 minimum; the bottom nav uses 48px — see the §Touch Target Sizes table below, which this line contradicted until 2026-10-08)
- **Larger typography** (16–28px body text)
- **Safe-area inset support** for notched devices (`env(safe-area-inset-*)`)
- **Scrollbar styling** for touch (thin, transparent)
- **Orientation lock** — landscape-primary for POS screens
- **No window resize** — fixed fullscreen on mobile

### Project Structure

```
apps/mobile-tauri/         # Rust + Tauri configuration
├── Cargo.toml              # Crate type: ["staticlib", "cdylib", "rlib"] (mobile requirement)
├── tauri.conf.json         # Bundle config, minSdkVersion, iOS minimum version
├── build.rs                # Tauri build script
├── src/
│   ├── main.rs             # Entry point
│   ├── lib.rs              # Plugin registration, invoke_handler
│   ├── commands/           # Tauri commands (same pattern as desktop)
│   ├── state.rs            # App state
│   └── error.rs            # Error types
└── gen/                    # COMMITTED (see root .gitignore:182-191) — CI builds without the Tauri CLI
    └── android/            # Gradle project, 50 tracked files (scaffold created by `cargo tauri android init`;
                            #   57 today counts gen/ as a whole — schemas/ adds 7, re-measured 2026-10-19)
                            #   gen/apple/ does NOT exist: iOS has no scaffold in this tree

ops/packaging/mobile/README.md  # This file
```

---

## Orientation & Touch UX

### Orientation Lock

The tablet app uses the `useOrientation` hook (`ui/src/hooks/useOrientation.ts`) to:

1. **Lock to landscape-primary** on mount (via `window.screen.orientation.lock()`)
2. **Track orientation changes** via `orientationchange` and `resize` events
3. **Provide layout reflow data** — `isLandscape`, `angle`, `viewportWidth`, `viewportHeight`

The hook is wired into `TabletAppShell`:

```tsx
// In TabletAppShell.tsx
const { orientation } = useOrientation('landscape-primary');
// orientation.isLandscape → true when in landscape
// orientation.angle → 0, 90, 180, 270
```

### Touch Gestures

The app supports the following touch gestures:

| Gesture | Action | Component |
|---------|--------|-----------|
| Swipe left on cart | Open payment modal | `PosScreen` via `useSwipe` |
| Swipe right on payment modal | Go back to cart | `PaymentModal` via `useSwipe` |
| Swipe left on cart line | Reveal remove button | `CartLineItem` via `useSwipe` |
| Swipe right on cart line | Hide remove button | `CartLineItem` via `useSwipe` |
| Pull-to-refresh | Reload data | SalesHistory, OfflineQueue, KDS |

### Touch Target Sizes

All interactive elements meet the WCAG 2.2 minimum of 44×44px:

| Element | Size |
|---------|------|
| PIN pad keys | 56×56px |
| Product card add-to-cart | 44×44px |
| Filter chips | 44px height |
| Tab buttons | 44px height |
| Settings switches | 44px height |
| Bottom nav tabs | 48px height |
| Qty control buttons | 44×44px |
| Cart line remove | 44×44px |

### Keyboard Avoidance

The `useKeyboardAvoidance` hook detects keyboard open/close on mobile and scrolls the active input into view:

- `visualViewport` API for resize detection
- `scrollMargin` to ensure inputs are not hidden behind the keyboard
- Applied to: PaymentModal (customer search), SettingsPage text inputs, StaffLoginScreen

---

## Signing & Distribution

### Android Keystore

Generate a keystore for signing release builds:

```bash
keytool -genkey -v -keystore kasirmu.keystore \
  -alias kasir -keyalg RSA -keysize 2048 -validity 10000
```

**Security notes:**
- Keep the keystore **out of version control** — add `*.keystore` to `.gitignore`
- Never hardcode passwords; the CI workflows write `keystore.properties`
  from the `KEYSTORE_PASSWORD` / `KEY_ALIAS` secrets
- In CI, restore from `ANDROID_KEYSTORE_BASE64` GitHub secret
- Best practice: rotate the keystore every 2 years

**Signing (official Tauri v2 route):** the CLI has no keystore flags — the
workflows decode the keystore into `apps/mobile-tauri/gen/android/` and
write `keystore.properties` (password / keyAlias / storeFile), which the
tracked `build.gradle.kts` `signingConfigs` block reads. Without the file
the APK/AAB builds unsigned.

### iOS Certificate & Profile

1. **Generate a distribution certificate** on your Mac:
   - Xcode → Settings → Accounts → Manage Certificates → Apple Distribution

2. **Create a provisioning profile** at [developer.apple.com](https://developer.apple.com):
   - Certificates, Identifiers & Profiles → Profiles → +
   - Select **App Store** or **Ad Hoc** distribution
   - Include the tablet app's bundle identifier
   - Download and install

3. **Export as p12** for CI use:
   ```bash
   # From the Keychain Access app, export the certificate as .p12
   # Then base64-encode for GitHub secrets:
   base64 -i distribution.p12 -o distribution.p12.b64
   base64 -i profile.mobileprovision -o profile.mobileprovision.b64
   ```

### Distribution Channels

| Channel | Android | iOS |
|---------|---------|-----|
| **Sideloading** | APK file | IPA (via MDM or Mac) |
| **Beta testing** | Internal testing link | TestFlight |
| **Production** | Google Play Console (AAB) | App Store Connect |
| **Enterprise** | MDM solution | MDM solution |

---

## Troubleshooting

### Android Build Issues

| Symptom | Likely Cause | Fix |
|---------|-------------|-----|
| `Android SDK not found` | `ANDROID_HOME` not set | Set env var to SDK path |
| `NDK not found` | `ANDROID_NDK_HOME` not set | Set env var to NDK path |
| `Could not find tools.jar` | Wrong JDK version | Install JDK 21 — the workflow pins `temurin`, `java-version: '21'` at `.github/workflows/android.yml:122-126` |
| `Rust cross-compile error` | Missing Rust target | `rustup target add aarch64-linux-android` |
| `Unsupported class file major version` | JDK version mismatch | Use JDK 21 — 17 is the retired pin; a JBR's JDK 25 is what breaks Gradle |
| `FAILURE: Build failed with an exception` | Check Gradle console | Run with `--stacktrace` flag |
| `cargo tauri android init fails` | Already initialized | Delete `gen/android/` and re-init |
| APK size > 100 MB | Debug symbols included | Build `--release` to strip |
| App crashes on launch | WAL SQLite issue | Check `adb logcat` for native crashes |
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | App already installed | Uninstall first: `adb uninstall mu.kasir.mobile` (the `applicationId`; it was `com.ozpos.tablet` before the rebrand, renamed to `mu.kasir.mobile`) |

### iOS Build Issues

| Symptom | Likely Cause | Fix |
|---------|-------------|-----|
| `Code signing required` | No team selected | Open Xcode → Signing & Capabilities → Select team |
| `No provisioning profile` | Bundle ID mismatch | Ensure bundle ID matches profile |
| `IPA export failed` | Certificate not in keychain | Re-import distribution certificate |
| `Xcode version too old` | Xcode 15 or earlier | Update to Xcode 16+ |
| `Rust cross-compile error` | Missing iOS target | `rustup target add aarch64-apple-ios` |
| `Failed to codesign` | Keychain lock | Unlock keychain: `security unlock-keychain` |
| `App Store Connect: Missing icon` | Icon size wrong | Ensure 1024×1024 icon in assets |

### General Issues

| Symptom | Likely Cause | Fix |
|---------|-------------|-----|
| `cargo tauri build fails` | Tauri CLI version mismatch | `cargo install tauri-cli --version "^2" --locked` |
| UI doesn't update after code change | Vite build cache stale | Delete `ui/dist-mobile/` and rebuild |
| Orientation lock doesn't work | Browser blocks API | Only works in installed PWA / Tauri webview |
| Touch events not working | Passive listener issue | Use `{ passive: true }` for scroll listeners, `{ passive: false }` for swipe |
| Keyboard hides input field | No `useKeyboardAvoidance` | Ensure the hook is applied to the container |
| Tablet shows desktop layout | Wrong `vite.config.ts` | Use `vite.mobile.config.ts` for tablet builds |

---

## Resources

- [Tauri Mobile Guide](https://v2.tauri.app/start/mobile/)
- [Tauri Android Build](https://v2.tauri.app/start/mobile/android/)
- [Tauri iOS Build](https://v2.tauri.app/start/mobile/ios/)
- [Android Developer Docs](https://developer.android.com/docs)
- [iOS Developer Docs](https://developer.apple.com/documentation/)
- [`apps/mobile-tauri/AGENTS.md`](../../../apps/mobile-tauri/AGENTS.md) — Android-specific dev notes
- [ADR #3: Frontend Restructure](../../../docs/decisions/2026-03-01-frontend-restructure.md)

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim as PLAIN TEXT, delimiters stripped so they cannot nest:

Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major finding) · Supersedes the 2026-07-22 marker below, kept verbatim. Repaired: the §CI/CD Pipelines section described TWO live workflows, Android and iOS, each with triggers, numbered steps and a secrets table. There is ONE: `.github/workflows/ios.yml` was renamed to `.github/workflows/attic/ios.yml.bak` by `23c963303` (2026-09-02) and GitHub never executes a `.bak`; the four live workflows are dev-ci, release, android and website. The iOS section is now marked RETIRED with its secret manifest kept as revival documentation (matching apps/mobile-tauri/AGENTS.md and docs/guides/platform/ios-build-guide.md). The Android half was re-read from the live workflow and corrected in three places: **JDK 21** (not 17 — the workflow's own comment records 17 as the retired pin), an explicit **NDK 30.0.14904198** install, and **no `cargo tauri android init` step** (the scaffold is committed). Its trigger list was also wrong: `v*` tags and `workflow_dispatch` only, deliberately **no PR trigger**. · Repaired against branch 0.0.41.

Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings, 1 low-severity observe) · all concrete paths verified: ui/vite.mobile.config.ts, ui/src/main.mobile.tsx, ui/src/app/tablet/, ui/src/hooks/{useOrientation,useSwipe,useKeyboardAvoidance}.ts, ui/index.mobile.html, .github/workflows/{android,ios}.yml, apps/mobile-tauri/Cargo.toml crate-type [staticlib,cdylib,rlib], apps/mobile-tauri/AGENTS.md (linked) · observe: line 429 references ui/dist-mobile/ as a stale build dir to delete — that is a gitignored vite build artifact, not in tree (expected; it is an instruction, not a claim the dir exists) · iOS/Android build commands + signing env vars match the mobile-tauri setup · WCAG 2.2 44x44 touch targets consistent with docs/a11y.md
-->

> last audited 20-12-26 by docs-auditor
