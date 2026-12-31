#!/usr/bin/env python3
"""Cross-check scripts/gates.json against the runners it names.

WHY THIS EXISTS
===============

scripts/gates.json is the single source of truth for gate names and status
(AUDIT-27 CI-08). It records, per gate, which `step "..."` in scripts/check.sh runs it
and which steps in .github/workflows/dev-ci.yml run it under CI. Nothing verified
those claims, so they rot silently:

  * `coverage-floors` declared the CI step "Generate coverage report". No such step has
    ever existed -- dev-ci.yml has carried "Coverage report" since e44fed2b2. The gate is
    genuinely enforced, so the roster was not wrong about enforcement, only about the
    name -- which is worse for an audit, because a reader checking the roster concludes
    the gate has no CI runner.

A claim in a file that nothing checks is documentation with JSON syntax. This turns the
two halves into a comparison, so a rename on either side shows up.

WHAT IT CHECKS
===============

For every gate declaring runners, each declared step name must resolve:

  - CI steps against `- name: <step>` IN THE DECLARED JOB. Whole-file matching
    was replaced 2026-11-08: a step present in the workflow but under a
    DIFFERENT job passed the old matcher, and drift's dangling_ci_refs checks
    job EXISTENCE only (verify-ci-docs-drift.py:326), so the containment
    promise was unchecked. Measured before wiring: 63 declared steps across 18
    jobs in dev-ci.yml, zero misfiled -- but four of 171 distinct step names
    span 2-5 jobs (shared setup like "Install cargo-nextest"), so whole-file
    matching had real ambiguity to misresolve. Rows resolve against the
    workflow they name (2026-12-25: website.yml deploy gate rostered);
    a row naming a workflow file that does not exist is REFUSED.
  - REVERSE direction on the ci axis: every CI step that RUNS a checker script
    must resolve to the roster or check.sh -- a step invoking scripts/<x> with
    no row naming it, no gates.json mention of <x>, and no check.sh presence is
    a finding, across EVERY file in .github/workflows (the axis is CI, not one
    file). Wired 2026-11-08, measured first: 146 distinct (step,
    script) invocations across 5 files, zero unrecorded; the one prose mention
    (a website prebuild script named inside the Route step's comment) is
    removed by whole-line comment stripping, and website.yml's deploy step
    (wrangler-deploy.sh) is exempt via the explicit TOOLING_SCRIPTS allowlist
    -- deploy scripts are not gates. The stats badge generator joined it
    2026-12-28: stats.yml (added 2026-12-27) runs scripts/dev/stats.py to
    generate and publish the lines-of-code badge, grading nothing, and the
    first roster run after it landed reported it recorded nowhere -- the
    reverse walk working, the exemption list one publish helper behind.
    Both drift and this checker iterate
    gates, so only a step-first walk can see a step with no row -- the
    founding blind spot, closed on its last open axis.
  - PARITY guard on the reverse walk (2026-11-08): per file, the raw `- name:`
    list-item count must equal the parsed step count or the checker REFUSES --
    a shape change that made the parser miss steps would otherwise silently
    under-report the very findings this walk exists to catch.
  - SELF-TEST COMMANDS RESOLVE (2026-11-08): a row's self_test names its
    policing command; every script token in it must exist as a file, else a
    finding -- a renamed script would otherwise leave the roster pointing at a
    ghost. Measured first: 9 rows carry self_test, one script token each,
    zero missing.
  - check.sh runners against `step "<name>"`, PREFIX-matched, because several steps
    carry a decorator (`step "clippy workspace"`, `step "no-raw-params (ADR #7 Phase 4)"`)
    and exact matching over-reports on those.
  - a CENSUS of the prefix population: labels resolving ONLY through the decorator
    rule are printed with their resolution kind, so the ambiguity the matcher itself
    flags is measured on every run instead of left as a prompt to read two lists
    (2026-11-08: three -- one decorated, two space-ambiguous; "feature registry" ->
    "feature registry parity" and "windows config" -> "windows config drift" are
    word-boundary shapes, not decorators, and the exact spellings are already declared
    by the local-matrix rows). Spelled exactly in the dedicated rows the same day
    (gates.json: "feature registry parity", "windows config drift",
    "no-raw-params (ADR #7 Phase 4)"), so the live census is now EMPTY and the
    decorator rule remains purely defensive.
  - a CENSUS of duplicate runner declarations: labels named by more than one gate
    are printed with the declaring ids, on both the check.sh and ci axes. One step
    can legitimately back several rows -- a 2026-09-29 batch row alongside a
    dedicated row -- so this is visibility, not a finding (2026-11-08: six on
    check.sh, zero on ci; four involve the local-matrix batch rows, two the
    checker-selftest-companions row; a seventh -- "core size ratchet", declared
    by both core-size and core-size-ratchet -- was two rows for one gate and the
    rows merged the same day).

KNOWN FALSE POSITIVE, deliberately not "fixed":

  `panic-inventory` declares the runner label "panic-inventory", but check.sh runs it as
  an INLINE block (check.sh:373-390) rather than through `step "..."` like the other 225
  steps (226 step lines measured 2026-11-08). It is required and it runs; the label names no step. The roster carries a
  `_runner_note` saying so, and this script honours that note rather than reporting it --
  otherwise every run would flag a gate that is working.

Exit code 0 = every declared runner resolves.
Exit code 1 = at least one declared step does not exist in the runner it names.
Exit code 2 = a REFUSED command line (a named root resolved to no file).
"""

from __future__ import annotations

import argparse
import json
import os
import re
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


ROOT = Path(__file__).resolve().parents[2]

STEP_RE = re.compile(r'^\s*-\s+name:s*(.+?)\s*$', re.M)
# Line-anchored, the same shape as verify-gate-completeness.py's STEP_RE: one
# canonical extraction of what a step IS. The old unanchored form matched
# `step "..."` anywhere in the text, so a COMMENT mentioning a step name would
# have counted as a step and let a stale needle resolve against a phantom --
# none today (measured 2026-11-08: both forms yield identical 226-match sets on
# the live check.sh), and now it cannot happen.
SH_STEP_RE = re.compile(r'(?m)^\s*step\s+"([^"]+)"')


def resolves(declared: str, actual: list[str]) -> bool:
    """True when `declared` names a step that exists, allowing a decorator.

    Decorators are a SPACE or an OPEN-BRACKET after the whole label, so several
    steps are spelled `clippy workspace` / `no-raw-params (ADR #7 Phase 4)` while
    the roster names the bare stem. A HYPHEN is not a decorator:
    `skill-drift-guard` is a different step from `skill-drift`.

    Known ambiguity, not papered over: a space is both a decorator separator and
    a word boundary, so `Coverage` matches `Coverage report`. That is why this
    is a prompt to read the two lists rather than proof of a defect.
    """
    if declared in actual:
        return True
    for n in actual:
        for sep in (" ", "("):
            if n.startswith(declared + sep):
                return True
    return False


def prefix_resolutions(declared_labels: list[str],
                       sh_steps: list[str]) -> list[tuple[str, str, str]]:
    """Declared labels that resolve ONLY through the decorator rule, with how.

    Returns (declared, actual, kind) triples: kind "decorated" for a
    parenthesised suffix -- with or without an intervening space, which is how
    the canonical case is actually spelled: "no-raw-params (ADR #7 Phase 4)" --
    and "space-ambiguous" for any other space suffix, the shape resolves()'s
    own docstring flags as unresolvable from text alone. Exact matches are not
    listed: the point is to make the prefix population VISIBLE on every run
    instead of leaving it as a prompt to read two lists by hand."""
    out = []
    for lab in sorted(set(declared_labels)):
        if lab in sh_steps:
            continue
        for n in sh_steps:
            if n.startswith(lab + "(") or n.startswith(lab + " ("):
                out.append((lab, n, "decorated"))
                break
            if n.startswith(lab + " "):
                out.append((lab, n, "space-ambiguous"))
                break
    return out


def duplicate_declarations(gates, axis: str) -> list[tuple[str, list[str]]]:
    """Runner labels declared by MORE THAN ONE gate, with the declaring ids.

    One step can legitimately back several rows -- a 2026-09-29 batch row
    (added to close unrowed steps) alongside the step's own dedicated row -- so
    this is a CENSUS, not a finding: the population should be visible without
    grepping the roster by hand. Repeats WITHIN one row's list are not
    represented here (measured zero 2026-11-08; a repeat says nothing new)."""
    owners: dict[str, set[str]] = {}
    for g in gates:
        gid = g.get("id", "?")
        if axis == "ci":
            needles = (g.get("ci") or {}).get("steps") or []
        else:
            needles = (g.get("runners") or {}).get("check.sh") or []
        for n in needles:
            owners.setdefault(n, set()).add(gid)
    return sorted((n, sorted(gs)) for n, gs in owners.items() if len(gs) > 1)


def gate_exit(has_unresolved: bool, has_unclaimed: bool, has_st_missing: bool,
              has_dup_labels: bool) -> int:
    """The gate's exit contract, as ONE named function (r161 -- the limit r160
    named: the rc wiring was probe-proven but no case graded it). The four
    finding classes are independent; any one alone fails the gate, and all
    empty is the only zero."""
    return 1 if (has_unresolved or has_unclaimed
                 or has_st_missing or has_dup_labels) else 0


def duplicate_report(axis: str,
                     dups: list[tuple[str, list[str]]]) -> tuple[bool, list[str]]:
    """(is_finding, lines) for one axis's duplicate census.

    The check.sh axis is FAIL-CLOSED since r160: the only overlaps it ever
    showed were the 2026-09-30 batch claims, audited batch-first and pruned
    2026-11-09 (register r159), so zero is the measured steady state and any
    duplicate is a new ownership ambiguity, the core-size shape. The ci axis
    stays a note: shared setup steps repeat across jobs by design."""
    head = f"{len(dups)} runner label(s) declared by more than one gate ({axis} axis):"
    body = [f"    {lab!r} <- {', '.join(gs)}" for lab, gs in dups]
    if axis == "check.sh":
        return True, [head] + body
    return False, ["  note: " + head] + body


def cross_job_step_names(job_steps: dict[str, list[str]]) -> list[tuple[str, list[str]]]:
    """Step names that appear under MORE THAN ONE job, with the jobs.

    Shared setup steps are legitimate -- these are exactly the names the old
    whole-file matcher could resolve from the wrong job, which is why
    job-scoped resolution exists. Census, not a finding (2026-11-08: four of
    171 distinct names, e.g. "Install cargo-nextest" in three jobs)."""
    owners: dict[str, list[str]] = {}
    for job, steps in job_steps.items():
        for st in steps:
            owners.setdefault(st, []).append(job)
    return sorted((st, js) for st, js in owners.items() if len(js) > 1)


def parse_parity(text: str, parsed_count: int) -> bool:
    """True when the parser collected every `- name:` list item the file shows.

    The reverse walk is only as honest as the step parse: a workflow whose
    step items sit at an indent the parser does not visit would be SILENTLY
    under-reported (a blind spot rebuilt by a shape change). Parity compares
    the raw list-item count against the parsed step count and lets main()
    refuse on mismatch -- a loud refusal beats a quiet partial walk."""
    return len(re.findall(r"^\s+- name:\s", text, re.M)) == parsed_count


def self_test_findings(gates, exists):
    """A row's self_test names the command that polices it. If that command's
    script is renamed or deleted, nothing else fails loudly -- the roster keeps
    pointing at a ghost. Every script token in the command must resolve as a
    file; the existence predicate is injected so the self-test stays pure.
    Measured 2026-11-08: 9 rows carry self_test, one script token each,
    zero missing."""
    out = []
    for g in gates:
        st = g.get("self_test")
        if not st:
            continue
        for tok in re.findall(r"[A-Za-z0-9_./\\-]+\.(?:py|mjs|sh|ps1)", st):
            if not exists(tok):
                out.append((g.get("id", "?"), st, tok))
    return out


def workflow_steps_with_runs(text: str) -> dict[str, list[tuple[str, str]]]:
    """Parse the workflow into {job: [(step name, run text)]}.

    Same walk as the step-name parser, but also captures each step's `run:`
    payload -- a single-line `run: cmd`, or a `run: |` block's lines collected
    while more-indented than the `run:` key (blank lines pass through). Steps
    driven by `uses:` carry an empty run. Comment lines are kept verbatim here;
    unclaimed_ci_invocations strips them, because dev-ci.yml's Route step
    MENTIONS a website prebuild script in prose (the one measured false
    positive, 2026-11-08)."""
    jobs: dict[str, list[list[str]]] = {}
    in_jobs = False
    cur: str | None = None
    step: list[str] | None = None
    collecting = False
    run_indent = 0
    for line in text.splitlines():
        if re.match(r"^jobs:\s*$", line):
            in_jobs = True
            cur = None
            step = None
            collecting = False
            continue
        if not in_jobs:
            continue
        m = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
        if m:
            cur = m.group(1)
            jobs[cur] = []
            step = None
            collecting = False
            continue
        if line and not line[0].isspace():
            in_jobs = False
            cur = None
            step = None
            collecting = False
            continue
        m = re.match(r"^\s+- name:\s*(.*?)\s*$", line)
        if m and cur is not None:
            step = [m.group(1).strip().strip('"'), ""]
            jobs[cur].append(step)
            collecting = False
            continue
        if step is None:
            continue
        if collecting:
            if line.strip() == "":
                step[1] += "\n"
                continue
            indent = len(line) - len(line.lstrip())
            if indent < run_indent:
                collecting = False
            else:
                step[1] += line.strip() + "\n"
            continue
        m = re.match(r"^(\s+)run:\s*(.*?)\s*$", line)
        if m and not step[1]:
            rest = m.group(2)
            if rest and not rest.startswith(("|", ">")):
                step[1] = rest + "\n"
            else:
                run_indent = len(m.group(1)) + 2
                collecting = True
    return {job: [(nm, r) for nm, r in steps]
            for job, steps in jobs.items()}


def workflow_job_steps(text: str) -> dict[str, list[str]]:
    """Parse the workflow into {job: [step names]}, list items only.

    GitHub Actions job keys sit at two-space indent under the top-level `jobs:`
    key; a step name is a `- name:` LIST ITEM inside the job. A bare `name:`
    (job-level metadata) is not a list item and is not collected -- the old
    whole-file extraction could not tell the two apart."""
    return {job: [name for name, _ in steps]
            for job, steps in workflow_steps_with_runs(text).items()}


def named_workflows(gates) -> list[tuple[str, str]]:
    """(gate id, workflow) for every row naming a CI workflow file."""
    return [(g.get("id", "?"), g["ci"]["workflow"])
            for g in gates
            if isinstance((g.get("ci") or {}).get("workflow"), str)]


# Publish/deploy tooling that CI runs but which is not a gate. EXPLICIT and
# dated: an addition must name the script's reader and why it is not a checker.
# Entries are FULL repo-relative paths, never basenames: "stats.py" is a generic
# name, and a basename exemption would silently cover a future checker that
# happens to share it (the self-test pins a same-basename script elsewhere as
# a finding). Members:
#   2026-11-08: website.yml#Deploy runs wrangler-deploy.sh, which reads
#     CLOUDFLARE_API_TOKEN and exits 1 without it
#     (scripts/release/wrangler-deploy.sh:52-70).
#   2026-12-28: stats.yml#regenerate runs scripts/dev/stats.py, which only
#     generates the lines-of-code badge stats.json the workflow publishes to
#     the stats-badge branch; it grades nothing and is not a merge gate
#     (docs/operations/ci-pipeline.md), so rostering it as a gate would claim
#     enforcement that does not exist.
# 2026-12-31 (doc audit): report-deepsource-coverage.sh joined -- the
# report-only DeepSource coverage step (56ea947ca) uploads the Rust lcov
# report and grades nothing (continue-on-error); the coverage-floors row
# owns the blocking verdict, so no roster row is honest for the upload.
TOOLING_SCRIPTS = {"scripts/release/wrangler-deploy.sh", "scripts/dev/stats.py",
                   "scripts/ci/report-deepsource-coverage.sh"}


def unclaimed_ci_invocations(runs, declared_steps, roster_text, sh_text):
    """CI steps invoking a checker script that NOTHING records.

    The reverse direction on the ci axis: gate_findings resolves declared ->
    actual; this walks ACTUAL -> declared, so a checker CI runs can no longer
    escape every gate-iterating checker. An invocation is blind-spot-free when
    any one of these holds: a row names the step in ci.steps, the script name
    appears anywhere in gates.json (a needle or self-test resolves to it), or
    the script runs in check.sh (where verify-gate-completeness enforces the
    claim), or the script's full path is in TOOLING_SCRIPTS (publish/deploy
    helpers are not gates). Whole-line comments are stripped first -- prose
    mentions of other scripts are not invocations. Measured 2026-11-08 across
    ALL workflow files:
    146 distinct (step, script) invocations, zero genuinely unrecorded."""
    out = []
    for job, steps in sorted(runs.items()):
        for name, run in steps:
            if not run or name in declared_steps:
                continue
            body = "\n".join(l for l in run.splitlines()
                             if not l.lstrip().startswith("#"))
            for m in re.finditer(
                    r"((?:scripts/|.agents/skills/[a-z0-9-]+/scripts/)"
                    r"[A-Za-z0-9_./-]+\.(?:py|mjs|sh|ps1))", body):
                script = m.group(1).split("/")[-1]
                if (m.group(1) in TOOLING_SCRIPTS
                        or script in roster_text or script in sh_text):
                    continue
                out.append((job, name, script))
    return out


def _ci_gate_findings(g, gid, job_steps):
    """Unresolved ci.steps labels for one gate."""
    ci = g.get("ci") or {}
    steps = ci.get("steps") or []
    if not steps:
        return []
    allowed = job_steps.get(f"{ci.get('workflow')}#{ci.get('job')}")
    if allowed is None:
        allowed = job_steps.get(ci.get("job"))
    if allowed is None:
        return [(gid, "ci-job", ci.get("job"))]
    return [(gid, "ci", step) for step in steps if step not in allowed]


def _check_sh_gate_findings(g, gid, sh_steps, body):
    """Unresolved check.sh runner labels for one gate."""
    out = []
    for step in (g.get("runners", {}).get("check.sh") or []):
        if resolves(step, sh_steps):
            continue
        if body and step in body:
            # Present in check.sh, just not declared through step().
            print(f"  note: {gid} -> check.sh runs {step!r} inline, not via step()")
            continue
        out.append((gid, "check.sh", step))
    return out


def gate_findings(gates, job_steps: dict[str, list[str]], sh_steps: list[str],
                  inline_markers=None):
    """Every declared runner label that does not resolve.

    Skips a gate carrying `_runner_note`: the roster has already recorded why that
    runner is not a step(). A label may also appear as an INLINE block rather than
    a step() -- several advisory legs in check.sh are -- so `inline_markers` holds
    the raw script text and a label found there is treated as running, with the
    finding downgraded rather than reported.
    """
    out = []
    body = inline_markers or ""
    for g in gates:
        if "_runner_note" in g:
            continue
        gid = g.get("id", "?")
        out.extend(_ci_gate_findings(g, gid, job_steps))
        out.extend(_check_sh_gate_findings(g, gid, sh_steps, body))
    return out



def _self_test() -> int:
    """Prove the matcher on both directions. A checker that cannot fail is worse than
    none, so each case states what must NOT match as well as what must."""
    cases = [
        ("exact name resolves",
         resolves("Coverage report", ["Coverage report"]), True),
        ("a decorated step resolves by prefix",
         resolves("clippy", ["clippy workspace"]), True),
        ("a parenthesised decorator resolves",
         resolves("no-raw-params", ["no-raw-params (ADR #7 Phase 4)"]), True),
        ("a stale name does NOT resolve",
         resolves("Generate coverage report", ["Coverage report"]), False),
        ("a prefix does not match a longer unrelated step",
         resolves("coverage", ["Coverage report"]), False),
        ("empty step list resolves nothing",
         resolves("Coverage report", []), False),
        # A SPACE suffix is a DECORATOR and a delimiter at once, so "Coverage"
        # matches "Coverage report" and that is not resolvable from the text alone.
        # Pinned as the known ambiguity rather than asserted either way: the check
        # is a prompt to read the two lists, and a hyphenated decorator
        # ("skill-drift-guard" vs "skill-drift") is correctly NOT a match.
        ("a hyphenated suffix is a different step, not a decorator",
         resolves("skill-drift", ["skill-drift-guard"]), False),
        ("a notated inline runner is skipped",
         gate_findings(
             [{"id": "panic", "_runner_note": "inline", "runners": {"check.sh": ["panic"]}}],
             {}, ["panic"]),
         []),
        ("a stale CI step is reported",
         [x[2] for x in gate_findings(
             [{"id": "cov", "ci": {"workflow": "dev-ci.yml", "job": "a",
                                  "steps": ["Nope"]}}],
             {"a": ["Real"]}, [])],
         ["Nope"]),
        ("a stale check.sh runner is reported",
         [x[2] for x in gate_findings(
             [{"id": "cov", "runners": {"check.sh": ["Nope"]}}], {}, ["Real"])],
         ["Nope"]),
        ("a step in the declared job resolves",
         gate_findings(
             [{"id": "g", "ci": {"workflow": "dev-ci.yml", "job": "a",
                                  "steps": ["X"]}}], {"a": ["X"]}, []),
         []),
        ("a step in the file but a DIFFERENT job does NOT resolve",
         [x[2] for x in gate_findings(
             [{"id": "g", "ci": {"workflow": "dev-ci.yml", "job": "a",
                                  "steps": ["X"]}}], {"a": ["Y"], "b": ["X"]}, [])],
         ["X"]),
        ("a declared job missing from the workflow is a finding",
         [x[1:] for x in gate_findings(
             [{"id": "g", "ci": {"workflow": "dev-ci.yml", "job": "ghost",
                                  "steps": ["X"]}}], {"a": ["X"]}, [])],
         [("ci-job", "ghost")]),
        ("rows without ci steps are not job-checked",
         gate_findings(
             [{"id": "g", "ci": {"workflow": "dev-ci.yml", "job": "a"}}], {}, []),
         []),
        ("workflow_job_steps collects list items only, drops strays",
         workflow_job_steps("jobs:" + chr(10) + '  - name: Stray' + chr(10)
                            + "  a:" + chr(10)
                            + "    steps:" + chr(10) + '      - name: "X"'
                            + chr(10) + "    name: NotAStep" + chr(10) + "  b:"
                            + chr(10) + "    runs-on: z" + chr(10)),
         {"a": ["X"], "b": []}),
        ("named workflows are collected for resolution",
         named_workflows(
             [{"id": "a", "ci": {"workflow": "dev-ci.yml"}},
              {"id": "b", "ci": {"workflow": "website.yml"}}]),
         [("a", "dev-ci.yml"), ("b", "website.yml")]),
        ("workflow_steps_with_runs captures runs",
         workflow_steps_with_runs("jobs:" + chr(10) + "  a:" + chr(10)
                                  + "    steps:" + chr(10) + "      - name: One"
                                  + chr(10) + "        run: python3 scripts/x.py"
                                  + chr(10) + "      - name: Two" + chr(10)
                                  + "        env:" + chr(10) + "          E: v"
                                  + chr(10) + "        run: |" + chr(10)
                                  + "          python3 scripts/y.py" + chr(10)
                                  + "          # see scripts/z.py" + chr(10)
                                  + "        working-directory: ui" + chr(10)
                                  + "  b:" + chr(10) + "    runs-on: z"
                                  + chr(10)),
         {"a": [("One", "python3 scripts/x.py\n"),
                ("Two", "python3 scripts/y.py\n# see scripts/z.py\n")],
          "b": []}),
        ("an unrecorded CI invocation is a finding",
         unclaimed_ci_invocations(
             {"a": [("Ghost", "python3 scripts/ghost-check.py\n")]}, set(),
             "", ""),
         [("a", "Ghost", "ghost-check.py")]),
        ("a script known to the roster or check.sh is not a finding",
         unclaimed_ci_invocations(
             {"a": [("A", "python3 scripts/known.py\n"),
                    ("B", "python3 scripts/other.py\n")]}, set(),
             '"known.py"', "other.py --flag"),
         []),
        ("a comment-only mention is not an invocation",
         unclaimed_ci_invocations(
             {"a": [("C", "# runs scripts/ghost-check.py\n")]}, set(), "", ""),
         []),
        ("a tooling script is exempt",
         unclaimed_ci_invocations(
             {"a": [("Deploy", "bash scripts/release/wrangler-deploy.sh\n")]},
             set(), "", ""),
         []),
        ("the stats badge generator is exempt by full path",
         unclaimed_ci_invocations(
             {"regenerate": [("Regenerate and publish to stats-badge branch",
                              "python3 scripts/dev/stats.py --out x\n")]},
             set(), "", ""),
         []),
        ("a same-basename stats script elsewhere is NOT exempt",
         unclaimed_ci_invocations(
             {"a": [("Stats check", "python3 scripts/checks/stats.py\n")]},
             set(), "", ""),
         [("a", "Stats check", "stats.py")]),
        ("a same-basename deploy script elsewhere is NOT exempt",
         unclaimed_ci_invocations(
             {"a": [("Deploy", "bash scripts/checks/wrangler-deploy.sh\n")]},
             set(), "", ""),
         [("a", "Deploy", "wrangler-deploy.sh")]),
        ("parity holds when every list item is collected",
         parse_parity("jobs:" + chr(10) + "  a:" + chr(10) + "    steps:"
                      + chr(10) + "      - name: X" + chr(10), 1), True),
        ("a missed list item fails parity",
         parse_parity("jobs:" + chr(10) + "  a:" + chr(10) + "    steps:"
                      + chr(10) + "      - name: X" + chr(10), 2), False),
        ("a commented mention is not a list item",
         parse_parity("# - name: prose" + chr(10), 0), True),
        ("a missing self-test script is a finding",
         self_test_findings(
             [{"id": "x", "self_test": "python3 scripts/ghost.py --self-test"}],
             lambda p: False),
         [("x", "python3 scripts/ghost.py --self-test", "scripts/ghost.py")]),
        ("an existing self-test script passes",
         self_test_findings(
             [{"id": "x", "self_test": "python3 scripts/real.py --self-test"}],
             lambda p: True),
         []),
        ("rows without self_test are skipped",
         self_test_findings([{"id": "y"}], lambda p: False),
         []),
        ("a step named by a row is skipped",
         unclaimed_ci_invocations(
             {"a": [("Named", "python3 scripts/ghost-check.py\n")]},
             {"Named"}, "", ""),
         []),
        ("a shared step name is listed with its jobs",
         cross_job_step_names({"a": ["X"], "b": ["X", "Y"]}),
         [("X", ["a", "b"])]),
        ("disjoint job steps are not listed",
         cross_job_step_names({"a": ["X"], "b": ["Y"]}), []),
        ("a decorator-only resolution is listed",
         prefix_resolutions(["no-raw-params"], ["no-raw-params (ADR #7 Phase 4)"]),
         [("no-raw-params", "no-raw-params (ADR #7 Phase 4)", "decorated")]),
        ("an exact match is not listed",
         prefix_resolutions(["Coverage report"], ["Coverage report"]), []),
        ("a space suffix is listed as ambiguous",
         prefix_resolutions(["Coverage"], ["Coverage report"]),
         [("Coverage", "Coverage report", "space-ambiguous")]),
        ("a non-matching label is not listed",
         prefix_resolutions(["Nope"], ["Real"]), []),
        ("a comment-mentioned step is not counted",
         SH_STEP_RE.findall('# step "ghost" x' + chr(10) + 'step "real" c c' + chr(10)),
         ["real"]),
        ("a cross-row duplicate is listed",
         duplicate_declarations(
             [{"id": "a", "runners": {"check.sh": ["x"]}},
              {"id": "b", "runners": {"check.sh": ["x", "y"]}}], "check.sh"),
         [("x", ["a", "b"])]),
        ("a unique needle is not listed",
         duplicate_declarations(
             [{"id": "a", "runners": {"check.sh": ["x"]}}], "check.sh"), []),
        ("the ci axis is inspected separately",
         duplicate_declarations(
             [{"id": "a", "ci": {"steps": ["s"]}},
              {"id": "b", "ci": {"steps": ["s"]}}], "ci"),
         [("s", ["a", "b"])]),
        ("an empty roster lists nothing",
         duplicate_declarations([], "check.sh"), []),
        ("the check.sh duplicate census is fail-closed",
         duplicate_report("check.sh", [("x", ["a", "b"])]),
         (True, ["1 runner label(s) declared by more than one gate (check.sh axis):",
                 "    'x' <- a, b"])),
        ("an unresolved runner alone fails the gate",
         gate_exit(True, False, False, False), 1),
        ("a duplicate-label finding alone fails the gate",
         gate_exit(False, False, False, True), 1),
        ("no finding class is the only zero",
         gate_exit(False, False, False, False), 0),
        ("an unclaimed step alone fails the gate",
         gate_exit(False, True, False, False), 1),
        ("a starved step alone fails the gate",
         gate_exit(False, False, True, False), 1),
        ("the exit contract is exhaustive: the want side is the spec, not the function",
         [gate_exit(u, c, m, d) for u in (False, True) for c in (False, True)
          for m in (False, True) for d in (False, True)],
         [1 if (u or c or m or d) else 0 for u in (False, True)
          for c in (False, True) for m in (False, True) for d in (False, True)]),
        ("the ci axis stays a note",
         duplicate_report("ci", [("s", ["a", "b"])]),
         (False, ["  note: 1 runner label(s) declared by more than one gate (ci axis):",
                  "    's' <- a, b"])),
    ]
    bad = 0
    for name, fn, want in cases:
        got = fn() if callable(fn) else fn
        ok = got == want
        bad += 0 if ok else 1
        print(f"  {name:<48} {'ok' if ok else f'FAIL (got {got!r}, want {want!r})'}")
    print(f"SELF-TEST {'FAILED' if bad else 'OK'} "
          f"({len(cases)} pure cases; no repo files touched)")
    return 1 if bad else 0


def self_test() -> int:
    rc = _self_test()
    if rc != 0:
        return rc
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


def _shell_ladder_body() -> int:
    """Grade main()'s shell on fixture trees outside this repository."""
    import contextlib
    import io as _io
    import json as _json

    def _shell_run(rows, argv=None, starve=False) -> tuple[int, str]:
        with tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
            fixture_root_dir = Path(td).resolve()
            (fixture_root_dir / "scripts").mkdir(parents=True)
            (fixture_root_dir / ".github" / "workflows").mkdir(parents=True)
            (fixture_root_dir / "scripts" / "gates.json").write_text(
                _json.dumps({"gates": rows}), encoding="utf-8"
            )
            (fixture_root_dir / ".github" / "workflows" / "nightly.yml").write_text(
                "", encoding="utf-8"
            )
            (fixture_root_dir / "scripts" / "check.sh").write_text(
                'step "x" "echo hi"\n', encoding="utf-8"
            )
            if not starve:
                (fixture_root_dir / ".github" / "workflows" / "dev-ci.yml").write_text(
                    "", encoding="utf-8"
                )
            out, err = _io.StringIO(), _io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                try:
                    rc = main(argv=[] if argv is None else argv, root=fixture_root_dir)
                except SystemExit as se:
                    rc = se.code if isinstance(se.code, int) else 1
            return rc, out.getvalue() + err.getvalue()

    rungs = 0

    # rung 1 -- the KILLING rung: unresolved runner label fails rc 1
    rungs += 1
    rc, text = _shell_run([{"id": "a", "runners": {"check.sh": ["ghost_runner"]}}])
    if rc != 1 or "do not resolve" not in text:
        print(f"  x rung 1: unresolved label must fail rc 1 (rc={rc} text={text[-100:]!r})", file=sys.stderr)
        return 1

    # rung 2 -- clean fixture passes with rc 0
    rungs += 1
    rc, text = _shell_run([{"id": "a", "runners": {"check.sh": ["x"]}}])
    if rc != 0 or "every declared runner resolves" not in text:
        print(f"  x rung 2: clean fixture must pass rc 0 (rc={rc} text={text[-100:]!r})", file=sys.stderr)
        return 1

    # rung 3 -- duplicate runner label fails rc 1
    rungs += 1
    rc, text = _shell_run([{"id": "a", "runners": {"check.sh": ["x"]}},
                           {"id": "b", "runners": {"check.sh": ["x"]}}])
    if rc != 1 or "declared by more than one gate" not in text:
        print(f"  x rung 3: duplicate label must fail rc 1 (rc={rc} text={text[-100:]!r})", file=sys.stderr)
        return 1

    # rung 4 -- starved corpus (missing dev-ci.yml) refuses with rc 2
    rungs += 1
    rc, text = _shell_run([{"id": "a", "runners": {"check.sh": ["x"]}}], starve=True)
    if rc != 2 or "REFUSED" not in text:
        print(f"  x rung 4: starved corpus must refuse rc 2 (rc={rc} text={text[-100:]!r})", file=sys.stderr)
        return 1

    # rung 5 -- missing named workflow refuses with rc 2
    rungs += 1
    rc, text = _shell_run([{"id": "a", "ci": {"workflow": "ghost.yml"}}])
    if rc != 2 or "REFUSED" not in text:
        print(f"  x rung 5: missing workflow must refuse rc 2 (rc={rc} text={text[-100:]!r})", file=sys.stderr)
        return 1

    # rung 6 -- nested --self-test passes through argv under re-entry guard
    rungs += 1
    rc, text = _shell_run([{"id": "a", "runners": {"check.sh": ["x"]}}], argv=["--self-test"])
    if rc != 0 or "SELF-TEST OK" not in text:
        print(f"  x rung 6: nested --self-test must exit 0 (rc={rc} text={text[-100:]!r})", file=sys.stderr)
        return 1

    print(f"LADDER OK ({rungs} rungs: unresolved-kill, clean-pass, duplicate-fail, starved-refusal, missing-workflow-refusal, nested-selftest)")
    return 0


def _load_inputs(root):
    """(roster_text, gates, ci_text, sh_text), or None on a starved corpus."""
    roster = root / "scripts/gates.json"
    workflow = root / ".github/workflows/dev-ci.yml"
    check_sh = root / "scripts/check.sh"
    for p in (roster, workflow, check_sh):
        if not p.is_file():
            print(f"REFUSED: {p} does not exist; refusing to report a starved corpus",
                  file=sys.stderr)
            return None

    roster_text = roster.read_text(encoding="utf-8")
    gates = json.loads(roster_text)["gates"]
    ci_text = workflow.read_text(encoding="utf-8", errors="replace")
    sh_text = check_sh.read_text(encoding="utf-8", errors="replace")

    return roster_text, gates, ci_text, sh_text


def _collect_job_steps(root, gates, ci_text):
    """{job: [step names]} across dev-ci and every named workflow, or None."""
    job_steps = workflow_job_steps(ci_text)
    for gid, wf in named_workflows(gates):
        wf_path = root / ".github/workflows" / wf
        if not wf_path.is_file():
            print(f"REFUSED: gate '{gid}' names workflow '{wf}' which does not exist;"
                  " refusing to resolve its steps against another file.",
                  file=sys.stderr)
            return None
        if wf != "dev-ci.yml":
            for job, steps in workflow_job_steps(
                    wf_path.read_text(encoding="utf-8", errors="replace")).items():
                job_steps[f"{wf}#{job}"] = steps
    return job_steps


def _print_checked(quiet, gates, job_steps, sh_steps, prefixes):
    if not quiet:
        print(f"checked {len(gates)} gate(s) against "
              f"{sum(len(v) for v in job_steps.values())} CI step(s) in "
              f"{len(job_steps)} job(s) and {len(sh_steps)} check.sh step(s)")

    if prefixes:
        print(f"  note: {len(prefixes)} declared label(s) resolve by decorator prefix only:")
        for lab, act, kind in prefixes:
            print(f"    {lab!r} -> {act!r} ({kind})")



def _duplicate_finding(gates) -> list[str]:
    """Print the duplicate-declaration census; return finding lines."""
    dup_finding: list[str] = []
    for axis in ("check.sh", "ci"):
        dups = duplicate_declarations(gates, axis)
        if not dups:
            continue
        is_finding, lines = duplicate_report(axis, dups)
        for line in lines:
            print(line)
        if is_finding:
            dup_finding = lines

    return dup_finding


def _print_collisions(quiet, job_steps):
    collisions = cross_job_step_names(job_steps)
    if collisions and not quiet:
        print(f"  note: {len(collisions)} CI step name(s) appear under more than one job (shared"
              " setup; the ambiguity job-scoped resolution removes):")
        for name, js in collisions:
            print(f"    {name!r} <- {', '.join(js)}")



def _unclaimed_invocations(root, gates, roster_text, sh_text):
    """(unclaimed, wf_files) across every workflow, or None on refusal."""
    declared_ci = {s for g in gates
                   for s in ((g.get("ci") or {}).get("steps") or [])}
    wf_dir = root / ".github/workflows"
    wf_files = sorted(wf_dir.glob("*.yml")) + sorted(wf_dir.glob("*.yaml"))
    unclaimed = []
    for wf_path in wf_files:
        wf_text = wf_path.read_text(encoding="utf-8", errors="replace")
        runs = workflow_steps_with_runs(wf_text)
        if not parse_parity(wf_text, sum(len(v) for v in runs.values())):
            print(f"REFUSED: {wf_path.name} shows more `- name:` list items than the step"
                  " parser collected -- the file outgrew the parser's shape.",
                  file=sys.stderr)
            print("A partial walk would under-report unrecorded invocations -- "
                  "extend the parser rather than trust it here.", file=sys.stderr)
            return None
        unclaimed.extend(
            (wf_path.name,) + hit
            for hit in unclaimed_ci_invocations(
                workflow_steps_with_runs(wf_text), declared_ci, roster_text,
                sh_text))

    return unclaimed, wf_files


def _print_findings(findings, unclaimed, st_missing, dup_finding):
    if findings:
        print(f"{len(findings)} declared runner(s) do not resolve:")
        for gid, runner, step in findings:
            print(f"  {gid} -> {runner}: {step!r}")
        print("")
        print("A runner label that names no step is a claim nothing checks. Either the")
        print("runner was renamed, or the roster is stale -- resolve which before trusting")
        print("the roster as the source of truth for gate names.")

    if unclaimed:
        print(f"{len(unclaimed)} CI checker invocation(s) recorded nowhere:")
        for wf, job, name, script in unclaimed:
            print(f"  [{wf}/{job}] {name!r} :: {script}")
        print("")
        print("A checker CI runs that no row names and check.sh never runs is invisible")
        print("to every gate-iterating checker -- the founding blind spot, ci edition.")
        print("Add a row, name the step in one, or move the checker under check.sh.")
        print("If it is publish/deploy tooling that grades nothing, exempt its full")
        print("path in TOOLING_SCRIPTS with a dated reason instead of rostering it.")

    if st_missing:
        print(f"{len(st_missing)} self_test command(s) name a missing script:")
        for gid, st, tok in st_missing:
            print(f"  [{gid}] {st!r} -- missing {tok}")
    if dup_finding:
        print("")
        print("A check.sh label named by two gates has no single owner -- the same")
        print("shape as core-size/core-size-ratchet (merged 2026-11-08, register")
        print("r147). The batch overlaps that made this a census were audited")
        print("batch-first and pruned (register r159), so zero is the steady state:")
        print("resolve which row owns the label, then prune the other claim.")


def main(argv: list[str] | None = None, root: Path | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--root", default=None, help="repository root")
    ap.add_argument("--self-test", action="store_true", help="prove the matcher, touch no files")
    ap.add_argument("--quiet", action="store_true", help="only report findings")
    args = ap.parse_args(argv)

    if args.self_test:
        return self_test()

    base = ROOT if root is None else Path(root).resolve()
    if args.root is not None:
        base = Path(args.root).resolve()
    root = base
    loaded = _load_inputs(root)
    if loaded is None:
        return 2
    roster_text, gates, ci_text, sh_text = loaded
    job_steps = _collect_job_steps(root, gates, ci_text)
    if job_steps is None:
        return 2
    sh_steps = SH_STEP_RE.findall(sh_text)

    findings = gate_findings(gates, job_steps, sh_steps, inline_markers=sh_text)

    declared_sh = [s for g in gates
                   for s in (g.get("runners", {}).get("check.sh") or [])]
    prefixes = prefix_resolutions(declared_sh, sh_steps)

    _print_checked(args.quiet, gates, job_steps, sh_steps, prefixes)
    dup_finding = _duplicate_finding(gates)
    _print_collisions(args.quiet, job_steps)
    st_missing = self_test_findings(
        gates, lambda t: (root / t).is_file())
    unclaimed_result = _unclaimed_invocations(root, gates, roster_text, sh_text)
    if unclaimed_result is None:
        return 2
    unclaimed, wf_files = unclaimed_result

    _print_findings(findings, unclaimed, st_missing, dup_finding)
    rc = gate_exit(bool(findings), bool(unclaimed), bool(st_missing),
                   bool(dup_finding))
    if rc:
        return rc

    if not args.quiet:
        print(f"every declared runner resolves; {len(wf_files)} workflow file(s) walked with"
              f" {len(TOOLING_SCRIPTS)} tooling exemption(s); "
              f"{sum(1 for g in gates if g.get('self_test'))} self_test command(s) resolve")
    return 0


if __name__ == "__main__":
    sys.exit(main())
