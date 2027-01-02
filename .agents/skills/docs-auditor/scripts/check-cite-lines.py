#!/usr/bin/env python3
"""Grade `path:LINE` citations in LIVE documentation against the tree.

WHY THIS EXISTS
    Every other checker in this directory resolves a *path*. None grades a
    *line number*. A citation can therefore point at the right file and the
    wrong hundred lines forever while every gate stays green — measured on
    2026-10-19: 23 of 150 sampled live citations were on the wrong line, the
    worst 333 lines out. `docs/records/audits/2026-10-19-line-number-
    citation-residual.md` records that first survey and why a hand pass could
    not finish it (396 citations across 29 files).

WHAT IT GRADES, AND WHAT IT REFUSES TO GUESS
    A citation is only testable when the doc line names a SYMBOL. So for each
    `path:N` this tool looks for a symbol token on the same doc line and asks
    whether that symbol is near line N. Three verdicts:

      OK          symbol found within WINDOW lines of N
      DRIFTED     symbol is in the file, but not near N (report the real line)
      SYMBOL-GONE symbol appears nowhere in the file
      NO-ANCHOR   the doc line names no symbol -> NOT GRADED, not a pass
      OUT-OF-RANGE  N (or the range end) is past EOF -> graded finding,
                    anchor or not (added 2026-12-25: 16 such pins hid in
                    the ungraded shorthand/bare population; bounds need
                    no symbol to be certainly wrong)

    NO-ANCHOR is counted separately on purpose. Reporting it as clean would be
    the exact failure this file exists to prevent: a green that can not be made
    red. The summary prints the ungraded count so a reader can see the ceiling
    of the check.

    ADJACENT-LINE ANCHORS (added 2026-10-19, after measuring that 73 of 98
    NO-ANCHOR citations had their symbol on the line above or below): a prose
    citation usually ends one line and names its symbol on the next. So when the
    doc line carries NO OTHER backticked token, the neighbours are consulted. It
    is deliberately narrow -- a line that already names something is its own
    evidence, and borrowing a neighbour then recovers the WRONG symbol. That
    exact failure was measured twice before the gate existed:
    `main.rs:630` ("the field is `db`") picked up `db_kind` from the next line,
    and `apps/mobile-tauri/src/lib.rs` picked up a fiscal command from the line below;
    both citations were correct.

    A citation that is deliberately wrong — a "Repaired:" note quoting what a
    file USED to cite, a documented historical coordinate — must not be
    "fixed". Two pragma forms suppress one, matching check-dead-refs.py's
    convention: an inline `dead-ref: ok:` on the line, or on the line above.

EXIT CODES
    0  no DRIFTED and no SYMBOL-GONE findings (NO-ANCHOR citations may remain)
    1  findings
    2  usage or scan error

USAGE
    python3 .agents/skills/docs-auditor/scripts/check-cite-lines.py
    python3 .agents/skills/docs-auditor/scripts/check-cite-lines.py --verbose
    python3 .agents/skills/docs-auditor/scripts/check-cite-lines.py --file README.md
    python3 .agents/skills/docs-auditor/scripts/check-cite-lines.py --self-test

SCOPE
    LIVE docs only. `docs/records/`, `docs/specs/_done/`, `docs/plans/` and any
    `todo-`/`plan-`/`done-`/`prd-` named file are dated records: their
    coordinates describe the tree at their own commit, and grading them against
    HEAD would manufacture findings no one can act on. The same rule
    check-dead-refs.py applies to paths.
"""
import argparse
import pathlib
import re
import sys

# path:N — the file extension list is deliberately explicit. A bare `docs/x:12`
# is usually a heading number, not a line citation.
CITE = re.compile(
    r"`([A-Za-z0-9_/.-]+\.(?:rs|ts|tsx|sql|py|mjs|sh|go|css|json|ftl|toml|md|yml|yaml|kts|mts|js|astro)):(\d+)(?:-(\d+))?`")

# A symbol is a backticked token or a bare snake_case/camelCase identifier.
BACKTICK = re.compile(r"`([^`\n]+)`")
IDENT = re.compile(r"\b([A-Za-z_][A-Za-z0-9_]{5,})\b")

PRAGMA = "dead-ref: ok:"

# Rust/TS keywords are not symbols. Without this, `pub mod` on a doc line
# anchors to the first `pub` anywhere in the file and produces a confident
# DRIFTED against a citation that was fine.
KEYWORDS = frozenset("""
pub mod fn const static impl struct enum trait use let mut async await match if
else for while loop return self Self super crate type where dyn move ref unsafe
extern as in break continue
""".split())

# Directories whose contents are dated records, not live claims.
HIST_DIRS = ("docs/records/", "docs/specs/_done/", "docs/plans/", ".agents/")
HIST_NAME = re.compile(r"(^|/)(todo-|plan-|done-|prd-)")

WINDOW = 8


# A new list item, heading or table row starts a NEW claim. Its symbol belongs to
# that claim, never to a citation on the line above it. Measured 2026-12-09: three
# correct citations were reported DRIFTED by borrowing the next bullet's name --
# `cli.rs:33` was graded against the `Export` bullet below it and "drifted" to :74.
BLOCK_START = re.compile(r"^\s*(?:[-*+]|\d+[.)]|#{1,6}\s|\|)")

# The same mistake inside ONE line, but only where it is unambiguous: a citation
# comment-citation: allow: deliberate worked example of the DRIFTED class
# that ENDS its sentence. On "at `rekey.rs:590`. `credential-deltas` says ..." the
# second sentence's symbol was used to grade the first sentence's citation and
# "drifted" to :690. The scope stops at that terminator and nothing after it can
# anchor the citation. A citation in the MIDDLE of a sentence keeps every token on
# the line, because audit-stamp lines carry many citations in one long sentence and
# the earlier, wider rule made 24 of their verdicts change at once.
SENTENCE_END = re.compile(r"^[\s)\]]*[.!?](?:\s+|$)")

# A backticked token is a PATH (not a symbol) when it starts with a path prefix or
# carries a source extension. Everything else splits into names: keywords, the
# left-hand side of an assignment, and quoted values are all fine.
PATHISH = re.compile(
    r"^(?:\.{0,2}/|/)"                       # ./x, ../x, /x
    # ...or anything ending in a source extension, with or without a directory:
    # `tests/boundary_contract.rs` is a path, not two names. Missing this made
    # `boundary_contract` and `tests` into anchors and moved 4 ungraded rows on
    # the pre-fix docs to DRIFTED (2026-12-09 measurement).
    r"|^(?:.*/)?[^/`\s]*\.(?:rs|ts|tsx|sql|py|mjs|sh|go|css|json|ftl|toml|md|yml|yaml|js|astro)\b")

# A doc line longer than this is prose (an audit stamp, a paragraph), not a
# citation, so bare identifiers on it are not trusted as anchors.
BARE_LINE_MAX = 160

LIVE_ROOTS = ["README.md", "README-technical.md", "ARCHITECTURE.md",
              "AGENTS.md", "CONTRIBUTING.md", "DSH.md"]
LIVE_DIRS = ["docs/architecture", "docs/security", "docs/operations", "docs/guides",
             # Per-crate and per-module READMEs: 32 live pages carrying 39 citations that
             # this gate could not see until 2026-12-09. They are the pages a contributor
             # reads first and the ones least likely to be re-read by a docs pass, so they
             # belong in scope. Enumerated as directories rather than as a glob because
             # `rglob("*.md")` under them finds exactly these and nothing historical.
             "crates", "modules", "platform", "foundation", "apps"]


def repo_root():
    """<root>/.agents/skills/docs-auditor/scripts/ -> four parents up.

    Resolved from __file__ rather than `git rev-parse` because under a
    restricted sandbox subprocess.PIPE cannot be created (WinError 5) and the
    git call dies with PermissionError, which reads as a broken checker.
    """
    guess = pathlib.Path(__file__).resolve().parents[4]
    if (guess / ".git").exists() or (guess / "Cargo.toml").is_file():
        return guess
    raise SystemExit(f"cannot resolve repo root from {__file__}")


def is_historical(rel: str) -> bool:
    if any(rel.startswith(d) or ("/" + d) in ("/" + rel) for d in HIST_DIRS):
        return True
    return bool(HIST_NAME.search(rel))


def live_docs(root: pathlib.Path):
    out = []
    for name in LIVE_ROOTS:
        p = root / name
        if p.is_file():
            out.append(p)
    for d in LIVE_DIRS:
        base = root / d
        if base.is_dir():
            out.extend(sorted(base.rglob("*.md")))
        elif base.is_file():
            out.append(base)
    seen, uniq = set(), []
    for p in out:
        r = p.relative_to(root).as_posix()
        if r in seen or is_historical(r):
            continue
        seen.add(r)
        uniq.append(p)
    return uniq


def suppressed(lines, idx) -> bool:
    here = lines[idx]
    above = lines[idx - 1] if idx > 0 else ""
    return PRAGMA in here or PRAGMA in above


def anchors_on(line: str, cite: str, strip_other: bool = True):
    """Symbol candidates on a doc line, excluding the citation itself.

    Filters, each learned by getting it wrong:

    * BACKTICKED tokens are the only trusted signal. An author who wrote
      `list_sales_with_history_cap` next to a path is naming that symbol.
    * Bare identifiers are NOT trusted at all. A first version accepted them on
      "short" lines and produced a confident OK for
      `apps/desktop-tauri/src/state.rs:279 (AppState::new)` because the prose
      `AppState` happens to appear at :32 in a 1005-line file — a false pass,
      which is the worst failure this tool can emit.
    * ORDER MATTERS and is NEAREST-FIRST from the citation, not longest-first.
      A cell like `` `adjust.rs:249` | `.filter(...)` ... `adjust_stock_at__
      location_with_reason` `` cites the filter at :249; picking the longest
      token instead anchored on the function defined at :190 and reported a
      correct citation as DRIFTED. The token an author places adjacent to the
      line number is the one the line number refers to.

    A token AFTER the sentence the citation ends is not part of that claim. Grading
    a citation against the next sentence's symbol produced confident drift reports
    on correct lines (2026-12-09).

    Returns (symbol, distance_in_chars) pairs, nearest first.
    """
    here = line.find(cite)
    scope = citation_scope_end(line, cite)
    cands = []
    for m in BACKTICK.finditer(line[:scope]):
        if m.start() == here or (strip_other and CITE.fullmatch(m.group(0))):
            # ...and no citation on the line is a symbol. A filename fragment of a
            # comment-citation: allow: deliberate worked example of the DRIFTED class
            # SECOND coordinate (`PCI-DSS_CHECKLIST.md:111` next to the :117 cite)
            # anchored the first citation on `CHECKLIST`, a word that is in no
            # source file -- reported as SYMBOL-GONE on a correct line, 2026-12-09.
            continue
        tok = m.group(1).strip()
        # a backticked token that is itself a PATH is not a symbol. "Contains a
        # slash" was too wide: `SESSION_PATH = '/__oz/session'` is a symbol with a
        # slash in its VALUE, and dropping it whole left a correct citation at
        # worker.ts:70 ungraded on 2026-12-09.
        if PATHISH.match(tok):
            continue
        # `AppState::new` -> AppState ; `pub mod` -> nothing (keywords dropped)
        for part in re.split(r"[^A-Za-z0-9_]+", tok):
            if len(part) >= 4 and part not in KEYWORDS:
                # distance from this token to the citation itself
                cands.append((part, abs(m.start() - here)))
    return sorted(set(cands), key=lambda t: t[1])


def citation_scope_end(line: str, cite: str) -> int:
    """Where the citation's claim stops on this line.

    A citation that ends its sentence closes the claim at that terminator; anything
    after it describes something else. A citation in mid-sentence keeps the whole
    line, because that is how stamp lines and tables carry several citations in one
    sentence. When `cite` is not on the line the whole line is in scope, so a caller
    passing a neighbour line still sees all of it.
    """
    start = line.find(cite)
    if start < 0:
        return len(line)
    # ONLY a line with ONE citation has an unambiguous claim to end. An audit-stamp
    # or summary line carries 4-7 coordinates in one 2,000-character record; there
    # the sentence break separates nothing this tool can identify, and cutting at it
    # changed 5 stamp verdicts (2 DRIFTED, 3 NO-ANCHOR) on the 2026-12-09 tree. Those
    # lines keep the whole-line behaviour they have always had.
    if len(CITE.findall(line)) != 1:
        return len(line)
    end = start + len(cite)
    m = SENTENCE_END.match(line[end:])
    return end + m.end() if m else len(line)


def _grade_anchors(tlines, anchors, n):
    verdict, hit, _anchor = _grade_anchors_named(tlines, anchors, n)
    return verdict, hit


def _grade_anchors_named(tlines, anchors, n, end=None, prefix=False):
    """("OK" | "DRIFTED" | "SYMBOL-GONE", line) for one citation.

    Test EVERY anchor and let a near hit anywhere win. An earlier version broke on
    the first symbol it found present in the file, so a citation of `.filter(...)`
    at :249 lost to a function name 55 chars further along the same cell that is
    defined at :190 -- and a correct citation was reported as drift. The question
    is "is ANY named symbol near line N", not "is the closest-named one".
    """
    # Interval grading (advisory, 2026-12-25): a range pin asserts the
    # symbol is inside [n, end]; grading against the start alone accused
    # exact range pins. Defaults preserve main-arm behaviour.
    # Restricted prefix (advisory): snake_case rename shape only
    # (env_bool -> env_bool_via); unrestricted prefix manufactured OKs
    # from wrong symbols (inventory -> inventory_transaction_id).
    hi_n = end if end is not None else n
    lo, hi = max(1, n - WINDOW), hi_n + WINDOW
    def dist(w):
        return 0 if n <= w <= hi_n else min(abs(w - n), abs(w - hi_n))
    far = None
    for sym, _dist in anchors:
        if prefix and "_" in sym:
            pat = re.compile(rf"\b{re.escape(sym)}(?:_[A-Za-z0-9]+)*\b")
        else:
            pat = re.compile(rf"\b{re.escape(sym)}\b")
        where = [j + 1 for j, l in enumerate(tlines) if pat.search(l)]
        if not where:
            continue
        if [w for w in where if lo <= w <= hi]:
            return "OK", n, sym
        cand = min(where, key=dist)
        if far is None or dist(cand) < dist(far[0]):
            far = (cand, sym)
    # Report the WINNING anchor: rows used to print anchors[0] while the hit
    # came from any anchor, so adjudicators chased the wrong symbol (2026-12-25).
    return (("DRIFTED", far[0], far[1]) if far is not None
            else ("SYMBOL-GONE", 0, anchors[0][0] if anchors else ""))


def _neighbour_lines(lines, i):
    """Adjacent lines eligible to lend an anchor: [(offset, text)]."""
    nbrs = []
    if i > 0 and not (BLOCK_START.match(lines[i - 1]) and BLOCK_START.match(lines[i])):
        nbrs.append((-1, lines[i - 1]))
    # A bullet BELOW always starts a new claim: the citation's own sentence
    # ended. This is the `Export` false drift of 2026-12-09.
    if i + 1 < len(lines) and not BLOCK_START.match(lines[i + 1]):
        nbrs.append((1, lines[i + 1]))
    return nbrs


def _neighbour_search(lines, i, line, full):
    """Anchors to grade against, or None for NO-ANCHOR.

    Own-line anchors win; neighbour anchors are a fallback only
    when the doc line names nothing else (see inline rationale).
    """
    own = anchors_on(line, full)
    # A prose citation usually puts the symbol on the NEXT line — or the
    # previous one when the coordinate ends the sentence and the symbol
    # starts the continuation. Measured 2026-10-19: 73 of 98 previously
    # NO-ANCHOR citations have a backticked symbol on an adjacent line,
    # so refusing to look there left most of the corpus ungraded.
    #
    # The neighbour is only a FALLBACK: own-line anchors are tried first
    # and win, so a line carrying its own symbol can never be re-pointed
    # by something adjacent. Neighbour anchors carry a large distance
    # penalty for the same reason.
    # ...and a neighbour that STARTS A NEW BLOCK is not a neighbour for this
    # purpose: a bullet, heading or table row announces its own claim. The
    # 2026-12-09 false drift on `cli.rs:33` came from exactly this -- the
    # bullet below it began "- `Export` documents ...", so `Export` (real, at
    # :74) was graded against a citation that points at the `db` field (:33).
    # The bullet ABOVE is still a neighbour when this line is its wrapped
    # continuation -- that is the ordinary shape "- `name` ..." / "  at
    # `path:N`.". A bullet above a line that is ITSELF a bullet is a sibling
    # claim and is refused.
    nbrs = _neighbour_lines(lines, i)
    # A neighbour anchor is used ONLY when the doc line carries no other
    # backticked token at all. Without this gate the neighbour recovers
    # the WRONG symbol: `apps/cloud-server/src/main.rs:111` ("the field
    # is `db`") picked up `db_kind` from the next line and was reported
    # SYMBOL-GONE, and `apps/mobile-tauri/src/lib.rs` picked up a fiscal command
    # from the line below. Both citations were exactly right. A line that
    # already names something is its own evidence; only a line that names
    # nothing may borrow from a neighbour.
    rest_of_line = full and line.replace(full, " ")
    has_other_backtick = bool(BACKTICK.search(rest_of_line))
    if not own and (has_other_backtick or not any(anchors_on(nb, full) for _, nb in nbrs)):
        return None
    search = list(own)
    if not own:
        for off, nb in nbrs:
            for sym, dist in anchors_on(nb, full):
                search.append((sym, dist + abs(off) * 100000))
    return search


def grade(root: pathlib.Path, doc: pathlib.Path, verbose=False):
    text = doc.read_text(encoding="utf-8", errors="replace")
    lines = text.split("\n")
    rel = doc.relative_to(root).as_posix()
    results = []
    for i, line in enumerate(lines):
        for m in CITE.finditer(line):
            target, n = m.group(1), int(m.group(2))
            full = m.group(0)
            tp = root / target
            if not tp.is_file():
                continue  # a missing PATH is check-dead-refs.py's job, not ours
            if suppressed(lines, i):
                results.append((rel, i + 1, target, n, "SUPPRESSED", "", full))
                continue
            tlines = tp.read_text(encoding="utf-8", errors="replace").split("\n")
            end = int(m.group(3)) if m.group(3) else n
            if n > len(tlines) or end > len(tlines):
                results.append((rel, i + 1, target, n, "OUT-OF-RANGE", len(tlines), full))
                continue
            search = _neighbour_search(lines, i, line, full)
            if search is None:
                results.append((rel, i + 1, target, n, "NO-ANCHOR", "", full))
                continue
            verdict, hit = _grade_anchors(tlines, search, n)
            if verdict == "DRIFTED" and len(CITE.findall(line)) > 1:
                # The near hit came from a name this same rule REMOVED, i.e. a
                # fragment of another coordinate on the line: `apps/desktop-tauri/src/state.rs`
                # contributed "state" to a citation of the kasirmu-api crate's own lib.rs.
                # An accusation built on a fragment the line does not really offer
                # is not evidence. Grade the citation as unanchored instead.
                lax = anchors_on(line, full, strip_other=False)
                if _grade_anchors(tlines, lax, n)[0] == "OK":
                    verdict, hit = "NO-ANCHOR", 0
            results.append((rel, i + 1, target, n, verdict, hit, full))
    return results


# --- Advisory shorthand grading (2026-12-25, Doc Auditor plan Block 2) ---
# Shorthand pins (`dev-ci.yml:1886`, `commands/data.rs:177`) and comma forms
# comment-citation: allow: illustrative shorthand shapes, not live pins
# (`offline.rs:28,41`) never matched CITE-as-root-path, so ~235 pins were
# invisible. Measured precision of naive grading ~50%; with unique-suffix
# resolution + stamp/history exclusion the STRONG tier was 8/8 on the
# runbook/ARCHITECTURE/agent-gates sample. Symbol rows are advisory only;
# ADV-OOR (unique-resolved past EOF) is exit-affecting, ADV-OOR? is not. Promotion criteria: strong tier >=90% precision on a
# hand-adjudicated sample across two runs AND strong backlog cleared.
ADV_CITE = re.compile(
    r"`([A-Za-z0-9_/.-]+\.(?:rs|ts|tsx|sql|py|mjs|sh|go|css|json|ftl|toml|md|yml|yaml|kts|mts|js|astro)):(\d+(?:-\d+)?(?:,\d+(?:-\d+)?)*)`")
HIST_WORDS = re.compile(
    r"audit stamp|superseded|kept verbatim|now removed|earlier revision|"
    r"had drifted|used to|formerly|deleted|retired|re-pointed|repointed|"
    r"dated pointer correction|stands verbatim|coordinates re-verified|"
    r"deliberately not rewritten|left exactly as written|point-in-time", re.I)
ADV_STOP = frozenset("test check dead required needs actually strict name deploy "
                     "server cloud main grep tail workflow None true false refs heads".split())
_SKIP_DIRS = {".git", "node_modules", "target", "dist", ".next"}

def _file_index(root):
    idx = {}
    for p in root.rglob("*"):
        if any(part in _SKIP_DIRS for part in p.parts):
            continue
        if p.is_file():
            idx.setdefault(p.name, []).append(p)
    return idx

def _ancestor_unique(root, doc_rel, cands):
    """Resolve an ambiguous shorthand pin by citing-doc ancestry.

    Walk the doc's ancestor directories deepest-first, excluding repo
    root; the first ancestor containing any candidate decides -- resolve
    iff exactly one candidate sits under it. Docs under docs/ therefore
    never resolve (no candidate under docs/), refusing desktop/mobile
    twin pins. Never applied to no-candidate pins: external dependency
    paths (tauri-cli-2.11.4/src/mobile/mod.rs) must stay unresolved --
    basename fallback would pin them onto a same-named repo file.
    Simulated at HEAD 2026-12-25: ambiguous 29 -> 17, resolved 12,
    file resolution 12/12 by context, zero new symbol accusations.
    """
    rels = [c.relative_to(root).as_posix() for c in cands]
    parts = doc_rel.split("/")[:-1]
    for depth in range(len(parts), 0, -1):
        anc = "/".join(parts[:depth])
        under = [c for c, r in zip(cands, rels) if r.startswith(anc + "/")]
        if under:
            return under[0] if len(under) == 1 else None
    return None

# Clause-scope anchors (advisory, 2026-12-25 adjudication: 0/12 true).
# Asymmetric: whole-segment anchors may exculpate (any near anchor wins,
# as before), but only clause-local anchors may accuse -- a symbol in the
# next clause/sentence is a different claim. Right side splits on comma;
# left side only on strong delimiters (left commas are mostly appositives;
# colon-left measured unsafe: created a new false strong).
_CLAUSE_LEFT = (r"[.!?]\s+", r";\s*", r"\s--\s", r"\s\u2014\s")
_CLAUSE_RIGHT = (r"[.!?]\s", r";\s", r"\s--\s", r"\s\u2014\s", r",\s")

def _clause_scope(segment, pin):
    ps = segment.find(pin)
    if ps < 0:
        return segment
    pe = ps + len(pin)
    lo = max([0] + [m.end() for pat in _CLAUSE_LEFT
                    for m in re.finditer(pat, segment[:ps])])
    hi = min([len(segment)] + [pe + m.start() for pat in _CLAUSE_RIGHT
                               for m in [re.search(pat, segment[pe:])] if m])
    return segment[lo:hi]

def _advisory_resolve(root, rel, target, index, counts):
    """Resolve a shorthand pin target to (path, ancestor_resolved), or
    (None, False) when it must not be accused (no candidate, or ambiguous
    with no ancestor-unique winner). Mutates counts for the verdict."""
    cands = [c for c in index.get(pathlib.PurePath(target).name, [])
             if c.relative_to(root).as_posix().endswith("/" + target)
             or c.relative_to(root).as_posix() == target]
    if not cands:
        counts["no-candidate"] += 1
        return None, False
    if len(cands) > 1:
        tp = _ancestor_unique(root, rel, cands)
        if tp is None:
            counts["ambiguous"] += 1
            return None, False
        counts["ancestor"] += 1
        return tp, True
    counts["unique"] += 1
    return cands[0], False


def _advisory_grade_parts(nums, tlines, anchors, clause_anchors,
                          ancestor_resolved, rel, docline, pin, trel,
                          rows, counts):
    """Grade every line-number part of one resolved advisory pin,
    appending accusation rows and mutating counts."""
    for part in nums.split(","):
        n = int(part.split("-")[0])
        end = int(part.split("-")[1]) if "-" in part else n
        if n > len(tlines) or end > len(tlines):
            counts["oor"] += 1
            # Ancestor-resolved past-EOF is ADV-OOR? (question
            # tier, never exit-affecting): this population is
            # enriched for dated README count-notes HIST_WORDS
            # misses (desktop README src/lib.rs:845-1340).
            rows.append((rel, docline, pin, trel,
                         "ADV-OOR?" if ancestor_resolved
                         else "ADV-OOR", "", len(tlines)))
            continue
        if anchors and _grade_anchors_named(
                tlines, anchors, n, end, prefix=True)[0] == "OK":
            counts["ok"] += 1
            continue
        if not clause_anchors:
            counts["no-anchor"] += 1
            continue
        verdict, hit, win = _grade_anchors_named(
            tlines, clause_anchors, n, end, prefix=True)
        if verdict == "OK":
            counts["ok"] += 1
        elif verdict == "SYMBOL-GONE":
            counts["gone"] += 1
            rows.append((rel, docline, pin, trel,
                         "ADV-SYMBOL-GONE?", win, 0))
        else:
            dist = (0 if n <= hit <= end
                    else min(abs(hit - n), abs(hit - end)))
            tier = "weak" if dist <= 20 else "strong"
            counts[tier] += 1
            rows.append((rel, docline, pin, trel,
                         "ADV-DRIFTED?-" + tier.upper(),
                         win, hit))


def _advisory_anchors(line, pin_matches, pi, m):
    """(anchors, clause_anchors) for one pin, scoped to the segment
    between the neighbouring pins on the line. Whole-line anchors
    accused exact pins on a sibling pin's symbol (agent-gates:3039,
    2026-12-25 adjudication)."""
    seg_lo = pin_matches[pi - 1].end() if pi else 0
    seg_hi = (pin_matches[pi + 1].start()
              if pi + 1 < len(pin_matches) else len(line))
    segment = line[seg_lo:seg_hi]
    anchors = [(s, d) for s, d in anchors_on(segment, m.group(0))
               if s not in ADV_STOP]
    clause_anchors = [
        (s, d) for s, d in anchors_on(
            _clause_scope(segment, m.group(0)), m.group(0))
        if s not in ADV_STOP]
    return anchors, clause_anchors


def advisory(root, docs):
    """Rows: (rel, docline, pin, resolved_rel, verdict, anchor, nearest)."""
    index = _file_index(root)
    rows, counts = [], {"parsed": 0, "unique": 0, "ancestor": 0, "ambiguous": 0,
                        "no-candidate": 0, "historical": 0, "no-anchor": 0,
                        "strong": 0, "weak": 0, "oor": 0, "gone": 0, "ok": 0}
    cache = {}
    for doc in docs:
        if not doc.is_file():
            continue
        lines = doc.read_text(encoding="utf-8", errors="replace").split("\n")
        rel = doc.relative_to(root).as_posix()
        for i, line in enumerate(lines):
            pin_matches = list(ADV_CITE.finditer(line))
            for pi, m in enumerate(pin_matches):
                target, nums = m.group(1), m.group(2)
                if (root / target).is_file() and "," not in nums:
                    continue  # already graded by the main arm
                counts["parsed"] += 1
                # History wording often sits in the bullet/blockquote head,
                # not on the pin's own line; scan +-2 lines. Patterns require
                # verbatim/superseded wording, never a bare date, so dated
                # but live guidance still accuses (2026-12-25 adjudication).
                hist_ctx = "\n".join(lines[max(0, i - 2):i + 2])
                if suppressed(lines, i) or HIST_WORDS.search(hist_ctx):
                    counts["historical"] += 1
                    continue
                tp, ancestor_resolved = _advisory_resolve(
                    root, rel, target, index, counts)
                if tp is None:
                    continue
                trel = tp.relative_to(root).as_posix()
                if trel not in cache:
                    cache[trel] = tp.read_text(
                        encoding="utf-8", errors="replace").split("\n")
                tlines = cache[trel]
                anchors, clause_anchors = _advisory_anchors(
                    line, pin_matches, pi, m)
                _advisory_grade_parts(
                    nums, tlines, anchors, clause_anchors,
                    ancestor_resolved, rel, i + 1, m.group(0), trel,
                    rows, counts)
    return rows, counts


def _self_test_anchor(root):
    """(ok_line, ok_sym) anchored on a real `pub mod` line, or None."""
    # Synthetic strings only: a self-test must never touch the tree it
    # polices. Each case feeds grade-like logic a known-bad input.
    tmp = root / "crates/kasirmu-core/src/lib.rs"
    if not tmp.is_file():
        print(f"SELF-TEST SKIPPED: fixture {tmp} missing")
        return None
    tlines = tmp.read_text(encoding="utf-8", errors="replace").split("\n")
    # Find a line that really does name a known symbol, so the OK case is
    # anchored on fact rather than on an assumed line number.
    ok_line, ok_sym = None, None
    for idx, l in enumerate(tlines, 1):
        m = re.search(r"^pub mod ([a-z_][a-z0-9_]+);", l)
        if m:
            ok_line, ok_sym = idx, m.group(1)
            break
    if ok_line is None:
        print("SELF-TEST SKIPPED: no `pub mod NAME;` line to anchor on")
        return None
    return ok_line, ok_sym


def _self_test_cases(root, ok_line, ok_sym):
    """Grade the synthetic citation cases. Returns (bad, n_cases)."""
    okc = f"crates/kasirmu-core/src/lib.rs:{ok_line}"
    cases = [
        (f"`crates/kasirmu-core/src/lib.rs:{ok_line}` `{ok_sym}`", "OK"),
        (f"`crates/kasirmu-core/src/lib.rs:{ok_line + 50}` `{ok_sym}`", "DRIFTED"),
        ("`crates/kasirmu-core/src/lib.rs:1` `zz_no_such_symbol_here`", "SYMBOL-GONE"),
        ("`crates/kasirmu-core/src/lib.rs:1`", "NO-ANCHOR"),
        # Bounds need no anchor: past-EOF is certainly wrong.
        (f"`crates/kasirmu-core/src/lib.rs:{ok_line + 500}`", "OUT-OF-RANGE"),
        (f"`crates/kasirmu-core/src/lib.rs:1-{ok_line + 500}`", "OUT-OF-RANGE"),
        # A keyword-only anchor must NOT be graded: `pub mod` is not a symbol.
        (f"`crates/kasirmu-core/src/lib.rs:{ok_line}` `pub mod`", "NO-ANCHOR"),
        # A BARE identifier must NOT anchor. This is the false-OK this tool
        # shipped for one run: prose `attestation` appears early in the file,
        # so a citation naming it on a long line graded "OK" against a line
        # that has nothing to do with it. Backticks only.
        (f"`crates/kasirmu-core/src/lib.rs:{ok_line + 50}` attestation", "NO-ANCHOR"),
        # ADJACENT-LINE anchor, the prose shape: the coordinate ends one line
        # and the symbol starts the next. Must grade OK, not NO-ANCHOR.
        (f"Replaying a refund (`{okc}`):\n`{ok_sym}` is the module that owns it.", "OK"),
        # ...but a neighbour must never OVERRIDE an own-line symbol: this
        # line carries `ok_sym` for a wrong line, and a neighbour naming a
        # symbol that happens to sit at that line must not rescue it.
        (f"`crates/kasirmu-core/src/lib.rs:{ok_line + 50}` `{ok_sym}`\n`{ok_sym}`", "DRIFTED"),
        # A symbol in the NEXT SENTENCE of the same line is a different claim.
        # Borrowing it reported a correct citation as DRIFTED on 2026-12-09
        # comment-citation: allow: deliberate worked example of the DRIFTED class
        # ("at `rekey.rs:590`. `credential-deltas` says ..." -> :690, where the
        # name it grabbed from the second sentence happens to live).
        (f"`crates/kasirmu-core/src/lib.rs:1`. `{ok_sym}` is another claim.",
         "NO-ANCHOR"),
        # A symbol on the NEXT BULLET is a different claim too. This is the other
        # 2026-12-09 false drift: `cli.rs:33` took `Export` from the bullet below
        # and "drifted" to :74, where `Export` really is.
        (f"The coordinate ends here\n  at `crates/kasirmu-core/src/lib.rs:{ok_line + 50}`.\n"
         f"- `{ok_sym}` is the next bullet.", "NO-ANCHOR"),
        # ...but a neighbour that CONTINUES the sentence still anchors, and a
        # same-sentence symbol before a wrapped citation still grades.
        (f"The module that owns it is\n`{ok_sym}`, cited at `crates/kasirmu-core/src/lib.rs:{ok_line}`.", "OK"),
    ]
    bad = 0
    for line, want in cases:
        doc = root / "SELFTEST.md"
        doc.write_text(line + "\n", encoding="utf-8")  # `\n` in a case is a real line break
        try:
            got = grade(root, doc)[0][4]
        finally:
            doc.unlink()
        mark = "ok " if got == want else "BAD"
        if got != want:
            bad += 1
        print(f"  {mark} want={want:<12} got={got:<12}  {line[:60]}")
    return bad, len(cases)


def _self_test_units(root):
    """Advisory tuning + ancestor-unique units. Returns bad count."""
    bad = 0
    # Advisory tuning units (2026-12-25): interval, restricted prefix,
    # clause scope. Synthetic tlines, tree-independent.
    syn = [""] * 60
    syn[49] = "fn env_bool_via() {}"
    syn[29] = "inventory_transaction_id warning env_boolean"
    unit = [
        (_grade_anchors_named(syn, [("env_bool", 0)], 20, 55, prefix=True)[0], "OK"),
        (_grade_anchors_named(syn, [("env_bool", 0)], 20, 40, prefix=True)[0], "DRIFTED"),
        (_grade_anchors_named(syn, [("inventory", 0)], 30, 30, prefix=True)[0], "SYMBOL-GONE"),
        (_grade_anchors_named(syn, [("warn", 0)], 30, 30, prefix=True)[0], "SYMBOL-GONE"),
        ("other_sym" in _clause_scope("`x.rs:10`, then `other_sym`", "`x.rs:10`"), False),
        ("sym_here" in _clause_scope("`sym_here`: `x.rs:10`", "`x.rs:10`"), True),
        ("sym_here" in _clause_scope("`sym_here`, cited at `x.rs:10`", "`x.rs:10`"), True),
        ("other_sym" in _clause_scope("`other_sym`: no hits. Both flows (`x.rs:10` x)", "`x.rs:10`"), False),
    ]
    # Ancestor-unique units (2026-12-25): synthetic paths, no tree.
    class _P:
        def __init__(self, rel): self.rel = rel
        def relative_to(self, root): return pathlib.PurePath(self.rel)
    def _c(*rs): return [_P(r) for r in rs]
    _au = _ancestor_unique
    unit += [
        (_au(root, "crates/foo/README.md",
             _c("crates/foo/src/lib.rs", "crates/bar/src/lib.rs")).rel,
         "crates/foo/src/lib.rs"),
        (_au(root, "crates/foo/README.md",
             _c("crates/foo/src/lib.rs", "crates/foo/tests/lib.rs")), None),
        (_au(root, "docs/operations/x.md",
             _c("apps/a/src/state.rs", "apps/b/src/state.rs")), None),
        (_au(root, "README.md", _c("crates/foo/src/lib.rs")), None),
        (_au(root, "crates/foobar/README.md",
             _c("crates/foo/src/lib.rs", "crates/foobar/src/lib.rs")).rel,
         "crates/foobar/src/lib.rs"),
    ]
    for got_u, want_u in unit:
        if got_u != want_u:
            bad += 1
            print(f"  BAD advisory-unit want={want_u!r} got={got_u!r}")
    return bad


def _advisory_counts_ok(adv_rows, adv_counts, a_rows, a_counts) -> bool:
    """The advisory self-test's verdict over both fixture runs."""
    return (a_counts["ancestor"] == 1
            and a_counts["no-candidate"] == 1
            and any(r[4] == "ADV-OOR?" for r in a_rows)
            and not any(r[4] == "ADV-OOR" for r in a_rows)
            and adv_counts["oor"] >= 1
            and adv_counts["ambiguous"] >= 1
            and adv_counts["historical"] >= 1
            and all("lib.rs" not in r[2] for r in adv_rows)
            and all("2665" not in r[2] for r in adv_rows))


def _self_test_advisory(root):
    """Advisory-arm integration cases. Returns bad count."""
    bad = 0
    # Advisory arm: ambiguous basename must never be accused; a unique
    # shorthand drift is reported but cannot change the exit code.
    doc = root / "SELFTEST.md"
    doc.write_text("`dev-ci.yml:999999` `northflank`\n\n\n"
                   "`lib.rs:1` `desktop_link`\n"
                   "`dev-ci.yml:1` `northflank`\n"
                   # Segment scoping: the second pin's segment must not
                   # borrow the first pin's anchor, and vice versa.
                   "`check.sh:1` `zz_no_such_symbol_here` then "
                   "`dev-ci.yml:2665` `northflank-deploy`\n"
                   # History wording in the block head suppresses.
                   "Dated pointer correction, stamp stands verbatim:\n"
                   "`dev-ci.yml:1` `northflank`\n", encoding="utf-8")
    try:
        adv_rows, adv_counts = advisory(root, [doc])
    finally:
        doc.unlink()
    # Ancestor integration: ambiguous pin in a per-crate doc resolves
    # via ancestry; past-EOF ancestor row is ADV-OOR? not ADV-OOR;
    # external no-candidate pin never ancestor-resolves.
    adoc = root / "crates" / "kasirmu-core" / "SELFTEST-ADV.md"
    adoc.write_text("`lib.rs:999999` `zz_anchor`\n\n\n"
                    "`tauri-cli-2.11.4/src/mobile/mod.rs:343` `zz_anchor`\n",
                    encoding="utf-8")
    try:
        a_rows, a_counts = advisory(root, [adoc])
    finally:
        adoc.unlink()
    adv_ok = _advisory_counts_ok(adv_rows, adv_counts, a_rows, a_counts)
    print(f"  {'ok ' if adv_ok else 'BAD'} advisory ambiguous-not-accused counts={adv_counts}")
    if not adv_ok:
        bad += 1
    return bad


def _self_test(root) -> int:
    anchor = _self_test_anchor(root)
    if anchor is None:
        return 2
    ok_line, ok_sym = anchor
    bad, n_cases = _self_test_cases(root, ok_line, ok_sym)
    bad += _self_test_units(root)
    bad += _self_test_advisory(root)
    print(f"SELF-TEST {'OK' if bad == 0 else 'FAILED'} ({n_cases + 1} cases, no tracked file touched)")
    return 0 if bad == 0 else 1


def _grade_docs(root, docs, verbose, list_no_anchor):
    """(counts, findings) grading every live doc."""
    counts = {"OK": 0, "DRIFTED": 0, "SYMBOL-GONE": 0, "NO-ANCHOR": 0, "SUPPRESSED": 0,
              "OUT-OF-RANGE": 0}
    findings = []
    for doc in docs:
        if not doc.is_file():
            continue
        for row in grade(root, doc, verbose):
            counts[row[4]] = counts.get(row[4], 0) + 1
            if row[4] in ("DRIFTED", "SYMBOL-GONE", "OUT-OF-RANGE"):
                findings.append(row)
            if list_no_anchor and row[4] == "NO-ANCHOR":
                findings.append(row)

    return counts, findings


def _print_summary(docs, counts, adv_rows, adv_counts, list_advisory, verbose):
    graded = counts["OK"] + counts["DRIFTED"] + counts["SYMBOL-GONE"] + counts["OUT-OF-RANGE"]
    print(f"check-cite-lines: {len(docs)} live doc(s), {sum(counts.values())} citation(s)")
    print(f"  graded      : {graded}")
    print(f"    OK        : {counts['OK']}")
    print(f"    DRIFTED   : {counts['DRIFTED']}   <- right file, wrong line")
    print(f"    SYMBOL-GONE: {counts['SYMBOL-GONE']}")
    print(f"    OUT-OF-RANGE: {counts['OUT-OF-RANGE']}  <- past EOF, anchor or not")
    # TWO DIFFERENT THINGS, and summing them was a reporting error measured 2026-10-25
    # (round 183). NO-ANCHOR is a GAP: the doc line names no backticked symbol, so this
    # tool cannot grade it and a reader should treat the number as a floor. SUPPRESSED is
    # a DECISION: the author wrote `dead-ref: ok:` on the line (or the one above), so the
    # citation is deliberately historical and needs no grading. Adding them printed 72 as
    # though all of it were ungraded, and --list-no-anchor could then never list the
    # suppressed half, because the loop only appends NO-ANCHOR rows. A reader trying to
    # work through the gap was handed a number it could not enumerate.
    print(f"  NOT graded  : {counts['NO-ANCHOR']}  (no symbol on the doc line; not a pass)")
    print(f"  suppressed  : {counts['SUPPRESSED']}  (explicit `dead-ref: ok:` -- a decision, not a gap)")
    print(f"  advisory    : parsed {adv_counts['parsed']} unique {adv_counts['unique']} ancestor "
          f"{adv_counts['ancestor']} ambiguous "
          f"{adv_counts['ambiguous']} no-candidate {adv_counts['no-candidate']} historical "
          f"{adv_counts['historical']} no-anchor {adv_counts['no-anchor']} ok {adv_counts['ok']} | "
          f"ADV-DRIFTED? strong {adv_counts['strong']} weak {adv_counts['weak']} ADV-OOR {adv_counts['oor']} "
          f"ADV-SYMBOL-GONE? {adv_counts['gone']} (symbol arm not graded; ADV-OOR is exit-affecting)")
    if list_advisory or verbose:
        for rel, dl, pin, trel, verdict, anchor, hit in adv_rows:
            print(f"  {rel}:{dl}  {pin}  -> {trel}  {verdict} anchor={anchor} nearest :{hit}")



def _report_results(findings, adv_oor, counts, list_no_anchor) -> int:
    if adv_oor:
        print("")
        for rel, dl, pin, trel, _verdict, _anchor, hit in adv_oor:
            print(f"  {rel}:{dl}  {pin}  -> {trel}  ADV-OOR (past EOF, {hit} lines)")
        print("DRIFT: shorthand pin past EOF; re-derive or suppress with `dead-ref: ok:`.")
        return 1
    if findings:
        print("")
        for rel, dl, target, _n, verdict, hit, full in findings:
            if verdict == "DRIFTED":
                print(f"  {rel}:{dl}  {full}  {target} -> actually :{hit}")
            elif verdict == "OUT-OF-RANGE":
                print(f"  {rel}:{dl}  {full}  {target} has {hit} lines")
            elif verdict == "NO-ANCHOR":
                print(f"  {rel}:{dl}  {full}  no symbol on the doc line")
            else:
                print(f"  {rel}:{dl}  {full}  symbol absent from {target}")
        print("")
        if list_no_anchor:
            # A listing is a query, not a verdict: NO-ANCHOR rows are not failures.
            print(f"LISTED {len(findings)} citation(s); NO-ANCHOR is a gap, not a pass.")
            return 0
        print("DRIFT: re-derive with grep -n '\\bfn <name>\\b' <file>, or add")
        print("`dead-ref: ok:` when the citation is deliberately historical.")
        return 1
    print("")
    print("OK: no graded citation is on the wrong line.")
    print(f"    UNGRADED: {counts['NO-ANCHOR']} citation(s) name no backticked symbol and cannot be")
    print("    checked by this tool. Read this as a floor, not a certificate.")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--file", help="grade one doc instead of the live set")
    ap.add_argument("--verbose", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--list-advisory", action="store_true",
                    help="list advisory shorthand-pin rows (never affects exit)")
    ap.add_argument(
        "--list-no-anchor",
        action="store_true",
        help="list the citations no symbol anchors (read-only; they are NOT a pass)",
    )
    args = ap.parse_args()

    root = repo_root()

    if args.self_test:
        return _self_test(root)

    docs = [root / args.file] if args.file else live_docs(root)
    counts, findings = _grade_docs(root, docs, args.verbose, args.list_no_anchor)
    adv_rows, adv_counts = advisory(root, docs)
    _print_summary(docs, counts, adv_rows, adv_counts,
                   args.list_advisory, args.verbose)
    adv_oor = [r for r in adv_rows if r[4] == "ADV-OOR"]
    return _report_results(findings, adv_oor, counts, args.list_no_anchor)


if __name__ == "__main__":
    sys.exit(main())
