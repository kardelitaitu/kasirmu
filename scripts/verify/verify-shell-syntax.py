#!/usr/bin/env python3
"""verify-shell-syntax.py -- parse every shell entry point without running it.

WHY
===
This is the cheapest gate in the tree and the one that guards the most. A syntax
error in scripts/check.sh or .githooks/pre-commit does not fail loudly: the file
does not run, so every step inside it is skipped, so the matrix reports fewer
checks and the hook enforces fewer gates, and nothing anywhere says so. The
pre-commit hook is the sharper case -- if it cannot parse, it stops gating
everything it was written to gate, and the only symptom is a bug that reaches
main unblocked.

`sh -n` PARSES and does not execute. That distinction is the whole design: this
gate can run first in a pipeline, on a checkout with no toolchain installed, over
files whose bodies would be expensive or destructive to run, and it cannot have
side effects because it never invokes anything in the file.

SCOPE
=====
Tracked files only, and only two shapes: *.sh under scripts/, and everything
under .githooks/ that is not a *.sample. A .sample is documentation of a hook the
user installs, not a hook this repo runs, and a file the repo does not execute
should not be able to fail a gate -- the same reasoning verify-ci-docs-drift.py
uses when it scopes a claim to a live workflow. Shebang is honoured when present
so a bash-only construct in a bash file is not reported against /bin/sh.

Exit 0 all parse, 1 at least one does not, 2 could not run the parser
or no shell entry point was found at all (an empty corpus refuses:
a clean run over zero files is indistinguishable from a starved one).
"""
from __future__ import annotations

import argparse
import contextlib
import io
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


# SCOPE IS "TRACKED FILES", enforced by git ls-files rather than by a list of
# directory names to avoid. The first version walked the filesystem and excluded
# ("node_modules", ".git", "target", "dist", "build", ".venv", "vendor") -- a maintained
# list standing in for a rule, which is the same shape of assumption that shipped three
# scope bugs this session. A vendored tree is gitignored by definition, so it cannot be
# tracked: `git ls-files` gets the right answer for every vendored directory that exists
# now AND every one added later, with no edit here. The name list is kept only as a
# belt-and-braces skip for a checkout where git is unavailable.


VENDORED = ("node_modules", ".git", "target", "dist", "build", ".venv", "vendor",
             ".next", "out", "coverage", "__pycache__", ".cache", ".pnpm-store",
             # "scratch" is untracked debris (537 files, 0 tracked: 211 png, 171 py,
             # logs, sqlite). The git path never sees it because scope is TRACKED
             # files; the fallback walked it and found 67 where git finds 60. The
             # self-test caught the divergence, because it forces this branch and
             # asserts the two agree -- the only check able to see a scope bug here.
             "scratch")


def is_shell(path: Path) -> bool:
    """Whether a tracked file DECLARES itself a shell script.

    The single scope rule, used by both the git path and the filesystem fallback. A
    shebang is a fact about the file; a .sh suffix is a habit, and the habit was wrong
    for seven tracked scripts here -- three git hooks, an Android gradlew, and two
    Debian maintainer scripts that run as root during package install.
    """
    try:
        head = path.open("rb").readline(120)
    except OSError:
        return False
    if not head.startswith(b"#!"):
        return False
    return any(k in head.decode("utf-8", "replace") for k in ("sh", "bash"))


def targets(root: Path = ROOT) -> list[Path]:
    """Every first-party shell file under the contract root, not just scripts/ and .githooks/.

    r215: root carries the r166 contract -- the default is the real checkout,
    and a fixture root makes every evidence source (git ls-files base, walk
    base) move TOGETHER, so the gate grades the fixture and never the tree
    the tool file happens to live in.

    The first version of this gate scanned two directories and I wrote that limitation
    into its own docstring as a KNOWN GAP -- the same mistake the self-test meta-gate had
    one round earlier, and a gate whose scope is narrower than the thing it polices
    cannot see the rot. The eleven first-party scripts it missed included
    apps/unified/healthcheck.sh and apps/unified/docker-entrypoint.sh, which run IN THE
    PRODUCTION CONTAINER: a syntax error there is not a broken dev tool, it is an
    image that will not come up. Those are now covered.
    """
    # The fallback for a checkout with no git still has to skip vendored trees BY NAME,
    # because it cannot ask git what is tracked -- but the fallback is a SAFETY NET, not
    # a second scope: both paths call is_shell() to decide what is a shell script, and
    # this list only decides which DIRECTORIES to walk. Being incomplete there degrades
    # to scanning a vendored tree, never to skipping a real one.
    #
    # The 2026-09-29 edit that introduced this branch also deleted the VENDORED tuple it
    # referenced, and nothing noticed for two rounds because every machine here has git.
    # It surfaced only when the fallback was deliberately exercised with subprocess.run
    # patched to raise. An unexercised branch is not a tested one.
    out: list[Path] = []
    tracked: set[str] | None = None
    try:
        r = subprocess.run(["git", "-C", str(root), "ls-files", "-z"],
                           capture_output=True, text=True, check=True)
        tracked = {p for p in r.stdout.split("\0") if p}
    except (OSError, subprocess.CalledProcessError):
        tracked = None          # no git: fall back to walking, see VENDORED above

    if tracked is not None:
        # Detected by SHEBANG, not by extension. An extension list is a snapshot of what
        # this repo happens to name its shell files, and it was wrong: 60 tracked files
        # carry a shell shebang and the *.sh glob found 53. The seven it missed were
        # .githooks/commit-msg, .githooks/post-commit and .githooks/pre-push (hooks
        # pre-commit was name-listed, the other two were not), apps/mobile-tauri/gen/
        # android/gradlew, and ops/packaging/linux/deb/postinst and prerm -- the last two
        # run as root during package install and uninstall, where a parse error breaks
        # the install. A shebang is a FACT about the file; a .sh suffix is a habit.
        for rel in sorted(tracked):
            p = root / rel
            if p.is_file() and not rel.endswith(".sample") and is_shell(p):
                out.append(p)
        return sorted(out)

    for dirpath, dirnames, filenames in os.walk(root):
        # d != ".git", NOT d.startswith(".git"): the prefix form also swallows
        # ".githooks", which is where four of the shell scripts live (commit-msg,
        # post-commit, pre-commit, pre-push). That made this fallback find 56 where the
        # git path finds 60, and the only reason it was ever noticed is that both paths
        # were run side by side.
        dirnames[:] = [d for d in dirnames
                       if d.lower() not in VENDORED and d.lower() != ".git"]
        for fn in sorted(filenames):
            if fn.endswith(".sample"):
                continue
            p = Path(dirpath) / fn
            # Same SHEBANG rule as the git path. This branch used to keep the old
            # *.sh glob, which meant the gate checked a different set of files
            # depending on whether git was available -- the same scope bug wearing a
            # different mask, and the kind that only shows up on a machine where nobody
            # reproduces the failure. One rule, both paths.
            if is_shell(p):
                out.append(p)
    return sorted(out)


_INTERPRETERS: dict[str, str] = {}


# Where Git for Windows puts its POSIX shells. Used only when `sh`/`bash` is not
# already on PATH -- see _interpreter.
_GIT_SH_CANDIDATES = (
    r"C:\Program Files\Git\bin\sh.exe",
    r"C:\Program Files\Git\usr\bin\sh.exe",
    r"C:\Program Files (x86)\Git\bin\sh.exe",
    r"C:\Program Files\Git\bin\bash.exe",
)


def _interpreter(name: str) -> str:
    """Absolute path to `name`, so PATH ambiguity cannot pick a different one.

    **A bare-name fallback is not safe on Windows, and it was here.** `shutil.which`
    returns None when nothing on PATH matches, and the old code then returned the bare
    name -- which is right on a Linux runner where the two forms are the same file, and
    wrong on Windows, where `subprocess` turns "sh" into `[WinError 2] The system cannot
    find the file specified`. Measured 2026-10-23: `python scripts/verify/verify-shell-syntax.py
    --self-test` from a plain PowerShell exits 2 with exactly that, while the same call
    under Git Bash's PATH passes 7/7 -- because `scripts/check.sh` runs it through bash
    and inherits that PATH, so the failure only surfaced when the SELF-TEST SWEEP
    launched it as a bare child. A gate that works when its parent happens to export the
    right PATH is not a gate.

    So: PATH first (unchanged), then the known Git-for-Windows locations, then the bare
    name. The last fallback is kept deliberately -- on a host with no POSIX shell at all
    this must still FAIL LOUDLY at spawn time rather than silently parse nothing, and the
    caller reports "could not run sh" rather than a false syntax error.
    """
    if name not in _INTERPRETERS:
        found = shutil.which(name)
        if found is None and name in ("sh", "bash"):
            for candidate in _GIT_SH_CANDIDATES:
                if os.path.exists(candidate):
                    found = candidate
                    break
        _INTERPRETERS[name] = found or name
    return _INTERPRETERS[name]


def parser_for(path: Path) -> list[str]:
    """Honour the shebang so a bash-only file is not parsed as POSIX sh.

    The interpreter is an ABSOLUTE path, resolved once. Spawning a bare `bash`
    looks equivalent on a Linux CI runner and is not: on Windows both
    `C:\\Program Files\\Git\\bin\\bash.exe` and `C:\\Windows\\System32\\bash.exe`
    (the WSL launcher) are on PATH, and the WSL one intermittently fails to start
    -- measured here, `Error code: Bash/Service/0x8007274c`, UTF-16LE output on
    stdout, about 1 spawn in 300. The gate used to trust the exit code, so a
    WSL spawn failure was reported as

        PARSE ERROR in scripts/release/wrangler-deploy.sh

    for a file that parses, and the printed reason was a Windows socket error
    rather than anything about the shell. The file is incidental: a second run
    blamed scripts/tests/test-typecheck-tripwire.sh for the identical reason. That is a
    gate manufacturing a false finding, which is worse than having no gate -- it
    trains the reader to dismiss real parse errors as host flakiness.

    Resolution is the fix and the retry is the belt: with the absolute Git Bash
    path the same stress run was 200/200 clean, and stripping WSLENV instead was
    still 199/200, so the ambiguity is in WHICH executable gets picked, not in the
    environment handed to it. The resolved absolute path is cached because
    `shutil.which` is a PATH scan, and this runs once per tracked shell file.
    """
    try:
        with path.open("rb") as fh:
            first = fh.readline(200).decode("utf-8", errors="replace")
    except OSError:
        return [_interpreter("sh"), "-n"]
    if "bash" in first:
        return [_interpreter("bash"), "-n"]
    return [_interpreter("sh"), "-n"]


def check(path: Path, root: Path = ROOT) -> tuple[bool, str]:
    # Forward slashes, always. The Windows-native form C:\\dev\\... reaches Git-bash's
    # /bin/bash with its separators eaten (C:devkasirmu...) and the parser then reports a
    # MISSING FILE rather than a syntax error -- a failure this gate must never
    # manufacture, because "does not parse" and "cannot be read" are different bugs and
    # only the first is this gate's business. Measured: sh -n tolerated the backslashed
    # form, bash -n did not, so the path is normalised rather than the failure tolerated.
    # RELATIVE, not absolute. An absolute Windows path handed to Git-bash's /bin/bash
    # comes back as a MISSING FILE, not a parse result, and this gate must not
    # manufacture a "does not parse" for a file it could not read. Measured here: sh -n
    # tolerated C:\\... and bash -n did not. A repo-relative path has no drive letter
    # to mangle and is the one form every shell accepts on every platform, so that is
    # what is passed. cwd is ROOT, so the relative path resolves correctly.
    rel = path.relative_to(root).as_posix()
    cmd = parser_for(path) + [rel]
    try:
        r = subprocess.run(cmd, cwd=root, capture_output=True, text=True,
                           errors="replace")
    except OSError as exc:
        return False, f"could not run {cmd[0]}: {exc}"
    if r.returncode == 0:
        return True, ""
    # A spawn that failed to START is not a parse verdict. bash and sh both print
    # their syntax diagnostics to stderr, so a reason that is not there means the
    # interpreter never ran, and a host that can fail to start its own shell must
    # not be able to produce a red gate for a file that parses. Retrying the same
    # absolute command separates the two: the flaky WSL launcher either works on
    # the retry or never worked, and a real syntax error reproduces every time.
    reason = (r.stderr or r.stdout or "").strip()
    if not _looks_like_parse_output(reason):
        r = subprocess.run(cmd, cwd=root, capture_output=True, text=True,
                           errors="replace")
        if r.returncode == 0:
            return True, ""
        reason = (r.stderr or r.stdout or "").strip()
        if not _looks_like_parse_output(reason):
            return False, (f"{cmd[0]} did not run, so this file is UNVERIFIED "
                           f"-- the result says NOTHING about its syntax: {reason}")
    return False, reason


def _looks_like_parse_output(reason: str) -> bool:
    """Whether `reason` is a shell's own diagnostic rather than a spawn failure.

    bash and sh put syntax errors on stderr and name the line. A Windows launch
    failure arrives on stdout in UTF-16LE, which decodes to NUL-interleaved text
    with no line number, and names a Windows error code. Keying on the absence of
    a line reference is what makes this work for both: it does not need to
    enumerate the ways a host can fail to spawn a process.
    """
    if not reason:
        return False
    if "\x00" in reason:
        return False
    return bool(re.search(r"line \d+", reason))


def self_test() -> int:
    """Proves the property on a file this writes under target/, then removes.

    Not a pure-string case because the property is about the PARSER, not a regex:
    a self-test that only checked argument construction would pass with a
    check() that could not detect anything. The file is created in a directory
    this gate already scans, so it also demonstrates that a broken file is
    FOUND -- and it is deleted in a finally block, because a self-test that
    leaves a broken shell script in scripts/ would fail this gate for real.
    """
    bad: list[str] = []

    # BOTH SCOPE PATHS MUST AGREE ON TRACKED FILES, and this is here because of what
    # happened on 2026-09-29: the no-git fallback went unexercised for its whole life
    # and held two bugs -- an undefined VENDORED that raised NameError, and a
    # startswith(".git") filter that swallowed all four git hooks, so it found 56 where
    # the git path found 60. Both surfaced only by forcing the branch with a throwaway
    # probe, and deleting that probe put the branch back to unexercised. So the branch
    # is exercised HERE, on every run, as a DIFFERENTIAL against the FULL FILE SETS,
    # not just the counts.
    #
    # The asymmetry below is measured semantics, not a softening, and both halves were
    # earned in the field:
    #
    #   * MISSING (the fallback skips a file the git path checks) is ALWAYS a failure:
    #     that is the historical scope bug, twice over -- the hooks swallow above, and
    #     the *.sh glob that missed seven shebang-only scripts before the shebang rule.
    #   * EXTRA (the fallback lists a file the git path does not) is a NOTE, not a
    #     failure. The git path is "every TRACKED shell file", so by construction every
    #     extra is UNTRACKED -- scratch debris, never a scope bug. Failing here was
    #     measured 2026-11-08: this session's own .agents/nextest-run.sh (untracked,
    #     and .agents is only PARTLY gitignored) failed this self-test while the tree
    #     was fine -- the same false-positive class the probe block two cases down
    #     documents for target/, defeated there by probe placement and not by any
    #     scope property. .agents cannot take the VENDORED-name fix that scratch/ took,
    #     because it holds 144 TRACKED files (3 of them .sh) and name-listing it would
    #     make the no-git fallback skip real files on a git-less checkout -- exactly
    #     the degradation the comment at the VENDORED tuple forbids. So the note keeps
    #     the visibility and drops the false red, and the case below pins the class.
    import subprocess as _sp
    _real_run = _sp.run
    _git_set = {str(p) for p in targets()}
    try:
        def _no_git(*a, **k):
            raise OSError("self-test: pretend git is absent")
        _sp.run = _no_git
        _fb_set = {str(p) for p in targets()}
    except OSError as exc:
        _fb_set = None
        bad.append("the no-git fallback raised instead of falling back: " + str(exc))
    finally:
        _sp.run = _real_run
    if _fb_set is not None:
        _missing = sorted(_git_set - _fb_set)
        _extra = sorted(_fb_set - _git_set)
        if _missing:
            bad.append("the no-git fallback SKIPS " + str(len(_missing)) + " tracked shell "
                       "file(s) the git path checks: " + ", ".join(
                           Path(m).relative_to(ROOT).as_posix() for m in _missing[:6]))
        if _extra:
            print("self-test note: the no-git fallback also sees " + str(len(_extra)) +
                  " untracked shell file(s) the git path does not -- untracked debris, "
                  "not a scope bug (e.g. " + ", ".join(
                      Path(m).relative_to(ROOT).as_posix() for m in _extra[:3]) + ")",
                  file=sys.stderr)

    # THE 2026-11-08 EVENT, PINNED AS A CASE: an untracked .sh planted under .agents/
    # (the directory this repo designates as live agent scratch -- AGENTS.md's
    # clean -x measurement names it) must show up as an EXTRA of the differential,
    # never as a MISSING file, and must leave this self-test green. Before the extras
    # downgrade above this case could not exist: the plant itself failed the
    # differential, which is exactly how the r117 scratch was found. The middle
    # assertion also pins that .agents must NOT enter VENDORED: the fallback has to
    # keep seeing shell files there, tracked or not.
    _agents = ROOT / ".agents"
    _agents.mkdir(parents=True, exist_ok=True)
    _scope_probe = _agents / "_syntax_scope_probe.sh"
    try:
        _scope_probe.write_text("#!/usr/bin/env sh\necho ok\n", encoding="utf-8", newline="\n")
        _probe_git = {str(p) for p in targets()}
        try:
            _sp.run = _no_git
            _probe_fb = {str(p) for p in targets()}
        finally:
            _sp.run = _real_run
        # The TRACKED assertion is only meaningful where git genuinely works. The
        # sabotage harness's relocation control measured this on 2026-11-08: its staged
        # copy has no .git, targets() walks there, and the probe is trivially "seen" --
        # asserting not-tracked in that world fails the self-test for a reason that has
        # nothing to do with scope. The two assertions below stay unconditional: they
        # hold in both worlds and are the ones that pin the VENDORED ban.
        _git_here = True
        try:
            subprocess.run(["git", "-C", str(ROOT), "ls-files", "-z"],
                           capture_output=True, check=True)
        except (OSError, subprocess.CalledProcessError):
            _git_here = False
        if _git_here and str(_scope_probe) in _probe_git:
            bad.append(".agents probe must not be TRACKED (git saw it) -- fixture broken")
        if str(_scope_probe) not in _probe_fb:
            bad.append("the no-git fallback must still see an untracked .agents shell "
                       "file -- a VENDORED-style skip here would hide tracked files on "
                       "git-less checkouts")
        if _probe_git - _probe_fb:
            bad.append("planting an untracked probe must not make the fallback SKIP any "
                       "tracked file")
    finally:
        if _scope_probe.exists():
            _scope_probe.unlink()

    # THE PROBE MUST NOT LAND IN THE TREE THIS GATE SCANS. It used to be
    # ROOT / "scripts" / "_syntax_selftest_tmp.sh" -- inside scripts/, which is exactly
    # what this file enumerates. Two real consequences, measured 2026-10-23:
    #
    #   1. Below, this file writes an INTENTIONALLY BROKEN script (unterminated quote) and
    #      leaves it on disk for a moment. Any concurrent run of the PLAIN checker -- which
    #      check.sh also runs, as a step PAIR -- can read that half-written file and report
    #      a PARSE ERROR on a tree that is fine.
    #   2. The differential ABOVE compares the git count with the no-git count. An untracked
    #      probe present during that comparison makes the two disagree and fails the
    #      self-test for a reason that is not a scope bug.
    #
    # A ten-trial reproduction attempt did not trigger (1), so it is reported as LATENT
    # rather than demonstrated -- but the write is real and the window is wider than the
    # trial. Moving the probe under target/ removes the hazard without weakening a single
    # assertion: check() takes any path, and target/ is gitignored, so the git path never
    # counted the probe anyway. The differential above is unaffected because it runs
    # BEFORE this block.
    _scratch_dir = ROOT / "target"
    _scratch_dir.mkdir(parents=True, exist_ok=True)
    scratch = _scratch_dir / "_syntax_selftest_tmp.sh"
    try:
        scratch.write_text("#!/usr/bin/env sh\nset -e\necho ok\n", encoding="utf-8", newline="\n")
        ok, why = check(scratch)
        if not ok:
            bad.append("a well-formed script must parse: " + why)

        scratch.write_text("#!/usr/bin/env sh\nif [ 1 -eq 1 ]\nthen echo 'unterminated\n", encoding="utf-8", newline="\n")
        ok, why = check(scratch)
        if ok:
            bad.append("a script with an unterminated string must NOT parse")
        elif not why:
            bad.append("a parse failure must carry the parser's message")

        # A missing PARSE message is as much a defect as a missing detection: a gate
        # that reports "does not parse" for a file it could not read teaches its reader
        # to ignore it. Covered by the second case above, which asserts why is non-empty.

        # THE REGRESSION THIS GATE WAS BORN FROM, kept as a case so it can never come
        # back silently. Bash treats # as a comment only when it STARTS a word, so a
        # "fi" written flush against its trailing comment lexes as ONE token, the
        # enclosing if never closes, and the parser reports the failure at END OF FILE
        # -- 65 lines away, with every keyword, quote, brace and $( in the file
        # balancing. That is the whole reason this file exists: the defect was
        # invisible to reading and to every balance check, and only "bash -n" saw it.
        glued = "#!/usr/bin/env bash\nif [[ 1 -eq 1 ]]; then\n  echo yes\nfi# trailing comment\n"
        scratch.write_text(glued, encoding="utf-8", newline="\n")
        ok, _why = check(scratch)
        if ok:
            bad.append("a 'fi' glued to a trailing comment must NOT parse "
                       "(# starts a comment only at a word boundary)")

        # The same file with the separator restored DOES parse, so the case above is
        # pinning the lexer and not something incidental about the fixture.
        fixed = glued.replace("fi# trailing comment", "fi\n# trailing comment")
        scratch.write_text(fixed, encoding="utf-8", newline="\n")
        ok, why = check(scratch)
        if not ok:
            bad.append("the same file with fi separated from its comment must parse: " + why)

        # The OTHER HALF of the same fix, and it needs a DIFFERENT kind of case. The
        # spawn-failure case below patches subprocess.run, so it is blind to WHICH
        # executable gets chosen and cannot see a regression to the bare name -- proven
        # by mutation: reverting _interpreter() to `return _INTERPRETERS[name]` left the self-test green
        # until this case existed. It reads the command off a real invocation instead.
        # Where two `bash`es are on PATH the bare name is ambiguous by construction, so
        # the assertion is the property rather than a literal: when the name resolves to
        # a real file, the command must carry that file's path, not the name.
        _cmd = parser_for(scratch)
        _which = shutil.which(os.path.basename(_cmd[0]))
        if _which and _cmd[0] == os.path.basename(_cmd[0]):
            bad.append(f"parser_for spawned the bare name {_cmd[0]!r} while PATH "
                       f"resolves it to {_which!r}; the two can be different programs")
        del _which

        # A SPAWN THAT FAILED TO START MUST NOT BE REPORTED AS A PARSE ERROR, and the
        # reason it needs a case is that the defect was a FLAKY HOST, not a broken
        # file: on Windows a bare `bash` intermittently resolved to the WSL launcher
        # instead of Git Bash, and the gate printed
        #
        #     PARSE ERROR in scripts/release/wrangler-deploy.sh
        #     A   c   o   n   n   e   c   t   i   o   n       a   t   t   e   m   p   t
        #     Error code: Bash/Service/0x8007274c
        #
        # for a script that parses, blaming a DIFFERENT file each run. So the case
        # forces a non-parse failure and asserts the reason says UNVERIFIED. A gate
        # that manufactures findings trains its reader to dismiss real ones.
        _real_run2 = subprocess.run

        class _DeadInterpreter:
            returncode = 1
            stdout = "A\x00 \x00B\x00a\x00s\x00h\x00/\x00S\x00e\x00r\x00v\x00i\x00c\x00e\x00"
            stderr = ""

        def _spawn_died(*a, **k):
            return _DeadInterpreter()

        try:
            scratch.write_text("#!/usr/bin/env bash\necho ok\n", encoding="utf-8", newline="\n")
            subprocess.run = _spawn_died
            ok, why = check(scratch)
            if ok:
                bad.append("a file whose interpreter never ran must NOT be reported "
                           "as parsing")
            elif "UNVERIFIED" not in why:
                bad.append("a spawn failure must be reported as UNVERIFIED, not as a "
                           f"parse error; got: {why[:120]}")
            elif "did not parse" in why.lower() or "parse error" in why.lower():
                bad.append("a spawn failure must not be worded as a parse failure: "
                           f"{why[:120]}")
        finally:
            subprocess.run = _real_run2
            scratch.write_text("#!/usr/bin/env bash\necho ok\n", encoding="utf-8", newline="\n")

        # The classifier is exercised directly too, because the case above can only
        # reach it through check(), and a change to either half alone should fail.
        for good, why_ok in (("/x.sh: line 3: unexpected end of file", True),
                             ("scripts/x.sh: line 12: syntax error near unexpected token", True),
                             ("A\x00 \x00E\x00r\x00r\x00o\x00r\x00 \\x00c\x00o\x00d\x00e\x00", False),
                             ("", False),
                             ("bash: cannot execute: required file not found", False)):
            if _looks_like_parse_output(good) is not why_ok:
                bad.append(f"_looks_like_parse_output({good[:48]!r}) should be {why_ok}")

        # THE SCOPE RULE ITSELF. is_shell() decides WHICH files this gate parses, and it
        # was never called by any case here -- blanking it to "return None" left this
        # self-test green (measured 2026-10-24 by scripts/sabotage-selftests.py, which
        # reported this file SURVIVED on exactly that function). It is not a helper: a
        # rule that answers False for everything makes the gate parse ZERO files and
        # report a clean tree, which is the same anti-zero shape as the digest gate.
        #
        # The claim is the SHEBANG, not the .sh suffix (the docstring records seven
        # tracked scripts the suffix rule got wrong), so both directions are pinned.
        _probe_dir = ROOT / "target" / "_syntax_selftest_scope"
        _probe_dir.mkdir(parents=True, exist_ok=True)
        for _name, _text, _want in (
            ("a.sh",      "#!/usr/bin/env bash\necho ok\n", True),
            ("b.sh",      "#!/bin/sh\necho ok\n",           True),
            ("hooks/run", "#!/bin/sh\necho ok\n",           True),
            ("c.sh",      "echo no shebang\n",              False),
            ("d.sh",      "#!/usr/bin/env python3\nprint(1)\n", False),
            ("e.txt",     "",                               False),
        ):
            _p = _probe_dir / _name
            _p.parent.mkdir(parents=True, exist_ok=True)
            _p.write_text(_text, encoding="utf-8", newline="\n")
            if is_shell(_p) is not _want:
                bad.append(f"is_shell({_name!r}) should be {_want}")
        # A file that cannot be opened is not a shell script, and must not raise.
        if is_shell(_probe_dir / "does-not-exist.sh") is not False:
            bad.append("is_shell on a missing file must be False")
    finally:
        if scratch.exists():
            scratch.unlink()
        # The scope probes are removed with the same rule as the parse probe: a self-test
        # that leaves files in the tree it scans is a gate that fails itself.
        _leftovers = ROOT / "target" / "_syntax_selftest_scope"
        if _leftovers.exists():
            shutil.rmtree(_leftovers, ignore_errors=True)

    if scratch.exists():
        bad.append("self-test left a scratch file behind")
    if (ROOT / "target" / "_syntax_selftest_scope").exists():
        bad.append("self-test left the scope probes behind")
    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    print("SELF-TEST OK (15 cases, no files left behind)")
    return 0



def shell_ladder() -> int:
    """r215: the root contract, graded on fixtures through main(argv, root).

    Every rung names the tree by the root parameter; a root-dropping main
    grades THIS checkout instead, which parses clean, so rung 1's rc 1 kills
    it. A fixture is deliberately repo-less, so every rung rides the
    filesystem fallback of targets() (is_shell + the VENDORED skip) -- the
    branch the 2026-09-29 edit deleted unnoticed, which only a deliberate
    exercise of THIS path caught.
    """

    def run(root, *argv):
        out, err = io.StringIO(), io.StringIO()
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                rc = main(argv=list(argv), root=str(root))
        except SystemExit as se:
            return se.code, out.getvalue() + err.getvalue()
        return rc, out.getvalue() + err.getvalue()

    rung_n = iter(range(1000))

    def build(tmp, *, broken=False, sample=False, bashy=False):
        root = Path(tmp) / ("mini%d" % next(rung_n))
        (root / "scripts").mkdir(parents=True, exist_ok=True)
        (root / "scripts/good.sh").write_text("#!/bin/sh\necho ok\n",
                                              encoding="utf-8", newline="\n")
        if broken:
            (root / "scripts/broken.sh").write_text("#!/bin/sh\nif true; then\n",
                                                    encoding="utf-8", newline="\n")
        if sample:
            (root / ".githooks").mkdir(parents=True, exist_ok=True)
            (root / ".githooks/pre-commit.sample").write_text(
                "#!/bin/sh\nif true; then\n", encoding="utf-8", newline="\n")
        if bashy:
            (root / "scripts/bashy.sh").write_text(
                "#!/usr/bin/env bash\narr=(one two three)\necho \"${arr[1]}\"\n",
                encoding="utf-8", newline="\n")
        return root

    shell = 0
    with tempfile.TemporaryDirectory() as tmp:
        # rung 1 IS the killing rung: broken.sh exists only in the fixture, so
        # a root-dropping main grades the real checkout, parses IT clean, and
        # returns 0 where the fixture returns 1
        root = build(tmp, broken=True)
        rc, text = run(root)
        if rc != 1 or "PARSE ERROR in scripts/broken.sh" not in text:
            print("  x rung 1: a fixture parse error must fail rc 1, named "
                  "root-relative (rc=%r tail=%r)" % (rc, text[-170:]),
                  file=sys.stderr)
            return 1
        shell += 1
        # rung 2: a clean fixture parses, counted through the root
        root = build(tmp)
        rc, text = run(root)
        if rc != 0 or "1 shell entry point(s) parse" not in text:
            print("  x rung 2: one good script must read OK rc 0 (rc=%r "
                  "tail=%r)" % (rc, text[-170:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 3: a BROKEN .githooks/*.sample is documentation of a hook the
        # repo does not run -- excluded by name, so the fixture stays green
        root = build(tmp, sample=True)
        rc, text = run(root)
        if rc != 0 or "1 shell entry point(s) parse" not in text:
            print("  x rung 3: a broken .sample must be excluded, fixture "
                  "green (rc=%r tail=%r)" % (rc, text[-170:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 4: the shebang is honoured -- a bash-only array parses under
        # bash -n and must not be reported against /bin/sh
        root = build(tmp, bashy=True)
        rc, text = run(root)
        if rc != 0 or "2 shell entry point(s) parse" not in text:
            print("  x rung 4: a bash-shebang file must parse under bash rc 0 "
                  "(rc=%r tail=%r)" % (rc, text[-170:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 5: an EMPTY corpus refuses rc 2, never a vacuous OK. If the
        # scope rule (is_shell/targets) ever breaks so it finds nothing,
        # "0 shell entry point(s) parse" rc 0 would report a clean tree
        # while parsing none of it -- the anti-zero shape the sister gate
        # verify-ps-syntax.py already refuses (its rung 5). Measured before
        # this rung existed: an empty fixture root returned rc 0.
        root = Path(tmp) / "empty-fixture"
        root.mkdir(parents=True, exist_ok=True)
        rc, text = run(root)
        if rc != 2 or "REFUSED" not in text or "no shell entry point" not in text:
            print("  x rung 5: an empty corpus must refuse rc 2, not pass "
                  "vacuously (rc=%r tail=%r)" % (rc, text[-170:]),
                  file=sys.stderr)
            return 1
        shell += 1
        # rung 6: a fixture holding ONLY a broken .sample is likewise an
        # empty corpus (rung 3 excludes samples), so it refuses rc 2 --
        # it must neither pass rc 0 nor report the sample as a parse error.
        root = Path(tmp) / "sample-only-fixture"
        (root / ".githooks").mkdir(parents=True, exist_ok=True)
        (root / ".githooks/pre-commit.sample").write_text(
            "#!/bin/sh\nif true; then\n", encoding="utf-8", newline="\n")
        rc, text = run(root)
        if rc != 2 or "REFUSED" not in text or "PARSE ERROR" in text:
            print("  x rung 6: a sample-only fixture is an empty corpus and "
                  "must refuse rc 2 without a parse error (rc=%r tail=%r)"
                  % (rc, text[-170:]), file=sys.stderr)
            return 1
        shell += 1

    print("SHELL-SYNTAX SHELL LADDER OK (%d cases through argv and root, "
          "no repository file touched)" % shell)
    return 0


def main(argv: list[str] | None = None, root: str | None = None) -> int:
    # r215: the r166 contract. argv is explicit (a caller must be able to pass
    # a fixture's verdict line without sys.argv leaking in); root names the
    # tree to grade, and it moves EVERY evidence source together -- targets(),
    # check()'s cwd and the relative path in the PARSE ERROR print all derive
    # from one base, so no rung can pass while grading the wrong tree.
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true",
                    help="Run this checker's cases and exit.")
    args = ap.parse_args(argv)
    if args.self_test:
        rc = self_test()
        if rc:
            return rc
        return shell_ladder()

    base = ROOT if root is None else Path(root).resolve()
    files = targets(base)
    if not files:
        # Anti-zero floor (ladder rungs 5-6): zero files found means the
        # scope rule starved, not that the tree parses. Refuse rc 2, the
        # same verdict verify-ps-syntax.py gives an empty .ps1 corpus.
        print("verify-shell-syntax: REFUSED -- no shell entry point was "
              "found, so nothing was parsed. A clean run is "
              "indistinguishable from a starved one.", file=sys.stderr)
        return 2
    found = False
    checked = 0
    for p in files:
        checked += 1
        ok, why = check(p, base)
        if not ok:
            found = True
            print(f"verify-shell-syntax: PARSE ERROR in {p.relative_to(base).as_posix()}")
            for line in why.splitlines()[:6]:
                print("    " + line)
    if found:
        # Was advisory 2026-09-29 for one round while scripts/dev/profile.sh was red, then
        # FLIPPED TO BLOCKING in the same day once the cause was found and fixed. The
        # advisory window existed because a red check.sh fails for everyone on every
        # run, and a gate that is always red gets muted -- losing the finding AND the
        # gate. It was not a softening: the finding printed on every run throughout, and
        # the flip condition was written down before the fix existed.
        #
        # THE BUG THAT COST THE WINDOW, because it will recur: profile.sh line 151 read
        # `fi# -- Build and run command`. Bash only treats # as a comment when it
        # STARTS a word, so `fi#` lexes as one token, not as `fi` plus a comment. The
        # enclosing `if` therefore never got its `fi`, and bash reported the failure at
        # END OF FILE -- 65 lines away from the cause, with every keyword, quote, brace
        # and $( in the file balancing. A defect that reports 65 lines from its cause is
        # the reason this gate exists: without `sh -n` nothing would have run, so nothing
        # would have said so.
        #
        # THE MEASUREMENT TRAP that hid it for a round: a per-line strip of #.*$ to drop
        # comments eats the `$#` in `while [[ $# -gt 0 ]]; do`, deleting the loop and
        # making the file look badly unbalanced. Strip FULL-LINE comments only.
        #
        # FLIP CONDITION: scripts/dev/profile.sh parses. Until then this stays advisory,
        # and the finding is printed on every run so it cannot be forgotten.
        #
        # WHAT IS RULED OUT about scripts/dev/profile.sh, measured 2026-09-29, so the
        # next person does not re-derive it:
        #   * a missing fi -- block depth nets to 0 at EOF (if/fi, case/esac, while/do/done)
        #   * an unterminated quote -- every line has an even count of ' and of "
        #   * an unterminated $( -- all 24 apparent mismatches are plain ) in comments,
        #     case patterns and array literals
        #   * CRLF -- no CR in the file as read
        #   * non-ASCII -- an ASCII-folded copy of the file fails at the SAME line 216, so
        #     the box-drawing comment rules are not the cause
        # Note the trap: a naive per-line strip of #.*$ eats the $# in
        #   while [[ $# -gt 0 ]]; do
        # and makes this file look badly unbalanced. Strip FULL-LINE comments only.
        # What is left is the grammar itself, so re-read the raw bytes around any suspect
        # line rather than the rendered text.
        # BLOCKING since round 240. The FLIP CONDITION above ("scripts/dev/profile.sh
        # parses") was met long ago — measured 2026-10-26 the whole tree parses, 63/63 —
        # but the flip was never applied to the RETURN, so this branch printed the
        # finding and then exited 0. Proven by mutation: append an unbalanced `if true;
        # then` to scripts/android/android-preflight.sh and the script announces "PARSE ERROR"
        # and exits 0. A gate that reports a defect and returns success is the defect.
        print("verify-shell-syntax: FAILED — see the parse error(s) above.")
        return 1
    print(f"verify-shell-syntax: OK — {checked} shell entry point(s) parse.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
