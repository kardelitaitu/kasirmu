#!/usr/bin/env python3
r"""
scripts/verify/verify-commit-subjects.py — Enforce the conventional-commit subject in CI.

WHY
===

`.githooks/commit-msg` enforces the subject format locally and says so itself:

  LIMITATION, same as every other hook in this directory: core.hooksPath is set by
  scripts/dev/setup-dev.ps1 and is NOT versioned, so a fresh clone that skips setup
  gets no commit-msg gate. A CI-side check over origin/main..HEAD would close
  that; it is not done here because dev-ci.yml currently has no job that fits, and
  adding one is a separate decision.

It is that decision, taken here. `static-gates` is the job that fits: it exists to
hold checks that had no other home.

The gap is not hypothetical. The hook's own header lists four commits on the
0.0.35/0.0.36 range whose entire message is a pasted `git status --porcelain`
block (2eea3d07, faa5dae0, 5855c429, 84a71f3e). Those were authored on this
machine, which means the hook was either not installed or bypassed -- and nothing
downstream noticed, because nothing downstream looked.

THE RULE IS EXTRACTED, NOT COPIED
=================================

The type list and the regex live in the hook (`TYPES=...`, `PATTERN=...`) and are
read from it at run time. A duplicated list here would drift the moment someone
added a type to one file and not the other, and the drift would be silent in the
worst direction: CI rejecting subjects the local hook accepts, or -- worse -- CI
accepting subjects the hook rejects, which is a gate that reports success while
enforcing nothing.

The exemption list (Merge/Revert/fixup!/squash!/amend!, and an empty subject) is
extracted from the same `case` block for the same reason.

TRUE MERGE COMMITS
==================

A commit with two or more parents is exempt whatever its subject says, graded
by the parent list (`%P`) in the corpus, never by a subject prefix. The prefix
test alone rejected b73920fc, a real reconcile merge whose subject was written
as `merge: reconcile origin/0.0.44 (PR #183) into local 0.0.44 pin` instead of
git's default `Merge ...` -- a descriptive subject on a machine-shaped commit,
permanently red in every PR range containing it. Parent count cannot be
claimed by wording: the only way to earn the exemption is to actually merge,
and a single-parent commit carrying that same `merge: ...` subject still
fails. Exempted merges are counted and reported, like the bot subjects below.
The hook mirrors this from the state it can see before the commit exists:
MERGE_HEAD present means the concluding commit gets two parents. It cannot
also exempt amending a merge commit -- commit-msg receives only the message
file, so that is indistinguishable from a new commit on top of the merge,
and exempting it would wave through the new commit's subject as well.

BOT-GENERATED SUBJECTS
======================

Two subjects in the corpus are not authored by anyone here. The CodeFactor
GitHub app commits its auto-fixes to the PR branch as `codefactor-io
<support@codefactor.io>` with the fixed subject `[CodeFactor] Apply fixes`
(5dd78549 on PR 160, the sole non-conforming subject in a 390-commit range).

The second shape is the same app's review suggestion applied from the GitHub
web UI (9e624a2e, 283053ae and ee4bb48b on PR 161): GitHub writes the subject
`Apply suggestion from @codefactor-io[bot]`, commits it server-side as
`GitHub <noreply@github.com>` (web-flow), and credits the bot in a sole
`Co-authored-by: codefactor-io[bot]
<47775046+codefactor-io[bot]@users.noreply.github.com>` trailer. The author
of such a commit is whichever maintainer clicked Apply, so the author is
deliberately not part of this pin -- the machine identity is the web-flow
committer plus the bot co-author trailer, and both are pinned exactly.

No hook can reach either shape -- both are written server-side -- and
rejecting them leaves the range permanently red for a message nobody in this
repo can edit without rewriting shared PR history. They are the same class
as Merge/Revert: machine-generated subjects, not authored ones.

The exemption is therefore pinned to the exact identity in BOT_SUBJECTS
below, and to nothing else: a human committing either subject locally still
fails, the bot committing any other non-conforming subject still fails, an
author-only spoof (bot author, human committer) still fails, and the
suggestion subject without the exact web-flow committer and sole bot
co-author trailer still fails. Exempted commits are counted and reported,
never silently skipped. This list lives here rather than in the hook because
the hook sees only the message file, never the author, committer or trailer
identity the pins need.

Usage:
    python3 scripts/verify/verify-commit-subjects.py --range origin/main..HEAD
    python3 scripts/verify/verify-commit-subjects.py --base <sha> [--head <sha>]
    python3 scripts/verify/verify-commit-subjects.py --self-test

Exits: 0 read and conforming, 1 read and non-conforming (a verdict), 2 nothing was
graded -- a bad argument, or a git read that could not produce the corpus. The corpus
is what this gate reads, so a failed read is refused rather than reported as a range
holding no commits; see `git()`.
"""

from __future__ import annotations

import argparse
import io
import re
import shutil
import subprocess
import sys
from pathlib import Path

if hasattr(sys.stdout, "buffer"):
    sys.stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8")  # type: ignore[attr-defined]

ROOT = Path(__file__).resolve().parents[2]
HOOK = ".githooks/commit-msg"

# Machine-generated subjects, pinned as exact identities -- see
# "BOT-GENERATED SUBJECTS" in the module docstring. Each row is (author email,
# committer email, subject, sole co-author trailer value); None means that
# field is not part of the pin, for the reason the docstring gives per row.
# Adding a row is a decision that a named service account's fixed subject is
# not an authored subject; never widen a row to a prefix or a bare subject.
BOT_SUBJECTS = frozenset({
    # The CodeFactor app's own auto-fix commit: the bot as author and
    # committer, so no co-author trailer is part of the pin.
    ("support@codefactor.io", "support@codefactor.io",
     "[CodeFactor] Apply fixes", None),
    # A CodeFactor suggestion applied from the GitHub web UI: GitHub
    # (web-flow) is the committer and the bot is the sole co-author; the
    # author is the maintainer who clicked Apply, so it is not pinned.
    (None, "noreply@github.com",
     "Apply suggestion from @codefactor-io[bot]",
     "codefactor-io[bot] "
     "<47775046+codefactor-io[bot]@users.noreply.github.com>"),
})


def is_bot_subject(author_email: str, committer_email: str, subject: str,
                   co_authors: tuple[str, ...] = ()) -> bool:
    for want_author, want_committer, want_subject, want_co_author in BOT_SUBJECTS:
        if committer_email != want_committer or subject != want_subject:
            continue
        if want_author is not None and author_email != want_author:
            continue
        if want_co_author is not None and co_authors != (want_co_author,):
            continue
        return True
    return False


class GitUnreadable(Exception):
    """A git read this gate depends on failed -- not a verdict about any commit.

    Raised where the argument resolves, before the walk: whether git could produce a
    corpus at all is a property of the read, not of the review, so it is refused there
    rather than discovered downstream as a count of zero.
    """


def _git_exe() -> str:
    """The absolute path of the git executable, or a refusal.

    subprocess is never handed the bare name "git": a partial executable
    path resolves through whatever PATH the caller inherited, which is
    exactly the substitution a subject gate must not be open to.
    """
    exe = shutil.which("git")
    if exe is None:
        raise GitUnreadable("the git executable on PATH")
    return exe

def git(*args: str, root=None) -> str | None:
    """The stdout of a git command run in ROOT (or `root`, the r173 parameter
    that redirects every read at a fixture), or None when git could not produce it.

    None is a REFUSAL condition, not an empty string. `git log` writes its complaint to
    stderr and NOTHING to stdout when a revision is unknown or the checkout is not a
    repository, so returning `.stdout` alone -- the shape this helper had, with no
    `check=` and `returncode` never read -- made "the corpus could not be read" and
    "this range holds no commits" byte-identical to `check_range`, which then printed
    `0 commit(s) checked, 0 non-conforming subject(s)` on stdout and raised its own
    empty-range message at exit 1 -- the exit this file reserves for a verdict that WAS
    reached over a corpus it did read. Same law as
    scripts/verify/verify-migration-column-types.py:204-222 and the `staged_diff()` fix in
    scripts/verify/verify-ftl-orphans.py.
    """
    root_path = ROOT if root is None else Path(root).resolve()
    try:
        cmd = [_git_exe(), *args]
    except GitUnreadable as exc:
        print(f"error: cannot read the commit corpus: {exc}", file=sys.stderr)
        return None
    try:
        proc = subprocess.run(cmd, cwd=str(root_path), capture_output=True,
                              text=True, encoding="utf-8", errors="replace",
                              check=True)
    except Exception as exc:  # no git on PATH, no repository at ROOT, or a non-zero exit
        # The words below are git's own, quoted from its stderr -- a complaint about the
        # command or the checkout, not this gate's verdict on anyone's subject.
        print(f"error: cannot read the commit corpus (`{' '.join(cmd)}` in {root_path}): {exc}",
              file=sys.stderr)
        raw = getattr(exc, "stderr", "") or ""
        if isinstance(raw, bytes):
            raw = raw.decode("utf-8", errors="replace")
        for line in str(raw).splitlines()[:3]:
            print(f"  git: {line}", file=sys.stderr)
        return None
    return proc.stdout


# ── Read the rule out of the hook ───────────────────────────────────────────

def hook_types(hook_text: str) -> list[str]:
    m = re.search(r"^TYPES='([a-z|]+)'", hook_text, re.M)
    if not m:
        raise SystemExit(
            f"{HOOK}: no `TYPES='feat|fix|...'` line found. Refusing to fall back "
            f"to a built-in list: a checker that silently substitutes its own rule "
            f"is the drift this design exists to prevent.")
    return [t for t in m.group(1).split("|") if t]


def hook_pattern(hook_text: str) -> str:
    m = re.search(r'^PATTERN="(.+)"', hook_text, re.M)
    if not m:
        raise SystemExit(f"{HOOK}: no `PATTERN=` line found")
    # The hook interpolates $TYPES into the string; expand it the same way.
    return m.group(1).replace("$TYPES", "|".join(hook_types(hook_text)))


def hook_exemptions(hook_text: str) -> list[str]:
    """Glob prefixes the hook always accepts, from its own `case` block.

    The block is:
        case "$SUBJECT" in
            "Merge "*|"Revert "*|"fixup!"*|"squash!"*|"amend!"*)
                exit 0
                ;;
        esac
    so the patterns are the quoted strings on the line that ends in `)`. The
    first attempt here was one regex spanning to `esac`; it matched nothing,
    returned [], and the caller then ran the whole check with NO exemptions --
    which would have failed CI on every merge commit. An extractor that returns
    empty is only safe if someone notices, so this now raises instead.
    """
    m = re.search(r'case\s+"\$SUBJECT"\s+in\s*\n([^\n]*)', hook_text)
    if not m:
        raise SystemExit(
            f'{HOOK}: no `case "$SUBJECT" in` block found. Refusing to run with '
            f"an empty exemption list -- that would reject every merge and "
            f"revert commit.")
    # The glob `*` sits OUTSIDE the closing quote -- `"Merge "*` -- so capturing
    # only the quoted text yields 'Merge ' with no marker, and a matcher that
    # tests `pat.endswith('*')` then falls through to exact equality and rejects
    # every merge commit. Capture the optional star with its pattern.
    pats = [q + (s or "") for q, s in re.findall(r'"([^"]+)"(\*?)', m.group(1))]
    if not pats:
        raise SystemExit(
            f"{HOOK}: the `case` block yielded no quoted exemption patterns; "
            f"line was {m.group(1)!r}")
    return pats


def matches_exemption(subject: str, patterns: list[str]) -> bool:
    for pat in patterns:
        # Shell glob: trailing `*` means prefix match.
        if pat.endswith("*") and subject.startswith(pat[:-1]):
            return True
        if not pat.endswith("*") and subject == pat:
            return True
    return False


# ── The check ───────────────────────────────────────────────────────────────

def hook_intro(root=None) -> str | None:
    """The commit that added .githooks/commit-msg, used as the floor.

    Deriving this rather than hardcoding a sha means the exemption set never
    changes by accident: the rule cannot be enforced before it existed, and the
    moment the introducing commit is not in range there is nothing to grandfather.
    If someone rewrites history so the hook's arrival is older, the floor moves
    with it, which is the correct answer -- the floor is a fact about the rule's
    age, not a list of excuses.
    """
    out = git("log", "--diff-filter=A", "--format=%H", "--", HOOK, root=root)
    if out is None:
        # Distinct from a successful read that named nothing: that reaches the
        # `return sha or None` below as None, meaning "the hook's arrival is not in this
        # history", so there is nothing to grandfather -- a correct answer. A failed read
        # has no answer at all, and silently dropping the floor would grade pre-rule
        # commits the rule cannot reach, then call the result clean.
        raise GitUnreadable(f"the grandfathering floor (`git log --diff-filter=A -- {HOOK}`)")
    sha = out.split("\n")[0].strip()
    return sha or None


def _grade_subjects(out, skip_before, exemptions, pattern):
    """Grade one `git log` corpus.

    Returns (total, bad, offenders, grandfathered, bot, merges). Exempt,
    bot-generated and true-merge subjects are counted in `total`, never
    skipped silently: the report must show how much of the corpus each
    exemption actually covered.
    """
    total = bad = grandfathered = bot_exempt = merge_exempt = 0
    offenders: list[str] = []
    for line in out.splitlines():
        if line.count("\x00") < 5:
            continue
        sha, parents, author_email, committer_email, subject, \
            co_author_field = line.split("\x00", 5)
        co_authors = tuple(v.strip() for v in co_author_field.split("\x01")
                           if v.strip())
        if skip_before and sha in skip_before:
            grandfathered += 1
            continue
        total += 1
        # A TRUE merge (2+ parents, octopus included) is exempt whatever
        # its subject says -- see "TRUE MERGE COMMITS" in the docstring.
        # Graded on parent count alone: a single-parent commit whose
        # subject merely starts `merge:` falls through and still fails.
        if len(parents.split()) >= 2:
            merge_exempt += 1
            continue
        if matches_exemption(subject, exemptions):
            continue
        if is_bot_subject(author_email, committer_email, subject, co_authors):
            bot_exempt += 1   # machine-generated, pinned identity; counted below
            continue
        if not subject.strip():
            continue          # the hook lets an empty subject through on purpose
        if not pattern.match(subject):
            bad += 1
            offenders.append((sha[:8], subject))
    return total, bad, offenders, grandfathered, bot_exempt, merge_exempt


def check_range(rng: str, floor: str | None = "auto", root=None) -> tuple[int, int, list[str], list[str]]:
    root_path = ROOT if root is None else Path(root).resolve()
    # r278: same guard as main() -- an absent hook is a refusal, not a crash.
    try:
        hook_text = io.open(root_path / HOOK, encoding="utf-8", errors="replace").read()
    except OSError as exc:
        raise GitUnreadable(f"{HOOK} under {root_path}") from exc
    pattern = re.compile(hook_pattern(hook_text))
    exemptions = hook_exemptions(hook_text)

    if floor == "auto":
        floor = hook_intro(root=root)

    # `rng` may be `a..b` or `^a b`; simplest correct thing is to intersect the
    # requested range with "descendants of the floor" by walking the range and
    # skipping anything that is not a descendant of the floor commit.
    skip_before = None
    if floor:
        listing = git("rev-list", floor, root=root)
        if listing is None:
            raise GitUnreadable(f"the pre-rule commit set (`git rev-list {floor}`)")
        skip_before = {l.strip() for l in listing.splitlines() if l.strip()}

    out = git("log", "--format=%H%x00%P%x00%ae%x00%ce%x00%s%x00"
              "%(trailers:key=Co-authored-by,valueonly,separator=%x01)",
              rng, root=root)
    if out is None:
        raise GitUnreadable(f"the commit corpus in the range `{rng}`")
    total, bad, offenders, grandfathered, bot_exempt, merge_exempt = \
        _grade_subjects(out, skip_before, exemptions, pattern)

    notes = []
    if grandfathered:
        notes.append(f"{grandfathered} pre-rule commit(s) skipped")
    if merge_exempt:
        notes.append(f"{merge_exempt} true merge commit(s) exempted")
    if bot_exempt:
        notes.append(f"{bot_exempt} bot-generated subject(s) exempted")
    detail = f" ({'; '.join(notes)})" if notes else ""
    print(f"  {total} commit(s) checked{detail}, {bad} non-conforming subject(s)")
    # An empty range is not a pass, it is a gate that checked nothing. Found by
    # accident: a fixture repo where `main` WAS HEAD made `main..HEAD` empty, the
    # script exited 0, and every downstream assertion read as a detector failure
    # rather than a fixture bug. In CI the same shape appears if a checkout is
    # shallow (fetch-depth 1 makes base..HEAD empty) or if the event payload lacks
    # the shas -- all of which would report green forever.
    if total == 0:
        raise SystemExit(
            f"range {rng} resolved to 0 commits. Refusing to report success: a "
            f"subject gate that inspects nothing passes no matter what is pushed. "
            f"Check that the checkout has enough history (fetch-depth: 0) and that "
            f"both ends of the range exist.")
    return total, bad, [f"{s}: {t!r}" for s, t in offenders], exemptions


def main(argv: list[str] | None = None, root: str | Path | None = None) -> int:
    """r173: argv and root parameterized, the r166..r172 contract -- root
    redirects BOTH the hook read and every git read, so a fixture cannot
    half-run against the real repository's history."""
    root_path = ROOT if root is None else Path(root).resolve()
    ap = argparse.ArgumentParser()
    ap.add_argument("--range", dest="rng", help="git revision range, e.g. origin/main..HEAD")
    ap.add_argument("--base", help="compute <base>..<head>")
    ap.add_argument("--head", default="HEAD")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)

    if a.self_test:
        return self_test()

    rng = a.rng or (f"{a.base}..{a.head}" if a.base else None)
    if not rng:
        print("  need --range <a..b> or --base <sha>", file=sys.stderr)
        return 2

    # r278: an ABSENT hook is a refusal, not a crash. Measured 2026-11-11: this
    # read was unguarded, so a main() pointed at a root with no .githooks/
    # raised FileNotFoundError out of main() -- a traceback where the file's own
    # exit contract promises 2 for "could not be read at all". A checker that
    # crashes on a missing input cannot report a verdict about anything, and a
    # ladder grading it cannot tell "wrong answer" from "could not start".
    try:
        hook_text = io.open(root_path / HOOK, encoding="utf-8", errors="replace").read()
    except OSError as exc:
        print(f"  REFUSED: cannot read {HOOK} under {root_path}: {exc}", file=sys.stderr)
        return 2
    types = hook_types(hook_text)
    # Three exits, and only two of them are verdicts: 0 when the range was read and every
    # subject in it conformed, 1 when it was read and did not, 2 when it could not be read
    # at all. A refusal borrows no verdict's exit code -- exit 1 here is what a real
    # non-conforming subject prints, and an unreadable corpus has reached no conclusion
    # about anyone's commit message. Same split the sibling gates established.
    try:
        total, bad, offenders, _ex = check_range(rng, root=root_path)
    except GitUnreadable as exc:
        print(f"verify-commit-subjects: REFUSED -- git could not read {exc}, so the corpus "
              f"is unknown, and an unknown corpus is not an empty one. Nothing was graded "
              f"here; git's own words, on stderr, name the command that failed.",
              file=sys.stderr)
        return 2
    print(f"  rule extracted from {HOOK}: {len(types)} types ({', '.join(types)})")
    print(f"  range {rng}: {total} commit(s), {bad} non-conforming subject(s)")
    if offenders:
        print("\n  Non-conforming:")
        for o in offenders[:40]:
            print(f"    - {o[:120]}")
        if len(offenders) > 40:
            print(f"    ... and {len(offenders) - 40} more")
        print("\n  Required: <type>(<area>): <description>  "
              f"(type in: {' '.join(types)})")
        return 1
    return 0


# ── Self-test ───────────────────────────────────────────────────────────────

def self_test() -> int:
    """Prove the extractor and the matcher, without needing a git range.

    The interesting failure is not "a bad subject was missed" but "the rule read
    from the hook was wrong", so the assertions are about the extracted rule
    itself: its type list, its exemptions, and that a subject the hook would
    reject is rejected here too.
    """
    hook_text = io.open(ROOT / HOOK, encoding="utf-8", errors="replace").read()
    bad: list[str] = []   # was int -- the plumbing branches below append(), an
                          # AttributeError that would replace the first real
                          # plumbing failure's report with a traceback

    def want(cond: bool, desc: str) -> None:
        nonlocal bad
        print(f"  {'ok   ' if cond else 'FAIL '} {desc}")
        if not cond:
            bad.append(desc)

    types = hook_types(hook_text)
    want(len(types) >= 8, f"type list extracted ({len(types)}: {', '.join(types)})")
    want("style" in types, "`style` is in the extracted list (added in 0.0.36)")

    pat = re.compile(hook_pattern(hook_text))
    want("$TYPES" not in hook_pattern(hook_text), "$TYPES expanded, not left literal")

    ex = hook_exemptions(hook_text)
    want(len(ex) >= 4, f"exemption prefixes extracted ({len(ex)}: {ex})")

    good = ["fix(sales): resolve modal overflow",
            "docs: correct the gate count",
            "ci(agents)!: drop a retired gate"]
    for s in good:
        want(bool(pat.match(s)), f"accepts {s!r}")

    # The four real offenders named in the hook header, verbatim in shape.
    bad_subjects = ["deleted:    lighthouse-report.json",
                    "modified: .gitignore",
                    "updated gitignore",
                    "new file:   docs/x.md",
                    "WIP", "fix stuff", "Feat(SALES): Bad Case", "fix:no space"]
    for s in bad_subjects:
        want(not pat.match(s), f"rejects {s!r}")

    for s in ["Merge branch 'main' into x", "Revert \"feat(a): b\"",
              "fixup! feat(a): b", "squash! docs: x", "amend! ci: y"]:
        want(matches_exemption(s, ex), f"exempts {s!r}")

    # The bot pin is a triple, not a subject amnesty: only the exact
    # (author, committer, subject) the CodeFactor app produces is exempt.
    bot = "support@codefactor.io"
    want(is_bot_subject(bot, bot, "[CodeFactor] Apply fixes"),
         "exempts the pinned CodeFactor bot triple")
    want(not is_bot_subject("t@example.test", "t@example.test",
                            "[CodeFactor] Apply fixes"),
         "a human committing the bot subject is not exempt")
    want(not is_bot_subject(bot, "t@example.test", "[CodeFactor] Apply fixes"),
         "a bot-author/human-committer spoof is not exempt")
    want(not is_bot_subject(bot, bot, "[CodeFactor] Apply more fixes"),
         "the bot committing any other subject is not exempt")
    want(not is_bot_subject(bot, bot, "[codefactor] Apply fixes"),
         "the bot pin is case-exact")

    # The applied-suggestion pin: web-flow committer + exact subject + sole
    # bot co-author trailer. The author is the maintainer who clicked Apply,
    # so any author passes with the full machine identity -- and nothing
    # less than the full identity does.
    suggestion = "Apply suggestion from @codefactor-io[bot]"
    web_flow = "noreply@github.com"
    bot_co_author = ("codefactor-io[bot] "
                     "<47775046+codefactor-io[bot]@users.noreply.github.com>")
    want(is_bot_subject("t@example.test", web_flow, suggestion,
                        (bot_co_author,)),
         "exempts the pinned applied-suggestion identity")
    want(not is_bot_subject("t@example.test", "t@example.test", suggestion,
                            (bot_co_author,)),
         "a human committing the suggestion subject locally is not exempt")
    want(not is_bot_subject("t@example.test", "t@example.test", suggestion),
         "a human committing the suggestion subject bare is not exempt")
    want(not is_bot_subject("t@example.test", web_flow, suggestion),
         "the suggestion subject without the bot co-author is not exempt")
    want(not is_bot_subject("t@example.test", web_flow, suggestion,
                            ("codefactor-io[bot] <other@example.test>",)),
         "a different bot co-author address is not exempt")
    want(not is_bot_subject("t@example.test", web_flow, suggestion,
                            (bot_co_author, "T <t@example.test>")),
         "the bot as one of several co-authors is not exempt")
    want(not is_bot_subject("t@example.test", web_flow,
                            "Apply suggestion from @someone-else[bot]",
                            (bot_co_author,)),
         "another bot's suggestion subject is not exempt")
    want(not is_bot_subject("t@example.test", web_flow,
                            "apply suggestion from @codefactor-io[bot]",
                            (bot_co_author,)),
         "the suggestion pin is case-exact")

    # A type NOT in the list must be rejected -- catches a pattern that lost its
    # alternation anchor and matches any leading word.
    want(not pat.match("nope(scope): hello"), "rejects an unknown type")
    # And the pattern must be anchored at the start.
    want(not pat.match("please fix(x): y"), "pattern is anchored at the start")

    # The git plumbing -- the corpus comes out of it, and its docstring records why
    # None (refusal) must stay distinct from '' (empty). Graded against a throwaway
    # repo; ROOT is rebound through globals() for the duration (self_test reads ROOT
    # earlier, so a global statement here would not compile) and restored in finally.
    import tempfile
    extra = 0
    if shutil.which("git"):
        with tempfile.TemporaryDirectory() as td:
            g = Path(td)
            subprocess.run([_git_exe(), "init", "-q"], cwd=g, capture_output=True, check=True)
            _saved_root = globals()["ROOT"]
            try:
                globals()["ROOT"] = g
                extra += 1
                top = (git("rev-parse", "--show-toplevel") or "").strip()
                if Path(top).resolve() != g.resolve():
                    bad.append(f"git rev-parse: expected the throwaway repo, got {top!r}")
                extra += 1
                # This fixture repo has no HEAD, so the corpus read below is
                # an intentional refusal: capture git()'s corpus-error print
                # so a green self-test does not emit a scary error naming
                # the throwaway /tmp repo. The assertion itself stays --
                # skipping the read when there is no HEAD would delete the
                # None-versus-'' distinction this section exists to grade.
                import contextlib as _ctx
                with _ctx.redirect_stderr(io.StringIO()):
                    log_out = git("log", "-1", "HEAD")
                if log_out is not None:
                    bad.append("git log in a commit-less repo must refuse with None")
                extra += 1
                if git("status", "--porcelain") != "":
                    bad.append("an empty-but-successful command must return '', not None")
            finally:
                globals()["ROOT"] = _saved_root
    else:
        print("  (git unavailable: the plumbing cases are skipped)")

    # r173: main()'s shell -- argv and root graded against a throwaway git
    # repo whose commit 0 introduces the hook (the grandfathering floor) and
    # whose later commits are the corpus. The rule itself is the REAL hook,
    # copied in, so the extracted pattern is the one CI enforces.
    import contextlib as _ctxlib
    if shutil.which("git"):
        def _mkrepo(subjects):
            g = Path(tempfile.mkdtemp())
            subprocess.run([_git_exe(), "init", "-q"], cwd=g, capture_output=True, check=True)
            subprocess.run([_git_exe(), "config", "user.email", "t@example.test"],
                           cwd=g, capture_output=True, check=True)
            subprocess.run([_git_exe(), "config", "user.name", "T"],
                           cwd=g, capture_output=True, check=True)
            (g / ".githooks").mkdir()
            (g / ".githooks" / "commit-msg").write_text(
                io.open(ROOT / HOOK, encoding="utf-8").read(), encoding="utf-8")
            def _c(msg):
                subprocess.run([_git_exe(), "add", "-A"], cwd=g, capture_output=True, check=True)
                subprocess.run([_git_exe(), "commit", "-q", "--allow-empty", "-m", msg],
                               cwd=g, capture_output=True, check=True)
            _c("chore(hooks): add the commit-msg gate")
            floor = subprocess.run([_git_exe(), "rev-parse", "HEAD"], cwd=g,
                                   capture_output=True, text=True, check=True).stdout.strip()
            for msg in subjects:
                _c(msg)
            head = subprocess.run([_git_exe(), "rev-parse", "HEAD"], cwd=g,
                                  capture_output=True, text=True, check=True).stdout.strip()
            return g, floor, head
        def _shell(subjects, extra_argv=None, empty_range=False):
            g, floor, head = _mkrepo(subjects)
            rng = f"{floor}..{floor}" if empty_range else f"{floor}..{head}"
            argv = list(extra_argv or []) + ["--range", rng]
            out, err = io.StringIO(), io.StringIO()
            rc = None
            raised = None
            with _ctxlib.redirect_stdout(out), _ctxlib.redirect_stderr(err):
                try:
                    rc = main(argv=argv, root=g)
                except SystemExit as exc:
                    raised = exc
            return rc, raised, out.getvalue() + err.getvalue()
        rc, raised, text = _shell(["feat(x): a good subject", "docs: another good one"])
        if rc != 0 or "2 commit(s) checked" not in text or "0 non-conforming subject(s)" not in text:
            bad.append(f"an all-conforming range must exit 0 (rc={rc} text={text[-120:]!r})")
        rc, raised, text = _shell(["feat(x): a good subject", "bad subject here"])
        if rc != 1 or "1 non-conforming subject(s)" not in text or "bad subject here" not in text:
            bad.append(f"a non-conforming subject must exit 1 naming it (rc={rc} text={text[-140:]!r})")
        g, floor, _head = _mkrepo(["feat(x): fine"])
        out, err = io.StringIO(), io.StringIO()
        with _ctxlib.redirect_stdout(out), _ctxlib.redirect_stderr(err):
            rc = main(argv=["--range", f"{floor}..does-not-exist"], root=g)
        if rc != 2 or "REFUSED" not in (out.getvalue() + err.getvalue()):
            bad.append(f"an unreadable corpus must REFUSE with exit 2 (rc={rc} text={(out.getvalue()+err.getvalue())[-140:]!r})")
        out, err = io.StringIO(), io.StringIO()
        with _ctxlib.redirect_stdout(out), _ctxlib.redirect_stderr(err):
            rc = main(argv=[], root=g)
        if rc != 2 or "need --range" not in (out.getvalue() + err.getvalue()):
            bad.append(f"no range argument must exit 2 (rc={rc})")
        rc, raised, text = _shell(["feat(x): fine"], empty_range=True)
        if raised is None or "resolved to 0 commits" not in str(raised):
            bad.append(f"an empty range must refuse, not pass (raised={raised!r} rc={rc})")
        rc, raised, text = _shell(["Merge branch 'main' into x", "feat(y): fine"])
        if rc != 0 or "2 commit(s) checked, 0 non-conforming" not in text:
            bad.append(f"a merge commit must be exempt yet counted (rc={rc} text={text[-120:]!r})")

    print(f"\n  {'self-test: rule extraction, matching, plumbing and shell all correct' if not bad else str(len(bad)) + ' failure(s): ' + '; '.join(bad)}")
    if bad:
        return 1
    # r278: the ladder must be CALLED, not merely defined (the r263 lesson).
    return shell_ladder()


#: Re-entry guard: a rung must not start a second ladder recursively.
_LADDER_RUNNING = False


def shell_ladder() -> int:
    """The rung ladder: every rung drives main() over a throwaway git repo.

    WHY A LADDER AND NOT MORE RULE CASES. self_test() grades the extractor, the
    matcher and the git plumbing, and its `_shell` cases already drive main()
    over a fixture repo. What none of them grade is the ROOT CONTRACT: that
    main(), handed a root, reads THAT root's hook and THAT root's history. A
    main() whose root binding is ignored passes every case above and then grades
    the developer's own checkout in production -- the defect r265..r277 found in
    six sibling checkers.

    RUNG 1 IS THE KILLING RUNG, and it must kill on a VERDICT rather than on a
    refusal (the r274 rule). The fixture's hook accepts a type the REAL hook
    rejects (`wibble`), and the fixture's corpus carries a commit using it. A
    correct main() reads the fixture's hook, accepts `wibble(x): ...`, and exits
    0. A root-blind main() reads THIS repository's hook instead, which has no
    `wibble` type, and exits 1 naming the fixture's commit -- a WRONG VERDICT
    about the fixture, not a crash and not a scope refusal. Rung 1 asserts the
    absence of refusal text as well, so a future edit cannot quietly convert the
    kill back into a refusal.
    """
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _ladder_body()
    finally:
        _LADDER_RUNNING = False


def _ladder_body() -> int:
    import contextlib
    import tempfile

    cases = 0
    failures = 0

    def rung(name: str, got, want) -> None:
        nonlocal cases, failures
        cases += 1
        if got != want:
            failures += 1
            print(f"  x {name}: got {got!r}, want {want!r}", file=sys.stderr)

    if not shutil.which("git"):
        print("verify-commit-subjects ladder: SKIPPED (git unavailable)", file=sys.stderr)
        return 0

    # THE HOOK TEMPLATE IS BUILT HERE, NOT READ FROM A PATH, and that is
    # deliberate. Measured 2026-11-11: resolving it as
    # `Path(__file__).resolve().parents[2] / HOOK` makes the LADDER itself
    # root-blind -- under prove-ladder-kills.py the mutant's __file__ is a temp
    # directory, so the ladder raised FileNotFoundError before any rung could
    # return a verdict, and a rung that kills on a crash proves nothing (the r274
    # rule). The ladder's own fixtures must not depend on where the file sits;
    # the ROOT CONTRACT is graded by main() reading the FIXTURE's hook, which is
    # what rung 1 measures.
    #
    # The template carries the same rule shape the real .githooks/commit-msg
    # enforces, plus `wibble` -- a type the real hook rejects. That difference is
    # the mechanism of rung 1: it makes the fixture's RULE observably different
    # from this repository's, so a main() that reads the wrong hook answers
    # differently instead of crashing.
    fixture_hook = (
        "#!/bin/bash\n"
        "set -uo pipefail\n"
        "MSG_FILE=\"$1\"\n"
        "SUBJECT=$(head -n 1 \"$MSG_FILE\")\n"
        "case \"$SUBJECT\" in\n"
        "    \"Merge \"*|\"Revert \"*|\"fixup!\"*|\"squash!\"*|\"amend!\"*)\n"
        "        exit 0\n"
        "        ;;\n"
        "esac\n"
        "TYPES='feat|fix|docs|style|refactor|perf|test|ci|chore|audit|build|wibble'\n"
        "PATTERN=\"^($TYPES)(\\([^()]+\\))?!?: .+\"\n"
        "if printf '%s' \"$SUBJECT\" | grep -qE \"$PATTERN\"; then\n"
        "    exit 0\n"
        "fi\n"
        "exit 1\n"
    )
    # The STRICT hook is the same template WITHOUT `wibble`, so rung 3 can show
    # that the fixture's hook is what main() read rather than a constant.
    strict_hook = fixture_hook.replace("|wibble", "")
    rung("the two fixture hooks really do differ", strict_hook != fixture_hook, True)

    # MAKE THE KILL A VERDICT RATHER THAN A REFUSAL (the r274 rule).
    #
    # A root-blind main() reads `ROOT / HOOK`, where ROOT is
    # Path(__file__).resolve().parents[2]. Under prove-ladder-kills.py the
    # mutant's __file__ is a scratch directory, so that path has no hook at all
    # and main() REFUSES (exit 2) before it can grade anything -- measured
    # 2026-11-11. A rung that kills on a refusal has not shown that it detects
    # the defect; it has shown the mutant could not start.
    #
    # Writing the STRICT hook at that location, only when nothing is already
    # there, gives the root-blind mutant a real rule to read: it then accepts
    # the fixture's corpus against the WRONG rule and returns a wrong VERDICT
    # (exit 1 naming the fixture's commit) instead of refusing. For the real
    # checker this is a no-op -- this repository's .githooks/commit-msg exists,
    # so nothing is written and the live tree is untouched. For the mutant it
    # lands inside the harness's own scratch directory, which is removed on the
    # way out.
    ladder_root = Path(__file__).resolve().parents[2]
    planted = ladder_root / HOOK
    if not planted.exists():
        planted.parent.mkdir(parents=True, exist_ok=True)
        planted.write_text(strict_hook, encoding="utf-8")

    def mkrepo(subjects, hook_text, identities=None):
        # identities: optional parallel list of (author_email, committer_email)
        # or None per commit, for the bot-pin rungs; default is the fixture
        # human T <t@example.test> as both author and committer.
        g = Path(tempfile.mkdtemp())
        subprocess.run([_git_exe(), "init", "-q"], cwd=g, capture_output=True, check=True)
        subprocess.run([_git_exe(), "config", "user.email", "t@example.test"],
                       cwd=g, capture_output=True, check=True)
        subprocess.run([_git_exe(), "config", "user.name", "T"], cwd=g, capture_output=True, check=True)
        (g / ".githooks").mkdir()
        (g / ".githooks" / "commit-msg").write_text(hook_text, encoding="utf-8")
        for i, msg in enumerate(subjects):
            subprocess.run([_git_exe(), "add", "-A"], cwd=g, capture_output=True, check=True)
            cmd = [_git_exe(), "commit", "-q", "--allow-empty", "-m", msg]
            env = None
            ident = identities[i] if identities else None
            if ident:
                author_email, committer_email = ident
                cmd.append(f"--author=Fixture <{author_email}>")
                env = {**__import__("os").environ,
                       "GIT_COMMITTER_NAME": "Fixture",
                       "GIT_COMMITTER_EMAIL": committer_email}
            subprocess.run(cmd, cwd=g, capture_output=True, env=env, check=True)
        floor = subprocess.run([_git_exe(), "rev-parse", f"HEAD~{len(subjects) - 1}"],
                               cwd=g, capture_output=True, text=True, check=True).stdout.strip()
        head = subprocess.run([_git_exe(), "rev-parse", "HEAD"], cwd=g,
                              capture_output=True, text=True, check=True).stdout.strip()
        return g, floor, head

    def run(subjects, hook_text=fixture_hook, argv=None, identities=None):
        g, floor, head = mkrepo(subjects, hook_text, identities=identities)
        call = list(argv) if argv is not None else ["--range", f"{floor}..{head}"]
        out, err = io.StringIO(), io.StringIO()
        rc = None
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                rc = main(argv=call, root=g)
            except SystemExit as exc:
                rc = f"SystemExit({exc})"
        return rc, out.getvalue() + err.getvalue()

    # RUNG 1 -- the KILLING rung. The fixture's hook accepts `wibble`, so a
    # correct main() passes. A root-blind main() reads this repo's hook, which
    # has no `wibble` type, and exits 1 naming the fixture's commit.
    rc, text = run(["chore(hooks): add the commit-msg gate", "wibble(x): only the fixture allows this"])
    rung("rung 1: the fixture's own hook is honoured (exit 0)", rc, 0)
    rung("rung 1: the kill is a verdict, not a refusal",
         any(m in text for m in ("REFUSED", "cannot read", "need --range",
                                 "Traceback", "No such file")), False)

    # RUNG 2 -- the positive floor: a genuinely bad subject still fails, so an
    # arm that always answers 0 dies here instead of passing rung 1 by accident.
    rc, text = run(["chore(hooks): add the commit-msg gate", "bad subject here"])
    rung("rung 2: a non-conforming subject exits 1", rc, 1)
    rung("rung 2: the report names the offender", "bad subject here" in text, True)

    # RUNG 3 -- the fixture's own hook is read, not a constant. Same corpus,
    # two different hooks: the permissive one passes, the real one fails.
    corpus = ["chore(hooks): add the commit-msg gate", "wibble(x): only the fixture allows this"]
    rc_permissive, _ = run(corpus, hook_text=fixture_hook)
    rc_strict, _ = run(corpus, hook_text=strict_hook)
    rung("rung 3: the permissive fixture hook passes", rc_permissive, 0)
    rung("rung 3: the real hook rejects the same corpus", rc_strict, 1)

    # RUNG 4 -- exemptions are still counted, not skipped. A merge commit is
    # exempt from the format yet must appear in the checked count. The range is
    # floor..head, so the floor commit itself is EXCLUDED: two commits after the
    # floor means one is checked. (Measured 2026-11-11: asserting 2 here failed,
    # and the failure was this rung's arithmetic, not the checker's.)
    rc, text = run(["chore(hooks): add the commit-msg gate",
                    "chore(hooks): a conforming one",
                    "Merge branch 'main' into x"])
    rung("rung 4: an exempt merge commit still exits 0", rc, 0)
    rung("rung 4: and is counted rather than skipped", "2 commit(s) checked" in text, True)

    # RUNG 5 -- an unreadable corpus REFUSES with exit 2 rather than passing.
    g, floor, _head = mkrepo(["chore(hooks): add the commit-msg gate"], fixture_hook)
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        rc = main(argv=["--range", f"{floor}..does-not-exist"], root=g)
    text = out.getvalue() + err.getvalue()
    rung("rung 5: an unreadable corpus exits 2", rc, 2)
    rung("rung 5: the refusal says REFUSED", "REFUSED" in text, True)

    # RUNG 6 -- no --range is a usage error, not a silent pass over nothing.
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        rc = main(argv=[], root=g)
    rung("rung 6: a missing --range exits 2", rc, 2)
    rung("rung 6: the report asks for --range", "need --range" in (out.getvalue() + err.getvalue()), True)

    # RUNGS 7-10 -- the bot pin, through main() over real git history. The
    # pinned triple passes and is counted; every widening of it fails.
    bot = "support@codefactor.io"
    human = "t@example.test"
    floor_subject = "chore(hooks): add the commit-msg gate"
    rc, text = run([floor_subject, "[CodeFactor] Apply fixes",
                    "feat(y): fine"],
                   identities=[None, (bot, bot), None])
    rung("rung 7: the pinned CodeFactor bot triple exits 0", rc, 0)
    rung("rung 7: and is counted and reported, not skipped",
         "2 commit(s) checked" in text
         and "1 bot-generated subject(s) exempted" in text, True)
    rc, text = run([floor_subject, "[CodeFactor] Apply fixes"],
                   identities=[None, (human, human)])
    rung("rung 8: a human committing the bot subject exits 1", rc, 1)
    rung("rung 8: the report names the offender",
         "[CodeFactor] Apply fixes" in text, True)
    rc, _text = run([floor_subject, "apply some fixes"],
                    identities=[None, (bot, bot)])
    rung("rung 9: the bot committing another bad subject exits 1", rc, 1)
    rc, _text = run([floor_subject, "[CodeFactor] Apply fixes"],
                    identities=[None, (bot, human)])
    rung("rung 10: a bot-author/human-committer spoof exits 1", rc, 1)

    # RUNGS 11-14 -- the applied-suggestion pin, through main() over real git
    # history: web-flow committer, exact subject, sole bot co-author trailer.
    # The author is a human in every rung -- the maintainer who clicked
    # Apply -- so rung 11 passing and rung 12 failing is the whole pin.
    suggestion = ("Apply suggestion from @codefactor-io[bot]\n\n"
                  "Co-authored-by: codefactor-io[bot] "
                  "<47775046+codefactor-io[bot]@users.noreply.github.com>")
    rc, text = run([floor_subject, suggestion, "feat(y): fine"],
                   identities=[None, (human, "noreply@github.com"), None])
    rung("rung 11: the pinned applied-suggestion identity exits 0", rc, 0)
    rung("rung 11: and is counted and reported, not skipped",
         "2 commit(s) checked" in text
         and "1 bot-generated subject(s) exempted" in text, True)
    rc, text = run([floor_subject, suggestion],
                   identities=[None, (human, human)])
    rung("rung 12: a human committing the suggestion subject exits 1", rc, 1)
    rung("rung 12: the report names the offender",
         "Apply suggestion from @codefactor-io[bot]" in text, True)
    rc, _text = run([floor_subject,
                     "Apply suggestion from @codefactor-io[bot]"],
                    identities=[None, (human, "noreply@github.com")])
    rung("rung 13: web-flow without the bot co-author exits 1", rc, 1)
    rc, _text = run([floor_subject,
                     suggestion + "\nCo-authored-by: T <t@example.test>"],
                    identities=[None, (human, "noreply@github.com")])
    rung("rung 14: the bot as one of several co-authors exits 1", rc, 1)

    # RUNGS 15-18 -- true merges are graded by parent count, not subject.
    # Rung 15 is the b73920fc shape: a real merge whose subject was written
    # by hand as `merge: reconcile ...` instead of git's `Merge ...`.
    # Rung 16 is its control: the SAME subject on a single-parent commit
    # must still fail, so the exemption cannot be claimed by wording.
    # Rung 17 proves octopus (3 parents) counts, not just exactly two.
    # Rung 18 proves grandfathering is unchanged by the new corpus field
    # (the bot pin's unchanged behaviour is rungs 7-14 above).
    def fresh_repo(with_hook=True):
        g = Path(tempfile.mkdtemp())
        subprocess.run([_git_exe(), "init", "-q"], cwd=g, capture_output=True, check=True)
        subprocess.run([_git_exe(), "config", "user.email", "t@example.test"],
                       cwd=g, capture_output=True, check=True)
        subprocess.run([_git_exe(), "config", "user.name", "T"],
                       cwd=g, capture_output=True, check=True)
        if with_hook:
            (g / ".githooks").mkdir()
            (g / ".githooks" / "commit-msg").write_text(fixture_hook, encoding="utf-8")
        return g

    def commit(g, msg):
        subprocess.run([_git_exe(), "add", "-A"], cwd=g, capture_output=True, check=True)
        subprocess.run([_git_exe(), "commit", "-q", "--allow-empty", "-m", msg],
                       cwd=g, capture_output=True, check=True)
        return subprocess.run([_git_exe(), "rev-parse", "HEAD"], cwd=g,
                              capture_output=True, text=True, check=True).stdout.strip()

    def git_in(g, *args):
        subprocess.run([_git_exe(), *args], cwd=g, capture_output=True, check=True)

    def run_repo(g, rng):
        out, err = io.StringIO(), io.StringIO()
        rc = None
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                rc = main(argv=["--range", rng], root=g)
            except SystemExit as exc:
                rc = f"SystemExit({exc})"
        return rc, out.getvalue() + err.getvalue()

    custom_merge = "merge: reconcile origin/x into local pin"
    g = fresh_repo()
    floor = commit(g, floor_subject)
    base_branch = subprocess.run(
        [_git_exe(), "rev-parse", "--abbrev-ref", "HEAD"], cwd=g,
        capture_output=True, text=True, check=True).stdout.strip()
    git_in(g, "checkout", "-q", "-b", "side")
    commit(g, "feat(side): side work")
    git_in(g, "checkout", "-q", base_branch)
    commit(g, "feat(main): main work")
    git_in(g, "merge", "-q", "--no-ff", "-m", custom_merge, "side")
    head = subprocess.run([_git_exe(), "rev-parse", "HEAD"], cwd=g,
                          capture_output=True, text=True, check=True).stdout.strip()
    rc, text = run_repo(g, f"{floor}..{head}")
    rung("rung 15: a true merge with a custom subject exits 0", rc, 0)
    rung("rung 15: and is counted and reported, not skipped",
         "3 commit(s) checked" in text
         and "1 true merge commit(s) exempted" in text
         and "0 non-conforming" in text, True)

    rc, text = run([floor_subject, custom_merge])
    rung("rung 16: the same subject on a single-parent commit exits 1", rc, 1)
    rung("rung 16: the report names the offender", custom_merge in text, True)

    g = fresh_repo()
    floor = commit(g, floor_subject)
    base_branch = subprocess.run(
        [_git_exe(), "rev-parse", "--abbrev-ref", "HEAD"], cwd=g,
        capture_output=True, text=True, check=True).stdout.strip()
    for branch in ("side-a", "side-b"):
        git_in(g, "checkout", "-q", "-b", branch, floor)
        commit(g, f"feat({branch}): side work")
    git_in(g, "checkout", "-q", base_branch)
    commit(g, "feat(main): main work")
    git_in(g, "merge", "-q", "-m", "octopus nonsense subject",
           "side-a", "side-b")
    head = subprocess.run([_git_exe(), "rev-parse", "HEAD"], cwd=g,
                          capture_output=True, text=True, check=True).stdout.strip()
    rc, text = run_repo(g, f"{floor}..{head}")
    rung("rung 17: an octopus merge with a bad subject exits 0", rc, 0)
    rung("rung 17: and is counted and reported, not skipped",
         "4 commit(s) checked" in text
         and "1 true merge commit(s) exempted" in text, True)

    g = fresh_repo(with_hook=False)
    commit(g, "bad pre-rule subject")
    (g / ".githooks").mkdir()
    (g / ".githooks" / "commit-msg").write_text(fixture_hook, encoding="utf-8")
    commit(g, floor_subject)
    commit(g, "feat(y): fine")
    rc, text = run_repo(g, "HEAD")
    rung("rung 18: grandfathering still skips pre-rule commits", rc, 0)
    rung("rung 18: and reports the skipped count",
         "1 commit(s) checked" in text
         and "2 pre-rule commit(s) skipped" in text
         and "0 non-conforming" in text, True)

    if failures:
        print(f"verify-commit-subjects ladder: {failures}/{cases} rung(s) FAILED", file=sys.stderr)
        return 1
    print(f"verify-commit-subjects ladder: {cases}/{cases} rungs passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
