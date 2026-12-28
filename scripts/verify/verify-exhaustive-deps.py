#!/usr/bin/env python3
"""Ratchet on react-hooks/exhaustive-deps warnings.

Why this exists
---------------
`ui/package.json` runs `eslint .` with no `--max-warnings 0`, so eslint exits 0 while reporting 58
warnings. One rule in that set is not cosmetic: `react-hooks/exhaustive-deps` is the only automated
check for a stale closure, and in this codebase a stale closure has a specific dangerous shape -- a
callback that reads `sessionToken` (or any store-scoped value) but does not list it captures the
value from the render that built it. Item 69 found five callbacks whose deps listed `userId`, a prop
no component body ever read, while two of the same arrays omitted `promotionIds`, which IS sent in
the checkout payload. Neither was caught by any gate.

So this does not try to clear the debt. It freezes it: the count may go down, never up. That keeps
the 12 -> 7 improvement made in item 69 from silently eroding, and it makes a newly introduced
stale-closure warning a build failure rather than a line in a report nobody reads.

The failure mode this script is written against
-----------------------------------------------
A zero from a tool that did not run is worse than no tool. Every measurement here therefore has to
prove the run happened before its number is believed:

  * eslint's own exit code is captured without a pipe (a pipe resets $LASTEXITCODE in PowerShell and
    has already produced a false "exit=0" alongside four real errors in this repo's history).
  * the human-readable summary line ("N problems (X errors, Y warnings)") must be present and
    parseable. Its absence means eslint never got as far as linting -- a bad flag, a missing
    dependency, a crash -- and that is reported as an error, never as a clean bill of health.
  * the exhaustive-deps count is cross-checked against the parsed warning total: a count larger than
    the total warnings is arithmetically impossible and means the parsing is wrong.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
UI = REPO / "ui"
STATE = REPO / "scripts" / "exhaustive-deps-baseline.json"

TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root

SUMMARY_RE = re.compile(r"(\d+)\s+problems?\s+\((\d+)\s+errors?,\s*(\d+)\s+warnings?\)")
RULE_RE = re.compile(r"react-hooks/exhaustive-deps")


def load_baseline(state=None) -> int:
    """r194: the ratchet file follows the contract root.

    The cap must be a non-negative integer, refused otherwise. The old
    int(...) coercion read a malformed manifest as a wider ratchet:
    {"max_exhaustive_deps": "999"} and 999.9 both became cap 999, and
    true became cap 1 -- each PASSing counts the real cap of 0 refuses,
    with nothing naming the malformation. A typo-d key or a non-object
    manifest died as a bare KeyError/TypeError traceback instead of a
    refusal. type(...) is int, not isinstance: bool is an int subclass.
    """
    path = STATE if state is None else state
    try:
        with open(path, encoding="utf-8") as fh:
            data = json.load(fh)
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise SystemExit(
            f"exhaustive-deps baseline {path} is unreadable or malformed "
            f"({exc}); refusing to grade against an unknown cap.")
    cap = data.get("max_exhaustive_deps") if isinstance(data, dict) else None
    if type(cap) is not int or cap < 0:
        raise SystemExit(
            f"exhaustive-deps baseline {path}: 'max_exhaustive_deps' must "
            f"be a non-negative integer (got {cap!r}); refusing to grade "
            "against a malformed cap.")
    return cap


def run_eslint(ui=None) -> tuple[int, str]:
    """Invoke the project-local eslint over the whole UI tree and return (exit_code, output).

    r194: the UI tree follows the contract root -- binary resolution and
    cwd together, never half (a root redirecting the binary but not the
    working directory would lint a tree that exists nowhere).
    """
    ui_root = UI if ui is None else str(ui)
    bin_eslint = os.path.join(
        ui_root, "node_modules", ".bin", "eslint.cmd" if os.name == "nt" else "eslint"
    )
    if not os.path.exists(bin_eslint):
        raise SystemExit(
            f"eslint not found at {bin_eslint}\n"
            "This gate cannot certify anything without the linter, so it fails rather than "
            "reporting clean. Run `npm ci` in ui/ first."
        )
    proc = subprocess.run(
        # Default (stylish) formatter on purpose. `--format compact` and `--format unix` are no
        # longer part of core ESLint in this version: they exit 2 with a usage error, which is
        # exactly the "tool did not run but reported a number" trap this script is built to refuse.
        [bin_eslint, "."],
        cwd=ui_root,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    return proc.returncode, (proc.stdout or "") + (proc.stderr or "")


def measure(output: str, exit_code: int = 0) -> tuple[int, int]:
    """Return (warning_total, exhaustive_deps_count) or raise if the run is not trustworthy.

    EMPTY OUTPUT IS THE CLEAN CASE, and this function used to fail on it. ESLint 9 prints its
    "✖ N problems" summary ONLY when there is something to report; a tree with zero
    findings produces no stdout at all and exits 0. The old rule -- "no summary line means
    the run cannot be trusted" -- therefore reported every perfectly clean tree as
    UNTRUSTWORTHY, which is what `check.sh` step 21 did on 2026-10-23: rc 0, zero bytes on
    stdout and stderr, and the gate demanding a summary it could never get.

    The absence of a summary is still suspicious when it contradicts the exit code (a
    non-zero run that printed nothing) or when there is output that does not parse. Both
    still fail, and those are the cases the guard was written for: a bad flag, a config
    error, a changed output format. What it must not do is read "nothing to report" as
    "reported nothing".
    """
    m = SUMMARY_RE.search(output)
    if not m:
        if not output.strip():
            if exit_code == 0:
                # eslint ran, found nothing, and said nothing. A real zero.
                return 0, 0
            raise SystemExit(
                "eslint exited %d and printed nothing -- the run cannot be trusted, so this "
                "gate fails instead of reporting clean." % exit_code
            )
        raise SystemExit(
            "eslint produced output but no parseable summary line -- the run cannot be "
            "trusted, so this gate fails instead of reporting clean.\nFirst 400 chars of "
            "output:\n" + output[:400]
        )
    _problems, _errors, warnings = (int(g) for g in m.groups())
    deps = len(RULE_RE.findall(output))
    if deps > warnings:
        raise SystemExit(
            f"inconsistent parse: {deps} exhaustive-deps mentions exceed {warnings} total "
            "warnings; the output format changed and the count is meaningless."
        )
    return warnings, deps

# A realistic eslint tail: the summary line plus per-file findings.
ESLINT_WITH_DEPS = """
/ui/src/a.tsx
  12:7  warning  React Hook useEffect has a missing dependency: 'token'  react-hooks/exhaustive-deps
  18:7  warning  React Hook useCallback has a missing dependency: 'id'    react-hooks/exhaustive-deps

/ui/src/b.tsx
  30:1  warning  React Hook useMemo has an unnecessary dependency: 'x'  react-hooks/exhaustive-deps

✖ 3 problems (0 errors, 3 warnings)
"""

ESLINT_NO_DEPS = """
✖ 12 problems (0 errors, 12 warnings)
"""


def self_test() -> int:
    """Liveness for measure(), which is the leg this ratchet cannot self-detect.

    This gate runs in dev-ci (static-gates) and check.sh and had no test of any
    kind. Its whole comparison is a regex count against a cap, so the failure that
    hides is narrow and total: if RULE_RE stops matching, measure() returns deps == 0,
    0 is under any cap, and the ratchet reports CLEAN on a tree full of the warnings
    it exists to hold down. Nothing else here would notice -- the gate would not
    fail, it would simply stop counting.

    So the first case is the anti-zero case: realistic eslint output MUST yield a
    non-zero exhaustive-deps count. Proven by mutation -- pointing RULE_RE at a
    pattern that cannot match turns it red with deps == 0, which is the exact silent
    state. The rest cover the fail-closed branches measure() already has, because a
    self-test that only tests the happy path proves nothing about the guard rails.

    Pure measure() cases, plus run_eslint() graded end-to-end against a FAKE linter in
    a scratch tree (created under tempfile.mkdtemp, removed in a finally; the UI module
    global is repointed for them and restored). The real eslint is never invoked: the
    self-test would then depend on node_modules and take as long as the gate itself.
    """
    bad: list[str] = []

    def want(name: str, got, expect) -> None:
        if got != expect:
            bad.append(f"{name}: expected {expect!r}, got {got!r}")

    # The anti-zero case. deps must be 3, not 0.
    want("exhaustive-deps counted, not missed", measure(ESLINT_WITH_DEPS), (3, 3))
    # Output carrying warnings but none of THIS rule must read 0, not N.
    want("other rules do not inflate the count", measure(ESLINT_NO_DEPS), (12, 0))
    # Fail-closed branch 1: no parseable summary must raise, never return.
    try:
        measure("some output with no summary line at all")
        bad.append("unparseable output: expected SystemExit, got a value")
    except SystemExit:
        pass
    # THE CLEAN CASE, which this self-test could not previously express and which the
    # gate therefore could not distinguish from a broken run: eslint 9 prints no summary
    # when there is nothing to report, so ("", 0) must read as a real zero.
    want("a clean tree reports a real zero", measure("", 0), (0, 0))
    # ...but silence from a NON-ZERO exit is still not a zero.
    try:
        measure("", 1)
        bad.append("silent failure: expected SystemExit, got a value")
    except SystemExit:
        pass
    # Fail-closed branch 2: deps > warnings means the format changed.
    try:
        measure("1 problems (0 errors, 1 warnings)\n"
                 "react-hooks/exhaustive-deps\nreact-hooks/exhaustive-deps\n"
                 "react-hooks/exhaustive-deps")
        bad.append("inconsistent parse: expected SystemExit, got a value")
    except SystemExit:
        pass

    # load_baseline() -- the ratchet cap itself had no negative case: the
    # old int(...) coercion read "999" and 999.9 as cap 999 and true as
    # cap 1, PASSing counts the real cap of 0 refuses. Every malformed
    # shape must refuse naming the field; a valid cap still loads.
    def baseline_case(name, raw, expect):
        fd, name_path = tempfile.mkstemp(suffix=".json")
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as fh:
                fh.write(raw)
            try:
                got = load_baseline(name_path)
            except SystemExit as se:
                got = str(se.code)
            if expect is None:
                if ("must be a non-negative integer" not in str(got)
                        and "unreadable or malformed" not in str(got)):
                    bad.append(f"{name}: expected refusal naming the cap, got {got!r}")
            elif got != expect:
                bad.append(f"{name}: expected {expect!r}, got {got!r}")
        finally:
            os.unlink(name_path)

    baseline_case("valid cap loads", '{"max_exhaustive_deps": 0}', 0)
    for raw in ('{"max_exhaustive_deps": "999"}',
                '{"max_exhaustive_deps": 999.9}',
                '{"max_exhaustive_deps": true}',
                '{"max_exhaustive_deps": -1}',
                '{"max_exhaustive_dep": 0}',
                '[0]', '"x"', '{not json'):
        baseline_case(f"malformed baseline refused: {raw}", raw, None)

    # run_eslint() -- the only leg that touches the real world, and no case reached it:
    # everything above feeds measure() strings directly, so the sweep blanked the runner
    # invisibly (2026-11-06). A blanked stub crashes main() on the tuple unpack, but the
    # quiet mutations are scope ones: dropping cwd=UI lints the WRONG TREE, dropping the
    # stderr concat loses config errors, and dropping the existence guard turns the
    # friendly refusal into a raw FileNotFoundError. Graded against a fake eslint that
    # types a marker (proving WHERE it ran), pings stderr, emits one real-shaped finding
    # and exits 1 -- exit codes must be captured, per the module docstring's own history.
    # The UI global is repointed and restored in a finally.
    def ok(name, cond):
        if not cond:
            bad.append(name)

    def case(name, got, expect):
        if got != expect:
            bad.append(f"{name}: expected {expect!r}, got {got!r}")

    MARKER = "MARKER-exhdeps-7f3a"
    scratch = tempfile.mkdtemp(prefix="exhdeps-")
    real_ui = UI
    try:
        bin_dir = os.path.join(scratch, "node_modules", ".bin")
        os.makedirs(bin_dir)
        with open(os.path.join(scratch, "marker.txt"), "w", encoding="utf-8") as fh:
            fh.write(MARKER + "\n")
        with open(os.path.join(bin_dir, "eslint.cmd"), "w", encoding="ascii") as fh:
            fh.write("@echo off\r\n"
                     "type marker.txt\r\n"
                     "echo STDERR-PING 1>&2\r\n"
                     "echo c.tsx 1:7 warning Hook has a missing dependency "
                     "react-hooks/exhaustive-deps\r\n"
                     "echo 2 problems ^(0 errors, 2 warnings^)\r\n"
                     "exit /b 1\r\n")
        with open(os.path.join(bin_dir, "eslint"), "w", encoding="ascii") as fh:
            fh.write("#!/bin/sh\n"
                     "cat marker.txt\n"
                     "echo STDERR-PING >&2\n"
                     'echo "c.tsx 1:7 warning Hook has a missing dependency '
                     'react-hooks/exhaustive-deps"\n'
                     'echo "2 problems (0 errors, 2 warnings)"\n'
                     "exit 1\n")
        os.chmod(os.path.join(bin_dir, "eslint"), 0o700)
        try:
            # r194: the scratch tree is passed EXPLICITLY -- the UI-global
            # repointing-and-restoring dance is gone with the contract
            code, output = run_eslint(scratch)
            case("run_eslint captures the fake linter's exit code", code, 1)
            case("it runs IN the repointed UI (marker typed) and keeps stderr",
                 (MARKER in output, "STDERR-PING" in output), (True, True))
            want("the full pipeline measures the fake run", measure(output, code), (2, 1))

            bare = os.path.join(scratch, "bare")
            os.makedirs(bare)
            try:
                run_eslint(bare)
                bad.append("missing eslint: expected the SystemExit refusal, got a value")
            except SystemExit:
                pass
            except Exception as exc:
                bad.append("missing eslint: expected the SystemExit refusal, got "
                           + type(exc).__name__)
        finally:
            pass
    finally:
        shutil.rmtree(scratch, ignore_errors=True)

    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    print("SELF-TEST OK (19 cases: 15 pure + 4 through a fake eslint, one scratch tree removed)")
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


def _ladder_stubs() -> tuple[str, str]:
    """(normal, usage-error) fake eslint stub for this platform."""
    if os.name == "nt":
        return ("@echo off\r\n"
                + "echo c.tsx 1:7 warning Hook has a missing dependency react-hooks/exhaustive-deps\r\n"
                + "echo 1 problem (0 errors, 1 warnings)\r\n"
                + "exit /b 0\r\n",
                "@echo off\r\n"
                + "echo eslint: config error\r\n"
                + "exit /b 2\r\n")
    return ("#!/bin/sh" + chr(10)
            + "echo \"c.tsx 1:7 warning Hook has a missing dependency react-hooks/exhaustive-deps\"" + chr(10)
            + "echo \"1 problem (0 errors, 1 warnings)\"" + chr(10)
            + "exit 0" + chr(10),
            "#!/bin/sh" + chr(10)
            + "echo \"eslint: config error\"" + chr(10)
            + "exit 2" + chr(10))


def _ladder_write_stub(base: Path, usage: bool) -> None:
    stub, stub2 = _ladder_stubs()
    bin_eslint = base / "ui" / "node_modules" / ".bin" / ("eslint.cmd" if os.name == "nt" else "eslint")
    bin_eslint.parent.mkdir(parents=True, exist_ok=True)
    bin_eslint.write_text(stub2 if usage else stub, encoding="utf-8")
    try:
        os.chmod(bin_eslint, 0o700)
    except OSError:
        pass


def _ladder_run(base: Path, argv) -> tuple:
    import contextlib as _ctx
    import io as _io
    out, err = _io.StringIO(), _io.StringIO()
    try:
        with _ctx.redirect_stdout(out), _ctx.redirect_stderr(err):
            rc = main(argv=list(argv), root=base)
    except SystemExit as se:
        return se.code, out.getvalue() + err.getvalue()
    return rc, out.getvalue() + err.getvalue()


def _ladder_shell(files, argv=()):
    """Run main() on a fixture tree; argv markers cap0/usage/badcap steer
    the fixture and are stripped before main() sees them."""
    with tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        base = Path(td).resolve()
        for rel, content in files.items():
            dst = base / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            dst.write_text(content, encoding="utf-8")
        (base / "scripts").mkdir(parents=True, exist_ok=True)
        _ladder_write_stub(base, "usage" in argv)
        cap = 0 if "cap0" in argv else 2
        baseline_text = ('{"max_exhaustive_deps": "999"}' if "badcap" in argv
                         else '{"max_exhaustive_deps": ' + str(cap) + '}')
        (base / "scripts" / "exhaustive-deps-baseline.json").write_text(
            baseline_text, encoding="utf-8")
        return _ladder_run(base, [a for a in argv
                                  if not a.startswith(("cap0", "usage", "badcap"))])


def _ladder_rung_file_written() -> bool:
    """Rung 4: the baseline file on disk actually carries the new count."""
    with tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        base = Path(td).resolve()
        dst = base / "ui" / "src" / "c.tsx"
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_text("// linted\n", encoding="utf-8")
        _ladder_write_stub(base, usage=False)
        (base / "scripts").mkdir(parents=True, exist_ok=True)
        (base / "scripts" / "exhaustive-deps-baseline.json").write_text(
            '{"max_exhaustive_deps": 5}', encoding="utf-8")
        rc, _text = _ladder_run(base, ["--set-baseline"])
        written = json.loads((base / "scripts" / "exhaustive-deps-baseline.json").read_text(encoding="utf-8"))
        if rc != 0 or written.get("max_exhaustive_deps") != 1:
            print("  x rung 4: the baseline file must carry the measured count, got %r" % (written,),
                  file=sys.stderr)
            return False
    return True


def _ladder_rung_missing_bin() -> bool:
    """Rung 6: a missing eslint binary refuses, naming the path."""
    with tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        base = Path(td).resolve()
        (base / "scripts").mkdir(parents=True, exist_ok=True)
        (base / "scripts" / "exhaustive-deps-baseline.json").write_text(
            '{"max_exhaustive_deps": 2}', encoding="utf-8")
        rc, _text = _ladder_run(base, [])
        if "eslint not found" not in str(rc):
            print("  x rung 6: a missing linter must refuse naming the path (rc=%r)" % (rc,),
                  file=sys.stderr)
            return False
    return True


def _ladder_rung_nested() -> bool:
    """Rung 7: nested --self-test passes under the re-entry guard."""
    with tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        rc, text = _ladder_run(Path(td).resolve(), ["--self-test"])
        if rc != 0 or "SELF-TEST OK" not in text or "LADDER OK" in text:
            print("  x rung 7: nested --self-test must exit 0 without running duplicate ladder (rc=%r text=%r)"
                  % (rc, text[-90:]), file=sys.stderr)
            return False
    return True


def _shell_ladder_body() -> int:
    """Grade main()'s shell on fixture trees outside this repository."""
    linted = {"ui/src/c.tsx": "// linted\n"}
    # (rung, files, argv, ok predicate, failure message)
    shell_rungs = [
        # rung 1 -- the KILLING rung: an over-cap count fails naming the cap
        (1, linted, ("cap0",),
         lambda rc, text: rc == 1 and "exceed the cap of 0" in text,
         "an over-cap count must fail naming the cap"),
        # rung 2 -- below-cap count reads ok with lowering suggestion
        (2, linted, (),
         lambda rc, text: rc == 0 and "below cap -- consider lowering it to 1" in text,
         "a below-cap count must read ok with the suggestion"),
        # rung 3 -- --set-baseline records the measured count
        (3, linted, ("--set-baseline",),
         lambda rc, text: rc == 0 and "baseline set to 1" in text,
         "--set-baseline must record the current count"),
        # rung 5 -- usage / config error (eslint exit 2) fails closed
        (5, {}, ("usage",),
         lambda rc, text: isinstance(rc, str) and rc.startswith("eslint exited 2"),
         "a usage-error lint must fail closed on the run itself"),
        # rung 8 -- a malformed cap must refuse through main(), not widen
        # the ratchet: the stub reports 1 warning, which cap "999" used to PASS.
        (8, linted, ("badcap",),
         lambda rc, text: isinstance(rc, str) and "must be a non-negative integer" in rc,
         "a string cap must refuse naming the field"),
    ]
    shell = 0
    for rung, files, argv, ok, message in shell_rungs[:3]:
        shell += 1
        rc, text = _ladder_shell(files, argv=argv)
        if not ok(rc, text):
            print("  x rung %d: %s (rc=%r text=%r)" % (rung, message, rc, text[-90:]),
                  file=sys.stderr)
            return 1
    shell += 1
    if not _ladder_rung_file_written():
        return 1
    for rung, files, argv, ok, message in shell_rungs[3:4]:
        shell += 1
        rc, text = _ladder_shell(files, argv=argv)
        if not ok(rc, text):
            print("  x rung %d: %s (rc=%r)" % (rung, message, rc), file=sys.stderr)
            return 1
    shell += 1
    if not _ladder_rung_missing_bin():
        return 1
    shell += 1
    if not _ladder_rung_nested():
        return 1
    for rung, files, argv, ok, message in shell_rungs[4:]:
        shell += 1
        rc, text = _ladder_shell(files, argv=argv)
        if not ok(rc, text):
            print("  x rung %d: %s (rc=%r)" % (rung, message, rc), file=sys.stderr)
            return 1
    print("LADDER OK (%d rungs: over-cap, below-cap, set-baseline, file-written, config-error, missing-bin, nested-selftest, malformed-cap)" % shell)
    return 0


def main(argv=None, root=None) -> int:
    """r194: argv and root parameterized, the r166..r193 contract -- root
    redirects the UI tree AND the ratchet file together."""
    ap = argparse.ArgumentParser()
    ap.add_argument("--set-baseline", action="store_true", help="record the current count as the cap")
    ap.add_argument("--self-test", action="store_true",
                    help="Run this checker's measure() cases and exit. Pure: reads no file.")
    args = ap.parse_args(argv)

    if args.self_test:
        return self_test()
    base = REPO if root is None else Path(root).resolve()

    code, output = run_eslint(base / "ui")
    # eslint exits 1 when there are problems and 2 on a usage/config error; both mean the number
    # below may be garbage, so surface it. Exit 0 is the only fully clean case.
    if code == 2:
        raise SystemExit(f"eslint exited 2 (usage or config error), output:\n{output[:600]}")

    warnings, deps = measure(output, code)
    baseline = load_baseline(base / "scripts" / "exhaustive-deps-baseline.json")
    print(f"  warnings total: {warnings}   exhaustive-deps: {deps}   cap: {baseline}")

    if args.set_baseline:
        with open(base / "scripts" / "exhaustive-deps-baseline.json", "w",
                  encoding="utf-8", newline="\n") as fh:
            json.dump(
                {
                    "max_exhaustive_deps": deps,
                    "_note": (
                        "Ratchet cap for react-hooks/exhaustive-deps warnings. Lower it whenever a "
                        "stale closure is fixed; never raise it to make the build pass -- each unit "
                        "is a callback that can capture a stale sessionToken and read or write the "
                        "wrong store (item 69)."
                    ),
                }
                | {},
                fh,
                indent=2,
                sort_keys=False,
            )
            fh.write("\n")
        print(f"  baseline set to {deps}")
        return 0

    if deps > baseline:
        offenders = [
            ln.strip() for ln in output.splitlines() if RULE_RE.search(ln)
        ]
        print(f"  FAIL: {deps} exhaustive-deps warnings exceed the cap of {baseline}")
        for ln in offenders:
            print(f"    {ln[:150]}")
        print(
            "\n  Each of these is a callback or effect that reads a value it does not list. In this\n"
            "  codebase the dangerous instances are the ones that read sessionToken or another\n"
            "  store-scoped value: the closure keeps the token from the render that built it, so the\n"
            "  next store switch leaves the handler writing to the previous store. Fix the deps\n"
            "  array; do not raise the cap."
        )
        return 1
    if deps < baseline:
        print(f"  ok (below cap -- consider lowering it to {deps} to lock in the improvement)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
