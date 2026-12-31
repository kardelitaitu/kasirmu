<!-- Audit stamp: 2026-12-21 · updater lane · status: ACCURATE AFTER REPAIR (1) · version lock: 0.0.42 · Repaired 2026-12-21: added the paragraph pinning that both manifest generators refuse a compatibility floor ABOVE the release version (vars.MIN_VERSION higher than the tag would strand every client, including the new release, below the gate). Earlier stamps kept below. -->
<!-- Audit stamp: 2026-12-20 · updater lane · status: ACCURATE AFTER REPAIR (2) · Repaired 2026-12-20: the tag-push paragraph now records that android.yml runs its own tag version gate (check-release-version.mjs) before building, because release.yml's release-validate is a separate workflow. Earlier stamps kept below. -->
<!-- Audit stamp: 2026-12-20 · updater lane · status: ACCURATE AFTER REPAIR (1) · version lock: 0.0.42 · Repaired 2026-12-20: step 3 now notes android.yml runs its own provenance attestation over the APK and latest-android.json (release.yml attests desktop assets only). Earlier stamps kept below. -->
<!-- Audit stamp: 2026-12-18 · updater lane · status: ACCURATE AFTER REPAIR (1) · version lock: 0.0.42 · Repaired 2026-12-18: corrected the Android 416 recovery paragraph — the retry now re-requests without a Range header instead of writing the 416 error body into the just-truncated .part file; also corrected the workflow-state wording (Android is automated, iOS manual; release.yml waits for the Android assets). Earlier stamps kept below. -->
<!-- Audit stamp: 2026-12-18 · updater lane · status: ACCURATE AFTER REPAIR (1) · version lock: 0.0.42 · Repaired 2026-12-18: step 4/5 said the draft publishes after the desktop inventory alone and Android attaches afterwards; release-publish now waits (up to 30 min) for the APK + latest-android.json and cross-checks the Android manifest URLs against attached assets before publishing. Earlier stamps kept below. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 4 minor) · Full audit; the prior 2026-09-29 body is merged at the bottom as original evidence. · MAJOR — THE EMERGENCY-REVOCATION STEP SENT AN OPERATOR TO A FILE THAT DOES NOT EXIST. Under "If the private key is compromised mid-release", step 1 said to publish an advisory "via the project's SECURITY.md contact channel". There is no SECURITY.md at any path in this repository (the only hits are inside node_modules). The standing procedure and the on-call contact live in docs/security/INCIDENT_RESPONSE.md, whose Security Lead row names the address — repointed, with the missing-file fact recorded so the next reader does not re-hunt. · MINORS, all live paths a reader follows: docs/releases/CHANGELOG-<version>.md -> docs/records/releases/ (the 2026-10-02 move); apps/desktop-client/tauri.conf.json -> apps/desktop-tauri/tauri.conf.json in the rotation procedure; `oz-cloud-server.exe` and the `oz` CLI at crates/oz-cli -> `kasirmu-cloud.exe` and the `kasir` CLI at crates/kasirmu-cli (both renames complete in the tree); and the two cross-links in the closing paragraph, whose RELATIVE targets were already correct. · VERIFIED AND LEFT ALONE: workflow release.yml is LIVE with the three jobs the §3 table names; scripts/verify-release-workflow.py, bump-version.ps1, release.sh, check-release-version.mjs, check-updater-compat.mjs and generate-latest-json.mjs all exist; the UPDATER_PRIVATE_KEY hard-fail and the unsigned-Windows warning both match the workflow; the pubkey-rotation procedure's six steps are sound; the rollback section's immutability point is still true. · NOT re-measured: the tag conventions, the version-bump steps' effect on real manifests, and whether the pipeline produces installers — that needs a real tag push. The prior 2026-09-29 body follows. -->
<!-- PRIOR AUDIT BODY (2026-09-29, preserved as plain text; delimiters stripped) — Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 184 lines, carrying a prior stamp and footer that this pass re-verified rather than redid. · The process document describes how a release is cut, and the parts of it that name live infrastructure were checked: the release trigger workflow exists, and the changelog-per-version convention it describes is visible in this very directory. · A STRUCTURAL OBSERVATION ABOUT THIS DIRECTORY, made here because the release process is what puts files in it. `docs/releases/` contains four per-version changelogs that stop at 0.0.34 while the branch is `0.0.40`, plus two operational documents (the first-release runbook and the mobile checklist) that this campaign has separately found carrying stale instructions — the checklist's iOS build trigger names a workflow that now exists only as an inert `.bak`. A release process that produces dated records and one that maintains live runbooks need two different review cadences, and stamping both identically treats the second as if it were the first. Not a defect in this document, which describes the cutting of a release rather than the maintenance of the documents that follow from one; recorded once so the distinction is available to whoever owns the process. · NOT re-measured: the individual commands, tag conventions and version-bump steps, which are this document's subject and were verified by the prior stamp against HEAD. Stamp and footer retained and re-dated; the prior evidence is not disturbed. -->
# Release Process — kasir.mu
<!-- Audit stamp: 2026-12-17 · updater lane · status: ACCURATE (one added paragraph) · Round 29 — added the Content-Range progress-total paragraph above; no existing claim re-audited. Prior stamps kept verbatim below. -->

<!-- Superseded audit marker (2026-09-04, body kept verbatim) · DSH · status: ACCURATE · version lock: 0.0.36 · supersedes the same-day STALE-BY-INFRA-CHANGE stamp. Its central claim ("as of 2026-09-02 this triggers nothing") was accurate when written and was overtaken by R36-11: release.yml is live again, desktop-only. Step 3 rewritten to describe what the restored pipeline actually does, including the two failure modes that are easy to miss -- a missing UPDATER_PRIVATE_KEY hard-fails by design, and unsigned Windows installers only WARN. Mobile (android.yml/ios.yml) and release-time Docker images remain unautomated and are called out as such rather than implied -->

This document captures the operational runbook for shipping a release of
kasir.mu. It exists because the updater pubkey is a security-critical value
that operators must know how to rotate safely (audit finding **L-4**).

## Publishing a release

> **First time shipping?** Follow [`first-release-runbook.md`](./first-release-runbook.md)
> instead — it covers the secrets that must exist, the `release` environment
> approval gate, and how to hold the release as a draft for inspection before
> publishing.

1. **Bump version** — run `scripts/bump-version.ps1 <new-version>` from the
   release branch. This rewrites version strings in `Cargo.toml`,
   `tauri.conf.json`, `ui/package.json`, and inserts the `## [X.Y.Z] — date`
   heading into the canonical `CHANGELOG.md` so they stay in sync.
2. **Generate changelog** — run `bash scripts/release.sh <new-version>`
   (or its `--dry-run` variant) to write the reviewed draft to
   `docs/records/releases/CHANGELOG-<version>.md` and refresh the canonical
   `CHANGELOG.md` heading. The script then runs the AUDIT-28 version gate
   (   `scripts/check-release-version.mjs`), which fails unless the tag, all
   app version sources, and the `CHANGELOG.md` heading agree. The same
   three release scripts carry `--self-test` mode and are re-validated on
   every local pre-CI gate run via `scripts/check.sh` (release version
   gate / updater manifest generator / updater signature verifier).
 3. **Tag and push** — `git tag -a vX.Y.Z && git push origin vX.Y.Z`.
    ✅ **As of 0.0.36 this runs `release.yml` again** (desktop-only). It had been
    retired to `release.yml.bak` by `23c96330` on 2026-09-02 with an empty commit
    message and nothing replaced it, so for a full release cycle tagging produced
    nothing at all. Restored, it runs `release-validate` → `release-build` →
    `release-publish`: the version gate, then **real Tauri installers**
    (`cargo tauri build`) — AppImage + deb (Linux), NSIS + MSI (Windows,
    code-signed via `UPDATER_CERT` or the SignPath route), and DMG
    (macOS, Developer ID signed + notarized) — since the G7.2 pilot signing
    gate, a tag missing any of those credentials fails in
    `release-validate` before building, instead of shipping unsigned or
    ad-hoc installers behind a warning — then signed `latest.json`/`beta.json`, SHA-256 checksums, provenance
    attestation covering the installers, the macOS updater payload, both manifests,
    `SHA256SUMS.txt` and the install scripts, and a draft release published only
    after the asset inventory gate
    passes. (The Android APK and `latest-android.json` are attached later by
    `android.yml`, which runs its own provenance attestation over both files and
    runs `check-release-version.mjs` before building, because release.yml's
    `release-validate` is a separate workflow and cannot gate the Android job.)

    Two caveats that are easy to get wrong:
      * **`UPDATER_PRIVATE_KEY` must be set as a repository secret.** Without it
        `release-build` hard-fails: the bundler signs the updater payload during
        `cargo tauri build` and refuses to emit it unsigned. That is deliberate,
        and `scripts/verify/verify-release-workflow.py` guards it. The manifest step in
        `release-publish` only consumes the `.sig` files and never sees the key.
      * **Signing is a pilot entry gate (G7.2), not a warning.** A `v*` tag
        fails in `release-validate` unless Windows has one complete route
        (`UPDATER_CERT` or SignPath token + variables), macOS has the
        Developer ID pair, and a complete notarization route is set;
        `android.yml` likewise fails a tag without the keystore secrets and
        `apksigner`-verifies the APK. Only non-release CI (dev-ci, Android
        `workflow_dispatch`) builds unsigned.

    **Android is automated; iOS is manual.** `android.yml` is live (a `v*` tag or
    `workflow_dispatch`): it builds the APK, generates `latest-android.json`, and
    attaches both to the release `release.yml` creates. `ios.yml` is still retired
    at `attic/ios.yml.bak`, so an IPA needs the manual route below. The Android
    manifest is what the in-app updater polls; `release.yml` waits for the APK
    and `latest-android.json` and fails the draft rather than publishing without
    them.

    **The Android downgrade floor is `vars.MIN_VERSION`, the same repository
    variable the desktop manifest uses.** Set it and `android.yml` passes
    `--min-version` to the generator, which writes `min_supported_version` into
    `latest-android.json`; the client reports `belowMinSupported` and the
    Settings card warns that the build is unsupported while still offering the
    download. Leave it unset and the field is ABSENT from the manifest, which is
    the intended default — a release should not invent a floor. Nothing enforced
    this field before 2026-12-14: the generator emitted it, the client parsed it,
    and no code read it, so the warning could never appear.

    **The desktop manifest's `min_version` floor takes the same variable.**
    `release.yml` passes `vars.MIN_VERSION` to `generate-latest-json.mjs`, which
    normalizes the `v` prefix away before emitting `min_version` (the same
    normalization the Android generator applies). The client reads the floor
    from the plugin's `rawJson` (top-level `min_version` plus each platform's
    `min_version`, reduced to the lowest) and refuses the in-app install below
    it — a desktop build under the floor gets the website-download route
    instead. Keep the value numeric (`0.0.40`, not `v0.0.40`): the client's
    `knownVersion` rejects a non-numeric string, which would silently disable
    the block; the generator now strips the prefix, and the self-test pins it.
    On a merge, a per-platform `min_version` already in the manifest is carried
    forward when the incoming fragment states none, so re-emitting one platform
    no longer silently raises another platform's floor.

    **Both generators refuse a floor ABOVE the release version.** A
    `vars.MIN_VERSION` set higher than the tag (say `0.0.43` on a `v0.0.42`
    release) leaves every client — including the new release itself — below
    the compatibility gate, so the UI refuses the in-app install and sends
    everyone to the website instead. `generate-latest-json.mjs` and
    `generate-android-manifest.mjs` now throw on that input with the message
    naming the floor and the release version, instead of emitting a manifest
    that strands the fleet. A floor EQUAL to the release version is still
    accepted: that is the legitimate "this release is the new minimum" case.

    **A tablet keeps only the three newest pre-update backups.** Each install
    attempt takes a `VACUUM INTO` snapshot of the store database into the app
    cache before it hands off to the Android package installer, and every one of
    those files used to stay there forever — nothing pruned them. That was
    already a slow leak and got worse when a cancelled OS install started
    returning the card to a retryable state: each retry is another vault-sized
    file in app-private storage. `prepare_and_launch_update` now prunes to
    `PRE_UPDATE_BACKUP_RETENTION` (3) after it takes its own snapshot, so the
    recovery point for the build being replaced always survives. The snapshot carries no named API keys (ADR-87 D5): preparation strips them from the snapshot file whether this attempt wrote it or reuses one an older build left behind, and a strip failure deletes the snapshot and fails the update preparation closed, like a failed `VACUUM INTO`. Pruning is best
    effort: a snapshot that cannot be deleted is logged, never a failed update.

    Ordering is by the timestamp parsed out of the file name, not by the name
    and not by mtime. The name is `pre_update_<version>_<timestamp>.db`, so the
    version sorts before the timestamp: after an update to a new version, every
    older-version snapshot would rank ABOVE the one the current attempt just
    wrote, and a name comparison would delete the recovery point it was handed.
    mtime loses to the stamp because a copy, a restore or a stepped clock can
    move it, while the stamp is the writer's own record. A name whose stamp
    does not parse is not a snapshot this code wrote, so it is never deleted.
    A second preparation inside the same clock second collides with the snapshot the
    first attempt wrote, and `VACUUM INTO` refuses an existing destination. That
    collision is reused as `backupPath` ONLY when the file still opens read-only,
    passes `PRAGMA integrity_check` and carries a schema through
    `validate_candidate`; a zero-byte, truncated or garbage file at the same name
    is refused like any other failed backup rather than reported as a recovery point.

    **A refused range no longer wedges the tablet's download.** The APK download
    resumes from a `.part` file, and it used to treat everything but `200`/`206`
    as a hard failure while keeping that partial file. A `416 Range Not
    Satisfiable` — the partial is already at least as long as the server's copy,
    because an earlier attempt overshot or the APK was re-uploaded shorter —
    therefore failed identically on every retry, and the only way out was
    clearing the app's storage. `range_response_plan` now answers that status
    with "discard the partial and re-request without a Range header", because
    a 416 body is the server's error explanation and not the APK. The same
    function refuses
    a `206` to an unranged request, whose body is a fragment that would only
    fail later at the checksum, and keeps `404`/`5xx`/`403` as genuine failures
    rather than retrying them forever.

    **A tablet keeps one downloaded APK, not one per release.** The renderer
    names each download after the version and ABI it carries
    (`kasirmu-<version>-<abi>.apk`), so every release landed in the app cache
    under a new name and nothing removed the one before it — roughly 27 MB per
    arm64 APK and 105 MB for a universal build, held for the life of the
    install. Android reclaims app cache only under storage pressure, which on a
    till with a full local database is exactly the moment it must not. The
    download now deletes this module's superseded APKs once the new one is
    renamed into place. Deliberately on success only: a download that then
    fails has to leave the APK the operator already holds, because that file is
    the only thing they could sideload by hand. Pruning only ever touches names
    with this module's `kasirmu-` prefix, and never the `.part` file the current
    attempt is resuming.

    **The download name and the install path are confined to the updates
    directory.** `start_apk_download` filtered the renderer-supplied name to
    `[A-Za-z0-9._-]`, which left `.` and `..` intact: a name of `..` resolved to
    the cache directory itself, and a name without the `kasirmu-` prefix wrote a
    file the cache-bound rule would never retire. It now refuses any name that
    is not already a clean finished download name. `prepare_and_launch_update`
    accepted any existing path the renderer handed it and checked nothing else —
    it takes SETTINGS_EDIT and only the updater passes a path, but the command
    itself did not verify that. It now canonicalises both paths and requires the
    file to sit directly in `updates/` under a finished `kasirmu-*.apk` name, so
    a file outside the downloads directory, a foreign APK, a `.part` partial or a
    symlink pointing out of the directory is refused.

    **A download that stops mid-body now fails instead of hanging forever.** The
    manifest check has always had a ten-second ceiling, but the download client
    was built with `reqwest::Client::new()` and so had no timeout of any kind. A
    connection that completed its handshake and then went silent — the socket of
    a dropped Wi-Fi link that the kernel has not noticed yet, a proxy holding the
    response open, a server that died partway through the APK — left the stream
    read pending indefinitely. The command never returned, the tablet sat on the
    downloading step with a frozen progress bar, and the card offers no cancel
    control: the only escape was to kill the app. The client is now built with a
    thirty-second `read_timeout` and a fifteen-second `connect_timeout`.

    Two choices in that fix are deliberate. It is a **per-read** budget, not a
    whole-request one: a total timeout would abort a healthy 105 MB download on a
    slow till link, so each poll of the stream gets a fresh thirty seconds and
    progress is what refreshes it. And the partial file is **kept** when the read
    budget fires, so the retry resumes by `Range` instead of restarting the whole
    APK — the failure message names both byte counts (`Download stalled or failed
    after N of M bytes`) so it is distinguishable from a server that answered
    with an error.

    **A release with no build for this tablet no longer reads as "up to date".**
    The manifest names a newer version, but `decide_update` only sets
    `update_available` when an asset matches the device's own ABI — correctly,
    since there would be nothing to install. That left the tablet card on its
    green "Your application is up to date" branch for a device the release had
    left behind, which is the one sentence that stops an operator looking
    further. The result now carries `release_without_asset` (newer version AND
    no matching asset), and the card answers it with a warning and the website
    download link. Deliberately narrow: an OLDER manifest is not a missing
    build, and a current device is not missing one either — both are pinned by
    their own test, because dropping either half of the condition left the
    suite green until those cases existed.

    **A resumed tablet download no longer reports its own offset as the total.**
    A `206 Partial Content` response may omit `Content-Length` (chunked transfer,
    or a body reqwest decoded transparently from gzip), and the total was
    computed as `initial_offset + content_length.unwrap_or(0)`. With no
    length that is just the bytes already on disk, so the card showed 100% and
    zero seconds remaining before a single new byte arrived. The total now
    comes from the `Content-Range: bytes <start>-<end>/<total>` header when the
    response is a resumed 206, falling back to the old sum only when that header
    is absent or malformed; the rendered percentage is clamped at 100.

    A `206` that names a start other than the offset requested is refused after
    the partial is dropped: appending a fragment at the wrong position could
    only fail at the checksum, and the next attempt has no `Range` left to send.

    The release-time Docker
    images were dropped when `release.yml` was restored: backend images are built
    by Northflank (`dev-ci.yml#northflank-deploy`), and an inventory gate
    demanding a `.tar` that no job produces would fail every release.

    The build/sign/publish path cannot be verified without a real tag push, so
    treat the first release after any change to this workflow as a dry run. What
    IS verified automatically on every change to the release toolchain or the
    updater pubkey is `dev-ci.yml#release-readiness`, which proves the signatures
    this pipeline emits are accepted by the real Tauri client verifier.
    Verify the version gate locally first:
    `node scripts/check-release-version.mjs vX.Y.Z`.

   **Windows code signing — the free routes (see the first-release runbook §6):**

   - `UPDATER_CERT` (paid OV/EV cert) — classic signtool signing; one of
     the two Windows routes the G7.2 gate accepts (the other is SignPath).
   - **SignPath** (free public-trust signing for qualifying OSS projects) —
     the workflow uploads the Windows installers unsigned, submits them to
     `signpath/github-action-submit-signing-request@v3.0` (gated on the
     `SIGNPATH_API_TOKEN` secret + three `SIGNPATH_*` variables), and
     uploads the signed result. This is the route that removes SmartScreen
     "unknown publisher" for **end users** without buying a certificate.
     One-time onboarding (OSS application, org/project/signing policy,
     `<zip-file>` artifact config, GitHub App, secrets/vars): see
     [`signpath-onboarding.md`](./signpath-onboarding.md).
   - `scripts/dev-code-sign.ps1` — self-signed cert for **dev/CI machines**
     only (trust is local to the machine that installs the root).

   Shipped Tauri app exes (numeric-24 via `tauri-winres`) and
   `kasirmu-cloud.exe`, the `kasir` CLI (`crates/kasirmu-cli`, embed-resource
   build.rs), and the license-server Windows build (Go `rsrc_windows_amd64.syso`
   via go-winres, `//go:generate` in main.go) all embed an `asInvoker`
   manifest (numeric RT_MANIFEST type 24), so no UAC elevation prompt
   appears on launch or install. (The `license-server.exe` artifact itself is
   gitignored; the committed `.syso` guarantees any Windows `go build`
   carries the manifest.)
4. **Signed updater artifacts + manifest** — `bundle.createUpdaterArtifacts`
   is enabled, so the BUILD produces the updater payload for each platform and
   signs it with the key wrapped from the `UPDATER_PRIVATE_KEY` seed. The
   payload is what the client installs, not the installer: `kasir.mu.app.tar.gz`
   on macOS (one universal archive answering both `darwin-aarch64` and
   `darwin-x86_64`), and — under their own keys — the `.deb` and the `.msi`.
   Those two are not redundant: the plugin reads the bundle type patched into
   the running binary and asks for `linux-x86_64-deb` / `windows-x86_64-msi`
   **before** falling back to the plain key, so an install from either package
   form needs its own entry. Without it the .deb is handed the AppImage (which
   `install_deb` refuses on its format check, stranding that install) and the
   .msi is handed the NSIS .exe (which the plugin accepts, so it launches an
   installer of the wrong packaging kind over an MSI-owned installation).
   `release-publish` then
   assembles `latest.json` and `beta.json` from those `.sig` files, refusing
   any signature whose trusted comment names a different file or version, and
   verifies each against `tauri.conf.json::plugins.updater.pubkey` **before**
   publishing. The release workflow also runs
   `scripts/check-updater-compat.mjs`, an end-to-end compatibility check that
   feeds signatures through a Rust harness pinned to the exact
   `minisign-verify` version the real Tauri client resolves
   (`tauri-plugin-updater` 2.10.1 → `minisign-verify 0.2.5`), proving the
   emitted signatures are accepted by the real client verifier. The release is
   created as a draft and only published after the asset inventory check
   passes. Before flipping it, `release-publish` also waits (up to 30 minutes)
   for `android.yml` to attach the APK and `latest-android.json` and checks
   every URL in `latest-android.json` against the attached assets, so a failed
   Android job leaves the draft unpublished rather than stranding every tablet
   on a 404.
5. **Mobile** — `android.yml` (tag-triggered) uploads the APK and
   `latest-android.json` into the same GitHub Release via `gh release upload`,
   polling up to 30 minutes for `release.yml` to create the draft. iOS has no
   workflow: `ios.yml` is retired and an IPA is attached by hand.
6. **Announce** — publish the release notes (mirroring the new
   `CHANGELOG.md` section).

> **Note:** `cargo build --release` produces raw platform binaries only.
> Installers, code signing, and updater manifests come from the Tauri build
> step (`cargo tauri build`) and the release workflow — do not treat a raw
> binary as a shippable release artifact.

## Updater pubkey rotation

L-4 audit note: the Ed25519 pubkey for `tauri-plugin-updater` is currently
hardcoded in `tauri.conf.json::plugins.updater.pubkey`. The configuration
is sufficient for production but operators must know how to rotate the key
when the existing signing key is compromised or reaches end-of-life.

### When to rotate

- **Compromise** — the private signing key has been exposed, leaked, or
  exfiltrated (e.g. developer laptop loss). Rotate **immediately**; treat
  any artifact signed by the old key as untrusted.
- **Scheduled rotation** — every 24 months minimum, per the audit doc's
  recommendation for cryptographic-primitive supply-chain hygiene.
- **Algorithm rotation** — Tauri 2 currently uses Ed25519. If a future
  quantum-safe algorithm is adopted, the pubkey format and signing
  pipeline must be regenerated.

### How to rotate

1. **Generate a fresh signing keypair** using `cargo tauri signer generate`
   or `tauri signer generate -w ~/.tauri/oz-pos.key`. Save the **private**
   key in a secure secrets manager (not the repo).
2. **Encode the new public key** as the standard Tauri base64 string
   (one long line, no newlines).
3. **Edit `apps/desktop-tauri/tauri.conf.json`** and replace
   `plugins.updater.pubkey` with the new base64 string.
4. **Re-sign all release artifacts** for the next release — the new key
   cannot validate previously-signed artifacts, so clients installed
   via older releases must update through a Tauri-side delta or a fresh
   install.
5. **Document the rotation** in `CHANGELOG.md` under
   `### Security` with the old pubkey prefix (first 8 chars) and the new
   prefix so operators can audit.
6. **PR review** — the pubkey rotation change must be reviewed by at
   least two maintainers; the change is not a routine edit.

### Emergency revocation

If the private key is compromised mid-release:

1. **Publish an advisory** immediately via the incident-response channel.
   This repository has **no `SECURITY.md`** — the standing procedure and the
   on-call escalation path live in
   [`docs/security/INCIDENT_RESPONSE.md`](../../security/INCIDENT_RESPONSE.md),
   whose Security Lead row names the contact address. (The earlier text here
   pointed at a root `SECURITY.md`; that file does not exist at any path in
   the tree, so a reader following it landed nowhere.)
2. **Revoke at the update endpoint** — if the manifest endpoint is under
   operator control, take it offline. Existing client installations
   will fail to update, which is correct (better than running
   compromised artifacts).
3. **Coordinate a forced re-install** with every known downstream
   operator.

## Rollback / downgrade (RELEASE-08)

Rollback is manual but the assets needed for it are always preserved:

1. **Every tagged release is immutable.** GitHub Releases keep all historical
   installers + their `latest.json`/`beta.json` assets, so an old client can
   always be pointed at a previous version's tag-specific manifest
   (`https://github.com/<owner>/<repo>/releases/download/v<old>/latest.json`).
2. **To roll back a store fleet:** reinstall the previous version's installer
   on each terminal. A Tauri updater cannot auto-downgrade — the updater only
   serves versions newer than the installed one, so a downgrade is a manual
   reinstall by design.
3. **Verify before rollout:** install the previous installer on a test
   terminal, confirm `vX.Y.Z` in Settings → About, complete a sale, and
   confirm sync/offline behaviour — then proceed to production terminals.
4. **Never delete old release assets** (e.g. during a cleanup) while any
   terminal still runs a version older than the latest release, or the
   updater endpoint breaks for those terminals.

## Pre-release checklist

See [`docs/records/releases/checklist.md`](./checklist.md) and
[`docs/records/releases/mobile-checklist.md`](./mobile-checklist.md) for the
operational pre-release checks. Both are referenced from
`scripts/release.sh`.

> last audited 21-12-26 by docs-auditor
