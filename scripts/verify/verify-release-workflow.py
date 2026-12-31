#!/usr/bin/env python3
r"""
scripts/verify/verify-release-workflow.py — Statically validate .github/workflows/release.yml.

WHY
===

`release.yml` was renamed to `release.yml.bak` by 23c96330 with an empty commit
message, and nothing noticed that pushing a `v*` tag had stopped producing
installers (R36-11). A workflow that never runs cannot report its own breakage,
so it accumulates errors that only surface at the moment of a real release --
which is the worst possible time to discover them.

This script closes that gap for the parts that are checkable WITHOUT a tag, a
signing key, or a macOS/Windows runner:

  1. the file parses, and parses as a GitHub workflow with a `v*` tag trigger
  2. every `uses:` action is pinned to a full 40-hex commit SHA (CICD-05), and
     that name@sha pair appears in another workflow in this repo (retired
     copies under .github/workflows/attic/ count) -- so a typo'd
     or fabricated commit is a finding rather than a tag-time failure
  3. every `scripts/...` and `ops/install/...` path it invokes exists
  4. no residue from the docker matrix targets that were cut when this was
     restored desktop-only: a leftover `if: matrix.target == 'docker-cloud'`
     guard is dead weight, and an inventory gate demanding a `.tar` no job
     builds would fail every release
  5. the release asset inventory only demands extensions some matrix entry can
     actually produce
  6. a missing UPDATER_PRIVATE_KEY still hard-fails. This is the one that
     matters most: an UNSIGNED updater manifest is worse than no release at all,
     because every client rejects it and the failure appears on a customer's
     machine rather than in CI. Checking that the secret is merely *mentioned*
     passed a mutation that turned the guard into `exit 0`, so the guard's
     branch is required to contain `exit 1`.
  7. job ordering (publish needs build needs validate) and least privilege
     (repo-wide `contents: read`; writes confined to release-publish)

WHAT THIS DOES NOT PROVE
========================

That a real tagged build produces working installers. That needs the actual
runners and key material. The complementary automated proof is
`dev-ci.yml#release-readiness`, which runs `scripts/checks/check-updater-compat.mjs` --
that builds a Rust harness pinned to the minisign-verify version the real Tauri
updater client uses and proves signatures from `generate-latest-json.mjs`
verify, and that a tampered installer is rejected.

Usage:
    python3 scripts/verify/verify-release-workflow.py            # validate
    python3 scripts/verify/verify-release-workflow.py --self-test # prove the checks bite
"""

from __future__ import annotations

import io
import os
import re
import shutil
import subprocess
import sys
import tempfile
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

try:
    import yaml
except ImportError:  # pragma: no cover
    print("FAIL: PyYAML is required (pip install pyyaml)")
    sys.exit(2)

ROOT = Path(__file__).resolve().parents[2]

#: Where fixture trees are written when the host sets a temp variable (a confined
#: host denies its default temp); unset leaves tempfile's own default in force.
#: NEVER point these at a directory inside the checkout. A temp root under this
#: repository makes a fixture a subdirectory OF it, so a subprocess or a
#: `git -C <fixture> ls-files` answers for this checkout instead of refusing, and
#: a rung that grades resolution silently grades the real tree. This ladder leaves
#: no repository-shaped evidence for a fixture to inherit, but the rule is stated
#: for everyone who adds a rung, not only for the rungs that exist today.
TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root this file's fixtures go under (None = system default), created."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root
WF = ROOT / ".github" / "workflows" / "release.yml"
ANDROID_WF = ROOT / ".github" / "workflows" / "android.yml"


#: The macOS updater payload is a `<app>.tar.gz`, and saying so in the workflow
#: is correct, not docker residue. The `.tar` rule exists to catch leftovers from
#: the docker matrix targets that were cut when this workflow went desktop-only;
#: an updater archive is the one live `.tar`-shaped path this file legitimately
#: names, because the client downloads exactly that file.
#:
#: A blanket exemption would be a hole (`foo.tar.gz` is not necessarily an updater
#: payload), so the exemption is narrow: only an archive whose name ends in
#: `/bundle/macos/` -- the macOS bundler's own output directory, which no docker
#: target ever wrote to -- plus the CLI archive this workflow packages itself
#: (`$NAME.tar.gz`, `kasir-*.tar.gz`), which is not a docker artifact either.
# The same archive is named again in the attestation step as the STAGED copy
# under release-assets/ (`release-assets/*.app.tar.gz`). That is not a docker
# residue either, so the exemption covers the two exact spellings.
#
# The publish job resolves the payload from the DOWNLOADED artifacts with a
# name-based find (`find artifacts -type f -name '*.app.tar.gz'` and its
# `.sig` sibling) because upload-artifact roots those entries at `macos/`.
# Those three find expressions are the third spelling, matched whole so the
# rule cannot be widened by accident.
_UPDATER_ARCHIVE_RE = re.compile(
    r"[^\s'\"]*/bundle/macos/[^\s'\"]*\.app\.tar\.gz"
    r"|release-assets/\*\.app\.tar\.gz"
    r"|(?:\$\(|< ?\()find artifacts -type f -name '\*\.app\.tar\.gz(?:\.sig)?'[^)]*\)"
    # The internal CLI archive is the second legitimate `.tar.gz`:
    # cli-package builds `kasir-<version>-<target>.tar.gz` plus its sidecar
    # SHA-256 as an internal workflow artifact (ADR-79 D-CLI: never a
    # published release asset). Only the build/package spellings this workflow
    # emits are exempt (the inventory names each target, e.g.
    # `kasir-*-linux-x86_64.tar.gz`); any other `.tar` still fails the rule.
    r"|\$NAME\.tar\.gz"
    r"|kasir-[^\s'\"]*\.tar\.gz")


def strip_updater_archive(line: str) -> str:
    """Drop macOS updater-archive paths so the `.tar` residue rule can still bite.

    Returns the line with every `.../bundle/macos/*.app.tar.gz` path, the staged
    `release-assets/*.app.tar.gz` glob, and the publish job's two name-based
    `find artifacts ... '*.app.tar.gz'` expressions removed. Everything else --
    including any other `.tar` spelling, and including a `.tar.gz` this
    workflow has no business naming -- survives and is graded.
    """
    return _UPDATER_ARCHIVE_RE.sub("", line)


def _validate_action_pins(text: str, base: Path, problems: list[str]) -> None:
    # ── Action pins ───────────────────────────────────────────────────
    known: set[tuple[str, str]] = set()
    # Retired workflows moved to attic/ (P4) still count as cross-references:
    # a pin appearing only in a retired copy is weak evidence but not a typo
    # invented out of thin air, which is what this check exists to catch.
    workflow_dir = base / ".github" / "workflows"
    here = workflow_dir / "release.yml"
    for p in sorted(workflow_dir.glob("*")) + sorted(workflow_dir.glob("attic/*")):
        if p == here or not p.is_file():
            continue
        with io.open(p, encoding="utf-8", errors="replace") as fh:
            other = fh.read()
        known.update(re.findall(r"([A-Za-z0-9_.\-/]+)@([0-9a-f]{40})", other))

    # Actions bumped by Dependabot PRs may introduce new version SHAs for
    # actions unique to release.yml (such as signpath, upload/download-artifact,
    # attest-build-provenance). The author is the authoritative signal: the
    # group bump that carried signpath v3.3 + download-artifact v8.0.2 has a
    # build(deps): subject, so a chore(deps) subject grep alone missed it and
    # both pins read as fabricated. Subject greps stay for squash merges that
    # lose the dependabot author.
    try:
        git = shutil.which("git")
        if git is None:
            raise OSError("git not found on PATH")
        log_out = subprocess.run(
            [git, "log", "--author=dependabot", "--grep=dependabot",
             "--grep=chore(deps)", "--grep=build(deps)", "-n", "20", "-p",
             "--", ".github/workflows"],
            capture_output=True,
            text=True,
            cwd=str(base),
            check=False,
        ).stdout
        known.update(re.findall(r"([A-Za-z0-9_.\-/]+)@([0-9a-f]{40})", log_out))
    except Exception:
        pass

    for owner, sha in re.findall(r"uses:\s*([^\s#]+?)@([^\s#]+)", text):
        if not re.fullmatch(r"[0-9a-f]{40}", sha):
            problems.append(
                f"action {owner} is pinned to '{sha}', not a full commit SHA")
        elif (owner, sha) not in known:
            problems.append(
                f"action {owner}@{sha[:12]} appears in no other workflow -- "
                f"unverifiable pin (typo or fabricated SHA?)")


def _validate_referenced_paths(text: str, base: Path, problems: list[str]) -> None:
    # ── Referenced paths ──────────────────────────────────────────────
    # Each pattern is root-anchored with a lookbehind: without it, the unanchored
    # `install/...` pattern matched the TAIL of `ops/install/...` (P3 moved
    # install/ → ops/install/) and reported the workflow's real installer copies
    # as missing root paths. `(?:ops/)?` keeps both spellings checkable, and the
    # lookbehind stops a path component from claiming a shorter match mid-path.
    for pat in (r"(?<![\w./-])scripts/[A-Za-z0-9_.\-/]+",
                r"(?<![\w./-])(?:ops/)?install/[A-Za-z0-9_./\-]+",
                r"(?<![\w./-])apps/[A-Za-z0-9_.\-/]+\.json"):
        for ref in sorted(set(re.findall(pat, text))):
            if not (base / ref).exists():
                problems.append(f"referenced path missing: {ref}")


def _validate_docker_residue(text: str, problems: list[str]) -> None:
    # ── Docker residue ────────────────────────────────────────────────
    # `\.tar\b` rather than `.tar`: the bare substring also matches
    # `matrix.target`, which produced five false positives on the first run.
    for tok in ("docker", "trivy", "oz-pos-cloud", "oz-pos-license"):
        hits = [i + 1 for i, l in enumerate(text.splitlines())
                if tok in l.lower() and not l.lstrip().startswith("#")]
        if hits:
            problems.append(
                f"stale docker-era reference '{tok}' on live line(s) {hits[:5]}")
    tar_hits = [i + 1 for i, l in enumerate(text.splitlines())
                if re.search(r"\.tar\b", strip_updater_archive(l))
                and not l.lstrip().startswith("#")]
    if tar_hits:
        problems.append(
            f"stale docker-era reference '.tar' on live line(s) {tar_hits[:5]}")


def _validate_universal_target(text: str, problems: list[str]) -> None:
    # ── cargo's nonexistent universal target ─────────────────────────
    # rustc has no `universal-apple-darwin` target ("could not find
    # specification"); Tauri's CLI fakes it with lipo and the release job must
    # do the same. This was live until 2026-12-25: the macos-universal leg
    # passed `--target universal-apple-darwin` to plain cargo and could never
    # have produced an artifact. A comment naming the target is fine; a cargo
    # invocation is not.
    for i, line in enumerate(text.splitlines(), 1):
        if line.lstrip().startswith("#"):
            continue
        if re.search(r"cargo\s+build\b.*--target\s+[\"']?universal-apple-darwin", line):
            problems.append(
                f"line {i}: cargo has no universal-apple-darwin target -- "
                "build the aarch64 and x86_64 slices, then lipo them")


def _validate_inventory_vs_matrix(text: str, jobs: dict, problems: list[str]) -> None:
    # ── Inventory vs matrix ───────────────────────────────────────────
    matrix_ext: set[str] = set()
    for entry in (jobs.get("release-build", {})
                  .get("strategy", {}).get("matrix", {}).get("include", []) or []):
        for e in str(entry.get("bundle_ext", "")).split():
            matrix_ext.add(e)
    # Two `for ext in` loops exist: the per-target bundle check (whose list is a
    # `${{ matrix.bundle_ext }}` expression) and the final release inventory
    # (literal). Only the literal one can demand an artifact nothing builds.
    loops = re.findall(r"for ext in ([^;]+); do", text)
    literal = [l for l in loops if "${{" not in l]
    if not literal:
        problems.append("could not locate the literal release asset inventory loop")
    elif matrix_ext:
        unmakable = sorted(set(literal[0].split()) - matrix_ext)
        if unmakable:
            problems.append(
                f"inventory gate requires {unmakable} but no matrix target builds "
                f"them (matrix produces {sorted(matrix_ext)}) -- every release "
                f"would fail")


def _validate_installer_keys(text: str, jobs: dict, problems: list[str]) -> dict:
    # ── Every bundle a client can be INSTALLED FROM needs its own key ──
    #
    # The updater picks its manifest key from the bundle the RUNNING binary was
    # built into -- tauri-bundler patches __TAURI_BUNDLE_TYPE into the
    # executable, and BundleType::Deb/Deb/Rpm map to Installer::Deb/Rpm whose
    # `name()` is "deb"/"rpm". get_urls then tries `{os}-{arch}-{installer}`
    # FIRST and only falls back to `{os}-{arch}`. So a matrix that builds a
    # .deb produces clients that ask for `linux-x86_64-deb`, and a manifest that
    # only carries the AppImage key hands them the AppImage payload, which
    # install_deb rejects on its is_deb format check. That is a permanent
    # no-self-update state for every .deb install, reported to the operator as a
    # generic install failure -- so the key's presence is graded here rather
    # than left to whoever next edits the emit block.
    #
    # Only the instalments that DIFFER from the default key are required: the
    # plugin's second attempt is `{os}-{arch}`, which the base entries cover.
    # bundle -> (platform prefix, why the fallback payload cannot be installed)
    # The two kinds whose fallback entry is a payload of the WRONG FORMAT.
    # AppImage and NSIS are deliberately absent: their fallback IS their own
    # payload (`linux-x86_64` / `windows-x86_64`), so the fallback installs
    # correctly and no extra key is owed.
    INSTALLER_SUFFIX_BUNDLES = {
        "deb": ("linux", "install_deb rejects it on infer::archive::is_deb and "
                         "the .deb install never updates"),
        "msi": ("windows", "extract_exe accepts it, so msiexec never runs and an "
                           "NSIS installer is launched over an MSI-owned install"),
    }
    for entry in (jobs.get("release-build", {})
                  .get("strategy", {}).get("matrix", {}).get("include", []) or []):
        built = {b.strip().lower() for b in str(entry.get("bundles", "")).split(",")}
        for bundle, (prefix, consequence) in INSTALLER_SUFFIX_BUNDLES.items():
            if bundle not in built:
                continue
            key_pat = re.compile(
                r"\bemit\s+[\"']?" + prefix + r"-[a-z0-9_]+-" + bundle + r"\b")
            if not key_pat.search(text):
                problems.append(
                    f"the {entry.get('target', '?')} matrix target builds a "
                    f".{bundle}, so its clients ask the updater for the "
                    f"{prefix}-<arch>-{bundle} manifest key first -- but "
                    f"release.yml never emits that key, so such an install falls "
                    f"back to the other payload and {consequence}")
    return INSTALLER_SUFFIX_BUNDLES


def _validate_installer_key_fired(text: str, jobs: dict, INSTALLER_SUFFIX_BUNDLES: dict, problems: list[str]) -> None:
    # ── An emitted key must prove it FIRED, not just that the line exists ──
    #
    # Every installer-suffix emit is wrapped in `[ -n "$..._SIG" ]`, so a build
    # whose bundler stopped signing one package type publishes a manifest that
    # simply omits that client's key -- silently. The rule above grades the
    # STATEMENT and is satisfied by a line that can never run. What catches the
    # real failure is the run-time comparison of the artifacts that were built
    # against the keys that were emitted; require that comparison to exist and
    # to fail hard, since a warning leaves the manifest short of the key anyway.
    builds_suffix_bundle = any(
        bundle in {b.strip().lower()
                   for b in str(entry.get("bundles", "")).split(",")}
        for entry in (jobs.get("release-build", {})
                      .get("strategy", {}).get("matrix", {}).get("include", []) or [])
        for bundle in INSTALLER_SUFFIX_BUNDLES)
    guard_start = text.find('for pair in "deb:linux-x86_64-deb"')
    guard_end = text.find("done", guard_start) if guard_start >= 0 else -1
    runtime_guard = (text[guard_start:guard_end + 4]
                     if guard_start >= 0 and guard_end >= 0 else None)
    if runtime_guard is None and builds_suffix_bundle:
        problems.append(
            "release.yml emits the installer-suffix manifest keys behind "
            "non-empty checks, so a signature that never arrived is skipped "
            "instead of failing the release -- and latest.json then has no key "
            "for those clients, which is the whole bug the keys exist to "
            "prevent. Nothing compares the built artifacts against the emitted "
            "keys")
    elif runtime_guard is not None and "exit 1" not in runtime_guard:
        problems.append(
            "the artifacts-versus-emitted-keys check in release.yml does not "
            "exit 1, so a missing signature only warns and the manifest "
            "publishes without that client's key")
    elif runtime_guard is not None and not re.search(
            r'\n\s*if \[ -n "\$\(find artifacts -type f -name "\*\.\$bundle"',
            runtime_guard):
        problems.append(
            "the artifacts-versus-emitted-keys check in release.yml no longer "
            "gates on a .$bundle actually being in artifacts/, so every "
            "iteration is skipped and the emits stay unverified")


def _validate_signing_fatal(text: str, problems: list[str]) -> None:
    # ── Signing must stay fatal, and must happen where the build happens ──
    #
    # Two separate facts, graded separately, because they now live in two places:
    #
    #   (a) SOMETHING hard-fails when the key is absent. An unsigned updater
    #       artifact is worse than no release: every client rejects it and the
    #       failure surfaces on a customer's machine. Merely *mentioning* the
    #       secret passed a mutation that rewrote the guard to `exit 0`, so the
    #       guard's own branch is required to contain `exit 1`.
    #
    #   (b) The key reaches the BUILD. With `createUpdaterArtifacts: true` the
    #       bundler signs during the build and hard-fails without the key, so a
    #       guard that only lives in a later publish job would let the build die
    #       with a confusing error -- or, worse, a future edit could move signing
    #       back into publish and silently reintroduce the bug this whole change
    #       fixes (signing the DMG instead of the .app archive).
    guards = list(re.finditer(
        r'if \[ -z "\$(?:\{UPDATER_PRIVATE_KEY(?::-)?\}|UPDATER_PRIVATE_KEY)" \]; then(.*?)fi', text, re.S))
    if "UPDATER_PRIVATE_KEY" not in text:
        problems.append(
            "UPDATER_PRIVATE_KEY no longer referenced -- nothing proves the "
            "updater artifacts are signed")
    elif not guards:
        problems.append(
            "the UPDATER_PRIVATE_KEY absence guard was restructured or "
            "removed, so nothing proves a missing key still fails the release")
    else:
        for guard in guards:
            if "exit 1" not in guard.group(1):
                problems.append(
                    "a missing-UPDATER_PRIVATE_KEY branch does not `exit 1` -- an "
                    "UNSIGNED updater artifact would be produced silently")
        # (b) The build job must be one of the guard's owners.
        build_start = text.find("  release-build:")
        publish_start = text.find("  release-publish:")
        if build_start != -1 and publish_start > build_start:
            build_block = text[build_start:publish_start]
            if not any(
                build_start <= guard.start() < publish_start for guard in guards
            ):
                problems.append(
                    "the UPDATER_PRIVATE_KEY guard is not in release-build -- the "
                    "build signs the updater payload, so the key must be present "
                    "there, not only in a later job")


def _validate_pilot_signing_gate(text: str, problems: list[str]) -> None:
    # ── G7.2 pilot signing gate must stay fail-closed (ADR-79) ───────
    # A v* tag is a pilot build: signed+notarized Windows/macOS or no
    # build. The gate lives in release-validate so a missing secret
    # costs one job; softening its exit, dropping a route check, or
    # moving it after the build re-opens unsigned pilot installers.
    gate = re.search(
        r"- name: Pilot signing gate \(G7\.2\)\n(.*?)\n      - name: Install Rust toolchain",
        text, re.S)
    if not gate:
        problems.append(
            "release-validate has no Pilot signing gate (G7.2) step -- a v* "
            "tag could build unsigned Windows/macOS pilot installers")
    else:
        body = gate.group(1)
        for need, why in (
            ("UPDATER_CERT", "Windows Authenticode route"),
            ("SIGNPATH_API_TOKEN", "Windows SignPath route"),
            ("APPLE_SIGNING_IDENTITY", "macOS Developer ID identity"),
            ("APPLE_CERTIFICATE", "macOS Developer ID certificate"),
            ("APPLE_API_KEY", "notarization API-key route"),
            ("APPLE_TEAM_ID: ${{", "notarization Apple-ID route"),
        ):
            if need not in body:
                problems.append(
                    f"the G7.2 pilot signing gate no longer checks {need} "
                    f"({why}) -- that route could be absent and the tag "
                    "would still build")
        if "exit 1" not in body:
            problems.append(
                "the G7.2 pilot signing gate does not exit 1 on missing "
                "credentials -- unsigned pilot installers would ship "
                "behind a warning")
        validate_at = text.find("  release-validate:")
        build_at = text.find("  release-build:")
        if not (validate_at <= gate.start() < build_at):
            problems.append(
                "the G7.2 pilot signing gate is not in release-validate -- "
                "it must refuse the tag before any matrix build starts")


def _validate_manifest_urls(text: str, problems: list[str]) -> None:
    # ── Every manifest URL must name an ATTACHED asset ────────────────
    #
    # The inventory gate above proves an .exe / .AppImage / .app archive
    # exists; it says nothing about whether the exact FILENAME latest.json
    # points at exists. One mismatch is a silent 404 for every client on that
    # platform, and the client's only report is a failed update nobody sees --
    # the macOS defect this release path was reworked to remove (the manifest
    # named a DMG the plugin cannot install). Grading only the staging
    # directory would miss it, so the check is required to read the ATTACHED
    # list the publish job already fetched.
    # Structural, not a substring test: the first draft only looked for the temp
    # file's NAME, and a fixture that deleted the whole read loop still carried
    # it in the line that writes the file -- so the rule passed a workflow with
    # no cross-check at all. Grading the loop's BODY is what actually holds.
    cross = re.search(
        r"while IFS= read -r name; do(.*?)done < /tmp/manifest-payloads\.txt",
        text, re.S)
    if not cross:
        problems.append(
            "release.yml no longer cross-checks latest.json's payload URLs "
            "against the attached release assets -- a manifest naming an "
            "unattached file 404s every client on that platform, silently")
    elif "exit 1" not in cross.group(1):
        problems.append(
            "the latest.json/asset cross-check no longer fails on a missing "
            "asset -- it must exit non-zero, not warn")


def _validate_android_wait(text: str, problems: list[str]) -> None:
    # ── Android assets must be attached before the draft is published ──
    #
    # The desktop inventory above never names Android files, so without this
    # wait the draft can be flipped to published before android.yml uploads
    # latest-android.json + the APK. Every tablet's check then 404s on
    # releases/latest/download/latest-android.json until the upload lands -- or
    # forever when the Android job failed. The publish step must (a) wait for
    # BOTH files with a bounded poll and hard-fail when they never arrive, and
    # (b) verify every URL in latest-android.json names an attached asset,
    # exactly as the desktop manifest cross-check above.
    android_wait = re.search(
        r"for attempt in \$\(seq 1 (\d+)\); do(.*?)done", text, re.S)
    if not android_wait:
        problems.append(
            "release.yml no longer waits for android.yml's APK and "
            "latest-android.json before publishing the draft -- the release "
            "can flip public while every tablet still gets a 404 on its manifest")
    else:
        _attempts = int(android_wait.group(1))
        _body = android_wait.group(2)
        if _attempts < 90:
            problems.append(
                f"the Android-asset wait polls only {_attempts} times (want >= 90 "
                "at 20s = 30 min) -- a slow Android build would be abandoned early")
        elif "latest-android.json" not in _body or ".apk" not in _body:
            problems.append(
                "the Android-asset wait does not look for BOTH latest-android.json "
                "and the .apk -- waiting for one alone still publishes a manifest "
                "naming an unattached APK")
        elif "sleep 20" not in _body or "seq 1" not in android_wait.group(0):
            problems.append(
                "the Android-asset wait no longer sleeps between attempts -- the "
                "bounded poll would burn through its attempts immediately")
    if not re.search(
            r'\[\s*"\$android_attached"\s*-eq\s*1\s*\]\s*\|\|\s*\{[^}]*exit 1',
            text):
        problems.append(
            "the Android-asset wait does not hard-fail when the APK and "
            "latest-android.json never arrive -- the draft would publish anyway")


def _validate_android_crosscheck(text: str, problems: list[str]) -> None:
    # Structural, like the desktop cross-check: locate the read loop that feeds
    # from /tmp/android-payloads.txt and grade its BODY, so deleting the loop
    # cannot pass by leaving the file NAME behind in the line that writes it.
    # The desktop loop also starts `while IFS= read -r name; do`, so pin the
    # search to the LAST such loop before the android file -- a plain non-greedy
    # regex from the first occurrence would swallow the desktop loop and its
    # `exit 1` into the Android body, passing a softened android check.
    android_done = text.find("done < /tmp/android-payloads.txt")
    android_while = (text.rfind("while IFS= read -r name; do", 0, android_done)
                     if android_done >= 0 else -1)
    android_body = (text[android_while:android_done]
                    if android_while >= 0 else "")
    if android_done < 0 or android_while < 0:
        problems.append(
            "release.yml no longer cross-checks latest-android.json's APK URLs "
            "against the attached release assets -- a manifest naming an "
            "unattached APK 404s every tablet, silently")
    elif "exit 1" not in android_body:
        problems.append(
            "the latest-android.json/asset cross-check no longer fails on a "
            "missing asset -- it must exit non-zero, not warn")
    flip = text.find('gh release edit "$TAG" --draft=false')
    if flip < 0:
        problems.append("release.yml no longer flips the draft to published")
    elif android_done >= 0 and android_done > flip:
        problems.append(
            "the latest-android.json/asset cross-check runs AFTER the draft is "
            "published -- publishing before the gate proves nothing")


def _validate_android_assets(text: str, problems: list[str]) -> None:
    _validate_android_wait(text, problems)
    _validate_android_crosscheck(text, problems)


def _validate_attestation(jobs: dict, problems: list[str]) -> None:
    # ── Attestation must cover every published asset class ─────────────
    #
    # The publish job creates a provenance attestation for the release
    # artifacts. But `subject-path` is a hand-maintained glob list, so a newly
    # added artifact (the macOS updater payload `*.app.tar.gz`) is easy to
    # leave out while the comment claims every asset is covered. A missing
    # subject ships an unattested file, so the attestation step is graded
    # whenever it exists: the macOS payload and SHA256SUMS.txt must both be in
    # subject-path.
    attest_paths = []
    for step in (jobs.get("release-publish", {}).get("steps") or []):
        uses = str(step.get("uses", ""))
        if "attest-build-provenance" not in uses:
            continue
        blob = (step.get("with") or {}).get("subject-path") or ""
        attest_paths.append(str(blob))
    if attest_paths:
        for label, needed in (("macOS updater payload", "release-assets/*.app.tar.gz"),
                              ("SHA256SUMS.txt", "release-assets/SHA256SUMS.txt")):
            if not any(needed in paths for paths in attest_paths):
                problems.append(
                    f"the attestation step omits the {label} ({needed}) from "
                    "subject-path -- provenance would not cover every "
                    "published asset class")


def _validate_release_test_net(jobs: dict, problems: list[str]) -> list:
    # ── The release test net must be runnable on a bare runner ────────
    #
    # v0.0.42's tag run failed every desktop leg here. Two independent mistakes
    # had shipped: (a) "Run tests (desktop targets)" passed --all-features, which
    # enables every crate's pg-tests feature, and those arms PANIC when
    # OZ_TEST_PG_URL is unreachable -- release runners declare no Postgres
    # service (the PG suite is dev-ci.yml's cargo-nextest job, which does);
    # (b) the Linux system-deps step sat BELOW the test step, so the first
    # compile of libudev-sys died on a missing libudev.pc. Both are graded here
    # because neither is visible until a tag is cut.
    build_steps = list((jobs.get("release-build", {}).get("steps") or []))
    step_names = [str(s.get("name", "")) for s in build_steps]
    if "Run tests (desktop targets)" not in step_names:
        problems.append(
            "release-build no longer carries the 'Run tests (desktop targets)' "
            "safety net -- the release commit would ship untested")
    else:
        test_step = build_steps[step_names.index("Run tests (desktop targets)")]
        run_text = str(test_step.get("run", ""))
        if "--all-features" in run_text:
            problems.append(
                "the release test step passes --all-features: that enables "
                "pg-tests on runners with no Postgres service, where the PG "
                "arms panic instead of skipping (the dev-ci cargo-nextest job "
                "owns that suite)")
        for must_exclude in ("--exclude kasirmu-app", "--exclude kasirmu-mobile"):
            if must_exclude not in run_text:
                problems.append(
                    f"the release test step lost '{must_exclude}' -- the shell "
                    "crates are not part of the release test net")
        linux_dep = [i for i, n in enumerate(step_names)
                     if n == "Install system deps (Linux)"]
        if not linux_dep:
            problems.append(
                "release-build no longer installs the Linux system deps -- the "
                "release test step would fail on libudev.pc")
        elif linux_dep[0] > step_names.index("Run tests (desktop targets)"):
            problems.append(
                "the Linux system-deps step sits AFTER the release test step -- "
                "the test compile would fail on a missing libudev.pc before the "
                "deps are installed")
        elif "Linux" not in str(build_steps[linux_dep[0]].get("if", "")):
            problems.append(
                "the Linux system-deps step is no longer gated on Linux -- other "
                "runners would try apt-get")
    return build_steps


def _validate_macos_signing(build_steps: list, problems: list[str]) -> None:
    # ── macOS signing: optional, fail-closed, secrets scoped to build ──
    #
    # Tauri's keychain() checks var_os("APPLE_CERTIFICATE"), which is Some("")
    # for an empty Actions secret -- an empty secret in the build step's env
    # would make the bundler try to import an empty certificate and fail.
    # Wave 2 moved the secrets out of job-wide GITHUB_ENV into the build
    # step's env, with the build unsetting empty APPLE_* values before
    # invoking tauri; the configure step validates and materialises the
    # .p8, exporting only its path. This rule pins both halves: configure
    # must not export secrets through GITHUB_ENV, and the build must unset
    # empties.
    signing_steps = [s for s in build_steps
                     if str(s.get("name", "")) == "Configure macOS code signing"]
    if not signing_steps:
        problems.append(
            "release-build lost the 'Configure macOS code signing' step -- the "
            "Apple secrets would either be unused or reach the build raw")
    else:
        sign_step = signing_steps[0]
        if "desktop-macos" not in str(sign_step.get("if", "")):
            problems.append(
                "the macOS signing step is no longer gated on the desktop-macos "
                "target")
        sign_run = str(sign_step.get("run", ""))
        if "APPLE_API_KEY_PATH" not in sign_run or "GITHUB_ENV" not in sign_run:
            problems.append(
                "the macOS signing step does not export the .p8 path "
                "(APPLE_API_KEY_PATH) through GITHUB_ENV")
        if 'if [ -z "${APPLE_CERTIFICATE:-}" ] && [ -z "${APPLE_SIGNING_IDENTITY:-}" ]; then' not in sign_run:
            problems.append(
                "the macOS signing step lost its 'no Apple secrets' branch")
        no_secret_guard = re.search(
            r'if \[ -z "\$\{APPLE_CERTIFICATE:-\}" \] && \[ -z "\$\{APPLE_SIGNING_IDENTITY:-\}" \]; then(.*?)exit 0',
            sign_run, re.S)
        if not no_secret_guard:
            problems.append(
                "the unconfigured macOS path must exit 0 -- otherwise every "
                "release without Apple secrets fails at the signing step")
        if sign_run.count("exit 1") < 2:
            problems.append(
                "the macOS signing step must fail closed (exit 1) on partial "
                "signing or notarization credentials")
        _validate_macos_build_env(build_steps, problems)


def _validate_macos_build_env(build_steps: list, problems: list[str]) -> None:
    build_lm = [s for s in build_steps
                if str(s.get("name", "")) == "Build desktop installers (Linux/macOS)"]
    if build_lm:
        env = build_lm[0].get("env") or {}
        run = str(build_lm[0].get("run", ""))
        if any(str(k).startswith("APPLE_") for k in env) and "unset" not in run:
            problems.append(
                "the macOS build step carries APPLE_* in its step env "
                "without unsetting empty values -- an empty secret is "
                "Some(\"\") to tauri's var_os and would import an "
                "empty certificate")


def _validate_signpath_resign(build_steps: list, problems: list[str]) -> None:
    # ── Windows SignPath re-signs the installer, so the updater .sig must be
    #    produced AFTER it ────────────────────────────────────────────────
    #
    # tauri-cli signs the updater payload from the UNSIGNED NSIS .exe / MSI
    # during the build. SignPath then Authenticode-signs that same file, which
    # rewrites its bytes (the certificate is embedded in the PE/MSI container),
    # so the minisign signature produced before SignPath no longer verifies
    # against the signed installer. Left alone, the release either fails the
    # publish signature check or ships the signed installer with a stale .sig.
    # The workflow must re-sign the signed installers with tauri's own signer
    # (carrying --app-version, as the build's signing does) before uploading
    # them. This rule grades that ordering because it cannot be exercised
    # without a real SignPath token and Windows runner.
    signpath_idx = next(
        (i for i, s in enumerate(build_steps)
         if str(s.get("name", "")).startswith("Sign installers with SignPath")),
        None)
    if signpath_idx is not None:
        later = build_steps[signpath_idx + 1:]
        resign_steps = [s for s in later
                        if "cargo tauri signer sign" in str(s.get("run", ""))]
        if not resign_steps:
            problems.append(
                "release.yml has no step that re-signs the updater payload after "
                "SignPath: SignPath rewrites the .exe/.msi bytes, so the minisign "
                ".sig tauri produced over the unsigned payload no longer verifies")
        else:
            resign = resign_steps[0]
            if "steps.signpath.outcome == 'success'" not in str(resign.get("if", "")):
                problems.append(
                    "the post-SignPath re-sign step is not gated on "
                    "steps.signpath.outcome == 'success' -- it would run without "
                    "signed installers or skip when SignPath actually signed")
            resign_run = str(resign.get("run", ""))
            if "--app-version" not in resign_run:
                problems.append(
                    "the post-SignPath re-sign step does not pass --app-version: "
                    "the rebuilt signature would lose the version binding the "
                    "build's original signature carried")
            upload_signed = next(
                (i for i, s in enumerate(build_steps)
                 if str(s.get("name", "")) == "Upload signed installers"),
                None)
            if upload_signed is not None and build_steps.index(resign) > upload_signed:
                problems.append(
                    "the post-SignPath re-sign step runs AFTER the signed "
                    "installers are uploaded -- the published .sig would still "
                    "describe the pre-SignPath bytes")


def _validate_signpath_candidate(jobs: dict, build_steps: list, problems: list[str]) -> None:
    # ── The SignPath candidate must not reach the publish job ────────
    #
    # The unsigned candidate artifact is uploaded with name windows-unsigned
    # and contains the unsigned installers plus the .sig files tauri produced
    # for them. The publish job downloads every artifact when no pattern is
    # given, so find could pick the unsigned installer (or its stale .sig)
    # instead of the signed desktop-windows artifact. A pattern restricted to
    # the per-target artifacts (desktop-*) keeps the candidate out.
    windows_unsigned_uploads = [
        s for s in build_steps
        if str((s.get("with") or {}).get("name", "")) == "windows-unsigned"]
    for step in windows_unsigned_uploads:
        candidate_path = str((step.get("with") or {}).get("path", ""))
        if "matrix.upload_path" in candidate_path:
            problems.append(
                "the SignPath candidate artifact uploads matrix.upload_path "
                "directly: with four wildcard paths the artifact root is their "
                "least common ancestor, so entries nest under nsis/ and msi/ "
                "and the documented '*.exe'/'*.msi' artifact configuration "
                "matches nothing; stage the installers flat instead")
    if windows_unsigned_uploads:
        _validate_publish_downloads(jobs, problems)


def _validate_publish_downloads(jobs: dict, problems: list[str]) -> None:
    publish_downloads = [
        s for s in (jobs.get("release-publish", {}).get("steps") or [])
        if "download-artifact" in str(s.get("uses", ""))]
    for step in publish_downloads:
        w = step.get("with") or {}
        pattern = str(w.get("pattern", ""))
        if not pattern:
            problems.append(
                "release-publish downloads every artifact, including the "
                "unsigned SignPath candidate windows-unsigned -- find could "
                "pick its stale .sig or unsigned installer instead of the "
                "signed desktop-windows artifact")
        elif "desktop-" not in pattern:
            problems.append(
                "release-publish's artifact download pattern does not "
                "restrict to the desktop-* target artifacts, so the "
                "unsigned windows-unsigned candidate can still be picked "
                "up by find")


def _validate_macos_payload_find(text: str, problems: list[str]) -> None:
    # ── The macOS payload must be found by NAME, not by a bundle/ path ──
    #
    # upload-artifact roots a multi-path artifact at the least common ancestor
    # of its search paths. The macOS upload names .../bundle/dmg/*.dmg and
    # .../bundle/macos/*.app.tar.gz, so the root is .../bundle and the ZIP
    # entries are dmg/... and macos/... -- no bundle/ component survives the
    # round trip. download-artifact then unpacks each artifact under its own
    # name (artifacts/desktop-macos/macos/...). A find that expects
    # */bundle/macos/* matches NOTHING: MAC_SIG stays empty, the darwin keys are
    # never emitted, and the release dies later at the inventory gate with an
    # error that names the missing payload instead of the bad find. Grade the
    # find expressions themselves; the artifact layout cannot be exercised here.
    mac_finds = [line.strip() for line in text.splitlines()
                 if not line.lstrip().startswith("#")
                 and "find artifacts" in line
                 and (".app.tar.gz" in line or "bundle/macos" in line)]
    if not mac_finds:
        problems.append(
            "release-publish no longer locates the macOS updater payload at "
            "all -- darwin-* entries would be missing from latest.json")
    for line in mac_finds:
        if "bundle/macos" in line:
            problems.append(
                "release-publish locates the macOS payload with a "
                "*/bundle/macos/ path -- upload-artifact roots the macOS "
                "artifact at .../bundle (least common ancestor of dmg/ and "
                "macos/), so downloaded entries are <artifact>/macos/... and "
                "this find matches nothing; match by name instead")


def _validate_ordering_privilege(doc: dict, jobs: dict, problems: list[str]) -> None:
    # ── Ordering and privilege ────────────────────────────────────────
    if jobs.get("release-publish", {}).get("needs") != "release-build":
        problems.append("release-publish does not need release-build")
    if jobs.get("release-build", {}).get("needs") != "release-validate":
        problems.append("release-build does not need release-validate")

    top_perms = doc.get("permissions") or {}
    if top_perms.get("contents") != "read":
        problems.append(
            f"top-level permissions.contents is {top_perms.get('contents')!r}, "
            f"want read (CICD-01 least privilege)")
    pub_perms = jobs.get("release-publish", {}).get("permissions") or {}
    for need in ("contents", "id-token", "attestations"):
        if need not in pub_perms:
            problems.append(f"release-publish lacks permission {need}")


def validate(text: str, root=None) -> list[str]:
    """Return a list of human-readable problems. Empty means the workflow is sound.

    r171: `root` redirects the cross-reference scan, the git-log evidence and the
    referenced-path existence checks together (the r166 contract); None keeps
    this repository's own ROOT."""
    base = ROOT if root is None else Path(root).resolve()
    problems: list[str] = []

    try:
        doc = yaml.safe_load(text)
    except yaml.YAMLError as e:
        return [f"release.yml does not parse as YAML: {e}"]

    if not isinstance(doc, dict):
        return ["release.yml does not parse to a mapping"]

    jobs = doc.get("jobs") or {}
    if not jobs:
        problems.append("no jobs defined")

    # `on:` parses as Python True because YAML 1.1 treats bare `on` as a boolean.
    trig = doc.get("on", doc.get(True))
    if not trig:
        problems.append("no trigger defined")
    else:
        tags = (trig.get("push") or {}).get("tags") or []
        if not any("v*" in str(t) for t in tags):
            problems.append(f"push.tags does not include a v* pattern: {tags}")
    _validate_action_pins(text, base, problems)
    _validate_referenced_paths(text, base, problems)
    _validate_docker_residue(text, problems)
    _validate_universal_target(text, problems)
    _validate_inventory_vs_matrix(text, jobs, problems)
    installer_bundles = _validate_installer_keys(text, jobs, problems)
    _validate_installer_key_fired(text, jobs, installer_bundles, problems)
    _validate_signing_fatal(text, problems)
    _validate_pilot_signing_gate(text, problems)
    _validate_manifest_urls(text, problems)
    _validate_android_assets(text, problems)
    _validate_attestation(jobs, problems)
    build_steps = _validate_release_test_net(jobs, problems)
    _validate_macos_signing(build_steps, problems)
    _validate_signpath_resign(build_steps, problems)
    _validate_signpath_candidate(jobs, build_steps, problems)
    _validate_macos_payload_find(text, problems)
    _validate_ordering_privilege(doc, jobs, problems)
    return problems


def validate_android(text: str) -> list[str]:
    """Grade the Android release path's provenance coverage (RELEASE-06).

    release.yml's release-publish attestation step can only attest the
    release-assets it stages itself, and android.yml's APK + latest-android.json
    are attached AFTER that step by a different workflow. So android.yml owes
    its own attestation over both tag-only files, with the id-token and
    attestations permissions that action needs. A missing subject or permission
    publishes Android assets that no attestation covers; nothing at tag time
    would say so. Returns an empty list when the workflow is sound.
    """
    problems: list[str] = []
    try:
        doc = yaml.safe_load(text)
    except yaml.YAMLError as e:
        return [f"android.yml does not parse as YAML: {e}"]
    if not isinstance(doc, dict):
        return ["android.yml does not parse to a mapping"]

    jobs = doc.get("jobs") or {}
    top_perms = doc.get("permissions") or {}
    if top_perms.get("contents") != "read":
        problems.append(
            f"top-level permissions.contents is {top_perms.get('contents')!r}, "
            "want read (CICD-01 least privilege)")
    job = jobs.get("android-build") or {}
    perms = job.get("permissions") or {}
    for need in ("id-token", "attestations"):
        if perms.get(need) != "write":
            problems.append(
                f"android-build lacks permission {need}: write -- the "
                "attestation step needs it, without it the Android assets ship "
                "unattested")

    steps = list(job.get("steps") or [])
    names = [str(s.get("name", "")) for s in steps]

    # The tag version gate must run in this workflow too, before the build:
    # release.yml's release-validate is a different workflow, so android.yml
    # alone could otherwise build and attach a manifest for a tag whose app
    # versions disagree (the generator also refuses a tauri.properties
    # versionName mismatch, but only after the whole Android build has run).
    version_gate_at = next(
        (i for i, s in enumerate(steps)
         if "check-release-version.mjs" in str(s.get("run", ""))), -1)
    if version_gate_at < 0:
        problems.append(
            "android-build has no check-release-version.mjs step -- a tag whose "
            "version files disagree would still build and attach an Android update")
    else:
        gate_step = steps[version_gate_at]
        if "refs/tags/v" not in str(gate_step.get("if", "")):
            problems.append(
                "the Android version gate is not gated to tag pushes -- a "
                "workflow_dispatch run on a branch has no release tag to compare")
        if "GITHUB_REF_NAME" not in str(gate_step.get("run", "")):
            problems.append(
                "the Android version gate does not pass the pushed tag "
                "(GITHUB_REF_NAME) to check-release-version.mjs")
        build_at = names.index("Build Android APK") if "Build Android APK" in names else -1
        if build_at >= 0 and version_gate_at > build_at:
            problems.append(
                "the Android version gate runs after Build Android APK -- a "
                "mismatched tag would pay for the whole build first")

    # G7.2: tag builds must be release-signed, dispatch stays a compile
    # check. Both the secret gate and the apksigner proof are tag-gated
    # and fail closed; dropping either publishes unsigned/debug APKs.
    for step_name, needles in (
        ("Pilot signing gate (G7.2, tag only)",
         ("ANDROID_KEYSTORE_BASE64", "KEYSTORE_PASSWORD", "KEY_ALIAS", "exit 1")),
        ("Verify the APK is release-signed (G7.2, tag only)",
         ("apksigner", "verify --print-certs", "CN=Android Debug", "exit 1")),
    ):
        idx = names.index(step_name) if step_name in names else -1
        if idx < 0:
            problems.append(
                f"android-build has no {step_name!r} step -- a v* tag "
                "could publish an unsigned or debug-signed APK (G7.2)")
            continue
        step = steps[idx]
        if "refs/tags/v" not in str(step.get("if", "")):
            problems.append(
                f"the {step_name!r} step is not gated to tag pushes -- "
                "dispatch compile checks must stay unsigned-allowed")
        run = str(step.get("run", "")) + str(step.get("env", ""))
        for needle in needles:
            if needle not in run:
                problems.append(
                    f"the {step_name!r} step no longer checks {needle} -- "
                    "the G7.2 Android signing gate is weaker than claimed")

    attest_at = next((i for i, s in enumerate(steps)
                      if "attest-build-provenance" in str(s.get("uses", ""))), -1)
    if attest_at < 0:
        problems.append(
            "android-build has no attest-build-provenance step -- the APK and "
            "latest-android.json are published with no provenance attestation")
        return problems
    step = steps[attest_at]
    if not str(step.get("if", "")).strip():
        problems.append(
            "the Android attestation step is not gated to tag pushes -- a "
            "workflow_dispatch run has no APK/manifest pair to attest")
    subjects = str((step.get("with") or {}).get("subject-path") or "")
    for label, needed in (
            ("the APK", "ANDROID_UPDATE_APK"),
            ("the Android manifest", "latest-android.json")):
        if needed not in subjects:
            problems.append(
                f"the Android attestation omits {label} ({needed}) from "
                "subject-path -- that published Android asset would ship "
                "without provenance")
    if "Attach the APK and manifest to the release" in names:
        attach_at = names.index("Attach the APK and manifest to the release")
        if attest_at > attach_at:
            problems.append(
                "the Android attestation runs after the attach step -- the "
                "assets would be uploaded before their provenance exists")
    return problems


# ── Self-test: does this script actually catch what it claims? ───────
# Without this, a regression in `validate` would silently turn the gate into a
# no-op -- the exact failure mode that let 16 fictional gates sit marked
# `required` in gates.json for a release cycle.
# Shared release-build steps the fixtures must carry since the v0.0.42 tag run:
# the Linux deps precede the test net, the test net runs without --all-features,
# and the optional macOS signing configure step is present and gated.
_FIXTURE_RELEASE_FLOW = (
    "      - name: Install system deps (Linux)\n"
    "        if: runner.os == 'Linux'\n"
    "        run: echo apt-get\n"
    "      - name: Run tests (desktop targets)\n"
    "        run: cargo nextest run --workspace --exclude kasirmu-app --exclude kasirmu-mobile --profile ci\n"
    "      - name: Configure macOS code signing\n"
    "        if: matrix.target == 'desktop-macos'\n"
    "        run: |\n"
    "          if [ -z \"${APPLE_CERTIFICATE:-}\" ] && [ -z \"${APPLE_SIGNING_IDENTITY:-}\" ]; then\n"
    "            exit 0\n"
    "          fi\n"
    "          echo APPLE_API_KEY_PATH=/tmp/x.p8 >> \"$GITHUB_ENV\"\n"
    "          exit 1\n"
    "          exit 1\n"
)

# Shared release-publish queued-passage for the Android release gate: the
# wait loop, its hard-fail, and the latest-android.json/asset cross-check
# must all be present in the control fixtures so the new rules are satisfied
# by a sound workflow rather than merely absent from the fixture.
_FIXTURE_ANDROID_GATE = (
    "      - run: |\n"
    "          android_attached=0\n"
    "          for attempt in $(seq 1 90); do\n"
    "            gh release view \"$TAG\" --json assets --jq '.assets[].name' > /tmp/attached.txt\n"
    "            if grep -qx latest-android.json /tmp/attached.txt && grep -qE '\\.apk$' /tmp/attached.txt; then\n"
    "              android_attached=1\n"
    "              break\n"
    "            fi\n"
    "            sleep 20\n"
    "          done\n"
    "          [ \"$android_attached\" -eq 1 ] || { echo \"android assets missing\"; exit 1; }\n"
    "          cat > /tmp/android-payloads.txt <<'FX'\n"
    "          fx-android.apk\n"
    "          FX\n"
    "          while IFS= read -r name; do\n"
    "            grep -qx \"$name\" /tmp/attached.txt || { echo \"no such Android asset is attached: $name\"; exit 1; }\n"
    "          done < /tmp/android-payloads.txt\n"
    "          gh release edit \"$TAG\" --draft=false\n"
)


# G7.2 pilot signing gate as the clean fixtures must carry it: every route
# named, missing credentials exit 1, inside release-validate.
_FIXTURE_SIGNING_GATE = (
    "      - name: Pilot signing gate (G7.2)\n"
    "        run: |\n"
    "          missing=()\n"
    "          [ -n \"${UPDATER_CERT:-}\" ] || [ -n \"${SIGNPATH_API_TOKEN:-}\" ] || missing+=(windows)\n"
    "          [ -n \"${APPLE_SIGNING_IDENTITY:-}\" ] || missing+=(identity)\n"
    "          [ -n \"${APPLE_CERTIFICATE:-}\" ] || missing+=(certificate)\n"
    "          [ -n \"${APPLE_API_KEY:-}\" ] || [ -n \"${APPLE_TEAM_ID:-}\" ] || missing+=(notarization) # APPLE_TEAM_ID: ${{ secrets.APPLE_TEAM_ID }}\n"
    "          if [ \"${#missing[@]}\" -ne 0 ]; then exit 1; fi\n"
    "      - name: Install Rust toolchain (compat harness)\n"
    "        run: echo toolchain\n"
)

MUTATIONS: list[tuple[str, str | re.Pattern[str], str]] = [
    ("demand an artifact nothing builds",
     "          for ext in AppImage exe dmg; do",
     "          for ext in AppImage exe dmg apk; do"),
    # Regex anchors so Dependabot action-SHA bumps cannot turn these into SKIPs.
    ("unpinned action",
     re.compile(r"(      - uses: actions/checkout@)[0-9a-f]{40}[^\n]*"),
     r"\1v7"),
    ("fabricated action SHA",
     re.compile(r"(      - uses: actions/setup-node@)[0-9a-f]{40}([^\n]*)"),
     r"\1aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\2"),
    ("reference a script that does not exist",
     "          node scripts/release/generate-latest-json.mjs --self-test",
     "          node scripts/generate-latest-manifest.mjs --self-test"),
    # Anchored on the GUARD now living in release-build: that is where signing
    # happens, so that is the branch whose softening must be caught. A mutation
    # keyed on a publish-job copy would grade a guard that no longer protects
    # anything (the anchor-missing SKIP below is exactly that failure mode).
    ("make unsigned updater artifacts survivable",
     '            echo "::error::UPDATER_PRIVATE_KEY secret is not set -- cannot sign the updater payload"\n            exit 1',
     '            echo "UPDATER_PRIVATE_KEY secret is not set -- skipping signing"\n            exit 0'),
    ("leave a docker guard behind",
     "      - name: Install cargo-nextest",
     "      - name: Scan docker image\n        if: matrix.target == 'docker-cloud'\n        run: echo trivy\n      - name: Install cargo-nextest"),
    ("ask cargo for a universal target it does not have",
     "cargo build -p kasirmu-cli --release --locked --target aarch64-apple-darwin",
     "cargo build -p kasirmu-cli --release --locked --target universal-apple-darwin"),
    ("publish stops waiting for build",
     "    needs: release-build\n    runs-on: ubuntu-latest\n    timeout-minutes: 60",
     "    runs-on: ubuntu-latest\n    timeout-minutes: 60"),
    # The manifest/asset cross-check is the one gate that catches a URL naming a
    # file nobody attached. Softening it back to a warning is the exact shape of
    # the bug it prevents (a silent 404 on every client of one platform).
    ("stop failing on an unattached manifest payload",
     '            grep -qx "$name" /tmp/attached.txt || { echo "::error::latest.json points at $name but no such asset is attached \u2014 every client on that platform would get a 404"; exit 1; }',
     '            grep -qx "$name" /tmp/attached.txt || echo "::warning::latest.json names $name which is not attached"'),
    # The .deb/.rpm clients select their manifest key from the bundle they were
    # installed from, so dropping this emit is invisible to every other gate --
    # the release still succeeds, the AppImage still updates, and only .deb
    # users are silently stranded.
    ("strand the .deb clients",
     '          if [ -n "$LINUX_DEB_SIG" ]; then emit linux-x86_64-deb "$LINUX_DEB_SIG"; fi',
     '          # .deb clients fall back to the AppImage entry'),
    # The .msi case is the one where a MISSING key is worse than a failed
    # install: the fallback .exe passes extract_exe and launches an NSIS
    # installer over an MSI-owned installation, and its signature is genuine.
    ("hand .msi installs the NSIS installer",
     '          if [ -n "$WIN_MSI_SIG" ]; then emit windows-x86_64-msi "$WIN_MSI_SIG"; fi',
     '          # .msi clients fall back to the NSIS entry'),
    # The static rule above proves the EMIT STATEMENT exists; it cannot see
    # whether the emit FIRED, because each one is guarded by a non-empty check.
    # This mutation removes the runtime guard that compares the built artifacts
    # against the emitted keys, which is the only thing that catches a bundler
    # that silently stopped signing a package type.
    ("trust an emit that never fired",
     '            if [ -n "$(find artifacts -type f -name "*.$bundle" -print -quit)" ]; then',
     '            if false; then'),
    # The attestation step lists subjects by hand. Dropping a class (the macOS
    # updater payload or the checksum file) still produces a valid attestation
    # -- for the files it did include -- so nothing else notices the omission.
    ("attest without the macOS updater payload",
     "            release-assets/*.app.tar.gz\n            release-assets/latest.json",
     "            release-assets/latest.json"),
    ("attest without the checksum file",
     "            release-assets/SHA256SUMS.txt\n            release-assets/install.ps1",
     "            release-assets/install.ps1"),
    ("grant write token repo-wide",
     "permissions:\n  contents: read\n\ndefaults:",
     "permissions:\n  contents: write\n  id-token: write\n\ndefaults:"),
    # The v0.0.42 tag run failed every desktop leg at the release test net.
    # These mutations prove the rules added for that failure bite.
    ("re-enable --all-features in the release test net",
     "run: cargo nextest run --workspace --exclude kasirmu-app --exclude kasirmu-mobile --profile ci",
     "run: cargo nextest run --workspace --all-features --exclude kasirmu-app --exclude kasirmu-mobile --profile ci"),
    ("let the release test net stop excluding a shell crate",
     "run: cargo nextest run --workspace --exclude kasirmu-app --exclude kasirmu-mobile --profile ci",
     "run: cargo nextest run --workspace --exclude kasirmu-app --profile ci"),
    ("ungate the Linux system deps from Linux",
     "        if: runner.os == 'Linux' && matrix.tauri\n        run: |\n          sudo apt-get update\n",
     "        run: |\n          sudo apt-get update\n"),
    ("ungate the macOS signing step from the macOS target",
     "      - name: Configure macOS code signing\n        if: matrix.target == 'desktop-macos'\n",
     "      - name: Configure macOS code signing\n"),
    ("stop unsetting empty Apple secrets before the build",
     "            if [ -z \"${!v:-}\" ]; then unset \"$v\"; fi\n",
     "            :\n"),
    # SignPath authenticode-signs the .exe/.msi AFTER tauri has produced the
    # updater .sig over the unsigned bytes. Without the post-SignPath re-sign
    # step the published signature does not verify against the signed installer.
    ("publish a stale updater signature after SignPath",
     '          cargo tauri signer sign --app-version "$VERSION" "$installer"',
     '          :'),
    ("re-sign without the app-version binding",
     '          cargo tauri signer sign --app-version "$VERSION" "$installer"',
     '          cargo tauri signer sign "$installer"'),
    ("let the unsigned SignPath candidate reach publish",
     "          pattern: desktop-*\n          path: artifacts/",
     "          path: artifacts/"),
    ("submit a nested ZIP the SignPath configuration cannot match",
     "          name: windows-unsigned\n          path: signpath-candidate/",
     "          name: windows-unsigned\n          path: ${{ matrix.upload_path }}"),
    # upload-artifact roots a multi-path artifact at the LCA of its search
    # paths, so the downloaded macOS payload lives at <artifact>/macos/... and a
    # */bundle/macos/ find matches nothing -- the darwin keys vanish silently
    # and the release dies at the inventory gate naming the wrong cause.
    ("look for the macOS payload under bundle/macos",
     "          MAC_SIG=$(find artifacts -type f -name '*.app.tar.gz.sig' -print -quit)",
     "          MAC_SIG=$(find artifacts -path '*/bundle/macos/*.sig' -type f | head -1)"),
    ("look for the macOS payload under bundle/macos at verify time",
     "          MAC_PAYLOAD=$(find artifacts -type f -name '*.app.tar.gz' -print -quit)",
     "          MAC_PAYLOAD=$(find artifacts -path '*/bundle/macos/*.sig' -type f | head -1)"),
    ("look for the macOS payload under bundle/macos in the checksum pass",
     "          done < <(find artifacts -type f -name '*.app.tar.gz.sig' -print0)",
     "          done < <(find artifacts -path '*/bundle/macos/*.sig' -type f -print0)"),
    # The Android update manifest is produced by a SEPARATE workflow that polls
    # for the draft. Without the wait the draft flips public before the APK and
    # latest-android.json exist, and every tablet checks a URL that 404s.
    ("publish before the Android assets arrive",
     '          [ "$android_attached" -eq 1 ] || { echo "::error::latest-android.json and the APK never arrived after 30 min \u2014 android.yml likely failed"; exit 1; }',
     '          echo "Android assets not waited for"'),
    ("stop waiting for the Android assets",
     "          for attempt in $(seq 1 90); do",
     "          for attempt in $(seq 1 1); do"),
    ("skip the Android manifest URL cross-check",
     '            grep -qx "$name" /tmp/attached.txt || { echo "::error::latest-android.json points at $name but no such asset is attached \u2014 every tablet would get a 404"; exit 1; }',
     '            grep -qx "$name" /tmp/attached.txt || echo "::warning::latest-android.json names $name which is not attached"'),
    ('soften the G7.2 pilot signing gate to a warning',
     '            echo "::error::Configure them under Settings > Secrets and variables > Actions, then re-run this tag. Non-release CI does not need them."\n            exit 1',
     '            echo "::warning::signing credentials missing -- building unsigned"\n            exit 0'),
    ("drop the macOS notarization check from the G7.2 gate",
     '          APPLE_TEAM_ID: ${{ secrets.APPLE_TEAM_ID }}',
     '          APPLE_TEAM: ${{ secrets.APPLE_TEAM }}'),
]

#: Mutations for .github/workflows/android.yml's own provenance attestation
#: (RELEASE-06). release.yml's release-publish attestation cannot cover the APK
#: and latest-android.json: those files are attached after it finishes, by a
#: different workflow. Drop a subject, a permission, or the tag gate and the
#: Android assets publish with no provenance -- nothing at tag time says so.
ANDROID_MUTATIONS: list[tuple[str, str, str]] = [
    ("attest Android without the APK",
     "            ${{ env.ANDROID_UPDATE_APK }}\n            latest-android.json",
     "            latest-android.json"),
    ("attest Android without the manifest",
     "            ${{ env.ANDROID_UPDATE_APK }}\n            latest-android.json",
     "            ${{ env.ANDROID_UPDATE_APK }}"),
    ("drop the Android id-token permission",
     "      id-token: write\n      attestations: write\n    # A cold Android release build",
     "      attestations: write\n    # A cold Android release build"),
    ("drop the Android attestations permission",
     "      id-token: write\n      attestations: write\n    # A cold Android release build",
     "      id-token: write\n    # A cold Android release build"),
    ("run the Android attestation off tag",
     "      - name: Attest build provenance\n        if: startsWith(github.ref, 'refs/tags/v')\n        uses: actions/attest-build-provenance@",
     "      - name: Attest build provenance\n        uses: actions/attest-build-provenance@"),
    ("drop the Android attestation step",
     re.compile(
         r"        uses: actions/attest-build-provenance@[0-9a-f]{40}[^\n]*\n"
         r"        with:\n"
         r"          subject-path: \|\n"
         r"            \$\{\{ env\.ANDROID_UPDATE_APK \}\}\n"
         r"            latest-android\.json"
     ),
     "        uses: actions/upload-artifact@0000000000000000000000000000000000000000\n"
     "        with:\n"
     "          path: latest-android.json"),
    # The Android tag path builds and attaches its own manifest. release.yml's
    # release-validate checks the tag against the app versions, but it is a
    # different workflow: without the same gate here, android.yml alone could
    # attach a manifest for a tag whose tauri.conf.json says otherwise.
    ("drop the Android tag version gate",
     '      - name: Validate tag vs app versions + changelog heading\n        if: startsWith(github.ref, \'refs/tags/v\')\n        run: node scripts/checks/check-release-version.mjs "${GITHUB_REF_NAME}"\n\n',
     ""),
    ("run the Android version gate off tag",
     '        if: startsWith(github.ref, \'refs/tags/v\')\n        run: node scripts/checks/check-release-version.mjs "${GITHUB_REF_NAME}"',
     '        run: node scripts/checks/check-release-version.mjs "${GITHUB_REF_NAME}"'),
    ("drop the tag argument from the Android version gate",
     'run: node scripts/checks/check-release-version.mjs "${GITHUB_REF_NAME}"',
     'run: node scripts/checks/check-release-version.mjs --self-test'),
    ('soften the Android G7.2 signing gate to a warning',
     '            echo "::error::Configure them under Settings > Secrets and variables > Actions, then re-run this tag. A workflow_dispatch compile check needs none of them."\n            exit 1',
     '            echo "::warning::keystore missing -- building unsigned"\n            exit 0'),
    ("drop the Android debug-certificate refusal",
     "CN=Android Debug",
     "CN=Android Release"),
]


def _release_baseline_ok(original: str) -> bool:
    # The baseline has two correct shapes, keyed to where this file runs. In a
    # checkout, git history is available as a pin cross-reference and the baseline
    # must be clean. In a copy with no .git -- this harness stages exactly that --
    # the git-log evidence source vanishes, so pins that appear in no other
    # workflow file are HONESTLY unverifiable there and a clean baseline is not
    # achievable. What must still hold: no problem of any OTHER kind, and every
    # mutation below is still caught.
    try:
        git = shutil.which("git")
        if git is None:
            raise OSError("git not found on PATH")
        in_repo = subprocess.run(
            [git, "rev-parse", "--is-inside-work-tree"],
            cwd=str(ROOT), capture_output=True, text=True, timeout=60,
            check=False,
        ).returncode == 0
    except OSError:
        in_repo = False
    base = validate(original)
    if in_repo:
        if base:
            print(f"FAIL: baseline release.yml is not clean ({len(base)} problem(s)):")
            for p in base:
                print(f"    - {p}")
            return False
        print("  baseline: release.yml clean")
    else:
        other = [p for p in base if "appears in no other workflow" not in p]
        if other:
            print(f"FAIL: baseline release.yml has {len(other)} non-pin problem(s) "
                  "in a history-less copy:")
            for p in other:
                print(f"    - {p}")
            return False
        print(f"  baseline: {len(base)} unverifiable-pin finding(s) -- expected: no "
              ".git here, so git-log cross-references are unavailable")
    return True


def _apply(text: str, old: str | re.Pattern[str], new: str) -> tuple[str, bool]:
    if isinstance(old, re.Pattern):
        mutated, count = old.subn(new, text, count=1)
        return mutated, count > 0
    if old not in text:
        return text, False
    return text.replace(old, new, 1), True

def _run_mutations(original: str, mutations, validator) -> int:
    rc = 0
    for name, old, new in mutations:
        mutated, applied = _apply(original, old, new)
        if not applied:
            print(f"  SKIP    {name:40s} anchor missing -- test needs updating")
            rc = 1
            continue
        found = validator(mutated)
        ok = bool(found)
        print(f"  {'CAUGHT ' if ok else 'MISSED!'} {name:40s} "
              f"{(found[0][:60] if found else '')}")
        if not ok:
            rc = 1
    return rc


def _android_baseline() -> str | None:
    if not ANDROID_WF.is_file():
        print(f"FAIL: {ANDROID_WF} not found")
        return None
    with io.open(ANDROID_WF, encoding="utf-8") as fh:
        android_original = fh.read()
    android_base = validate_android(android_original)
    if android_base:
        print(f"FAIL: baseline android.yml is not clean ({len(android_base)} problem(s)):")
        for p in android_base:
            print(f"    - {p}")
        return None
    print("  baseline: android.yml clean")
    return android_original


def _release_fixture(over_text, with_missing_script=False):
    td = tempfile.mkdtemp()
    root = Path(td)
    (root / ".github" / "workflows").mkdir(parents=True)
    (root / "scripts").mkdir()
    if not with_missing_script:
        (root / "scripts" / "fixture-only-tool.mjs").write_text("ok\n",
                                                               encoding="utf-8")
    if over_text is not None:
        (root / ".github" / "workflows" / "release.yml").write_text(
            over_text, encoding="utf-8")
    return root
def _release_shell(over_text, with_missing_script=False):
    root = _release_fixture(over_text, with_missing_script)
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        rc = main(argv=[], root=root)
    return rc, out.getvalue() + err.getvalue()


def _release_shell_cases_basic(clean: str, shell_bad: list[str]) -> None:
    src, stext = _release_shell(clean)
    if src != 0 or "release.yml validates" not in stext:
        shell_bad.append(f"a clean fixture must exit 0 (src={src} text={stext[:200]!r})")
    src, stext = _release_shell(None)
    if src != 1 or "not found" not in stext:
        shell_bad.append(f"a missing release.yml must exit 1 (src={src} "
                         f"text={stext[:80]!r})")
    src, stext = _release_shell("on:\n  push:\njobs:\n  a: {\n")
    if src != 1 or "does not parse as YAML" not in stext:
        shell_bad.append(f"unparseable YAML must exit 1 (src={src} "
                         f"text={stext[:80]!r})")
    src, stext = _release_shell(clean.replace("tags: ['v*']", "tags: ['v1']"))
    if src != 1 or "does not include a v* pattern" not in stext:
        shell_bad.append(f"a non-v* tag trigger must exit 1 (src={src} "
                         f"text={stext[:80]!r})")


def _release_shell_cases_mutated(clean: str, shell_bad: list[str]) -> None:
    src, stext = _release_shell(clean.replace("for ext in AppImage exe; do",
                                    "for ext in AppImage exe apk; do"))
    if src != 1 or "no matrix target builds" not in stext:
        shell_bad.append("an inventory demanding an unbuildable ext must exit 1 "
                         f"(src={src} text={stext[:100]!r})")
    src, stext = _release_shell(clean.replace("            exit 1\n", "            exit 0\n", 1))
    if src != 1 or "UNSIGNED" not in stext:
        shell_bad.append("a signing guard that does not exit 1 must fail "
                         f"(src={src} text={stext[:100]!r})")
    # The manifest/asset cross-check: its ABSENCE and its SOFTENING are separate
    # failures, and a fixture that merely drops the step must not read as clean.
    src, stext = _release_shell(clean.replace("done < /tmp/manifest-payloads.txt", "done"))
    if src != 1 or "cross-check" not in stext:
        shell_bad.append("a fixture without the latest.json/asset cross-check must "
                         f"fail (src={src} text={stext[:100]!r})")
    src, stext = _release_shell(clean.replace(
        '{ echo "no such asset is attached: $name"; exit 1; }',
        '{ echo "no such asset is attached: $name"; }'))
    if src != 1 or "exit non-zero" not in stext:
        shell_bad.append("a cross-check softened to a warning must fail "
                         f"(src={src} text={stext[:100]!r})")


def _self_test_shell_cases() -> list[str]:
    # r171: main()'s shell -- argv and root graded against a tempdir fixture,
    # the r166/r169/r170 pattern. The clean corpus must satisfy ALL of
    # validate()'s families at once: v* trigger, least privilege, the
    # release-validate -> release-build -> release-publish chain, a literal
    # inventory loop covered by the matrix, a fatal signing guard, and a
    # scripts/ reference that exists ONLY under the fixture root (a path that
    # also exists in the real repo would not pin the redirect).
    shell_bad: list[str] = []
    shell_bad: list[str] = []
    CLEAN = (
        "name: release\n"
        "on:\n"
        "  push:\n"
        "    tags: ['v*']\n"
        "permissions:\n"
        "  contents: read\n"
        "jobs:\n"
        "  release-validate:\n"
        "    runs-on: ubuntu-latest\n"
        "    steps:\n"
        "      - run: echo validate\n"
        + _FIXTURE_SIGNING_GATE +
        "  release-build:\n"
        "    needs: release-validate\n"
        "    runs-on: ubuntu-latest\n"
        "    strategy:\n"
        "      matrix:\n"
        "        include:\n"
        "          - bundle_ext: 'AppImage exe'\n"
        "    steps:\n"
        "      - name: sign\n"
        "        run: |\n"
        "          if [ -z \"$UPDATER_PRIVATE_KEY\" ]; then\n"
        "            echo \"UPDATER_PRIVATE_KEY secret is not set -- cannot sign\"\n"
        "            exit 1\n"
        "          fi\n"
        "          node scripts/fixture-only-tool.mjs\n"
        + _FIXTURE_RELEASE_FLOW +
        "  release-publish:\n"
        "    needs: release-build\n"
        "    runs-on: ubuntu-latest\n"
        "    permissions:\n"
        "      contents: write\n"
        "      id-token: write\n"
        "      attestations: write\n"
        "    steps:\n"
        "      - run: |\n"
        "          for ext in AppImage exe; do\n"
        "            echo \"$ext\"\n"
        "          done\n"
        # The publish job must also locate the macOS payload by NAME: a
        # */bundle/macos/ find matches nothing after upload-artifact's
        # least-common-ancestor rooting, so the control fixture carries the
        # name-based form the new rule demands.
        "      - run: |\n"
        "          MAC_SIG=$(find artifacts -type f -name '*.app.tar.gz.sig' -print -quit)\n"
        # The publish job must also carry the latest.json/asset cross-check,
        # because the gate requires it to EXIST and to FAIL: the clean fixture
        # is the control that proves those two rules are satisfied rather than
        # merely absent.
        "      - run: |\n"
        "          cat > /tmp/manifest-payloads.txt <<'FX'\n"
        "          fx-asset.bin\n"
        "          FX\n"
        "          while IFS= read -r name; do\n"
        "            grep -qx \"$name\" /tmp/attached.txt || { echo \"no such asset is attached: $name\"; exit 1; }\n"
        "          done < /tmp/manifest-payloads.txt\n"
        + _FIXTURE_ANDROID_GATE)
    _release_shell_cases_basic(CLEAN, shell_bad)
    _release_shell_cases_mutated(CLEAN, shell_bad)
    return shell_bad

def self_test(*, _ladder_owner=None) -> int:
    """Prove every mutated release.yml is caught, then run the rung ladder.

    _ladder_owner=None (the default) means "I do not know who my caller is", and
    then the GUARD decides: if a ladder is already running this call is the nested
    one and hands its tail back, otherwise it owns the ladder. main() states True
    explicitly, because main() is never inside a ladder.
    """
    if _ladder_owner is None:
        _ladder_owner = not _LADDER_RUNNING
    if not WF.is_file():
        print(f"FAIL: {WF} not found")
        return 1
    with io.open(WF, encoding="utf-8") as fh:
        original = fh.read()
    if not _release_baseline_ok(original):
        return 1
    rc = _run_mutations(original, MUTATIONS, validate)
    android_original = _android_baseline()
    if android_original is None:
        return 1
    rc = _run_mutations(android_original, ANDROID_MUTATIONS,
                        validate_android) or rc
    shell_bad = _self_test_shell_cases()
    if shell_bad:
        rc = 2
        print("  SHELL    " + "; ".join(shell_bad))
    if rc == 0:
        print(f"\n  self-test: all {len(MUTATIONS)} mutations caught; "
              f"all {len(ANDROID_MUTATIONS)} android mutations caught; "
              "8 shell cases green")
    else:
        print("\n  self-test: a mutation slipped through -- the gate is weaker than claimed")
    # The ladder is DEFINED below and RUN here, as the last thing this function
    # does: a ladder that is only defined is one nothing runs (the r263 shape).
    # Only the OWNER runs it -- see shell_ladder() for why the nested --self-test
    # in rung 5 must hand its tail back rather than start a second ladder.
    return shell_ladder() if _ladder_owner else rc


#: Re-entry guard (the r228 pattern): rung 5 drives a nested --self-test through
#: main(), whose self-test arm ends in shell_ladder(). Without the guard that
#: nested run would start a SECOND ladder recursively.
_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard: a nested self-test (rung 5) must not run a second ladder.

    The guard lives HERE and not in self_test(), measured on the coverage-floors
    sibling: rung 5 runs --self-test from inside the OUTER ladder, so the flag the
    outer call set is still set when the nested one arrives. The guard therefore
    answers BEFORE self_test() decides ownership -- the owner flag is never
    consulted -- and the nested run prints no "LADDER OK". That is the convention,
    not a defect: rung 5 asserts rc 0 and no traceback, never the ladder line.
    """
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        # SILENT, and load-bearing: anything printed here lands in the nested
        # run's captured streams.
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _ladder_argv_rungs(grade, one, three) -> bool:
    """Rungs 4-5 of _shell_ladder_body: nested --self-test, strict argv.

    Returns False, after printing the rung's failure, on the first rung
    that does not hold; the caller counts both rungs on True.
    """
    # rung 4 -- --self-test through argv, run INSIDE this ladder. The guard
    # answers BEFORE self_test() decides ownership, so the nested run holds its
    # ladder back and prints NO "LADDER OK" -- measured, not assumed. What it
    # must do is exit 0 with every inline case passing and no traceback.
    # Requiring the ladder line here would fail a correct run.
    rc, said = grade(one, ("--self-test",))
    # The count is DERIVED from MUTATIONS, so a literal here goes stale the
    # moment one is added -- which is exactly what made this rung fail after
    # 579adfd98 added the ninth. Grade the property (every mutation caught),
    # not a number that has to be edited in two places.
    _caught = "self-test: all %d mutations caught" % len(MUTATIONS)
    _caught_android = "all %d android mutations caught" % len(ANDROID_MUTATIONS)
    if (rc != 0
            or _caught not in said
            or _caught_android not in said
            or "FAIL" in said
            or "Traceback" in said
            or "LADDER OK" in said):
        print("  x rung 4: --self-test through argv must exit 0, pass every inline "
              "case, print no traceback and (guard) no nested ladder line "
              "(rc=%r said=%r)" % (rc, said[-400:]), file=sys.stderr)
        return False

    # rung 5 -- strict argv: --self-test stands alone and nothing else is
    # accepted. An unknown flag, a typo (--self-tset, which used to fall
    # through to a normal validation exiting 0 -- the self-test silently
    # never ran), a positional and companions must each refuse rc 2
    # naming the offender without validating or self-testing; rungs 3
    # and 4 are the positive controls for the accepted shapes.
    for bad_argv in (("--bogus-flag",), ("--self-tset",),
                     ("some-positional",),
                     ("--self-test", "--bogus-flag"),
                     ("--self-test", "--self-test")):
        rc, said = grade(three, bad_argv)
        unknown = [a for a in bad_argv if a != "--self-test"]
        offender = unknown[0] if unknown else bad_argv[1]
        if (rc != 2 or "unrecognised argument" not in said
                or offender not in said
                or "validates" in said
                or "self-test: all" in said):
            print("  x rung 5: argv %r must refuse rc 2 naming %r "
                  "without validating (rc=%r said=%r)"
                  % (bad_argv, offender, rc, said[-400:]), file=sys.stderr)
            return False
    return True


def _shell_ladder_body() -> int:
    """Grade main()'s ROOT seam on throwaway trees that live OUTSIDE this repo.

    validate() turns `root` into one binding, the root seam, and every base it
    resolves -- the workflow directory, the git-log evidence cwd, every
    referenced path -- reads from that binding. Every rung hands main() a
    fixture root and reads the verdict off both captured streams; nothing here
    reaches into validate() directly, so what is graded is the seam main() uses.

    THE KILLING RUNG IS RUNG 1, AND IT MUST DIE ON A VERDICT. The fixtures hold
    NONE of the repository-shaped evidence a root-blind main would inherit: no
    .git anywhere under the this checkout's temp root, no release.yml,
    ops/install/, apps/desktop-tauri/tauri.conf.json, scripts/release/generate-latest-json.mjs
    or scripts/verify/verify-windows-config.py. A main() that resolves against ROOT
    therefore reads THIS repository's release.yml in both rungs, and both readings
    reach the grading code: rung 1 asks for the WRONG verdict that
    scripts/fx-release-probe.mjs is missing, rung 2 for the silent pass that lists
    exactly the fixture's one stale token. A refusal ("FAIL: ... not found") is
    explicitly not a pass -- that is the scope-refusal defect this rung was
    written to make impossible, not to repeat.

    WHAT IT DOES NOT PROVE. That a real tagged build ships working installers;
    nothing here runs a runner. scripts/prove-ladder-kills.py runs the root-blind
    mutant; this note is not the proof.
    """
    shell = 0
    # Fixture-only names: nothing in this repository is called either, so a
    # verdict that NAMES one cannot have come from reading the real workflow.
    # A script name, a residue word and an inventory extension the repository does
    # not have, in no other fixture either. The residue check is a plain substring test, so the
    # word is carried as the middle field of the token and FX_RESIDUE is derived
    # from it rather than sliced by hand -- a hand slice ("fx-"[3:9]) was measured
    # to produce "triry", a token nothing matches, and the rung then accepted an
    # rc 0 "validates" line as a finding.
    FX_SCRIPT = "scripts/fx-release-probe.mjs"
    FX_TOKEN = "fx-trivy-probe"
    FX_RESIDUE = FX_TOKEN.split("-")[1]
    FX_EXT = "zst"

    def build(base, files):
        """A fixture at `base`: {relative PATH -> CONTENT}, parents created."""
        base = Path(base)
        base.mkdir(parents=True, exist_ok=True)
        for rel, content in files.items():
            dst = base / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            with io.open(dst, "w", encoding="utf-8", newline="\n") as fh:
                fh.write(content)
        return base

    def grade(base, argv=()):
        """(rc, everything main() printed to either stream)."""
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            try:
                rc = main(argv=list(argv), root=base)
            except SystemExit as se:
                rc = se.code
        return rc, out.getvalue() + err.getvalue()

    # A release.yml that is sound on every OTHER family: rungs 1-3 derive their
    # workflow from this one by exactly one fact each.
    GOOD = (
        "name: fx-release\n"
        "on:\n"
        "  push:\n"
        "    tags: ['v*']\n"
        "permissions:\n"
        "  contents: read\n"
        "jobs:\n"
        "  release-validate:\n"
        "    runs-on: ubuntu-latest\n"
        "    steps:\n"
        "      - run: node scripts/fx-release-probe.mjs\n"
        + _FIXTURE_SIGNING_GATE +
        "  release-build:\n"
        "    needs: release-validate\n"
        "    run-on: ubuntu-latest\n"
        "    runs-on: ubuntu-latest\n"
        "    strategy:\n"
        "      matrix:\n"
        "        include:\n"
        "          - bundle_ext: 'AppImage exe'\n"
        "    steps:\n"
        "      - run: |\n"
        "          if [ -z \"$UPDATER_PRIVATE_KEY\" ]; then\n"
        "            exit 1\n"
        "          fi\n"
        + _FIXTURE_RELEASE_FLOW +
        "  release-publish:\n"
        "    needs: release-build\n"
        "    runs-on: ubuntu-latest\n"
        "    permissions:\n"
        "      contents: write\n"
        "      id-token: write\n"
        "      attestations: write\n"
        "    steps:\n"
        "      - run: |\n"
        "          for ext in AppImage exe; do\n"
        "            echo \"$ext\"\n"
        "          done\n"
        "      - run: |\n"
        "          MAC_SIG=$(find artifacts -type f -name '*.app.tar.gz.sig' -print -quit)\n"
        # GOOD must be sound on EVERY other family, not just the inventory one.
        # It was missing the latest.json/asset cross-check, so rung 1's fixture
        # earned two findings -- its own 'zst' demand AND this absent gate -- and
        # the rung's "exactly ONE finding" assertion then failed on a CORRECT
        # run. That is what left the self-test red at HEAD after 579adfd98 added
        # the rule: a fixture that is unsound elsewhere cannot isolate one fact.
        "      - run: |\n"
        "          cat > /tmp/manifest-payloads.txt <<'FX'\n"
        "          fx-asset.bin\n"
        "          FX\n"
        "          while IFS= read -r name; do\n"
        "            grep -qx \"$name\" /tmp/attached.txt || { echo \"no such asset is attached: $name\"; exit 1; }\n"
        "          done < /tmp/manifest-payloads.txt\n"
        + _FIXTURE_ANDROID_GATE)

    with tempfile.TemporaryDirectory(dir=fixture_root(),
                                     ignore_cleanup_errors=True) as td:
        base = Path(td)

        # NEITHER FIXTURE WRITES A `.git`. That is load-bearing, and measured in two
        # rounds. A draft of rung 1 was the fixture workflow plus the one file that
        # made it fail; a root-blind mutant found this checkout's own release.yml
        # CLEAN and reported that one problem -- a verdict about a DIFFERENT tree
        # that the rung could not tell apart from the fixture's. A second draft put
        # the separator in an action PIN whose evidence comes from `git log`; a
        # fixture with no HEAD of its own answers from the ENCLOSING checkout
        # ("fatal: ... does not have any commits yet"), so the evidence a fixture
        # needs is the absence of the enclosing checkout -- which a rung cannot
        # arrange. What a rung CAN arrange is a fact that exists ONLY in the
        # fixture's WORKFLOW TEXT: the literal inventory. This repository's
        # release.yml demands AppImage/exe/dmg; a fixture that demands `zst` is
        # fined for it iff its own text is what was graded.

        def with_step(fragment):
            """GOOD with one extra step under release-validate (after its script run)."""
            anchor = "      - run: node scripts/fx-release-probe.mjs\n"
            return GOOD.replace(anchor, anchor + fragment)

        def findings(said):
            """The `- ` finding lines a verdict printed, in order."""
            return [l.strip() for l in said.splitlines() if l.strip().startswith("- ")]

        # rung 1 -- the KILLING rung, and it must die on a VERDICT.
        #
        # The fixture's workflow is GOOD with its inventory demanding one extension
        # no matrix entry can build. That finding is a function of the WORKFLOW TEXT
        # and names the fixture-only extension, and it is not possible for a
        # root-blind main: this repository's release.yml demands AppImage/exe/dmg
        # and has no such word at all, so that reading answers rc 0 "validates".
        # Both readings reach the grading code; only the correct root produces the
        # named finding.
        one = build(base / "one", {
            FX_SCRIPT: "ok\n",
            ".github/workflows/release.yml":
                GOOD.replace("for ext in AppImage exe; do",
                             "for ext in AppImage exe " + FX_EXT + "; do"),
        })
        rc, said = grade(one)
        if "not found" in said:
            print("  x rung 1: SCOPE REFUSAL -- main() could not read the fixture's "
                  "workflow at all, which grades nothing (rc=%r said=%r)"
                  % (rc, said[-400:]), file=sys.stderr)
            return 1
        if (rc != 1
                or len(findings(said)) != 1
                or FX_EXT not in findings(said)[0]
                or "no matrix target builds" not in said):
            print("  x rung 1: the FIXTURE must be VERDICTED rc 1 for exactly ONE "
                  "finding naming its own %r inventory demand -- a root-blind read "
                  "cannot produce that word at all (rc=%r findings=%r)"
                  % (FX_EXT, rc, findings(said)), file=sys.stderr)
            return 1
        shell += 1

        # rung 2 -- the second, independent fact: the same fixture with a stale
        # residue word and NO inventory demand must be verdicted for the word ALONE.
        # A root-blind main reads this checkout's release.yml and answers its own
        # stale-token set, never the empty one this fixture deserves.
        two = build(base / "two", {
            FX_SCRIPT: "ok\n",
            ".github/workflows/release.yml": with_step("      - run: " + FX_TOKEN + "\n"),
        })
        rc, said = grade(two)
        if "not found" in said:
            print("  x rung 2: SCOPE REFUSAL -- the fixture's workflow was not read "
                  "(rc=%r said=%r)" % (rc, said[-400:]), file=sys.stderr)
            return 1
        if (rc != 1
                or len(findings(said)) != 1
                or "stale docker-era reference '" + FX_RESIDUE + "'" not in findings(said)[0]):
            print("  x rung 2: the FIXTURE must be VERDICTED for its stale word ALONE -- "
                  "a root-blind main reads this checkout's release.yml instead and "
                  "reports that tree's stale-token set (rc=%r findings=%r)"
                  % (rc, findings(said)), file=sys.stderr)
            return 1
        shell += 1

        # rung 3 -- A CLEAN FIXTURE MUST PASS. Rungs 1 and 2 both demand rc 1, so an
        # arm that always answers rc 1 would satisfy them; GOOD, unchanged, must
        # exit 0 on the pass line. A root-blind main cannot: this repository's
        # release.yml carries the release-validate/build/publish chain and the stale
        # -era references of its own, so it fails there.
        three = build(base / "three", {
            FX_SCRIPT: "ok\n",
            ".github/workflows/release.yml": GOOD,
        })
        rc, said = grade(three)
        if "not found" in said:
            print("  x rung 3: SCOPE REFUSAL -- the fixture's workflow was not read "
                  "(rc=%r said=%r)" % (rc, said[-400:]), file=sys.stderr)
            return 1
        if rc != 0 or "release.yml validates" not in said:
            print("  x rung 3: a CLEAN fixture must be the silent pass an always-rc-1 "
                  "arm cannot fake (rc=%r said=%r)" % (rc, said[-400:]),
                  file=sys.stderr)
            return 1
        shell += 1

        if not _ladder_argv_rungs(grade, one, three):
            return 1
        shell += 2

    print("LADDER OK (%d shell rungs through main(): fixture-only inventory verdict, "
          "fixture-only stale-word verdict, clean fixture, nested --self-test, "
          "strict argv)" % shell)
    return 0


def main(argv: list[str] | None = None, root: str | Path | None = None) -> int:
    """r171: argv and root parameterized, the r166/r169/r170 contract -- root
    redirects BOTH the release.yml read and every evidence source inside
    validate(), so a fixture cannot half-run against the real repository."""
    root_path = None if root is None else Path(root).resolve()
    base = ROOT if root_path is None else root_path
    wf = WF if root_path is None else root_path / ".github" / "workflows" / "release.yml"
    args = list(sys.argv[1:] if argv is None else argv)

    # Strict argv, never ignored: --self-test is the only flag and it stands
    # alone. Searching argv for it anywhere let an unknown flag and a typo
    # (--self-tset) fall through to a normal validation run that exited 0 on
    # a clean tree -- a self-test that silently never ran -- and let
    # companions ride along with --self-test. Refuse rc 2 naming the
    # offender (the first unrecognised argument, or the companion when every
    # argument is the known flag) before validating or self-testing.
    if args == ["--self-test"]:
        return self_test(_ladder_owner=True)
    if args:
        unknown = [a for a in args if a != "--self-test"]
        offender = unknown[0] if unknown else args[1]
        print("verify-release-workflow: REFUSED -- unrecognised argument "
              "%r. This gate implements no such argument." % offender,
              file=sys.stderr)
        print("  usage: python3 scripts/verify/verify-release-workflow.py "
              "[--self-test]", file=sys.stderr)
        return 2
    if not wf.is_file():
        print(f"FAIL: {wf} not found")
        return 1
    with io.open(wf, encoding="utf-8") as fh:
        problems = validate(fh.read(), root=root_path)
    android_wf = (ANDROID_WF if root_path is None
                  else root_path / ".github" / "workflows" / "android.yml")
    android_problems: list[str] = []
    if android_wf.is_file():
        with io.open(android_wf, encoding="utf-8") as fh:
            android_problems = validate_android(fh.read())
    if problems or android_problems:
        if problems:
            print(f"verify-release-workflow: {len(problems)} problem(s) in release.yml:")
            for p in problems:
                print(f"  - {p}")
        if android_problems:
            print(f"verify-release-workflow: {len(android_problems)} problem(s) in android.yml:")
            for p in android_problems:
                print(f"  - {p}")
        return 1
    print("verify-release-workflow: release.yml validates "
          "(pins, paths, inventory, signing guard, ordering, privileges)")
    if android_wf.is_file():
        print("verify-release-workflow: android.yml validates "
              "(attestation coverage of APK + latest-android.json)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
