#!/usr/bin/env sh
# Run the docs-auditor checkers' own self-tests.
#
# Nothing else runs them, and that cost twice in one session: check-nav-paths.py reported
# SELF-TEST WRONG (it read the live nav, so a screen rename broke it) and check-api-surface.py
# could not run at all after apps/desktop-client became apps/desktop-tauri. A checker that
# cannot run looks exactly like a checker that found nothing, which is the failure this step
# exists to catch. check-env-docs, check-ci-claims and check-nav-paths shipped first;
# check-dead-refs joined on 2026-09-24 with its source-relative resolution cases (the
# 2026-09-23 documentation audit, open item 3; +8 fragment cases the same day, 18
# total), check-adr-status the same day for open item 2 (status-word comparator; two
# of its cases are deliberately red), and check-site-links for open item 4
# (route-vs-filesystem resolution; its red cases are ghost routes, over-escaping above
# the locale root, empty targets, unmapped collections, out-of-config locales, and --
# since the fragment pass -- dead heading anchors, 27 cases). check-api-surface joined
# 2026-09-29 once its classification was split out of main() as a pure function, so its
# cases need no filesystem and survive the crate renames that silenced it once.
set -e
SCRIPT_DIR="$(cd -- "$(dirname -- "$0")" && pwd)"
cd "$(git rev-parse --show-toplevel)"

# Same interpreter resolution the full matrix uses (scripts/check.sh sources it for
# every step): these self-tests run the docs-auditor checkers, and they need
# >= 3.12 -- a bare `python3` is 3.9.6 on the current macOS host, the same trap that
# stopped the full matrix at step 02. Sourced here too so a standalone run does not
# inherit the matrix's environment; this script is invoked on its own as well.
. "$SCRIPT_DIR/../python-env.sh"

# EXPLICIT CALLS, not a `for t in ...; do python3 ".../$t.py" --self-test; done` loop.
# The loop was correct and unreadable to every tool that audits wiring: a checker looking
# for "<name>.py --self-test" sees only the literal "$t.py", so verify-selftests-wired.py
# reported six of these eight as UNCALLED once its scope was widened to this directory.
# That was a false finding, and the fix could have been either side -- teach the auditor
# to read shell loops, or stop using one. This side is better: the list of self-tests is
# now greppable by a human and by any tool, and adding a checker means adding a line that
# names it, instead of editing a semicolon-separated string where a typo silently drops a
# case. Verified 2026-10-23: the same eight run, and the auditor now sees all eight.
"$PYTHON" .agents/skills/docs-auditor/scripts/check-env-docs.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-ci-claims.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-nav-paths.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-dead-refs.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-adr-status.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-site-links.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-api-surface.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-cite-lines.py --self-test
"$PYTHON" .agents/skills/docs-auditor/scripts/check-orphans.py --self-test
# check-audit-stamps.py joined 2026-10-23: its whole decision is a three-branch date
# comparison, and flipping it moves every under-reporting doc into the INFORMATIONAL
# class -- the gate then exits 0 with the dangerous class empty. Its census floor counts
# rows and cannot see a misclassified pair; the cases can, and all four mutations of the
# comparison redden them.
"$PYTHON" .agents/skills/docs-auditor/scripts/check-audit-stamps.py --self-test
# check-gate-runners.py joined 2026-10-23. It is the only checker that asks whether a
# gate CAN BE RUN, and both of its rules fail silently in opposite ways: a dead YAML
# reader reports every ci block as unparseable (noise, and people stop reading), while a
# reachability rule that always said True reports a clean tree. main() now DELEGATES to
# the same reachability() the cases grade, so the cases cannot drift from the gate.
"$PYTHON" .agents/skills/docs-auditor/scripts/check-gate-runners.py --self-test
