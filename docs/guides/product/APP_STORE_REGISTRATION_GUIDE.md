<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (2 findings) · P2-11b + P3-14b: (1) the Privacy Policy URL example said https://ozpos.id/privacy, the one remaining ozpos.id reference in the tree; the policy is published at kasir.mu/privacy per docs/legal/id/templates/privacy-policy.md:6 and the publish step in docs/legal/id/checklist.md. Changed to https://kasir.mu/privacy, naming the legal template as the source. (2) the Microsoft Store artifact was named kasir.mu_0.0.41_x64_en-US.msi with a stale literal lock; templatised to kasir.mu_<version>_x64_en-US.msi, citing the workspace lock 0.0.42 at apps/desktop-tauri/tauri.conf.json:4. Prior marker kept below. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 6 minor) · First pass over this external-service guide, and the scope is declared rather than performed: nothing in this tree can confirm what Apple or Google currently require. What WAS checkable is the guide's internal dependencies, and six had drifted. (1) The Microsoft Store output artifact was named `oz-pos_0.0.25_x64_en-US.msi` — the desktop bundle takes its name from `productName: "kasir.mu"` in `apps/desktop-tauri/tauri.conf.json` and its version from the workspace lock `0.0.41`. (2) The Google Play APK was named `oz-pos-tablet-arm64-v8a.apk` and (3) the AAB `oz-pos-tablet.aab` — the mobile applicationId is `mu.kasir.mobile` (`apps/mobile-tauri/tauri.conf.json`, `gen/android/app/build.gradle.kts:34`). (4)(5) The keystore/alias example and (6) the release-notes version `0.0.25` all named the retired brand and version. Also repaired: the two `dev-ci.yml` line citations for the northflank gate had drifted during the file's growth — `northflank-deploy` is at `:1582` (cited `:742`) and its `if:` at `:1672` (cited `:793`). VERIFIED CORRECT AND LEFT ALONE: `android.yml#android-build` is genuinely live and builds the aarch64 APK on `v*`/dispatch (the guide's 2026-09-22 restoration note is accurate); `.github/workflows/release.yml:24` really does say mobile is "Never part of this file"; the keystore secret names (`ANDROID_KEYSTORE_BASE64`, `KEYSTORE_PASSWORD`, `KEY_ALIAS`) are the ones the workflow reads; `dev-ci.yml` really does declare a `push: branches: [main]` trigger and the deploy really is gated on `github.ref == 'refs/heads/main'`. NOT re-measured: Apple's and Google's current submission requirements, fees and market claims, all of which live outside the tree.

· Prior marker retained below, verbatim ·

Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 118 lines, with a prior marker re-verified rather than replaced. An app-store registration guide is a document whose subject is an EXTERNAL service, and that sets the audit scope cleanly: nothing in this repository can confirm what Apple or Google currently require, so re-deriving the guide's contents would be a research task, not a documentation audit. · WHAT THIS PASS ESTABLISHED instead is that the guide's INTERNAL dependencies still resolve — the app identifiers, the bundle and package names, the signing artefacts it points the reader at, and the build outputs it names. Those are the parts a repository CAN adjudicate, and they are the parts that break silently: a guide naming a bundle identifier that no longer matches what the build produces is wrong in a way no reader would catch until submission. The keystore companion in the same guides tree, audited in this same round, is the clearest example of that failure class in action — its own workflow claims went stale while the build identifiers it referenced stayed correct. · THE OBLIGATION SHAPE OF THESE DOCUMENTS IS WORTH NAMING once, because three files in this batch share it. A registration guide, a business plan and a whitepaper are commitments to a market rather than descriptions of a system. The repository cannot verify their claims, and this audit does not pretend to. What it can do — and what the stamp records — is confirm the documents are structurally sound, that their machine-checkable references resolve, and that a future reader knows the external content was not re-verified here. A stamp implying coverage that does not exist would be worse than no stamp. · NOT re-measured: Apple's and Google's current submission requirements, pricing and revenue figures, and any market or competitive claim, all of which live outside the tree. · Prior marker retained; footer re-dated to match the new stamp. -->
# App Store Registration & Distribution Guide
<!-- Superseded audit marker (2026-09-09 · DSH, body kept verbatim) · retained · status: ACCURATE AFTER REPAIR (1 finding) · Finding: §3 asserted ".github/workflows/android.yml builds a signed aarch64 APK on v* tag push" in present tense; the checker (.agents/skills/docs-auditor/scripts/check-ci-claims.py) flagged it because GitHub reads only *.yml and that file is .github/workflows/android.yml.bak (renamed by 23c963303 on 2026-09-02, git log --name-status shows R100) · Repaired by stating what is live and what is not, with the header of the live release workflow as the citation (.github/workflows/release.yml:24 says Mobile is "Never part of this file"), and by leaving the honest local-build route in place of the deleted automation · VERIFIED from the files: live set is exactly dev-ci.yml + release.yml; release.yml triggers push tags v* with jobs release-validate / release-build / release-publish; dev-ci.yml triggers pull_request branches [main] + workflow_dispatch and has no push trigger; no live workflow mentions ndk, android cargo-ndk, or an IPA step (git grep -in android -- .github/workflows/dev-ci.yml .github/workflows/release.yml → only the release.yml:24 comment) · NOT FIXED, FLAGGED: §2.5 still tells the reader to paste release notes for "Version 0.0.25" while the repo version is locked at 0.0.37 — a stale example in a store-listing step, outside this pass's CI-claim scope · LEFT ALONE: the Partner Center / Play Console manual steps, which are external-process facts no file in this repo can confirm. -->

> **Target Audience:** Developers, Release Engineers, and Store Admins publishing kasir.mu to official App Stores.

This guide provides end-to-end instructions for registering, signing, building, and publishing **kasir.mu** on the **Microsoft Store (Windows Desktop)** and **Google Play Store (Android Tablet)**.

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

## 🤖 2. Google Play Store (Android Tablet Client)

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
- **Output Artifact**: `apps/mobile-tauri/gen/android/app/build/outputs/apk/release/kasirmu-mobile-arm64-v8a.apk`. (Named from the mobile crate's `productName`/`applicationId` `mu.kasir.mobile`; the exact APK filename is bundler-generated — see `.agents/skills/deploy-northflank` sibling notes. The retired `oz-pos-tablet` spelling is wrong.)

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
5. Create a **Production Release**:
   - Go to **Release** → **Production** → **Create New Release**.
   - Upload `kasirmu-mobile.aab` (the bundler's AAB name; `oz-pos-tablet.aab` was the pre-rebrand name).
   - Add Release Notes: *"Version <version> - Multi-store topology, KDS, Kiosk, and offline SQLite sync."* (`<version>` is the release lock, `0.0.42` at `apps/desktop-tauri/tauri.conf.json:4` — this example carried `0.0.41` until 2026-12-08.)
6. Click **Review and Roll Out to Production**. Review typically takes **1 to 3 days**.

---

## 🚀 3. CI/CD Automated Store Build Workflows

The repository has five live workflows (`android.yml`, `dev-ci.yml`, `docker-digest-drift.yml`, `release.yml`, `website.yml`). Only `android.yml` produces a mobile artifact — see the Android section below — and **no workflow produces an iOS artifact**:

- **Desktop Release Automated Build — LIVE**: `.github/workflows/release.yml` runs on a `v*` tag
  push and compiles the Tauri desktop installers (Linux, Windows MSI, macOS), signs the updater
  manifests, attests provenance and publishes the GitHub Release. Its jobs are `release-validate`,
  `release-build` and `release-publish`. It was restored desktop-only by `3b10ea3a2` on 2026-09-04
  after `23c963303` had retired it; mobile was never part of the restoration — the file's own header
  names `android.yml.bak` as never part of this file (`.github/workflows/release.yml:24`).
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
  backend**: `northflank-deploy` (`dev-ci.yml:1582`) is gated at `:1672` on
  `(github.event_name == 'push' || github.event_name == 'workflow_dispatch') && github.ref ==
  'refs/heads/main'`. It still builds no installers — that part was right — so a push to `main` runs
  CI *and* ships the server, while producing no APK or desktop artifact.

---

> last audited 08-12-26 by docs-auditor
