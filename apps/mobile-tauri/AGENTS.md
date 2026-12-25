<!- - Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (2 minor) · Re-audit of the 2026-10-11 (REV 8) pass; every REV in the merged stamp below is retained verbatim. · MINOR 1 (stale line citations, a section this file has had to correct three times now): the CI notes cited the northflank-deploy job at dev-ci.yml:1582 and its if at :1672. Re-measured 2026-10-19 the job is at dev-ci.yml:1647 and the if at :1737 (condition unchanged in substance: event push or workflow_dispatch, ref refs/heads/main). The dev-ci.yml:3-8 trigger block and the dev-ci.yml:39-42 deploy comment still land exactly. · MINOR 2 (two counts in the Initialise section, both stale): the committed scaffold is now 50 tracked files under gen/android (44 when the line was written; git ls-files apps/mobile-tauri/gen/android), and the root .gitignore scaffold policy now sits at lines 182-191 (166-175 at write time — those lines are scratch-file rules today). · VERIFIED UNCHANGED at HEAD: Gradle wrapper 8.14.3; gen/android/app/build.gradle.kts signingConfigs reads rootProject.file(keystore.properties); gen/android/settings.gradle (no .kts); MainActivity.kt under gen/android/app/src/main/java/mu/kasir/mobile/; gen/ holds android/ and schemas/ only (still no apple/); the cargo tauri android init/dev/build --apk/--debug --apk/--aab command set; tauri.conf.json identifier mu.kasir.mobile, frontendDist ../../ui/dist-mobile, beforeBuildCommand npm run build:mobile --prefix ../ui, minSdkVersion 26; crate-type staticlib/cdylib/rlib; capabilities/mobile.json; scripts/android/android-preflight.sh (CARGO_BUILD_JOBS probe) and scripts/android/android-soak.sh (--max-rss-mb, baseline-by-default); attic/android.yml.bak:119-129 decode block is line-exact; release.yml:24 still says mobile was never part of that file. · NOT re-measured: every build-cost and RSS figure (dated measurements of a running pipeline), the JBR/JDK-25 failure, and the device-verified claims. -->

<!-- Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings, paths/claims verified) · capabilities/mobile.json exists; Cargo.toml crate-type ["staticlib","cdylib","rlib"] matches; src/commands/ exists; tauri.conf.json has android/minSdkVersion 26; CI-on-main note matches root AGENTS.md policy · the hardcoded ANDROID_NDK_HOME path (27.0.12077973) is a local env hint, not a code-claim error · REV 2 (09-09-26, DSH docs-auditor, CI-claim pass) — status: ACCURATE AFTER REPAIR (1 finding) + 2 adjacent CI claims in the same file corrected; the older text above is kept verbatim, including the "CI-on-main note matches root AGENTS.md policy" clause, which the rev-2 note below now contradicts (root AGENTS.md has since been rewritten: dev-ci.yml has NO push trigger). Finding: the Signing section asserted "CI (android.yml / nightly.yml) decodes the base64 keystore secret into gen/android/ and writes this file" — both workflows were renamed to .bak by 23c963303 on 2026-09-02 and GitHub never executes a .bak file, so nothing does this; replaced with the retired file plus the line range where the logic still reads (.github/workflows/android.yml.bak:119-132) and the plain statement that release.yml is desktop-only (.github/workflows/release.yml:24). Also fixed: the CI notes section claimed a CI job "should" build the APK for PRs to main without saying no such job exists, and "The CI-only trigger on main push/pull_request ... feature-branch pushes skip CI" — wrong in both halves (pull_request to main + workflow_dispatch only; a main push runs nothing). Re-verified true: gen/android/app/build.gradle.kts exists and is tracked, capabilities/mobile.json exists, tauri.conf.json still carries android/minSdkVersion 26, crate-type is unchanged. Left alone: the keystore-properties format and the build/flag tables (Tauri CLI behaviour, not a repo claim I can measure here). · REV 3 (2026-09-16, DSH agents-3 lane): the rev-2 note and the Signing section both assert that root AGENTS.md was rewritten to say dev-ci.yml has NO push trigger. That is inverted: `dev-ci.yml:3-8` declares `pull_request: branches: [main]`, `push: branches: [main]` and `workflow_dispatch:`, and root AGENTS.md names this very denial as one of two false CI claims it corrected. Both prose sites are fixed; the stamp keeps rev 2 verbatim because this file preserves superseded readings. No Android, signing or build claim moved. The per-directory mirror is NOT policed: `scripts/verify/verify-agents-mirrors.py` compares root AGENTS.md with `.agents/AGENTS.md` only ("all 2 mirrors agree"), so a green from it says nothing about this file, which is how the false note survived a correction pass. · REV 4 (2026-09-19, Android build-repair lane): three measured defects in the Prerequisites block are corrected. (a) `JAVA_HOME` pointed at Android Studio's JBR; the installed JBR is JDK **25.0.3**, which Gradle 8.14.3 cannot run on, so every `cargo tauri android dev` died at configuration with `A problem occurred configuring project ':buildSrc'. > 25.0.3` / `Caused by: java.lang.IllegalArgumentException: 25.0.3` at `JavaVersion.parse`. That was the frozen root cause of the reported failure; it is repaired by pinning JDK 21 in `HKCU\Environment` plus `org.gradle.java.home` in the non-committed `%USERPROFILE%\.gradle\gradle.properties` (verified: `gradlew help` is `BUILD SUCCESSFUL` with `JAVA_HOME` deliberately left on JBR 25). (b) `ANDROID_NDK_HOME` named `ndk\27.0.12077973`; the only NDK installed is `30.0.14904198`; the same stale `27.x` figure sat in the Prerequisites table and is corrected too. (c) the scaffold tree claimed `gen/android/` is generated and "do not commit"; `git ls-files` shows 44 tracked files and root `.gitignore:166-175` documents the committed-scaffold policy, and the real file is `settings.gradle`, not `settings.gradle.kts`. Also corrected: the bundled UI path (`../../ui/dist` → `../../ui/dist-mobile`, per `tauri.conf.json` `frontendDist`) and the restored-workflow recipe's tool versions. Left alone: the Signing and CI-trigger sections, which rev 2/3 already settled. · REV 5 (2026-09-19, build-cost lane): the Build section's two commands were both spelled `cargo tauri android build --apk` while one was labelled “Debug” — plain `--apk` is release, so the debug line was wrong and is now `--debug --apk`. Added the measured release-vs-debug cost table (26.9 MB / 1m 56s vs 152.7 MB / 14s), the note that release is unsigned without the gitignored `keystore.properties`, the incremental-packaging padding trap that made a 152.7 MB debug APK weigh 412.6 MB, and the `CARGO_BUILD_JOBS` cap (was 3 on a 32-thread CPU) that was quietly costing roughly 10×. `[profile.dev]` `debug` is now `line-tables-only` (Cargo.toml, commit 166a73133), shrinking the Android debug `.so` from 413.5 to 145.9 MB. All figures measured this pass; the CI and Signing sections were not touched. · REV 6 (2026-09-20, Android production-readiness lane): three defects in the existing scaffold repaired (`a12f64085` — BACK button finishing the activity because `TauriActivity.kt:35` sets `handleBackNavigation=false`; missing `windowSoftInputMode`; dead `activity_main.xml`). All three survived R8 in the release APK (`45117508ff5eb74a2999287f2b7d311d`, 104.7 MB) and the back-button guard was confirmed on-device (screenshot 24). The Vite tablet dev config (`f1a1a2cec`) now binds to `'0.0.0.0'` (string — the boolean `true` triggers `getaddrinfo ENOTFOUND true` in Vite 6) so the device can reach the host's LAN IP that `cargo tauri android dev` auto-detects. A new prerequisite subsection above documents the per-process `TMP`/`TEMP`/`TMPDIR` fix for the WebSocket-RPC race in `tauri-cli-2.11.4/src/mobile/mod.rs:343-403`: Tauri's CLI writes its WS server's bound port to `<temp>/<identifier>-server-addr` and Gradle's `cargo-tauri-bin` wrapper connects back to it — two concurrent `cargo tauri android` invocations on the same host clobber each other and Gradle's `:rustBuildArm64Debug` panics with `code 10061 ConnectionRefused`. Set `TMP=/tmp/tauri-cli-$$` (plus `TEMP`/`TMPDIR`) and Tauri's full pipeline runs end-to-end. Verified on 2026-09-20 against a Redmi Pad SE: `cargo tauri android dev --no-dev-server-wait -c '{"build":{"beforeDevCommand":""}}'` reached `Performing Streamed Install / Success` in ~95s, and the WebView's logcat showed `[vite] connecting...` plus `http://192.168.0.168:1422/...` asset requests (asset fetch is AP-isolated on the test tablet's WiFi — network config, not code). The Signing, Build-cost, and CI sections are unchanged. · REV 7 (2026-09-20, Android shell audit lane): the Build cost table did not name its command or its ABI set, and they are not the same command. Both figures are single-ABI (arm64) — the release column proves it, 26.9 MB matching the 25.8 MB arm64 `.so` plus packaging, where the four-ABI universal release APK is 104,737,268 B (the artifact REV 6 recorded at 104.7 MB) — while the commands the table sits under pass no `--target` and build all four ABIs. The table now says so, and adds the four-ABI debug cost (the four debug `.so` sum to 577,077,264 B; APK ~583 MB per `docs/records/snapshots/2026-09-20-audit-android-shell.md` H5 — the record moved into `snapshots/`; the bare `docs/records/` path in this note no longer resolves). The 26.9 MB / 152.7 MB figures are not re-measured here, only qualified. No Build, Signing or CI claim moved.  · REV 8 (2026-10-11, docs-auditor): re-verified the CI-trigger citations, which is the one section this file has had to correct twice. **CORRECTED:** the paragraph's `dev-ci.yml:662-663` (the "such a push also deploys" comment) and `:695` (the deploy `if:`) were true on 2026-09-16 and the workflow has grown since — `:695` is now an `actions/setup-node` line. The comment is at `:39-42`, the `northflank-deploy` job at `:1582`, and its `if:` at `:1672`; the fix also adds an `awk` re-derive for the gate so the next reader is not sent to a line number. **ALSO CORRECTED:** this stamp's own REV 7 cited the shell-audit record as `docs/records/2026-09-20-audit-android-shell.md`; it lives at `docs/records/snapshots/2026-09-20-audit-android-shell.md` (the body at the Build-cost table cites the full path correctly). **VERIFIED UNCHANGED at HEAD:** the trigger block (`pull_request` to main, `push` to main, `workflow_dispatch` — `sed -n '3,8p'`), `android.yml#android-build` still `v*`/`workflow_dispatch` with no PR trigger, its `cargo tauri android build --apk --target aarch64` step, `gen/android/settings.gradle` (not `.kts`), `gen/android/app/build.gradle.kts` tracked, `capabilities/mobile.json`, `crate-type = ["staticlib", "cdylib", "rlib"]`, `tauri.conf.json` `identifier: mu.kasir.mobile` + `frontendDist: ../../ui/dist-mobile` + the two `--prefix ../ui` build hooks, the NDK `30.0.14904198` figure, and both prerequisite scripts (`scripts/android/android-preflight.sh`, `scripts/android/android-soak.sh`). The `attic/android.yml.bak:119-129` citation is line-exact. **NOT re-measured:** every build-cost and RSS figure (dated measurements of a running pipeline), the JBR/JDK-25 failure, and the device-verified claims. -->

# Android Development — kasir.mu Tablet

This file covers the Android build pipeline, signing, and conventions for the
`apps/mobile-tauri/` Tauri v2 mobile app.

---

## Prerequisites (one-time setup)

| Tool | Version | Install |
|------|---------|---------|
| **JDK** | **21 (pin it)** | `winget install EclipseAdoptium.Temurin.21.JDK`. **Never** Android Studio's bundled JBR — see the JBR note below. |
| **Android SDK** | 36 (platform `android-36`) | Android Studio SDK Manager |
| **Android NDK** | 30.0.14904198 | SDK Manager → SDK Tools → NDK |
| **cargo-ndk** | latest | `cargo install cargo-ndk` |
| **Rust targets** | 3 targets | `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android` |

Set these environment variables (or add to `.env` in the project root):

```env
ANDROID_HOME=C:\Users\Dika\AppData\Local\Android\Sdk
ANDROID_NDK_HOME=C:\Users\Dika\AppData\Local\Android\Sdk\ndk\30.0.14904198
JAVA_HOME=C:\Users\Dika\AppData\Local\Programs\Java\jdk-21.0.12.1+1
```

**macOS (current dev machine, installed 2026-12-08).** Same three names, different
values — the SDK, NDK and Gradle cache sit on the external enclosure, the JDK comes from
Homebrew's keg-only `openjdk@21`, and `sdkmanager`/`adb` come from the
`android-commandlinetools` cask (which installs its own copy of the SDK tooling under
`/opt/homebrew/share/android-commandlinetools`; `--sdk_root` is what aims it at the
enclosure instead). Appended to `~/.zprofile`, so a **new login shell** is required:

```bash
export JAVA_HOME="/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home"
export ANDROID_HOME="/Volumes/External/sdk"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/30.0.14904198"
export GRADLE_USER_HOME="/Volumes/External/cache/gradle"
```

> ⚠️ **An Android build needs `/Volumes/External` mounted** — the SDK and NDK are not on
> the internal disk. `cargo`, `rustup` and the `aarch64-linux-android` target are, so
> non-Android Rust work is unaffected; the failure with the volume unplugged is the
> preflight's "ANDROID_HOME points at a missing directory", not a cryptic link error.
> Measured sizes: SDK 3.1 GiB (NDK 30.0.14904198 is ~2.6 GiB of it), Gradle cache empty
> until the first build (~2 GB of distribution + AGP dependencies).

> ⚠️ **The NDK version is `30.0.14904198`, matching `.github/workflows/android.yml:176-179`.**
> `kasirmu-mac-patch/README-MAC-SETUP.md` step 1 installs `ndk;30.0.16248370` — a
> *different* revision. Follow this file, not the setup kit, or a local build stops
> matching what CI produces. Note `sdkmanager` reports 14904198 as r30-beta1; that is
> the revision CI pins, not a mismatch.

Measured with `bash scripts/android/android-preflight.sh` after the 2026-12-08 install — exit 0,
all seven checks `ok`. That verifies the *environment*; no APK was built in that pass.

### ⚠️ `JAVA_HOME` must be a JDK 21 — never Android Studio's JBR

The Gradle wrapper in `gen/android/` is **8.14.3**, which runs on Java 17–24.
Android Studio's bundled JBR (`C:\Program Files\Android\Android Studio\jbr`) tracks the
newest JDK and measured **25.0.3** on 2026-09-19. Studio can upgrade it mid-session, so
"release built fine an hour ago, debug fails now" is the ordinary symptom, not a regression.
On JDK 25 every Gradle invocation dies during configuration, because Gradle's embedded
Kotlin cannot parse the version string:

```
FAILURE: Build failed with an exception.
* What went wrong:
A problem occurred configuring project ':buildSrc'.
> 25.0.3

Caused by: java.lang.IllegalArgumentException: 25.0.3
    at org.jetbrains.kotlin.com.intellij.util.lang.JavaVersion.parse(JavaVersion.java:307)
```

Two guards, because the ambient `JAVA_HOME` is the unreliable part:

0. **Automated:** `bash scripts/android/android-preflight.sh` (added 2026-09-20) checks all of
   this before a build — Gradle-JVM precedence (`org.gradle.java.home` pin over
   `JAVA_HOME`, matching Gradle), `ANDROID_HOME`/`ANDROID_NDK_HOME`, the
   `aarch64-linux-android` rust target, `cargo-ndk`, a `CARGO_BUILD_JOBS` cap at
   process *or* user scope, and the shared-`%TEMP%` advisory — and exits 1 with the
   remediation on any fatal miss. Run it before `cargo tauri android build|dev`.
   Related: `bash scripts/android/android-soak.sh` (added 2026-09-28) samples the app's
   resident set over adb across a forced doze cycle and reports min/mean/max. It
   takes **no threshold by default** — that run is a baseline and always exits 0;
   pass `--max-rss-mb N` to make it a gate. Deliberately not a CI leg yet: see the
   script header. Needs a device attached and the app running (exit 2 otherwise).
1. The **user-scope** `JAVA_HOME` in `HKCU\Environment` points at the JDK 21 above.
   A terminal opened *before* that change keeps the stale value — open a new one, or set
   `$env:JAVA_HOME='C:\Users\Dika\AppData\Local\Programs\Java\jdk-21.0.12.1+1'` for the current shell.
   `java -version` on `PATH` is Oracle **JDK 8** on this host, so never infer the Gradle
   JVM from `PATH`.
2. `org.gradle.java.home` in the **machine-local, never-committed**
   `%USERPROFILE%\.gradle\gradle.properties`:

   ```properties
   org.gradle.java.home=C:/Users/Dika/AppData/Local/Programs/Java/jdk-21.0.12.1+1
   ```

   This **takes precedence over** `JAVA_HOME`, so `cargo tauri android dev|build` keeps working
   regardless of what the shell or Studio exports. Verified 2026-09-19 with `JAVA_HOME` deliberately
   left on the JBR 25 path: `gradlew help` reports `BUILD SUCCESSFUL`.

### ⚠️ `TMP` must be a REAL Windows dir — a POSIX path breaks sccache

`~/.cargo/config.toml` on this host sets `build.rustc-wrapper = "sccache"`, so
**every** `rustc` call is wrapped. sccache creates a per-compile temp directory
*under `TMP`*, and if that path is not creatable it fails the whole build with a
message that does not name the wrapper:

```
sccache: encountered fatal error
sccache: error: Failed to create temp dir
sccache: caused by: The system cannot find the path specified. (os error 3)
          at path "C:\Users\<user>\AppData\Local\Temp\tauri-cli-<pid>\sccacheXXXXXX"
  ... exit code: 0xfffffffe
```

**Two distinct traps**, both hit on 2026-09-22 while verifying the ADR #57
fingerprint read:

1. **Do not set `TMP=/tmp/...` on Windows.** The per-process recipe above is
   written for Git-bash, where `/tmp` resolves for *shell* commands — but the
   native `sccache.exe` receives the literal string and cannot create it. Use a
   real path, e.g. `TMP=C:\dev\kasirmu\.tmp-build` (created first).
2. **A failure POISONS every later build until the daemon is killed.** sccache
   runs a persistent server that keeps the environment it was first started
   with, so after one bad run every subsequent `cargo tauri android build` fails
   with the *same stale* `tauri-cli-<old-pid>` path no matter how the calling
   shell is fixed:

   ```powershell
   Get-Process sccache | Stop-Process -Force   # then rebuild
   ```

   The stale `tauri-cli-<pid>` directory it names will not exist on disk, which
   is the tell that you are looking at a leftover daemon rather than a bad path
   in the current shell.

Setting `RUSTC_WRAPPER=` in the shell does **not** help: the wrapper comes from
`config.toml`, not the environment.

### ⚠️ Set `TMP` / `TEMP` / `TMPDIR` to a per-process dir (avoids the WebSocket RPC race)

Tauri 2's CLI starts a WebSocket server on `127.0.0.1:<random>` and writes the
bound port to `<temp>/<identifier>-server-addr` (the tempfile path is computed
from `std::env::temp_dir()` at `tauri-cli-2.11.4/src/mobile/mod.rs:343-372`).
Gradle's `rust` plugin then calls a `cargo-tauri-bin` wrapper that reads that
file and connects back to the parent Tauri CLI process for options
(`mobile/mod.rs:395-403`). On Windows, `temp_dir()` reads `TMP` then `TEMP` —
both default to `C:\Users\<user>\AppData\Local\Temp`, which is **shared by
every process on the host**. Two concurrent `cargo tauri android` invocations
(across peer agents, multi-shell sessions, or just two tabs) will clobber each
other's addr file and Gradle's `:rustBuildArm64Debug` will panic with:

```
thread 'main' panicked at .../tauri-cli-2.11.1/src/mobile/mod.rs:403:6:
failed to read CLI options: Context("failed to build WebSocket client",
  Io(Os { code: 10061, kind: ConnectionRefused, ... }))
```

The fix is one line — point `TMP`/`TEMP`/`TMPDIR` at a per-process dir:

```bash
export TMP=/tmp/tauri-cli-$$  TEMP=$TMP  TMPDIR=$TMP
cargo tauri android build --apk       # or: cargo tauri android dev
```

Verified 2026-09-20 against a Redmi Pad SE: with the shared `TMP`, release
builds intermittently failed the same way; with the per-process `TMP`,
`cargo tauri android dev --no-dev-server-wait -c
'{"build":{"beforeDevCommand":""}}'` ran end-to-end (Rust 41.81s, Gradle
7.74s, install + launch) and `logcat` showed the WebView hit
`http://192.168.0.168:1422/node_modules/.vite/deps/react.js` (i.e. dev
mode reached the asset fetch step).

---

## Initialise the Android project

Run once from this directory (`apps/mobile-tauri/`):

```bash
cargo tauri android init
```

This generates the scaffold below. **It is committed** — 50 files under
`apps/mobile-tauri/gen/android/` are tracked, and the root `.gitignore` spells out the policy
(lines 182–191, re-measured 2026-10-19; it sat at 166–175 when this line was written): the scaffold ships so CI and contributors can build without the
Tauri CLI. Tauri only regenerates it when it is missing:
```
gen/android/
  app/build.gradle.kts
  app/src/main/AndroidManifest.xml
  app/src/main/java/mu/kasir/mobile/MainActivity.kt
  build.gradle.kts
  gradle/
  gradle.properties
  gradlew / gradlew.bat
  local.properties      ← the only path listed here that is gitignored
  settings.gradle
```

After init you can customise `AndroidManifest.xml` (permissions, orientation,
splash screen) and `build.gradle.kts` (signing configs, build variants).

---

## Signing

### 1. Generate a keystore

```bash
keytool -genkey -v -keystore kasirmu.keystore   -alias kasirmu -keyalg RSA -keysize 2048 -validity 10000
```

Keep the keystore **out of version control**. Add `*.keystore` to
`../../.gitignore` if not already there. In CI, restore it from a base64-encoded
GitHub secret.

### 2. Configure signing (official Tauri v2 route)

The Tauri v2 CLI has **no keystore flags** on `android build`; release
signing is configured via `gen/android/keystore.properties`
(https://v2.tauri.app/distribute/sign/android/), which the tracked
`gen/android/app/build.gradle.kts` `signingConfigs` block reads. When the
file is absent (local unsigned builds) the release build simply skips
signing.

```properties
# gen/android/keystore.properties (never commit)
password=<keystore password>
keyAlias=<alias>
storeFile=/abs/path/to/kasirmu.keystore
```

**A workflow does this again — on tags and on demand only.** The history first,
because it explains the shape: `23c963303` renamed `android.yml` and `nightly.yml`
to `.bak` on 2026-09-02 (GitHub never executes a `.bak`, so nothing decoded the
keystore then), and `54f64de83` moved those backups into
`.github/workflows/attic/` on 2026-09-18. **The restored
`.github/workflows/android.yml` (2026-09-22) decodes this file again**, on a `v*`
tag or `workflow_dispatch` — deliberately **no PR trigger**, so a workflow nobody
can exercise locally cannot block a merge. Restoring it was not a rename: the
retired copy pointed at `apps/tablet-client` (renamed to `apps/mobile-tauri` by
P11), pinned JDK 17 where this file pins 21, never installed the NDK, and called
`tauri android init` for a scaffold that is now committed.

The decode logic matches the retired copy
(`.github/workflows/attic/android.yml.bak:119-129` — corrected from `:119-132`,
which over-ran the block: base64 -d into `kasirmu-release.keystore` at `:126`, then
`keyAlias`/`password`/`storeFile` appended to `keystore.properties` at `:127-129`,
from the `ANDROID_KEYSTORE_BASE64` / `KEY_ALIAS` / `KEYSTORE_PASSWORD` secrets).

On a `v*` tag the G7.2 pilot signing gate fails before building unless `ANDROID_KEYSTORE_BASE64`, `KEYSTORE_PASSWORD` and `KEY_ALIAS` are all set, and the built APK must pass `apksigner verify` without a debug certificate. Only a `workflow_dispatch` compile check may produce an unsigned APK, and it must not be distributed. For an
installable signed build, create `gen/android/keystore.properties` yourself as above;
`release.yml` remains desktop-only by design (`release.yml:24`).

---

## Build

```bash
# Release APK — the default, and the one to install on a tablet (~27 MB)
cargo tauri android build --apk

# Debug APK (~153 MB) — only when you actually want a debugger attached
cargo tauri android build --debug --apk

# AAB for Google Play Store
cargo tauri android build --aab
```

Output is at `gen/android/app/build/outputs/apk/` or `.../bundle/`.

### Prefer the release APK on device

Measured 2026-09-19 on this host (16 cores / 32 threads):

| Build | APK on disk | Rust compile |
|---|---|---|
| release (`--apk`) | **26.9 MB** | 1m 56s |
| debug (`--debug --apk`) | **152.7 MB** | 14s incremental |

**Read both figures as single-ABI (arm64), which is not what the commands above produce.** They
pass no `--target`, so they build the `universal` flavor across all four ABIs; the numbers here
came from the `--target aarch64` path that `docs/guides/platform/android-install-test.md` and
`scripts/android/android-cdp.mjs` use, which narrows `abiList` to `arm64-v8a`. The release column proves
it: 26.9 MB matches the 25.8 MB arm64 `.so` plus packaging, whereas the four-ABI
`apk/universal/release/app-universal-release.apk` measured 2026-09-20 is **104,737,268 B** and
ships `arm64-v8a`, `armeabi-v7a`, `x86` and `x86_64`. A four-ABI *debug* APK is far larger again —
the four debug `.so` under `target/` sum to 577,077,264 B, and the audit records the resulting APK
at ~583 MB (`docs/records/snapshots/2026-09-20-audit-android-shell.md`, H5). Add `--target aarch64` to either
command to reproduce the table.

The gap is debug info, not code. `[profile.dev]` had `debug = true`, which put **413.5 MB** of
DWARF into `libkasirmu_mobile_lib.so`; with `debug = "line-tables-only"` it is **145.9 MB**, and
`file:line` still appears in Rust backtraces. The release profile already sets `strip = "symbols"`.

Two consequences worth knowing:

- **Release is unsigned without a keystore and will not install.** The gitignored
  `gen/android/keystore.properties` supplies the SDK debug keystore for local work — see
  “Configure signing” above.
- **Packaging is incremental, so an APK can be far larger than its contents.** After the `.so`
  shrank, a debug APK still measured 412.6 MB on disk while holding only 152.7 MB: the
  packager kept the previous entry offsets and left the difference as padding. A
  `gradlew clean` (or deleting `gen/android/app/build/outputs/apk/`) reports the true size.
- **⚠️ The signing key is permanent, and Android identifies the app by it — not by the package
  name.** A build signed with one key cannot be installed over a build signed with another;
  Android refuses with `INSTALL_FAILED_UPDATE_INCOMPATIBLE` and the only way forward is to
  uninstall first, which deletes the app's SQLite database. There is no recovery: an RSA key
  cannot be regenerated from its alias or password, so a thrown-away keystore takes its app
  identity with it. Consequences:
  - **Never sign a device you intend to keep with a throwaway key.** Use the real keystore, or
    expect to uninstall the moment a differently-signed build appears.
  - **Delete an APK when you delete its key.** A signed APK outliving its keystore is a trap
    for whoever uninstalls: the one artifact that would still update the device is unattached to
    any key that can produce another.
  - For Google Play, enable **Play App Signing** so Google holds the signing key and only your
    *upload* key is local — that one they can reset. Everywhere else the key is yours alone.

### Build speed: check `CARGO_BUILD_JOBS` first

An environment `CARGO_BUILD_JOBS` silently caps cargo's parallelism. This machine had
`CARGO_BUILD_JOBS=3` set at *user* scope on a 32-thread CPU, which made every build roughly
10× slower than it needed to be — and reads as “slow machine” rather than a
misconfiguration. Check it before blaming the hardware:

```powershell
[Environment]::GetEnvironmentVariable('CARGO_BUILD_JOBS','User')   # expect nothing
```

Clear it with `[Environment]::SetEnvironmentVariable('CARGO_BUILD_JOBS',$null,'User')` and open a
new terminal. A full cold aarch64 rebuild then takes about **2m 20s** here.

### Common flags

| Flag | Purpose |
|------|---------|
| `--apk` | Build APK (not AAB) |
| `--aab` | Build Android App Bundle |
| `--target aarch64` | Only build for arm64 (faster) |
| `--target armeabi-v7a` | 32-bit ARM |
| `--target x86_64` | Emulator |
| `--bundles` | Comma-separated release types: `debug`, `release` |

---

## Run on device / emulator

```bash
cargo tauri android dev
```

This builds a debug APK, installs it on a connected device (or starts an AVD),
and opens the Tauri dev server for hot-reload.

**Requirements:**
- USB debugging enabled on device (or AVD running)
- `adb devices` shows the device

---

## Project structure reminders

- **`apps/mobile-tauri/tauri.conf.json`** — Android config lives in `bundle.android`
- **`apps/mobile-tauri/capabilities/mobile.json`** — Mobile-specific permissions (add Tauri plugin permissions here)
- **`apps/mobile-tauri/Cargo.toml`** — Crate type `["staticlib", "cdylib", "rlib"]` for mobile targets (already set)
- **UI** at `../../ui/dist-mobile` (the `frontendDist` in `tauri.conf.json`) is bundled into the APK by `beforeBuildCommand`
- **Rust commands** follow the same pattern as desktop (`apps/mobile-tauri/src/commands/`)

---

## CI notes (GitHub Actions)

**There IS an Android CI job again — `.github/workflows/android.yml#android-build`**,
restored 2026-09-22 from `attic/` and corrected (see the Signing section above for
what needed fixing beyond the paths). It runs on a `v*` tag or
`workflow_dispatch` **only** — deliberately no PR trigger, so a workflow that cannot
be exercised locally cannot block a merge — and it fails if the build produces no
APK, which is its real assertion. `dev-ci.yml#static-gates` still has no Android or
NDK step, so nothing checks the Android build on a PR today.

What that job does, which is also the manual recipe:

1. Install JDK 21, Android SDK 36, NDK 30
2. `rustup target add aarch64-linux-android`
3. `cargo install cargo-ndk`
4. Decode keystore from `${{ secrets.ANDROID_KEYSTORE_BASE64 }}`
5. `cargo tauri android build --apk --target aarch64`
6. Upload APK as an artifact
7. **On a `v*` tag only**: `node scripts/android/generate-android-manifest.mjs` writes
   `latest-android.json` from that APK, and both files are attached to the GitHub
   Release `release.yml` creates (polling up to 30 min for it, then
   `gh release upload --clobber`). The manifest is what the in-app updater polls at
   `releases/latest/download/latest-android.json`; the APK alone attaches fine but
   leaves every tablet unable to see the update. The generator derives the ABI from
   the APK's own `lib/<abi>/` entries, so it refuses to publish an arm64-only binary
   under the v7a key.

Trigger note (corrected 09-09-26; **corrected again 2026-09-16**): what the 09-09-26
fix got right is its last clause — a feature-branch push runs nothing until a
PR is opened. What it got wrong it asserted twice over, and it then pointed at the root
file for agreement the root file does not give: `dev-ci.yml:3-8` declares
`pull_request: branches: [main]`, `push: branches: [main]` and `workflow_dispatch:`, so
there IS a push trigger, a push to `main` does run CI, and per the comment at
`dev-ci.yml:39-42` such a push also deploys: the `if:` condition on
`northflank-deploy` matches `github.event_name` equal to `push` on
`refs/heads/main` (**re-measured 2026-12-25**: the job is at `dev-ci.yml:2698` and its
`if:` at `:2788`; the 2026-09-16 note's `:662-663`/`:695` were correct then and the
workflow has grown since, as were the 2026-10-11 figures of 1582/1672). Re-derive with
`sed -n 3,8p` for the triggers and
`awk '/^  northflank-deploy:/{f=1} f && /if:/{print NR": "$0; exit}'` for the deploy gate. What a PR gates is the merge, not the validation.

> last audited 19-10-26 by docs-auditor
