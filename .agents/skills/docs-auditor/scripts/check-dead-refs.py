#!/usr/bin/env python3
"""check-dead-refs.py -- find documentation path references that resolve to nothing.

Reports a file path (or bare script filename) named in a markdown doc that does not
exist in the tree. Built during the 2026-09-08 documentation audit, which found that
unresolved path references were the single most common doc defect (62 of 126 scanned
files) and that nothing in CI or in the existing tooling looked for them.

WHAT THIS TOOL IS CAREFUL ABOUT
Each rule below was bought with a real false positive during development:

  * Prunes node_modules/target/.git/dist/build/references before indexing, and never
    walks the tree per token. An early version did one rglob per filename and blew a
    300 s timeout on the first big file.
  * Never uses str.lstrip("./") to make a path relative. That call strips leading
    DOTS as well as slashes, so ".github/workflows/ci.yml" quietly became
    "github/workflows/ci.yml" and every dot-directory reference in the repo looked
    dead. Use an explicit prefix slice.
  * Accepts directories, not just files: "docs/specs/" is a valid reference.
  * Skips placeholders: braces, angles, asterisks, ellipses, XXX, YYYY, NN. A plan
    that says "add crates/kasirmu-core/migrations/XXX_foo.sql" describes a file to be
    created, not one that exists.
  * Skips lines that are ABOUT a missing thing rather than pointing at it. A page
    that says "deploy.yml does not exist" is correct, and flagging it would teach
    people to ignore the tool. See NEGATIVE_MARKERS.
  * Treats dated records (ADRs, records, archives, _done specs, release notes, any
    file whose name starts with a date, and any doc that declares itself one in its
    header via `status: HISTORICAL-RECORD` / `STALE` / `REVIEW` or an `Anchor: HEAD`
    line) as HISTORICAL: they describe the world at the time of writing, are reported
    separately, and are never counted as drift. The audit convention in this repo is
    to annotate such files, not rewrite them. The header rule exists because four
    audit records live in `docs/security/` and no directory or name rule catches them.

KNOWN LIMITATIONS (deliberate, and worth knowing before you trust a clean run):

  * A reference to a RETIRED workflow resolves if the .bak exists, because
    "scripts/generate-license-keys.{sh,ps1}" and ".github/workflows/deploy.yml" are
    textually identical up to the extension: both look like PATH + "." + suffix. The
    brace rule needs that shape. So this tool cannot tell you that a page names
    `deploy.yml` as live - only verify-ci-docs-drift.py and a human can. Lines that say
    "retired" or ".bak" are skipped anyway by NEGATIVE_MARKERS.
  * A basename found ANYWHERE in the tree resolves a qualified reference, so
    "e2e/login.spec.ts" resolves on the strength of a same-named file in another dir.
    Chosen because docs cite files by name constantly; the cost is missing a moved file
    whose name did not change. SINCE 2026-09-24 this rescue never applies to markdown
    link targets written ./x or ../x: those resolve against the source file alone, so a
    stale reorg link can no longer pass on the strength of a same-named survivor in
    another directory (~25 such breaks were measured and repaired by hand in the
    2026-09-23 documentation audit; see its open item 3).
  * Prose containing slashes off a known top-level dir can look like a path
    ("install/uninstall/shortcut/update wiring"). These are rare and are handled with the
    pragma rather than a heuristic that would start eating real findings.

  * Symbol references are NOT checked, only paths. Measured 2026-09-19: the docs name 18 Go
    test functions (`TestXxx`) and 38 Rust `*_tests.rs` files. All 18 resolved, so this is a
    prophylactic gap rather than a live defect — but a doc promising a test that was renamed or
    never written reads exactly like this tool's other findings, and one did slip through a
    hand-audit of an ADR's verification section (ADR #54 §8, equivalence of the two signup
    doors). A future symbol rule must accept a PREFIX match: `TestMidtransWebhook` is used as a
    `go test -run` regex and matches twelve tests, so an exact-existence rule would report the
    one reference that is most deliberately correct as dead.

  * PROSE section references (bare `§4.2` tokens written as words) are NOT checked, and
    measurement says the prose form cannot be checked cheaply. Markdown link fragments --
    [x](./other.md#heading) and [x](#heading) -- ARE checked since 2026-09-24; see the
    link-target bullet above. Counted
    2026-09-20: 1,915 `§` references across 489 files, 174 distinct tokens. Most infer their
    target from the surrounding prose ("spec 0046b §3.4" vs "ADR #54 §2.3" vs "runbook §8"),
    so a checker would first have to guess WHICH document is meant. The one unambiguous form —
    an explicit `ADR #N §X.Y`, resolvable through each ADR's `num:` frontmatter — occurs 15
    times, 9 distinct pairs: too few to justify a gate. A sample resolution of those 9 produced
    two apparent misses, and both were the checker's fault, not the docs': ADR #45 numbers its
    headings `## §4.2 …` (the `§` is in the heading), and ADR #49's `§4` is an item INSIDE a
    named section (`## Decision`), not a heading at all. A rule wrong on a nine-item sample
    teaches people to ignore the tool, which is the failure this list exists to prevent.

  * Prose splits are NOT checked, and an attempt was withdrawn rather than shipped noisy. Three
    sections of ADR #54 and one runbook paragraph had a note inserted into the middle of a
    sentence (a numbered rule read "...the admin row already exists with", then ten lines of
    history, then "email_verified = false"). A checker was written for it on 2026-09-20: it found
    those three, plus 60+ false positives, because the hard part is not the punctuation test but
    SEGMENTING markdown prose into paragraphs -- a continuation line starting with `**bold**` or
    `1.4` looks like a list item, and every rule added to compensate cost another real case. It
    was deleted after three rounds. The four repairs it motivated are in the tree; the general
    case stays a hand audit.

  * Paths inside FENCED CODE BLOCKS are not checked, which is the one place a command is most
    likely to rot. Measured 2026-09-20: a `node scripts/check-env-docs.mjs` line sat in ADR #54's
    verification block for eight rounds after that script was deleted, and every checker here was
    green -- ADRs are historical, and a fenced line is not a prose reference. Scanning fences was
    tried: the five docs that matter (ADR #54, the runbook, agent-gates, DEPLOY, the dev compose)
    yielded four hits and all four were HOST paths in operational commands (`/opt/oz/backup-pb.sh`,
    `/tmp/attest.json`), so a fence scanner cannot tell a repo path from a server path without
    knowing which commands run where. Until it can, a command block is a hand check.

  * Markdown link and image targets ([text](target)) are extracted and resolved against
    the SOURCE FILE's directory first (since 2026-09-24). A ./ or ../ target is anchored:
    it passes only if the path exists relative to the file that links it -- never from the
    repo root, never through the basename fallback -- because that fallback is what hid
    the stale ../operations/... links the 2026-09-23 audit repointed by hand. A plain
    target (docs/foo.md written inside a nested page) tries the source directory first,
    then the path-literal rules below unchanged. Targets that are not filesystem paths
    are skipped: URLs, mailto:/tel:, site-absolute routes (/...), and
    everything under website/, whose ../../login/ forms are Astro routes rather than
    paths (check-site-links.py resolves those site-aware -- audit open item 4,
    resolved 2026-09-24; extracting them here produced ~90 false findings).

  * # FRAGMENTS ARE CHECKED (since 2026-09-24 -- the "anchors-unchecked stance" this
    tool and check-site-links.py used to record is retired). When a link target
    resolves to a tracked .md/.mdx file, the #fragment must name a real id on that
    page: heading slugs generated with GitHub's rules -- a port of github-slugger
    2.0.0, verified equal on all 9,003 headings in this repo (lowercase, strip
    everything that is not a word char/space/hyphen with variation selectors
    U+FE00-U+FE0F surviving exactly as the original keeps them, spaces to hyphens,
    duplicate headings suffixed -1/-2/...) -- or an explicit HTML id=/name=
    attribute. A same-page [x](#frag) link is graded the same way against the file
    being scanned. Skipped deliberately: external URLs; a target that resolves only
    through the basename/brace fallback or names a non-markdown file (cannot verify
    WHICH file's headings to grade); a file that exists but cannot be read; an empty
    # (top of page); frontmatter and fenced code are not scanned for headings;
    setext (text + ===/---) headings are not collected -- zero are linked in this
    corpus, and reading paragraph+--- as a heading would invent ids the author never
    intended. Percent-encoded fragments are decoded before matching. A dead fragment
    is reported with its full token (path#frag).

  Opt-out pragma: put "dead-ref: ok" in an HTML comment on the line, or on the line
  above it. Same contract as eslint-disable-next-line or #[allow(...)]: the doc states
  the reference is intentional, in one token, where a reader can see it.

Exit: 0 clean, 1 unresolved references in live docs, 2 self-failure.

Usage:
  python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py
  python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py --verbose
  python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py docs/guides/FOO.md
  python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py --self-test
"""

import argparse
import json
import os
import re
import subprocess
import sys
import pathlib
from urllib.parse import unquote

ROOT = pathlib.Path(".")

PRUNE = {"node_modules", "target", ".git", "dist", "build", ".next", "__pycache__",
         "references", ".cbm", ".codebase-memory", "coverage", "playwright-report"}

# Not-current-by-construction: dated records describe the world at the time of
# writing; plans and ACTIVE specs describe files still to be created. Neither is drift,
# and counting them would bury the findings that are. (_active/ is the tell: a spec that
# is still open has not finished moving the tree.)
HIST_DIR_PREFIXES = ("docs/decisions/", "docs/records/", "docs/archived/",
                     "docs/specs/_done/", "docs/specs/_archive/", "docs/specs/_active/",
                     "docs/releases/", "docs/plans/")   # plans name files to CREATE

# Agent work logs and scratch notes that are not documentation of the product.
# Also /pr_body.md: a generated pull-request body left in the worktree (.gitignore
# has it). Scanning it as documentation invents findings about a throwaway artifact.
SCRATCH = (".freebuff/", "orchestrator-journal.md", "skill-drift-report.md",
           "pr_body.md", "-journal",
           # Agent work products, not documentation of the product. The .agents/ sandbox
           # was reorganized into record subdirectories by edd97e5c0, and these two hold
           # reviews, audits, inventories and plans. Deliberately NOT all of .agents/:
           # skills/ holds live SKILL.md contracts and management/ holds the live AGENTS
           # mirror, and exempting those would hide real drift in a policed contract.
           ".agents/planning/", ".agents/reviews/")

# Words meaning "this reference is deliberately about something that is absent".
NEGATIVE_MARKERS = re.compile(
    r"retired|does not exist|doesn.t exist|no longer|was renamed|renamed to|"
    r"moved to|superseded|pending|removed|deleted|gone|\.bak\b|obsolete|historic|"
    r"squashed|used to|until 0|absent|missing|stale|no such|not present|has never|"
    r"never existed|nowhere|deliberately not|false positive|there (is|are) no|"
    r"proposed|planned|to be created|would (create|live)|not yet|would be|"
    r"2>/dev/null|copy .* to |or .*bucket|\badd(?:ing)? .* to\b|"
    # Rename provenance in a structure diagram: README's restructure tree annotates each
    # new path with "-> <old path>" (U+2190), which is the same claim as "moved to" above.
    # And "became a ghost" is README's own wording for a directory that was removed -- the
    # one place the repo names a dead path without using any word above.
    "\u2190\\s*(?:crates|apps|ui|platform|shared-ui|modules|foundation|scripts|docs|website)/|"
    r"became a ghost",
    re.I,
)

TOP = (r"crates|apps|ui|modules|platform|foundation|scripts|docs|website|gateway|"
       r"install|packaging|assets|e2e|fuzz|\.github|\.agents|\.githooks")

PATH_RE = re.compile(r"(?<![\w/.~-])((?:" + TOP + r")/[\w./+~@-]*[\w])")

# ---- fragment validation (since 2026-09-24) --------------------------------
# Port of github-slugger 2.0.0 -- the library GitHub and Astro generate heading ids
# from. Algorithm: lowercase; delete every character that is not a word char, space
# or hyphen, keeping the variation selectors U+FE00-U+FE0F because the original's
# remove-ranges leave them in; spaces become hyphens. Verified equal to the vendored
# package on all 9,003 headings in this repo (2026-09-24: the first run found 44
# emoji+VS16 divergences, which is how the keep-range below was learned).
SLUG_KEEP = re.compile(r"[^\w\s\-\uFE00-\uFE0F]", re.U)
ATX_RE = re.compile(r"^\s{0,3}(#{1,6})\s+(.+?)\s*#*\s*$")
HTML_ID_RE = re.compile(r"<[A-Za-z][^>]*?\s(?:id|name)\s*=\s*[\"']([^\"']+)[\"']", re.I)
LINK_IN_HEADING_RE = re.compile(r"!?\[([^\]]*)\]\([^)]*\)")
FENCE_LINE_RE = re.compile(r"^\s*(?:```|~~~)")


def github_slug(value, occ):
    """One heading -> its slug, mutating the per-file occurrence map.

    Duplicate headings get -1/-2 suffixes through the same while-loop github-slugger
    uses, so a heading literally named 'foo-1' collides correctly too.
    """
    original = SLUG_KEEP.sub("", value.lower()).replace(" ", "-")
    result = original
    while result in occ:
        occ[original] = occ.get(original, 0) + 1
        result = "%s-%d" % (original, occ[original])
    occ[result] = 0
    return result


def markdown_ids(text):
    """Every anchor id a markdown page offers: heading slugs + explicit HTML ids.

    Frontmatter and fenced code are never headings. Link/image syntax inside a
    heading contributes its TEXT (GitHub slugs the rendered text, not the markdown).
    """
    lines = text.splitlines()
    fm_close = 0
    if lines and lines[0].strip() == "---":
        for i in range(1, len(lines)):
            if lines[i].strip() in ("---", "..."):
                fm_close = i + 1          # 1-based closing line; skip through it
                break
    ids, occ, fence = set(), {}, False
    for n, line in enumerate(lines, 1):
        if FENCE_LINE_RE.match(line):
            fence = not fence
            continue
        if fence or n <= fm_close:
            continue
        for m in HTML_ID_RE.finditer(line):
            ids.add(m.group(1))
        m = ATX_RE.match(line)
        if m:
            ids.add(github_slug(LINK_IN_HEADING_RE.sub(lambda k: k.group(1),
                                                       m.group(2)), occ))
    return ids

BARE_RE = re.compile(
    r"\b([\w.+-]+\.(?:sh|ps1|py|mjs|cjs|sql|toml|ya?ml|tsx|ts|rs|ftl|go|css|json))\b")

# A markdown link or image target: [text](target). Captures the target only; the
# resolution RULES (source-relative first, anchored ./ ../, skipped domains) live in
# resolve_ok and in scan_text's extraction skips. PATH_RE cannot see ./x or ../x -- its
# lookbehind rejects a preceding "/" or "." -- which is why this extractor exists.
LINK_RE = re.compile(r"\]\(\s*<?([^)\s>]+)>?\)")

# Link targets that name a route or an endpoint, not a repository path. "/..." is a
# site-absolute route; the scheme prefixes are URLs. Compared with str.startswith.
LINK_SKIP = ("http://", "https://", "mailto:", "tel:", "ftp://", "/", "#", "{{")

# NOTE: the character class must NOT contain a bare "." - a class like [....] keeps
# literal dots, which makes every path with an extension look like a placeholder and
# silently disables the whole tool. Found by the self-test, not by inspection.
PLACEHOLDER = re.compile(r"[{}<>*?\[\]\u2026]|\.{3}|X{2,}|Y{2,}|\bTODO\b|\bFIXME\b")

# A date ANYWHERE in the filename makes it a dated record: baseline-2026-07-20.md is
# as much a snapshot as 2026-07-20-baseline.md.
DATE_NAME = re.compile(r"(?:\d{4}-\d{2}-\d{2}|^audit-|^hardening-|^sast-|^license-audit-|^baseline-)")

# A doc that declares itself a record in its own header IS one, whatever its directory or
# name -- the repo convention is to annotate such a file, not rewrite it (module docstring
# above), and docs/security/ holds four audit records that no directory or name rule
# catches. Read the HEADER only: these are stamps that sit at the top, and scanning the
# whole body would exempt any live doc that merely mentions another file's status.
#
# "status: VERIFIED-TRUE" is deliberately NOT a marker. A page whose stamp says its claims
# were verified against code is a maintained policy page (data-residency-and-retention.md),
# not a frozen snapshot, so its body citations must stay live and be corrected forward.
RECORD_HEADER_LINES = 15
RECORD_MARKER = re.compile(
    r"status:\s*(?:HISTORICAL-RECORD|STALE|REVIEW|SUPERSEDED)\b|"
    r"treat as a historical|"
    r"(?:anchor|reviewed)\s*:?\s*HEAD\b",
    re.I,
)


def build_index():
    """One pruned walk. Returns (files, dirs, basenames) as '/'-relative strings."""
    files, dirs = set(), set()
    for dirpath, dirnames, filenames in os.walk("."):
        dirnames[:] = [d for d in dirnames if d not in PRUNE]
        rel = os.path.join(dirpath, "").replace(os.sep, "/")
        if rel.startswith("./"):
            rel = rel[2:]                      # NOT lstrip("./") - see module docstring
        dirs.add(rel)
        for fn in filenames:
            files.add(rel + fn)
    basenames = {f.rsplit("/", 1)[-1] for f in files}
    return files, dirs, basenames


# A path matched by .gitignore is ABSENT BY DESIGN: secrets (*.pem, *.keystore),
# build output (*.ipa, target/, dist/), local config. Flagging those as dead refs is
# wrong. The distinction that matters is the other one: a doc pointing at a gitignored
# path describes something you are meant to CREATE, while a doc pointing at a
# NON-ignored missing path describes something that should have been committed.
# (That second case is a live finding: apps/mobile-tauri/gen/apple/ is not ignored,
# and .gitignore states the gen/ scaffold policy IS committed - so the iOS guides point
# at a scaffold that was never generated.)

def git_ignored(candidates):
    """One batched git check-ignore over every unresolved candidate.

    Returns the subset that .gitignore matches. Degrades to an empty set when git is
    unavailable, so the tool errs toward reporting rather than toward silence.
    """
    if not candidates:
        return set()
    import subprocess
    probes = set()
    for c in candidates:
        probes.add(c)
        # *.ipa is ignored but its directory is not; ask about each ancestor too.
        parts = c.split("/")
        for k in range(1, len(parts)):
            probes.add("/".join(parts[:k]) + "/")
    # Paths as ARGUMENTS, output to a temp FILE. Three things had to be learned the hard
    # way, and all three failed silently: (a) capture_output= uses piped stdio, blocked in
    # some sandboxes, so the call returns nothing; (b) --stdin through a TemporaryFile
    # handle also came back empty here even though the same command works from a shell;
    # (c) probing every ancestor pushed ~600 arguments past the Windows command-line
    # limit, which raised, was caught, and returned "nothing is ignored" - reporting a
    # clean result for having crashed. Small batches, and failure is LOUD.
    import tempfile
    ordered = sorted(p for p in probes if p)  # an EMPTY pathspec makes git fatal
    # for the WHOLE batch ("empty string is not a valid pathspec") -- learned when a
    # same-page candidate "#x" split to "" and one bad arg silenced ignore-filtering
    # for every other finding while looking merely "incomplete".
    found = set()
    failed = 0
    CHUNK = 20
    try:
        for s in range(0, len(ordered), CHUNK):
            batch = ordered[s:s + CHUNK]
            with tempfile.TemporaryFile(mode="w+", encoding="utf-8") as pout:
                rc = subprocess.run(["git", "check-ignore", "--"] + batch,
                                    stdout=pout, stderr=subprocess.DEVNULL, timeout=180)
                pout.seek(0)
                body = pout.read()
                if rc.returncode not in (0, 1):    # 0 = some ignored, 1 = none, else bad
                    failed += 1
            for ln in body.splitlines():
                ln = ln.strip()
                if ln.startswith("./"):
                    ln = ln[2:]          # NOT lstrip("./") - it eats leading dots
                if ln:
                    found.add(ln)
    except Exception as exc:
        print("WARNING: git check-ignore failed (%s); reporting every unresolved path."
              % exc, file=sys.stderr)
        return set()
    if failed:
        print("WARNING: %d git check-ignore batch(es) errored; results may be incomplete."
              % failed, file=sys.stderr)
    hits = found
    return {c for c in candidates
            if c in hits or any(c == h.rstrip("/") or c.startswith(h) for h in hits)}


def is_historical_doc(path, text):
    if path.startswith(HIST_DIR_PREFIXES):
        return True
    name = path.rsplit("/", 1)[-1]
    # A changelog is a ledger of what shipped, including under names that later moved.
    # So is a root-level plan file (todo-global-saas-N.md): it enumerates the tree it
    # intended to change, and the code cites it as the contract for that work.
    #
    # Substring, NOT startswith: a finished plan is renamed IN PLACE by prefixing a
    # status word (done-todo-x, parked-todo-x), and any prefix placed before "todo-"
    # voided the exemption -- the checker then re-reads a doc as a live claim about
    # the tree and reports 28 findings for files that are historical BECAUSE they are
    # done. A gate that cries wolf is a gate that gets skipped, so the wolf wins:
    # over-exempting a live doc can only hide findings, while under-exempting a
    # historical one invents them, and invented ones are what trained people to
    # ignore this tool. Cost of the looseness, accepted: notes-todo-x.md is exempt
    # too, and so is a genuinely live plan whose name happens to contain one of
    # these words anywhere (new-plan-todo-ish.md). Do not tighten this back to
    # startswith without re-deciding that trade-off. See HIST_DIR_PREFIXES above,
    # which is the same call about whole directories, not names.
    if "CHANGELOG" in name.upper() or any(k in name for k in ("todo-", "plan-", "prd-")):
        return True
    if DATE_NAME.match(name):
        return True
    # A self-declared record (see RECORD_MARKER). Checked last, so the cheap directory and
    # name rules still win, and read from the header only.
    if RECORD_MARKER.search("\n".join(text.splitlines()[:RECORD_HEADER_LINES])):
        return True
    return False

# ── Rename rescue for exempt directories (C70) ───────────────────────────────
#
# HIST_DIR_PREFIXES exempts _active/, plans/ and the dated records because their
# paths are "files still to be created". That reasoning cannot tell a PLANNED path
# from a PRE-RENAME one, so a live spec's acceptance command may name a crate that
# was renamed away and this tool stays silent by policy -- the hole C70 found with
# 20 files inside it.
#
# The distinguisher is structural, not textual, and measured before it was written:
#
#   crates/oz-core/src/ozpkg.rs          -> deepest existing prefix is `crates` (1 of 4)
#   crates/oz-core/migrations/XXX_x.sql  -> deepest existing prefix is `crates` (1 of 4)
#   crates/kasirmu-core/src/planned.rs   -> deepest existing prefix is 3 of 4
#
# A PLAN sits INSIDE a crate that exists, so its parent directories resolve. A
# RENAME takes the crate directory itself away, so the path dies at segment one --
# and the same-named crate exists under the rebranded spelling. That second half is
# what keeps this from firing on a merely-deleted module: `crates/oz-core/src/db/
# encryption.rs` also dies at segment one, but the rescue below requires the RENAMED
# crate to exist, and then reports the reference as a rename rather than hiding it.
#
# The rename table is VERIFIED against the tree at load time, not trusted: an entry
# whose new path does not exist is dropped, so a future un-rename cannot make this
# rule invent findings.
# Only docs/specs/_active/ is rescued, and the exemption's own comment names why:
# "_active/ is the tell: a spec that is still open has not finished moving the tree."
# An ACTIVE spec is open work whose acceptance commands a reader is meant to RUN, so a
# pre-rename crate there is live drift. Every other exempt prefix is a RECORD of a
# past state -- an ADR, a dated record, a finished plan -- and rewriting one would be
# falsifying it, which is exactly what C70 refused to do to the two audit stamps.
# Measured before narrowing: rescuing across all eight prefixes produced **213 findings
# in 57 docs**, almost all in ADRs and plans. That is the "gate that cries wolf" this
# file's own comment warns about, so the scope is one directory, not eight.
RENAME_RESCUE_PREFIXES = ("docs/specs/_active/",)

# ---- cargo package names (C72) -------------------------------------------------
# RENAME_PREFIXES below maps crate DIRECTORIES. A doc that says "cargo test -p oz-core"
# names no directory, so that table is structurally blind to it, and PATH_RE cannot see
# it either: the token has no slash, so it is not a TOP-prefixed path. Measured
# 2026-09-30: 1,130 "cargo -p" occurrences across the repo markdown name 50 distinct
# packages, 17 of which no longer exist. The 2026-09-29 rebrand renamed the package
# names themselves, not just the directories, so every one of those 17 is a command a
# reader would copy, paste, and watch fail on "did not match any packages".
#
# The package set is DERIVED from the workspace, never maintained here: Cargo.toml
# globs crates/*, modules/* and platform/*, so a hand-written list would go stale the
# day a vertical is added -- and a stale list is the exact failure this rule exists to
# catch. That is why it reads the manifests rather than reusing RENAME_PREFIXES.
CARGO_PKG_RE = re.compile(
    r"\bcargo\s+(?:run|test|check|build|clippy|doc|tree|fmt|bench|publish|install|update|audit)\s+"
    r"(?:[^\n]*?\s)?(?:-p|--package)[ =]([A-Za-z0-9_-]+)")

# cargo update -p and cargo add -p take a REGISTRY name, not a workspace member:
# "cargo update -p rustls" is a valid command about a transitive dependency that will
# never be a member here. Grading those against the workspace would invent findings
# about commands that work, so they are excluded by verb, not by name.
CARGO_REGISTRY_VERBS = ("update", "add", "audit", "publish")

# Single-letter and word-shape names that are SCHEMES for a package, not claims about
# one. AGENTS.md:34 writes the batching rule as `cargo check -p x && cargo test -p x
# <name>` -- x is a stand-in, and the second token is caught by PLACEHOLDER. Grading
# it would put a finding in the file every agent reads first, about a command that is
# not meant to run verbatim. Kept as an explicit list, not a rule, so the set of
# exemptions stays visible and reviewable instead of hiding inside a regex.
CARGO_TRIVIAL_NAMES = frozenset({"x", "<name>", "name", "crate", "pkg"})

# What may legally follow a captured package name on the same line. A template writes
# its variable inside angle brackets or braces -- modules-<id>, ${crate} -- and
# CARGO_PKG_RE stops before the bracket, so the name alone looks real.
TEMPLATE_TAIL_RE = re.compile(r"\s*(?:<[^>]*>|\$\{[^}]*\})")

# A document that is a DELIVERY RECORD may keep a command that no longer runs, but only
# if it SAYS SO, in a stamp a human wrote, naming both the dead name and the live one:
#     <!-- superseded-package: oz-cloud-server · current-package: kasirmu-cloud -->
# Both names are required, deliberately. A bare "this is stale" would silence every
# claim in the file forever; naming the replacement is what makes the note a finding a
# reviewer can check, and it is why records/superseded/MODULAR_APP_PLAN.md can keep a
# [x] phase item verbatim without this gate going quiet (it moved from
# docs/architecture/ in the records restructure). The pair is read from the
# whole document, not the line, because a stamp lives at the top of a file that is
# hundreds of lines long.
SUPERSEDED_PKG_RE = re.compile(
    r"superseded-package:\s*`?([A-Za-z0-9_.-]+)`?\s*[\u00b7|,;/\n-]+"
    r"\s*current-package:\s*`?([A-Za-z0-9_.-]+)`?")


def superseded_packages(text):
    """Dead-name -> live-name pairs the document has acknowledged, for `text`."""
    return {m.group(1): m.group(2) for m in SUPERSEDED_PKG_RE.finditer(text)}

# What marks a line as a RECORD OF AN OBSERVATION rather than an instruction: an
# arrow into a result ("-> exit 101, 6 passed; 1 failed"), or a quoted cargo failure
# string. Checked on both sides of the match, because a document can put the result
# before the command as easily as after it.
EVIDENCE_TAIL_RE = re.compile(
    r"(?:\u2192|->)\s*(?:exit\s+\d|`?\s*\d+\s+passed)|"
    r"did not match any packages|package\(s\).*not found in workspace|"
    r"could not determine which binary")

# The prose window, and the RESULT that must accompany it. A record announces itself
# in prose -- "on your current bytes this is exit 101", "prints, verbatim" -- and the
# result often wraps onto the next line, so a same-line tail test cannot see it. Look
# at the statement and its immediate continuation together, and never further: a
# document that says "this is stale" two paragraphs from a command is still
# instructing you.
EVIDENCE_WINDOW = 2

# These two are deliberately SEPARATE, and the split is the whole rule. EVIDENCE_LEAD
# must be on the command's own line: it is the announcement of a measurement.
# EVIDENCE_PROSE is the RESULT, and may sit in the window. Requiring both is what
# stops the window from swallowing an ordinary instruction that merely has a number
# nearby -- "must be exit 0 with **zero warnings**" is an instruction, not a record.
#
# The split is not decoration. EVIDENCE_WINDOW includes the command's own line, so a
# single regex that matched lead phrases would always be satisfied by the announcement
# alone: "- `cargo test -p oz-core` -- on your current bytes this is the plan and it
# should be run" would be graded as a measurement, and the command would go unreported.
# A probe showed exactly that, which is why the lead phrases appear only in
# EVIDENCE_LEAD_RE and never in EVIDENCE_PROSE_RE.
EVIDENCE_PROSE_RE = re.compile(
    r"\*\*exit\s+\d|\bexit\s+\d+\b|\d+\s+passed|did not match any packages")
EVIDENCE_LEAD_RE = re.compile(
    r"prints,?\s+verbatim|on your current bytes|\u2192|did not match any packages")



_WORKSPACE_CACHE = {}


def _toml_reader():
    """The TOML module to read manifests with, or None when the host has neither.

    `tomllib` is 3.11+; `tomli` is the same API for older interpreters. The macOS
    development machine's system `python3` is 3.9 and has both absent, which is why
    workspace_packages() also has a cargo fallback.
    """
    try:
        import tomllib  # type: ignore[import-not-found]

        return tomllib
    except ModuleNotFoundError:
        pass
    try:
        import tomli  # type: ignore[import-not-found]

        return tomli
    except ModuleNotFoundError:
        return None


def _workspace_packages_via_cargo(base):
    """Package names from `cargo metadata --no-deps`.

    The fallback for a host without tomllib/tomli. `--no-deps` resolves the
    workspace without building anything, so a member that does not compile is still
    listed — the property the manifest path was chosen for. Returns None when cargo
    is missing or the directory is not a workspace, which is the same "no workspace"
    answer a fixture tree gets from the manifest path.
    """
    manifest = base / "Cargo.toml"
    if not manifest.is_file():
        return None
    try:
        proc = subprocess.run(
            [
                "cargo",
                "metadata",
                "--no-deps",
                "--format-version",
                "1",
                "--manifest-path",
                str(manifest),
            ],
            capture_output=True,
            text=True,
            timeout=180,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if proc.returncode != 0:
        return None
    try:
        meta = json.loads(proc.stdout)
    except ValueError:
        return None
    names = {pkg.get("name") for pkg in meta.get("packages", []) if pkg.get("name")}
    return names or None


def workspace_packages(root=None):
    """The set of package names "cargo -p <name>" would accept in this tree.

    Reads the workspace manifests rather than asking cargo, because the self-test must
    work with a fixture tree and because a manifest read is honest about a member that
    does not yet compile. Returns None when the workspace root is not found, so a caller
    can tell "no packages" (alarming) from "no workspace" (a fixture that never had one).

    On a host with neither `tomllib` nor `tomli` (macOS system `python3` 3.9) it falls
    back to `cargo metadata --no-deps`, which answers the same question without building
    and answers None for a fixture tree too.
    """
    base = pathlib.Path(root) if root is not None else ROOT
    cache_key = str(base)
    if cache_key in _WORKSPACE_CACHE:
        return _WORKSPACE_CACHE[cache_key]
    toml = _toml_reader()
    if toml is None:
        names = _workspace_packages_via_cargo(base)
        _WORKSPACE_CACHE[cache_key] = names
        return names
    try:
        with (base / "Cargo.toml").open("rb") as fh:
            ws = toml.load(fh).get("workspace", {})
    except (OSError, ValueError):
        return None
    names = set()
    for pattern in ws.get("members", []):
        # A member entry is a path or a one-level glob, which is all this Cargo.toml
        # uses. Resolve the glob, then read the name out of each manifest -- a
        # directory name is NOT the package name (apps/desktop-tauri holds the package
        # "kasirmu-app"), so guessing from the path is how this rule would invent
        # findings about a command that works.
        for path in sorted(base.glob(pattern)):
            pkg = path / "Cargo.toml"
            if not pkg.is_file():
                continue
            try:
                with pkg.open("rb") as fh:
                    name = toml.load(fh).get("package", {}).get("name")
            except (OSError, ValueError):
                continue
            if name:
                names.add(name)
    return names


def bad_package_claims(path, text, packages, acknowledged=None):
    """(line, verb, name) for each "cargo -p" naming something not in `packages`.

    Pure over (path, text, packages): --self-test drives it with a fixture set and
    touches no file, so a rule that proved itself once keeps proving itself after the
    tree moves. The live/historical split belongs to the caller, matching the
    convention check-dead-refs already applies to dead paths: a
    "cargo test -p oz-core  # 1317 passed" line in an archived plan is a recorded
    MEASUREMENT, and rewriting it would falsify the record. It is reported, never
    blocked on.

    `acknowledged`, if a list is passed, collects (line, verb, name, replacement) for
    claims the document's own supersession stamp excuses. It is an out-parameter rather
    than part of the return value so the seventeen existing self-test cases keep
    comparing against plain lists, and so a reader of the return value is looking at
    everything that is still a FINDING.
    """
    if not packages:
        return []
    hits = []
    rows = text.split(chr(10))
    # A document may acknowledge a dead name in a stamp, and then keep the record. The
    # acknowledgement only counts if its replacement really exists, so a typo in a stamp
    # cannot buy silence; and the name it acknowledges must be the one we found.
    superseded = superseded_packages(text)
    for n, line in enumerate(rows, 1):
        # A record's result often wraps onto the next line, so the evidence window is
        # the statement plus its immediate continuation, never more.
        window = chr(10).join(rows[n - 1:n - 1 + EVIDENCE_WINDOW])
        for m in CARGO_PKG_RE.finditer(line):
            name, verb = m.group(1), m.group(0).split()[1]
            if verb in CARGO_REGISTRY_VERBS or name in packages:
                continue
            # Grade the CAPTURED NAME, never the whole line. PLACEHOLDER exists to
            # skip "cargo check -p <name>", but its pattern also contains * and ?,
            # which are markdown emphasis: testing the line silenced every claim that
            # merely had bold prose after it, and two real ones in the tablet handover
            # ledger were lost exactly that way. A placeholder is a property of the
            # package name, so that is what gets tested.
            # A TEMPLATE is a placeholder too, and the regex cannot see one: it
            # captures [A-Za-z0-9_-]+, so "cargo test -p modules-<id> --lib" yields the
            # name "modules-" and stops at the angle bracket. modules/README.md:86
            # defines the package as exactly that literal, so the doc never claimed a
            # package that exists. Rather than widen CARGO_PKG_RE to swallow the rest of
            # the token (which would then need its own placeholder rules), look at what
            # follows: an angle bracket or a brace on the same line is a template marker
            # wherever it sits.
            if PLACEHOLDER.search(name) or name.lower() in CARGO_TRIVIAL_NAMES:
                continue
            if TEMPLATE_TAIL_RE.search(line[m.end():]):
                continue
            # ACKNOWLEDGED. The document's own stamp names this dead package and the live
            # one that replaced it, and the live one IS in the workspace, so this line is
            # a record of what was true when the record was written rather than an
            # instruction anyone would run. The replacement is checked against the
            # workspace on purpose: a stamp with a typo in the new name buys no silence.
            if superseded.get(name) in packages:
                acknowledged.append((n, verb, name, superseded[name]))
                continue

            # A LINE THAT NAMES ITS REPLACEMENT IS EXPLAINED (2026-10-27, round 47).
            # An _active spec keeps its measured commands verbatim -- rewriting a recorded
            # "1052 passed" would falsify the record -- and annotates the dead name with
            # the live one beside it: "cargo test -p oz-core  # pre-rebrand; it is
            # `kasirmu-core` today". That is the honest form, and it is not what this rule
            # exists to catch: the reader cannot copy a command that will fail without
            # being told the replacement in the same breath. The replacement must be a
            # package THIS workspace has, so the exemption cannot be bought by naming a
            # second dead package.
            if any(pkg in line for pkg in packages if pkg != name):
                continue
            # EVIDENCE is not a claim. A doc that reports what a command PRINTED --
            # "-> exit 101, `6 passed; 1 failed`", or prose that quotes the error
            # "package ID specification did not match any packages" -- is recording an
            # observation, and rewriting its package name would falsify the record it
            # exists to keep. The tablet handover ledger and the manager review
            # checklist both open by promising exactly this, and both were reported.
            # An arrow into a result, or a quoted failure string, marks the difference.
            if EVIDENCE_TAIL_RE.search(line[m.end():]) or EVIDENCE_TAIL_RE.search(line[:m.start()]) \
                    or (EVIDENCE_PROSE_RE.search(window) and EVIDENCE_LEAD_RE.search(line)):
                continue
            hits.append((n, verb, name))
    return hits


RENAME_PREFIXES = (
    ("crates/oz-bridge/", "crates/kasirmu-bridge/"),
    ("crates/oz-core/", "crates/kasirmu-core/"),
    ("crates/oz-api/", "crates/kasirmu-api/"),
    ("crates/oz-security/", "crates/kasirmu-security/"),
    ("crates/oz-plugin/", "crates/kasirmu-plugin/"),
    ("crates/oz-hal/", "crates/kasirmu-hal/"),
    ("crates/oz-lua/", "crates/kasirmu-lua/"),
    ("crates/oz-crypto/", "crates/kasirmu-crypto/"),
    ("crates/oz-payment/", "crates/kasirmu-payment/"),
    ("crates/oz-reporting/", "crates/kasirmu-reporting/"),
    ("apps/desktop-client/", "apps/desktop-tauri/"),
    ("apps/tablet-client/", "apps/mobile-tauri/"),
)


def renamed_crate_target(token, exists):
    """The post-rebrand spelling of `token`, or None.

    Pure over (token, exists) so --self-test can drive it without a tree: `exists`
    is the predicate a live run binds to the filesystem and the self-test binds to a
    fixture set. Returns None unless the OLD prefix is gone AND the NEW one exists,
    which is what makes the answer a rename claim rather than a guess.
    """
    for old, new in RENAME_PREFIXES:
        if not token.startswith(old):
            continue
        if exists(old.rstrip("/")):
            return None          # the old path is real; nothing to rescue
        if not exists(new.rstrip("/")):
            return None          # no twin on disk: not a rename we can vouch for
        return new + token[len(old):]
    return None


def resolve_ok(token, files, dirs, basenames, src_dir=""):
    b = token.split("#")[0].rstrip("/").rstrip(".-")
    if not b:
        return True

    def on_disk(p):
        # The index PRUNEs node_modules/, target/, dist/ and friends, so a reference to
        # a pruned-but-present path is not dead. Without this, every ui/node_modules
        # mention in a doc is a false positive.
        try:
            return (ROOT / p).exists()
        except OSError:
            return False

    # SOURCE-RELATIVE FIRST (2026-09-24): every candidate is first tried against the
    # directory of the file that names it, which is what a markdown reader does. For a
    # root-level file src_dir is "": the repo root IS the source directory, so "./x"
    # normalizes to "x" there instead of failing the anchored branch below.
    rel = os.path.normpath(os.path.join(src_dir, b)).replace(os.sep, "/")

    # ANCHORED targets ("./x", "../x"): markdown's own relative form, extracted from
    # [text](...) links only. These resolve against the source file ALONE -- no repo-root
    # retry, no basename fallback -- so a stale reorg link cannot pass on the strength of
    # a same-named survivor in another directory (the ~25 hidden breaks the 2026-09-23
    # audit found by hand; its open item 3).
    if b.startswith("./") or b.startswith("../"):
        if not rel or rel.startswith("../"):
            return False            # the link escapes the repo root (or resolved to nothing)
        return (rel in files or (rel + "/") in dirs
                or any(f.startswith(rel + "/") for f in files) or on_disk(rel))

    if rel and rel != b and (rel in files or (rel + "/") in dirs or on_disk(rel)):
        return True                 # source-relative resolution wins before any fallback

    if b in files or b in dirs or (b + "/") in dirs:
        return True
    if any(f.startswith(b + "/") for f in files):     # a directory named by prefix
        return True
    bare = b.rsplit("/", 1)[-1]
    if bare in basenames:                             # e2e/FOO.spec.ts exists elsewhere
        return True
    # Brace / glob forms: scripts/generate-license-keys.{sh,ps1} is truncated by the
    # tokenizer to "scripts/generate-license-keys." - a real path with a real prefix.
    if any(f.startswith(b + ".") or f.startswith(b + "-") for f in files):
        return True
    return on_disk(b)


def check_file(path, files, dirs, basenames, include_bare=False):
    """Returns (hits, historical) or (None, error) if the file could not be read.

    include_bare also tests bare filenames. Off by default: a doc that says "publish
    latest.json" is naming a build artifact, not asserting a repo path, and the noise
    buried the real findings (154 hits vs 61). Turn it on when auditing a page that
    documents scripts by name."""

    try:
        text = (ROOT / path).read_text(encoding="utf-8", errors="replace")
    except OSError as exc:
        return None, str(exc)
    return scan_text(path, text, files, dirs, basenames, include_bare)


def scan_text(path, text, files, dirs, basenames, include_bare=False, loader=None):
    """Pure core of check_file: (path, text) plus an index -> (hits, historical).

    Split out for --self-test, which feeds synthetic fixtures here and touches no file
    on disk -- check-nav-paths.py's rule: a self-test that mutates the tree can damage
    the thing it is policing. loader(path)->str|None supplies OTHER files' text to the
    fragment rules; default (None) reads from disk, so live runs and the self-test's
    fixture dict exercise the same grading code."""

    # Relative resolution is anchored to the directory of the file being scanned.
    src_dir = path.rsplit("/", 1)[0] if "/" in path else ""
    # website/ keeps path-literal scanning only: its ../../login/ and /en/docs/ link
    # targets are Astro routes, not filesystem paths, and extracting them produced ~90
    # false findings in the 2026-09-23 audit; check-site-links.py owns them since 2026-09-24.
    links = not path.startswith("website/")
    hits = []
    lines = text.split(chr(10))

    # Fragment ids: this file's own ids come from the text in memory; other files go
    # through loader (self-test) or a disk read (live). None = unreadable, and an
    # anchor we cannot verify is not reported as dead.
    ids_cache = {path: markdown_ids(text)}

    def file_ids(p):
        if p not in ids_cache:
            if loader is not None:
                body = loader(p)
            else:
                try:
                    body = (ROOT / p).read_text(encoding="utf-8", errors="replace")
                except OSError:
                    body = None
            ids_cache[p] = markdown_ids(body) if body is not None else None
        return ids_cache[p]

    def frag_target(c):
        """Resolve a fragment link's path part to ONE .md file in the index, or None
        when it is not markdown or (resolve_ok passed only through the basename/brace
        fallback and) no source-relative candidate exists -- then we cannot know
        WHICH file's headings to grade, so the fragment is skipped. Precedence mirrors
        resolve_ok: source directory first, then the plain path."""
        p0 = c.split("#", 1)[0]
        if not p0.endswith((".md", ".mdx")):
            return None
        rel = os.path.normpath(os.path.join(src_dir, p0)).replace(os.sep, "/")
        for cand in (rel, p0):
            if cand in files:
                return cand
        return None

    # File-level, prefix-scoped opt-out, declared once near the top of the page:
    #   <!-- dead-ref-prefix-ok: apps/mobile-tauri/gen/ -->
    # A page whose entire subject is generated output (an iOS build guide) should say so
    # once, visibly, instead of carrying a dozen inline pragmas. It stays grep-able, and
    # the exemption is scoped to a prefix so the rest of the page is still checked.
    head = chr(10).join(lines[:40])
    prefixes = tuple(re.findall(r"dead-ref-prefix-ok:\s*([A-Za-z0-9._/-]+)", head))
    for n, line in enumerate(lines, 1):
        # Opt-out pragma: "<!-- dead-ref: ok -->" on the line, or on the line above.
        # Same purpose as #[allow(...)] / eslint-disable-next-line - a reference can be
        # deliberately wrong (an example commit subject, a path being proposed) and the
        # doc should say so in one token rather than the tool guessing.
        if "dead-ref: ok" in line or (n >= 2 and "dead-ref: ok" in lines[n - 2]):
            continue
        # An annotation BELOW a claim suppresses it. Auditors write the claim, then the
        # caveat underneath ("does not exist yet, create it"), so a marker only on the
        # reference line is the wrong shape - INCIDENT_RESPONSE.md §7.3 was reported as
        # drift while its own "> Pending" note sat two lines down. Bounded to 4 lines and
        # requires a note block (a ">" line) so ordinary prose cannot silence findings.
        ahead = chr(10).join(lines[n:n + 4])
        if "\n> " in ahead or ahead.startswith("> "):
            if re.search(r"(?m)^> .*(does not exist|doesn.t exist|Pending|not exist yet|"
                         r"do not exist|does not yet exist)", ahead):
                continue
        if NEGATIVE_MARKERS.search(line):
            continue
        cands = []
        for m in PATH_RE.finditer(line):
            after = line[m.end():m.end() + 1]
            if after in ("*", "{", "?", "[", "~"):
                continue                       # a glob, not a path claim
            cands.append(m.group(1))
        # Markdown link/image targets, so ./ and ../ targets and non-TOP plain targets
        # are graded at all -- all three were invisible to this checker before
        # 2026-09-24 (measured in the 2026-09-23 audit). Deduped against PATH_RE's
        # captures: double-reporting from two regexes was one of the five silent bugs
        # the self-test caught on day one.
        if links:
            for m in LINK_RE.finditer(line):
                tgt = m.group(1)
                if tgt.startswith("#"):
                    # Same-page anchor: graded against THIS file's real ids, so a
                    # TOC row whose heading was renamed reads as dead.
                    frag = unquote(tgt[1:])
                    if frag and frag not in file_ids(path):
                        hits.append((n, tgt))
                    continue
                if tgt.startswith(LINK_SKIP) or "://" in tgt:
                    continue
                if PLACEHOLDER.search(tgt) or tgt in cands:
                    continue
                cands.append(tgt)
        # A bare filename that is just the last segment of a path already captured above
        # must not be reported a second time (crates/x/y.rs would appear twice).
        tails = {c.rsplit("/", 1)[-1] for c in cands}
        for m in (BARE_RE.finditer(line) if include_bare else []):
            tok = m.group(1)
            after = line[m.end():m.end() + 1]
            if after in ("*", "{", "?", "["):
                continue
            if tok in tails or tok in basenames:
                continue
            cands.append("~/" + tok)
        for c in cands:
            # a prefix the page declared it exists to document
            if prefixes and c.startswith(prefixes):
                continue
            if PLACEHOLDER.search(c):
                continue
            if not resolve_ok(c, files, dirs, basenames, src_dir):
                hits.append((n, c.split("#")[0]))
                continue
            # The path resolves; if the target carries a #fragment, grade it against
            # the target page's real ids (rules: module docstring, fragment bullet).
            if links and "#" in c:
                frag = unquote(c.split("#", 1)[1])
                if frag:
                    tp = frag_target(c)
                    tids = file_ids(tp) if tp else None
                    if tids is not None and frag not in tids:
                        hits.append((n, c))
    return hits, is_historical_doc(path, text)


def self_test():
    # Synthetic fixtures, deliberately (check-nav-paths.py's rule): a self-test that
    # reads the live tree fails whenever the tree is refactored, which says nothing about
    # the resolution logic it exists to pin. Every case pins one claim from the
    # 2026-09-23 audit's open item 3 or one of the bug classes this checker shipped with.
    files = {"docs/sub/page.md", "docs/sub/brother.md", "docs/sub/target.md",
             "docs/other/ghost.md", "docs/guide.md", "website/src/content/docs/en/index.md"}
    dirs = {"docs/", "docs/sub/", "docs/other/", "website/", "website/src/",
            "website/src/content/", "website/src/content/docs/",
            "website/src/content/docs/en/"}
    basenames = {f.rsplit("/", 1)[-1] for f in files}
    idx = (files, dirs, basenames)
    # Fragment fixtures: duplicate headings (slugs setup, setup-1) and an explicit
    # HTML id, so the -1 suffix and id= rules are pinned without touching disk.
    FIXTURES = {"docs/sub/target.md": (
        "# Target\n\n## Real heading\n## Setup\n## Setup\n\n"
        "<a id=\"custom-anchor\"></a>\n")}

    def hits(path, text):
        h, _ = scan_text(path, text, *idx, loader=FIXTURES.get)
        return h

    cases = []
    # The regression the whole change exists for: ghost.md survives in docs/other/, so a
    # basename fallback would resolve this stale link and the finding would vanish.
    cases.append(("stale ../ link reported despite same-named file elsewhere",
                  len(hits("docs/sub/page.md", "[g](../late/ghost.md)")) == 1))
    cases.append(("existing ../ link clean",
                  len(hits("docs/sub/page.md", "[g](../other/ghost.md)")) == 0))
    cases.append(("./ sibling extracted (the previously invisible form)",
                  len(hits("docs/sub/page.md", "[n](./nope.md)")) == 1))
    cases.append(("existing ./ sibling clean",
                  len(hits("docs/sub/page.md", "[b](./brother.md)")) == 0))
    cases.append(("anchored target resolves against the source directory",
                  len(hits("docs/guide.md", "[p](./sub/page.md)")) == 0))
    cases.append(("plain link target through the source directory, clean",
                  len(hits("docs/guide.md", "[p](sub/page.md)")) == 0))
    cases.append(("missing path reported exactly once (no double count)",
                  len(hits("docs/sub/page.md", "[x](docs/nope.md)")) == 1))
    cases.append(("website site-route targets skipped",
                  len(hits("website/src/content/docs/en/index.md",
                           "[l](../../login/) [m](../account.md)")) == 0))
    cases.append(("pragma still suppresses an anchored stale link",
                  len(hits("docs/sub/page.md",
                           "<!-- dead-ref: ok -->" + chr(10) +
                           "[g](../late/ghost.md)")) == 0))
    # Fragment rules (2026-09-24): red on a dead anchor, green on the live forms.
    cases.append(("dead fragment on an existing target reported",
                  len(hits("docs/sub/page.md", "[t](./target.md#no-such-heading)")) == 1))
    cases.append(("live fragment on an existing target clean",
                  len(hits("docs/sub/page.md", "[t](./target.md#real-heading)")) == 0))
    cases.append(("duplicate headings: second gets -1 and links clean",
                  len(hits("docs/sub/page.md", "[t](./target.md#setup-1)")) == 0))
    cases.append(("explicit HTML id accepted as an anchor",
                  len(hits("docs/sub/page.md", "[t](./target.md#custom-anchor)")) == 0))
    cases.append(("external URL with a fragment untouched",
                  len(hits("docs/sub/page.md", "[e](https://x.invalid/page#nope)")) == 0))
    cases.append(("same-page fragment graded against the page itself",
                  len(hits("docs/sub/page.md", "## Current\n\n[c](#current)")) == 0))
    cases.append(("same-page dead fragment reported",
                  # NB: the anchor word must avoid NEGATIVE_MARKERS -- "#missing-here"
                  # was skipped as prose ABOUT a missing thing, which made this case
                  # vacuous (found by the case, not by inspection).
                  len(hits("docs/sub/page.md", "[c](#ghost-heading)")) == 1))
    cases.append(("pragma still suppresses a dead anchor",
                  len(hits("docs/sub/page.md",
                           "<!-- dead-ref: ok -->" + chr(10) +
                           "[t](./target.md#no-such-heading)")) == 0))
    cases.append(("dated record stays historical",
                  is_historical_doc("docs/records/2026-01-01-x.md", "t") is True))
    # C62: the exemption is a DIRECTORY PREFIX, so it also covers a page filed there
    # that is NOT a dated record -- `sqlite-pg-roles.md` is cited by AGENTS.md as the
    # reference for the schema source of truth, i.e. a live policy page, and it is
    # exempt by prefix alone. Measured rather than asserted so the gap is visible:
    # a dead reference inside it is detected by `scan_text` but routed to the
    # non-counting bucket, so the gate cannot go red on it.
    #
    # This is a DELIBERATE trade-off, argued at HIST_DIR_PREFIXES above ("over-exempting
    # a live doc can only hide findings, while under-exempting a historical one invents
    # them") -- and inverting it is an owner decision, not a bug fix, because narrowing
    # the rule would newly grade 7 of the 14 files in `docs/records/`, including the
    # register whose stale paths are the deleted reports it consolidated by design.
    # Pinned here so that decision has to be made ON PURPOSE rather than by drift.
    cases.append(("a NON-dated policy page under docs/records/ is exempt too (the C62 gap)",
                  is_historical_doc("docs/records/sqlite-pg-roles.md", "# Roles") is True))
    # C70: the rename rescue inside an exempt directory. `exists` is injected so the
    # rule is exercised without a tree, matching every other case here.
    PRE = "crates/oz-core/src/db/offline.rs"
    NEW = "crates/kasirmu-core/src/db/offline.rs"


    def only_renamed(p):
        return p in ("crates/kasirmu-core",)


    cases.append(("rename  a pre-rebrand path under an exempt dir resolves to its twin",
                  renamed_crate_target(PRE, only_renamed) == NEW))
    cases.append(("rename  the same path is left alone once the old crate is real",
                  renamed_crate_target(PRE, lambda p: True) is None))
    cases.append(("rename  no twin on disk means no claim is made",
                  renamed_crate_target(PRE, lambda p: False) is None))
    cases.append(("rename  a planned path inside a LIVE crate is not rescued",
                  renamed_crate_target(
                      "crates/kasirmu-core/src/zzz_planned.rs",
                      lambda p: p in ("crates/kasirmu-core",)) is None))
    cases.append(("rename  a path outside the rename table is untouched",
                  renamed_crate_target("docs/specs/_active/x.md", lambda p: True) is None))
    cases.append(("rename  an app-shell rename is covered too",
                  renamed_crate_target("apps/tablet-client/src/state.rs",
                                       lambda p: p == "apps/mobile-tauri")
                  == "apps/mobile-tauri/src/state.rs"))
    # The table is verified against the tree, not trusted.
    cases.append(("rename  every table entry's target exists in this checkout",
                  all((ROOT / new.rstrip("/")).is_dir()
                      for _old, new in RENAME_PREFIXES)))
    cases.append(("rename  every table entry's OLD path is gone from this checkout",
                  not any((ROOT / old.rstrip("/")).exists()
                          for old, _new in RENAME_PREFIXES)))
    # ---- C72: cargo package names --------------------------------------------------
    # The rule exists because RENAME_PREFIXES maps DIRECTORIES, so "cargo test -p
    # oz-core" was structurally invisible to this file: no slash, no TOP prefix, no
    # path to resolve. Every case below drives bad_package_claims with a FIXTURE set,
    # so the resolution logic is pinned without the tree moving under it.
    PKGS = {"kasirmu-core", "kasirmu-app", "kasirmu-cloud"}
    cases.append(("C72  a pre-rebrand package name is reported",
                  bad_package_claims("docs/g.md", "Run cargo test -p oz-core --lib", PKGS)
                  == [(1, "test", "oz-core")]))
    cases.append(("C72  a live package name stays quiet",
                  bad_package_claims("docs/g.md", "cargo test -p kasirmu-core", PKGS) == []))
    cases.append(("C72  the long --package form and an = argument are both seen",
                  bad_package_claims("docs/g.md", "cargo build --package=oz-core", PKGS)
                  == [(1, "build", "oz-core")] and
                  bad_package_claims("docs/g.md", "cargo build --package oz-core", PKGS)
                  == [(1, "build", "oz-core")]))
    cases.append(("C72  a registry verb is not a workspace claim",
                  bad_package_claims("docs/g.md", "cargo update -p rustls", PKGS) == [] and
                  bad_package_claims("docs/g.md", "cargo audit -p schemars", PKGS) == []))
    cases.append(("C72  a placeholder package is not a finding",
                  bad_package_claims("docs/g.md", "cargo check -p <name>", PKGS) == [] and
                  bad_package_claims("docs/g.md", "cargo check -p XXX", PKGS) == [] and
                  # AGENTS.md:34, verbatim: the batching rule, where x is a stand-in.
                  bad_package_claims("AGENTS.md",
                                     "a failure is tolerable): `cargo check -p x && "
                                     "cargo test -p x <name>`. Never one", PKGS) == [] and
                  # modules/README.md:95, verbatim. The regex captures "modules-" and
                  # stops at the angle bracket, so without the tail rule this reports a
                  # package the same document defines as a template at :86.
                  bad_package_claims("modules/README.md",
                                     "cargo test -p modules-<id> --lib", PKGS) == [] and
                  # .agents/management-journal/tablet-mockdispatcher-row.md:116, verbatim:
                  # a measured result with a timestamp. Rewriting the package name inside
                  # a recorded exit code would falsify the record it exists to keep.
                  bad_package_claims(
                      ".agents/management-journal/tablet-mockdispatcher-row.md",
                      "- `cargo test -p oz-core registration_gate` \u2192 exit 101, "
                      "`running 7 tests`, `6 passed; 1", PKGS) == [] and
                  bad_package_claims("docs/plans/_active/manager-codebase-review-checklist.md",
                                     "a `cargo test -p oz-core` form that prints "
                                     "\"package ID specification did not match any "
                                     "packages\"", PKGS) == []))
    # Regression, found by reading the gate's own output rather than trusting it: a
    # claim followed by bold prose was silently skipped, because PLACEHOLDER was
    # tested against the LINE and its pattern contains * and ?. The line below is an
    # INSTRUCTION with bold prose after it -- the old code reported nothing.
    cases.append(("C72  emphasis after the command does not hide the claim",
                  bad_package_claims("docs/g.md",
                                     "- `cargo test -p oz-core registration` -- **the 7 "
                                     "tests cover the gate**; see below", PKGS)
                  == [(1, "test", "oz-core")] and
                  bad_package_claims("docs/g.md",
                                     "- `cargo check -p oz-core --tests` -- must be exit 0 "
                                     "with **zero warnings**, because", PKGS)
                  == [(1, "check", "oz-core")]))
    # The complement, so the two can never be confused: the same ledger line WITH the
    # measurement lead is a record, and a record is not a claim. One is an instruction
    # to run, the other is a result already taken.
    cases.append(("C72  a measured result on the same line is evidence, not a claim",
                  bad_package_claims(
                      ".agents/management-journal/tablet-mockdispatcher-row.md",
                      "- `cargo test -p oz-core registration` \u2014 on your current bytes "
                      "this is **exit 101, `6 passed; 1", PKGS) == []))
    # The lead is necessary but NOT sufficient. A measurement is announced AND reports a
    # result; this line has the announcement and then says the plan is still to be run,
    # which makes it an instruction wearing a measurement's clothes. EVIDENCE_WINDOW
    # includes the command's own line, so folding the lead phrases into
    # EVIDENCE_PROSE_RE would make this pass as a record -- it did, until a duplicate
    # definition of EVIDENCE_PROSE_RE shadowed the tight one and a probe caught it.
    cases.append(("C72  a lead with no result anywhere is still a claim",
                  bad_package_claims(
                      "docs/g.md",
                      "- `cargo test -p oz-core registration` -- on your current bytes "
                      "this is the plan\n  and it should be run first.", PKGS)
                  == [(1, "test", "oz-core")]))
    cases.append(("C72  the finding keeps the line number for a reported claim",
                  bad_package_claims("docs/g.md",
                                     "intro\ncargo test -p oz-api\ntail", PKGS)
                  == [(2, "test", "oz-api")]))
    cases.append(("C72  no packages visible means no verdict, not a clean run",
                  bad_package_claims("docs/g.md", "cargo test -p oz-core", None) == [] and
                  bad_package_claims("docs/g.md", "cargo test -p oz-core", set()) == []))
    # The supersession marker. Three properties, and the middle one is the point: a stamp
    # excuses a dead name ONLY when the replacement it names is a real package. A stamp
    # naming a typo'd replacement must not buy silence, because a silent exemption that
    # came from a bad stamp is indistinguishable from a clean run -- the exact failure
    # this feature exists to make impossible.
    acked = []
    cases.append(("C72  a stamp naming both packages excuses the dead one and is recorded",
                  bad_package_claims(
                      "docs/architecture/MODULAR_APP_PLAN.md",
                      "<!-- superseded-package: oz-core | current-package: kasirmu-core -->\n"
                      "- [x] build: `cargo build --release --package oz-core`",
                      PKGS, acked) == [] and
                  acked == [(2, "build", "oz-core", "kasirmu-core")]))
    cases.append(("C72  a stamp whose replacement is not in the workspace buys no silence",
                  bad_package_claims(
                      "docs/architecture/MODULAR_APP_PLAN.md",
                      "<!-- superseded-package: oz-core | current-package: kasirmu-coree -->\n"
                      "- [x] build: `cargo build --release --package oz-core`",
                      PKGS) == [(2, "build", "oz-core")]))
    cases.append(("C72  a stamp that names only the dead package excuses nothing",
                  bad_package_claims(
                      "docs/architecture/MODULAR_APP_PLAN.md",
                      "<!-- superseded-package: oz-core, this is stale -->\n"
                      "- [x] build: `cargo build --release --package oz-core`",
                      PKGS) == [(2, "build", "oz-core")]))
    # Trees-bound: the package set is DERIVED, and derivation is the load-bearing part.
    # If someone "simplifies" workspace_packages into returning member DIRECTORY names,
    # apps/desktop-tauri would come back as a package, and every doc naming it would be
    # wrongly reported while every doc naming kasirmu-app would be wrongly cleared. This
    # case dies the moment that happens.
    real = workspace_packages()
    cases.append(("C72  the derived package set is non-empty and is not a path guess",
                  real is not None and "kasirmu-app" in real and "desktop-tauri" not in real))

    bad = [n for n, ok in cases if not ok]
    if bad:
        print("SELF-TEST WRONG: " + ", ".join(bad), file=sys.stderr)
        return 2
    print("SELF-TEST OK (%d cases, no files touched)" % len(cases))
    return 0


def main():
    ap = argparse.ArgumentParser(description="find dead path references in docs")
    ap.add_argument("paths", nargs="*", help="specific markdown files (default: all)")
    ap.add_argument("--verbose", action="store_true", help="show every hit, not 5")
    ap.add_argument("--include-bare", action="store_true",
                    help="also test bare filenames (noisy: build artifacts)")
    ap.add_argument("--include-historical", action="store_true",
                    help="list dated-record hits too (still not counted as drift)")
    ap.add_argument("--self-test", action="store_true",
                    help="run synthetic resolution cases; touches no files")
    args = ap.parse_args()

    if args.self_test:
        return self_test()

    try:
        files, dirs, basenames = build_index()
    except OSError as exc:
        print("cannot index the tree: %s" % exc, file=sys.stderr)
        return 2

    targets = args.paths or sorted(f for f in files if f.endswith(".md"))

    # A gitignored file is not part of the repository, so it cannot be a live document OF
    # the repository. Grading one invents findings about a scratch artifact -- which is
    # the class the SCRATCH list below means to skip but cannot express: SCRATCH is tested
    # with str.startswith on the whole relative path, so "-journal.md" can never match
    # ".agents/manager-journal-<topic>.md", the repo's actual naming. Measured 2026-09-18:
    # five such journals held 73 of this gate's 148 findings and .workbuddy-ai/memory held
    # another. Uses the same batched query as the unresolved-path filter, so the answer
    # comes from .gitignore rather than a second hardcoded list.
    ignored_docs = git_ignored(set(targets))
    if ignored_docs:
        targets = [t for t in targets if t not in ignored_docs]

    live, hist, errs, scanned = [], [], [], 0
    rows = []            # (file, line, candidate, historical) - filtered below
    pkg_rows = []        # (file, line, verb, name, historical) - C72, graded below
    pkg_acked = []       # (file, line, verb, dead, live) - excused by a supersession stamp
    stale_stamps = []    # stamps whose current-package is not in the workspace
    packages = workspace_packages()
    if packages is None:
        # A checker that cannot see the workspace must say so instead of printing a
        # clean run it did not earn: silence is indistinguishable from "no drift".
        print("WORKSPACE NOT FOUND: cannot grade 'cargo -p' package names.")
        return 2
    for t in targets:
        if any(x in t for x in ("/node_modules/", "/target/", "/references/")):
            continue
        if t.startswith(SCRATCH) or t in SCRATCH:
            continue
        scanned += 1
        hits, historical = check_file(t, files, dirs, basenames, args.include_bare)
        if hits is None:
            errs.append("%s: %s" % (t, historical))
            continue
        for n, cand in hits:
            rows.append((t, n, cand, historical))
        try:
            with open(t, encoding="utf-8", errors="replace") as fh:
                doc = fh.read()
        except OSError:
            doc = None
        if doc is not None:
            acked = []
            for n, verb, name in bad_package_claims(t, doc, packages, acked):
                pkg_rows.append((t, n, verb, name, historical))
            for row in acked:
                pkg_acked.append((t,) + row)
            # A stamp that excuses a claim and names a replacement the workspace does not
            # contain is a stamp with a typo, and a typo that silenced a real finding
            # would be the worst outcome this rule can have. Say so out loud.
            for dead, live in superseded_packages(doc).items():
                if live not in packages:
                    stale_stamps.append("%s: superseded-package: %s -> current-package: %s"
                                        % (t, dead, live))

    # One batched git query decides which unresolved paths are ignored on purpose,
    # so the answer comes from .gitignore rather than a hardcoded extension list.
    # Anchored link targets (./x, ../x) are excluded: they are never gitignore forms,
    # and a ../ argument makes git check-ignore fail its WHOLE batch of twenty, which
    # would silently drop the ignore-filtering for the other nineteen (seen as "2 git
    # check-ignore batch(es) errored" on the first run of the link rules).
    # Ignore-probe keys: a same-page candidate ("#x") names no path at all -- its
    # SOURCE file was already gitignore-filtered as a scan target -- and splitting it
    # yields an empty string, which fails git check-ignore's entire batch (one bad
    # arg, "results may be incomplete", and the ignore-filter silently stops working
    # for everything else). Anchored (./ ../) targets stay excluded as before.
    seen = set()
    for r in rows:
        c = r[2]
        if c.startswith(("#", "./", "../")):
            continue
        k = c.split("#", 1)[0]
        if k:
            seen.add(k)
    ign = git_ignored(seen)
    before = len(rows)
    kept = []
    for r in rows:
        c = r[2]
        if c.startswith(("#", "./", "../")):
            kept.append(r)          # never probed above, so never ign-filtered
        elif c.split("#", 1)[0] not in ign:
            kept.append(r)
    rows = kept
    ignored_hits = before - len(rows)

    acc = {}
    hacc = {}
    # C70: a reference inside an exempt directory whose crate was RENAMED is not a
    # planned path -- it is live drift the exemption was never meant to cover. Rescue
    # it into the live set so it is reported like any other dead path. The predicate is
    # bound to the same index the resolver uses, so the answer comes from the tree.
    def on_disk(rel):
        return rel in dirs or rel in files or (ROOT / rel).exists()

    rescued = 0
    for f, n, c, historical in rows:
        if historical and f.startswith(RENAME_RESCUE_PREFIXES):
            base = c.split('#', 1)[0]
            stem = os.path.normpath(os.path.join(f.rsplit('/', 1)[0] if '/' in f else '', base))
            stem = stem.replace(os.sep, '/')
            hit = next((tok for tok in (stem, base)
                        if renamed_crate_target(tok, on_disk) is not None), None)
            if hit is not None:
                acc.setdefault(f, []).append((n, c))
                rescued += 1
                continue
        (hacc if historical else acc).setdefault(f, []).append((n, c))
    live = sorted(acc.items(), key=lambda kv: kv[0])
    hist = sorted(hacc.items(), key=lambda kv: kv[0])

    live_n = len([1 for t, h in live if h])
    live = [(t, h) for t, h in live if h]
    hist = [(t, h) for t, h in hist if h]
    live.sort(key=lambda x: -len(x[1]))

    # C72: grade the "cargo -p" claims with the same live/historical split already
    # applied to dead paths, so an archived plan that records a measured "cargo test -p
    # oz-core  # 1317 passed" is listed rather than blocked on -- rewriting it would
    # falsify the record, which is the one thing an audit may not do.
    pkg_acc, pkg_hist = {}, {}
    for f, n, verb, name, historical in pkg_rows:
        # SYMMETRY WITH THE PATH SIDE (2026-10-27, round 47). `RENAME_RESCUE_PREFIXES`
        # above already declares docs/specs/_active/ the one directory where a
        # pre-rebrand token is LIVE DRIFT rather than a record -- "a spec that is still
        # open has not finished moving the tree". The rescue was only wired into the
        # PATH branch, so a package name inside the same file still fell to pkg_hist and
        # was reported-without-counting. Measured that round: six _active specs carried
        # 25 `cargo -p oz-*` lines that cannot run, and the gate called them records.
        # The prefix is reused rather than restated, so the two halves cannot drift.
        rescued = historical and f.startswith(RENAME_RESCUE_PREFIXES)
        (pkg_hist if historical and not rescued else pkg_acc).setdefault(f, []).append((n, verb, name))
    pkg_live = sorted(pkg_acc.items())
    pkg_hist = sorted(pkg_hist.items())

    print("indexed %d files / %d dirs; scanned %d markdown files (%d live with hits)"
          % (len(files), len(dirs), scanned, live_n))
    print("")
    total = sum(len(h) for _, h in live)
    if live:
        print("LIVE DOCS WITH UNRESOLVED PATH REFERENCES -- %d file(s):" % len(live))
        for t, h in live:
            print("  %s  (%d)" % (t, len(h)))
            shown = h if args.verbose else h[:5]
            for n, b in shown:
                print("      L%-5d %s" % (n, b))
            if len(h) > len(shown):
                print("      ... %d more (use --verbose)" % (len(h) - len(shown)))
    else:
        print("LIVE DOCS: every path reference resolves.")

    print("")
    if args.include_historical:
        print("dated records (reported, NOT counted as drift): %d file(s), %d ref(s)"
              % (len(hist), sum(len(h) for _, h in hist)))
        for t, h in hist[:14]:
            print("  %s  (%d)" % (t, len(h)))
        # A CAPPED LIST MUST SAY IT IS CAPPED. Measured 2026-10-25 (round 184): this
        # printed a headline of 135 file(s) above a 14-row list with nothing between them,
        # so a reader could not tell whether 121 files had been examined or silently
        # dropped. Same defect class as check-cite-lines.py's NO-ANCHOR/SUPPRESSED sum in
        # round 183: a number the detail cannot enumerate. The flag exists so a reader CAN
        # work through the population, so the remainder is named rather than implied.
        if len(hist) > 14:
            print("  ... and %d more file(s), not listed (the count above is the full total;"
                  " these 14 are the first 14 by path)" % (len(hist) - 14))
    else:
        print("dated records skipped: %d file(s). Use --include-historical to list."
              % len(hist))
    if errs:
        print("read errors: " + "; ".join(errs[:4]))

    pkg_total = sum(len(h) for _, h in pkg_live)
    if pkg_live:
        print("LIVE DOCS NAMING A CARGO PACKAGE THAT DOES NOT EXIST -- %d file(s):" % len(pkg_live))
        for t, h in pkg_live:
            print("  %s  (%d)" % (t, len(h)))
            shown = h if args.verbose else h[:5]
            for n, verb, name in shown:
                print("      L%-5d cargo %s -p %s   -> no such package in this workspace"
                      % (n, verb, name))
            if len(h) > len(shown):
                print("      ... %d more (use --verbose)" % (len(h) - len(shown)))
    else:
        print("LIVE DOCS: every 'cargo -p' names a package in this workspace.")

    # An excused claim is still a claim, and "green" must never mean "nobody looked".
    # Every supersession the gate honoured is printed, so a reviewer can see which
    # records are being carried on a stamp's word and re-check the stamp itself.
    if pkg_acked:
        print("")
        print("DEAD PACKAGE NAMES KEPT AS RECORDS, excused by the document's own stamp -- "
              "%d claim(s):" % len(pkg_acked))
        for t, n, verb, dead, live in pkg_acked[:20 if not args.verbose else len(pkg_acked)]:
            print("      %s L%-5d cargo %s -p %s   -> superseded by `%s` (named in a stamp)"
                  % (t, n, verb, dead, live))
        if len(pkg_acked) > 20 and not args.verbose:
            print("      ... %d more (use --verbose)" % (len(pkg_acked) - 20))
    if stale_stamps:
        print("")
        print("SUPERSESSION STAMPS THAT NAME A PACKAGE THIS WORKSPACE DOES NOT HAVE -- "
              "%d (the claims stay reported):" % len(stale_stamps))
        for line in stale_stamps[:10]:
            print("      " + line)
        if len(stale_stamps) > 10:
            print("      ... and %d more claim(s), not listed" % (len(stale_stamps) - 10))

    print("")
    if args.include_historical:
        print("dated records, stale package names (reported, NOT counted as drift): "
              "%d file(s), %d claim(s)"
              % (len(pkg_hist), sum(len(h) for _, h in pkg_hist)))
        for t, h in pkg_hist[:10]:
            print("  %s  (%d)" % (t, len(h)))
        if len(pkg_hist) > 10:
            print("  ... and %d more file(s), not listed" % (len(pkg_hist) - 10))
    else:
        print("dated records with stale package names skipped: %d file(s). "
              "Use --include-historical to list." % len(pkg_hist))
    if errs:
        print("read errors: " + "; ".join(errs[:4]))

    print("")
    print("check-dead-refs: %d unresolved reference(s) in %d live doc(s); "
          "%d stale cargo package name(s) in %d live doc(s); "
          "%d kept as a record under a supersession stamp."
          % (total, len(live), pkg_total, len(pkg_live), len(pkg_acked)))
    # A stamp naming a package the workspace does not contain is a broken exemption, and
    # a broken exemption that still goes green is the one failure mode this feature could
    # not defend against, so it fails the run even though the claim it excuses was also
    # reported above.
    return 1 if (total or pkg_total or stale_stamps) else 0


if __name__ == "__main__":
    sys.exit(main())
    print("git-ignored (absent by design, skipped): %d ref(s)" % ignored_hits)
    print("")
