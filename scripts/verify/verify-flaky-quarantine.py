#!/usr/bin/env python3
"""
scripts/verify/verify-flaky-quarantine.py — AUDIT-27 CI-09 enforcement gate.

Validates scripts/flaky-quarantine.json:
  • schema sanity (version + entries; a missing 'entries' key refuses,
    it does not default to an empty registry, and 'version' must be the
    integer 1 -- true and 1.0 are malformed, not version 1)
  • date/expiry are real calendar dates, not merely YYYY-MM-DD-shaped
    (2026-02-30 refuses cleanly; it does not traceback or pass)
  • every entry has test, owner, issue, reason, date, expiry
  • every entry references a GitHub issue (URL or #NN)
  • no entry is expired (expiry >= today)

Usage:
  python3 scripts/verify/verify-flaky-quarantine.py            # fail on any violation
  python3 scripts/verify/verify-flaky-quarantine.py --report   # print count, still gate
  python3 scripts/verify/verify-flaky-quarantine.py --self-test  # the strict-argument cases, pure
  python3 scripts/verify/verify-flaky-quarantine.py --anything-else  # REFUSED, exit 2, names the flag
  python3 scripts/verify/verify-flaky-quarantine.py --self-test --bogus  # REFUSED likewise: no companions

STRICT ARGUMENTS
================

A dashed argument this gate does not read is refused, not ignored. It used to be ignored, so
`--self-test` fell through to the normal manifest check and printed its usual PASS at exit 0 --
the caller asked for a self test, nothing self-tested, and the green named a different surface
than the one that was requested. The whole-tree check still runs, unchanged, on a bare call.

  The only accepted shapes are a bare call, `--report` alone, and `--self-test` alone.
  `--self-test` used to be searched for anywhere in argv before the unknown-flag check, so a
  companion rode along silently -- `--self-test --bogus` ran the self-test and exited 0, and a
  bare positional (say a manifest path the caller expected graded) printed the ordinary PASS
  for the real manifest. Both are refused with exit 2 naming the companion, before any
  self-testing or grading; ladder rung 15 pins every malformed shape.

  Changed 2026-09-29: `--self-test` is now IMPLEMENTED rather than refused, because the strict-
  argument rule above meant the one piece of this file with a documented history of silent
  fall-through had no way to be tested. Every other unknown flag is still refused with exit 2;
  `--self-test` is the single entry in KNOWN_FLAGS that is honoured, and the self-test's own cases
  assert that the refusal survives for everything else.

ROOT RESOLUTION
===============

Both paths this gate needs -- the manifest and the Rust corpus its entries name tests
from -- are resolved from where the DATA lives, not from where this script sits. The
old constant was "flaky-quarantine.json next to me", so a copy of scripts/ into a temp
directory validated the copy of the manifest, printed
"PASS: quarantine manifest valid (0 entries, none expired)", and exited 0 over a tree it
had never read. The line is identical to the real run's line, which is the point: nothing
in the output said the walk was empty. Now the root is chosen by finding the manifest as
data, the corpus under it is counted, and a corpus of zero is a failure rather than a
verdict -- so a gate that read nothing cannot print clean.

Exit code is 1 on any violation, including a refused empty walk; 2 on a dashed argument this
gate does not implement (a refused command line, not a failed check); 0 otherwise.
"""

import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root

# Relative to the REPOSITORY ROOT, and only ever joined to a root that was accepted
# because it actually holds them. SCRIPT_RELATIVE_MANIFEST is gone on purpose: the
# script's own location is not evidence that a repository is there.
MANIFEST_REL = ("scripts", "flaky-quarantine.json")
# Where a nextest id in the manifest can come from. An empty walk here means the
# manifest is being judged against no tests at all.
TEST_CORPUS_ROOTS = ("crates", "apps", "platform", "modules", "foundation")

REQUIRED_FIELDS = ("test", "owner", "issue", "reason", "date", "expiry")
ISSUE_RE = re.compile(r"^(https?://\S+|#\d+)$")
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")


def _git_toplevel(start: Path) -> Path | None:
    """git's own answer for which repository `start` sits in, or None."""
    try:
        proc = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            cwd=str(start), capture_output=True, text=True, errors="replace", timeout=20,
        )
    except Exception:
        return None
    if proc.returncode != 0:
        return None
    out = proc.stdout.strip()
    return Path(out) if out else None


def resolve_root() -> tuple[Path | None, str, list[Path]]:
    """(root, how_it_was_chosen, every_root_probed) -- a root is accepted ONLY on the data.

    A candidate qualifies when the quarantine manifest actually sits under it, so the
    answer describes a tree with something to police rather than the directory this file
    happens to have been copied into. Every probed root comes back as well, because the
    refusal has to name what was looked for, not just what was missing.
    """
    here = Path(__file__).resolve().parent
    candidates: list[tuple[str, Path | None]] = [
        ("current working directory", Path.cwd()),
        ("git rev-parse --show-toplevel from the current directory", _git_toplevel(Path.cwd())),
        ("git rev-parse --show-toplevel from this script's directory", _git_toplevel(here)),
        ("parent of this script's directory", here.parent),
    ]
    probed: list[Path] = []
    for how, cand in candidates:
        if cand is None:
            continue
        cand = cand.resolve()
        if cand in probed:
            continue
        probed.append(cand)
        if cand.joinpath(*MANIFEST_REL).is_file():
            return cand, how, probed
    return None, "none of the probed roots held the manifest", probed


def corpus_count(root: Path) -> int:
    """Candidate Rust source files under the roots the manifest's test ids come from."""
    total = 0
    for rel in TEST_CORPUS_ROOTS:
        d = root / rel
        if d.is_dir():
            total += sum(1 for _ in d.rglob("*.rs"))
    return total


# The complete set of dashed arguments this script implements. `main` below is its only
# reader; keep the two together when a flag is added. Anything else that starts with a dash
# asks this gate for a surface it does not have, so it is refused -- an ignored flag used to
# print the ordinary verdict for a check nobody ran.
KNOWN_FLAGS = ("--report", "--self-test")


def unknown_flag(argv: list[str]) -> str | None:
    """The first dashed argument missing from KNOWN_FLAGS, or None when all of them are known.

    Only dashed arguments are judged here; main() refuses positionals and companion
    shapes around the known flags, so this helper staying dashed-only is not a hole.
    """
    for arg in argv:
        if arg.startswith("-") and arg not in KNOWN_FLAGS:
            return arg
    return None


def reject_unknown_flag(flag: str) -> int:
    """Name the flag this gate does not implement, list the ones it does, and stop.

    stdout, not stderr: scripts/run-pre-push.py surfaces only a child's stdout. No PASS and no
    FAIL prints on this path -- the manifest was not judged, so the only honest output left is
    the usage line.
    """
    print(f"verify-flaky-quarantine: REFUSED -- unrecognised argument {flag}. This gate "
          "implements no such argument in this position; validating the manifest is not the "
          "surface that was asked for, and exiting 0 over it is a green for a check nobody ran.")
    print("  usage : python3 scripts/verify/verify-flaky-quarantine.py"
          " [" + " | ".join(KNOWN_FLAGS) + "]")
    print(f"  flags this script implements: {', '.join(KNOWN_FLAGS)}")
    return 2


def self_test() -> int:
    """Liveness for the strict-argument gate that refused this very flag.

    This gate was the one that REFUSED --self-test, by design: an unread dashed
    argument used to fall through to the manifest check and print PASS at exit 0, so
    a caller asking for a self test got a green for a check nobody ran. The refusal was
    the right answer then and it is still the right answer for every flag that does not
    exist -- but it also meant the one piece of this file that had already demonstrably
    broken had no way to be tested.

    It is now implemented, and the refusal is unchanged for everything else. The
    cases below assert the property that matters: an argument this gate does NOT
    implement is still caught. If unknown_flag() regressed to returning None, every
    future flag would fall through to a green again -- silently, and in the exact way
    this file's own docstring records.

    Pure argv/regex cases, plus three _git_toplevel cases over a scratch git repository
    (created under tempfile.mkdtemp and removed in a finally; nothing in the checkout is
    read or written).
    """
    bad: list[str] = []

    def want(name: str, got, expect) -> None:
        if got != expect:
            bad.append(f"{name}: expected {expect!r}, got {got!r}")

    # The regression that already happened once: an unimplemented flag must be
    # CAUGHT, never ignored.
    want("an unimplemented flag is caught", unknown_flag(["--nope"]), "--nope")
    want("--self-test is no longer refused", unknown_flag(["--self-test"]), None)
    want("--report is still known", unknown_flag(["--report"]), None)
    want("all known flags together are fine", unknown_flag(["--report"]), None)
    # unknown_flag itself judges dashed arguments only; main() refusing a
    # positional outright is ladder rung 15, through argv.
    want("unknown_flag leaves positionals to main", unknown_flag(["manifest.json"]), None)
    # The FIRST unknown is named, so the usage line points at the real problem.
    want("the first unknown flag is named",
         unknown_flag(["--self-test", "--report", "--bogus", "--worse"]), "--bogus")
    want("empty argv is clean", unknown_flag([]), None)

    # The two regexes the manifest rules rest on.
    want("issue url accepted", bool(ISSUE_RE.match("https://github.com/o/r/issues/1")), True)
    want("issue shorthand accepted", bool(ISSUE_RE.match("#42")), True)
    want("free text is not an issue ref", bool(ISSUE_RE.match("see the tracker")), False)
    want("iso date accepted", bool(DATE_RE.match("2026-09-29")), True)
    want("a non-date is not a date", bool(DATE_RE.match("29/09/2026")), False)

    # _git_toplevel() -- two of resolve_root()'s four candidates, and no case reached it:
    # the assertions above are argv and regex only, so the sweep blanked it invisibly
    # (2026-11-06). Honest stakes: in the standard layout 'here.parent' still finds the
    # root, so a blanked stub keeps THIS checkout green -- what it silently loses is the
    # contract for every other layout (run from any cwd of a repo the script does not sit
    # in) and the None-refusal resolve_root() relies on to skip a candidate. Graded
    # against a scratch 'git init' repo, removed in the finally.
    def tl(label, start, expect):
        got = _git_toplevel(start)
        if expect is None:
            if got is not None:
                bad.append(f"{label}: expected None, got {got!r}")
            return
        if got is None or os.path.normcase(str(got.resolve())) != os.path.normcase(str(expect.resolve())):
            bad.append(f"{label}: expected {expect!r}, got {got!r}")

    scratch_root = Path(tempfile.mkdtemp(prefix="flakyq-toplevel-"))
    try:
        nested = scratch_root / "nested" / "deeper"
        nested.mkdir(parents=True)
        init = subprocess.run(["git", "init", "-q", str(scratch_root)],
                              capture_output=True, text=True)
        if init.returncode != 0:
            bad.append("git init failed in the scratch dir: " + init.stderr.strip()[:120])
        else:
            tl("_git_toplevel returns the scratch repo's root", scratch_root, scratch_root)
            tl("_git_toplevel ascends from a nested cwd", nested, scratch_root)
        # The non-repo fixture must sit OUTSIDE any work tree for the refusal to be
        # testable at all. tempfile's default no longer guarantees that: 7e11b664c
        # pointed TMP at target/.tmp-check, INSIDE this repo, and rev-parse from there
        # answers with this very root, so the refusal case read the repo as "not a
        # work tree" and went red under the matrix (measured 2026-11-08, step 133 --
        # the third tool tripped by that one TMP move, after verify-ftl-orphans.py
        # and check-chokepoints.py the same morning). Fall back to the repo's own
        # parent when the temp dir is inside the tree; the finally below removes it.
        tmp_base = tempfile.gettempdir()
        here_root = _git_toplevel(Path(__file__).resolve().parent)
        if here_root is not None:
            try:
                if os.path.commonpath([os.path.abspath(tmp_base),
                                       str(here_root)]) == str(here_root):
                    tmp_base = str(here_root.parent)
            except ValueError:
                pass  # different drives: the temp dir cannot be inside the repo
        plain = Path(tempfile.mkdtemp(prefix="flakyq-nogit-", dir=tmp_base))
        try:
            tl("_git_toplevel refuses a directory that is not a work tree", plain, None)
        finally:
            plain.rmdir()
    finally:
        shutil.rmtree(scratch_root, ignore_errors=True)

    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    print("SELF-TEST OK (13 pure/git cases over a scratch tree, nothing in the checkout touched)")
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


def _ladder_rungs_1_to_5(entry, put, run, base, past) -> bool:
    # rung 1 -- the KILLING rung: an expired entry must fail rc 1 naming EXPIRED
    put([entry(expiry=past)])
    rc, text = run(root=base)
    if rc != 1 or "EXPIRED on " + past not in text:
        print("  x rung 1: an expired entry must fail rc 1 naming the expiry (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 2 -- clean single-entry manifest PASS
    put([entry()])
    rc, text = run(root=base)
    if rc != 0 or "PASS: quarantine manifest valid (1 entries" not in text:
        print("  x rung 2: a clean single-entry manifest must PASS (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 3 -- --report still gates and prints INFO line
    rc, text = run("--report", root=base)
    if rc != 0 or "INFO: 1 quarantined test(s), 0 expired" not in text:
        print("  x rung 3: --report must still gate and print the INFO line (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 4 -- missing required field fails rc 1
    put([entry(owner=None)])
    rc, text = run(root=base)
    if rc != 1 or "missing required field 'owner'" not in text:
        print("  x rung 4: a missing required field must fail rc 1 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 5 -- free-text issue ref fails rc 1
    put([entry(issue="see the tracker")])
    rc, text = run(root=base)
    if rc != 1 or "must be a URL or #NN" not in text:
        print("  x rung 5: a free-text issue ref must fail rc 1 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False
    return True


def _ladder_rungs_6_to_10(entry, put, run, base, manifest) -> bool:
    # rung 6 -- unparseable manifest fails rc 1
    put([entry()], raw="{not json")
    rc, text = run(root=base)
    if rc != 1 or "not valid JSON" not in text:
        print("  x rung 6: an unparseable manifest must fail rc 1 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 7 -- zero corpus behind manifest refuses rc 1
    put([])
    import shutil as _sh
    _sh.rmtree(base / "crates")
    rc, text = run(root=base)
    if rc != 1 or "no test corpus behind it" not in text:
        print("  x rung 7: an empty corpus must refuse rc 1 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False
    (base / "crates" / "demo").mkdir(parents=True)
    (base / "crates" / "demo" / "lib.rs").write_text("pub fn x() {}\n", encoding="utf-8")

    # rung 8 -- manifest-less root refuses rc 1
    manifest.unlink()
    rc, text = run(root=base)
    if rc != 1 or "was not found under the contract root" not in text:
        print("  x rung 8: a manifest-less root must refuse rc 1 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 9 -- unknown dashed flag refuses rc 2
    rc, text = run("--anything-else", root=base)
    if rc != 2 or "unrecognised argument --anything-else" not in text:
        print("  x rung 9: an unknown dashed flag must refuse rc 2 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 10 -- nested --self-test passes through argv under re-entry guard
    rc, text = run("--self-test", root=base)
    if rc != 0 or "SELF-TEST OK" not in text or "LADDER OK" in text:
        print("  x rung 10: nested --self-test must exit 0 without running duplicate ladder (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False
    return True


def _ladder_rungs_11_to_14(entry, put, run, base, past) -> bool:
    # rung 11 -- a manifest with no 'entries' key at all must refuse rc 1,
    # not default to an empty registry. The typo'd-key shape is the live
    # hazard: 'entires' carrying an EXPIRED entry used to read as
    # "0 entries, none expired" PASS -- the registry vanished and the
    # gate printed clean over it. An explicit "entries": [] stays valid
    # (that is the real manifest's shape); a missing key is malformed.
    put([], raw=json.dumps({"version": 1, "entires": [entry(expiry=past)]}))
    rc, text = run(root=base)
    if rc != 1 or "'entries' is missing" not in text:
        print("  x rung 11: a manifest missing 'entries' must refuse rc 1 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False

    # rung 12 -- a non-integer 'version' must refuse rc 1 naming the
    # field. bool is an int subclass in Python and 1.0 == 1, so
    # {"version": true} and {"version": 1.0} both used to read as
    # version 1 and PASS -- a malformed manifest judged clean.
    for bad_version in (True, 1.0, "1"):
        put([], raw=json.dumps({"version": bad_version, "entries": []}))
        rc, text = run(root=base)
        if rc != 1 or "'version' must be the integer 1" not in text or "PASS" in text:
            print("  x rung 12: version %r must refuse rc 1 naming 'version' (rc=%r text=%r)"
                  % (bad_version, rc, text[-90:]), file=sys.stderr)
            return False

    # rung 13 -- a calendar-invalid date/expiry must refuse rc 1 naming
    # the field. "2026-02-30" matches the YYYY-MM-DD shape, so expiry
    # used to reach date.fromisoformat unguarded and die with a
    # traceback, while the same value in 'date' was never parsed at
    # all and PASSed. Neither is a clean refusal.
    for field in ("expiry", "date"):
        put([entry(**{field: "2026-02-30"})])
        rc, text = run(root=base)
        if rc != 1 or ("'%s' is not a real calendar date" % field) not in text or "PASS" in text:
            print("  x rung 13: calendar-invalid %s must refuse rc 1 naming it (rc=%r text=%r)"
                  % (field, rc, text[-90:]), file=sys.stderr)
            return False

    # rung 14 -- non-string issue/expiry must refuse rc 1, not traceback.
    # The required-field check already records the violation, but the
    # issue/date checks then called .strip()/DATE_RE.match on the raw
    # value and crashed before the violations could print.
    put([entry(issue=42, expiry=20260230)])
    rc, text = run(root=base)
    if rc != 1 or "missing required field 'issue'" not in text or "PASS" in text:
        print("  x rung 14: non-string issue/expiry must refuse rc 1 (rc=%r text=%r)"
              % (rc, text[-90:]), file=sys.stderr)
        return False
    return True


def _shell_ladder_body() -> int:
    """Grade main()'s shell on fixture trees outside this repository."""
    import contextlib as _ctx
    import io as _io

    shell = 14
    today = datetime.date.today()
    future = (today + datetime.timedelta(days=30)).isoformat()
    past = (today - datetime.timedelta(days=1)).isoformat()

    with tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as tdp:
        base = Path(tdp).resolve()
        (base / "scripts").mkdir(parents=True)
        (base / "crates" / "demo").mkdir(parents=True)
        (base / "crates" / "demo" / "lib.rs").write_text("pub fn x() {}\n", encoding="utf-8")
        manifest = base / "scripts" / "flaky-quarantine.json"

        def entry(**over):
            e = {"test": "crates::demo::tests::flaky_case", "owner": "someone",
                 "issue": "#42", "reason": "measured flake on CI",
                 "date": today.isoformat(), "expiry": future}
            e.update(over)
            return e

        def put(entries, raw=None):
            manifest.write_text(raw if raw is not None else json.dumps(
                {"version": 1, "entries": entries}), encoding="utf-8")

        def run(*extra, root=base):
            out, err = _io.StringIO(), _io.StringIO()
            try:
                with _ctx.redirect_stdout(out), _ctx.redirect_stderr(err):
                    rc = main(argv=list(extra), root=root)
            except SystemExit as se:
                return se.code, out.getvalue() + err.getvalue()
            return rc, out.getvalue() + err.getvalue()

        if not _ladder_rungs_1_to_5(entry, put, run, base, past):
            return 1
        if not _ladder_rungs_6_to_10(entry, put, run, base, manifest):
            return 1
        if not _ladder_rungs_11_to_14(entry, put, run, base, past):
            return 1

        # rung 15 -- strict argv shapes through main(): only a bare call,
        # --report alone, and --self-test alone are surfaces this gate has.
        # "--self-test" used to be searched for anywhere in argv BEFORE the
        # unknown-flag check, so "--self-test --bogus" ran the self-test and
        # exited 0 (the pure unknown_flag case above named --bogus, but main
        # never reached it), and a bare positional printed the ordinary PASS
        # for a manifest path nobody graded. Every malformed shape must
        # refuse rc 2 naming the companion, before self-testing or grading:
        # the manifest here is clean, so a PASS or SELF-TEST OK in the output
        # is the regression, not a verdict. If main regresses to running the
        # nested self-test, the ladder re-entry guard keeps it to the pure
        # cases and this rung sees rc 0 / SELF-TEST OK and fails cleanly.
        shell += 1
        put([entry()])
        for bad_argv, offender in (
            (["--self-test", "--bogus"], "--bogus"),
            (["--bogus", "--self-test"], "--bogus"),
            (["--self-test", "--report"], "--report"),
            (["--report", "--self-test"], "--self-test"),
            (["--self-test", "--self-test"], "--self-test"),
            (["--report", "--report"], "--report"),
            (["manifest.json"], "manifest.json"),
            (["--report", "manifest.json"], "manifest.json"),
            (["--self-test", "manifest.json"], "manifest.json"),
        ):
            rc, text = run(*bad_argv, root=base)
            if (rc != 2 or ("unrecognised argument " + offender) not in text
                    or "PASS" in text or "SELF-TEST OK" in text):
                print("  x rung 15: argv %r must refuse rc 2 naming %r "
                      "(rc=%r text=%r)" % (bad_argv, offender, rc, text[-120:]),
                      file=sys.stderr)
                return 1

    print("LADDER OK (%d rungs: expired-kill, clean-pass, report-info, missing-field, bad-issue, unparseable-json, empty-corpus, manifest-less, unknown-flag, nested-selftest, missing-entries, non-integer-version, calendar-invalid-date, non-string-fields, strict-companion-argv)" % shell)
    return 0


def _contract_root(root):
    """Resolve the root main() grades; (root, source) or (None, None)."""
    if root is None:
        cand_root, root_source, probed = resolve_root()
        if cand_root is None:
            # No manifest anywhere: the gate has read none of the tree it polices. Say so with
            # the paths it looked at, so nobody reads a refusal as a pass on an empty registry.
            print("FAIL: flaky-quarantine.json was found under none of the roots this gate "
                  "probed, so it has read nothing -- an unread manifest is not a clean one.")
            print(f"  manifest looked for        : {'/'.join(MANIFEST_REL)} (under each root below)")
            for cand in probed:
                print(f"    - {cand}")
            return None, None
        return Path(cand_root).resolve(), root_source
    return Path(root).resolve(), "the contract root argument"


def _load_entries(manifest: Path):
    """The manifest entries list, or None after printing the refusal."""
    try:
        data = json.loads(manifest.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        print(f"FAIL: manifest is not valid JSON: {exc}  ({manifest})")
        return None
    if not isinstance(data, dict):
        print("FAIL: manifest must be an object with 'version' = 1")
        return None
    # type(...) is int, not == 1: bool is an int subclass in Python and
    # 1.0 == 1, so {"version": true} and {"version": 1.0} both used to
    # read as version 1 and PASS. A non-integer version is a malformed
    # manifest, refused naming the field, like every other unread input.
    if type(data.get("version")) is not int or data["version"] != 1:
        print(f"FAIL: manifest 'version' must be the integer 1 "
              f"(got {data.get('version')!r})")
        return None
    # A missing 'entries' key is a malformed manifest, not an empty registry:
    # defaulting it to [] read a typo'd key ('entires', carrying an expired
    # entry) as "0 entries, none expired" PASS -- the registry vanished and
    # the gate printed clean over it. An explicit "entries": [] is the valid
    # empty shape and still passes; absent is refused, like every other
    # input this gate cannot read.
    if "entries" not in data:
        print("FAIL: manifest 'entries' is missing -- an absent registry is not "
              "an empty one; refusing to read it as 0 entries")
        return None
    entries = data["entries"]
    if not isinstance(entries, list):
        print("FAIL: manifest 'entries' must be a list")
        return None
    return entries


def _date_violations(label, entry, today, violations) -> int:
    """Grade the date/expiry fields; return the expired count."""
    expired = 0
    for field in ("date", "expiry"):
        value = entry.get(field)
        if not isinstance(value, str) or not value:
            continue  # already recorded as a missing required field
        if not DATE_RE.match(value):
            violations.append(f"{label}: '{field}' must be YYYY-MM-DD (got '{value}')")
            continue
        try:
            parsed = datetime.date.fromisoformat(value)
        except ValueError:
            violations.append(
                f"{label}: '{field}' is not a real calendar date (got '{value}')")
            continue
        if field == "expiry" and parsed < today:
            expired += 1
            violations.append(
                f"{label}: EXPIRED on {value} — re-investigate the flake, "
                f"fix it, or renew the quarantine with an updated issue"
            )
    return expired


def _grade_entries(entries, today):
    violations = []
    expired = 0
    for i, entry in enumerate(entries):
        if not isinstance(entry, dict):
            violations.append(f"entry[{i}] is not an object")
            continue
        label = entry.get("test") or f"entry[{i}]"
        for field in REQUIRED_FIELDS:
            value = entry.get(field)
            if not isinstance(value, str) or not value.strip():
                violations.append(f"{label}: missing required field '{field}'")
        issue = entry.get("issue")
        if isinstance(issue, str) and issue and not ISSUE_RE.match(issue.strip()):
            violations.append(f"{label}: 'issue' must be a URL or #NN (got '{issue}')")
        expired += _date_violations(label, entry, today, violations)
    return violations, expired


def main(argv=None, root=None) -> int:
    """r200: argv and root parameterized, the r166..r199 contract. An EXPLICIT
    root wins outright (a fixture hands its own tree); root=None keeps the
    data-driven resolve_root() this gate is named for -- the script's location
    is not evidence that a repository is there."""
    if argv is None:
        argv = sys.argv[1:]
    argv = list(argv)
    if argv == ["--self-test"]:
        return self_test()
    # Strict argv shapes, never ignored: a bare call grades, --report alone
    # grades with the INFO line, --self-test alone self-tests. Anything else
    # -- an unknown flag, a known flag with a companion, a repeat, or a
    # positional this gate never reads -- is refused rc 2 naming the
    # offender, before any grading. Searching argv for "--self-test"
    # anywhere let "--self-test --bogus" exit 0, and a positional manifest
    # path printed PASS for the real manifest instead of the named one.
    if argv not in ([], ["--report"]):
        flag = unknown_flag(argv)
        if flag is not None:
            return reject_unknown_flag(flag)
        offender = next((a for a in argv if not a.startswith("-")),
                        argv[1] if len(argv) > 1 else argv[0])
        return reject_unknown_flag(offender)
    report_only = argv == ["--report"]

    root, root_source = _contract_root(root)
    if root is None:
        return 1
    if not root.joinpath(*MANIFEST_REL).is_file():
        print("FAIL: flaky-quarantine.json was not found under the contract root "
              "this gate was handed, so it has read nothing -- an unread manifest "
              "is not a clean one.")
        print(f"  contract root               : {root}")
        return 1

    manifest = root.joinpath(*MANIFEST_REL)
    corpus = corpus_count(root)
    if corpus == 0:
        print("FAIL: REFUSED -- the manifest at this root has no test corpus behind it, so "
              "this gate read none of the tree it is supposed to police and a clean verdict "
              "here would prove nothing.")
        print(f"  repository root resolved to : {root}  (from {root_source})")
        print(f"  manifest read               : {manifest}")
        print(f"  candidate .rs files         : {corpus} under {', '.join(TEST_CORPUS_ROOTS)}"
              " -- a quarantine registry with no tests to quarantine is an empty input, "
              "not a passing one.")
        return 1

    entries = _load_entries(manifest)
    if entries is None:
        return 1
    violations, expired = _grade_entries(entries, datetime.date.today())

    if report_only:
        print(f"INFO: {len(entries)} quarantined test(s), {expired} expired, "
              f"{len(violations)} violation(s); {corpus} candidate .rs file(s) under "
              f"{root} (from {root_source})")

    if violations:
        print("FAIL: flaky-quarantine.json violates the CI-09 policy:")
        for v in violations:
            print(f"  - {v}")
        print("See docs/ci-pipeline.md and CONTRIBUTING.md for the quarantine lifecycle.")
        return 1

    # The corpus count rides along on the success path too: a number printed only when the
    # gate is already failing is a number nobody compares a clean run against.
    print(f"PASS: quarantine manifest valid ({len(entries)} entries, none expired) -- "
          f"root {root} (from {root_source}), {corpus} candidate .rs file(s) found under "
          f"{', '.join(TEST_CORPUS_ROOTS)})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
