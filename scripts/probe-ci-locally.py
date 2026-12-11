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
routing step takes the same all-buckets-true path a push to main takes, and GITHUB_OUTPUT
points at a temporary file because a step appends to it. An expression this probe does
not know how to answer is not guessed: the step is marked SKIPPED-CONTEXT, because an
invented value would answer a question nobody asked. Two runner-only env values are
the exception and are named with their reason: SCCACHE_GHA_ENABLED is forced off,
because the Actions cache service does not exist outside the runner, and
GITHUB_STEP_SUMMARY points at a temporary file, because a step appends to it.

WHAT IT DOES NOT DO
It does not emulate the runner image. A step that needs apt, docker, the network, a
secret, or the Tauri CLI is marked SKIPPED-ENV instead of being guessed at. A bare
python3 token is shimmed to python3.12 on PATH, which is what the CI interpreter pin
does; RUSTFLAGS and RUSTDOCFLAGS come from the workflow itself, so a cargo step fails
on a warning here the way it does there.

USAGE
    python3.12 scripts/probe-ci-locally.py                 # the whole workflow
    python3.12 scripts/probe-ci-locally.py --job ui-test   # one job
    python3.12 scripts/probe-ci-locally.py --no-fail       # census only, exit 0

Exit status is 1 when any executed step is red, so a lane can use it as a gate;
--no-fail turns that off for a census run.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

try:
    import yaml
except ImportError:  # measured on a host without PyYAML
    print("probe-ci-locally: PyYAML is required (pip install pyyaml)", file=sys.stderr)
    raise SystemExit(2)

ROOT = Path(__file__).resolve().parents[1]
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

# The workflow env turns on the GitHub Actions cache backend for sccache. Outside the
# runner that service does not exist and every rustc call dies with the
# __mh_execute_header signature, so the census reddens seven cargo steps for a reason
# that lives in the probe, not the tree. The local sccache works with it off, and the
# flag changes no verdict about the code, so it is forced off here.
WORKFLOW_OVERRIDES = {"SCCACHE_GHA_ENABLED": "false"}

# The workflow env turns on the GitHub Actions cache backend for sccache. Outside the
# runner that service does not exist and every rustc call dies with the
# __mh_execute_header signature, so the census reddens seven cargo steps for a reason
# that lives in the probe, not the tree. The local sccache works with it off, and the
# flag changes no verdict about the code, so it is forced off here.
WORKFLOW_OVERRIDES = {"SCCACHE_GHA_ENABLED": "false"}

# The expressions the probe knows how to answer. Anything else is not a value.
EXPRESSIONS = {
    "github.event_name": "push",
    "github.event.pull_request.base.sha": "",
    "github.event.pull_request.head.sha": CONTEXT["GITHUB_SHA"],
}

_WORKFLOW_ENV: dict = {}


def context_env(step_env: dict) -> tuple:
    """Return (child env, unknown expressions) for one step.

    The child env is the probe environment plus the workflow env block (with the
    runner-only sccache backend forced off), the known github context, this step env
    block, and the two file paths GitHub guarantees so a step can append under set -u.
    """
    unknown = []
    overrides = {}
    for key, value in (step_env or {}).items():
        text = str(value)
        if text.startswith("${{") and text.endswith("}}"):
            token = text[3:-2].strip()
            if token not in EXPRESSIONS:
                unknown.append(text)
                continue
            overrides[key] = EXPRESSIONS[token]
        else:
            overrides[key] = text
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


def classify(name: str, run: str, step_env: dict) -> str:
    """Answer RUN, SKIPPED-ENV or SKIPPED-CONTEXT for one step. Pure."""
    for value in (step_env or {}).values():
        text = str(value)
        if text.startswith("${{") and text[3:-2].strip() not in EXPRESSIONS:
            return "SKIPPED-CONTEXT"
    if "${{" in run:
        return "SKIPPED-CONTEXT"
    lowered = run.lower()
    for token in ENV_SKIP:
        if token in lowered:
            return "SKIPPED-ENV"
    return "RUN"


def step_rows(workflow_path: Path, jobs: list) -> list:
    """Every step with a run block, in workflow order, as plain dicts."""
    global _WORKFLOW_ENV
    data = yaml.safe_load(workflow_path.read_text(encoding="utf-8"))
    _WORKFLOW_ENV = {str(k): str(v) for k, v in (data.get("env") or {}).items()}
    rows = []
    for job_name, job in data["jobs"].items():
        if jobs and job_name not in jobs:
            continue
        for step in job.get("steps") or []:
            run = step.get("run")
            if not run:
                continue
            step_env = {str(k): str(v) for k, v in (step.get("env") or {}).items()}
            rows.append({
                "job": job_name,
                "name": str(step.get("name") or "(unnamed step)"),
                "run": run,
                "env": step_env,
                "verdict": classify(str(step.get("name") or ""), run, step_env),
            })
    return rows


def execute(row: dict, timeout: int) -> dict:
    """Run one step verbatim: the run block IS a shell script, so bash gets it whole.

    Do not join multi-line blocks with an operator. A join turns a comment line into a
    syntax error, leaves a dangling operator after a control structure, and merges
    continuation flags into a path when the line-ending escape is kept. Three shapes of
    that defect were measured in the round this probe was written for, each red against
    a step that is green verbatim, so the join is a probe fault and never a verdict.
    """
    env, _unknown = context_env(row.get("env", {}))
    shim = python_shim()
    if shim:
        env["PATH"] = shim + os.pathsep + env.get("PATH", "")
    try:
        proc = subprocess.run(
            ["bash", "-c", row["run"]],
            cwd=str(ROOT),
            env=env,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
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
    artifact = ROOT / "coverage-probe.json"
    if artifact.exists():
        print("note: %s exists (gitignored)." % artifact)
        print("      The root-policy gate names it a stray root file until it is removed,")
        print("      so delete it after grading the coverage floors.")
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
    if not rows:
        print("probe-ci-locally: no run steps matched", file=sys.stderr)
        return 2
    for row in rows:
        if row["verdict"] == "RUN":
            row["result"] = execute(row, args.timeout)
    if args.json_path:
        Path(args.json_path).write_text(json.dumps(rows, indent=2), encoding="utf-8")
    red = report(rows)
    if args.no_fail:
        return 0
    return 1 if red else 0


if __name__ == "__main__":
    raise SystemExit(main())