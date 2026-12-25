<!-- Audit stamp: 2026-12-20 · updater lane · status: ACCURATE AFTER REPAIR (2) · Repaired 2026-12-20: the Mobile row now records android.yml's own tag version gate (check-release-version.mjs before the build), since release-validate is in a separate workflow. Earlier stamps kept below. -->
<!-- Audit stamp: 2026-12-20 · updater lane · status: ACCURATE AFTER REPAIR (1) · version lock: 0.0.42 · Repaired 2026-12-20: checklist item for provenance attestations now distinguishes desktop coverage in release.yml from android.yml's own attestation over the Android APK + latest-android.json. Earlier stamps kept below. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (2 major, 3 minor) · Full audit. The prior 2026-09-29 body is merged at the bottom as original evidence. · MAJOR 1 — THE DOCUMENT CONTRADICTED ITSELF ABOUT THE PIPELINE, AND THE STALE HALF WAS THE DANGEROUS DIRECTION. §0's banner correctly says release.yml is LIVE desktop-only, but §3 still opened with "🛑 Pushing a tag currently triggers no pipeline", named release.yml.bak as the retired copy, and concluded "nothing happens on its own". Measured at HEAD: release.yml IS live (25 KB, validate/build/publish on v* tags), release.yml.bak does NOT exist at all, and scripts/release.sh still builds nothing. The block is replaced with the current state — and, crucially, a v* tag now runs TWO workflows, because android.yml was restored on 2026-09-22. · MAJOR 2 — ANDROID WAS DESCRIBED AS RETIRED IN FOUR PLACES while it is LIVE. The §0 table row, the §0 Mobile stage row, and the §Android secrets heading all said "RETIRED .bak, nothing runs". .github/workflows/android.yml exists (10 KB), is triggered by v* tags + workflow_dispatch, and its own header documents that secrets are OPTIONAL because "an absent keystore yields an UNSIGNED apk that still proves the build compiles, which is this job's actual assertion". The .bak generation it was described from has been superseded: the retired copies now live under attic/, and the authoritative statement is ops/packaging/mobile/README.md §CI/CD ("One mobile workflow is live: android.yml", corrected 2026-10-08). iOS is genuinely retired — but at attic/ios.yml.bak, not ios.yml.bak. · MINORS, all live present-tense paths a reader follows: apps/desktop-client/tauri.conf.json -> apps/desktop-tauri/tauri.conf.json (twice, including a copy-pasteable node -e command); apps/tablet-client/gen/android/ -> apps/mobile-tauri/gen/android/; docs/releases/CHANGELOG-$V.md -> docs/records/releases/CHANGELOG-$V.md; crates/oz-cli -> crates/kasirmu-cli. · VERIFIED AND LEFT ALONE: release.sh's local-tag behaviour (its own step 7 says the tag is not pushed), the UPDATER_PRIVATE_KEY hard-fail, the UPDATER_CERT/SignPath optionality, the §2 environment-gate explanation, §6's asInvoker-manifest table, the SignPath onboarding pointer, and every `gh` command. The dated stamps (2026-09-08, 2026-09-04, 2026-08-31) are preserved verbatim below as evidence. · NOT re-measured: the release matrix itself — verifying installers, Trivy, provenance or an actual publish needs a real tag push. The prior 2026-09-29 body follows. -->
<!-- PRIOR AUDIT BODY (2026-09-29, preserved as plain text; delimiters stripped) — Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file, but a narrow one: at 380 lines it already carries a DSH stamp dated 2026-09-08 and a footer dated 08-09-26, and that stamp records that it itself collapses a two-stamp stack after finding five findings. That prior work is retained verbatim and re-labelled rather than redone, and this entry's value is in the scope observation below rather than in re-treading a repair someone already made a fortnight ago. · WHAT THE PRIOR STAMP ESTABLISHED, confirmed rather than re-derived: the runbook is accurate after repair, and the file carries a history-of-the-banner note explaining why — a lesson about audit stamps preserved inside the document itself, which is unusual and good. The individual release commands and thresholds are that audit's subject and were verified against HEAD three weeks ago; they are not re-measured here. · WHAT THIS PASS ADDS is a distinction about the directory rather than the file. This runbook and `mobile-checklist.md` are the two OPERATIONAL documents in `docs/releases/` — the four changelogs beside them are dated records, while these two are things an engineer follows while shipping. That matters for how they should be maintained: a changelog should be frozen and stamped once, a runbook should be re-verified before every release, and the two have been receiving identical treatment in this directory. Stating it once, plainly, because the failure mode of a runbook is not a wrong sentence but a step that no longer matches the tool it drives — and the mobile checklist audited in the same round is exactly that: its iOS build trigger points at a workflow that has been retired. That is the concrete illustration of why this distinction earns its keep. · Prior stamp retained as original evidence; footer bumped to match the new stamp. -->
<!-- Audit stamp: 2026-12-18 · updater lane · status: ACCURATE AFTER REPAIR (2) · version lock: 0.0.42 · Repaired 2026-12-18: §4 precondition still claimed release.yml was retired to .bak while the workflow is live; §4 now states release-publish waits (bounded poll, hard-fail after 30 min) for android.yml's APK and latest-android.json, cross-checks both manifests against attached assets, and only then flips the draft public. Same-day wording pass: the §0 banner no longer says half the pipeline is live (§4 now reads 'desktop and Android path'), the workflow list gains dev-ci's push trigger, the §0 Mobile row names latest-android.json and the 30-min poll instead of 'attach both' + 60 min, and §3 step 4 no longer says pushing a tag builds nothing (it starts both workflows; scripts/release.sh itself builds nothing). Earlier stamps kept below. -->
# First-Release Runbook — kasir.mu

<!-- Superseded audit marker (2026-09-08 · DSH, body kept verbatim) · retained · status: ACCURATE after repair (5 findings) · collapses a two-stamp stack into one and repairs a warning that had itself gone stale. §0's banner said "pushing a v* tag today triggers nothing" and named release.yml, android.yml and ios.yml as all retired. Only two of those are: 3b10ea3a2 restored release.yml (desktop-only, validate/build/publish on v* tags) on 2026-09-04 — the same day this banner was written, hours after it. Verified against the files today: release.yml exists with jobs release-validate / release-build / release-publish; android.yml and ios.yml exist only as .bak. · The banner is now a three-row live/retired table, and §1's Android and iOS secret headings, the §0 Mobile row, §4's “three workflows” opener and §5's asset checklist were each corrected to say nothing runs — a contributor provisioning ANDROID_KEYSTORE_BASE64 today is setting a secret no workflow will ever read. · WHY A WARNING CAN BE THE DANGEROUS KIND OF STALE: a false “this works” makes someone skip a step; a false “this does not work” makes them skip §5's signature verification on artifacts that are actually shipping. Both were live in this file at once, on opposite sides of the same table. · FROM THE 2026-08-31 STAMP (docs-auditor, “ACCURATE (0 findings)”) — re-verified today, all still true: SignPath continue-on-error: true at release.yml:272 with its “must not block a release” comment (degrades to unsigned fallback); UPDATER_CERT_PASSWORD named only in a header comment at release.yml:42 and consumed by no step; updater pubkey present in apps/desktop-client/tauri.conf.json; check-release-version.mjs, check-updater-compat.mjs, generate-latest-json.mjs exist; concurrency groups release- / release-android- / release-ios-<ref> match the files (the latter two now orphaned). · FROM THE 2026-09-04 STAMP (DSH, “STALE-BY-INFRA-CHANGE”) — its substantive repairs stand and are kept: §3 rewritten to take a $V parameter (it hardcoded 0.0.24/0.0.25, which bump-version.ps1 rejects as a backwards bump), §4/§5 preconditions, gh commands parameterized. Re-confirmed against scripts/release.sh: checks, bump, changelog, then a LOCAL tag at line 172 whose own header says it is NOT pushed — “release.sh builds and uploads nothing” remains correct. · NOTE ON THE RESTORATION COMMIT ITSELF: 3b10ea3a2 is the commit AGENTS.md cites as its cautionary example — subject “fix(website): reposition popular badge on pricing preview cards”, diff containing the restoration of the release pipeline. This file is the proof that reviewing by subject line loses real changes: the release process came back inside a badge-position commit, and no document noticed until a page that had been corrected to say “nothing runs” became wrong by becoming accurate.
  · FROM THE 2026-08-31 STAMP (docs-auditor, “ACCURATE (0 findings)”) — re-verified today, all still true: the release.yml SignPath step has continue-on-error: true at line 272, with a comment saying a SignPath failure must not block a release (it degrades to an unsigned fallback); UPDATER_CERT_PASSWORD is still named only in a header comment (release.yml:42) and consumed by no step; apps/desktop-client/tauri.conf.json still carries the updater pubkey; check-release-version.mjs, check-updater-compat.mjs and generate-latest-json.mjs exist; concurrency groups release-/release-android-/release-ios-<ref> match.
  · FROM THE 2026-09-04 STAMP (DSH, “STALE-BY-INFRA-CHANGE”) — the substantive repair, kept because it explains why §0/§3/§4/§5 read the way they do. On 2026-09-02, 23c963303 retired release.yml’s companion workflows android.yml and ios.yml to .bak, so the “whole pipeline” §3 step 4 described stopped existing. Corrected in place that day: the §0 banner, §3 rewritten to take a $V parameter (it hardcoded 0.0.24/0.0.25, which bump-version.ps1 now rejects as a backwards bump), §4/§5 preconditions, gh commands parameterized. Re-confirmed today against scripts/release.sh: it runs the checks, bumps, writes the changelog and creates a LOCAL tag at line 172, and its own header states the tag is NOT pushed — so “release.sh builds and uploads nothing” remains correct.
  · STILL OPEN, unchanged from 09-04 and not a doc problem: mobile release automation has no workflow at all, so any step here that implies an Android or iOS artifact is describing a manual process. -->

> **Purpose:** take a repository through its **first** real release, end to
> end: the secrets that must exist, the `release` environment approval gate,
> cutting the tag, and inspecting the draft before it goes public. Follow in
> order.
>
> **Companion docs:** `release-process.md` (operational runbook),
> `checklist.md` (per-release checklist), `mobile-checklist.md` (APK/IPA).

## 0. The pipeline at a glance

> ### ⚠️ The desktop and Android pipelines are live; iOS is not
>
> Everything in this table describes `release.yml`, `android.yml` and `ios.yml`. All
> three were **retired on 2026-09-02** by `23c96330` ("backup full workflows
> to .bak and introduce streamlined Quick Dev CI"), and this banner said "pushing a
> `v*` tag today triggers nothing" when it was written on 2026-09-04. **That was true
> for a few hours.** `3b10ea3a2` restored `release.yml` the same day — desktop only,
> validate/build/publish, running on `v*` tags — and the banner was never updated.
>
> Current state, verified 18-12-26 against the workflow files:
>
> | Workflow | Live? | What it produces |
> |---|---|---|
> | `release.yml` | ✅ **LIVE** (`v*` tags) | Signed desktop installers + `latest.json`/`beta.json` updater manifests + provenance |
> | `android.yml` | ✅ **LIVE** (`v*` tags + `workflow_dispatch`) | compiles the Android APK, writes `latest-android.json`, uploads both as the `kasirmu-tablet-aarch64` artifact and attaches them to the tag release; since the G7.2 pilot signing gate a `v*` tag without the keystore secrets fails before building (only `workflow_dispatch` may build unsigned). `release.yml` holds the published release until both assets arrive |
> | `ios.yml` | ❌ retired — now `attic/ios.yml.bak` | nothing — IPA is a manual build |
>
> A stale "this does not work" warning is not the safe kind of stale: an operator who
> believes it will not wait for the desktop artifacts a tag really does produce, and
> will not run §5's post-publish verification at all.
>
> The live workflows in this repo are `dev-ci.yml` (`pull_request` → `main`, `push` →
> `main` + `workflow_dispatch`), `release.yml` (`v*` tags, desktop only) and `android.yml`
> (`v*` tags + `workflow_dispatch`). AGENTS.md keeps the canonical list.
>
> History of this banner, because it is the lesson: the audit stamp above last checked
> this file on **2026-08-31**, when all three release workflows were live, so it was
> accurate as written. `23c963303` retired them on 09-02 and the 09-04 re-audit corrected
> the page to say nothing runs. `3b10ea3a2` restored `release.yml` **later the same day**,
> and nothing re-audited the correction. Two infrastructure changes, one document, and
> the second one moved the page back into error while leaving a confident warning on it.
> Read §1's Android secret table as **current** (android.yml is live); read the
> iOS table as **the design to restore** — no iOS workflow runs. §3–§5 describe
> the desktop and Android path accurately and can be followed today.

Pushing a `v*` tag today triggers **two** workflows: `release.yml` (keyed by
concurrency `release-<tag>`, no cancel-in-progress) and `android.yml`. The
`release-ios-<tag>` group is still declared in the retired iOS file and matches
nothing live:

| Stage | Workflow · job | What it does |
|---|---|---|
| Gate | `release.yml` · `release-validate` | Tag ↔ version parity (`check-release-version.mjs`) + updater client compat check (`check-updater-compat.mjs`) |
| Build | `release.yml` · `release-build` | Matrix: Linux AppImage+deb, Windows NSIS+MSI, macOS universal app+DMG; per-artifact existence gate. No Docker images or Trivy scans — those were dropped with the docker matrix targets |
| Publish | `release.yml` · `release-publish` | Toolchain self-tests → signed `latest.json` + `beta.json` → signature verification → `SHA256SUMS.txt` → inventory gate → **draft release** → provenance attestation → asset verification → **auto-publish** |
| Mobile | `android.yml` ✅ **LIVE** / ~~`ios.yml`~~ **retired** | On a `v*` tag it first runs `check-release-version.mjs` (tag ↔ app versions ↔ CHANGELOG heading) so a mismatched tag fails before the build; then compiles the APK, writes `latest-android.json`, uploads both as the `kasirmu-tablet-aarch64` artifact and attaches them to the release (the G7.2 gate fails the tag first when no keystore secret is set; it polls up to 30 min for the draft). iOS runs nothing — build the IPA by hand per `ops/packaging/mobile/README.md` and attach both with `gh release upload --clobber` (poll up to 30 min for the release to exist) |

`release-publish` is gated by `environment: release` (see §2).

---

## 1. Secrets that must exist

Set everything in **Settings → Secrets and variables → Actions** of the
repository, **before** cutting the tag — the workflows fail fast when a
required secret is missing.

### Desktop (`release.yml`)

| Secret | Required | Format | Used by |
|---|---|---|---|
| `UPDATER_PRIVATE_KEY` | ✅ | Ed25519 **seed** — 64 hex chars, or base64 of the 32-byte seed | `release-build`: wrapped into the Tauri signing key (`updater-key-from-seed.py`) so `cargo tauri build` signs the updater payload |
| `UPDATER_CERT` | one Windows route* | base64-encoded PFX (Authenticode) | Windows `signtool.exe` installer signing |
| `UPDATER_CERT_PASSWORD` | optional | PFX password | `release-build`: `Import-PfxCertificate` consumes it in the Windows import step (`release.yml:383-428`) |
| `SIGNPATH_API_TOKEN` | other Windows route* | SignPath API token (submitter) | Windows installer code-signing via **SignPath** (free public trust for OSS) |
| `SIGNPATH_ORGANIZATION_ID` / `SIGNPATH_PROJECT_SLUG` / `SIGNPATH_SIGNING_POLICY_SLUG` | other Windows route* | repo **variables** (not secrets) | identify the SignPath org / project / signing policy |
| `APPLE_SIGNING_IDENTITY` | ✅ | Developer ID Application identity, e.g. `Developer ID Application: NAME (TEAMID)` | `release-build`: macOS codesign; must be set together with `APPLE_CERTIFICATE` |
| `APPLE_CERTIFICATE` | ✅ | base64 of the Developer ID Application `.p12` | `release-build`: imported into a temporary keychain by tauri-macos-sign |
| `APPLE_CERTIFICATE_PASSWORD` | optional | `.p12` password | `release-build`: unlocks `APPLE_CERTIFICATE` |
| `APPLE_API_KEY` + `APPLE_API_ISSUER` + `APPLE_API_KEY_CONTENT` | one notarization route | App Store Connect API key id, issuer UUID, `.p8` content (raw PEM or base64) | `release-build`: notarization (preferred route) |
| `APPLE_ID` + `APPLE_PASSWORD` + `APPLE_TEAM_ID` | other notarization route | Apple ID, app-specific password, team id | `release-build`: notarization (alternative route) |

**macOS signing + notarization are required on a tag (G7.2 pilot gate).**
`release-validate` fails the tag before any build unless the Developer ID
pair **and** one complete notarization route are set — there is no ad-hoc
fallback release any more. A partial route fails even beside a complete
one. The workflow exports the values through
`GITHUB_ENV` only for the build steps, and writes the `.p8` to
`$RUNNER_TEMP`; the `.p12` never touches the log (delimiter form, never `echo`
interpolation).

\* Windows needs **one complete route** — `UPDATER_CERT` or the full
SignPath config (token + three variables); see § End-user install experience
below for what each one does. When neither is complete, the G7.2 gate fails
the tag in `release-validate` instead of shipping unsigned installers, and
a partial SignPath config fails even beside a cert. If SignPath is the only
route and it fails at signing time, the Windows leg fails too.

**`UPDATER_PRIVATE_KEY` is the one secret a release cannot go without.**
It must be the raw Ed25519 **seed** whose public half equals the pubkey
embedded in `apps/desktop-tauri/tauri.conf.json::plugins.updater.pubkey`.
Before the first release, confirm you hold the seed for the **current committed
pubkey**; if you don't, follow the rotation procedure in `release-process.md`
(§ Updater pubkey rotation) to install a keypair you control and commit the new
pubkey **first**.

**Which job holds it, and why it changed.** The key is consumed by
`release-build`, not `release-publish`. `bundle.createUpdaterArtifacts` is on,
so `cargo tauri build` produces the updater payload AND signs it during the
build; without the key the bundler hard-fails rather than shipping an unsigned
payload. The build step wraps the seed into the rsign secret-key box Tauri
expects (`scripts/updater-key-from-seed.py`) and exports it as
`TAURI_SIGNING_PRIVATE_KEY` for that job only. `release-publish` then consumes
the resulting `.sig` files and never sees the key.

The signature that matters is the one over the file the CLIENT installs — the
`.app.tar.gz` on macOS rather than the `.dmg` (the plugin renames the `.app`
and cannot install a disk image), the `.AppImage` for a client that installed
from the AppImage, and the `.deb` / `.msi` for a client installed from those
packages. Each package type asks the manifest for its own key first
(`linux-x86_64-deb`, `windows-x86_64-msi`), and that entry signs the package
itself.

Local preflight of the key before tagging. The wrapper now refuses a mismatched
seed up front, and the sign-and-verify probe proves the whole chain end to end:

```bash
SEED="<64-hex or base64 seed>"
PUBKEY=$(node -e "const c=require('./apps/desktop-tauri/tauri.conf.json');process.stdout.write(c.plugins.updater.pubkey)")
# Exits 1 when the seed does not derive the committed pubkey (or when
# kasirmu-updater.key.pub differs from tauri.conf.json); writes no key file.
UPDATER_PRIVATE_KEY="$SEED" python3 scripts/updater-key-from-seed.py \
  --pubkey-file kasirmu-updater.key.pub --out /tmp/tauri-updater.key
echo "dummy" > /tmp/payload.bin
TAURI_SIGNING_PRIVATE_KEY="$(cat /tmp/tauri-updater.key)" \
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" \
  cargo tauri signer sign --app-version 0.0.42 /tmp/payload.bin
# A signature for a DIFFERENT key is still well-formed and carries the same
# keyid (the box is built around the committed pubkey); --verify-pubkey is what
# proves the seed actually matches the committed key.
node scripts/generate-latest-json.mjs 0.0.42 "preflight" linux-x86_64 \
  /tmp/payload.bin.sig /tmp/payload.bin --verify-pubkey "$PUBKEY" > /dev/null
```

`--verify-pubkey` must print `Pubkey check PASSED`. Do **not** use the printed
keyid as the check: the box always carries the committed key's keyid, so a
mismatched seed signs with the same keyid and only fails verification. The
workflow's "Build Tauri updater signing key from the seed" step runs the same
wrapper, so a mismatched secret fails in `release-build` before any platform
builds its installers.

**`UPDATER_CERT` (one of the two Windows routes):** base64-encoded Windows
code-signing PFX. Without it the build uses a no-op `signCommand` because
SignPath signs the installers afterwards — and the G7.2 gate has already
refused the tag if SignPath is not fully configured either. With it,
`Import-PfxCertificate` imports the PFX and Tauri signs via `signtool.exe`.

**Corrected 2026-10-03.** This paragraph previously told you to *export the PFX without a
password*, because `Import-PfxCertificate` was called without `-Password` — so a normal
CA-issued PFX could not be imported at all, and the workaround was to store an unencrypted
private key. The import now passes `UPDATER_CERT_PASSWORD`, so:

- set **both** `UPDATER_CERT` and `UPDATER_CERT_PASSWORD`;
- a passwordless PFX still works (an empty password secret is handled);
- the import step publishes the certificate's thumbprint and the build pins it, so the job
  fails loudly rather than signing with an unrelated certificate on the runner. If the
  certificate does not import, expect `refusing to sign blindly` rather than a silent
  unsigned or mis-signed installer.

### Android (`android.yml` — ✅ LIVE; these secrets are required on a `v*` tag, optional only on `workflow_dispatch`)

| Secret | Required | Format |
|---|---|---|
| `ANDROID_KEYSTORE_BASE64` | ✅ on a tag | base64-encoded `.keystore` file |
| `KEYSTORE_PASSWORD` | ✅ on a tag | keystore master password |
| `KEY_ALIAS` | ✅ on a tag | key alias in the keystore |

The workflow decodes the keystore into `apps/mobile-tauri/gen/android/` and
writes `keystore.properties` (password / keyAlias / storeFile) from
`KEYSTORE_PASSWORD` / `KEY_ALIAS` — the official Tauri v2 signing route
consumed by the tracked `build.gradle.kts` `signingConfigs` block (the CLI
has no keystore flags). On a `v*` tag the G7.2 gate fails before the build
when any of the three secrets is missing, and the built APK must pass
`apksigner verify` without a debug certificate; only a `workflow_dispatch`
compile check builds unsigned. `KEY_PASSWORD` is NOT read: the
single `password` key feeds both `storePassword` and `keyPassword`.

### iOS (`ios.yml` — ⚠️ retired; nothing runs. Design to restore, not current state)

| Secret | Required | Format |
|---|---|---|
| `APPLE_TEAM_ID` | ✅ | Apple Developer team ID |
| `APPLE_BUNDLE_ID` | ✅ | bundle id, e.g. `mu.kasir.tablet` |
| `APPLE_CERT_BASE64` | ✅ | base64-encoded distribution certificate `.p12` |
| `APPLE_CERT_PASSWORD` | ✅ | p12 password |
| `APPLE_PROV_PROFILE_BASE64` | ✅ | base64-encoded provisioning profile |
| `KEYCHAIN_PASSWORD` | ✅ | temporary build-keychain password (any value) |

The workflow creates a throwaway keychain, imports the cert + profile, and
builds a signed IPA with `APPLE_DEVELOPMENT_TEAM` set (the tauri CLI reads
it at build time and syncs it into the generated Xcode project — the CLI
has no other signing flags; a bare `xcodebuild -showBuildSettings` step
persists nothing and is intentionally omitted). Apple signing is a hard
requirement for a device-installable IPA — missing secrets fail the job.

---

## 2. Configure the `release` environment approval

`release-publish` declares `environment: release`. GitHub **auto-creates**
environments on first reference, so until you configure it the gate does
**nothing** — the publish job runs straight through. To make publishing
require human approval:

1. GitHub repo → **Settings → Environments** → **New environment**.
2. Name it exactly **`release`**.
3. **Required reviewers** → add at least one person or team.
4. (Optional) **Deployment branches** → `main`, so only tags reachable from
   main can deploy.

> **What the gate does and doesn't do:** a job-level environment gate pauses
> the whole `release-publish` job **before it executes** — before the draft
> exists, before any key material is used. It is a *pre-publish review
> point*, not a draft-inspection window. To inspect the draft itself, see §4.

---

## 3. Cut the tag

> ### ✅ Read this before following the steps below
>
> **Pushing a `v*` tag now runs TWO workflows: `release.yml` and `android.yml`.**
> `release.yml` is live again as a desktop-only pipeline (`release-validate` →
> `release-build` → `release-publish`) and `android.yml` was **restored on
> 2026-09-22** — it compiles the Android APK on a `v*` tag or
> `workflow_dispatch`, uploads it as the workflow artifact
> `kasirmu-tablet-aarch64`, **and on a `v*` tag also attaches that APK plus
> `latest-android.json` to the GitHub Release itself.**
>
> **This block previously said the opposite**, and the correction matters in
> both directions. It read "pushing a tag currently triggers no pipeline" and
> named `release.yml.bak` as the retired copy — but `release.yml.bak` no longer
> exists at all, and no `.bak` has sat beside a live workflow since the
> `attic/` consolidation. The stale framing was dangerous the way §0 says: an
> operator who believed it would not wait for the desktop artifacts a tag really
> does produce, and would not run §5's post-publish verification.
>
> `scripts/release.sh` still does **not** build anything: it runs checks, writes
> the changelog and creates a **local annotated tag** (its own step 7 says the
> tag is not pushed). So after step 4 the workflow runs, but the artifacts come
> from `release.yml`, not from the script.
>
> Earlier revisions said step 4 "triggers the whole pipeline" (true before
> `23c96330`), then that it triggers nothing (true for a few hours). The current
> state is: it triggers the desktop pipeline plus the Android APK build, and iOS
> still needs a manual build.

Version is locked at the current release — **read it, don't assume it**:

```bash
python -c "import re,sys;print(re.search(r'(?m)^version\s*=\s*\"([^\"]+)\"',open('Cargo.toml').read()).group(1))"
```

Only bump when you mean to cut. `bump-version.ps1` **refuses to go backwards**,
so a stale example version is not a cosmetic problem — it is a hard error.
Substitute the next version for `V` throughout:

```bash
V=0.0.36   # the release being cut
```

1. **Bump versions** (Windows):
   ```powershell
   powershell -File scripts/bump-version.ps1 $env:V
   ```
   Rewrites `Cargo.toml`, both `tauri.conf.json` files, `ui/package.json`,
   the website package and i18n strings, the three `AGENTS.md` mirrors, and
   inserts the canonical `## [$V]` heading into `CHANGELOG.md`. It then refreshes
   all three lockfiles, sweeps for stale references to the old version, and runs
   the AUDIT-28 gate — and **hard-fails if any pattern did not match**, so a
   partial bump cannot pass silently.
2. **Generate changelog + create tag:**
   ```bash
   bash scripts/release.sh --dry-run "$V"   # preview only
   bash scripts/release.sh "$V"             # writes docs/records/releases/CHANGELOG-$V.md, refreshes heading, runs the version gate, creates the local tag
   ```
3. **Verify parity locally** (optional but cheap):
   ```bash
   node scripts/check-release-version.mjs "v$V"
   ```
   Compares the tag against `Cargo.toml`, `ui/package.json`, both
   `tauri.conf.json` files, and the `CHANGELOG.md` heading.
4. **Push the tag:**
   ```bash
   git push origin main
   git push origin "v$V"
   ```
   Pushing the tag starts `release.yml` and `android.yml` (§0); `scripts/release.sh`
   itself builds nothing.

---

## 4. Cut the tag as a draft and inspect it

> **Precondition:** `release.yml` is LIVE (desktop-only; see §0). A `v*` tag
> runs `release.yml` and `android.yml`; `scripts/release.sh` still stops at a
> local tag and builds nothing, so the draft comes from the workflow.

**Behavior:** `release-publish` creates the release as a **draft**
(`softprops/action-gh-release`, `draft: true`), then waits for `android.yml` to
attach the APK and `latest-android.json` (bounded poll, hard-fail after 30 min),
verifies every URL in both manifests against the attached assets, and only then
**automatically** flips it to published (`gh release edit "$TAG" --draft=false`)
in the same job. There is **no built-in pause** between draft creation and
publish. For the first release, use one of these:

### Option A — hold the draft (recommended for the first release)

1. Temporarily comment out the publish flip in `.github/workflows/release.yml`
   inside the **"Verify release assets and publish"** step:
   ```yaml
   # echo "Publishing draft release $TAG"
   # gh release edit "$TAG" --draft=false
   # echo "Release $TAG published"
   ```
   Keep the inventory `grep` checks above it — they still fail the job if an
   asset is missing.
2. Cut the tag (§3). The job builds everything, signs the manifest, creates
   the **draft**, and stops.
3. Inspect the draft:
   ```bash
   gh release view v"$V"
   gh release download v"$V" -D /tmp/relcheck
   cd /tmp/relcheck
   sha256sum -c SHA256SUMS.txt
   # verify every platform's payload against the signed manifest
   # (run from the repo root so the scripts/ helper paths resolve):
   VERIFY="$PWD/scripts/verify-updater-signature.mjs"  # run from repo root
   cd /tmp/relcheck
   node "$VERIFY" latest.json linux-x86_64     kasir.mu_*.AppImage
   # The .deb is a separate key, not a duplicate: a client installed from the
   # .deb resolves `linux-x86_64-deb` FIRST (the bundle type is patched into
   # the binary) and refuses the AppImage payload on its format check. If this
   # entry is missing, .deb installs can never self-update.
   node "$VERIFY" latest.json linux-x86_64-deb kasir.mu_*.deb
   # The .msi is a separate key too. Without it an .msi install is handed the
   # NSIS .exe, which the plugin accepts and launches as an installer of the
   # WRONG packaging kind over an MSI-owned installation -- its signature is
   # genuine, so nothing rejects it.
   node "$VERIFY" latest.json windows-x86_64-msi kasir.mu_*.msi
   node "$VERIFY" latest.json windows-x86_64   kasir.mu_*.exe
   # macOS: the UPDATE payload is the packaged app, NOT the .dmg. Verify both
   # architecture keys against it — one universal archive serves both.
   node "$VERIFY" latest.json darwin-aarch64 kasir.mu.app.tar.gz
   node "$VERIFY" latest.json darwin-x86_64  kasir.mu.app.tar.gz
   ```
   The publish job enforces the same thing before it flips the draft, so this
   list should never be where a gap is first noticed:

   - every installer-suffix key the matrix BUILT must be present in
     `latest.json`, and its `.<kind>.sig` must exist in the build artifacts;
   - every URL in `latest.json` must name a file that is actually attached to
     the release.

   If either check fails the job exits non-zero and the draft stays a draft.
   That is deliberate: publishing a manifest with a missing key does not break
   the release, it silently strands one class of client - the failure mode
   `linux-x86_64-deb` and `windows-x86_64-msi` exist to remove.

   Confirm the full asset set: `latest.json`, `beta.json`, `SHA256SUMS.txt`,
   AppImage/deb, exe/msi, dmg, **and the macOS updater payload
   (`kasir.mu.app.tar.gz`)** — without that last file every Mac's update URL
   404s, so it is a required asset, not a by-product.

   **Also confirm `latest-android.json` and the `.apk` are attached.** This
   block used to say `android.yml` uploads its APK only as the workflow
   artifact `kasirmu-tablet-aarch64` and "not as a release asset", and that is
   the half of the sentence that was wrong: on a `v*` tag,`android.yml` writes
   `latest-android.json`, polls up to 30 minutes for this release to exist, and
   uploads **both** files to it (`gh release upload --clobber`). The workflow
   artifact is still produced as well; it is simply not the only destination.

   The publish step now gates on this half itself. Before flipping the draft it
   polls (90 attempts x 20 s) for both `latest-android.json` and a `.apk` in
   the attached assets, fails after 30 minutes if they never arrive, and
   cross-checks every URL in `latest-android.json` against the attached list —
   the same rule `latest.json` already gets. A tag whose Android job failed (no
   keystore, a failed APK build, an expired runner) therefore leaves the draft
   unpublished instead of publishing a desktop-only release that every tablet
   sees as a 404. The draft is still a good place to confirm the Android pair
   by hand with `gh release view`.

   `ios.yml` is still retired (`.github/workflows/attic/ios.yml.bak`), so an
   IPA appears here only if you build it by hand and attach it with
   `gh release upload --clobber`.
4. Publish when satisfied, then restore the workflow line:
   ```bash
   gh release edit v"$V" --draft=false
   ```

### Option B — environment gate only

Configure §2 reviewers. The publish job pauses **before** it runs; review the
Actions run (artifacts tab, test logs), then **Approve**. The job then creates
the draft, waits for `android.yml` to attach the APK and `latest-android.json`,
runs the desktop and Android manifest cross-checks, and publishes. You review
before signing or publication, but you never see the draft itself.

---

## 5. Post-publish verification

- [ ] `gh release view v"$V"` shows the release as **Published** with every
      expected asset attached.
- [ ] Desktop updater endpoint resolves: `latest.json` (and `beta.json`) are
      attached and their signatures verify against the committed pubkey
      (§4 commands).
- [ ] Mobile APK + `latest-android.json` attached to the same release. On a `v*`
      tag `android.yml` now uploads both to the release `release.yml` creates, so there
      IS a workflow run to read — it fails loudly if the release never appears or if
      the build produced more than one APK. **iOS has no equivalent**: `ios.yml` is
      retired at `attic/ios.yml.bak`, and an IPA still has to be attached by hand.
- [ ] The Android updater endpoint resolves: `curl -fsSL
      https://github.com/kardelitaitu/kasirmu/releases/latest/download/latest-android.json`
      returns the manifest, and its `sha256` matches the attached APK (`sha256sum`).
      Every tablet's "check for updates" reads exactly this URL, so a 404 or a digest
      that does not match is a dead update path that no build failure announces.
- [ ] SHA-256 checksums verified; provenance attestations present
      (`attest-build-provenance` covers the desktop installers, the macOS updater
      payload, both desktop manifests, `SHA256SUMS.txt` and the install scripts;
      `android.yml` attests the Android APK and `latest-android.json` in its own
      step before attaching them).
- [ ] One smoke install per platform on a test terminal (see `checklist.md`).
- [ ] Rollback path confirmed (previous version's installers + manifest are
      still attached to their own tags; `release-process.md` § Rollback).

> First release should also be the one that proves the **draft** mechanics
> (Option A). After it, the normal flow is Option B or plain auto-publish —
> the environment reviewers remain the standing human gate.

---

## 6. End-user install experience: zero-popup goal

Two independent mechanisms decide what an end user sees when they install
or first run the app:

| Layer | Mechanism | How it's fixed | Status |
|---|---|---|---|
| UAC elevation prompt | Missing/ignored `requestedExecutionLevel` manifest → Windows installer-detection heuristics | Embed a manifest with `<requestedExecutionLevel level="asInvoker"/>` | ✅ **None** — shipped Tauri apps (numeric-24 via `tauri-winres`), `oz-cloud-server.exe` (embed-resource build.rs), the `kasir` CLI (`crates/kasirmu-cli`, same pattern), and the license-server Windows build (Go `.syso` via go-winres) all carry a loadable `asInvoker` manifest. |
| SmartScreen / "Publisher: Unknown" | Unsigned Authenticode | Sign with a **publicly-trusted** certificate | ✅ **Route guaranteed on a tag** by the G7.2 gate (`UPDATER_CERT` or full SignPath); a new cert/identity may still prompt until reputation accrues |

### The free routes (no paid CA)

1. **Self-signed cert — `scripts/dev-code-sign.ps1` (dev/CI only).**
   Generates a `CN=kasir.mu Development` code-signing cert in the **CurrentUser**
   store (no admin), installs it into the user's Trusted Root (`-YesTrust`
   does this silently via the `X509Store` API; without it you'll get Windows'
   standard "install this root certificate?" Security Warning once), signs
   exes with `signtool`, and verifies. This kills "Publisher: Unknown" **on
   that one machine** — end users elsewhere still see the warning unless they
   install the same root. Use for local dev and CI-internal builds.
2. **SignPath — `release.yml` (public free route).** Free code signing for
   qualifying open-source projects, cloud-HSM key, publicly trusted chain.
   The workflow now uploads the Windows NSIS/MSI installers unsigned, submits
   them to SignPath (`signpath/github-action-submit-signing-request@v3.0`,
   pinned to its commit SHA), re-signs the updater payloads over the signed
   bytes, and uploads the signed result — gated on `SIGNPATH_API_TOKEN`
   (secret) plus the three `SIGNPATH_*` variables, which the G7.2 gate
   requires in full whenever this is the chosen Windows route. This is the
   only free route that removes SmartScreen for **end users**.
3. **Paid `UPDATER_CERT` (OV/EV).** The other Windows route the G7.2 gate accepts.

### What still pops for end users

- **SmartScreen "Windows protected your PC" / "unknown publisher":** appears
  for **unsigned** installers, which a tag can no longer ship (G7.2 gate).
  A newly issued OV cert or a new SignPath identity may still see it until
  reputation accrues.
- **UAC consent:** does **not** appear — the `asInvoker` manifests handle it.

### One-time setup for the SignPath route

> **Full walkthrough:** [`signpath-onboarding.md`](./signpath-onboarding.md)
> — applying for free OSS signing, creating the org / project / signing
> policy, configuring the `<zip-file>` Artifact Configuration, installing the
> SignPath GitHub App, and setting the `SIGNPATH_*` secrets/vars so the
> release workflow actually signs.

Summary of the one-time setup:

1. Apply for free open-source signing at signpath.org (org + project +
   signing policy must be approved; GitHub App or API token required).
2. Configure the SignPath **Artifact Configuration** as `<zip-file>` root —
   `actions/upload-artifact@v7.0.1` uploads ZIP archives by default, and SignPath
   needs the artifact configuration to unwrap them (SignPath docs note this
   explicitly). The candidate is staged flat (`signpath-candidate/`), so the
   configuration's `*.exe`/`*.msi` paths match at the ZIP root.
3. Set `SIGNPATH_API_TOKEN` as a **secret**; the three `SIGNPATH_*` values as
   **variables**.
4. Verify the workflow's "Sign installers with SignPath" step runs on the
   next release (it's Windows-target only and skipped when the token is
   unset — i.e. only when `UPDATER_CERT` is the chosen Windows route). The step
   is `continue-on-error: true` so the following step can decide: an outage
   degrades to the `UPDATER_CERT`-signed fallback when that route exists, and
   **fails the Windows leg** when SignPath was the only route (G7.2) — it never
   uploads unsigned installers on a tag.

> last audited 20-12-26 by docs-auditor
