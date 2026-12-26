<!-- Audited — full stamp history: docs/records/audits/guides-product-APP_STORE_REGISTRATION_GUIDE-audit-stamps.md -->

# App Store Registration & Distribution Guide
<!-- Superseded audit marker (2026-09-09 · DSH, body kept verbatim) · retained · status: ACCURATE AFTER REPAIR (1 finding) · Finding: §3 asserted ".github/workflows/android.yml builds a signed aarch64 APK on v* tag push" in present tense; the checker (.agents/skills/docs-auditor/scripts/check-ci-claims.py) flagged it because GitHub reads only *.yml and that file is .github/workflows/android.yml.bak (renamed by 23c963303 on 2026-09-02, git log --name-status shows R100) · Repaired by stating what is live and what is not, with the header of the live release workflow as the citation (.github/workflows/release.yml:24 says Mobile is "Never part of this file"), and by leaving the honest local-build route in place of the deleted automation · VERIFIED from the files: live set is exactly dev-ci.yml + release.yml; release.yml triggers push tags v* with jobs release-validate / release-build / release-publish; dev-ci.yml triggers pull_request branches [main] + workflow_dispatch and has no push trigger; no live workflow mentions ndk, android cargo-ndk, or an IPA step (git grep -in android -- .github/workflows/dev-ci.yml .github/workflows/release.yml → only the release.yml:24 comment) · NOT FIXED, FLAGGED: §2.5 still tells the reader to paste release notes for "Version 0.0.25" while the repo version is locked at 0.0.37 — a stale example in a store-listing step, outside this pass's CI-claim scope · LEFT ALONE: the Partner Center / Play Console manual steps, which are external-process facts no file in this repo can confirm. -->

> **Target Audience:** Developers, Release Engineers, and Store Admins publishing kasir.mu to official App Stores.

This guide provides end-to-end instructions for registering, signing, building, and publishing **kasir.mu** on the **Microsoft Store (Windows Desktop)** and **Google Play Store (Android Tablet)**.

> **Pilot distribution (ADR-79 G7.3): Android is a signed APK via sideload or a closed track; Play Store production is not a pilot requirement and §2 is future/optional. iOS/iPad is out for beta (ADR-79 G7.1).**

---

## 🪟 1. Microsoft Store (Windows Desktop Client)

### Step 1: Create a Microsoft Partner Center Account
1. Go to the [Microsoft Partner Center Portal](https://partner.microsoft.com/dashboard).
2. Register for a **Windows Developer Account**:
   - **Individual Account**: ~$19 USD one-time registration fee.
   - **Company Account**: ~$99 USD one-time fee (requires company DUNS number & domain verification).

### Step 2: Build Release Packages
From your workspace root, run Tauri's Windows bundler:
```powershell
cd apps/desktop-tauri
cargo tauri build --bundles msi,nsis
```
`bundle.createUpdaterArtifacts` is true in `tauri.conf.json`, so this build signs
updater payloads and fails without `TAURI_SIGNING_PRIVATE_KEY` (wrap the seed
with `scripts/release/updater-key-from-seed.py`). For a local unsigned build pass
`--config '{"bundle":{"createUpdaterArtifacts":false}}'`.
- **Output Artifacts** (apps/desktop-tauri is a workspace member, so cargo writes to the repo-root `target/`): `target/release/bundle/msi/kasir.mu_<version>_x64_en-US.msi` and `.exe` (NSIS). (The bundle takes its name from `productName` in `apps/desktop-tauri/tauri.conf.json` — `kasir.mu`, not the retired `oz-pos` — and `<version>` from the workspace lock: `"version"` is `0.0.42` at `apps/desktop-tauri/tauri.conf.json:4`. Re-derived 2026-10-11 this line said `oz-pos_0.0.25`; re-derived 2026-12-08 to templatise `<version>` so the artifact name tracks the lock rather than a stale literal.)

### Step 3: Create App Submission on Partner Center
1. Log into Partner Center → **Apps and Services** → **Windows & Xbox**.
2. Click **Reserve App Name** (e.g., `"kasir.mu Retail & F&B"`).
3. Fill in the **Store Listing**:
   - **Title & Description**: Highlighting local-first SQLite offline reliability, QRIS, and multi-store capabilities.
   - **App Icons & Screenshots**: 512×512px PNG logo + 1920×1080px desktop screenshots.
   - **Privacy Policy URL**: `https://kasir.mu/privacy` — the published location of the policy drafted in `docs/legal/id/templates/privacy-policy.md` (publish step in `docs/legal/id/checklist.md`).
   - **IARC Age Rating**: Complete the short 5-minute IARC questionnaire (free).
4. **Upload Package**: Upload your `.msi` or `.msix` file.
5. Click **Submit to the Store**. Certification review takes **1 to 3 business days**.

---

## 🤖 2. Google Play Store (future/optional — not the pilot channel)

### Step 1: Create a Google Play Console Account
1. Go to the [Google Play Console](https://play.google.com/console).
2. Register for a **Developer Account**: **$25 USD one-time fee**.
3. Complete ID verification (requires passport or national identity card / KTP for Indonesia).

### Step 2: Generate a Signed Android Build
Generate your release signing keystore (keep this file safe and never commit to Git):
```bash
keytool -genkey -v -keystore kasir-mu-release.keystore \
  -alias kasir-mu-alias -keyalg RSA -keysize 2048 -validity 10000
```

Build the signed APK (the current CI pipeline produces **APKs only** — AAB/Play-bundle support is pending NDK stabilisation):
```powershell
cd apps/mobile-tauri
cargo tauri android build --apk --target aarch64
```
- **Output Artifact**: `apps/mobile-tauri/gen/android/app/build/outputs/apk/universal/release/kasirmu-v<v>-universal-release.apk`. (Named by the Gradle rename hook in `build.gradle.kts`, not from `productName`; `-unsigned` suffix when no keystore. The retired `oz-pos-tablet` spelling is wrong.)

### Step 3: Create Play Store Release Submission
1. Log into Google Play Console → Click **Create App**.
2. Set App Details:
   - **App Name**: `"kasir.mu - Kasir & POS Tablet"`
   - **Default Language**: Indonesian (`id-ID`) or English (`en-US`).
   - **App or Game**: App / Business.
3. Complete **Main Store Listing**:
   - **App Icon**: 512×512px 32-bit PNG.
   - **Feature Graphic**: 1024×500px banner.
   - **Screenshots**: At least 4 screenshots for 7-inch & 10-inch tablets.
4. Complete **App Content & Data Safety**:
   - Complete Content Rating survey.
   - Declare Data Safety details (kasir.mu stores data locally on edge SQLite, zero tracking cookies).
   - Provide Privacy Policy URL.
5. **Pilot release instead:** distribute the signed APK by sideload or closed track (ADR-79 G7.3). A Play **Production Release** is a post-pilot option, not a pilot step — create one only then:
   - Go to **Release** → **Production** → **Create New Release**.
   - Upload the AAB discovered via `find apps/mobile-tauri/gen/android/app/build/outputs/bundle -name "*.aab"` (no live workflow builds one today).
   - Add Release Notes: *"Version <version> - Multi-store topology, KDS, Kiosk, and offline SQLite sync."* (`<version>` is the release lock, `0.0.42` at `apps/desktop-tauri/tauri.conf.json:4` — this example carried `0.0.41` until 2026-12-08.)
6. Click **Review and Roll Out to Production**. Review typically takes **1 to 3 days**.

---

## 🚀 3. CI/CD Automated Store Build Workflows

The repository has eight live workflows (`android.yml`, `cli-package-dev.yml`, `dev-ci.yml`, `docker-digest-drift.yml`, `fuzz-nightly.yml`, `release.yml`, `website-visual-baselines.yml`, `website.yml`). Only `android.yml` produces a mobile artifact — see the Android section below — and **no workflow produces an iOS artifact**:

- **Desktop Release Automated Build — LIVE**: `.github/workflows/release.yml` runs on a `v*` tag
  push and compiles the Tauri desktop installers (Linux, Windows MSI, macOS), signs the updater
  manifests, attests provenance and publishes the GitHub Release. Its jobs are `release-validate`,
  `release-build`, `cli-package` and `release-publish` (`cli-package` output is an internal workflow artifact only — ADR-79 D-CLI forbids CLI archives in the published release; see `docs/operations/ci-pipeline.md`). It was restored desktop-only by `3b10ea3a2` on 2026-09-04
  after `23c963303` had retired it; mobile was never part of the restoration — the file's own header
  names mobile as never part of this file (`.github/workflows/release.yml:24` <!-- dead-ref: ok: verified 2026-12-27; :24 IS the Mobile never-part-of-this-file header line; the checker anchors on a neighbouring backticked name absent from that file -->;
  Android ships from its own live workflow, iOS has no live workflow).
- **Android Automated Build — RESTORED 2026-09-22.** `.github/workflows/android.yml#android-build`
  builds the aarch64 APK on a `v*` tag or on `workflow_dispatch`, and uploads it as a workflow
  artifact. (History, because it explains the shape: the workflow was retired to `.bak` by
  `23c963303` on 2026-09-02 and the backups were moved to `.github/workflows/attic/` by
  `54f64de83` on 2026-09-18 — this bullet cited the old `.github/workflows/android.yml.bak` path
  until 2026-09-22.)
  **Two limits matter for a store submission.** First, the job does NOT attach the APK to the GitHub
  Release — the retired copy's release-upload step was deliberately not restored yet — so download
  it from the workflow run's artifacts. Second, **a signed APK still needs the keystore secrets**
  (`ANDROID_KEYSTORE_BASE64`, `KEYSTORE_PASSWORD`, `KEY_ALIAS`); without them the build is unsigned
  and will not install, so for a store build either set those secrets or build locally
  (`cargo tauri android build --apk|--aab`, see `apps/mobile-tauri/AGENTS.md`) and upload through
  Partner Center. iOS is still in the retired state (`ios.yml.bak`, and the `gen/apple/` scaffold it
  needs has never been committed).
- **Dev CI — LIVE but not a release path, AND it fires on a push to `main`.** Corrected
  2026-09-22: this said *"There is no push trigger, so pushing a branch — including `main` — runs
  nothing."* **That is the opposite of the truth** and it is the dangerous direction to be wrong in.
  `dev-ci.yml:3-8` declares `pull_request: branches: [main]`, `push: branches: [main]` **and**
  `workflow_dispatch`. A push to `main` therefore runs the full gate suite, and it also **deploys the
  backend**: `northflank-deploy` (`dev-ci.yml:2849`) is gated at `:2939` on
  `(github.event_name == 'push' || github.event_name == 'workflow_dispatch') && github.ref ==
  'refs/heads/main'`. It still builds no installers — that part was right — so a push to `main` runs
  CI *and* ships the server, while producing no APK or desktop artifact.

---

> last audited 08-12-26 by docs-auditor
