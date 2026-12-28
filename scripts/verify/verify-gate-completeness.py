#!/usr/bin/env python3
r"""
scripts/verify/verify-gate-completeness.py — caught a gate step no roster row claims.

WHY
===

`scripts/gates.json` is the manifest of gates: for each one it records which
`step "..."` in check.sh runs it. `check-gate-runners.py` checks the OTHER direction —
that every label DECLARED in the roster resolves to a real step.

NOTHING checked that every step is DECLARED. The gap is invisible from the manifest
side: a step with no row simply is not in the list being iterated, so no tool that
walks the roster can see it. Round 148 found one such step by accident (the core-size
ratchet, which had run for months unrostered); round 149 matched every step against
every label and found seven, including `script tests` — a whole suite that had been red
for an unknown period BECAUSE nothing ran it, and was still unclaimed after it was wired.

WHAT IT CHECKS
==============

Every `step "<name>"` in scripts/check.sh is claimed by a label in gates.json, EXACTLY.
Exact is the right test here and prefix-matching is not, and the difference is measured
rather than assumed: `check-gate-runners.py` accepts a prefix because some steps are
spelled with a decorator ('clippy workspace', 'no-raw-params (ADR #7 Phase 4)'), and a
space is both a decorator separator and a word boundary. That looseness is correct in
that direction (it validates labels the roster already names) and WRONG in this one:
while the `migration` row declared the bare label "migration", the resolver reported
`migration smoke test` as claimed by prefix while `migration idempotency` was claimed by
nothing at all. Demanding an exact claim is what makes the omission visible.

The tree satisfies that today (re-measured 2026-11-08 after this file's widening:
226 steps seen including the 38 indented ones the old column-0 anchor never saw,
216 unique labels claimed exactly, 6 labels classified without a row and 4
alternate-pair labels classified for the uniqueness rule through gates.json's
classified_check_sh_steps key, 0 by prefix alone; the count grows as check.sh
grows, so read it as a date-stamped measurement, not a constant) —
so this gate starts green, which is the property round 109 established a new gate needs.

WHAT ELSE THE ROSTER CLAIMS, and where each is checked (audited 2026-10-05, round 153).
This file covers three axes; the rest are covered elsewhere, and the point of listing them
is that the list was enumerated rather than assumed:

  runners      every label resolves to a step ......... check-gate-runners.py
  runners      every step is claimed by a label ........ THIS FILE (exact, not prefix)
  ci.workflow  the workflow file exists ............... THIS FILE
  ci.job       the job exists in that workflow ........ THIS FILE
  ci.step      the step exists in that job ............ THIS FILE
  self_test    the command names a real script that
               declares the flag ...................... THIS FILE
  status       required-gate count within the budget
               baseline, and every post-baseline
               required gate carries a budget_note .... THIS FILE
  status       one of required / advisory /
               required-on-push / retired ............ THIS FILE (shape refusal,
               so a typo cannot dodge the budget) and verify-ci-docs-drift.py
  label, id    present, non-empty, ids unique ........ THIS FILE (shape refusal)
  shape        manifest/baseline/runners/ci/self_test
               types, non-empty check.sh ............. THIS FILE (shape refusal:
               wrong types were coerced into claims, measured 2026-12-28)
  _runner_note read by the resolver that needs it ..... check-gate-runners.py
  _note        read by the drift checker .............. verify-ci-docs-drift.py

  note, _parser_note  read by nobody, and both are correct as prose for a human reader
                      (`fuzz` carries a substantive note beside its _note; client-type-drift
                      explains why a naive parser breaks on its inputs).

`required-on-push` is a value load_gates() accepts and NO gate currently uses. That is a
handled-but-unused branch rather than a defect; noted so the next reader does not mistake
it for a typo in the enum.

This is the full field set of a gate record. If a NEW field is added, it is unvalidated by
definition until something reads it — which is the gap rounds 148-152 each closed one axis
at a time.

THE GATE BUDGET (formalized 2026-12-25)
=======================================

Gates only ever accumulated: 148 required at the baseline freeze, each added for a
locally good reason, none ever asked what it displaced. The budget rule makes the
trade explicit. A NEW required gate (one not in the frozen grandfathered roster in
scripts/gate-budget-baseline.json) must carry a `budget_note` in gates.json naming
what it replaces — `replaces <gate-id>: <why>`, where the named gate still exists in
the manifest and is no longer required — or why it is net-new — `net-new: <why
nothing existing covers this>`. The required-gate count (status `required` or
`required-on-push`, so the push-only status cannot be used to slip the budget) may
not exceed the baseline's `required_gate_count`: a replacement keeps the count flat,
and a net-new gate bumps the baseline in the same commit as its note, so the growth
is a reviewed act rather than drift. Retiring without replacement drops the count
below the baseline and does not fail — punishing retirement would teach lanes to
keep dead gates — but the headroom it leaves is not free to spend silently, because
any gate spending it still owes a budget_note. This axis lives in THIS file rather
than a new verifier precisely so the budget rule does not itself add a required
gate: gate-completeness is already wired in check.sh and dev-ci.yml#static-gates.

Exit 0 clean, 1 finding(s) on any axis above, 2 usage, missing evidence, or
self-test failure.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CHECK_SH = ROOT / "scripts" / "check.sh"
GATES_JSON = ROOT / "scripts" / "gates.json"

# `step "<name>" <retry-cmd> <cmd>` — the name is the first quoted field. The anchor
# allows leading whitespace: until 2026-11-08 it was column-0 only, which made every
# step inside a conditional block invisible to this checker -- 38 of check.sh's 226
# steps, including real gates (ui lint, ui typecheck, ui test), measured by the
# round-143 probe (target/probe-indented-steps.py). The deliberately unrowed labels
# and the deliberate branch-alternate labels this exposes are excused through
# gates.json's classified_check_sh_steps key, not by restoring the blindness.
STEP_RE = re.compile(r'(?m)^\s*step\s+"([^"]+)"')


def check_steps(text: str) -> list[str]:
    return STEP_RE.findall(text)


WORKFLOWS = ROOT / ".github" / "workflows"

# The complete field vocabulary of a gate record, and of its two sub-objects. Derived by
# enumerating what the manifest actually uses, then frozen here ON PURPOSE: the point is
# that adding a field requires editing this list, because an unrecognised key is how a
# claim goes missing without anything reporting it. Round 154 measured the failure --
# renaming `runners` to `runner` on one gate dropped its label from the declared set
# (166 -> 164), left the step it backed claimed by nothing, and EVERY checker still
# exited 0. A field is unvalidated by definition until something reads it.
GATE_FIELDS = frozenset({
    "id", "label", "status", "runners", "ci", "self_test", "budget_note",
    "note", "_note", "_runner_note", "_parser_note", "hooks",
})

# Hook-entry vocabulary (de1fafc6e): per-gate hook metadata consumed by
# scripts/dev/generate-hook-gates.py, which validates surface-specific key
# sets fail-closed. This set is the union, so a misspelled hook key stops
# here too instead of silently dropping a hook claim.
HOOK_FIELDS = frozenset({
    "surface", "section", "order", "folded_label", "mode",
    "tier", "area", "label", "skip_label", "advisory",
})

# Statuses that spend gate budget. required-on-push blocks on push, so it counts:
# excluding it would let a gate dodge the budget by choosing the push-only status.
REQUIRED_STATUSES = frozenset({"required", "required-on-push"})

BUDGET_BASELINE_REL = Path("scripts") / "gate-budget-baseline.json"
RUNNER_FIELDS = frozenset({"check.sh", "check:all"})
CI_FIELDS = frozenset({"workflow", "job", "step", "steps"})


def workflow_jobs(text: str) -> set[str]:
    """Job keys of a workflow file: two-space-indented names under `jobs:`."""
    m = re.search(r"(?m)^jobs:\s*$", text)
    if not m:
        return set()
    return set(re.findall(r"(?m)^  ([A-Za-z0-9_-]+):\s*$", text[m.end():]))


def _unquote_step(name: str) -> str:
    """A step name with YAML's optional surrounding quotes removed."""
    if len(name) >= 2 and name[0] == name[-1] and name[0] in "\"'":
        return name[1:-1]
    return name


def job_steps(text: str, job: str) -> list[str] | None:
    """The `- name:` values inside one job's block, or None when the job is absent."""
    m = re.search(r"(?m)^  " + re.escape(job) + r":\s*$", text)
    if not m:
        return None
    rest = text[m.end():]
    nxt = re.search(r"(?m)^  [A-Za-z0-9_-]+:\s*$", rest)
    block = rest[:nxt.start()] if nxt else rest
    # Compare by the step's YAML VALUE, not by its source spelling. A name that
    # needs a `#` or a leading bracket MUST be quoted, and the quotes are YAML
    # punctuation rather than part of the name -- measured 2026-12-22 on
    # dev-ci.yml's `- name: "Panic inventory (ADR #33)"`, which this function
    # returned WITH its quotes while gates.json (and the drift checker, which
    # strips them) held the bare name. The two checkers then disagreed about a
    # claim that was true, which is the worst shape for a pair meant to
    # corroborate each other.
    return [_unquote_step(name)
            for name in re.findall(r"(?m)^\s*- name:\s*(.+?)\s*$", block)]


def ci_findings_in(ci: dict, workflow_text: str) -> list[str]:
    """Findings for one gate's `ci` block against a workflow's text.

    Split out so the self-test can drive the REAL logic with a fixture workflow instead of
    reimplementing it -- see the note at its case loop. ci_claim_findings reads the files
    and delegates here, so there is exactly ONE implementation of the rule.
    """
    out: list[str] = []
    wf = ci.get("workflow")
    job = ci.get("job")
    if not wf or not job:
        return out
    if job not in workflow_jobs(workflow_text):
        out.append("ci.job %r is not a job in %s" % (job, wf))
        return out
    found = job_steps(workflow_text, job) or []
    step = ci.get("step")
    if step and step not in found:
        out.append("ci.step %r is not a step in %s/%s" % (step, wf, job))
    for one in (ci.get("steps") or []):
        if one not in found:
            out.append("ci.steps %r is not a step in %s/%s" % (one, wf, job))
    return out


def ci_claim_findings(manifest: dict, root: Path | None = None) -> list[str]:
    """Gates whose `ci` block names a workflow, job or step that does not exist.

    The roster makes a finer claim than a `runners` label: a gate can say WHICH workflow
    and WHICH job runs it, and optionally WHICH step inside that job. Nothing validated
    the job axis before this -- `ftl-attrs` claimed job `i18n` while its step actually
    sits in `static-gates`, and every check passed, because the label-side validator only
    looks at `runners`.
    """
    out: list[str] = []
    workflows = (root or ROOT) / ".github" / "workflows"
    for gate in manifest.get("gates", []):
        ci = gate.get("ci") or {}
        wf, job = ci.get("workflow"), ci.get("job")
        if not wf or not job:
            continue
        path = workflows / wf
        if not path.is_file():
            out.append("%s: ci.workflow %r does not exist" % (gate.get("id"), wf))
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        for finding in ci_findings_in(ci, text):
            out.append("%s: %s" % (gate.get("id"), finding))
    return out


def schema_findings(manifest: dict) -> list[str]:
    """Keys the manifest uses that no validator knows about.

    The failure this catches, measured in round 154: renaming a gate key -- `runners` to
    `runner` -- silently removes its runner claim. The label disappears from the declared
    set, the step it backed becomes claimed by nothing, and every checker exits 0, because
    an unknown key is simply not in any `get()` a validator performs.

    A misspelled key and a deliberately new field are indistinguishable to a reader, so
    both stop here: adding a field means adding it to the vocabulary above, which is the
    moment to decide what validates it.
    """
    out: list[str] = []
    for gate in manifest.get("gates", []):
        gid = gate.get("id")
        for key in sorted(set(gate) - GATE_FIELDS):
            out.append("%s: unknown gate field %r" % (gid, key))
        for key in sorted(set(gate.get("runners") or {}) - RUNNER_FIELDS):
            out.append("%s: unknown runners.* key %r" % (gid, key))
        for key in sorted(set(gate.get("ci") or {}) - CI_FIELDS):
            out.append(f"{gid}: unknown ci.* key {key!r}")
        for hook in gate.get("hooks") or []:
            if not isinstance(hook, dict):
                out.append(f"{gid}: hooks entry is not an object: {hook!r}")
                continue
            for key in sorted(set(hook) - HOOK_FIELDS):
                out.append(f"{gid}: unknown hooks.* key {key!r}")
    return out


def _budget_note_finding(gate: dict, by_id: dict) -> str | None:
    """Why this gate's budget_note is not a valid replaces/net-new claim, or None.

    The form is deliberately rigid -- a prefix a machine can grade, then prose a
    human can argue with. A free-text note would let "added for safety" satisfy a
    rule whose whole point is naming the trade."""
    gid = gate.get("id")
    note = gate.get("budget_note")
    if not isinstance(note, str) or not note.strip():
        return ("%s: new required gate has no budget_note -- name what it "
                "replaces ('replaces <gate-id>: <why>') or why it is net-new "
                "('net-new: <why nothing existing covers this>')" % gid)
    note = note.strip()
    m = re.match(r"replaces\s+([A-Za-z0-9_-]+)\s*:\s*(.+)$", note, re.DOTALL)
    if m:
        target_id, why = m.group(1), m.group(2).strip()
        if target_id == gid:
            return "%s: budget_note replaces itself" % gid
        target = by_id.get(target_id)
        if target is None:
            return ("%s: budget_note replaces %r, which is not in gates.json -- "
                    "keep the replaced gate's row (retired) so the trade stays "
                    "readable, or claim net-new" % (gid, target_id))
        if target.get("status") in REQUIRED_STATUSES:
            return ("%s: budget_note replaces %r, which is still %s -- a "
                    "replacement retires or demotes what it replaces"
                    % (gid, target_id, target.get("status")))
        if len(why) < 20:
            return ("%s: budget_note 'replaces %s:' reason is too thin to review "
                    "(%d chars, want a sentence)" % (gid, target_id, len(why)))
        return None
    m = re.match(r"net-new\s*:\s*(.+)$", note, re.DOTALL)
    if m:
        if len(m.group(1).strip()) < 20:
            return ("%s: budget_note 'net-new:' reason is too thin to review "
                    "(%d chars, want a sentence)"
                    % (gid, len(m.group(1).strip())))
        return None
    return ("%s: budget_note must start 'replaces <gate-id>:' or 'net-new:', "
            "got %r" % (gid, note[:60]))


def budget_findings(manifest: dict, baseline: dict) -> list[str]:
    """The gate-budget ratchet: count ceiling plus a named trade per new gate.

    Two arms, and each is load-bearing alone. The count ceiling without the note
    rule lets a lane retire a gate it dislikes to fund one it wants, silently.
    The note rule without the ceiling lets every gate arrive with a plausible
    paragraph while the roster grows without bound -- which is how it reached
    the baseline count in the first place."""
    out: list[str] = []
    gates = manifest.get("gates", [])
    by_id = {g.get("id"): g for g in gates}
    required = [g for g in gates if g.get("status") in REQUIRED_STATUSES]
    ceiling = baseline.get("required_gate_count")
    grandfathered = baseline.get("grandfathered_required_ids") or []
    if isinstance(ceiling, int) and len(required) > ceiling:
        out.append("required gate count %d exceeds budget baseline %d -- retire "
                   "or demote a gate this one replaces, or bump "
                   "required_gate_count in scripts/gate-budget-baseline.json in "
                   "the same commit as the new gate's budget_note"
                   % (len(required), ceiling))
    # A grandfathered id that left the manifest entirely is residue: a future
    # gate reusing the id would inherit the exemption without owing a note.
    for gid in grandfathered:
        if gid not in by_id:
            out.append("grandfathered gate %r is no longer in gates.json -- "
                       "remove it from scripts/gate-budget-baseline.json in the "
                       "same commit, or its exemption is inherited by the next "
                       "gate that reuses the id" % gid)
    exempt = set(grandfathered)
    for gate in gates:
        # A note that IS present is graded wherever it sits (an advisory gate's
        # note is the claim its later promotion will rely on); a note is OWED
        # only by a required gate outside the grandfathered roster.
        if "budget_note" in gate:
            finding = _budget_note_finding(gate, by_id)
            if finding:
                out.append(finding)
        elif gate.get("status") in REQUIRED_STATUSES and gate.get("id") not in exempt:
            finding = _budget_note_finding(gate, by_id)
            if finding:
                out.append(finding)
    return out


def declared_labels(manifest: dict) -> list[str]:
    out: list[str] = []
    for gate in manifest.get("gates", []):
        for labels in (gate.get("runners") or {}).values():
            out.extend(labels)
    return out


def unclaimed(steps: list[str], labels: list[str],
              classified: dict[str, str] | None = None) -> list[str]:
    """Steps no label names EXACTLY. Prefix matching is deliberately NOT used.

    `classified` excuses steps the manifest explicitly records as deliberately
    without a row (installs, test-runner invocations) -- the excuse is per-label
    and lives beside the gate rows it qualifies, so a NEW unrowed step surfaces
    instead of silently inheriting the older excuses."""
    known = set(labels)
    excused = classified or {}
    return [s for s in steps if s not in known and s not in excused]


def duplicate_steps(steps: list[str],
                    classified: dict[str, str] | None = None) -> list[str]:
    """Labels declared more than once in check.sh.

    Uniqueness is NOT implied by the coverage rule above and was missing until
    2026-10-23: `unclaimed()` builds a SET of labels, so two steps sharing a name are
    silently collapsed to one and BOTH read as claimed. A duplicated step then runs its
    command twice on every matrix pass -- wasting the time the duplicate shares, and, when
    the second copy was added by mistake, making the file claim a coverage it does not
    have (one command, described as two).

    Measured the day it was found: `scoped coverage self-test` appeared at two line
    numbers with two different explanatory comments, and every gate was green. A
    label recorded in gates.json's classified_check_sh_steps key -- deliberate
    branch alternates, two mutually exclusive branches sharing one label -- is
    exempt, so ONE manifest classification carries one reason for both axes.
    """
    seen: dict[str, int] = {}
    excused = classified or {}
    for one in steps:
        seen[one] = seen.get(one, 0) + 1
    return sorted(name for name, count in seen.items()
                  if count > 1 and name not in excused)


def stale_classifications(steps: list[str], classified: dict[str, str]) -> list[str]:
    """Classified labels that no longer name any check.sh step.

    The classification is an EXCUSE, and an excuse for a step that is gone is not
    documentation, it is residue: the next genuinely unrowed step added under the
    same name would inherit a reason written for a different decision. Fail the
    gate instead, so a renamed or deleted step forces the classification to be
    re-read at the moment it stops being true."""
    known = set(steps)
    return sorted(k for k in classified if k not in known)


# A miniature workflow used by the ci-block cases above. Two jobs, and the step that
# `ftl-attrs` really lives in, so the cases exercise the defect as it actually occurred:
# a gate that named `i18n` while its step sat in `static-gates`.
STEP_TEXT = (
    "jobs:\n"
    "  i18n:\n"
    "    steps:\n"
    "      - name: i18n bundle parity\n"
    "      - name: Something else\n"
    "  static-gates:\n"
    "    steps:\n"
    "      - name: i18n bundle parity\n"
    "      - name: FTL attribute requests\n"
)


def selftest_findings(manifest: dict, root: Path | None = None) -> list[str]:
    """Gates whose `self_test` command does not name a script that exists and takes the flag.

    Three gates record the exact command that proves them. Nothing read it: verify-selftests-
    wired.py infers wiring from SOURCE TEXT and never opens gates.json, so a drifted command
    here would be a claim no tool could falsify. This checks the two properties that make the
    claim meaningful -- the named script exists under scripts/, and it is invoked with
    `--self-test` -- without running it, since running is the runner job and a gate that
    shells out to other gates is a gate whose failure is hard to attribute.
    """
    out: list[str] = []
    for gate in manifest.get("gates", []):
        command = gate.get("self_test")
        if not command:
            continue
        gid = gate.get("id")
        if "--self-test" not in command:
            out.append("%s: self_test does not pass --self-test: %r" % (gid, command))
            continue
        m = re.search(r"(?:^|\s)(scripts/[A-Za-z0-9_./-]+)", command)
        if not m:
            out.append("%s: self_test names no script under scripts/: %r" % (gid, command))
            continue
        target = (root or ROOT) / m.group(1)
        if not target.is_file():
            out.append("%s: self_test runs %s, which does not exist" % (gid, m.group(1)))
        elif "--self-test" not in target.read_text(encoding="utf-8", errors="replace"):
            out.append("%s: self_test passes --self-test to %s, which does not declare it"
                       % (gid, m.group(1)))
    return out


def _self_test() -> int:
    """Both directions on the shape that hid a real gate.

    Case 2 is the defect: `migration idempotency` is a step whose only 'claim' was the
    PREFIX `migration`, which `check-gate-runners.py` accepts. This gate must reject it,
    because that is the omission it exists to find.
    """
    steps = ["migration smoke test", "migration idempotency", "merged lines"]
    cases: list[tuple[str, list[str], int]] = [
        # `steps` has three entries, so every expectation counts the ones left over.
        ("a step named exactly by a label is claimed",
         ["migration smoke test", "migration idempotency", "merged lines"], 0),
        ("a step covered only by a PREFIX is NOT claimed",
         ["migration", "merged lines"], 2),
        ("naming one of two sibling steps leaves the other",
         ["migration smoke test", "merged lines"], 1),
        ("naming both siblings claims both",
         ["migration smoke test", "migration idempotency", "merged lines"], 0),
        ("an empty roster claims nothing", [], 3),
    ]
    # The ci-block axis, on the defect that motivated it: a gate claiming the wrong job.
    ci_cases: list[tuple[str, dict, str, int]] = [
        ("a correct job and step resolve",
         {"workflow": "dev-ci.yml", "job": "static-gates", "step": "i18n bundle parity"},
         STEP_TEXT, 0),
        ("a job that does not exist is a finding",
         {"workflow": "dev-ci.yml", "job": "no-such-job", "step": "i18n bundle parity"},
         STEP_TEXT, 1),
        ("a step belonging to a DIFFERENT job is a finding",
         {"workflow": "dev-ci.yml", "job": "i18n", "step": "FTL attribute requests"},
         STEP_TEXT, 1),
        # A job absent from the workflow. The job-exists arm was unpinned until round 155:
        # disabling it survived the whole suite. ci_findings_in has three arms and each
        # now has a case, which is the property that made the other two mutations kill.
        # NO `step` KEY, deliberately: with a step present the step-arm reports one
        # finding of its own, so the COUNT is the same whether or not the job arm fires --
        # which is why the first version of this case left the job arm unpinned. Omitting
        # the step makes the job arm the only thing that can produce a finding.
        ("a job absent from the workflow is a finding",
         {"workflow": "dev-ci.yml", "job": "no-such-job"},
         STEP_TEXT, 1),
        # The PLURAL `ci.steps` LIST, which 18 gates use. This arm had no case until round
        # 155, and a mutation that emptied its loop survived the whole suite. The live run
        # DID catch a broken entry, so the function was never wrong -- the fixture pool was
        # just missing the one case that pins this arm.
        ("a good entry in the ci.steps LIST resolves",
         {"workflow": "dev-ci.yml", "job": "static-gates",
          "steps": ["FTL attribute requests"]},
         STEP_TEXT, 0),
        ("a bad entry in the ci.steps LIST is a finding",
         {"workflow": "dev-ci.yml", "job": "static-gates", "steps": ["No Such Step"]},
         STEP_TEXT, 1),
        # The missing-WORKFLOW arm is not covered here: it reads the filesystem, and every
        # case in this list goes through the pure helpers so a fixture cannot accidentally
        # assert against the real workflow files. That arm is exercised by the live run.
    ]
    # self_test claims, through the real function: it reads scripts/ from disk, so these
    # cases name scripts that genuinely exist rather than fabricated fixtures.
    # Schema cases, on the defect round 154 measured: a renamed key removes a claim and
    # every check still exits 0.
    schema_cases: list[tuple[str, dict, int]] = [
        ("a well-formed gate is clean",
         {"id": "g", "label": "G", "status": "required", "runners": {"check.sh": ["x"]}}, 0),
        ("a renamed runners key is a finding",
         {"id": "g", "label": "G", "status": "required", "runner": {"check.sh": ["x"]}}, 1),
        ("an unknown ci key is a finding",
         {"id": "g", "label": "G", "status": "required", "ci": {"workflow": "w", "jobs": "j"}}, 1),
        ("an unknown runners.* key is a finding",
         {"id": "g", "label": "G", "status": "required", "runners": {"check.shh": ["x"]}}, 1),
        ("ci.steps is a known key, not a typo of ci.step",
         {"id": "g", "label": "G", "status": "required", "ci": {"workflow": "w", "job": "j", "steps": []}}, 0),
        ("hooks is a known key with a graded sub-vocabulary",
         {"id": "g", "label": "G", "status": "required",
          "hooks": [{"surface": "pre-push", "tier": 0, "area": "static",
                     "order": 1, "label": "x"}]}, 0),
        ("an unknown hooks.* key is a finding",
         {"id": "g", "label": "G", "status": "required",
          "hooks": [{"surface": "pre-push", "ordre": 1}]}, 1),
        ("budget_note is a known key, read by the budget axis",
         {"id": "g", "label": "G", "status": "required",
          "budget_note": "net-new: a reason long enough to review"}, 0),
    ]
    # The gate-budget axis. Each mutation isolates ONE arm: the no-note case
    # stays within the count ceiling, and the over-ceiling case carries a valid
    # note, so neither arm can hide behind the other (the round-155 lesson).
    def _bg(gid, status="required", note=None):
        gate = {"id": gid, "label": gid, "status": status}
        if note is not None:
            gate["budget_note"] = note
        return gate

    _net_new = "net-new: no existing gate grades this surface at all"
    budget_cases: list[tuple[str, dict, dict, int]] = [
        ("a grandfathered required gate at the ceiling is clean",
         {"gates": [_bg("g1")]},
         {"required_gate_count": 1, "grandfathered_required_ids": ["g1"]}, 0),
        ("MUTATION: a new required gate without a budget_note fails",
         {"gates": [_bg("g1"), _bg("new")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 1),
        ("a new required gate with a net-new note within budget is clean",
         {"gates": [_bg("g1"), _bg("new", note=_net_new)]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 0),
        ("MUTATION: count above the baseline fails even with a valid note",
         {"gates": [_bg("g1"), _bg("new", note=_net_new)]},
         {"required_gate_count": 1, "grandfathered_required_ids": ["g1"]}, 1),
        ("replacing a retired gate keeps the count flat and is clean",
         {"gates": [_bg("g1"), _bg("old", status="retired"),
                    _bg("new", note="replaces old: same surface, graded "
                                    "mechanically instead of by grep")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1", "old"]}, 0),
        ("replacing a gate that is still required is a finding",
         {"gates": [_bg("g1"),
                    _bg("new", note="replaces g1: same surface, graded "
                                    "mechanically instead of by grep")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 1),
        ("replacing a gate absent from the manifest is a finding",
         {"gates": [_bg("g1"),
                    _bg("new", note="replaces ghost: same surface, graded "
                                    "mechanically instead of by grep")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 1),
        ("a gate replacing itself is a finding",
         {"gates": [_bg("g1"),
                    _bg("new", note="replaces new: same surface, graded "
                                    "mechanically instead of by grep")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 1),
        ("a net-new note with a trivial reason is a finding",
         {"gates": [_bg("g1"), _bg("new", note="net-new: needed")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 1),
        ("a budget_note with no replaces/net-new prefix is a finding",
         {"gates": [_bg("g1"),
                    _bg("new", note="added for safety, see the plan file")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 1),
        ("a new ADVISORY gate owes no note until it is promoted",
         {"gates": [_bg("g1"), _bg("new", status="advisory")]},
         {"required_gate_count": 1, "grandfathered_required_ids": ["g1"]}, 0),
        ("required-on-push spends budget like required",
         {"gates": [_bg("g1"), _bg("new", status="required-on-push")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1"]}, 1),
        ("a grandfathered id that left the manifest is a finding",
         {"gates": [_bg("g1")]},
         {"required_gate_count": 2, "grandfathered_required_ids": ["g1", "gone"]}, 1),
        ("retiring below the baseline does not fail",
         {"gates": [_bg("g1", status="retired")]},
         {"required_gate_count": 1, "grandfathered_required_ids": ["g1"]}, 0),
        ("an empty budget_note on a grandfathered gate is still graded",
         {"gates": [_bg("g1", note="  ")]},
         {"required_gate_count": 1, "grandfathered_required_ids": ["g1"]}, 1),
    ]
    st_cases: list[tuple[str, str, int]] = [
        ("an accurate self_test command passes",
         "python3 scripts/verify/verify-gate-completeness.py --self-test", 0),
        ("a command omitting the flag is a finding",
         "python3 scripts/verify/verify-core-size.py", 1),
        ("a command naming no script is a finding",
         "python3 --self-test", 1),
        ("a command naming a missing script is a finding",
         "python3 scripts/no-such-checker.py --self-test", 1),
        # NOT a real script name. This case used to name scripts/verify/verify-docker-all.sh,
         # and went red the day that script GAINED a --self-test: the premise "this file
         # does not declare the flag" was a property of the tree, not of the rule, so the
         # case rotted the moment the tree improved. A checker's cases must not depend on
         # the current state of the thing they are checking. The name below can never
         # exist, so the premise is permanent.
         ("a script that does not declare the flag is a finding",
          "python3 scripts/this-script-must-never-exist.py --self-test", 1),
    ]
    # The UNIQUENESS rule, which the coverage rule cannot express: unclaimed() builds a
    # set, so two steps sharing a label both read as claimed.

    bad = 0
    dup_cases = [
        ("no duplicates is clean", ["a", "b", "c"], 0),
        ("one label twice is a finding", ["a", "b", "a"], 1),
        ("two labels twice is two findings", ["a", "a", "b", "b"], 2),
        ("three of one label is ONE finding", ["a", "a", "a"], 1),
        ("an empty roster has no duplicates", [], 0),
    ]
    for name, labels, want in dup_cases:
        got = len(duplicate_steps(labels))
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    # The INDENTED-step widening, on the measured blind spot: the column-0 anchor
    # made every conditional-block step invisible to this checker (38 steps,
    # measured 2026-11-08), including real gates.
    re_cases = [
        ("a column-0 step is seen", 'step "x" c c' + chr(10), ["x"]),
        ("an indented step is seen",
         'if true; then' + chr(10) + '    step "nested" c c' + chr(10) + 'fi' + chr(10),
         ["nested"]),
    ]
    for name, text, want in re_cases:
        got = check_steps(text)
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%r got=%r" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    # The classification axis: a deliberately unrowed step, and a deliberate pair
    # of branch alternates, are excused ONLY through the manifest key -- and a
    # classification naming a vanished step is itself a finding.
    cls_cases = [
        ("a classified step is excused from the claim check",
         ["a", "b"], ["a"], {"b": "install"}, 0),
        ("an unclassified step is still unclaimed",
         ["a", "b"], ["a"], {}, 1),
        ("an excused alternate pair reads clean",
         ["a", "a"], ["a"], {"a": "branch alternates"}, 0),
        ("an unexcused duplicate is still a finding",
         ["a", "a"], ["a"], {}, 1),
    ]
    for name, st, lb, cl, want in cls_cases:
        got = len(unclaimed(st, lb, cl)) + len(duplicate_steps(st, cl))
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    stale_cases = [
        ("a live classification is not stale", ["a"], {"a": "why"}, 0),
        ("a classification for a vanished step is stale", [], {"ghost": "why"}, 1),
    ]
    for name, st, cl, want in stale_cases:
        got = len(stale_classifications(st, cl))
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    for name, labels, want in cases:
        got = len(unclaimed(steps, labels))
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    # DRIVE THE REAL FUNCTION, never a reimplementation of its rule. Round 155 measured
    # the cost of the other choice: this loop used to repeat the ci.steps logic inline,
    # so emptying that loop inside ci_findings_in left every case green while the live
    # check was dead -- a case asserting against test-shaped code, which is the same
    # failure as asserting against production and harder to notice. ci_findings_in takes
    # the workflow TEXT so a fixture is a real input, not a stub.
    for name, ci, text, want in ci_cases:
        got = 1 if ci_findings_in(ci, text) else 0
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    for name, gate, want in schema_cases:
        got = len(schema_findings({"gates": [gate]}))
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    for name, command, want in st_cases:
        got = len(selftest_findings({"gates": [{"id": "under-test", "self_test": command}]}))
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    for name, manifest, baseline, want in budget_cases:
        got = len(budget_findings(manifest, baseline))
        if got != want:
            bad += 1
            print("  %-52s FAIL want=%d got=%d" % (name, want, got))
        else:
            print("  %-52s ok" % name)
    print("SELF-TEST %s (%d cases, no files touched)"
          % ("FAILED" if bad else "OK",
             len(cases) + len(ci_cases) + len(st_cases) + len(schema_cases)
             + len(dup_cases) + len(re_cases) + len(cls_cases) + len(stale_cases)
             + len(budget_cases)))
    if bad:
        return 1
    return shell_ladder()



_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard for the ladder (the r228 lesson, re-measured from the
    other side: rung 9 drives --self-test through argv, which chains this
    ladder again via _self_test's tail. The guard turns that one nested call
    into a printed skip instead of a recursion -- measured 2026-11-09 as a
    RecursionError before the guard existed).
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
    """r229: the root contract, graded on fixture trees through main(argv, root).

    Each rung's fixture is a throwaway directory with a miniature check.sh
    and gates.json (plus a workflow file where a rung grades ci blocks), so
    every report arm fires on exactly one fabricated defect. Rung 8 is the
    refusal floor: a tree without the evidence files is refused rc 2, never
    graded hollow.
    """
    import contextlib
    import io
    import json as _json
    import tempfile

    def run(root_dir, *argv):
        buf = io.StringIO()
        try:
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
                rc = main(argv=list(argv), root=str(root_dir))
        except SystemExit as se:
            return se.code, buf.getvalue()
        return rc, buf.getvalue()

    def build(tmp, *, steps=(), labels=(), classified=None, extra_gate=None,
              workflows=None, write_evidence=True, budget="default"):
        base = Path(tempfile.mkdtemp(dir=tmp, prefix="mini%d_" % next(rung_n)))
        manifest = {"gates": [{"id": "g1", "label": "G1", "status": "required",
                               "runners": {"check.sh": list(labels)}}]}
        if extra_gate is not None:
            manifest["gates"].append(extra_gate)
        if classified is not None:
            manifest["classified_check_sh_steps"] = classified
        if write_evidence:
            sc = base / "scripts"
            sc.mkdir(parents=True)
            (sc / "check.sh").write_text(
                "".join('step "%s" run_cmd\n' % st for st in steps),
                encoding="utf-8", newline="\n")
            (sc / "gates.json").write_text(_json.dumps(manifest, indent=1),
                                           encoding="utf-8", newline="\n")
            # The default baseline grandfathers the fixture's own required
            # roster, so the pre-budget rungs grade only their own axis; the
            # budget rungs pass an explicit baseline (or None for absent).
            if budget == "default":
                req = [g["id"] for g in manifest["gates"]
                       if g.get("status") in REQUIRED_STATUSES]
                budget = {"required_gate_count": len(req),
                          "grandfathered_required_ids": req}
            if budget is not None:
                (sc / "gate-budget-baseline.json").write_text(
                    _json.dumps(budget, indent=1),
                    encoding="utf-8", newline="\n")
        for name, text in (workflows or {}).items():
            wf = base / ".github" / "workflows"
            wf.mkdir(parents=True, exist_ok=True)
            (wf / name).write_text(text, encoding="utf-8", newline="\n")
        return base

    rung_n = iter(range(1000))
    shell = 0
    with tempfile.TemporaryDirectory() as tmp:
        # rung 1 IS the killing rung: a step no roster row claims
        root = build(tmp, steps=("ghost step", "alpha"), labels=("alpha",))
        rc, said = run(root)
        if rc != 1 or "no gates.json row names it" not in said \
                or "ghost step" not in said:
            print("  x rung 1: an unclaimed step must fail rc 1 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 2: a fully-claimed miniature greens with its counts named
        root = build(tmp, steps=("alpha", "beta"), labels=("alpha", "beta"))
        rc, said = run(root)
        if rc != 0 or "checked 2 check.sh step(s) against 2 declared" not in said \
                or "OK: every check.sh step is named" not in said:
            print("  x rung 2: a fully claimed fixture must green "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 3: the duplicate arm -- one step declared twice in check.sh
        root = build(tmp, steps=("alpha", "alpha"), labels=("alpha",))
        rc, said = run(root)
        if rc != 1 or "declared more than once in check.sh" not in said:
            print("  x rung 3: a duplicated step must fail "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 4: the same duplicate excused by a classification
        root = build(tmp, steps=("alpha", "alpha"), labels=("alpha",),
                     classified={"alpha": "branch alternates"})
        rc, said = run(root)
        if rc != 0 or "checked 1 classified step(s)" not in said:
            print("  x rung 4: a classified duplicate must green "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 5: a classification naming no step any more is stale
        root = build(tmp, steps=("alpha",), labels=("alpha",),
                     classified={"ghost": "gone"})
        rc, said = run(root)
        if rc != 1 or "stale classification: 'ghost'" not in said:
            print("  x rung 5: a stale classification must fail "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 6: an unknown gate field removes a claim silently -- it fails
        root = build(tmp, steps=("alpha",), labels=("alpha",),
                     extra_gate={"id": "bad", "label": "B", "status": "required",
                                 "runner": {"check.sh": ["alpha"]}})
        rc, said = run(root)
        if rc != 1 or "unknown field" not in said:
            print("  x rung 6: an unknown field must fail "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 7: a ci block naming a step the workflow does not have
        root = build(tmp, steps=("alpha",), labels=("alpha",),
                     extra_gate={"id": "ci1", "label": "C", "status": "required",
                                 "runners": {"check.sh": ["alpha"]},
                                 "ci": {"workflow": "ci.yml", "job": "real-job",
                                        "step": "Nope"}},
                     workflows={"ci.yml": "jobs:\n  real-job:\n    steps:\n"
                                          "      - name: Real Step\n"})
        rc, said = run(root)
        if rc != 1 or "bad ci claim" not in said:
            print("  x rung 7: a bad ci claim must fail "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 7b: a QUOTED step name is the same step. YAML requires the quotes
        # where the name holds a `#` (ADR numbers do), so a checker that returned
        # them would call a true claim false -- and did, for the panic inventory.
        root = build(tmp, steps=("alpha",), labels=("alpha",),
                     extra_gate={"id": "ci2", "label": "C2", "status": "required",
                                 "runners": {"check.sh": ["alpha"]},
                                 "ci": {"workflow": "ci.yml", "job": "real-job",
                                        "step": "Quoted Step (ADR #9)"}},
                     workflows={"ci.yml": "jobs:\n  real-job:\n    steps:\n"
                                          "      - name: \"Quoted Step (ADR #9)\"\n"})
        rc, said = run(root)
        if rc != 0 or "OK: every check.sh step is named" not in said:
            print("  x rung 7b: a quoted step name must match its unquoted claim "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1

        # rung 8: the refusal floor -- no evidence files, refused rc 2
        root = build(tmp, write_evidence=False)
        rc, said = run(root)
        if rc != 2 or "does not exist" not in said:
            print("  x rung 8: a tree without evidence must refuse rc 2 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 9: --self-test dispatch flows through the argv parameter
        root = build(tmp)
        rc, said = run(root, "--self-test")
        if rc != 0 or "SELF-TEST OK" not in said \
                or "ladder re-entry" not in said:
            print("  x rung 9: --self-test through argv must pass rc 0 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 10: the budget note arm through argv/root -- a new required gate
        # with no budget_note fails even though the count is within baseline
        root = build(tmp, steps=("alpha",), labels=("alpha",),
                     extra_gate={"id": "new", "label": "N", "status": "required",
                                 "runners": {"check.sh": ["alpha"]}},
                     budget={"required_gate_count": 2,
                             "grandfathered_required_ids": ["g1"]})
        rc, said = run(root)
        if rc != 1 or "new required gate has no budget_note" not in said:
            print("  x rung 10: a new required gate without a budget_note must "
                  "fail rc 1 (rc=%r said=%r)" % (rc, said[-240:]),
                  file=sys.stderr)
            return 1
        shell += 1
        # rung 11: the count arm -- a valid note does not buy count headroom
        root = build(tmp, steps=("alpha",), labels=("alpha",),
                     extra_gate={"id": "new", "label": "N", "status": "required",
                                 "runners": {"check.sh": ["alpha"]},
                                 "budget_note": "net-new: no existing gate "
                                                "grades this surface at all"},
                     budget={"required_gate_count": 1,
                             "grandfathered_required_ids": ["g1"]})
        rc, said = run(root)
        if rc != 1 or "exceeds budget baseline" not in said:
            print("  x rung 11: a count above the baseline must fail rc 1 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 12: note plus same-commit baseline bump greens
        root = build(tmp, steps=("alpha",), labels=("alpha",),
                     extra_gate={"id": "new", "label": "N", "status": "required",
                                 "runners": {"check.sh": ["alpha"]},
                                 "budget_note": "net-new: no existing gate "
                                                "grades this surface at all"},
                     budget={"required_gate_count": 2,
                             "grandfathered_required_ids": ["g1"]})
        rc, said = run(root)
        if rc != 0 or "gate budget" not in said:
            print("  x rung 12: a noted net-new gate within a bumped baseline "
                  "must green (rc=%r said=%r)" % (rc, said[-240:]),
                  file=sys.stderr)
            return 1
        shell += 1
        # rung 13: no baseline file is refused, never graded hollow
        root = build(tmp, steps=("alpha",), labels=("alpha",), budget=None)
        rc, said = run(root)
        if rc != 2 or "gate-budget-baseline.json" not in said:
            print("  x rung 13: a missing budget baseline must refuse rc 2 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1

        # rungs 14+: shape refusals. A malformed manifest must be refused
        # rc 2 BEFORE counting, never coerced into a claim: an empty
        # check.sh read as "every step claimed" (vacuously), a runners
        # dict read its KEYS as labels, a runners string read its
        # CHARACTERS, a partial ci block (workflow without job) was
        # skipped unvalidated, an empty self_test was dropped, a status
        # typo dodged the budget, duplicate ids shared one exemption,
        # and malformed JSON crashed with a traceback instead of the
        # documented rc 2 refusal. Each rung overwrites one evidence
        # file of an otherwise-green fixture.
        def refused(root_dir, name):
            rc, said = run(root_dir)
            if rc != 2 or "refused" not in said:
                print("  x %s: malformed evidence must refuse rc 2 "
                      "(rc=%r said=%r)" % (name, rc, said[-240:]),
                      file=sys.stderr)
                return False
            return True

        def overwrite(root_dir, name, payload):
            (root_dir / "scripts" / name).write_text(
                payload if isinstance(payload, str)
                else _json.dumps(payload, indent=1),
                encoding="utf-8", newline="\n")

        green_gate = {"id": "g1", "label": "G1", "status": "required",
                      "runners": {"check.sh": ["alpha"]}}
        shape_cases = [
            ("rung 14: an empty check.sh is hollow evidence",
             lambda r: overwrite(r, "check.sh", "")),
            ("rung 15: runners value as a dict reads keys as labels",
             lambda r: overwrite(r, "gates.json", {"gates": [
                 dict(green_gate, runners={"check.sh": {"alpha": "x"}})]})),
            ("rung 16: runners value as a string reads characters",
             lambda r: overwrite(r, "gates.json", {"gates": [
                 dict(green_gate, runners={"check.sh": "alpha"})]})),
            ("rung 17: a ci block naming a workflow but no job",
             lambda r: overwrite(r, "gates.json", {"gates": [
                 dict(green_gate, ci={"workflow": "nope.yml"})]})),
            ("rung 18: ci.steps as a dict reads keys as step names",
             lambda r: overwrite(r, "gates.json", {"gates": [
                 dict(green_gate, ci={"workflow": "ci.yml", "job": "j",
                                      "steps": {"Real": 1}})]})),
            ("rung 19: an empty self_test claim is dropped",
             lambda r: overwrite(r, "gates.json", {"gates": [
                 dict(green_gate, self_test="")]})),
            ("rung 20: a status typo dodges the gate budget",
             lambda r: overwrite(r, "gates.json", {"gates": [
                 green_gate,
                 {"id": "new", "label": "N", "status": "Required",
                  "runners": {"check.sh": ["alpha"]}}]})),
            ("rung 21: duplicate gate ids share one exemption",
             lambda r: (overwrite(r, "gates.json", {"gates": [
                            green_gate, dict(green_gate, label="G2")]}),
                        overwrite(r, "gate-budget-baseline.json",
                                  {"required_gate_count": 2,
                                   "grandfathered_required_ids": ["g1"]}))),
            ("rung 22: no gates key, steps excused by classification",
             lambda r: (overwrite(r, "gates.json",
                                  {"classified_check_sh_steps":
                                   {"alpha": "excused"}}),
                        overwrite(r, "gate-budget-baseline.json",
                                  {"required_gate_count": 0,
                                   "grandfathered_required_ids": []}))),
            ("rung 23: malformed gates.json is a refusal, not a crash",
             lambda r: overwrite(r, "gates.json", "{nope")),
            ("rung 24: a bool required_gate_count is not an integer",
             lambda r: overwrite(r, "gate-budget-baseline.json",
                                  {"required_gate_count": True,
                                   "grandfathered_required_ids": ["g1"]})),
            ("rung 25: classified as a falsy wrong type is not absent",
             lambda r: overwrite(r, "gates.json",
                                 {"gates": [green_gate],
                                  "classified_check_sh_steps": []})),
        ]
        for name, mutate in shape_cases:
            root = build(tmp, steps=("alpha",), labels=("alpha",),
                         workflows={"ci.yml": "jobs:\n  j:\n    steps:\n"
                                              "      - name: Real\n"})
            mutate(root)
            if not refused(root, name):
                return 1
            shell += 1

    print("GATE-COMPLETENESS SHELL LADDER OK (%d cases through argv and root, no repository file touched)" % shell)
    return 0

# The status vocabulary, frozen like GATE_FIELDS: an unrecognised status is
# not in REQUIRED_STATUSES, so a typo ("Required") spends no budget and
# owes no budget_note while every axis still exits 0. verify-ci-docs-drift
# grades the same enum from the docs side; refusing here keeps the budget
# axis from being dodged by spelling.
GATE_STATUSES = frozenset(
    {"required", "advisory", "required-on-push", "retired"})


def _non_empty_str(value) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _shape_refusal(manifest, baseline, steps) -> str | None:
    """Why the evidence is malformed and must be refused, or None.

    Shape is validated BEFORE any counting, because the walkers coerce
    wrong types into claims instead of rejecting them (measured
    2026-12-28, each returning OK rc 0 on a green fixture): an empty
    check.sh satisfies "every step is claimed" vacuously; a missing
    gates key reads as an empty roster the classifications then excuse;
    a runners value that is a dict contributes its KEYS as labels and a
    string contributes its CHARACTERS; a ci block naming a workflow
    without a job (or the reverse) is skipped unvalidated; ci.steps as
    a dict contributes its keys; an empty or false self_test is dropped;
    a status typo dodges the budget; duplicate gate ids share one
    grandfathered exemption; a falsy wrong-typed classified value reads
    as absent; and a bool required_gate_count passes isinstance(int).
    Malformed JSON crashed with a traceback instead of the documented
    rc 2 refusal. None of these is a finding about the roster -- the
    evidence itself cannot be graded, so main refuses it rc 2.
    """
    if not steps:
        return "check.sh declares no step lines; refusing hollow evidence"
    if not isinstance(baseline, dict):
        return "gate-budget-baseline.json must be a JSON object"
    count = baseline.get("required_gate_count")
    grandfathered = baseline.get("grandfathered_required_ids")
    if not isinstance(count, int) or isinstance(count, bool) or count < 0 \
            or not isinstance(grandfathered, list) \
            or not all(_non_empty_str(g) for g in grandfathered) \
            or len(set(grandfathered)) != len(grandfathered):
        return ("gate-budget-baseline.json must carry a non-negative integer "
                "required_gate_count and a grandfathered_required_ids list "
                "of unique gate ids")
    if not isinstance(manifest, dict):
        return "gates.json must be a JSON object"
    gates = manifest.get("gates")
    if not isinstance(gates, list) or not gates:
        return "gates.json must carry a non-empty gates list"
    seen_ids = set()
    for gate in gates:
        if not isinstance(gate, dict):
            return "every gates.json gate must be an object: %r" % (gate,)
        gid = gate.get("id")
        if not _non_empty_str(gid) or not _non_empty_str(gate.get("label")) \
                or gate.get("status") not in GATE_STATUSES:
            return ("%r: every gate needs a non-empty id and label and a "
                    "status in %s" % (gid, sorted(GATE_STATUSES)))
        if gid in seen_ids:
            return "%s: duplicate gate id in gates.json" % gid
        seen_ids.add(gid)
        runners = gate.get("runners")
        if runners is not None and (
                not isinstance(runners, dict)
                or not all(isinstance(labels, list)
                           and all(_non_empty_str(one) for one in labels)
                           for labels in runners.values())):
            return ("%s: runners must map each runner to a list of step "
                    "labels" % gid)
        ci = gate.get("ci")
        if ci is not None and (
                not isinstance(ci, dict)
                or not _non_empty_str(ci.get("workflow"))
                or not _non_empty_str(ci.get("job"))
                or ("step" in ci and not _non_empty_str(ci.get("step")))
                or ("steps" in ci and not (
                    isinstance(ci["steps"], list)
                    and all(_non_empty_str(one) for one in ci["steps"])))):
            return ("%s: ci must name a workflow and a job, with step a "
                    "label and steps a list of labels" % gid)
        if "self_test" in gate and not _non_empty_str(gate["self_test"]):
            return "%s: self_test must be a non-empty command" % gid
        if "hooks" in gate and not isinstance(gate["hooks"], list):
            return "%s: hooks must be a list of hook objects" % gid
    classified = manifest.get("classified_check_sh_steps", {})
    if not isinstance(classified, dict) or not all(
            _non_empty_str(k) and _non_empty_str(v)
            for k, v in classified.items()):
        return ("classified_check_sh_steps must map non-empty step labels "
                "to non-empty reasons")
    return None


def main(argv=None, root=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true",
                    help="run the extractor cases and exit; touches no files")
    # r229: the r166 contract. argv is explicit; a root kwarg names the tree
    # to grade from code and overrides the module ROOT default. The tool has
    # one evidence tree (check.sh + gates.json + the workflow files), so root
    # is threaded as a parameter into the two filesystem-reading walkers
    # instead of re-binding the module globals.
    args = ap.parse_args(argv)
    if args.self_test:
        return _self_test()

    if root is not None:
        root = Path(root).resolve()
    else:
        root = ROOT
    check_sh = root / "scripts" / "check.sh"
    gates_json = root / "scripts" / "gates.json"
    budget_json = root / BUDGET_BASELINE_REL
    for path in (check_sh, gates_json, budget_json):
        if not path.is_file():
            print("refused: %s does not exist" % path)
            return 2
    try:
        baseline = json.loads(budget_json.read_text(encoding="utf-8"))
        manifest = json.loads(gates_json.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        print("refused: evidence is not readable JSON: %s" % exc)
        return 2
    steps = check_steps(check_sh.read_text(encoding="utf-8", errors="replace"))
    refusal = _shape_refusal(manifest, baseline, steps)
    if refusal is not None:
        print("refused: %s" % refusal)
        return 2
    labels = declared_labels(manifest)
    classified = manifest.get("classified_check_sh_steps", {})
    stale = stale_classifications(steps, classified)
    missing = unclaimed(steps, labels, classified)
    dupes = duplicate_steps(steps, classified)
    ci_bad = ci_claim_findings(manifest, root)
    st_bad = selftest_findings(manifest, root)
    schema_bad = schema_findings(manifest)
    budget_bad = budget_findings(manifest, baseline)

    for name in stale:
        print("  stale classification: %r -- names no check.sh step any more" % name)
    for name in missing:
        print("  unclaimed step: %r -- no gates.json row names it" % name)
    for name in dupes:
        print("  duplicated step: %r -- declared more than once in check.sh" % name)
    for line in ci_bad:
        print("  bad ci claim: %s" % line)
    for line in st_bad:
        print("  bad self_test claim: %s" % line)
    for line in schema_bad:
        print("  unknown field: %s" % line)
    for line in budget_bad:
        print("  gate budget: %s" % line)
    print("checked %d check.sh step(s) against %d declared runner label(s)"
          % (len(steps), len(labels)))
    print("checked %d classified step(s): unrowed-by-decision or branch alternates"
          % len(classified))
    print("checked the ci block of %d gate(s) against the workflow files"
          % sum(1 for g in manifest.get("gates", []) if (g.get("ci") or {}).get("job")))
    print("checked the self_test command of %d gate(s)"
          % sum(1 for g in manifest.get("gates", []) if g.get("self_test")))
    print("checked the field vocabulary: %d gate field(s), %d runners.* key(s), %d ci.* key(s)"
          % (len(GATE_FIELDS), len(RUNNER_FIELDS), len(CI_FIELDS)))
    print("checked the gate budget: %d required gate(s) against baseline %d "
          "(%d grandfathered, %d carrying a budget_note)"
          % (sum(1 for g in manifest.get("gates", [])
                 if g.get("status") in REQUIRED_STATUSES),
             baseline["required_gate_count"],
             len(baseline["grandfathered_required_ids"]),
             sum(1 for g in manifest.get("gates", []) if g.get("budget_note"))))
    if dupes:
        print("FAIL: %d step label(s) declared more than once. A duplicate runs its command"
              " twice and makes the file claim a coverage it does not have." % len(dupes))
        return 1

    if stale:
        print("FAIL: %d classified step(s) name no step any more. A stale excuse "
              "inherits its reason onto whatever is next added under that name."
              % len(stale))
        return 1

    if ci_bad or st_bad or schema_bad:
        print("FAIL: %d bad ci claim(s), %d bad self_test claim(s), %d unknown field(s). A wrong"
              " job name tells an auditor a gate is enforced somewhere it is not; an"
              " unreadable self_test command is a claim no tool can falsify; and an UNKNOWN"
              " field is worse than both, because a renamed key removes a claim silently --"
              " every check still exits 0." % (len(ci_bad), len(st_bad), len(schema_bad)))
        return 1
    if missing:
        print("FAIL: %d step(s) no roster row claims. A step with no row is invisible "
              "to verify-ci-docs-drift.py, which iterates the gates PRESENT in the "
              "manifest -- so it can never be reported as required-but-unenforced."
              % len(missing))
        return 1
    if budget_bad:
        print("FAIL: %d gate-budget finding(s). A new required gate must name what "
              "it replaces or why it is net-new, and the required count may not "
              "exceed scripts/gate-budget-baseline.json -- growth is a reviewed "
              "act, not drift." % len(budget_bad))
        return 1
    print("OK: every check.sh step is named by a gates.json runner label, "
          "or classified without one")
    return 0


if __name__ == "__main__":
    sys.exit(main())
