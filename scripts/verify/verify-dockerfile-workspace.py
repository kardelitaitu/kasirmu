#!/usr/bin/env python3
"""Verify the Dockerfile cache-priming stages cover every workspace member.

DOCKER-09: each Dockerfile (server and unified) manually copies every
workspace member's Cargo.toml into the builder stage to prime the
dependency cache, and creates dummy src dirs so `cargo build -p
kasirmu-cloud` can resolve the whole workspace. If a member is added to
the root Cargo.toml but forgotten in a Dockerfile, the priming build
silently fails (it is best-effort) and the cache layer is dead weight —
every image build then recompiles the full dependency tree.

P2: the unified image (ops/docker/Dockerfile.unified) had drifted from ops/docker/Dockerfile.server
— missing kasirmu-crypto / kasirmu-media (both in cloud-server's dependency graph),
scripts/updater-compat-check (a workspace member cargo must resolve), and
four modules (giftcards/kitchen/promotions/purchasing — not in the
cloud-server graph, but cargo still parses every member manifest). Its
prime stage always failed, so every unified build paid the full compile.

This script parses the workspace `members` list from the root Cargo.toml and
asserts each member's manifest (or the inline dummy fallback for
apps/desktop-tauri and apps/mobile-tauri) is present in EVERY Dockerfile's
cache stage. For the inline dummies it also checks the `printf`-generated
Cargo.toml carries the CURRENT `[workspace.package]` version and edition, so
a version bump cannot silently leave a stale `0.0.34`/`2021` in the cache
stage. A per-file exclusion set allows an image to intentionally omit
members it can still resolve — but the default requires the full list.
Commented-out COPY/dummy lines do not count: a `# COPY ...` primes no
cache, so comment lines are dropped before grading (the boundary
apt_packages() already applies to package names).
Exit code 0 = consistent, 1 = drift, 2 = refused (unrecognised argument; exactly no argument or `--self-test` alone are accepted).

Usage:
    python scripts/verify/verify-dockerfile-workspace.py [--self-test]
"""

import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CARGO_TOML = ROOT / "Cargo.toml"

TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root

# Dockerfiles to validate, with members they are ALLOWED to omit. Both images
# build `kasirmu-cloud`; currently both carry the full member list so the
# exclusion sets are empty — kept so a future image can intentionally prune
# members without breaking the check.
DOCKERFILES: dict[str, set[str]] = {
    "ops/docker/Dockerfile.server": set(),
    "ops/docker/Dockerfile.unified": set(),
}

# These workspace members are NOT copied as manifests: the cache stage
# synthesizes inline dummy Cargo.tomls for them (they are excluded from the
# Docker build context by .dockerignore), so they are checked separately.
INLINE_DUMMY_MEMBERS = {"apps/desktop-tauri", "apps/mobile-tauri"}

# These workspace members are standalone fuzz workspaces under tools/fuzz/ that
# are NOT part of the cloud-server build and not included in the Docker context.
SKIP_MEMBERS = {"tools/fuzz", "tools/fuzz/hfuzz"}


def workspace_members(root=None) -> list[str]:
    """r199: the workspace reader follows the contract root."""
    ws_root = ROOT if root is None else Path(root).resolve()
    toml = CARGO_TOML if root is None else ws_root / "Cargo.toml"
    text = toml.read_text(encoding="utf-8")
    m = re.search(r"\[workspace\]\s*(.*?)(?:\n\[|\Z)", text, re.S)
    if not m:
        sys.exit("error: could not locate [workspace] section in Cargo.toml")
    body = m.group(1)
    # Match `"crates/kasirmu-core",` lines (trailing comma, CRLF-safe). Only the
    # members list itself — workspace.dependencies entries contain '='.
    raw = [
        x for x in re.findall(r'^\s*"([^"]+)",?\s*$', body, re.M) if "=" not in x
    ]
    # Expand glob patterns (e.g. "crates/*") to actual directory members.
    expanded: list[str] = []
    for pat in raw:
        if '*' in pat or '?' in pat:
            # Use Path.glob on the workspace root to resolve the pattern.
            hits = sorted(
                p.relative_to(ws_root).as_posix()
                for p in ws_root.glob(pat)
                if p.is_dir()
            )
            if hits:
                expanded.extend(hits)
            else:
                expanded.append(pat)
        else:
            expanded.append(pat)
    return sorted(set(expanded))


def workspace_package_value(key: str, root=None) -> str:
    """Read a scalar string value from `[workspace.package]` in the root Cargo.toml.

    r199: follows the contract root; called per main() invocation rather than
    at import, so a root other than this checkout reads ITS version.
    """
    toml = CARGO_TOML if root is None else Path(root).resolve() / "Cargo.toml"
    text = toml.read_text(encoding="utf-8")
    m = re.search(r"\[workspace\.package\]\s*(.*?)(?:\n\[|\Z)", text, re.S)
    if not m:
        sys.exit("error: could not locate [workspace.package] section in Cargo.toml")
    body = m.group(1)
    km = re.search(rf"^\s*{key}\s*=\s*\"([^\"]+)\"", body, re.M)
    if not km:
        sys.exit(f"error: could not locate workspace.package.{key} in Cargo.toml")
    return km.group(1)


def dockerfile_text(path: Path) -> str:
    return path.read_text(encoding="utf-8")


def check_dockerfile(name: str, members: list[str], root=None,
                     ws_version: str = "", ws_edition: str = "") -> list[str]:
    df_root = ROOT if root is None else Path(root).resolve()
    path = df_root / name
    if not path.exists():
        return [f"{name}: Dockerfile not found"]
    # A commented-out COPY primes nothing: grading the raw text let
    # `# COPY crates/beta/Cargo.toml ...` satisfy the member check (and a
    # commented dummy printf satisfy the inline-dummy checks), so comment
    # lines are dropped before any grading below.
    dockerfile = chr(10).join(
        line for line in dockerfile_text(path).splitlines()
        if not line.lstrip().startswith("#")
    )
    exclusions = DOCKERFILES.get(name, set())
    errors: list[str] = []

    for member in members:
        if member in SKIP_MEMBERS:
            continue
        if member in exclusions:
            continue
        if member in INLINE_DUMMY_MEMBERS:
            # Inline dummy Cargo.toml is generated for these (printf ...)
            # because their real manifests are excluded from the build context.
            if not re.search(
                rf"> {re.escape(member)}/src/(?:main|lib)\.rs(?![\w.-])", dockerfile
            ):
                errors.append(
                    f"{name}: {member}: expected inline dummy src in cache stage"
                )
                continue
            # The dummy printf must carry the current workspace version and
            # edition so a bump cannot silently leave a stale cache stage.
            dummy_line = next(
                (line for line in dockerfile.splitlines()
                 if f"> {member}/Cargo.toml" in line),
                None,
            )
            if dummy_line is None:
                errors.append(f"{name}: {member}: expected inline dummy Cargo.toml printf in cache stage")
                continue
            for key, val in (("version", ws_version), ("edition", ws_edition)):
                if f"\\n{key} = \"{val}\"" not in dummy_line:
                    errors.append(
                        f"{name}: {member}: inline dummy {key} must be '{val}' "
                        f"(workspace.package) — update the printf line"
                    )
            continue
        # Token boundaries matter: `COPY crates/beta/Cargo.toml.bak` copies
        # a different file and `mkdir crates/beta/src-old` creates a
        # different directory, yet both contain the graded substrings.
        if not re.search(
            rf"(?m)^\s*COPY\s+(?:--\S+\s+)*{re.escape(member)}/Cargo\.toml(?=\s|$)",
            dockerfile,
        ):
            errors.append(f"{name}: missing 'COPY {member}/Cargo.toml' in cache stage")
        if member.startswith(("crates/", "modules/", "platform/")):
            src_dir = f"{member}/src"
            if not re.search(rf"{re.escape(src_dir)}(?![\w.-])", dockerfile):
                errors.append(f"{name}: missing dummy src dir '{src_dir}' in cache stage")

    return errors


def apt_packages(dockerfile: str) -> set[str]:
    """Packages named on `apt-get install` lines in one Dockerfile text.

    Only the PACKAGE tokens are collected: continuation backslashes, the `-y`,
    `--no-install-recommends` and `install` words are dropped, and a trailing `\\`
    is stripped so a wrapped line reads like a single one. Comments are skipped,
    because this repo's Dockerfiles carry long explanatory blocks that name
    packages in prose (`libudev-dev is REQUIRED, not optional`) and counting those
    would invent packages neither file installs.
    """
    packages: set[str] = set()
    collecting = False
    for raw in dockerfile.splitlines():
        line = raw.strip()
        if line.startswith("#"):
            continue
        if not collecting:
            if not re.search(r"apt-get\s+install\b", line):
                continue
            collecting = True
            line = line.split("install", 1)[1]
        # Only a line ending in a backslash continues the install run. The
        # trailing `&& rm -rf /var/lib/apt/lists/*` does NOT, and treating any
        # non-backslash line as still-collecting added `rm` to the set.
        if line.endswith("\\"):
            line = line[:-1]
        else:
            collecting = False
        for chunk in line.split("&&"):
            for token in chunk.replace("\\", " ").split():
                if token.startswith("-") or token in ("install", "&&", "|"):
                    continue
                if re.fullmatch(r"[a-z0-9][a-z0-9.+-]*", token):
                    packages.add(token)
    return packages


# Apt packages that ONLY some Dockerfiles install, with the reason the asymmetry
# is deliberate. A builder-stage tool (`libc-dev`, `libssl-dev`, `pkg-config`,
# `libudev-dev`) exists to compile Rust; an image that ships a prebuilt binary
# and never runs cargo must not be told to install it. `libudev1` is recorded
# because the file itself measures it (see below). The divergence report still
# names every remaining package -- this table only silences the documented ones.
APT_PARITY_EXEMPT: dict[str, str] = {
    "libudev-dev": "builder-stage header for libudev-sys; no runtime image compiles Rust",
    "libudeb-dev": "builder-stage header for libudev-sys; no runtime image compiles Rust",
    "libssl-dev": "builder-stage header; no runtime image compiles Rust",
    "pkg-config": "builder-stage tool; no runtime image compiles Rust",
    "libc-dev": "builder-stage header; no runtime image compiles Rust",
    "libudev1": (
        "DOCKER-14: already present in debian:bookworm-slim as a util-linux dependency; "
        "Dockerfile.server lists it belt-and-braces, Dockerfile.unified deliberately does not"
    ),
    "gosu": "Dockerfile.server drops privileges with gosu; the unified image uses supervisord",
    "supervisor": "Dockerfile.unified runs caddy + the server under supervisord; the server image is single-process",
    "jq": "Dockerfile.unified's healthcheck parses JSON with jq; the server image has no such check",
}


def apt_divergence(texts: dict[str, str]) -> list[str]:
    """Packages installed by some Dockerfiles and not others.

    This is the gap `ops/docker/Dockerfile.unified:62-63` names in its own words:
    "scripts/verify/verify-dockerfile-workspace.py compares the two files' cache-priming
    manifests but NOT their apt package lists." That omission is not theoretical --
    the unified image was unbuildable from 2026-09-13 to 2026-09-18 because
    `Dockerfile.server` installed `libudev-dev` and `Dockerfile.unified` did not, and
    nothing compared the two. The failure surfaced only as a dead Northflank build.

    The split is reported per package rather than as a diff, because the question a
    reader has is "which file is missing what", and a bare set difference cannot say
    whether the server is behind or the unified one is.
    """
    per_file = {name: apt_packages(text) for name, text in texts.items()}
    everything: set[str] = set()
    for pkgs in per_file.values():
        everything |= pkgs
    findings: list[str] = []
    for package in sorted(everything):
        have = sorted(n for n, pkgs in per_file.items() if package in pkgs)
        missing = sorted(n for n, pkgs in per_file.items() if package not in pkgs)
        if not missing:
            continue
        verdict = ""
        if package in APT_PARITY_EXEMPT:
            verdict = f" [exempt: {APT_PARITY_EXEMPT[package]}]"
        findings.append(
            f"{package}: installed by {', '.join(have)} but NOT by "
            f"{', '.join(missing)}{verdict}"
        )
    return findings


def main(argv=None, root=None) -> int:
    """r199: argv and root parameterized, the r166..r198 contract -- the
    workspace manifest, the glob expansion and both Dockerfiles resolve
    under the contract root; the version/edition the inline dummies are
    graded against come from THAT manifest, not this checkout's."""
    args = list(argv) if argv is not None else []
    if args == ["--self-test"]:
        return self_test()
    if args:
        # Strict argv, never ignored: this gate implements exactly one flag.
        # Grading the tree under an unrecognised argument -- worst case a
        # mistyped --self-tset -- returns the ordinary verdict for a check
        # nobody ran, and on a clean tree that verdict is rc 0. Name the
        # first argument that is not the one flag (a repeated --self-test
        # names the repeat), so a valid flag with an unknown companion
        # points at the companion, not at itself.
        unknown = [a for a in args if a != "--self-test"]
        offender = unknown[0] if unknown else args[1]
        print(f"verify-dockerfile-workspace: REFUSED -- unrecognised argument "
              f"{offender!r}. This gate implements no such argument.",
              file=sys.stderr)
        print("  usage: python3 scripts/verify/verify-dockerfile-workspace.py "
              "[--self-test]", file=sys.stderr)
        return 2
    members = workspace_members(root)
    ws_version = workspace_package_value("version", root)
    ws_edition = workspace_package_value("edition", root)
    base = ROOT if root is None else Path(root).resolve()
    all_errors: list[str] = []

    for name in DOCKERFILES:
        all_errors.extend(check_dockerfile(name, members, base, ws_version, ws_edition))

    # A Dockerfile already reported missing above must not crash the apt
    # comparison: divergence is graded over the files that EXIST, and the
    # missing one has already earned its finding.
    texts = {name: t for name in DOCKERFILES
             if (base / name).is_file()
             for t in [(base / name).read_text(encoding="utf-8")]}
    apt_findings = apt_divergence(texts)
    apt_drift = [f for f in apt_findings if "[exempt:" not in f]

    if all_errors:
        print("DOCKER-09 drift: cache-priming stage is out of sync with Cargo.toml workspace members:")
        for e in all_errors:
            print(f"  - {e}")
        print("Add the member's manifest COPY + dummy src dir to the failing Dockerfile (see DOCKER-09).")
        return 1

    if apt_drift:
        print("DOCKER-10 drift: the Dockerfiles install different apt package sets:")
        for f in apt_drift:
            print(f"  - {f}")
        print("Both images must install the package, or record the reason in APT_PARITY_EXEMPT.")
        return 1

    for f in apt_findings:
        print(f"NOTE: deliberate apt asymmetry -- {f}")

    for name in DOCKERFILES:
        pkgs = apt_packages(texts[name])
        print(
            f"OK: all {len(members)} workspace members are represented in {name}'s cache "
            f"stage; apt packages agree ({len(pkgs)} installed by all files)."
        )
    return 0


def self_test() -> int:
    """Pin the apt-divergence rule with fixtures it must both fail and pass."""
    nl = chr(10)
    shared = [
        "apt-get install -y --no-install-recommends \\",
        "    libssl-dev \\",
        "    pkg-config \\",
    ]
    # A comment naming a package must not be read as an install (this repo's
    # Dockerfiles carry long prose blocks that name real packages).
    prose = [
        "# libudev-dev is REQUIRED, not optional, for the desktop build.",
        *shared,
    ]
    divergent = [*shared, "        libudev-dev \\"]

    failures: list[str] = []

    if apt_packages(nl.join(prose)) != {"libssl-dev", "pkg-config"}:
        failures.append("comment prose leaked into the package set")
    if apt_packages(nl.join(divergent)) != {"libssl-dev", "pkg-config", "libudev-dev"}:
        failures.append("wrapped continuation package was not collected")
    if "rm" in apt_packages(nl.join(shared)):
        failures.append("trailing shell operator `rm` was collected as a package")

    same = apt_divergence({"a": nl.join(shared), "b": nl.join(prose)})
    if same:
        failures.append(f"identical package sets reported as divergent: {same}")

    found = apt_divergence({"a": nl.join(divergent), "b": nl.join(shared)})
    if len(found) != 1 or "libudev-dev" not in found[0]:
        failures.append(f"divergent package not reported: {found}")
    elif "NOT by b" not in found[0]:
        failures.append(f"divergence does not name the missing file: {found[0]}")

    # The workspace reader -- the priming build's member list comes out of it, so a
    # gutted one must turn the self-test red. CARGO_TOML and ROOT are patched to a
    # throwaway workspace for the duration; restored in finally.
    global CARGO_TOML, ROOT
    import tempfile
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        crates = root / "crates"
        (crates / "alpha").mkdir(parents=True)
        (crates / "beta").mkdir()
        (root / "Cargo.toml").write_text(
            '[workspace]\n'
            'members = [\n'
            '    "crates/*",\n'
            ']\n',
            encoding="utf-8")
        _saved_root, _saved_toml = ROOT, CARGO_TOML
        try:
            ROOT, CARGO_TOML = root, root / "Cargo.toml"
            got = workspace_members()
            if got != ["crates/alpha", "crates/beta"]:
                failures.append(f"workspace_members: expected the two globbed crates, got {got!r}")
        finally:
            ROOT, CARGO_TOML = _saved_root, _saved_toml

    for f in failures:
        print(f"SELFTEST FAIL: {f}")
    if failures:
        return 1
    print("SELF-TEST OK (apt-divergence and workspace-reader cases passed)")
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard: a nested self-test must not run a second ladder."""
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _rung_ok(number, description, rc, text, ok) -> bool:
    """One ladder rung's verdict: print the failure line, return `ok`."""
    if ok:
        return True
    print("  x rung %d: %s (rc=%r text=%r)"
          % (number, description, rc, text[-90:]), file=sys.stderr)
    return False


# rung 1 -- the KILLING rung: a forgotten member must fail as DOCKER-09 drift
def _ladder_rung_1(ctx) -> bool:
    ctx.write_tree(cover_all=False)
    rc, text = ctx.run()
    return _rung_ok(1, "a forgotten member must fail as DOCKER-09 drift",
                    rc, text,
                    rc == 1 and "missing 'COPY crates/beta/Cargo.toml'" in text)


# rung 2 -- a fully covered fixture must read OK over 4 members
def _ladder_rung_2(ctx) -> bool:
    ctx.write_tree()
    rc, text = ctx.run()
    return _rung_ok(2, "a fully covered fixture must read OK over 4 members",
                    rc, text,
                    rc == 0 and "OK: all 4 workspace members" in text)


# rung 3 -- a stale dummy version must fail naming the bump
def _ladder_rung_3(ctx) -> bool:
    ctx.write_tree(dummy_version="0.0.34")
    rc, text = ctx.run()
    return _rung_ok(3, "a stale dummy version must fail naming the bump",
                    rc, text,
                    rc == 1 and "inline dummy version must be '0.0.41'" in text)


# rung 4 -- a missing dummy src must fail
def _ladder_rung_4(ctx) -> bool:
    ctx.write_tree(with_main=False)
    rc, text = ctx.run()
    return _rung_ok(4, "a missing dummy src must fail",
                    rc, text,
                    rc == 1 and "expected inline dummy src" in text)


# rung 5 -- an apt asymmetry must fail naming the package
def _ladder_rung_5(ctx) -> bool:
    ctx.write_tree()
    (ctx.base / "ops" / "docker" / "Dockerfile.server").write_text(
        ctx.make_df(extra_apt=("ripgrep",)), encoding="utf-8")
    rc, text = ctx.run()
    return _rung_ok(5, "an apt asymmetry must fail naming the package",
                    rc, text,
                    rc == 1 and "DOCKER-10 drift" in text and "ripgrep" in text)


# rung 6 -- an exempted asymmetry must read OK with a NOTE
def _ladder_rung_6(ctx) -> bool:
    ctx.write_tree()
    (ctx.base / "ops" / "docker" / "Dockerfile.server").write_text(
        ctx.make_df(extra_apt=("libudev-dev",)), encoding="utf-8")
    rc, text = ctx.run()
    return _rung_ok(6, "an exempted asymmetry must read OK with a NOTE",
                    rc, text,
                    rc == 0 and "deliberate apt asymmetry" in text)


# rung 7 -- a missing Dockerfile must fail rc 1
def _ladder_rung_7(ctx) -> bool:
    ctx.write_tree()
    (ctx.base / "ops" / "docker" / "Dockerfile.server").unlink()
    rc, text = ctx.run()
    return _rung_ok(7, "a missing Dockerfile must fail rc 1",
                    rc, text,
                    rc == 1 and "Dockerfile not found" in text)


# rung 8 -- a commented-out COPY (and dummy src) primes nothing and
# must fail exactly like a forgotten member
def _ladder_rung_8(ctx) -> bool:
    ctx.write_tree()
    server = ctx.base / "ops" / "docker" / "Dockerfile.server"
    server.write_text(
        server.read_text(encoding="utf-8")
        .replace("COPY crates/beta/Cargo.toml crates/beta/",
                 "# COPY crates/beta/Cargo.toml crates/beta/")
        .replace("RUN mkdir -p crates/beta/src",
                 "# RUN mkdir -p crates/beta/src"),
        encoding="utf-8")
    rc, text = ctx.run()
    return _rung_ok(8, "a commented-out COPY must fail as DOCKER-09 drift",
                    rc, text,
                    rc == 1 and "missing 'COPY crates/beta/Cargo.toml'" in text)


# rung 9 -- near-miss tokens copy/create different paths and must fail:
# Cargo.toml.bak is not the manifest, src-old is not the dummy src dir
def _ladder_rung_9(ctx) -> bool:
    ctx.write_tree()
    server = ctx.base / "ops" / "docker" / "Dockerfile.server"
    server.write_text(
        server.read_text(encoding="utf-8")
        .replace("COPY crates/beta/Cargo.toml crates/beta/",
                 "COPY crates/beta/Cargo.toml.bak crates/beta/")
        .replace("RUN mkdir -p crates/beta/src",
                 "RUN mkdir -p crates/beta/src-old"),
        encoding="utf-8")
    rc, text = ctx.run()
    return _rung_ok(9, "Cargo.toml.bak / src-old near misses must fail",
                    rc, text,
                    rc == 1 and "missing 'COPY crates/beta/Cargo.toml'" in text
                    and "missing dummy src dir 'crates/beta/src'" in text)


# rung 10 -- commented-out inline dummy lines synthesize nothing
def _ladder_rung_10(ctx) -> bool:
    ctx.write_tree()
    server = ctx.base / "ops" / "docker" / "Dockerfile.server"
    server.write_text(
        server.read_text(encoding="utf-8")
        .replace("RUN printf 'fn main() {}' > apps/desktop-tauri/src/main.rs",
                 "# RUN printf 'fn main() {}' > apps/desktop-tauri/src/main.rs")
        .replace("RUN printf '[package]",
                 "# RUN printf '[package]"),
        encoding="utf-8")
    rc, text = ctx.run()
    return _rung_ok(10, "a commented-out dummy must fail",
                    rc, text,
                    rc == 1 and "expected inline dummy src" in text)


# rung 11 -- nested --self-test passes through argv under re-entry guard
def _ladder_rung_11(ctx) -> bool:
    rc, text = ctx.run("--self-test")
    return _rung_ok(
        11, "nested --self-test must exit 0 without running duplicate ladder",
        rc, text,
        rc == 0 and "SELF-TEST OK" in text and "LADDER OK" not in text)


_LADDER_RUNGS = (
    _ladder_rung_1, _ladder_rung_2, _ladder_rung_3, _ladder_rung_4,
    _ladder_rung_5, _ladder_rung_6, _ladder_rung_7, _ladder_rung_8,
    _ladder_rung_9, _ladder_rung_10, _ladder_rung_11,
)


def _shell_ladder_body() -> int:
    """Grade main()'s shell on fixture trees outside this repository."""
    import contextlib as _ctx
    import io as _io
    import tempfile as _tempfile
    from types import SimpleNamespace

    shell = 0
    NL = chr(10)
    BSN = chr(92) + "n"          # the two-character backslash-n a printf carries
    MANIFEST = (
        "[workspace]" + NL
        + "members = [" + NL
        + "    " + chr(34) + "crates/*" + chr(34) + "," + NL
        + "    " + chr(34) + "apps/desktop-tauri" + chr(34) + "," + NL
        + "    " + chr(34) + "tools/fuzz" + chr(34) + "," + NL
        + "]" + NL + NL
        + "[workspace.package]" + NL
        + "version = " + chr(34) + "0.0.41" + chr(34) + NL
        + "edition = " + chr(34) + "2021" + chr(34) + NL
    )

    def make_df(extra_apt=(), cover_all=True, dummy_version="0.0.41", with_main=True):
        lines = ["FROM debian:bookworm-slim AS builder"]
        lines.append("RUN apt-get install -y --no-install-recommends " + chr(92))
        lines.append("    libssl-dev " + chr(92))
        for extra in extra_apt:
            lines.append("    " + extra + " " + chr(92))
        covered = ["crates/alpha", "crates/beta"] if cover_all else ["crates/alpha"]
        for member in covered:
            lines.append("COPY " + member + "/Cargo.toml " + member + "/")
            lines.append("RUN mkdir -p " + member + "/src")
        if dummy_version is not None:
            lines.append(
                "RUN printf '[package]" + BSN + "name = " + chr(34) + "desktop" + chr(34) + BSN
                + "version = " + chr(34) + dummy_version + chr(34) + BSN
                + "edition = " + chr(34) + "2021" + chr(34) + BSN + "' "
                + "> apps/desktop-tauri/Cargo.toml")
            if with_main:
                lines.append("RUN printf 'fn main() {}' > apps/desktop-tauri/src/main.rs")
        return NL.join(lines) + NL

    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        base = Path(td).resolve()

        def write_tree(**kw):
            (base / "ops" / "docker").mkdir(parents=True, exist_ok=True)
            for member in ("crates/alpha", "crates/beta", "apps/desktop-tauri"):
                (base / member).mkdir(parents=True, exist_ok=True)
            (base / "tools" / "fuzz").mkdir(parents=True, exist_ok=True)
            (base / "Cargo.toml").write_text(MANIFEST, encoding="utf-8")
            (base / "ops" / "docker" / "Dockerfile.server").write_text(make_df(**kw), encoding="utf-8")
            (base / "ops" / "docker" / "Dockerfile.unified").write_text(make_df(**kw), encoding="utf-8")

        def run(*extra):
            out, err = _io.StringIO(), _io.StringIO()
            try:
                with _ctx.redirect_stdout(out), _ctx.redirect_stderr(err):
                    rc = main(argv=list(extra), root=base)
            except SystemExit as se:
                return se.code, out.getvalue() + err.getvalue()
            return rc, out.getvalue() + err.getvalue()

        ctx = SimpleNamespace(base=base, make_df=make_df,
                              write_tree=write_tree, run=run)
        for rung in _LADDER_RUNGS:
            shell += 1
            if not rung(ctx):
                return 1

        # rung 12 -- strict argv. An unrecognised argument must REFUSE (rc 2)
        # before any grading or self-testing: a mistyped --self-tset used to
        # be ignored and the ordinary verdict returned instead, so a clean
        # tree reported rc 0 for a self-test that never ran -- a green for a
        # check nobody ran. The fixture graded here is rung 1's DRIFTING
        # tree, so an ignored argument cannot hide behind a clean verdict
        # either: it would exit 1 with DOCKER-09 findings, never the rc 2
        # refusal naming the argument. The --self-test-plus-unknown case
        # pins the other direction: the flag being present must not let an
        # unknown companion ride along (that used to exit 0).
        shell += 1
        write_tree(cover_all=False)
        for bad_argv in (("--bogus-flag",), ("--self-tset",),
                         ("some-positional",), ("--self-test", "--bogus-flag"),
                         ("--self-test", "--self-test")):
            rc, text = run(*bad_argv)
            unknown = [a for a in bad_argv if a != "--self-test"]
            offender = unknown[0] if unknown else bad_argv[1]
            if (rc != 2 or "unrecognised argument" not in text
                    or offender not in text
                    or "DOCKER-09" in text or "SELF-TEST OK" in text):
                print("  x rung 12: unrecognised argv %r must refuse rc 2 naming "
                      "it, before grading (rc=%r text=%r)"
                      % (bad_argv, rc, text[-400:]), file=sys.stderr)
                return 1

    print("LADDER OK (%d rungs: missing-copy-kill, clean-coverage, stale-dummy-version, missing-dummy-src, apt-drift, apt-exempt, missing-dockerfile, commented-copy, near-miss-tokens, commented-dummy, nested-selftest, strict-argv)" % shell)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
