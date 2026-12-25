<!-- Audited — full stamp history: docs/records/audits/guides-platform-android-keystore-guide-audit-stamps.md -->

# Android Keystore Management
<!-- Superseded audit marker (2026-09-09 · DSH, body kept verbatim) · retained · status: ACCURATE AFTER REPAIR (2 major, 2 minor) · First machine-readable stamp this guide ever carried; its footer dates to 08-08-26, before `23c963303` (09-02) renamed `android.yml` to `.bak`, so every CI step in §4/§5 quietly became a dead entrypoint. · §3 note and secrets table: "The workflows write keystore.properties" was true of `android.yml.bak:119-132` only — no live workflow reads `ANDROID_KEYSTORE_BASE64`/`KEYSTORE_PASSWORD`/`KEY_ALIAS` (grep count 0 in both of dev-ci.yml and release.yml); now says so and marks the secrets conditional. · §4: the "Android Build → Run workflow" walkthrough has no button to click — replaced with a retirement banner + the local signed-build path, mirroring `apps/mobile-tauri/AGENTS.md:92-98`; "~20 minutes" timing removed with it (nothing live left to time). · §4 verify-locally: `oz-pos-tablet-aarch64.apk` is an upload-artifact *label* (`android.yml.bak:160`), never a filename — now points at the gradle output glob. · §5 step 5: same dead entrypoint, now a local build. · §1 command: `-keypass` placeholder now says same-as-storepass up front, because `build.gradle.kts:44,46` feeds ONE `password` key to both `keyPassword` and `storePassword` (the §3 table already warned; the command invited entering two different ones). · Unverifiable and left alone: prereq tooling on operator machines (JDK/OpenSSL/GitHub admin), the keytool/base64 command semantics themselves (verified syntactically against the only decoder in-repo, `android.yml.bak:126`). · Dirty-tree check: none of this guide's anchors intersect the in-flight `ui/` edits; all facts read identically at HEAD and on disk. -->

> **Purpose:** Generate a release keystore, configure GitHub Actions secrets,
> and verify APK signing works end-to-end.

## Prerequisites

- Java JDK 21+ (`keytool` must be on `PATH`) — CI's `Setup JDK 21` step pins temurin 21 (`.github/workflows/android.yml:152-156`)
- OpenSSL (for base64 encoding)
- GitHub Admin access to the repository (to set secrets)

## 1. Generate a Release Keystore

Run the following command **on a trusted local machine** (never commit the
keystore to git):

```bash
keytool -genkey -v \
  -keystore kasirmu-release.keystore \
  -alias kasirmu-key \
  -keyalg RSA \
  -keysize 2048 \
  -validity 1825 \
  -storepass <your-keystore-password> \
  -keypass <same-as-storepass> \
  -dname "CN=kasir.mu, OU=Engineering, O=OZ Systems, L=Jakarta, ST=DKI Jakarta, C=ID"
```

This creates a keystore valid for 5 years (1825 days). The store and key
passwords **must be identical**: `gen/android/app/build.gradle.kts` feeds one
`password` key from `keystore.properties` to both `keyPassword` and
`storePassword` (`:44,46`), so a keystore generated with two different
passwords will fail signing at build time.

### Parameters

| Parameter | Description | Example |
|-----------|-------------|---------|
| `-alias` | Key alias used in gradle/CI | `kasirmu-key` |
| `-validity` | Validity in days | `1825` (5 years) |
| `-storepass` | Keystore master password | Keep secret |
| `-keypass` | Private key password | Keep secret |

## 2. Export Keystore for CI

Base64-encode the keystore so it can be stored as a GitHub secret:

```bash
# Encode
base64 -w0 kasirmu-release.keystore > kasirmu-release.keystore.b64

# Verify it decodes correctly
base64 -d kasirmu-release.keystore.b64 > /tmp/verify.keystore
keytool -list -keystore /tmp/verify.keystore -storepass <password>
```

## 3. Configure GitHub Actions Secrets

Add these secrets to the repository (Settings → Secrets and variables → Actions):

| Secret Name | Value | Required |
|-------------|-------|----------|
| `ANDROID_KEYSTORE_BASE64` | Contents of your keystore's `.b64` (e.g. `kasirmu-release.keystore.b64`) | **For a signed APK** — the live `android.yml` reads it (`:179`), but the decode step is guarded (`:177`), so On a `v*` tag the G7.2 pilot signing gate fails before building unless `ANDROID_KEYSTORE_BASE64`, `KEYSTORE_PASSWORD` and `KEY_ALIAS` are all set, and the built APK must pass `apksigner verify` without a debug certificate. Only a `workflow_dispatch` compile check (or a local build without `keystore.properties`) may produce an unsigned APK, and it must not be distributed. |
| `KEYSTORE_PASSWORD` | The `-storepass` value (also used as key password — the Tauri v2 `keystore.properties` route has a single `password` field for both; generate the keystore with matching `-storepass`/`-keypass`) | **For a signed APK** — read at `:180` |
| `KEY_ALIAS` | The `-alias` value (e.g. `kasirmu-key`) | **For a signed APK** — read at `:181` |

> ⚠️ **HISTORICAL — this paragraph's opening claim was true when written and no
> longer is; the table above and the correction below are the current state.** The retired `android.yml`
> workflow wrote `keystore.properties` (password / keyAlias / storeFile) into
> `apps/mobile-tauri/gen/android/` (`android.yml.bak:119-132`); `23c963303`
> (2026-09-02) renamed it to `.bak` and nothing replaced it. Locally, you write
> that file yourself. The tracked `build.gradle.kts` `signingConfigs` block still
> reads it. The Tauri CLI has no keystore flags, so this file is the only
> signing route.
>
> ✅ **CORRECTION (2026-09-29, re-audited):** the workflow was RESTORED.
> `a9dca0610` (ci(android): restore the Android build workflow, corrected
> and documented) brought back a live `.github/workflows/android.yml`, and
> it DOES read these secrets — `ANDROID_KEYSTORE_BASE64`, `KEYSTORE_PASSWORD`
> and `KEY_ALIAS` are consumed at `:179-181`, where it writes the generated
> `keystore.properties` (`:185-187`). Re-derived 2026-12-16: the SDK setup fix grew the file, so the
> 2026-09-29 coordinates (`:31-34` / `:133-138`) had drifted into comment lines. NOTE that
> `KEY_PASSWORD` is NOT consumed — it appears once, in the header's optional-secrets list
> (`:33`), and the workflow writes the same `KEYSTORE_PASSWORD` value to both
> `password` and (implicitly, via `build.gradle.kts`) the key password." The warning
> above is retained because the surrounding mechanism it describes is still
> true, but the conclusion that no live workflow reads them is no longer
> correct.

## 4. Verify Signing

> ℹ️ **Three secrets, not four (measured 2026-10-11).** `android.yml` header also names
> `KEY_PASSWORD` (`:33`, now marked as not read), but the
> workflow does not read it as a secret — the table above is the complete set it consumes.
> Do not create a `KEY_PASSWORD` secret expecting it to take effect.

> ✅ **CI path restored (2026-09-29 correction).** This section said there
> was no CI path, because the Android workflow had been retired to
> `.github/workflows/android.yml.bak` by `23c963303` (2026-09-02) and GitHub
> never executes `.bak` files. That is no longer true: `a9dca0610` restored a
> live `.github/workflows/android.yml`, so the original instruction — GitHub →
> Actions → Android Build — is live again. The local steps below remain correct
> and worth keeping for a release engineer who wants to verify a keystore
> before pushing it, but they are no longer the ONLY path.

### Build a signed release APK locally

1. Write `apps/mobile-tauri/gen/android/keystore.properties` with the three
   keys (`storeFile` pointing at your keystore, `password`, `keyAlias`).
2. `cargo tauri android build --apk --target aarch64` from `apps/mobile-tauri/`.
3. The signed artifact lands under
   `apps/mobile-tauri/gen/android/app/build/outputs/apk/universal/release/`
   as `kasirmu-v<v>-universal-release.apk` (Gradle rename hook; no `aarch64`
   flavor directory exists, and the CI upload-artifact label is not a filename).

### Verify the signature

```bash
# Install Android SDK tools
# Then verify the APK signature (replace with the actual gradle output path)
apksigner verify --print-certs <path-to>.apk

# Or use jarsigner
jarsigner -verify -verbose -certs <path-to>.apk
```

Expected output should show the certificate CN matching your keystore DN.

## 5. Keystore Rotation

When the keystore expires (or is compromised):

1. Generate a new keystore (step 1 above)
2. Update `ANDROID_KEYSTORE_BASE64` secret
3. Update `KEYSTORE_PASSWORD` secret
4. Update `KEY_ALIAS` if the alias changed
5. Verify with a local signed build (`keystore.properties` +
   `cargo tauri android build`) before changing a secret in GitHub

## Security Notes

- **Never** commit `.keystore`, `.jks`, or `.p12` files to git
- ✅ The project `.gitignore` excludes `*.keystore`, `*.jks`, and `*.p12` (added 2026-08-08 alongside the existing `*.key`/`*.pem`) — verify with `git check-ignore kasirmu-release.keystore`
- Rotate the keystore at least 30 days before expiry
- Store the keystore password and key password in a password manager
- The base64-encoded secret in GitHub is encrypted at rest and masked in logs

---

> last audited 08-12-26 by docs-auditor
