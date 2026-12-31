#!/usr/bin/env python3
"""verify-root-policy.py — gate the repo root against regrowth (P8).

Why this exists. The root-junk census (todo-project-folder-restructure.md §5,
Pile C) found scratch artifacts that survive precisely because they are
gitignored: `git status` stays clean, so nothing ever prompts a look — and on a
branch where several agents commit in parallel, clean status output is a
coordination primitive. Worse, EMPTY directories are invisible to git even
unignored: git neither tracks nor reports them, so no git-based check can see
that class at all. This gate is the only detector for both.

What it enforces (§5 "Root holds only files a tool discovers by name at the
project root, plus the four human entry points"):

  1. every FILE directly in the repo root must be in the static allowlist
     below. A new root file is a conscious policy decision: extend the list in
     the same commit that adds the file. Gitignored regrowth of the deleted
     Pile C artifacts (`pr_body.md`, `skill-drift-report.md`, `.dsh-*.log`,
     root `__pycache__/`) fails here even though git stays silent about it.
     `.env` is deliberately allowed: it is the gitignored local secrets file
     documented in AGENTS.md, not scratch.
  2. no EMPTY directory anywhere the sweep walks (the plan's own `find`
     exclusions: `.git`, `node_modules`, and any `target` directory — build
     output is not structure). `find` is the only detector for this class, so
     the gate performs the walk itself.

Local-only by design: it inspects the working tree, so it runs from check.sh
and pre-commit is deliberately not lengthened. Not in CI — a runner's checkout
may legitimately carry ephemera this repo does not own.

Run:  python3 scripts/verify/verify-root-policy.py [--self-test]
"""
from __future__ import annotations

import os
import subprocess
import sys
import tempfile
from pathlib import Path, PurePath

#: Where fixture trees are written when the host sets a temp variable (a confined
#: host denies its default temp); unset leaves tempfile's own default in force
#: (the r166 contract, shared with verify-plugin-guide-parity.py and
#: verify-runner-claims.py).
TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root this file's fixtures go under (None = system default), created.

    The makedirs is the r250 lesson: a scratch dir removed between runs otherwise
    makes EVERY fixture fail before it grades anything. exist_ok keeps the common
    case a no-op.
    """
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root


ROOT = Path(__file__).resolve().parents[2]

# §5 Pile A (tool discovery by filename at the root) + the four human entry
# points + the owner's working `.md` files (P5: deliberately at the root) +
# `.env` (gitignored local secrets, documented in AGENTS.md). Names, not
# patterns: a root file must be named here to exist.
ROOT_FILE_ALLOWLIST = frozenset({
    # Tool contracts — root lookup by filename, moving one breaks the tool.
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "deny.toml",
    # clippy.toml is resolved by name from the workspace root by Clippy
    # itself (and by external Clippy runners); added in b276ca736 to pin
    # thresholds at upstream defaults, so moving it would unpin them.
    "clippy.toml",
    ".gitignore", ".gitattributes", ".dockerignore", ".editorconfig",
    ".gitleaks.toml", ".trivyignore",
    # DeepSource reads .deepsource.toml from the repo root by name; the UI/Python
    # coverage configuration is only valid there (user request, 2026-12-26).
    ".deepsource.toml",
    ".tarpaulin.toml", ".env.example",
    # .nvmrc is a tool contract in the strictest sense: `nvm use` looks for it BY
    # NAME in the current directory and walks UP, so at the root it is what a
    # contributor gets standing in the repo. Three sources cite it as "the root
    # .nvmrc" (scripts/deploy-website.bat:17, scripts/release/wrangler-deploy.sh:88,
    # website/scripts/prebuild.mjs:87), so moving it would invalidate them.
    ".nvmrc",
    # Human entry points.
    # README-technical.md is the developer-facing technical README (repository
    # structure, technology stack, commands). It was README-3.md until
    # 2026-10-02 -- a merge-conflict suffix -- and it is the ONLY document in the
    # repo carrying a Technology Stack table or a repo-root Repository Structure
    # tree, so it belongs with the entry points, not beside README.md.
    # README-bahasa.md is the Bahasa Indonesia product README, added with the
    # README slim in f130fe40b8 (2026-12-25): README.md:22 links it as
    # ./README-bahasa.md and it links back to ./README.md, so it is a human
    # entry point beside README.md, not a docs/ page.
    # SECURITY.md (same commit) is GitHub's name-resolved security-policy
    # contract: the Security tab / advisory flow resolves that exact name at
    # the root, and both READMEs link ./SECURITY.md (README.md:216,
    # README-bahasa.md:167) for private vulnerability reporting. Moving it
    # would break the name contract and both links.
    "README.md", "README-bahasa.md", "README-technical.md", "CHANGELOG.md",
    "CONTRIBUTING.md", "LICENSE", "AGENTS.md", "ARCHITECTURE.md", "DSH.md",
    "SECURITY.md",
    # Moved out 2026-12-07 (docs/plans/_active/plan-docs-system-and-budget.md P2, owner ruling): the
    # owner plan docs that sat here now live under docs/plans/_active/ and
    # docs/plans/_done/ with their lifecycle tokens intact. The names are removed
    # DELIBERATELY, not tidied: this gate must fail again if a plan file is dropped
    # back at the root, because the root set regenerated under exactly that pressure
    # (a new root todo appeared between two measurements on 2026-12-07). Names-not-
    # patterns cuts both ways -- removing an entry is as much a decision as adding one.
    # `todo.md` STAYS here: allowlisted 2026-11-09 and still the owner's working
    # todo at the root.
    "todo.md",

    # Measured exception (§5): the live badge copy lives on the
    # stats-badge branch (.github/workflows/stats.yml) and is not tracked
    # on main; this name stays allowlisted because the local generators
    # (scripts/dev/stats.py, stats.ps1, scripts/check.ps1) write
    # ./stats.json by default for inspection.
    "stats.json",
    # Tracked Tauri updater public key (Pile D: rename pending with its owner).
    "kasirmu-updater.key.pub",
    # Gitignored local secrets — sanctioned, not scratch.
    ".env",
    # Gitignored output of `.agents/skills/skill-drift-guard/scripts/detect.sh`,
    # which writes it at the repo root by design (its own `REPORT` constant).
    # Nothing here is committed; like `.env`, it is sanctioned tool state.
    "skill-drift-report.md",
    # Gitignored E2E build stamps, written at the root by `scripts/run-e2e.mjs`
    # (its `BUILD_STAMPS_PATH`; .gitignore:25) so that a cached `docker build`
    # can still clear the stale-image guard -- a cache hit's bytes ARE the current
    # sources. The stamp is advisory: losing it re-arms the stale verdict, it never
    # produces a false-fresh one, which is why a read-only checkout still runs E2E.
    # The class this gate exists for is scratch that regenerates at the root; this
    # file regenerates at the root BY DESIGN, so it is NAMED like the sanctioned
    # tool state above rather than left to redden a local `check.sh` after every
    # E2E run. Allowlisted 2026-12-10, when step 01 was red on this file alone:
    # the writer arrived in `949bbc73b` with the .gitignore line and no entry here.
    ".e2e-image-stamps.json",
    # macOS Finder's per-directory index. Gitignored (.gitignore:103), never
    # committed, and rewritten by the OS whenever Finder opens the folder -- the same
    # derived-tool-state class as the entries above, so it is NAMED rather than
    # deleted (deleting it is a no-op: Finder writes it back). Allowlisted 2026-12-08,
    # when the gate turned red on this file alone.
    ".DS_Store",
    # Owner plan docs: NONE are listed. The root-plan names were removed
    # DELIBERATELY on 2026-09-28 (see the comment above `todo.md`), so a plan file
    # dropped at the root fails this gate until it moves under `docs/plans/`. That is
    # the intended behaviour, and it is why this gate is red on `todo-pricing-model.md`
    # as of 2026-12-08: tracked debt for its owner, not an oversight.







})

# Directories the empty-dir sweep must not descend into. `.git` is git's own;
# `node_modules` and `target*` are build/dependency output the plan's find
# exclusions name; `.vscode` is editor-recreated by VS Code on open; `.wrangler`
# is Cloudflare tool state, the same tool-owned ephemera class as `.freebuff`.
SWEEP_SKIP_DIRS = {".git", "node_modules", "target", "target-release", ".vscode",
                   ".wrangler"}


def gitignored_dirs(root: Path) -> set[str]:
    """Directories git ignores outright, as posix relpaths under `root`.

    The empty-dir rule exists because git cannot track an empty directory, so
    one inside a *tracked* tree silently vanishes from the repo. A tree git
    already ignores wholesale is the opposite case: git sees nothing there
    whether it is empty or not, so flagging it is noise. Measured 2026-09-19 —
    112 of that day's 116 findings were empty Gradle output under
    `apps/mobile-tauri/gen/android/**/build/`, ignored by
    `apps/mobile-tauri/gen/android/.gitignore:11`.
    """
    try:
        proc = subprocess.run(
            ["git", "ls-files", "--others", "--ignored",
             "--exclude-standard", "--directory"],
            cwd=str(root), capture_output=True, text=True, check=False,
        )
    except OSError:
        return set()
    if proc.returncode != 0:
        return set()
    return {line.rstrip("/") for line in proc.stdout.splitlines() if line.strip()}


def check(root: Path) -> list[str]:
    """Pure over a root path. -> findings, one per violated policy."""
    findings: list[str] = []
    ignored = gitignored_dirs(root)

    for entry in sorted(root.iterdir(), key=lambda p: p.name):
        if entry.name in (".git",) or not entry.is_file() or entry.is_symlink():
            continue
        if entry.name in ROOT_FILE_ALLOWLIST:
            continue
        findings.append(
            f"stray root file: {entry.name} - root holds only name-resolved "
            f"tool contracts and the owner's entry files (plan section 5); add "
            f"it to ROOT_FILE_ALLOWLIST in scripts/verify/verify-root-policy.py if it belongs. "
            f"A locally redirected census output is the other case and does NOT belong: "
            f"the CI runner gets its own workspace, so `verify-ci-docs-drift.py > drift.log` "
            f"and an llvm-cov report are runner-only artifacts no commit adds - delete the "
            f"stale file instead of allowlisting it (scripts/dev/probe-ci-locally.py:24 "
            f"documents the same removal, best-effort only)"
        )

    for dirpath, dirnames, filenames in os.walk(root, topdown=True):
        rel = PurePath(dirpath).relative_to(root)
        parts = rel.parts
        dirnames[:] = [
            d for d in dirnames
            if d not in SWEEP_SKIP_DIRS
            and (rel / d).as_posix() not in ignored
        ]
        # A directory is empty when it holds no files and no surviving
        # subdirectories; checking bottom-up would be equivalent, but with
        # topdown pruning every empty leaf reports exactly once, here.
        if parts and not dirnames and not filenames:
            findings.append(f"empty directory: {rel.as_posix()} - git cannot see it; remove it")

    return findings


_SHELL_ACTIVE = False   # r174: the --self-test passthrough case re-enters
                        # self_test() through main(); without this guard that
                        # recurses until the stack dies.


def self_test() -> int:
    """Prove the two checks bite, over synthetic trees."""
    global _SHELL_ACTIVE
    failures: list[str] = []

    def tree(build) -> Path:
        tmp = Path(tempfile.mkdtemp())
        build(tmp)
        return tmp

    clean = tree(lambda t: None)
    if check(clean):
        failures.append("clean fixture reported findings — the gate is always-on")

    stray = tree(lambda t: (t / "pr_body.md").write_text("scratch"))
    if "pr_body.md" not in "".join(check(stray)):
        failures.append("a Pile C regrowth at the root was not flagged")

    allowed = tree(lambda t: (t / ".env").write_text("K=V"))
    if check(allowed):
        failures.append(".env, a sanctioned gitignored file, was flagged")

    # The E2E build-stamp file is the same class as .env above, and it crossed the
    # gate on 2026-12-10 when its writer landed without this entry. Pinned so that
    # removing the allowlist name reddens the self-test, not just a local check.sh.
    stamps = tree(lambda t: (t / ".e2e-image-stamps.json").write_text('{"img": 1}'))
    if check(stamps):
        failures.append("the E2E build-stamp file, sanctioned gitignored tool state, was flagged")

    empty = tree(lambda t: (t / "ghost").mkdir())
    if not any("empty directory: ghost" in f for f in check(empty)):
        failures.append("an empty directory was not flagged")

    nested = tree(lambda t: (t / "a/target/b").mkdir(parents=True))
    if any(f.startswith("empty directory: a/target") for f in check(nested)):
        failures.append("the sweep walked into a target/ tree it must skip")

    tool_owned = tree(lambda t: (t / ".wrangler/tmp/x").mkdir(parents=True))
    if any(".wrangler" in f for f in check(tool_owned)):
        failures.append("the sweep walked into tool-owned .wrangler state")

    # r174: main()'s shell -- argv and root graded against tempdir fixtures,
    # the r166..r173 pattern. check() itself is already fixture-graded above;
    # these pin the exit mapping (0/1/2) and the argv passthrough.
    import contextlib as _ctxlib
    import io as _io
    def _shell(argv, build):
        tmp = Path(tempfile.mkdtemp())
        build(tmp)
        out, err = _io.StringIO(), _io.StringIO()
        with _ctxlib.redirect_stdout(out), _ctxlib.redirect_stderr(err):
            rc = main(argv=argv, root=tmp)
        return rc, out.getvalue() + err.getvalue()
    rc, text = _shell([], lambda t: (t / "pr_body.md").write_text("scratch"))
    if rc != 1 or "pr_body.md" not in text or "1 finding(s)" not in text:
        failures.append(f"a stray root file must exit 1 naming it (rc={rc} text={text[-100:]!r})")
    rc, text = _shell([], lambda t: None)
    if rc != 0 or "clean" not in text:
        failures.append(f"a clean fixture must exit 0 (rc={rc} text={text[-100:]!r})")
    out, err = _io.StringIO(), _io.StringIO()
    with _ctxlib.redirect_stdout(out), _ctxlib.redirect_stderr(err):
        rc = main(argv=[], root=Path(tempfile.mkdtemp()) / "absent")
    if rc != 2 or "repo root not found" not in (out.getvalue() + err.getvalue()):
        failures.append(f"a missing root must exit 2 (rc={rc})")
    if not _SHELL_ACTIVE:
        _SHELL_ACTIVE = True
        try:
            rc, text = _shell(["--self-test"], lambda t: None)
            if rc != 0 or "self-test: all cases passed" not in text:
                failures.append(f"--self-test must passthrough to the checker's own cases (rc={rc} text={text[-80:]!r})")
        finally:
            _SHELL_ACTIVE = False

    if failures:
        print("self-test FAILED:")
        for f in failures:
            print(f"  - {f}")
        return 1
    print("  self-test: all cases passed")
    # r285: the ladder must be CALLED, not merely defined -- and it must be the
    # LAST thing self_test() does. The seven cases above are the case COUNT and
    # stay exactly as they were; this line is where they become rungs. r263
    # measured the failure this guards against: a ladder that existed, satisfied
    # the census TEXT match, and never ran at all.
    return shell_ladder()


#: The re-entry guard (the r228 pattern, shared with verify-plugin-guide-parity.py
#: and verify-runner-claims.py): rung 4 drives a nested --self-test through
#: main(), whose self-test arm now ends in the call above. Without the guard that
#: nested run starts a SECOND ladder recursively.
_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard: a nested self-test (rung 4) must not run a second ladder."""
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        # SILENT, and that is load-bearing rather than tidy. A line here would
        # land in the nested run's captured streams -- which EXISTING case 10
        # already reads -- and the rung asserting on the ladder line would then
        # match the GUARD'S OWN note instead of the rung's. Measured r285, after
        # three wrong guesses at the cause: once this note was the only thing
        # RUNG 4 could see, it passed a page in which rungs 1-3 never spoke.
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _shell_ladder_body() -> int:
    """Grade main()'s shell on fixture trees outside this repository.

    Every rung builds a synthetic root under a TemporaryDirectory beneath
    fixture_root(), hands it to main(argv=[...], root=fixture), and reads the
    verdict from both captured streams. Nothing here reads or writes the real
    tree.

    WHY THE NAMES ARE SYNTHETIC. The two listed cases are the killing rung, r285,
    and the empty-dir killing rung, ghost -- names that do not exist in this
    checkout and never will. That matters because this checker READS A SCOPE, not
    a corpus of names: a root-ignoring main() does not crash or go blank, it
    grades THIS repository. Measured r285 with the harness's own placement
    (<scratch>/scripts/verify/verify-root-policy.py, so its __file__-derived ROOT is the
    scratch dir):

      * --self-test printed "root policy: clean - allowlist holds, no empty
        directories" for the STRAY fixture -- i.e. the mutant's answer to a
        fixture holding r285 is "clean", which the clean fixture also produces.
      * the existing cases caught it anyway: "a stray root file must exit 1
        naming it (rc=0 text='root policy: clean ...')" and "a missing root must
        exit 2 (rc=0)".

    So a rung that only asserts rc 0 or the word "clean" would be passed by a
    mutant. RUNG 1 is therefore built to change the fixture's verdict, not merely
    to announce itself.

    WHAT THIS LADDER DOES AND DOES NOT PROVE, measured r285 rather than assumed.
    With a main() that ignores its root argument, RUNG 1 dies on the VERDICT
    (rc 1 but "N finding(s)" is not 1 -- it is the real repository's report).
    RUNG 5, the scope refusal, is the rung a root-blind main() cannot reach at
    all: it exits 1 instead of 2, because this checkout exists and the absent
    fixture path is never looked at. That refusal rung is the one that names the
    FIXTURE's path, so it is also the one that cannot be satisfied by grading
    this checkout.

    Each assertion is chosen so an unrelated line cannot satisfy it:

      * rung 1 anchors on the finding's CLASS and its count ("1 finding(s)"), not
        on a bare filename -- the name appears in the allowlist comment blocks of
        this very file, and a mutant that graded this repository would have to
        produce exactly this count line to counterfeit it.
      * rung 2 anchors on the SAME fixture widening to exactly 2 and NAMING the
        second class, so a check() that dropped the empty-dir walk (and still
        exited 1 on rung 1's stray file) fails here -- rung 1 alone cannot see it.
      * rung 3 anchors on the roster being reported at ZERO from a NON-EMPTY tree.
        A main() that returned 0 whenever the sweep found nothing -- the quiet
        way to lose the allowlist check -- matches rung 1's clean twin.
      * rung 4 requires the nested self-test to pass WITHOUT running a ladder
        ("LADDER OK" must be ABSENT -- measured r285: the nested run inherits the
        outer flag through the enclosing cell and correctly skips it).
      * rung 5 is the SCOPE REFUSAL, kept separate from the verdict rungs on
        purpose: it requires the message to name the FIXTURE's path, so a main()
        that ignored its root -- and would name this checkout and still exit 2 --
        cannot satisfy it.
    """
    import contextlib
    import io

    NL = chr(10)

    def grade(base, argv=()):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = main(argv=list(argv), root=base)
        return rc, out.getvalue() + err.getvalue()

    shell = 0

    # ONE tree manages its own lifetime around the rung that grades a missing
    # root -- that rung is handed a path INSIDE it and requires the path to be
    # absent, so everything else has to be absent too.
    with tempfile.TemporaryDirectory(dir=fixture_root(),
                                     ignore_cleanup_errors=True) as td:
        base = Path(td)

        # rung 1 -- the KILLING rung, and it grades a VERDICT, not a scope refusal.
        # One stray root file makes the fixture dense, so the report cannot read as
        # an empty roster. A main() that ignored its root grades THIS checkout --
        # measured r285: it answered "clean" -- so it fails on both the rc and the
        # count.
        root = base / "one"
        root.mkdir()
        (root / "r285").write_text("scratch", encoding="utf-8")
        rc, said = grade(root)
        if (rc != 1
                or "root policy: 1 finding(s):" not in said
                or "stray root file: r285 " not in said
                or "clean" in said):
            print("  x rung 1: a fixture with one stray root file must be VERDICTED "
                  "rc 1 as exactly 1 finding naming it (rc=%r said=%r)"
                  % (rc, said[-400:]), file=sys.stderr)
            return 1
        shell += 1

        # rung 2 -- the SECOND detector. The empty-dir walk is a separate loop over
        # the same root, and a check() that lost it still exits 1 on rung 1. Adding
        # one empty directory to THAT tree must move the count 1 -> 2 and name the
        # second class. The anchor is "directory: ghost -", not "ghost" alone: the
        # bare name is already the text of EXISTING case 4's own fixture text, so a
        # bare-name assertion could be counterfeited by that case's failure.
        (root / "ghost").mkdir()
        rc, said = grade(root)
        if (rc != 1
                or "root policy: 2 finding(s):" not in said
                or "stray root file: r285 " not in said
                or "directory: ghost - " not in said):
            print("  x rung 2: a fixture that adds one empty directory must VERDICT "
                  "rc 1 as exactly 2 findings naming both classes (rc=%r said=%r)"
                  % (rc, said[-400:]), file=sys.stderr)
            return 1
        shell += 1

        # rung 3 -- the roster reported at ZERO from a NON-EMPTY tree that is CLEAN
        # IN BOTH CLASSES. `ghost` goes because an empty directory is a finding in
        # its own right (measured r285: leaving it made this rung report
        # "1 finding(s): empty directory: ghost"); the DIRECTORY `one` stays, so
        # "clean" cannot be reached by an early return on an empty sweep. This is
        # the allowlist leg's clean twin.
        (root / "r285").unlink()
        (root / "ghost").rmdir()
        rc, said = grade(root)
        if rc != 0 or "root policy: clean - allowlist holds" not in said:
            print("  x rung 3: a non-empty fixture with neither class present must "
                  "report the roster clean at rc 0 (rc=%r said=%r)"
                  % (rc, said[-400:]), file=sys.stderr)
            return 1
        shell += 1
        # Back to the DIRTY shape for rung 4: rung 3 has now proven the clean arm
        # really is clean, so the nested self-test below cannot be passed by a
        # main() that ignores which kind of root it was handed.
        (root / "r285").write_text("scratch", encoding="utf-8")

        # rung 4 -- the one rung that drives a nested --self-test through argv. The
        # re-entry guard is what stops that nested run starting a second ladder;
        # without it this rung recurses. Both the case line AND the ladder line are
        # graded: r263's finding was a self-test that printed its cases and no
        # ladder at all, and an assertion on the case line alone is blind to it.
        #   The ladder-line clause was TRIED AND REMOVED, measured r285: the
        #   nested run bubbles the OUTER run's _LADDER_RUNNING down through the
        #   enclosing function's cell, so it correctly SKIPS the ladder and never
        #   reaches its final print. Asserting on that line made rung 4 fail
        #   permanently. Only the case line can survive into the nested run.
        rc, said = grade(root, ("--self-test",))
        if (rc != 0
                or "self-test: all cases passed" not in said
                or "self-test FAILED" in said
                or "Traceback" in said
                or "LADDER OK" in said):
            print("  x rung 4: a nested --self-test through argv must pass with the "
                  "re-entry guard active and PRINT the ladder line (rc=%r said=%r)"
                  % (rc, said[-400:]), file=sys.stderr)
            return 1
        shell += 1

        # rung 5 -- the SCOPE REFUSAL. A path INSIDE the managed tree that was never
        # created, not a scratch copy: it grades exit 2 and requires the message to
        # name the FIXTURE's path, so a main() that ignored its root -- and would
        # name this checkout and still exit 2 -- cannot satisfy it.
        absent = base / "absent"
        rc, said = grade(absent)
        if rc != 2 or "repo root not found" not in said or str(absent.resolve()) not in said:
            print("  x rung 5: an absent fixture root must refuse rc 2 naming the "
                  "FIXTURE's path, not this checkout's (rc=%r said=%r)"
                  % (rc, said[-400:]), file=sys.stderr)
            return 1
        shell += 1

        # rung 6 -- strict argv. An unrecognised argument must REFUSE (rc 2)
        # before any grading: a mistyped --self-tset used to be ignored and
        # the ordinary verdict returned instead, so a clean tree reported
        # rc 0 for a self-test that never ran -- a green for a check nobody
        # ran. The fixture root here is DIRTY (r285 is back), so an ignored
        # argument cannot hide behind a clean verdict either: it would exit
        # 1 with findings, never the rc 2 refusal naming the argument.
        for bad_argv in (("--bogus-flag",), ("--self-tset",),
                         ("some-positional",), ("--self-test", "--bogus-flag")):
            rc, said = grade(root, bad_argv)
            if rc != 2 or "unrecognised argument" not in said or "clean" in said:
                print("  x rung 6: unrecognised argv %r must refuse rc 2 naming "
                      "it, before grading (rc=%r said=%r)"
                      % (bad_argv, rc, said[-400:]), file=sys.stderr)
                return 1
        shell += 1
    print("LADDER OK (%d shell rungs through main(): stray verdict, empty-dir "
          "second detector, clean roster, nested --self-test, scope refusal, "
          "strict argv)" % shell)
    return 0


def main(argv: list[str] | None = None, root: str | Path | None = None) -> int:
    """r174: argv and root parameterized, the r166..r173 contract -- root
    redirects the graded tree, so a fixture cannot half-run against the real
    repository root."""
    # A REPORT MUST NOT CRASH ON WHAT IT REPORTS. Measured 2026-10-23 in a full matrix
    # run: a stray root file whose name ended in U+F00A (private-use codepoint) made
    # `print` raise UnicodeEncodeError on a cp1252 stdout, so step 01 died with a
    # traceback and the FINDING -- a real one -- was never named. Reconfiguring the stream
    # once is the fix; per-line escaping cannot help because the failure is at the stream.
    #
    # errors="backslashreplace": a mangled name is still diagnosable (\uf00a points at the
    # odd character), while dropping the line would hide the finding the gate exists for.
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="backslashreplace")
        except (AttributeError, ValueError):
            pass  # a wrapped or already-configured stream; carry on with what we have

    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        return self_test()
    if args:
        # Strict argv, never ignored: this gate implements exactly one flag.
        # Grading the tree under an unrecognised argument -- worst case a
        # mistyped --self-tset -- returns the ordinary verdict for a check
        # nobody ran, and on a clean tree that verdict is rc 0.
        print(f"verify-root-policy: REFUSED -- unrecognised argument {args[0]!r}. "
              "This gate implements no such argument.", file=sys.stderr)
        print("  usage: python3 scripts/verify/verify-root-policy.py [--self-test]",
              file=sys.stderr)
        return 2

    root_path = ROOT if root is None else Path(root).resolve()
    if not root_path.is_dir():
        print(f"error: repo root not found: {root_path}", file=sys.stderr)
        return 2

    findings = check(root_path)
    if findings:
        # NEVER let the REPORT crash on a finding. This loop printed a stray root file
        # whose name ended in U+F00A (a private-use codepoint), and on a cp1252 stdout
        # that raised UnicodeEncodeError at the `print` -- so the run died with a
        # traceback instead of naming the file it had found. The finding was real and its
        # identity was lost. Measured 2026-10-23 in a full matrix run: step 01 reported
        # FAIL with the traceback and no filename.
        #
        # `backslashreplace` is the right fallback here: a mangled name is still
        # diagnosable (`\uf00a` points straight at the odd character), while dropping the
        # line would hide the finding the gate exists to report.
        print(f"root policy: {len(findings)} finding(s):")
        for f in findings:
            print(f"  - {f}")
        return 1
    print("root policy: clean - allowlist holds, no empty directories")
    return 0


if __name__ == "__main__":
    sys.exit(main())
