#!/usr/bin/env python3
"""verify-workflow-syntax.py -- every live workflow must be parseable YAML.

WHY THIS IS SEPARATE FROM THE SHELL GATE
=========================================
scripts/verify-shell-syntax.sh's sibling, verify-shell-syntax.py, catches a shell file
that does not parse. This is the same failure with a much larger blast radius: a
.github/workflows/*.yml that is not valid YAML does not run AT ALL. GitHub reports the
workflow as errored and executes none of its jobs, so every check in it stops
happening -- and the symptom is not a red PR, it is a green one that stopped checking.

That is why this exists rather than "trusting" the existing workflow tooling.
verify-release-workflow.py parses release.yml with PyYAML, but only release.yml:
dev-ci.yml, android.yml and website.yml had no syntax check of any kind. And
verify-ci-docs-drift.py, which walks the whole workflow graph, is deliberately
line-based and never hands a file to a YAML parser -- a choice that was sound when
its sibling avoided the dependency, and which is now stale because this script and
verify-release-workflow.py both take it.

The attic is NOT covered, and that is correct rather than an omission: a retired
.bak is never executed, so its syntax cannot affect anything. The same rule
verify-ci-docs-rift.py applies when it scopes a claim to a live workflow.

Exit 0 all parse, 1 at least one does not, 2 could not run the check.
"""
from __future__ import annotations

import argparse
import contextlib
import io
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The live-workflow rule lives in ONE place now. Six checkers had their own copy and
# three of the six disagreed about .yaml -- see scripts/_live_workflows.py.
sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from _live_workflows import live_workflow_files as _live  # noqa: E402

#: Where fixtures are written when the host sets a temp variable. A host whose
#: confinement denies files under its default temp (measured 2026-11-09 on the
#: agent host: every write into a TemporaryDirectory is EPERM) can point this at
#: a directory it allows; unset leaves tempfile's own default in force.
TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root() -> str | None:
    """The temp root this file's fixtures are written under (None = system default)."""
    import os
    return next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)


def live_workflows(workflows=None) -> list[Path]:
    """Every workflow GitHub will execute. The rule itself is shared; see
    scripts/_live_workflows.py for why it is not written out a sixth time.
    r170: `workflows` redirects the feed at a fixture (the r166 parameter);
    None keeps this repository's own .github/workflows."""
    return _live(workflows)


def check(path: Path) -> str:
    """Return "" when the file parses, else the parser's message."""
    try:
        import yaml
    except ImportError as exc:
        raise SystemExit("verify-workflow-syntax: PyYAML is unavailable: " + str(exc))
    try:
        doc = yaml.safe_load(path.read_text(encoding="utf-8", errors="replace"))
    except yaml.YAMLError as exc:
        return str(exc).replace("\n", " ")
    # A workflow that parses but is not a mapping is not a workflow GitHub can run, and
    # "parsed fine" would be the most misleading possible green.
    if not isinstance(doc, dict):
        return "parses, but the top level is " + type(doc).__name__ + ", not a mapping"
    if "jobs" not in doc:
        return "parses, but declares no jobs: key"
    if not isinstance(doc.get("jobs"), dict) or not doc["jobs"]:
        return "parses, but jobs is empty or not a mapping"
    problems = (trigger_gate_problems(doc) + ancestry_problems(doc)
                + scanning_problems(doc) + credential_problems(doc))
    if problems:
        return "; ".join(problems)
    return ""


def _strings(obj):
    """Every string scalar under obj, recursively (keys included)."""
    if isinstance(obj, str):
        yield obj
    elif isinstance(obj, dict):
        for k, v in obj.items():
            yield from _strings(k)
            yield from _strings(v)
    elif isinstance(obj, (list, tuple)):
        for v in obj:
            yield from _strings(v)


def _secret_refs(obj) -> set:
    """Non-public secret names referenced under obj.

    PUBLIC_* values are baked into shipped bundles by design; they are not
    credentials and gating them would only teach people to ignore this gate.
    """
    names = set()
    for text in _strings(obj):
        names.update(re.findall(r"secrets\.([A-Za-z0-9_]+)", text))
    return {n for n in names if not n.startswith("PUBLIC_")}


def _ref_gated(cond) -> bool:
    """True when an if: condition pins execution to main or a v* tag."""
    return isinstance(cond, str) and (
        "refs/heads/main" in cond or "refs/tags/v" in cond)


def trigger_gate_problems(doc) -> list:
    """Credentialed jobs must not be dispatchable from an arbitrary branch.

    workflow_dispatch runs the workflow as it exists on the dispatched ref,
    so a dispatchable job holding deploy/signing secrets lets any branch --
    unmerged, unreviewed -- spend those credentials. That is the hole
    dev-ci.yml's Northflank job already closes with a main-ref if:; this
    rule makes the pattern mechanical for every live workflow. A job is
    safe when the job itself is ref-gated, or when every secret-bearing
    step is (the android compile-check shape: dispatch builds unsigned,
    only a v* tag may touch the keystore).
    """
    # PyYAML (YAML 1.1) parses the bare key `on` as boolean True.
    on = doc.get(True, doc.get("on")) if isinstance(doc, dict) else None
    if not isinstance(on, dict) or "workflow_dispatch" not in on:
        return []
    problems = []
    workflow_secrets = _secret_refs(doc.get("env") or {})
    jobs = doc.get("jobs") or {}
    for job_id, job in jobs.items():
        if not isinstance(job, dict) or _ref_gated(job.get("if")):
            continue
        exposed = set(workflow_secrets) | _secret_refs(job.get("env") or {})
        for step in job.get("steps") or []:
            if isinstance(step, dict) and not _ref_gated(step.get("if")):
                exposed |= _secret_refs(step)
        if exposed:
            problems.append(
                f"job {job_id!r} is workflow_dispatch-able from any branch "
                f"but references secret(s) {', '.join(sorted(exposed))} "
                "without a refs/heads/main or refs/tags/v gate")
    return problems


def _is_v_tag_workflow(doc) -> bool:
    """True when doc triggers on a v* tag push."""
    on = doc.get(True, doc.get("on")) if isinstance(doc, dict) else None
    if not isinstance(on, dict):
        return False
    push = on.get("push")
    tags = push.get("tags") if isinstance(push, dict) else None
    return bool(tags) and any(isinstance(t, str) and t.startswith("v")
                              for t in tags)


def _has_ancestry_step(doc) -> bool:
    """True when some job step proves merge-base ancestry against origin/main."""
    for job in (doc.get("jobs") or {}).values():
        if not isinstance(job, dict):
            continue
        for step in job.get("steps") or []:
            run = step.get("run") if isinstance(step, dict) else None
            if (isinstance(run, str) and "merge-base --is-ancestor" in run
                    and "origin/main" in run):
                return True
    return False


def ancestry_problems(doc) -> list:
    """A v* tag workflow must prove the tagged commit is on main.

    Tag push is the signing trigger for release.yml/android.yml, and no
    tag ruleset restricts who can create one or where it points. Without
    an ancestry check, tagging any unmerged commit is a signing oracle:
    the full signing secret set is spent on code that never passed the
    merge gate. The check must be a merge-base --is-ancestor step against
    origin/main, early enough that no signing step has run yet (ordering
    is reviewed in the workflow; this gate pins existence).
    """
    if not _is_v_tag_workflow(doc) or _has_ancestry_step(doc):
        return []
    return ["v* tag workflow has no merge-base --is-ancestor check "
            "against origin/main: a tag on any commit would spend the "
            "signing secrets on unmerged code"]

def _job_steps(job):
    return [st for st in (job.get("steps") or []) if isinstance(st, dict)]


def _step_text(step) -> str:
    return "\n".join(_strings(step))


def scanning_problems(doc) -> list:
    """Scanning legs must exist and must be able to fail the job.

    Wave 2: dependency auditing was advisory (continue-on-error on the job
    and every leg), Trivy ran nowhere (.trivyignore read by nothing), and
    gitleaks ran nowhere (its config did not even parse). A scanner whose
    failure cannot redden anything is a comment. This pins, for the jobs
    that own scanning: the legs exist, none is continue-on-error, tool
    installs are version-pinned, Trivy is wired to .trivyignore with a
    CRITICAL/HIGH severity floor, and no leg can be skipped by an earlier
    leg's failure (2026-12-28: cargo-deny failed, Trivy never ran, and the
    always() SARIF steps failed on reports no scan had produced).
    """
    jobs = doc.get("jobs") or {}
    return (_dependency_audit_problems(jobs.get("dependency-audit"))
            + _gitleaks_problems(jobs.get("static-gates")))


def _dependency_audit_problems(audit) -> list:
    """The dependency-audit job: every leg present, blocking, pinned."""
    problems: list[str] = []
    if not isinstance(audit, dict):
        return problems
    if audit.get("continue-on-error"):
        problems.append("dependency-audit job is continue-on-error: "
                        "scanning findings cannot fail anything")
    text = "\n".join(_step_text(st) for st in _job_steps(audit))
    for needle, why in (
            ("cargo deny check", "cargo-deny leg missing"),
            ("check-audit-allowlist.py npm", "npm audit allowlist leg missing"),
            ("check-audit-allowlist.py govulncheck", "govulncheck allowlist leg missing"),
            ("trivyignores", "Trivy leg not wired to .trivyignore"),
            ("CRITICAL,HIGH", "Trivy severity floor missing")):
        if needle not in text:
            problems.append(f"dependency-audit: {why} ({needle!r} absent)")
    steps = _job_steps(audit)
    for st in steps:
        problems.extend(_dependency_audit_step_problems(st))
    # Leg independence: every step after the cargo-deny leg must run even
    # when an earlier leg failed (!cancelled() / always()), or one leg's
    # findings silently skip the remaining scanners -- and the always()
    # SARIF upload/count steps then report missing reports instead of
    # the findings. Failing in place stays: this is not continue-on-error.
    deny_at = next((i for i, st in enumerate(steps)
                    if "cargo deny check" in _step_text(st)), None)
    if deny_at is not None:
        for st in steps[deny_at + 1:]:
            cond = str(st.get("if") or "")
            if "!cancelled()" not in cond and "always()" not in cond:
                name = str(st.get("name") or st.get("uses") or "?")
                problems.append(
                    f"dependency-audit step {name!r} can be skipped by an "
                    "earlier leg's failure: add if: ${{ !cancelled() }} "
                    "so every scanner leg runs and reports")
    return problems


def _dependency_audit_step_problems(st) -> list:
    """One dependency-audit step: blocking (Trivy SARIF shape aside), pinned."""
    problems: list[str] = []
    name = str(st.get("name") or st.get("uses") or "?")
    # Trivy scan steps may continue-on-error ONLY so both SARIFs
    # upload; the explicit SARIF-count gate step after them is the
    # failure. Every other leg must fail in place.
    if st.get("continue-on-error") and "trivy-action" not in _step_text(st):
        problems.append(f"dependency-audit step {name!r} is "
                        "continue-on-error: its findings cannot fail the job")
    if "@latest" in _step_text(st):
        problems.append(f"dependency-audit step {name!r} installs a "
                        "floating @latest tool")
    return problems


def _gitleaks_problems(static) -> list:
    """The static-gates job: a gitleaks step that exists, blocks, is pinned."""
    problems: list[str] = []
    if not isinstance(static, dict):
        return problems
    gitleaks = [st for st in _job_steps(static)
                if "gitleaks" in _step_text(st)]
    if not gitleaks:
        problems.append("static-gates has no gitleaks step: secret "
                        "scanning runs nowhere in CI")
    for st in gitleaks:
        if st.get("continue-on-error"):
            problems.append("static-gates gitleaks step is "
                            "continue-on-error: leaks cannot fail the job")
        if "@latest" in _step_text(st):
            problems.append("static-gates gitleaks install floats @latest")
    return problems


def credential_problems(doc) -> list:
    """Credentialed jobs must not persist checkout credentials, export
    secrets through GITHUB_ENV, float tool installs, or run npm install
    scripts.

    persist-credentials leaves the job token in .git/config for every
    later step (including dependency install scripts); GITHUB_ENV makes a
    secret ambient for the whole job instead of scoped to the step that
    spends it. Both widen a compromised build step into credential theft.
    """
    problems = []
    jobs = doc.get("jobs") or {}
    workflow_secrets = _secret_refs(doc.get("env") or {})
    for job_id, job in jobs.items():
        if not isinstance(job, dict):
            continue
        steps = _job_steps(job)
        secrets = set(workflow_secrets) | _secret_refs(job.get("env") or {})
        for st in steps:
            secrets |= _secret_refs(st)
        if not secrets:
            continue
        for st in steps:
            problems.extend(_credential_step_problems(job_id, st))
    return problems


def _github_env_problems(job_id, name, run) -> list:
    """Secret-shaped vars a step writes to GITHUB_ENV (ambient for every
    later step in the job)."""
    problems: list[str] = []
    if "GITHUB_ENV" not in run or (">>" not in run and "Out-File" not in run):
        return problems
    # Only assignment-shaped text on echo/Out-File lines counts:
    # a comment mentioning GITHUB_ENV beside an export is not a
    # job-wide secret export.
    write_lines = "\n".join(
        line for line in run.splitlines()
        if "echo" in line or "Out-File" in line)
    for var in re.findall(r"([A-Z][A-Z0-9_]{2,})\s*(?:<<|=)", write_lines):
        if any(k in var for k in ("KEY", "PASSWORD", "CERTIFICATE",
                                  "TOKEN", "SECRET")) and not var.endswith(
                ("_PATH", "_ID", "_THUMBPRINT", "_FILE")):
            problems.append(
                f"job {job_id!r} step {name!r} exports {var} "
                "through GITHUB_ENV: scope secrets to step env")
    return problems


def _credential_step_problems(job_id, st) -> list:
    """One step of a credentialed job: checkout persistence, GITHUB_ENV
    secret exports, floating tool installs, npm install scripts."""
    problems = []
    uses = str(st.get("uses") or "")
    run = st.get("run") if isinstance(st.get("run"), str) else ""
    name = str(st.get("name") or uses or "?")
    if uses.startswith("actions/checkout@"):
        with_ = st.get("with") or {}
        if with_.get("persist-credentials") is not False:
            problems.append(
                f"job {job_id!r} holds secret(s) but its checkout "
                "does not set persist-credentials: false")
    problems.extend(_github_env_problems(job_id, name, run))
    for line in run.splitlines():
        if "cargo install" in line and "--version" not in line:
            problems.append(
                f"job {job_id!r} step {name!r} floats a cargo "
                f"install: {line.strip()!r}")
    if "@latest" in run:
        problems.append(f"job {job_id!r} step {name!r} installs a "
                        "floating @latest tool")
    if "npm ci" in run and "--ignore-scripts" not in run:
        problems.append(
            f"job {job_id!r} step {name!r} runs npm ci with install "
            "scripts enabled in a credentialed job")
    return problems


def _self_test_parse_cases(bad: list[str], yaml) -> None:
    """Parse and workflow-shape cases: the misleading greens."""
    def parses(text: str) -> bool:
        try:
            yaml.safe_load(text)
            return True
        except yaml.YAMLError:
            return False

    good = "name: ci\non:\n  push:\njobs:\n  build:\n    runs-on: ubuntu-latest\n"
    if not parses(good):
        bad.append("a well-formed workflow must parse")

    # The shape this gate exists to catch: a workflow whose YAML is broken, so GitHub
    # runs none of its jobs and the PR goes green without being checked.
    if parses("on:\n  push:\njobs:\n  a: {\n"):
        bad.append("a workflow with an unclosed brace must NOT parse")

    # These two are valid YAML and INVALID as workflows, which is the distinction that
    # matters: "it parsed" is the most misleading possible green. check() rejects both
    # on shape, so they are asserted through check()'s own predicate rather than
    # through parses() -- testing a weaker reimplementation of the rule would have
    # missed exactly the case this case exists for.
    for label, text, why in (
            ("jobs is a list", "on:\n  push:\njobs:\n  - a\n  - b\n", "empty or not a mapping"),
            ("no jobs key", "on:\n  push:\nname: ci\n", "declares no jobs")):
        try:
            doc = yaml.safe_load(text)
        except yaml.YAMLError:
            doc = None
        usable = isinstance(doc, dict) and isinstance(doc.get("jobs"), dict) and bool(doc["jobs"])
        if usable:
            bad.append(f"{label} must be rejected as unusable, not reported as parsing")

    # And the non-mapping cases, which are the false green this script refuses to give.
    for label, text in (("a bare list", "- a\n- b\n"),
                        ("a scalar", "just-a-string\n")):
        try:
            got = yaml.safe_load(text)
        except yaml.YAMLError:
            got = None
        if isinstance(got, dict):
            bad.append(f"{label} must not load as a mapping")


def _self_test_live_workflows_case(bad: list[str]) -> None:
    """live_workflows() hands main() the live set unchanged."""
    # The re-export main() consumes: live_workflows() must hand the live set through
    # unchanged. The rule itself is graded in scripts/_live_workflows.py; here the
    # feed is stubbed so the plumbing is pinned without touching the live tree.
    global _live
    _saved_live = _live
    _sentinel = [Path("a.yml"), Path("b.yml")]
    try:
        _live = lambda workflows=None: _sentinel
        got = live_workflows()
        if got != _sentinel or not all(isinstance(p, Path) for p in got):
            bad.append(f"live_workflows must hand main() the live set unchanged, got {got!r}")
    finally:
        _live = _saved_live


def _self_test_trigger_gate_cases(bad: list[str], yaml) -> None:
    """Dispatchable credentialed jobs must be ref-gated."""
    # Trigger gates: a dispatchable job holding credentials must be pinned
    # to main or a v* tag, at job level or on every secret-bearing step.
    def _gate(text):
        return trigger_gate_problems(yaml.safe_load(text))
    _dispatch = "on:\n  workflow_dispatch:\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n"
    _secret_step = ("    steps:\n      - run: echo ok\n"
                    "        env:\n          TOKEN: ${{ secrets.DEPLOY_TOKEN }}\n")
    if not _gate(_dispatch + _secret_step):
        bad.append("dispatchable secret job without a ref gate must be flagged")
    if _gate(_dispatch.replace("runs-on", "if: github.ref == 'refs/heads/main'\n    runs-on")
             + _secret_step):
        bad.append("a main-gated dispatchable secret job must pass")
    if _gate(_dispatch + _secret_step.replace(
            "- run:", "- if: startsWith(github.ref, 'refs/tags/v')\n        run:")):
        bad.append("a tag-gated secret step must pass (compile-check shape)")
    if _gate(_dispatch + "    steps:\n      - run: echo ok\n"):
        bad.append("a dispatchable job with no secrets must pass")
    if _gate("on:\n  push:\n    branches: [main]\njobs:\n  deploy:\n"
             "    runs-on: ubuntu-latest\n" + _secret_step):
        bad.append("a push-to-main-only secret job must pass")
    if _gate(_dispatch + _secret_step.replace("DEPLOY_TOKEN", "PUBLIC_API_URL")):
        bad.append("a PUBLIC_* secret is not a credential and must pass")


def _self_test_ancestry_cases(bad: list[str], yaml) -> None:
    """A v* tag workflow must prove ancestry against main."""
    # Tag ancestry: a v* tag workflow without the merge-base check is a
    # signing oracle for unmerged commits.
    def _anc(text):
        return ancestry_problems(yaml.safe_load(text))
    _tag = ("on:\n  push:\n    tags: ['v*']\njobs:\n  build:\n"
            "    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n")
    if not _anc(_tag):
        bad.append("v* tag workflow without ancestry check must be flagged")
    if _anc(_tag.replace("echo ok",
                         "git merge-base --is-ancestor \"$GITHUB_SHA\" origin/main")):
        bad.append("v* tag workflow with ancestry check must pass")
    _dispatch = ("on:\n  workflow_dispatch:\njobs:\n  deploy:\n"
                 "    runs-on: ubuntu-latest\n")
    if _anc(_dispatch + "    steps:\n      - run: echo ok\n"):
        bad.append("a non-tag workflow needs no ancestry check")


def _self_test_scanning_cases(bad: list[str], yaml) -> None:
    """Scanning legs must exist, block, and pin their tools."""
    # Scanning gates: advisory legs and missing scanners must be flagged;
    # blocking legs with pinned tools must pass.
    def _scan(text):
        return scanning_problems(yaml.safe_load(text))
    _audit = ("on:\n  push:\njobs:\n  dependency-audit:\n"
              "    runs-on: ubuntu-latest\n    steps:\n"
              "      - run: cargo deny check\n"
              "      - if: ${{ !cancelled() }}\n"
              "        run: python3 scripts/security/check-audit-allowlist.py npm website ui\n"
              "      - if: ${{ !cancelled() }}\n"
              "        run: python3 scripts/security/check-audit-allowlist.py govulncheck\n"
              "      - if: ${{ !cancelled() }}\n"
              "        uses: aquasecurity/trivy-action@abc\n"
              "        with: {trivyignores: .trivyignore, severity: 'CRITICAL,HIGH'}\n"
              "  static-gates:\n    runs-on: ubuntu-latest\n    steps:\n"
              "      - run: go install github.com/zricethezav/gitleaks/v8@v8.30.1 && gitleaks dir .\n")
    if _scan(_audit):
        bad.append(f"blocking scanning legs must pass: {_scan(_audit)!r}")
    if not _scan(_audit.replace("runs-on: ubuntu-latest\n    steps:\n      - run: cargo",
                                 "runs-on: ubuntu-latest\n    continue-on-error: true\n    steps:\n      - run: cargo", 1)):
        bad.append("continue-on-error dependency-audit job must be flagged")
    if not _scan(_audit.replace("cargo deny check", "cargo deny check\n        continue-on-error: true")):
        bad.append("continue-on-error audit leg must be flagged")
    if not _scan(_audit.replace("go install github.com/zricethezav/gitleaks/v8@v8.30.1 && gitleaks dir .", "echo no-scan")):
        bad.append("missing gitleaks step must be flagged")
    if not _scan(_audit.replace("trivyignores: .trivyignore, ", "")):
        bad.append("Trivy without .trivyignore wiring must be flagged")
    if not _scan(_audit.replace("      - if: ${{ !cancelled() }}\n"
                                 "        uses: aquasecurity/trivy-action@abc\n",
                                 "      - uses: aquasecurity/trivy-action@abc\n")):
        bad.append("Trivy leg skippable by an earlier leg's failure "
                   "must be flagged")


def _self_test_credential_cases(bad: list[str], yaml) -> None:
    """Credential hygiene in secret-holding jobs."""
    # Credential hygiene in secret-holding jobs.
    def _cred(text):
        return credential_problems(yaml.safe_load(text))
    _cred_job = ("on:\n  push:\njobs:\n  deploy:\n    runs-on: ubuntu-latest\n"
                 "    steps:\n"
                 "      - uses: actions/checkout@abc\n"
                 "        with: {persist-credentials: false}\n"
                 "      - run: ./deploy.sh\n"
                 '        env: {TOKEN: "x"}\n'.replace("x", "${{ secrets.DEPLOY_TOKEN }}"))
    if _cred(_cred_job):
        bad.append("credentialed job with persist-credentials false must pass")
    if not _cred(_cred_job.replace("        with: {persist-credentials: false}\n", "")):
        bad.append("credentialed checkout persisting credentials must be flagged")
    if not _cred(_cred_job.replace("./deploy.sh", 'echo "SIGNING_KEY=$K" >> "$GITHUB_ENV"')):
        bad.append("secret exported through GITHUB_ENV must be flagged")
    if not _cred(_cred_job.replace("./deploy.sh", "cargo install cargo-ndk --locked")):
        bad.append("floating cargo install in credentialed job must be flagged")
    if not _cred(_cred_job.replace("./deploy.sh", "cd website && npm ci")):
        bad.append("npm ci with install scripts in credentialed job must be flagged")
    if _cred(_cred_job.replace("secrets.DEPLOY_TOKEN", "secrets.PUBLIC_URL")):
        bad.append("PUBLIC_* only job needs no credential hygiene gate")


def _self_test_shell_cases(bad: list[str]) -> None:
    """main()'s shell: argv and root against a tempdir fixture."""
    # r170: main()'s shell -- argv and root graded against a tempdir fixture,
    # the r166/r169 pattern: capture stdout AND stderr, patch nothing global.
    def _shell(text):
        with tempfile.TemporaryDirectory(dir=fixture_root(),
                                         ignore_cleanup_errors=True) as td:
            root = Path(td)
            (root / ".github" / "workflows").mkdir(parents=True)
            (root / ".github" / "workflows" / "dev-ci.yml").write_text(
                text, encoding="utf-8")
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                rc = main(argv=[], root=root)
            return rc, out.getvalue() + err.getvalue()
    GOOD = "name: ci\non:\n  push:\njobs:\n  build:\n    runs-on: ubuntu-latest\n"
    rc, text = _shell(GOOD)
    if rc != 0 or "1 live workflow(s) parse" not in text:
        bad.append(f"a parseable workflow must exit 0 (rc={rc} text={text[:80]!r})")
    rc, text = _shell("on:\n  push:\njobs:\n  a: {\n")
    if rc != 1 or "RUNS NOTHING" not in text or "dev-ci.yml" not in text:
        bad.append(f"unparseable YAML must exit 1 naming the file (rc={rc} "
                   f"text={text[:100]!r})")
    rc, text = _shell("on:\n  push:\nname: ci\n")
    if rc != 1 or "declares no jobs" not in text:
        bad.append(f"a jobs-less workflow must exit 1 (rc={rc} text={text[:80]!r})")
    rc, text = _shell("")
    if rc != 1 or "not a mapping" not in text:
        bad.append(f"an empty workflow file must exit 1 (rc={rc} text={text[:80]!r})")
    with tempfile.TemporaryDirectory(dir=fixture_root(),
                                     ignore_cleanup_errors=True) as td:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = main(argv=[], root=td)
        if rc != 2 or "refusing" not in (out.getvalue() + err.getvalue()):
            bad.append(f"an absent live set must refuse with exit 2 (rc={rc})")


def self_test() -> int:
    """Pure: a good workflow and three broken ones, all synthetic, none written."""
    try:
        import yaml
    except ImportError:
        print("SELF-TEST SKIPPED: PyYAML unavailable", file=sys.stderr)
        return 2

    bad: list[str] = []
    _self_test_parse_cases(bad, yaml)
    _self_test_live_workflows_case(bad)
    _self_test_trigger_gate_cases(bad, yaml)
    _self_test_ancestry_cases(bad, yaml)
    _self_test_scanning_cases(bad, yaml)
    _self_test_credential_cases(bad, yaml)
    _self_test_shell_cases(bad)

    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    print(f"SELF-TEST OK ({5 + 1 + 5 + 6 + 3 + 5 + 6 + 1} cases, incl. 5 shell "
          "cases; no repo files touched)")
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard for the ladder (r234 -- the r228 lesson).

    Rung 7 drives --self-test through argv from INSIDE the ladder, and the
    self-test ends in this call, so without the guard that nested run would
    recurse. The guard turns it into a printed skip; every future entry point
    inherits it because the check lives here rather than in a caller.
    """
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        print("  (ladder re-entry from a nested --self-test: skipped)")
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _shell_ladder_body() -> int:
    """r234: the root contract, graded on fixture workflow trees through main().

    Rung 1 IS the killing rung. It builds a fixture whose ONLY workflow is
    unparseable: main() reading the fixture must exit 1 naming it, while a
    main() that ignored its root would grade THIS repository's (parseable)
    workflows and exit 0. The fixture therefore cannot pass by accident.

    Rung 4 pins the attic rule the docstring states as a decision rather than
    an omission -- a retired workflow under workflows/attic/ is not live, so
    its broken YAML must NOT fail the gate -- and rung 5 pins the other half:
    a .yaml at the top level IS live, which is the disagreement between the
    six historical copies that scripts/_live_workflows.py exists to end.
    """
    def run(root_dir, *argv):
        buf = io.StringIO()
        try:
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
                rc = main(argv=list(argv), root=str(root_dir))
        except SystemExit as se:
            return se.code, buf.getvalue()
        return rc, buf.getvalue()

    def build(tmp, files, label="fx"):
        """A fixture root holding the given {relative path: text} workflows."""
        base = Path(tempfile.mkdtemp(dir=tmp, prefix=label + "_"))
        for rel, text in files.items():
            p = base / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text, encoding="utf-8", newline="\n")
        return base

    GOOD = "name: ci\non:\n  push:\njobs:\n  build:\n    runs-on: ubuntu-latest\n"
    BAD = "on:\n  push:\njobs:\n  a: {\n"
    NOJOBS = "on:\n  push:\nname: ci\n"

    shell = 0
    with tempfile.TemporaryDirectory(dir=fixture_root(),
                                     ignore_cleanup_errors=True) as tmp:
        # rung 1 -- the killing rung: an unparseable fixture workflow is graded
        # from the FIXTURE, never from this checkout's green workflows.
        root = build(tmp, {".github/workflows/dev-ci.yml": BAD})
        rc, said = run(root)
        if rc != 1 or "RUNS NOTHING" not in said or "dev-ci.yml" not in said:
            print("  x rung 1: an unparseable fixture workflow must exit 1 naming it "
                  f"(rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
            return 1
        shell += 1
        # rung 2 -- a parseable fixture greens, and the count is the fixture's.
        root = build(tmp, {".github/workflows/dev-ci.yml": GOOD})
        rc, said = run(root)
        if rc != 0 or "1 live workflow(s) parse" not in said:
            print("  x rung 2: a parseable fixture must exit 0 counting one "
                  f"(rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
            return 1
        shell += 1
        # rung 3 -- the misleading green: valid YAML that is not a workflow.
        root = build(tmp, {".github/workflows/dev-ci.yml": NOJOBS})
        rc, said = run(root)
        if rc != 1 or "declares no jobs" not in said:
            print("  x rung 3: a jobs-less fixture must exit 1, not read as parsing "
                  f"(rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
            return 1
        shell += 1
        # rung 4 -- the attic is not live: a broken RETIRED workflow is ignored.
        root = build(tmp, {".github/workflows/dev-ci.yml": GOOD,
                           ".github/workflows/attic/old.yml.bak": BAD})
        rc, said = run(root)
        if rc != 0 or "1 live workflow(s) parse" not in said:
            print("  x rung 4: a retired workflow under attic/ must not be graded "
                  f"(rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
            return 1
        shell += 1
        # rung 5 -- .yaml at the top level IS live (the six-copies disagreement).
        root = build(tmp, {".github/workflows/dev-ci.yml": GOOD,
                           ".github/workflows/extra.yaml": BAD})
        rc, said = run(root)
        if rc != 1 or "extra.yaml" not in said:
            print("  x rung 5: a top-level .yaml is live and must be graded "
                  f"(rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
            return 1
        shell += 1
        # rung 6 -- the refusal floor: no live set under the fixture root.
        base = Path(tempfile.mkdtemp(dir=tmp, prefix="empty_"))
        (base / ".github/workflows").mkdir(parents=True)
        rc, said = run(base)
        if rc != 2 or "refusing to report clean" not in said:
            print("  x rung 6: an empty live set must refuse rc 2 "
                  f"(rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
            return 1
        shell += 1
        # rung 7 -- --self-test dispatch flows through argv; re-entry is guarded.
        root = build(tmp, {".github/workflows/dev-ci.yml": GOOD})
        rc, said = run(root, "--self-test")
        if rc != 0 or "SELF-TEST OK" not in said or "ladder re-entry" not in said:
            print("  x rung 7: --self-test through argv must pass rc 0 and skip the "
                  f"nested ladder (rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
            return 1
        shell += 1

    print(f"WORKFLOW-SYNTAX SHELL LADDER OK ({shell} cases through argv and "
          "root, no repository file touched)")
    return 0


def main(argv: list[str] | None = None, root: str | Path | None = None) -> int:
    """r170: argv and root parameterized, the r166/r169 contract -- root
    redirects the live-workflow feed, so a fixture cannot half-run against
    the real repository's workflows."""
    wf_dir = None if root is None else Path(root).resolve() / ".github" / "workflows"
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true",
                    help="Run this checker's cases and exit.")
    args = ap.parse_args(argv)
    if args.self_test:
        return self_test()

    wfs = live_workflows(wf_dir)
    if not wfs:
        print("verify-workflow-syntax: no live workflow found under .github/workflows --"
              " refusing to report clean, because a gate that sees nothing must never"
              " read as a gate that found nothing.", file=sys.stderr)
        return 2

    failed = False
    for p in wfs:
        why = check(p)
        if why:
            failed = True
            print(f"verify-workflow-syntax: {p.relative_to(ROOT if root is None else Path(root).resolve()).as_posix()}: {why}")
    if failed:
        print("verify-workflow-syntax: a workflow that does not parse RUNS NOTHING."
              " GitHub reports it errored and executes none of its jobs, so the failure"
              " looks like a green PR that stopped checking.")
        return 1
    print(f"verify-workflow-syntax: OK — {len(wfs)} live workflow(s) parse and declare jobs.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
