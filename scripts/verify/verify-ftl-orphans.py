#!/usr/bin/env python3
"""Gate Fluent keys that nothing references -- the direction nobody checks.

`verify-bundle-parity.py` walks eight reference surfaces and fails when code names a key that
resolves in neither locale. The opposite question has no gate at all: a key sitting in a
bundle with no code that reads it. That asymmetry is not academic. Two cases surfaced while
this was being written:

  - `topology-shortcuts-*`: 18 keys in multi-location.ftl. The only places the names appear are
    test fixtures that enumerate expected bundle contents, and a comment in
    popoverSurfaceCompliance.test.tsx:54 recording that "topology-shortcuts-popover [was]
    removed with the shortcuts feature". The feature is gone; the copy stayed.
  - `warehouse-col-*` / `warehouse-stat-*` / `warehouse-stock-*`: ~23 keys with zero matches
    anywhere in the repository, tests included.

Blocking on the whole-tree count would be wrong, because detection is genuinely imperfect:
template composition (`analytics-month-${m}`) means a family can be live from a single
dynamic hit, and a naive name-grep reports 296 candidates where maybe 50 are real. A gate
that arrives needing a 93-entry allowlist is a backlog wearing a gate's clothes.

So this gates the two things a COMMIT can be held to, both cheap and both precise:

  1. a key the commit ADDS must be referenced -- no new orphans;
  2. a reference the commit REMOVES must not leave a key stranded -- which is exactly how
     the topology-shortcuts debt happened, and the case that would otherwise be invisible.

The tree the commit is held to is the INDEX, not the working copy. `--staged-only` reads its
diff AND its reference side from one snapshot (`SNAPSHOT`), because a diff taken from the
index and checked against references read from disk is a claim about a commit nobody
assembled: a half-staged change used to be graded against a tree the commit does not contain,
in BOTH directions (2026-12-10, rungs 6-7 of the shell ladder). `--range BASE..HEAD` runs the
same two rules over a revision range and reads the reference side from the range's head, so a
CI job can hold a pull request to a rule that until then ran only on a developer's own clone,
behind an opt-in hook.

`--census` reports the whole-tree picture informationally so existing debt stays visible
without blocking unrelated work, and `--self-test` proves both directions can actually fail.
Both read the working tree: the census asks about the tree as it stands, and the self-test's
directions need keys known to be live in this checkout.

Three exit codes, and the gap between them is the whole contract: 0 means this run checked
what it was pointed at and found nothing, 1 means it reached a verdict and the verdict is
`FAIL: N orphan problem(s)`, and 2 means it checked nothing at all -- no ROOT to read, no
index to diff, a file that would not open, or a snapshot git could not list. That last case is
why a lock collision on a busy tree must never leave a 1 behind: the code that means
"somebody's keys are orphaned" cannot also be the code that means "a writer held the file for
one millisecond". See `_read()`.
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LOCALES = ROOT / "shared-ui" / "locales"
ALLOWLIST_PATH = ROOT / "scripts" / "ftl-orphan-allowlist.json"

KEY_DECL = re.compile(r"^([A-Za-z0-9][A-Za-z0-9._-]*)\s*=", re.M)
#: Reference surfaces for the LIVE question ("does production code read this key?").
#: `__tests__` is deliberately excluded HERE and only here: a key that only a test names
#: cannot render for a user, so it is not a reference for the blocking check at
#: `check_staged()`, which exists to stop a commit from shipping an unread message.
UI_EXCLUDES = ("__tests__", "dev-mock", "/locales/")

#: Reference surfaces for the CENSUS question ("would deleting this key break anything?").
#: Strictly wider than `UI_EXCLUDES`: tests are re-admitted because a key a test pins is
#: load-bearing even though no production file reads it. Measured 2026-10-26 -- the census
#: listed 175 candidates and a deletion driven by that list broke 2 i18n tests, because
#: `i18nBundle.test.tsx` is the only place `sales-history-status-cancelled` appears anywhere
#: in the tree. The two questions were sharing one exclusion list, which is what made a
#: "nobody reads this" answer read like "nothing depends on this".
#:
#: `dev-mock` and the bundles stay excluded for both: a mock's copy is a stand-in that must
#: disappear with the real screen, and a bundle declaring a key is never a reference to it.
UI_EXCLUDES_CENSUS = ("dev-mock", "/locales/")


#: True only for --census, the advisory mode, which names an unreadable file and carries on.
#: The two hard-gate modes leave this False and raise instead. Set once in main().
_REPORT_UNREADABLE = False

#: Paths that existed in the glob and then would not open, in the order they failed. Only
#: --census populates it; a hard mode raises on the first one and never reaches the list.
UNREADABLE: list[str] = []


class UnreadableSource(Exception):
    """A file this gate needs would not open.

    Raised by `_read()` in `--self-test` and `--staged-only` only. Those two are the modes
    a reader trusts to have CHECKED something -- `--staged-only` is pre-commit step 7 and
    `--self-test` blocks CI -- and an unknown corpus is not a clean one. The handler is
    `main()`'s single `except`, so the gate keeps one voice: one `error:` sentence on stderr
    naming the path, exit 2, no Traceback.

    The name and the shape are the house law, not an invention: `verify-scoped-reads.py`
    (`AllowlistUnreadable` / `AllowlistUndecodable`, `dd4888194`) already keeps one class and
    one handler for "the bytes would not arrive", and `coverage_top.py` (`dfb3e10e9`) already
    names one UNREADABLE line and carries on. `hollow_root_reason()` deliberately does NOT
    cover this and is not widened to try: the directory exists, the bundles exist, and the
    `open()` is what fails this instant because another session is writing the file. The
    finding at docs/records/audit-open-findings.md (2026-09-13 19:45) is precisely that
    `exists` cannot see it.

    Not retried. This gate never writes, so it has nothing to negotiate with a writer, and the
    pre-commit budget for all seven steps is under a second; a denial is settled by a re-run,
    not by a sleep inside someone's commit.
    """


class SnapshotUnreadable(Exception):
    """A git snapshot this gate grades could not be listed or read.

    The second refusal class, and it is separate from `UnreadableSource` on purpose: that
    one is a race with a writer on a file the tree owns, while this one is a checkout
    problem -- no git on PATH, no repository at ROOT, or a revision that does not resolve.
    Both end at `main()` as exit 2 and never as the 1 a verdict costs, because what they
    deny is the same: no snapshot, therefore no scope, therefore no finding.

    The message carried is the noun phrase `main()` prints after "cannot run <mode> here:".
    """


def _rel(path: Path, base: Path = ROOT) -> str:
    """The ROOT-relative posix path, for a message a reader can cd to.

    r223: base is the r166 seam -- under a fixture root the message names a
    fixture path.
    """
    try:
        return path.relative_to(base).as_posix()
    except ValueError:
        return path.as_posix()


def _read(path: Path, errors: str = "replace", base: Path = ROOT) -> str:
    """One file's text. A read that fails is never allowed to reach an exit code.

    Before this, every content read in the file was a bare `read_text`, and on a tree where
    several sessions write `.ftl` continuously the open raises `PermissionError` for the
    microsecond a writer holds the file. Unhandled, that left the process at exit 1 with one
    Traceback and no `FAIL: N orphan problem(s)` line -- this file's failure code for a real
    orphan verdict, spent on a lock collision, and read downstream as a claim about somebody's
    keys. Measured on the real tree against `shared-ui/locales/kds.ftl`; recorded 2026-09-13 at
    19:45.

    The mode decides what a failed read means, and `main()` sets that once:

      * `--self-test` / `--staged-only` (`_REPORT_UNREADABLE` False) -- raise
        `UnreadableSource`. Both feed a hard gate step, and a corpus with a hole in it is not
        a corpus; `main()` answers with `_refusal()`, which exits 2 -- the same code a hollow
        ROOT or an unreadable index already costs, and never the 1 a verdict costs.
      * `--census` (`_REPORT_UNREADABLE` True, advisory, reported and never blocking) --
        record the path, hand back the empty string, finish the run, and let `_report_unreadable()`
        name the gap ABOVE the numbers it qualifies.

    Only `OSError` is caught, and only around the open, so a missing directory stays
    `hollow_root_reason()'s` case. A decode error cannot reach here for a bundle: the
    default `errors="replace"` is what it always was, which makes a non-UTF-8 `.ftl` a
    content question rather than a crash, and the one caller that keeps strict decoding
    (`load_allowlist()`) keeps raising what it always raised. `FileNotFoundError` IS an
    `OSError`: a bundle deleted between the glob and the read is the same race wearing a
    different name, and it gets the same sentence.
    """
    try:
        return path.read_text(encoding="utf-8", errors=errors)
    except OSError as exc:
        where = f"`{_rel(path, base)}` ({type(exc).__name__}: {exc.strerror or exc})"
        if where not in UNREADABLE:
            UNREADABLE.append(where)
        if not _REPORT_UNREADABLE:
            raise UnreadableSource(where) from None
        return ""


def _refusal(mode: str, base: Path = ROOT) -> int:
    """Exit 2 for a hard mode whose corpus would not open -- the hollow-ROOT voice, reused.

    `census()` and `self_test()` already print `error: cannot run <mode> here: <what>
    (looked under ROOT=...); nothing was <verb>ed, so this refusal is not an orphan verdict.`
    for a tree they cannot see. This is the same sentence for a tree they can see but cannot
    read, because what it denies is the same: no number, and therefore no finding. One line
    per path that failed, which in a strict mode is the one that stopped the run.
    """
    for line in UNREADABLE or [f"{mode} scope"]:
        print(f"error: cannot run {mode} here: {line} -- the file would not open, so the keys it "
              f"declares and any reference it holds are unknown to this run (looked under "
              f"ROOT={base}). Nothing was checked, so this refusal is not an orphan verdict -- a "
              f"file that will not open is usually another session mid-write, and a busy file is "
              f"not evidence about anybody's keys. Re-run it once the writer is done.",
              file=sys.stderr)
    return 2


def _report_unreadable() -> None:
    """Name what --census could not read, before the numbers that are short because of it.

    The report is why census does not raise: a whole-tree census is a trend line, not a gate,
    and one locked bundle out of 52 is worth a line rather than a lost report. The line says
    which way the number is wrong -- a bundle that did not arrive contributes no declared keys
    and no intra-bundle references, and a `.tsx` that did not arrive contributes no
    references -- so the census can read both short and over-long because of it.
    """
    if not UNREADABLE:
        return
    print(f"UNREADABLE: {len(UNREADABLE)} file(s) in scope would not open, so the counts below "
          f"are not the whole tree:")
    for line in UNREADABLE:
        print(f"  UNREADABLE: {line} -- a file that exists and would not open this instant, "
              f"usually another session mid-write. Not an orphan finding, not a verdict on "
              f"anybody's keys; the keys it declares are missing from the count and any "
              f"reference it holds was not seen, so this census is short and may over-report "
              f"candidates. Re-run when the tree is quiet.")


#: The snapshot this run GRADES. None reads the working tree, which is right for the two
#: modes that ask about the tree as it stands: `--census` (a trend line) and `--self-test`
#: (whose directions need keys known to be live here). `("index", ":0")` grades what a
#: commit would contain, which is exactly what the pre-commit step is asked, and
#: `("range", <sha>)` grades one revision, which is the CI backstop for that step.
#: Set once, in the mode function that owns it; read only through `_source_files()`.
SNAPSHOT: tuple[str, str] | None = None


def _snapshot_paths(prefixes: tuple[str, ...], base: Path = ROOT) -> list[str]:
    """Every path under `prefixes` in SNAPSHOT, sorted by path.

    Raises `SnapshotUnreadable` rather than returning an empty list when git refuses.
    The distinction is this file's oldest rule: an unreadable scope is not an empty one,
    and git reports a usage or repository error on stderr while writing nothing to stdout,
    so the empty list a bare `.stdout` would hand back is indistinguishable from a
    snapshot that genuinely holds no such path.
    """
    kind, rev = SNAPSHOT  # type: ignore[misc]
    if kind == "index":
        cmd = ["git", "ls-files", "-z", "--", *prefixes]
    else:
        cmd = ["git", "ls-tree", "-r", "-z", "--name-only", rev, "--", *prefixes]
    try:
        proc = subprocess.run(cmd, capture_output=True, cwd=base, check=True)
    except Exception as exc:
        raise SnapshotUnreadable(
            f"the {kind} snapshot could not be listed (`{' '.join(cmd)}`): {exc}") from None
    return sorted(p.decode("utf-8", "replace") for p in proc.stdout.split(b"\0") if p)


def _snapshot_texts(rels: list[str], base: Path = ROOT) -> dict[str, str]:
    """{path: text} for `rels`, read from SNAPSHOT in ONE `git cat-file --batch`.

    One process, not one per file: the reference surface is ~700 files under `ui/src`,
    and the deployed pre-commit budget for all nine steps is under a second. A path git
    answers `missing` for is simply absent from the mapping -- the caller decides whether
    absence is a finding or just no allowlist. Raises `SnapshotUnreadable` when the batch
    itself fails; that is the same refusal as an unlistable snapshot.
    """
    kind, rev = SNAPSHOT  # type: ignore[misc]
    if not rels:
        return {}
    objects = [f"{rev}:{rel}" if kind == "range" else f":{rel}" for rel in rels]
    try:
        proc = subprocess.run(["git", "cat-file", "--batch"],
                              input=("\n".join(objects) + "\n").encode("utf-8"),
                              capture_output=True, cwd=base, check=True)
    except Exception as exc:
        raise SnapshotUnreadable(
            f"the {kind} snapshot could not be read (`git cat-file --batch`): {exc}") from None
    data = proc.stdout
    out: dict[str, str] = {}
    pos = 0
    # Keyed by the CALLER's path, not by the object string: the two differ for the index
    # form (":path" vs "path") and every caller asks for the plain path back.
    for rel, obj in zip(rels, objects):
        nl = data.find(b"\n", pos)
        if nl < 0:
            break
        fields = data[pos:nl].decode("utf-8", "replace").split()
        pos = nl + 1
        if len(fields) != 3 or fields[1] != "blob":
            continue  # `<object> missing`, or a header git would not have written
        size = int(fields[2])
        out[rel] = data[pos:pos + size].decode("utf-8", "replace")
        pos += size + 1  # git writes one newline after the payload
    return out


def _source_files(kind: str, base: Path = ROOT) -> list[tuple[str, str]]:
    """[(ROOT-relative path, text)] for one reference surface, from the graded snapshot.

    `kind` is "locales" (`shared-ui/locales/*.ftl`) or "ui" (`ui/src/**/*.ts*`; the caller
    applies UI_EXCLUDES). With `SNAPSHOT is None` this globs the working tree, which is what
    every caller expected before the snapshot existed; otherwise it reads the index or one
    revision, so the gate's DIFF and its REFERENCES describe the same tree. That identity is
    the entire fix -- see the module docstring.

    The working-tree arm keeps its own order (`sorted()` on the path, matching the old
    `sorted(locales.glob(...))`) and the snapshot arm sorts the same way, so
    `declared_keys()`'s first-wins owner map does not flip between modes.
    """
    if SNAPSHOT is None:
        if kind == "locales":
            paths = sorted((base / "shared-ui" / "locales").glob("*.ftl"))
        else:
            paths = sorted(base.glob("ui/src/**/*.ts*"))
        return [(_rel(p, base), _read(p, base=base)) for p in paths]
    if kind == "locales":
        prefixes, keep = ("shared-ui/locales",), lambda rel: rel.endswith(".ftl")
    else:
        # The glob is `*.ts*`, so this is a name ending in ".ts" plus anything -- .ts,
        # .tsx, .d.ts -- and not a directory named like one.
        prefixes, keep = ("ui/src",), lambda rel: re.search(r"\.ts[^/]*$", rel) is not None
    texts = _snapshot_texts([rel for rel in _snapshot_paths(prefixes, base) if keep(rel)], base)
    return [(rel, texts[rel]) for rel in sorted(texts)]


def declared_keys(base: Path = ROOT) -> dict[str, str]:
    """{key: declaring file} across the English bundles, from the graded snapshot."""
    out: dict[str, str] = {}
    for rel, text in _source_files("locales", base):
        if rel.endswith(".id.ftl"):
            continue
        for m in KEY_DECL.finditer(text):
            out.setdefault(m.group(1), Path(rel).name)
    return out


def ui_blob(census: bool = False, base: Path = ROOT) -> str:
    """UI source, minus the surfaces that are never a reference to a live key.

    `census=True` re-admits `__tests__`; see `UI_EXCLUDES_CENSUS` for the measurement that
    forced the split. The blocking check keeps the narrow surface on purpose: a key named
    only by a test does not render for a user, and `check_staged()` is asked whether this
    commit ships a message nobody reads. The census is asked a different question -- whether
    deleting a key would break something -- and a pinned test is something.
    """
    excludes = UI_EXCLUDES_CENSUS if census else UI_EXCLUDES
    parts = []
    for rel, text in _source_files("ui", base):
        if any(x in rel for x in excludes):
            continue
        parts.append(text)
    return "\n".join(parts)


def intra_bundle_refs(names: set[str], base: Path = ROOT) -> set[str]:
    """Keys referenced by OTHER messages, terms, or attributes in any .ftl file.

    All 25 domain files concatenate into one bundle per locale, so a key declared in one
    file may be consumed from another; scanning only the declaring file would call that an
    orphan. The declaration line itself is stripped before the search so a key does not
    count as referencing itself.
    """
    joined = "\n".join(text for _, text in _source_files("locales", base))
    hits: set[str] = set()
    for name in names:
        stripped = re.sub(r"^" + re.escape(name) + r"\s*=.*$", "", joined, flags=re.M)
        if name in stripped:
            hits.add(name)
    return hits


def composed_prefixes(source: str) -> set[str]:
    """Static heads of template literals and concatenations that build key names.

    Trailing separators are stripped deliberately. The capturing class includes '-', so
    `analytics-month-${m}` yields 'analytics-month-'; testing startswith(p + "-") against
    that looks for 'analytics-month--' and never matches, which silently disabled the rescue
    for exactly the common dash-terminated case and inflated the census from ~50 real
    candidates to 295. Normalising here keeps the caller's comparison honest.
    """
    prefixes: set[str] = set()
    for m in re.finditer(r"[`'\"]([A-Za-z0-9][A-Za-z0-9._-]{2,})-?\$\{", source):
        prefixes.add(m.group(1).rstrip("-"))
    for m in re.finditer(r"['\"]([A-Za-z0-9][A-Za-z0-9._-]{2,}-)['\"]\s*\+", source):
        prefixes.add(m.group(1).rstrip("-"))
    return prefixes


#: One character of key context on each side -- the definition of a whole-token key match.
#: A key is a Fluent message id, `[A-Za-z0-9._-]+`, so a neighbour drawn from the same class
#: means the hit is part of a LONGER identifier and not a reference.
KEY_TOKEN = re.compile(r"(?<![A-Za-z0-9._-])([A-Za-z0-9][A-Za-z0-9._-]*)(?![A-Za-z0-9._-])")


def source_tokens(source: str) -> set[str]:
    """Every whole identifier-shaped token in `source`, in ONE pass.

    This replaces a per-name `re.search`, which was the same predicate at O(keys x source):
    on the real tree that is 5,800 candidates against an 800 KB blob and it did not finish
    inside two minutes. Tokenising once and intersecting is linear in the source and exact.

    The boundary is the whole point. A bare substring test called `warehouse-location` live
    because `stock-route-warehouse-location` -- a Rust fixture id in kasirmu-bridge's
    pos_tests -- contains it. That is not a consumer: no code spells
    `getString('warehouse-location')`, and deleting the message broke nothing.
    """
    return set(KEY_TOKEN.findall(source))


def referenced(names: set[str], census: bool = False, base: Path = ROOT) -> set[str]:
    """Names that have some plausible reference: literal, intra-bundle, or composed."""
    source = ui_blob(census=census, base=base)
    tokens = source_tokens(source)
    live = names & tokens
    live |= intra_bundle_refs(names, base=base)
    prefixes = composed_prefixes(source)
    live |= {n for n in names if any(n == p or n.startswith(p + "-") for p in prefixes)}
    return live


def _git_diff(cmd: list[str], base: Path, what: str) -> str | None:
    """One `git diff` invocation, or None when git could not produce it.

    None is a REFUSAL condition, not an empty set. `git diff` reports a usage or repository
    error on stderr and writes NOTHING to stdout, so returning `.stdout` alone -- the shape
    this gate had, with no `check=` and `returncode` never read -- made "the snapshot could
    not be read" and "the snapshot holds nothing under ui/src" byte-identical to the caller,
    which then printed a clean verdict over the empty string. This is the law this repo
    already states at scripts/verify/verify-migration-column-types.py:204-222.
    """
    try:
        proc = subprocess.run(
            cmd, capture_output=True, text=True, encoding="utf-8", errors="replace",
            cwd=base, check=True)
    except Exception as exc:  # no git on PATH, no repository at ROOT, or a non-zero exit
        # The words below are git's own, quoted from its stderr -- a complaint about the
        # command or the checkout, not this gate's verdict on anyone's keys.
        print(f"error: cannot read {what} (`{' '.join(cmd)}` in {base}): {exc}",
              file=sys.stderr)
        raw = getattr(exc, "stderr", "") or ""
        if isinstance(raw, bytes):
            raw = raw.decode("utf-8", errors="replace")
        for line in str(raw).splitlines()[:3]:
            print(f"  git: {line}", file=sys.stderr)
        return None
    return proc.stdout


def staged_diff(base: Path = ROOT) -> str | None:
    """The staged diff under the bundles and ui/src, or None when git could not produce one."""
    return _git_diff(["git", "diff", "--cached", "-U0", "--", "shared-ui/locales", "ui/src"],
                     base, "the staged diff")


def range_diff(rng: str, base: Path = ROOT) -> str | None:
    """The diff of a revision range, or None when git could not produce one."""
    return _git_diff(["git", "diff", "-U0", rng, "--", "shared-ui/locales", "ui/src"],
                     base, f"the diff for {rng}")


def changes_from_diff(diff: str) -> tuple[set[str], set[str], set[str]]:
    """(keys added to an English bundle, keys added to an Indonesian bundle, key names
    removed from code) as seen in one diff.

    English and Indonesian additions are tracked separately because they fail differently: an
    English-only key is an orphan candidate if nothing reads it, while an Indonesian-only key is
    a one-sided translation that renders raw to English users. Collapsing them into one set, as
    the first version did, cannot express the second check at all.
    """
    added_en: set[str] = set()
    added_id: set[str] = set()
    removed_refs: set[str] = set()
    cur = ""
    for line in diff.splitlines():
        if line.startswith("+++ b/"):
            cur = line[6:].strip()
            continue
        if not cur:
            continue
        is_bundle = cur.endswith(".ftl") and "/locales/" in cur
        is_id_bundle = is_bundle and cur.endswith(".id.ftl")
        is_code = cur.startswith("ui/src") and not is_bundle
        if line.startswith("+") and not line.startswith("+++") and is_bundle:
            for m in KEY_DECL.finditer(line[1:]):
                (added_id if is_id_bundle else added_en).add(m.group(1))
        if line.startswith("-") and not line.startswith("---") and is_code:
            # A removed code line may have been the only reference to a key.
            for m in re.finditer(r"['\"`]([A-Za-z0-9][A-Za-z0-9._-]{3,})['\"`]", line[1:]):
                removed_refs.add(m.group(1))
    return added_en, added_id, removed_refs


def load_allowlist(base: Path = ROOT) -> dict:
    """The allowlist, or nothing at all when it would not open.

    Read through the same `_read()` as every other file here, because it has the same
    exposure and the same two consumers: an allowlist that will not OPEN under
    `--staged-only` must not cost an exit 1, and it is no verdict either way. In `--census`
    the `{}` it falls back to is not a silent empty allowlist -- `_read()` has already named
    the path, so the sheet carries the gap beside the number. `errors="strict"` keeps this
    file decoding exactly what it always decoded; only the open is guarded. A file that IS
    readable but is not valid JSON still raises, unchanged -- a defect in a committed file
    is not a race with a writer, and it is not this gate's sentence to soften.
    """
    allowlist_rel = "scripts/ftl-orphan-allowlist.json"
    if SNAPSHOT is not None:
        # The commit's allowlist governs the commit's keys: a staged entry counts, an
        # unstaged one does not, and a path the snapshot does not hold falls back to the
        # empty sheet a missing file always produced.
        return json.loads(_snapshot_texts([allowlist_rel], base).get(allowlist_rel) or "{}")
    allowlist_path = base / allowlist_rel
    if not allowlist_path.exists():
        return {}
    before = len(UNREADABLE)
    text = _read(allowlist_path, errors="strict", base=base)
    if len(UNREADABLE) > before:
        return {}
    return json.loads(text)


def bundle_keys(suffix: str, base: Path = ROOT) -> set[str]:
    """Every key declared across one locale's whole set of domain files.

    Global rather than per-file on purpose: all 25 domain files are concatenated into one
    bundle per locale at load time (see scan-locale-crossings.py), so a key declared in
    sales.id.ftl is satisfied by a definition in ANY English domain file. Pairing files
    strictly would report crossings as one-sided when the runtime resolves them fine.
    """
    names: set[str] = set()
    for rel, text in _source_files("locales", base):
        is_id = rel.endswith(".id.ftl")
        if (suffix == "id") != is_id:
            continue
        for m in KEY_DECL.finditer(text):
            names.add(m.group(1))
    return names


def id_only_keys(base: Path = ROOT) -> set[str]:
    """Keys in the Indonesian bundle with no English definition anywhere.

    Reported as cleanup debt, NOT gated. An earlier version of this file claimed a reference
    resolving in Indonesian but not English was invisible to every gate, on the reasoning that
    i18nBundle.test.tsx:450 checks only EN->ID and --full-census is described as failing on
    keys resolving in NEITHER locale. That claim was tested and is false: verify-bundle-parity.py
    reports "missing in en .ftl only" and does so at getString, <Localized id> and i18nKey sites
    alike. Its summary wording is what misled -- the behaviour checks each locale separately.

    Checking at the reference is also strictly better than the key-set symmetry check proposed
    there: it flags only one-sided keys that would actually render a raw identifier to a user,
    and stays quiet about the 75 unreferenced dead translations that are untidy but harmless.
    """
    return bundle_keys("id", base=base) - bundle_keys("en", base=base)


def hollow_root_reason(base: Path = ROOT) -> str | None:
    """Say why ROOT is not a checkout of this project, or None when it plainly is.

    `--census` derives every number it prints from `Path.glob`, which yields nothing rather than
    raising when the directory it points at does not exist: `declared_keys()`, `bundle_keys()` and
    `intra_bundle_refs()` all glob `LOCALES`, and `ui_blob()` globs `ROOT/ui/src`. Under a ROOT that
    resolves outside any checkout -- this file copied two levels under a temp dir, or a working
    directory that is not a repository -- all four returned empty, every set subtracted from every
    other set cleanly, and the gate printed `info[census]: 0 declared en keys, 0 referenced, 0
    candidates` at exit 0: a clean-looking orphan sheet over nothing.

    A zero key count is NOT the signal. A repository where every declared key is genuinely
    referenced legitimately reports 0 candidates, and refusing on that would reject a real result.
    The load-bearing shape is the one `staged_diff()` already uses: a named path this gate REQUIRES
    is missing. In a checkout of this project `shared-ui/locales` is a directory holding the `.ftl`
    bundles, so a tree without that surface is not this project and holds no orphan verdict either
    way. Same reasoning `verify-no-hardcoded-money-format.py` recorded at 13:51, where `scanned ==
    0` in its starve check is an unobservable disjunct: a census that declared zero files is not a
    census of zero orphans.
    """
    locales_dir = base / "shared-ui" / "locales"
    if not locales_dir.is_dir():
        return "the required directory `shared-ui/locales` is missing"
    if not any(locales_dir.glob("*.ftl")):
        return "`shared-ui/locales` holds no `.ftl` bundle"
    return None


def census(base: Path = ROOT) -> int:
    """Report whole-tree orphan candidates without blocking.

    Refuses BEFORE counting when the locale surface cannot be found at all; see
    `hollow_root_reason()`. Exit 2, not 1 -- in this file 1 means a verdict was reached about
    someone else's keys, and a tree with no bundles in it has produced no verdict.

    A surface that is there but will not OPEN is the third case, and it is not refused: this
    mode is advisory, and one locked bundle out of fifty-two is worth a line, not a lost
    report. `_read()` records it, `_report_unreadable()` names it above the numbers, and the
    run still exits 0 -- which is exactly why the line says the count is short: a 0 here means
    "the sheet printed", never "the tree is clean". The two modes that gate a commit do not
    carry this trade; they refuse.
    """
    hollow = hollow_root_reason(base)
    if hollow:
        print(f"error: cannot run --census here: {hollow} (looked under ROOT={base}); nothing was "
              f"counted, so this refusal is not an orphan verdict.", file=sys.stderr)
        return 2
    names = set(declared_keys(base))
    owner = declared_keys(base)
    # census=True: a deletion list must not call a test-pinned key an orphan. See
    # UI_EXCLUDES_CENSUS -- the narrow surface here is how 175 candidates came to include
    # keys that 2 i18n tests depend on (2026-10-26).
    live = referenced(names, census=True, base=base)
    dead = names - live
    allow = set(load_allowlist(base).get("census", []))
    unaccounted = sorted(dead - allow)
    id_only = id_only_keys(base)
    # Every read this sheet is built from has now happened, so this is the first moment the
    # gap can be named BEFORE any number that gap makes wrong. Nothing else in this function
    # reads a file, and nothing after it does either.
    _report_unreadable()
    print(
        f"info[census]: {len(names)} declared en keys, {len(live)} referenced, "
        f"{len(dead)} candidates ({len(dead & allow)} allowlisted, "
        f"{len(unaccounted)} unaccounted)"
    )
    print(
        f"info[reverse-parity]: {len(id_only)} key(s) exist only in the Indonesian bundle. "
        f"Not a defect while nothing references them -- verify-bundle-parity.py already fails "
        f"on a reference resolving in English but not Indonesian, across getString, "
        f"<Localized id> and i18nKey sites. Reported as cleanup debt only."
    )
    for k in unaccounted[:25]:
        print(f"  candidate: {k}  ({owner[k]})")
    if len(unaccounted) > 25:
        print(f"  ... and {len(unaccounted) - 25} more")
    return 0


def check_staged(base: Path = ROOT) -> int:
    """The blocking check: what this commit adds and what it stops referencing.

    Sets the snapshot to the INDEX before anything is read, so the diff and the reference
    side describe one tree. That is the whole contract of "this commit": the working tree is
    the one thing this mode must not grade, because the tree a reader commits is the index
    and a half-staged change would otherwise be judged against content the commit lacks.
    Three exits, and only one of them is a verdict: 0 when the scope was read and held
    nothing, 1 when it held a problem, 2 when the scope could not be read at all.
    """
    global SNAPSHOT
    SNAPSHOT = ("index", ":0")
    diff = staged_diff(base)
    if diff is None:
        # An unreadable index is not an empty one, so this prints no verdict and does not
        # exit 0. The hook treats it as the hard fail it already treats a FAIL as.
        print("verify-ftl-orphans: REFUSED -- git could not produce the staged diff "
              "(`git diff --cached -U0 -- shared-ui/locales ui/src`), so the --staged-only "
              "scope is unknown, and an unknown scope is not an empty one. Nothing was "
              "checked here; git's own words, on stderr, name the command that failed.")
        return 2
    return _check_diff(diff, base, "staged-only")


def check_range(rng: str, base: Path = ROOT) -> int:
    """The CI backstop: the same two rules, over a revision range instead of the index.

    The hook is opt-in (`core.hooksPath`) and judges one clone's index, so until this mode
    existed no job held a pull request to either rule -- a clone without the hook could merge
    an orphan and every gate would report clean. `git diff <rng>` supplies the change under
    test and the range's HEAD revision supplies the reference side, so both halves describe
    one commit, which is the property `check_staged()` gets from the index. A range whose
    right side does not resolve is a refusal (exit 2): an unknown scope is not an empty one.
    """
    head = _range_head(rng, base)
    if head is None:
        print(f"verify-ftl-orphans: REFUSED -- `git rev-parse --verify {rng}` did not resolve "
              f"a commit, so the --range scope is unknown, and an unknown scope is not an "
              f"empty one. Nothing was checked here.", file=sys.stderr)
        return 2
    global SNAPSHOT
    SNAPSHOT = ("range", head)
    diff = range_diff(rng, base)
    if diff is None:
        return 2
    return _check_diff(diff, base, f"range {rng}")


def _range_head(rng: str, base: Path = ROOT) -> str | None:
    """The right-hand revision of a range, resolved to a commit sha, or None.

    `A..B`, `A...B` (changes from the merge base to B) and `A..` (HEAD) all name a right
    side, and it is the only side whose TREE holds the post-change references.
    """
    parts = re.split(r"\.\.\.?", rng, maxsplit=1)
    right = (parts[1] if len(parts) > 1 else parts[0]).strip() or "HEAD"
    try:
        proc = subprocess.run(["git", "rev-parse", "--verify", "--quiet", f"{right}^{{commit}}"],
                              capture_output=True, text=True, encoding="utf-8",
                              errors="replace", cwd=base, check=True)
    except Exception:
        return None
    return proc.stdout.strip() or None


def _check_diff(diff: str, base: Path, label: str) -> int:
    """Grade one diff against the graded snapshot: keys added, references stranded.

    `label` names the scope in every line this prints, so a range run is never mistaken for
    a staged one in a log a human is reading after the fact.
    """
    if not diff.strip():
        print(f"{label}: nothing to verify under ui/src or the bundles.")
        return 0
    added_en, added_id, removed_refs = changes_from_diff(diff)
    added_keys = added_en | added_id
    names = set(declared_keys(base))
    allow = set(load_allowlist(base).get("staged", []))
    problems: list[str] = []

    # 1. Keys this commit introduces must be reachable.
    if added_keys:
        live = referenced(added_keys, base=base)
        for k in sorted(added_keys - live - allow):
            problems.append(
                f"added key '{k}' has no reference in production UI, no consuming message in "
                f"any .ftl, and no composing prefix -- it is orphaned on arrival"
            )

    # 2. References this commit deletes must not strand a key.
    stranded: set[str] = set()
    for k in removed_refs & names:
        if k in added_keys:
            continue
        if k not in referenced({k}, base=base):
            stranded.add(k)
    for k in sorted(stranded - allow):
        problems.append(
            f"this commit removes the last reference to '{k}', leaving it in the bundle "
            f"unreferenced -- delete the message too, or allowlist it with a reason"
        )

    # 3. Report, but do NOT block, keys added to the Indonesian bundle with no English twin.
    # This started as a blocker on the theory that a reference resolving in Indonesian but not
    # English is invisible to every gate. That theory is false, and testing it is what killed it:
    # verify-bundle-parity.py reports "missing in en .ftl only" and does so across getString,
    # <Localized id> and i18nKey sites alike. Checking at the REFERENCE is strictly better than
    # the key-set symmetry check I proposed, because it flags only the one-sided keys that would
    # actually render a raw identifier to a user, and stays quiet about the 75 unreferenced dead
    # translations that are untidy but harmless. Blocking here would also reject a legitimate
    # sequence -- adding the Indonesian message in one commit and the English in the next.
    # So the count is surfaced as a signal and nothing more.
    one_sided = added_id & id_only_keys(base)

    print(
        f"{label}: {len(added_keys)} key(s) added ({len(added_en)} en / {len(added_id)} id), "
        f"{len(removed_refs & names)} removed reference(s) resolved to declared keys, "
        f"{len(stranded)} stranded, {len(one_sided)} one-sided (informational)."
    )
    for k in sorted(one_sided):
        print(f"  info: '{k}' has no English definition; harmless while nothing references it, "
              f"and verify-bundle-parity.py fails if that changes.")
    if problems:
        print(f"\nFAIL: {len(problems)} orphan problem(s):", file=sys.stderr)
        for line in problems:
            print(f"  - {line}", file=sys.stderr)
        return 1
    print("ftl orphans: OK")
    return 0


def self_test() -> int:
    """Prove both blocking directions can actually fail.

    A gate nobody has seen go red is indistinguishable from a gate that cannot go red --
    the lesson behind every liveness case in this repo's gates.

    Refuses BEFORE parsing when the locale surface cannot be found at all, exactly as
    `census()` does; see `hollow_root_reason()`. Exit 2, not 1 -- in this mode 1 means the
    directions ran and at least one found something broken, and a ROOT with no bundles in it
    ran none of them. Unguarded, direction 2 indexed `real[0]` out of an empty declared-key
    list and died with an IndexError traceback at exit 1, which is what made a hollow
    invocation look like a self-test that had found a defect.

    A file that exists and will not OPEN is the same trap one layer down, answered the same
    way rather than in a new one: this mode blocks CI, so a PermissionError out of a bundle
    another session is writing raises UnreadableSource from _read() and main() exits 2 naming
    the path. It is not a direction that failed -- no direction ran over a complete tree -- and
    the 1 reserved for "a direction ran and found something broken" is not spent on it.
    """
    hollow = hollow_root_reason()
    if hollow:
        print(f"error: cannot run --self-test here: {hollow} (looked under ROOT={ROOT}); nothing "
              f"was exercised, so this refusal is not a self-test failure.", file=sys.stderr)
        return 2
    failures = 0

    # Direction 1: an added key with no reference anywhere must be reported.
    synthetic = "\n".join([
        "+++ b/shared-ui/locales/shared.ftl",
        "+selftest-orphan-key-zz = Never referenced anywhere",
    ])
    added_en, added_id, removed = changes_from_diff(synthetic)
    added = added_en | added_id
    if added != {"selftest-orphan-key-zz"}:
        print(f"FAIL self-test: added-key extraction returned {added}", file=sys.stderr)
        failures += 1
    if added_id:
        print("FAIL self-test: an English-bundle addition was classified as Indonesian",
              file=sys.stderr)
        failures += 1
    if "selftest-orphan-key-zz" in referenced(added):
        print("FAIL self-test: a key nothing references was judged live", file=sys.stderr)
        failures += 1

    # Direction 1b: the same key added to an .id.ftl must land in the Indonesian set, not the
    # English one. Without this split the reverse-parity check has no input at all, and a
    # parser that lumps both locales together would still pass direction 1.
    synthetic_id = "\n".join([
        "+++ b/shared-ui/locales/shared.id.ftl",
        "+selftest-onesided-key-zz = Kunci tanpa padanan Inggris",
    ])
    a_en2, a_id2, _ = changes_from_diff(synthetic_id)
    if a_id2 != {"selftest-onesided-key-zz"} or a_en2:
        print(f"FAIL self-test: id-bundle addition classified as en={a_en2} id={a_id2}",
              file=sys.stderr)
        failures += 1

    # Direction 2: a removed code line naming a real key must surface as a candidate.
    real = sorted(declared_keys())[:1]
    synthetic2 = "\n".join([
        "+++ b/ui/src/features/x/Y.tsx",
        f"-  getString('{real[0]}')",
    ])
    _, _, removed2 = changes_from_diff(synthetic2)
    if real[0] not in removed2:
        print("FAIL self-test: removed reference extraction missed a key name", file=sys.stderr)
        failures += 1

    # Direction 3: a composing prefix must actually RESCUE a family member. Asserting only
    # that detection "found something" let a real bug through: the capture group includes
    # '-', so `analytics-month-${m}` yielded 'analytics-month-' and the startswith test
    # looked for 'analytics-month--', silently rescuing nothing and inflating the census
    # from ~50 candidates to 295. The gate's own source is the fixture, so this fails if
    # the rescue ever breaks again.
    real_src = ui_blob()
    rescued = {n for n in ("analytics-month-jan", "analytics-granularity-monthly")
               if n in referenced({n})}
    if len(rescued) != 2:
        print(f"FAIL self-test: composing prefix did not rescue a known dynamic family "
              f"(rescued {sorted(rescued)}); dash handling is broken", file=sys.stderr)
        failures += 1

    # Direction 4: a key consumed only by another message must not be called an orphan.
    if not intra_bundle_refs({"workspace-home-cloud-sync-title"}):
        pass  # not necessarily referenced; only assert the mechanism exists on a known case
    known_intra = [n for n in declared_keys() if n in intra_bundle_refs({n})]
    if not known_intra:
        print("FAIL self-test: intra-bundle reference detection found no case at all",
              file=sys.stderr)
        failures += 1

    # Direction 5: reverse-parity detection must find real data, not just run. Asserting only
    # that the function returns without raising is the "0 id-map(s) inspected" failure -- a
    # clean result from an extractor that matched nothing. So: the known population must be
    # non-empty, a specific known member must be present, and a key defined in both locales
    # must be absent. That last clause is the one that catches a comparison inverted to
    # bundle_keys("en") - bundle_keys("id"), which would also report a confident number.
    one_sided = id_only_keys()
    if not one_sided:
        print("FAIL self-test: id_only_keys() found nothing, but the Indonesian bundle is "
              "known to carry keys with no English twin -- the check is hollow", file=sys.stderr)
        failures += 1
    probe = sorted(one_sided)[:1]
    if probe and probe[0] not in bundle_keys("id"):
        print("FAIL self-test: a reported id-only key is absent from the Indonesian bundle",
              file=sys.stderr)
        failures += 1
    both = bundle_keys("en") & bundle_keys("id")
    if not both:
        print("FAIL self-test: no key is defined in both locales, so the sets cannot be "
              "distinguished -- the derivation is broken", file=sys.stderr)
        failures += 1
    if one_sided & both:
        print("FAIL self-test: a key present in both locales was reported as one-sided",
              file=sys.stderr)
        failures += 1

    # Direction 6: a key must not count as referenced because a LONGER identifier in the
    # source merely contains it. Measured 2026-10-26: `warehouse-location` was called live
    # by `stock-route-warehouse-location` (a Rust fixture id) and by an English comment in
    # quota.rs -- neither reads the message. The fixture is built here so the direction
    # cannot be satisfied by whatever the tree happens to contain.
    token_probe = source_tokens("getString('stock-route-warehouse-location')")
    if "warehouse-location" in token_probe:
        print("FAIL self-test: the substring of a longer identifier was tokenised as a key",
              file=sys.stderr)
        failures += 1
    if "stock-route-warehouse-location" not in token_probe:
        print("FAIL self-test: the whole identifier was not tokenised", file=sys.stderr)
        failures += 1
    # ...while a real whole-token reference must still be found, or the boundary has simply
    # been made unsatisfiable and every key would report as an orphan.
    if "sales-history-loading" not in source_tokens("getString('sales-history-loading')"):
        print("FAIL self-test: a whole-token reference was not detected", file=sys.stderr)
        failures += 1

    # Direction 7: the census surface must be WIDER than the blocking one. A key pinned only
    # by a test is load-bearing for a deletion decision and irrelevant to "does this commit
    # ship unread copy"; if the two surfaces share one exclusion list, a deletion list calls
    # a test-pinned key an orphan -- which is how `sales-history-status-cancelled` came to
    # be deleted on 2026-10-26 and broke 2 i18n tests.
    if "__tests__" not in UI_EXCLUDES:
        print("FAIL self-test: the blocking surface stopped excluding __tests__", file=sys.stderr)
        failures += 1
    if "__tests__" in UI_EXCLUDES_CENSUS:
        print("FAIL self-test: the census surface excludes __tests__, so a key that only a "
              "test pins is reported as deletable", file=sys.stderr)
        failures += 1
    if not (len(UI_EXCLUDES_CENSUS) < len(UI_EXCLUDES)):
        print("FAIL self-test: the census surface is not strictly wider than the blocking "
              "one -- the two questions have collapsed back into one", file=sys.stderr)
        failures += 1
    # The path formatter -- every finding is prefixed with it, so a gutted one must
    # turn the self-test red. Both branches, both pure string work: a path under ROOT
    # relativises; one outside falls back to an absolute posix path.
    got = _rel(ROOT / "scripts" / "verify" / "verify-ftl-orphans.py")
    if got != "scripts/verify/verify-ftl-orphans.py":
        failures += 1
        print("FAIL self-test: a ROOT-relative path must relativise, got %r" % (got,),
              file=sys.stderr)
    # The outside-ROOT branch is synthesized, not planted: a tempfile fixture sits
    # wherever TMP points, and check.sh points TMP at target/.tmp-check -- INSIDE
    # ROOT (7e11b664c) -- so a planted fixture was never outside ROOT under the
    # matrix and this branch could only fail there (measured 2026-11-08, step 113).
    # _rel is pure string work; a synthetic absolute path exercises the fallback
    # with no filesystem coupling at all.
    synthetic_outside = (
        Path("Z:/elsewhere/nested/x.ftl")
        if sys.platform == "win32"
        else Path("/elsewhere/nested/x.ftl")
    )
    got2 = _rel(synthetic_outside)
    if (not isinstance(got2, str) or "\\" in got2 or not got2.endswith("x.ftl")
            or not Path(got2).is_absolute()):
        failures += 1
        print("FAIL self-test: a path outside ROOT must fall back to an absolute "
              "posix path, got %r" % (got2,), file=sys.stderr)

    if failures:
        print(f"self-test: {failures} FAILURE(S)", file=sys.stderr)
        return 1
    print(f"self-test: OK (9 directions exercised, {len(one_sided)} one-sided keys detected)")
    return shell_ladder()



def shell_ladder() -> int:
    """r223: the root contract, graded on fixture git repositories.

    The gate's evidence is a STAGED diff plus the tree that diff lands in, so
    each rung builds a git fixture whose index carries the change under test
    and whose working copy answers the live-reference question. Rung 1 is the
    killing rung: an added key with no reference must fail rc 1; a
    root-dropping main grades THIS checkout, whose index is clean under
    shared-ui/locales and ui/src, and returns 0.
    """
    import contextlib
    import io
    import json as _json
    import tempfile

    def run(root, *argv):
        buf = io.StringIO()
        try:
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
                rc = main(argv=list(argv), root=str(root))
        except SystemExit as se:
            return se.code, buf.getvalue()
        return rc, buf.getvalue()

    def git(root, *args):
        return subprocess.run(["git", "-C", str(root)] + list(args),
                              capture_output=True, text=True,
                              encoding="utf-8").returncode

    def build(tmp, *, staged=None, code="getString('sales-title');",
              allowlist=None, locales=True, label=None):
        base = Path(tempfile.mkdtemp(dir=tmp,
                                     prefix=(label or ("mini%d_" % next(rung_n)))))
        if locales:
            loc = base / "shared-ui" / "locales"
            loc.mkdir(parents=True)
            (loc / "shared.ftl").write_text(
                "sales-title = Sales\n", encoding="utf-8", newline="\n")
            (loc / "shared.id.ftl").write_text(
                "sales-title = Penjualan\n", encoding="utf-8", newline="\n")
        demo = base / "ui" / "src" / "demo.ts"
        demo.parent.mkdir(parents=True, exist_ok=True)
        demo.write_text(code + "\n", encoding="utf-8", newline="\n")
        if allowlist is not None:
            scripts = base / "scripts"
            scripts.mkdir(parents=True, exist_ok=True)
            (scripts / "ftl-orphan-allowlist.json").write_text(
                _json.dumps(allowlist), encoding="utf-8", newline="\n")
        git(base, "init", "-q")
        git(base, "-c", "user.email=fx@example", "-c", "user.name=fx", "add", "-A")
        git(base, "-c", "user.email=fx@example", "-c", "user.name=fx",
            "commit", "-q", "-m", "c1")
        for rel, text in (staged or {}).items():
            path = base / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8", newline="\n")
            git(base, "add", "--", rel)
        return base

    STAGED_ORPHAN = ("sales-title = Sales\nnew-orphan-key-zz = Ghost\n")
    rung_n = iter(range(1000))

    shell = 0
    with tempfile.TemporaryDirectory() as tmp:
        # rung 1 IS the killing rung: a key orphaned on arrival
        root = build(tmp, staged={"shared-ui/locales/shared.ftl": STAGED_ORPHAN})
        rc, said = run(root, "--staged-only")
        if rc != 1 or "FAIL: 1 orphan problem(s)" not in said \
                or "orphaned on arrival" not in said or "new-orphan-key-zz" not in said:
            print("  x rung 1: an unreferenced added key must fail rc 1 (rc=%r "
                  "said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 2: the same key, allowlisted with a reason, reads clean
        root = build(tmp, allowlist={"staged": ["new-orphan-key-zz"]},
                     staged={"shared-ui/locales/shared.ftl": STAGED_ORPHAN})
        rc, said = run(root, "--staged-only")
        if rc != 0 or "ftl orphans: OK" not in said:
            print("  x rung 2: an allowlisted key must read clean rc 0 (rc=%r "
                  "said=%r)" % (rc, said[-200:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 3: removing the last reference strands the key behind it
        root = build(tmp, staged={"ui/src/demo.ts": "getString('other-thing');\n"})
        rc, said = run(root, "--staged-only")
        if rc != 1 or "removes the last reference to 'sales-title'" not in said:
            print("  x rung 3: a deleted reference must strand its key rc 1 (rc=%r "
                  "said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 4: --census reports the whole fixture, informationally, rc 0
        root = build(tmp)
        rc, said = run(root, "--census")
        if rc != 0 or "info[census]: 1 declared en keys, 1 referenced, " \
                "0 candidates" not in said:
            print("  x rung 4: a consistent fixture must census clean rc 0 (rc=%r "
                  "said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 5: a tree without shared-ui/locales refuses rc 2, naming the
        # fixture's root -- not the checkout's
        root = build(tmp, locales=False)
        rc, said = run(root, "--census")
        if rc != 2 or "cannot run --census here" not in said \
                or "shared-ui/locales" not in said or "looked under ROOT=" not in said:
            print("  x rung 5: a hollow fixture must refuse rc 2 (rc=%r said=%r)"
                  % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 6: the SCOPE is the index, so a reference that is only in the working
        # tree must not rescue a key the commit adds. Before this rung the reference
        # side was read from disk, so a half-staged commit was graded against a tree
        # the commit does not contain -- and the hook said OK about a key no committed
        # code reads.
        root = build(tmp, code="")
        (root / "shared-ui" / "locales" / "shared.ftl").write_text(
            STAGED_ORPHAN, encoding="utf-8", newline="\n")
        git(root, "add", "--", "shared-ui/locales/shared.ftl")
        (root / "ui" / "src" / "demo.ts").write_text(
            "getString('new-orphan-key-zz');\n", encoding="utf-8", newline="\n")
        rc, said = run(root, "--staged-only")
        if rc != 1 or "orphaned on arrival" not in said or "new-orphan-key-zz" not in said:
            print("  x rung 6: an unstaged working-tree reference must not rescue a key the "
                  "index adds (rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 7: the mirror direction. The index deletes the last reference and the
        # working tree still holds it unstaged; reading the working tree used to report
        # "still referenced" about a commit that strands the key.
        root = build(tmp)
        (root / "ui" / "src" / "demo.ts").write_text(
            "getString('other-thing');\n", encoding="utf-8", newline="\n")
        git(root, "add", "--", "ui/src/demo.ts")
        (root / "ui" / "src" / "demo.ts").write_text(
            "getString('sales-title');\n", encoding="utf-8", newline="\n")
        rc, said = run(root, "--staged-only")
        if rc != 1 or "removes the last reference to 'sales-title'" not in said:
            print("  x rung 7: an unstaged working-tree reference must not hide a reference "
                  "the index deletes (rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1

    print("FTL-ORPHANS SHELL LADDER OK (%d cases through argv and root, "
          "no repository file touched)" % shell)
    return 0


def main(argv=None, root=None) -> int:
    """Pick the mode, set the read contract, and hold the refusal handlers.

    `_REPORT_UNREADABLE` is decided here and nowhere else, because the question -- what does
    a file that will not open cost this run? -- is a question about the consumer's contract,
    not about the file. `--census` is read by a human watching a trend and reports; the
    three modes that a hook step, a CI step or a developer trust to have CHECKED something
    refuse. Each mode function sets its own `SNAPSHOT` (`check_staged()` the index,
    `check_range()` a revision), so the diff and the reference side cannot drift apart.

    Two refusal classes, one voice: `UnreadableSource` is a file a writer held for a
    microsecond, and `SnapshotUnreadable` is a checkout git could not read. Both exit 2 and
    neither can be confused with the 1 a real orphan finding costs.

    Exits, all of them: 0 = checked and clean (or the census printed its sheet), 1 = a verdict
    that something is wrong with the keys, 2 = nothing was checked -- hollow ROOT, unreadable
    index, a snapshot git could not list, or a file that would not open.
    """
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--staged-only", action="store_true",
                        help="check only what the staged commit adds and stops referencing")
    parser.add_argument("--census", action="store_true",
                        help="report whole-tree orphan candidates informationally")
    parser.add_argument("--range", dest="rng", metavar="BASE..HEAD",
                        help="check what a revision range adds and stops referencing "
                             "(the CI backstop for the pre-commit step)")
    parser.add_argument("--self-test", action="store_true",
                        help="exercise the diff parsers and prove the checks can fail")
    args = parser.parse_args(argv)
    # r223: the r166 contract. argv is explicit; root names the tree to grade
    # from code -- every evidence source (locale glob, ui walk, allowlist, the
    # staged diff's cwd, rel-path prints) hangs under base. self_test keeps
    # grading THIS checkout's real tables on purpose (its directions need
    # known-live keys like the analytics-month family), so base is not passed
    # to it; the ladder is the fixture-graded half.
    base = ROOT if root is None else Path(root).resolve()
    global _REPORT_UNREADABLE
    if args.self_test:
        mode, run = "--self-test", lambda: self_test()
    elif args.census:
        mode, run = "--census", lambda: census(base)
        _REPORT_UNREADABLE = True
    elif args.rng:
        mode, run = f"--range {args.rng}", lambda: check_range(args.rng, base)
    else:
        mode, run = "--staged-only", lambda: check_staged(base)
    try:
        return run()
    except UnreadableSource:
        # The path is already in UNREADABLE -- _read() recorded it before raising. What
        # escapes here is a sentence naming it, and the 2 that says no verdict was reached.
        return _refusal(mode, base)
    except SnapshotUnreadable as exc:
        # The other refusal class: a checkout git could not read, not a file a writer held.
        # Same 2, a sentence that names the real cause, and never the 1 a verdict costs.
        print(f"error: cannot run {mode} here: {exc} -- nothing was checked, so this refusal "
              f"is not an orphan verdict. A snapshot git cannot list is a checkout problem, "
              f"not a claim about anybody's keys.", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
