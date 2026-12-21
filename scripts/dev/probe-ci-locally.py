#!/usr/bin/env python3.12
"""Run every GitHub Actions run step of a workflow locally, and report the verdicts.

WHY THIS EXISTS
On branch 0.0.42 no pull request has been opened, so dev-ci.yml has never graded a
commit here: a CI-required gate is only enforced when a runner runs it, and locally
that runner is the agent. This probe makes the census reproducible instead of a
one-off shell-history entry. It reads the workflow as the authority (a gates.json row
carries no command field, only a ci block), runs each step verbatim in one bash
process at the repo root, and prints a table plus a machine-readable row dump.

LOCAL CONTEXT EMULATION
A step is a script plus an environment, so the probe supplies what GitHub supplies:
the workflow env block, the step env block, and the github context values a step can
read. Every expression is substituted from the non-PR push arm (EVENT_NAME=push), so a
routing step takes the same all-buckets-true path a push to main takes, GITHUB_OUTPUT and
GITHUB_STEP_SUMMARY point at temporary files because a step appends to them, and a matrix
variable is expanded to one row per matrix combination the way a matrix job fans out. A
step that reads an earlier step answer through its step id gets that answer, because the
probe runs jobs in workflow order and records what a step wrote to its output file. An
expression this probe does not know how to answer is not guessed: the step is marked
SKIPPED-CONTEXT, because an invented value would answer a question nobody asked. When the
census is over, the root artifacts it created are removed again (cleanup_artifacts), so a
locally written drift.log or a coverage report cannot redden the root-policy step. Two runner-only env values are the
exception, each named with its reason: SCCACHE_GHA_ENABLED is forced off, because the
Actions cache backend does not exist outside the runner, and GITHUB_STEP_SUMMARY
points at a temporary file, because a step appends to it. A sccache server left
running from an earlier run is stopped before the census starts, for a reason the
comment at WORKFLOW_OVERRIDES measures.

WHAT IT DOES NOT DO
It does not emulate the runner image. A step that needs apt, docker, the network, a
secret, or the Tauri CLI is marked SKIPPED-ENV instead of being guessed at. A bare
python3 token is shimmed to python3.12 on PATH, which is what the CI interpreter pin
does; RUSTFLAGS and RUSTDOCFLAGS come from the workflow itself, so a cargo step fails
on a warning here the way it does there.

USAGE
    python3.12 scripts/dev/probe-ci-locally.py                 # the whole workflow
    python3.12 scripts/dev/probe-ci-locally.py --job ui-test   # one job
    python3.12 scripts/dev/probe-ci-locally.py --no-fail       # census only, exit 0

Exit status is 1 when any executed step is red, so a lane can use it as a gate;
--no-fail turns that off for a census run.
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
import time
from pathlib import Path

try:
    import yaml
except ImportError:  # measured on a host without PyYAML
    print("probe-ci-locally: PyYAML is required (pip install pyyaml)", file=sys.stderr)
    raise SystemExit(2)

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_WORKFLOW = ".github/workflows/dev-ci.yml"

# Steps that cannot run off the runner. Each entry is a substring of the run text,
# lowercased before the match, so a step naming any of them is skipped not failed.
ENV_SKIP = (
    "sudo ",
    "apt-get",
    "docker ",
    "playwright install",
    "npm ci",
    "curl ",
    "nf_token",
    "cargo tauri",
    "bats ",
    "cargo install ",
)

# The github context values a step may read, for the non-PR push arm. EVENT_NAME is
# push rather than pull_request because that is the event this branch will land under,
# and it is the arm that runs the full matrix, so a routing filter bug cannot hide.
CONTEXT = {
    "EVENT_NAME": "push",
    "GITHUB_EVENT_NAME": "push",
    "GITHUB_REF": "refs/heads/" + subprocess.run(
        ["git", "rev-parse", "--abbrev-ref", "HEAD"],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
    ).stdout.strip(),
    "GITHUB_SHA": subprocess.run(
        ["git", "rev-parse", "HEAD"], cwd=str(ROOT), capture_output=True, text=True
    ).stdout.strip(),
    "GITHUB_REPOSITORY": "kasirmu/kasirmu",
    "GITHUB_WORKSPACE": str(ROOT),
    "GITHUB_API_URL": "https://api.github.com",
    "RUNNER_OS": "macOS",
}

# One sccache value is forced, because the runner differs from this machine and it
# changes no verdict about the code. SCCACHE_GHA_ENABLED turns on the GitHub Actions
# cache backend, which does not exist outside the runner: every rustc call dies with
# the __mh_execute_header signature, which reddened seven cargo steps in the first
# census for a reason that lives in the probe and not the tree.
#
# The obvious companion - SCCACHE_NO_DAEMON, so a daemon cannot keep a poisoned
# environment - was measured to be worse than the problem it answered. Set it, a
# cargo-check step hung for eleven minutes with 0.44s of CPU: a stack sample put the
# process in exec_with_streaming -> read2::poll, and lsof showed an sccache process
# with PPID 1 holding both ends of the pipes cargo was waiting on. The client run
# with no daemon in the way double-forks a server that inherits the caller's output
# pipes, so cargo waits for an EOF that can never arrive. Remove the flag and the
# same step finished green in 1.12s, three times running. The daemon is therefore
# left running, and the stale one is stopped once before the census (stop_stale_server).
WORKFLOW_OVERRIDES = {
    "SCCACHE_GHA_ENABLED": "false",
}

# The expressions the probe knows how to answer. Anything else is not a value.
EXPRESSIONS = {
    "github.event_name": "push",
    "github.event.pull_request.base.sha": "",
    "github.event.pull_request.head.sha": CONTEXT["GITHUB_SHA"],
}

_WORKFLOW_ENV: dict = {}
_WORKFLOW: dict = {}
# What each executed step wrote to its GITHUB_OUTPUT file, keyed by (job, step id), so a
# later step in the same job can read the answer the way a runner lets it.
STEP_OUTPUTS: dict = {}

_EXPRESSION_RE = re.compile(r"\$\{\{\s*([^{}]+?)\s*\}\}")
_STEP_OUTPUT_RE = re.compile(r"^steps\.([A-Za-z0-9_-]+)\.outputs\.(.+)$")


def expression_tokens(text: str) -> list:
    """Every `${{ ... }}` token the text carries, in order, without the braces."""
    return _EXPRESSION_RE.findall(text)


def matrix_entries(job_name: str) -> dict:
    """The matrix a job strategy declares, keyed by variable name.

    Only top-level list values are expanded, which is the shape this workflow uses; a
    matrix built from include/exclude combinations would fan out differently and is not
    pretended at.
    """
    job = (_WORKFLOW.get("jobs") or {}).get(job_name) or {}
    matrix = ((job.get("strategy") or {}).get("matrix")) or {}
    return {str(k): list(v) for k, v in matrix.items() if isinstance(v, list)}


def step_identifiers(job_name: str) -> set:
    """The step ids a job declares: that is the part a steps read resolves against."""
    job = (_WORKFLOW.get("jobs") or {}).get(job_name) or {}
    return {str(step.get("id")) for step in (job.get("steps") or []) if step.get("id")}


def token_value(token: str, row: dict):
    """The value this probe answers for one token, or None when it cannot answer it."""
    if token in EXPRESSIONS:
        return EXPRESSIONS[token]
    if token.startswith("matrix."):
        key = token[len("matrix."):]
        values = row.get("matrix") or {}
        return str(values[key]) if key in values else None
    step = _STEP_OUTPUT_RE.match(token)
    if step:
        return STEP_OUTPUTS.get((row.get("job"), step.group(1)), {}).get(step.group(2), "")
    return None


def render(text: str, row: dict) -> str:
    """Substitute every expression the probe answers, and leave the rest untouched."""
    def one(match):
        value = token_value(match.group(1).strip(), row)
        return match.group(0) if value is None else value
    return _EXPRESSION_RE.sub(one, text)


def record_outputs(job_name: str, step_id: str, path) -> None:
    """Publish a step output file, so a later step reads it exactly as in CI."""
    if not step_id or not path:
        return
    values = {}
    try:
        for line in Path(path).read_text(encoding="utf-8").splitlines():
            key, sep, value = line.partition("=")
            if sep:
                values[key.strip()] = value
    except OSError:
        return
    STEP_OUTPUTS[(job_name, step_id)] = values


def context_env(step_env: dict, row: dict) -> tuple:
    """Return (child env, unknown expressions) for one step.

    The child env is the probe environment plus the workflow env block (with the
    runner-only sccache backend forced off), the known github context, this step env
    block, and the two file paths GitHub guarantees so a step can append under set -u.
    """
    unknown = []
    overrides = {}
    for key, value in (step_env or {}).items():
        text = str(value)
        rendered = render(text, row)
        if "${{" in rendered:
            # A token classify could not answer still stands, and that is worth naming:
            # a bash bad substitution hides behind the same failure a real defect makes.
            unknown.append(rendered)
        overrides[key] = rendered
    env = dict(os.environ)
    env.update(_WORKFLOW_ENV)
    env.update(WORKFLOW_OVERRIDES)
    env.update(CONTEXT)
    env.update(overrides)
    env["CI"] = "true"
    # GitHub guarantees these two file paths, and steps append to them under set -u.
    for key in ("GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY"):
        handle = tempfile.NamedTemporaryFile(prefix="ci-probe-output-", delete=False)
        handle.close()
        env[key] = handle.name
    return env, unknown


def python_shim() -> str | None:
    """Return a directory holding a python3 that resolves to python3.12, or None."""
    target = shutil.which("python3.12")
    if not target:
        return None
    shim = Path(tempfile.mkdtemp(prefix="ci-probe-python-"))
    try:
        os.symlink(target, shim / "python3")
    except OSError:
        return None
    return str(shim)


def classify(name: str, run: str, step_env: dict, job_name: str = "") -> str:
    """Answer RUN, SKIPPED-ENV or SKIPPED-CONTEXT for one step. Pure.

    A token in the github context, in the job matrix, or in a step this job declares by
    id is answerable; anything else is not, and a step carrying one is skipped rather
    than run against an invented value.
    """
    tokens = expression_tokens(run)
    for value in (step_env or {}).values():
        tokens += expression_tokens(str(value))
    for token in tokens:
        if token in EXPRESSIONS:
            continue
        if token.startswith("matrix."):
            if token[len("matrix."):] in matrix_entries(job_name):
                continue
            return "SKIPPED-CONTEXT"
        step = _STEP_OUTPUT_RE.match(token)
        if step and step.group(1) in step_identifiers(job_name):
            continue
        return "SKIPPED-CONTEXT"
    lowered = run.lower()
    for token in ENV_SKIP:
        if token in lowered:
            return "SKIPPED-ENV"
    return "RUN"


def step_rows(workflow_path: Path, jobs: list) -> list:
    """Every step with a run block, in workflow order, as plain dicts.

    A step that reads a matrix variable fans out to one row per matrix combination the
    way a matrix job does, so the three-way shard partition of the nextest job is three
    rows and the census covers the workspace once, not a third of it. Job order is the
    workflow order, which is what lets a step read an earlier step answer in the same job.
    """
    global _WORKFLOW_ENV, _WORKFLOW
    _WORKFLOW = yaml.safe_load(workflow_path.read_text(encoding="utf-8"))
    _WORKFLOW_ENV = {str(k): str(v) for k, v in (_WORKFLOW.get("env") or {}).items()}
    rows = []
    for job_name, job in _WORKFLOW["jobs"].items():
        if jobs and job_name not in jobs:
            continue
        matrix = matrix_entries(job_name)
        for step in job.get("steps") or []:
            run = step.get("run")
            if not run:
                continue
            step_env = {str(k): str(v) for k, v in (step.get("env") or {}).items()}
            name = str(step.get("name") or "(unnamed step)")
            verdict = classify(name, run, step_env, job_name)
            used = sorted(k for k in matrix if ("matrix." + k) in run)
            combinations = [{}]
            for key in used:
                combinations = [
                    dict(row, **{key: value})
                    for row in combinations
                    for value in matrix[key]
                ]
            for values in combinations:
                label = name
                if values:
                    label = "%s [matrix %s]" % (
                        name,
                        " ".join("%s=%s" % (k, v) for k, v in sorted(values.items())),
                    )
                rows.append({
                    "job": job_name,
                    "name": label,
                    "id": str(step.get("id") or ""),
                    "run": run,
                    "env": step_env,
                    "matrix": values,
                    "verdict": verdict,
                })
    return rows


def stop_stale_server() -> None:
    """Stop a sccache server left running by an earlier run. Best effort.

    The hazard is a daemon started under SCCACHE_GHA_ENABLED=true, which keeps that
    environment for its whole life and keeps failing rustc calls for a flag this
    probe forces off. Stopping it once before the census costs one process start and
    leaves the next caller to spawn a server with the environment the probe chose.
    Errors are ignored: no server running is the common case, sccache may not be
    installed at all, and a failure here changes no verdict by itself.

    The server the census itself starts is left running on purpose. Stopping it
    again, or never letting one start, is what hangs a cargo step; the measurement
    sits in the comment at WORKFLOW_OVERRIDES.
    """
    try:
        subprocess.run(
            ["sccache", "--stop-server"],
            cwd=str(ROOT),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=60,
        )
    except (OSError, subprocess.SubprocessError):
        pass


def execute(row: dict, timeout: int) -> dict:
    """Run one step verbatim: the run block IS a shell script, so bash gets it whole.

    Do not join multi-line blocks with an operator. A join turns a comment line into a
    syntax error, leaves a dangling operator after a control structure, and merges
    continuation flags into a path when the line-ending escape is kept. Three shapes of
    that defect were measured in the round this probe was written for, each red against
    a step that is green verbatim, so the join is a probe fault and never a verdict.
    """
    env, _unknown = context_env(row.get("env", {}), row)
    shim = python_shim()
    if shim:
        env["PATH"] = shim + os.pathsep + env.get("PATH", "")
    script = render(row["run"], row)
    try:
        proc = subprocess.run(
            ["bash", "-c", script],
            cwd=str(ROOT),
            env=env,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
        record_outputs(row.get("job", ""), row.get("id", ""), env.get("GITHUB_OUTPUT"))
        tail = (proc.stderr.strip() or proc.stdout.strip()).splitlines()[-3:]
        return {"rc": proc.returncode, "tail": tail}
    except subprocess.TimeoutExpired:
        return {"rc": "timeout", "tail": ["step exceeded %ds" % timeout]}
    finally:
        # The per-step output file and the interpreter shim are wrappers this process
        # owns, not repo state: leaving them behind accrues two hundred temp files
        # per census.
        for leftover in (env.get("GITHUB_OUTPUT"), env.get("GITHUB_STEP_SUMMARY")):
            try:
                if leftover:
                    os.unlink(leftover)
            except OSError:
                pass
        if shim:
            try:
                os.unlink(os.path.join(shim, "python3"))
                os.rmdir(shim)
            except OSError:
                pass


def snapshot_root() -> dict:
    """Map every root name to (is_dir, mtime) before a census runs."""
    snapshot = {}
    try:
        for entry in os.scandir(ROOT):
            try:
                snapshot[entry.name] = (
                    entry.is_dir(follow_symlinks=False),
                    entry.stat(follow_symlinks=False).st_mtime,
                )
            except OSError:
                snapshot[entry.name] = (False, 0.0)
    except OSError:
        pass
    return snapshot


def cleanup_artifacts(before: dict, started: float) -> list:
    """Remove the root files a census step created. Return their names.

    A CI job gets its own workspace, so an artifact a step writes to the checkout root
    (verify-ci-docs-drift's drift.log, the llvm-cov report) never meets the root-policy
    contract there. Locally they share one checkout, and a census that leaves them behind
    reddens a CI-required gate for a file no commit ever added. A name is removed only
    when it was absent before the run AND its mtime is newer than the run start: a
    concurrent lane writing a root file is never touched, and no directory is removed
    either way.
    """
    removed = []
    try:
        entries = list(os.scandir(ROOT))
    except OSError:
        return removed
    for entry in entries:
        if entry.name in before:
            continue
        try:
            if entry.is_dir(follow_symlinks=False):
                continue
            if entry.stat(follow_symlinks=False).st_mtime < started:
                continue
            os.unlink(entry.path)
            removed.append(entry.name)
        except OSError:
            pass
    return removed


def report(rows: list) -> int:
    """Print one line per step and the census line. Return the red count."""
    green = red = skipped = 0
    for row in rows:
        verdict = row["verdict"]
        if verdict != "RUN":
            skipped += 1
            print("SKIP  %-22s %-52s %s" % (row["job"], row["name"][:52], verdict))
            continue
        result = row.get("result", {})
        rc = result.get("rc")
        if rc == 0:
            green += 1
            print("ok    %-22s %s" % (row["job"], row["name"][:78]))
        else:
            red += 1
            print("RED   %-22s %-52s rc=%s" % (row["job"], row["name"][:52], rc))
            for line in result.get("tail", []):
                print("        | %s" % line[:160])
    print("")
    print(
        "probe-ci-locally: %d step(s) - %d green, %d red, %d skipped"
        % (len(rows), green, red, skipped),
    )
    # Every root artifact a census step created is removed by cleanup_artifacts after the
    # report, so the root-policy step cannot be reddened by a file no commit added. Anything
    # still standing here predates the run and is not the census's to delete.
    print("")
    print(
        "note: a sccache server may outlive this run, and that is deliberate -"
        " switching it off is what hangs a cargo step (see WORKFLOW_OVERRIDES)."
    )
    return red


def build_parser() -> argparse.ArgumentParser:
    """Command line of the probe."""
    p = argparse.ArgumentParser(
        description="Run a workflow run steps locally and report the verdicts."
    )
    p.add_argument("--workflow", default=DEFAULT_WORKFLOW)
    p.add_argument(
        "--job",
        action="append",
        default=[],
        help="limit the census to this job (repeatable)",
    )
    p.add_argument("--timeout", type=int, default=900)
    p.add_argument("--json", dest="json_path", default=None)
    p.add_argument(
        "--no-fail",
        action="store_true",
        help="census only: exit 0 even when a step is red",
    )
    return p


def main(argv=None) -> int:
    """Load the workflow, run each step, report. Exit 1 when a step is red."""
    args = build_parser().parse_args(argv)
    workflow = ROOT / args.workflow
    if not workflow.is_file():
        print("probe-ci-locally: no workflow at %s" % workflow, file=sys.stderr)
        return 2
    rows = step_rows(workflow, args.job)
    stop_stale_server()
    if not rows:
        print("probe-ci-locally: no run steps matched", file=sys.stderr)
        return 2
    started = time.time()
    root_before = snapshot_root()
    for row in rows:
        if row["verdict"] == "RUN":
            row["result"] = execute(row, args.timeout)
    if args.json_path:
        Path(args.json_path).write_text(json.dumps(rows, indent=2), encoding="utf-8")
    red = report(rows)
    leftovers = cleanup_artifacts(root_before, started)
    if leftovers:
        print(
            "note: removed the root artifact(s) the census created: %s"
            % ", ".join(sorted(leftovers)),
        )
    if args.no_fail:
        return 0
    return 1 if red else 0


if __name__ == "__main__":
    raise SystemExit(main())