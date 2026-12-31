#!/usr/bin/env python3
"""QRIS notification-parser twin parity: the Rust lists and the Kotlin lists.

Two parsers decide whether a bank/e-wallet push notification is money
arriving: `crates/qris-core/src/notification.rs` and the Android listener's
`QrisNotificationParser.kt`. Both carry the same literal lists -- the
package allowlist, the incoming-payment keywords, the reject keywords and
the non-payment labels -- and until this checker existed "keep the two in
step" was a comment with no gate behind it. Measured 2026-12-28: the Rust
reject list held 16 phrases against the Kotlin list's 81, so outgoing,
non-settled, negated-settlement and promo texts that the Kotlin parser
refused parsed as incoming payments on the Rust side and could
auto-confirm a pending sale. The lists were brought back into step the
same day; this gate is what stops them drifting apart again.

What is graded, all of it falsifiable:

  1. Every list named in LISTS exists exactly once on each side and the
     two sides hold the same set of phrases. Order is not graded: both
     parsers test membership (`contains`), so order carries no meaning.
  2. No list carries a duplicate, an empty or whitespace-padded entry, or
     an entry with uppercase letters. Both parsers lowercase the
     notification text before the membership test, so an uppercase or
     padded phrase can never match -- a dead reject phrase that reads as
     protection and is not.
  3. The lists are not near-empty. A parser that stopped matching would
     otherwise report perfect agreement between nothing and nothing --
     the vacuity failure this repository records in several checkers.
     Each list has a floor well below its live size.
  4. A list body may contain only string literals, commas and
     whitespace. An expression or concatenation would let a phrase hide
     from this reader while still reaching the parser, so it is refused
     rather than parsed around.
  5. The pattern refusals -- wallet top-up, outgoing direction, spend
     and subject/owner-as-payer -- carry the same literal word
     alternatives on both sides, group by group (TOP_UP / DIRECTION /
     SPEND / SUBJECT). These patterns are code, not lists: the Kotlin
     side spells them as four named regexes, the Rust side as pattern
     literals in `is_wallet_top_up` / `is_outgoing_payment` plus the
     owner-destination word lists in `is_owner_destination` (the regex
     crate has no lookahead, so the destination exemptions live in
     code there). Removing or renaming an alternative on one side --
     "cicilan", "paid", "pembayaranmu"'s "mu" -- is exactly the drift
     that once let outgoing money parse as incoming, and until this
     grading existed nothing checked it. What is graded is the set of
     literal words each pattern can match, not quantifiers or
     structure: the two regex dialects spell whitespace, boundaries
     and lookaheads differently by design. One divergence is known
     and pinned exactly (KNOWN_PATTERN_DIVERGENCES): the Rust owner
     destinations also exempt the wallet brands ovo/gopay/shopeepay
     ("ke OVO Anda"), which the Kotlin lookahead does not, so the
     Kotlin parser refuses some settled-incoming texts the Rust one
     admits -- fail-safe there, a manual-confirmation fallback, never
     money invented. The pin is exact: fixing either side makes it
     stale and this gate fails until the pin is removed.

Comments are stripped before parsing (string-aware, nested block
comments included), so a phrase quoted in a comment is never counted
as a list entry.

Exit 0 = every list agrees; 1 = at least one finding; 2 = a file or a
required parse is missing (refused, never silently clean).

    python3 scripts/verify/verify-qris-parser-parity.py
    python3 scripts/verify/verify-qris-parser-parity.py --self-test
"""

from __future__ import annotations

import argparse
import ast
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]

RUST_FILE = "crates/qris-core/src/notification.rs"
KOTLIN_FILE = (
    "apps/mobile-tauri/gen/android/app/src/main/java/mu/kasir/mobile/"
    "QrisNotificationParser.kt"
)

# (list name, minimum entries a live list carries). Live sizes at landing
# (2026-12-28): REJECT_KEYWORDS 81, PAYMENT_KEYWORDS 11,
# NON_PAYMENT_LABELS 8, packages 22 across the ten allowlists. Floors sit
# well below live so honest edits pass and a parser that stopped matching
# does not.
LISTS = (
    ("REJECT_KEYWORDS", 50),
    ("PAYMENT_KEYWORDS", 8),
    ("NON_PAYMENT_LABELS", 5),
    ("BCA_PACKAGES", 1),
    ("MANDIRI_PACKAGES", 1),
    ("BRI_PACKAGES", 1),
    ("BANK_JATIM_PACKAGES", 1),
    ("GOPAY_PACKAGES", 1),
    ("SHOPEE_PACKAGES", 1),
    ("DANA_PACKAGES", 1),
    ("OVO_PACKAGES", 1),
    ("BNI_PACKAGES", 1),
    ("BSI_PACKAGES", 1),
)

STRING_RE = re.compile(r'"(?:[^"\\]|\\.)*"')


def _string_step(ch: str, escaped: bool) -> tuple[bool, bool]:
    """Advance string-literal state over ch: (still_in_string, escaped)."""
    if escaped:
        return True, False
    if ch == "\\":
        return True, True
    return ch != '"', False


def _skip_block_comment(text: str, i: int, out: list[str]) -> int:
    """Skip the nested /* */ comment at i, keeping its newlines in out."""
    n = len(text)
    depth = 1
    i += 2
    while i < n and depth:
        if text[i : i + 2] == "/*":
            depth += 1
            i += 2
        elif text[i : i + 2] == "*/":
            depth -= 1
            i += 2
        else:
            if text[i] == "\n":
                out.append("\n")
            i += 1
    return i


def strip_comments(text: str) -> str:
    """Remove // and /* */ comments, respecting string literals.

    Block comments nest in both Rust and Kotlin, so depth is counted.
    Newlines inside comments are kept so line structure survives.
    """
    out: list[str] = []
    i = 0
    n = len(text)
    in_string = False
    escaped = False
    while i < n:
        ch = text[i]
        two = text[i : i + 2]
        if in_string:
            out.append(ch)
            in_string, escaped = _string_step(ch, escaped)
            i += 1
        elif ch == '"':
            in_string = True
            out.append(ch)
            i += 1
        elif two == "//":
            while i < n and text[i] != "\n":
                i += 1
        elif two == "/*":
            i = _skip_block_comment(text, i, out)
        else:
            out.append(ch)
            i += 1
    return "".join(out)


def extract_list(text: str, name: str) -> list[str]:
    """The string literals of the one `name = [...]` / `name = listOf(...)`.

    `text` must already have comments stripped. Refuses (ValueError) a
    missing or duplicated declaration, an unbalanced body, or a body
    holding anything besides string literals and commas.
    """
    decl = re.compile(
        r"\b" + re.escape(name) + r"\b\s*(?::[^=\n]*)?=\s*(?:&|listOf\s*)?([\[\(])"
    )
    matches = list(decl.finditer(text))
    if len(matches) != 1:
        raise ValueError(
            "%s: expected exactly one declaration, found %d" % (name, len(matches))
        )
    start = matches[0].start(1)
    open_ch = text[start]
    close_ch = "]" if open_ch == "[" else ")"
    depth = 0
    in_string = False
    escaped = False
    i = start
    while i < len(text):
        ch = text[i]
        if in_string:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
        elif ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
            if depth == 0:
                break
        i += 1
    if depth != 0:
        raise ValueError("%s: unbalanced list body" % name)
    body = text[start : i + 1]
    entries = [ast.literal_eval(tok) for tok in STRING_RE.findall(body)]
    residue = STRING_RE.sub("", body)
    if not re.fullmatch(r"[\[\](),\s]*", residue):
        raise ValueError(
            "%s: list body holds more than string literals (%r) -- an "
            "expression would hide a phrase from this reader" % (name, residue.strip()[:60])
        )
    return entries


def parse_side(text: str) -> dict[str, list[str]]:
    """Every graded list from one parser source file."""
    stripped = strip_comments(text)
    return {name: extract_list(stripped, name) for name, _floor in LISTS}


def compare(
    rust: dict[str, list[str]], kotlin: dict[str, list[str]]
) -> list[str]:
    """Every disagreement between the two copies, as human-readable lines."""
    findings: list[str] = []
    for name, floor in LISTS:
        for side, lists in (("rust", rust), ("kotlin", kotlin)):
            entries = lists.get(name)
            if entries is None:
                findings.append("%s: missing from the %s parser" % (name, side))
                continue
            if len(entries) < floor:
                findings.append(
                    "%s: the %s list parsed %d entr(ies), below the %d a live "
                    "list carries -- a parser that stopped matching must not "
                    "read as agreement" % (name, side, len(entries), floor)
                )
            seen: set[str] = set()
            for entry in entries:
                if entry in seen:
                    findings.append(
                        "%s: %r is duplicated in the %s list" % (name, entry, side)
                    )
                seen.add(entry)
                if not entry or entry != entry.strip():
                    findings.append(
                        "%s: %r in the %s list is empty or whitespace-padded "
                        "and can never match notification text"
                        % (name, entry, side)
                    )
                elif entry != entry.lower():
                    findings.append(
                        "%s: %r in the %s list has uppercase letters; both "
                        "parsers lowercase the text first, so it can never "
                        "match" % (name, entry, side)
                    )
        rust_set = set(rust.get(name, []))
        kotlin_set = set(kotlin.get(name, []))
        for entry in sorted(kotlin_set - rust_set):
            findings.append(
                "%s: %r is in the kotlin list but not the rust list -- the "
                "rust parser does not refuse/recognise what the kotlin "
                "parser does" % (name, entry)
            )
        for entry in sorted(rust_set - kotlin_set):
            findings.append(
                "%s: %r is in the rust list but not the kotlin list -- the "
                "kotlin parser does not refuse/recognise what the rust "
                "parser does" % (name, entry)
            )
    return findings


# Pattern groups graded by literal-word alternatives, with the minimum
# distinct words a live group carries. Live sizes at landing
# (2026-12-30): TOP_UP 4, DIRECTION 37 rust / 34 kotlin, SPEND 28,
# SUBJECT 31. Floors sit well below live so honest edits pass and an
# extractor that stopped matching does not read as agreement.
PATTERN_FLOORS = (
    ("TOP_UP", 3),
    ("DIRECTION", 25),
    ("SPEND", 20),
    ("SUBJECT", 20),
)

# (group, side, word) divergences known at landing, pinned exactly:
# observed drift must equal this set, so a new divergence and a fixed
# one both fail the gate. The Rust owner-destination exemptions name
# the wallet brands ("ke OVO Anda" is settled-incoming phrasing); the
# Kotlin direction lookahead exempts only account/wallet nouns and
# pronouns, so it refuses those texts -- stricter, fail-safe, and the
# mobile lane's to close. "dana" needs no pin: it appears on the
# Kotlin side in the direction pattern itself ("dana keluar").
KNOWN_PATTERN_DIVERGENCES = frozenset(
    {
        ("DIRECTION", "rust", "gopay"),
        ("DIRECTION", "rust", "ovo"),
        ("DIRECTION", "rust", "shopeepay"),
    }
)

KOTLIN_PATTERN_NAMES = {
    "TOP_UP": "TOP_UP_REGEX",
    "DIRECTION": "OUTGOING_DIRECTION_REGEX",
    "SPEND": "OUTGOING_SPEND_REGEX",
    "SUBJECT": "OUTGOING_SUBJECT_REGEX",
}


def _pattern_words(patterns: list[str]) -> set[str]:
    r"""Literal words a pattern can match, dialect syntax removed.

    Character classes and backslash escapes carry no literal word
    (``[\s\p{Z}-]``, ``\b``, ``\s+``), and quantifiers carry
    only digits, so what remains is the alternative vocabulary:
    "cicilan", "paid", "mu". Doubled backslashes (a non-raw Kotlin
    string) collapse first so an escape cannot leave a stray letter.
    """
    words: set[str] = set()
    for pattern in patterns:
        text = pattern.replace("\\\\", "\\")
        text = re.sub(r"\[(?:[^\]\\]|\\.)*\]", " ", text)
        text = re.sub(r"\\.", " ", text)
        words.update(re.findall(r"[a-z]+", text))
    return words


def _fn_region(text: str, name: str) -> str:
    """The brace-delimited body of the one Rust `fn name`, comments
    already stripped. String literals are skipped while counting, so
    a quantifier brace inside a pattern cannot close the body."""
    decl = list(re.finditer(r"\bfn\s+" + re.escape(name) + r"\s*\(", text))
    if len(decl) != 1:
        raise ValueError(
            "%s: expected exactly one fn declaration, found %d"
            % (name, len(decl))
        )
    start = text.index("{", decl[0].end())
    depth = 0
    in_string = False
    escaped = False
    i = start
    while i < len(text):
        ch = text[i]
        if in_string:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
        elif ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return text[start : i + 1]
        i += 1
    raise ValueError("%s: unbalanced fn body" % name)


def _string_literals(text: str) -> list[str]:
    """Verbatim contents of every "..." literal, in source order.

    Contents are not unescaped: pattern literals are raw strings on
    both sides, and _pattern_words removes escape syntax itself.
    """
    return [tok[1:-1] for tok in STRING_RE.findall(text)]


def parse_patterns_rust(text: str) -> dict[str, set[str]]:
    """Pattern-alternative word sets from the Rust parser.

    `is_outgoing_payment` carries eight string literals in a fixed
    shape -- direction head, spend, owner-as-payer, subject, the
    "transfer" verb compared in code, the " masuk" exemption, the
    direction verbs, the destination markers. Any other count is
    refused rather than guessed at: reshaping that function means
    updating this reader in the same change.
    """
    stripped = strip_comments(text)
    top_up = _string_literals(_fn_region(stripped, "is_wallet_top_up"))
    if len(top_up) != 1:
        raise ValueError(
            "is_wallet_top_up: expected exactly one pattern literal, "
            "found %d" % len(top_up)
        )
    outgoing = _string_literals(_fn_region(stripped, "is_outgoing_payment"))
    if len(outgoing) != 8:
        raise ValueError(
            "is_outgoing_payment: expected 8 pattern literals (direction "
            "head, spend, owner-as-payer, subject, transfer, masuk, "
            "direction verbs, markers), found %d -- update this reader "
            "with the reshaping" % len(outgoing)
        )
    owner = _string_literals(_fn_region(stripped, "is_owner_destination"))
    if not owner:
        raise ValueError("is_owner_destination: no destination literals")
    return {
        "TOP_UP": _pattern_words(top_up),
        "DIRECTION": _pattern_words([outgoing[0], outgoing[6], outgoing[7]])
        | _pattern_words(owner),
        "SPEND": _pattern_words([outgoing[1]]),
        "SUBJECT": _pattern_words(outgoing[2:6]),
    }


def _kotlin_regex_pattern(text: str, name: str) -> str:
    """The concatenated literal pattern of the one Kotlin `val name`.

    Refuses a missing/duplicated declaration and any body holding
    more than string literals, concatenation and an optional
    RegexOption -- an expression would hide an alternative from this
    reader while still reaching the parser.
    """
    decl = list(
        re.finditer(r"\bval\s+" + re.escape(name) + r"\s*=\s*Regex\s*\(", text)
    )
    if len(decl) != 1:
        raise ValueError(
            "%s: expected exactly one declaration, found %d"
            % (name, len(decl))
        )
    start = text.index("(", decl[0].start())
    depth = 0
    i = start
    while i < len(text):
        if text.startswith('"""', i):
            i = text.index('"""', i + 3) + 3
            continue
        ch = text[i]
        if ch == '"':
            i += 1
            while i < len(text) and text[i] != '"':
                if text[i] == "\\":
                    i += 1
                i += 1
        elif ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
            if depth == 0:
                break
        i += 1
    if depth != 0:
        raise ValueError("%s: unbalanced Regex body" % name)
    body = text[start : i + 1]
    literal_re = re.compile(r'"""(.*?)"""|"(?:[^"\\]|\\.)*"', re.S)
    parts = [
        m.group(1) if m.group(1) is not None else m.group(0)[1:-1]
        for m in literal_re.finditer(body)
    ]
    residue = literal_re.sub("", body).replace("RegexOption.IGNORE_CASE", "")
    if not parts or not re.fullmatch(r"[(),+\s]*", residue):
        raise ValueError(
            "%s: Regex body holds more than string literals (%r) -- an "
            "expression would hide an alternative from this reader"
            % (name, residue.strip()[:60])
        )
    return "".join(parts)


def parse_patterns_kotlin(text: str) -> dict[str, set[str]]:
    """Pattern-alternative word sets from the Kotlin parser."""
    stripped = strip_comments(text)
    return {
        group: _pattern_words([_kotlin_regex_pattern(stripped, name)])
        for group, name in KOTLIN_PATTERN_NAMES.items()
    }


def compare_patterns(
    rust: dict[str, set[str]],
    kotlin: dict[str, set[str]],
    floors: tuple[tuple[str, int], ...] = PATTERN_FLOORS,
) -> list[str]:
    """Every pattern-alternative disagreement, known pins aside."""
    findings: list[str] = []
    for group, floor in floors:
        for side, groups in (("rust", rust), ("kotlin", kotlin)):
            words = groups.get(group)
            if words is None:
                findings.append("%s: missing from the %s parser" % (group, side))
                continue
            if len(words) < floor:
                findings.append(
                    "%s: the %s pattern parsed %d alternative word(s), "
                    "below the %d a live pattern carries -- an extractor "
                    "that stopped matching must not read as agreement"
                    % (group, side, len(words), floor)
                )
        observed = {
            (group, "rust", word)
            for word in rust.get(group, set()) - kotlin.get(group, set())
        } | {
            (group, "kotlin", word)
            for word in kotlin.get(group, set()) - rust.get(group, set())
        }
        known = {pin for pin in KNOWN_PATTERN_DIVERGENCES if pin[0] == group}
        for _group, side, word in sorted(observed - known):
            other = "kotlin" if side == "rust" else "rust"
            findings.append(
                "%s: alternative %r is in the %s pattern but not the %s "
                "pattern -- one parser refuses outgoing/top-up texts "
                "the other admits as money arriving"
                % (group, word, side, other)
            )
        for _group, side, word in sorted(known - observed):
            findings.append(
                "%s: known divergence %r (%s-only) no longer observed -- "
                "the pin in KNOWN_PATTERN_DIVERGENCES is stale; remove "
                "it so the gate grades the repaired parity"
                % (group, word, side)
            )
    return findings


def _read(rel: str) -> str:
    path = ROOT / rel
    if not path.is_file():
        raise ValueError("missing file %s (refused, not clean)" % rel)
    return path.read_text(encoding="utf-8")


def _fixture(entries: dict[str, list[str]], kotlin: bool) -> str:
    """A minimal parser source carrying every graded list."""
    lines = []
    for name, _floor in LISTS:
        items = ", ".join('"%s"' % e for e in entries.get(name, ["x"]))
        if kotlin:
            lines.append("    private val %s = listOf(%s)" % (name, items))
        else:
            lines.append("const %s: &[&str] = &[%s];" % (name, items))
    return "\n".join(lines) + "\n"


def self_test() -> int:
    bad: list[str] = []

    def check(label: str, condition: bool, detail: str = "") -> None:
        if not condition:
            bad.append("  %s%s" % (label, (": " + detail) if detail else ""))

    base = {name: ["phrase %d" % i for i in range(floor)] for name, floor in LISTS}
    # Package entries must look like packages only for realism; the
    # comparison itself is spelling-agnostic.
    try:
        rust = parse_side(_fixture(base, kotlin=False))
        kotlin = parse_side(_fixture(base, kotlin=True))
        check("agreeing fixtures parse", rust == base and kotlin == base,
              "rust=%r kotlin=%r" % (rust, kotlin))
        check("agreeing fixtures compare clean", compare(rust, kotlin) == [],
              repr(compare(rust, kotlin)))
    except ValueError as exc:
        bad.append("  agreeing fixtures refused: %s" % exc)

    # Drift in each direction is named, with the phrase.
    drifted = {k: list(v) for k, v in base.items()}
    drifted["REJECT_KEYWORDS"] = drifted["REJECT_KEYWORDS"] + ["only in kotlin"]
    got = compare(base, drifted)
    check("kotlin-only phrase is a finding",
          len(got) == 1 and "only in kotlin" in got[0] and "not the rust" in got[0],
          repr(got))
    got = compare(drifted, base)
    check("rust-only phrase is a finding",
          len(got) == 1 and "only in kotlin" in got[0] and "not the kotlin" in got[0],
          repr(got))

    # A duplicated, padded or uppercase entry is dead weight that reads
    # as protection; each must be a finding on its own side.
    for label, keyword, mutate in (
        ("duplicate entry", "duplicated", lambda v: v + [v[0]]),
        ("padded entry", "whitespace-padded", lambda v: [" padded"] + v[1:]),
        ("uppercase entry", "uppercase", lambda v: ["SHOUTING"] + v[1:]),
        ("empty entry", "empty", lambda v: [""] + v[1:]),
    ):
        side = {k: list(v) for k, v in base.items()}
        side["REJECT_KEYWORDS"] = mutate(side["REJECT_KEYWORDS"])
        got = compare(side, base)
        check(label + " is a finding",
              any(keyword in line for line in got), repr(got))

    # A near-empty list is refused as vacuity, not read as agreement.
    shrunk = {k: list(v) for k, v in base.items()}
    shrunk["REJECT_KEYWORDS"] = shrunk["REJECT_KEYWORDS"][:3]
    got = compare(shrunk, shrunk)
    check("near-empty reject list is a finding",
          len(got) == 2 and all("below the" in line for line in got), repr(got))

    # Parser refusals: missing list, duplicated declaration, expression
    # hiding a phrase, and a quoted phrase inside a comment (which must
    # NOT be counted, in either comment shape).
    for label, text in (
        ("missing list", "const OTHER: &[&str] = &[\"x\"];\n"),
        ("duplicated declaration",
         _fixture(base, kotlin=False) + _fixture(base, kotlin=False)),
        ("expression in list",
         _fixture(base, kotlin=False).replace(
             '"phrase 0"', '"phrase " + "0"', 1)),
    ):
        try:
            parse_side(text)
            bad.append("  %s: must be refused, parsed clean" % label)
        except ValueError:
            pass
    commented = (
        '// "not an entry" ] REJECT_KEYWORDS = &["also not"]\n'
        "/* outer /* nested \"still not\" */ still comment */\n"
        + _fixture(base, kotlin=False)
    )
    try:
        got_lists = parse_side(commented)
        check("commented phrases are not entries", got_lists == base,
              repr(got_lists.get("REJECT_KEYWORDS")))
    except ValueError as exc:
        bad.append("  commented fixture refused: %s" % exc)

    # Pattern alternatives: agreeing synthetic parsers in the real
    # shapes (Rust pattern literals + owner-destination words, Kotlin
    # named regexes), carrying the pinned wallet-brand divergence.
    rust_pattern_fixture = (
        'fn is_wallet_top_up(x: &str) -> bool { Regex::new(r"\\btop up\\b").is_ok() }\n'
        "fn is_outgoing_payment(x: &str) -> bool {\n"
        '    let patterns = [r"dana keluar", r"cicilan", r"you paid"];\n'
        '    let subject = r"anda membayar";\n'
        '    let verb = "transfer";\n'
        '    let masuk = " masuk";\n'
        '    let verbs = r"transfer|paid";\n'
        '    let marker = r"ke|to";\n'
        "    true\n"
        "}\n"
        'fn is_owner_destination(x: &str) -> bool { matches!(x, "kamu" | "ovo" | "gopay" | "shopeepay") }\n'
    )
    kotlin_pattern_fixture = (
        'private val TOP_UP_REGEX = Regex("""\\btop\\s+up\\b""")\n'
        'private val OUTGOING_DIRECTION_REGEX = Regex("""dana\\s+keluar|transfer|paid|ke|to|kamu""")\n'
        'private val OUTGOING_SPEND_REGEX = Regex("""cicilan""")\n'
        'private val OUTGOING_SUBJECT_REGEX = Regex("""you\\s+paid|anda\\s+membayar|transfer(?!\\s+masuk)""")\n'
    )
    zero_floors = tuple((group, 0) for group, _floor in PATTERN_FLOORS)
    try:
        rust_patterns = parse_patterns_rust(rust_pattern_fixture)
        kotlin_patterns = parse_patterns_kotlin(kotlin_pattern_fixture)
        check(
            "pattern fixtures extract",
            rust_patterns["SPEND"] == {"cicilan"}
            and kotlin_patterns["SUBJECT"]
            == {"you", "paid", "anda", "membayar", "transfer", "masuk"},
            "rust=%r kotlin=%r" % (rust_patterns, kotlin_patterns),
        )
        check(
            "agreeing patterns compare clean",
            compare_patterns(rust_patterns, kotlin_patterns, zero_floors) == [],
            repr(compare_patterns(rust_patterns, kotlin_patterns, zero_floors)),
        )
        # A removed alternative is named, with its group.
        shrunk_patterns = {g: set(w) for g, w in kotlin_patterns.items()}
        shrunk_patterns["SPEND"] = set()
        got = compare_patterns(rust_patterns, shrunk_patterns, zero_floors)
        check(
            "removed pattern alternative is a finding",
            len(got) == 1 and "cicilan" in got[0] and "SPEND" in got[0],
            repr(got),
        )
        # Repairing the pinned divergence without removing the pin is
        # itself a finding, so the pin cannot outlive the repair.
        repaired = {g: set(w) for g, w in kotlin_patterns.items()}
        repaired["DIRECTION"] |= {"ovo", "gopay", "shopeepay"}
        got = compare_patterns(rust_patterns, repaired, zero_floors)
        check(
            "stale divergence pin is a finding",
            len(got) == 3 and all("stale" in line for line in got),
            repr(got),
        )
        # Near-empty pattern groups are vacuity, not agreement.
        got = compare_patterns(rust_patterns, kotlin_patterns)
        check(
            "near-empty pattern groups are findings",
            len(got) == 8 and all("below the" in line for line in got),
            repr(got),
        )
    except ValueError as exc:
        bad.append("  pattern fixtures refused: %s" % exc)

    # Pattern parser refusals: a missing Kotlin regex and a reshaped
    # Rust outgoing function must be refused, never read as agreement.
    for label, parse, text in (
        (
            "missing kotlin pattern",
            parse_patterns_kotlin,
            kotlin_pattern_fixture.replace("OUTGOING_SPEND_REGEX", "OTHER_REGEX"),
        ),
        (
            "reshaped rust outgoing",
            parse_patterns_rust,
            rust_pattern_fixture.replace('r"cicilan", ', ""),
        ),
    ):
        try:
            parse(text)
            bad.append("  %s: must be refused, parsed clean" % label)
        except ValueError:
            pass

    if bad:
        sys.stderr.write("SELF-TEST WRONG:\n\n" + "\n".join(bad) + "\n")
        return 2
    print("SELF-TEST OK (19 case(s), live tree untouched)")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true")
    # Path overrides exist for the sabotage proof: copy one parser to a
    # temp file, break parity there, and the gate must go red naming the
    # phrase -- without ever editing the tracked tree to prove it.
    ap.add_argument("--rust-file", default=RUST_FILE)
    ap.add_argument("--kotlin-file", default=KOTLIN_FILE)
    args = ap.parse_args(argv)
    if args.self_test:
        return self_test()
    try:
        rust_text = _read(args.rust_file)
        kotlin_text = _read(args.kotlin_file)
        rust = parse_side(rust_text)
        kotlin = parse_side(kotlin_text)
        rust_patterns = parse_patterns_rust(rust_text)
        kotlin_patterns = parse_patterns_kotlin(kotlin_text)
    except ValueError as exc:
        sys.stderr.write("verify-qris-parser-parity: %s\n" % exc)
        return 2
    findings = compare(rust, kotlin) + compare_patterns(
        rust_patterns, kotlin_patterns
    )
    counts = ", ".join(
        "%s %d/%d" % (name, len(rust[name]), len(kotlin[name]))
        for name, _floor in LISTS[:3]
    )
    packages = sum(len(rust[name]) for name, _f in LISTS[3:])
    pattern_counts = ", ".join(
        "%s %d/%d" % (group, len(rust_patterns[group]), len(kotlin_patterns[group]))
        for group, _floor in PATTERN_FLOORS
    )
    print(
        "verify-qris-parser-parity: rust/kotlin %s, %d package(s) across "
        "10 allowlists; pattern alternative words %s"
        % (counts, packages, pattern_counts)
    )
    if findings:
        for line in findings:
            print("  DRIFT %s" % line)
        print(
            "DRIFT: %d disagreement(s). The two QRIS parsers must refuse "
            "and recognise the same texts; a phrase present on one side "
            "only is money paid out -- or never arrived -- reading as "
            "money arriving on the other." % len(findings)
        )
        return 1
    print(
        "OK: the rust and kotlin QRIS parser lists agree phrase for "
        "phrase and the pattern alternatives agree word for word "
        "(pinned wallet-brand divergence aside)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
