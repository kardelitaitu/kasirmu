#!/usr/bin/env python3
"""check-secret-debug.py -- no derived Debug on secret-bearing structs.

Wave 5 (2026-12-26) found 19 credential structs whose derived Debug would
print PINs, API keys and passwords into any future `{:?}` log or panic
(fixed in 068d9674f with hand-written redacted Debug). Nothing prevented
the next one. This gate scans Rust sources for `#[derive(... Debug ...)]`
(and `cfg_attr(..., derive(Debug))`) on structs with secret-named fields
and fails, naming the struct and field. Enum named variants are scanned
the same way: `enum Login { Password { password: String } }` with a
derived Debug prints the secret exactly like a struct would. The remedy
is a hand-written redacted Debug impl, as in the Wave 5 fix.

Field-name matching is token-based (split on '_'): pin, password, passwd,
secret, token, signature, credential, otp, apikey, plus the pairs
api_key / private_key / session_key / access_key. Names that merely
*describe* a secret are exempt: has_/is_/needs_ prefixes and
_count/_present/_verified/_valid/_expired/_len/_length suffixes, and
bool-typed fields (a flag cannot hold the secret). A numeric pin still
flags: the name is the signal, not the type.

Usage:
  check-secret-debug.py [--root DIR]
  check-secret-debug.py --self-test
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

SECRET_TOKENS = {
    "pin", "password", "passwd", "secret", "token", "signature",
    "credential", "credentials", "otp", "apikey",
}
SECRET_PAIRS = {("api", "key"), ("private", "key"), ("session", "key"),
                ("access", "key"), ("signing", "key"), ("master", "key")}
EXEMPT_PREFIXES = ("has_", "is_", "needs_", "requires_")
EXEMPT_SUFFIXES = ("_count", "_present", "_verified", "_valid",
                   "_expired", "_len", "_length", "_set", "_configured",
                   "_label", "_id", "_posture", "_type")

# (relative path, struct, field) -> reason. Keep empty unless a field is
# proven non-secret; every entry needs a reason a reviewer can check.
ALLOWLIST: dict[tuple[str, str, str], str] = {}


def secret_field(name: str, type_text: str) -> bool:
    if name.startswith(EXEMPT_PREFIXES) or name.endswith(EXEMPT_SUFFIXES):
        return False
    if type_text.strip() == "bool":
        return False
    tokens = name.split("_")
    if any(t in SECRET_TOKENS for t in tokens):
        return True
    return any(tuple(tokens[i:i + 2]) in SECRET_PAIRS
               for i in range(len(tokens) - 1))


DERIVE_RE = re.compile(
    r"#\[(?:cfg_attr\([^]]*?,\s*)?derive\(([^)]*)\)\s*\)?\]")
ITEM_RE = re.compile(
    r"(?:pub(?:\([^)]*\))?\s+)?(struct|enum)\s+([A-Za-z_][A-Za-z0-9_]*)"
    r"(?:\s*<[^>{]*>)?(?:\s+where\b[^{;]*)?\s*(\{|\(|;)")


def _blank_span(out: list[str], start: int, end: int) -> None:
    for k in range(start, min(end, len(out))):
        if out[k] != "\n":
            out[k] = " "


def _line_comment_end(src: str, i: int) -> int:
    j = src.find("\n", i)
    return len(src) if j < 0 else j


def _block_comment_end(src: str, i: int) -> int:
    depth, j, n = 1, i + 2, len(src)
    while j < n and depth:
        two = src[j:j + 2]
        if two == "/*":
            depth += 1
            j += 2
        elif two == "*/":
            depth -= 1
            j += 2
        else:
            j += 1
    return j


def _string_end(src: str, i: int) -> int:
    j, n = i + 1, len(src)
    while j < n:
        if src[j] == "\\":
            j += 2
            continue
        if src[j] == '"':
            return j + 1
        j += 1
    return j


def strip_comments_and_strings(src: str) -> str:
    """Blank out // and /* */ comments and string/char literals,
    preserving offsets and newlines so line numbers stay true."""
    out = list(src)
    i, n = 0, len(src)
    while i < n:
        two = src[i:i + 2]
        if two == "//":
            j = _line_comment_end(src, i)
        elif two == "/*":
            j = _block_comment_end(src, i)
        elif src[i] == '"':
            j = _string_end(src, i)
        else:
            i += 1
            continue
        _blank_span(out, i, j)
        i = j
    return "".join(out)


def matching_brace(src: str, open_idx: int) -> int:
    depth = 0
    for i in range(open_idx, len(src)):
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
            if depth == 0:
                return i
    return len(src)


def named_fields(body: str) -> list[tuple[str, str]]:
    """Top-level `name: Type` pairs in a struct body."""
    fields = []
    depth = 0
    start = 0
    parts = []
    for i, ch in enumerate(body):
        if ch in "{[(<":
            depth += 1
        elif ch in "}])>":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(body[start:i])
            start = i + 1
    parts.append(body[start:])
    for part in parts:
        part = re.sub(r"#\[[^\]]*\]", " ", part).strip()
        m = re.match(
            r"(?:pub(?:\([^)]*\))?\s+)?([a-z_][a-z0-9_]*)\s*:\s*(.+)$",
            part, re.S)
        if m:
            fields.append((m.group(1), m.group(2).strip()))
    return fields


VARIANT_RE = re.compile(r"([A-Z][A-Za-z0-9_]*)\s*\{$")


def variant_fields(body: str) -> list[tuple[str, str, str]]:
    """(variant, field, type) for named-field variants at enum top level."""
    out = []
    depth = 0
    i = 0
    while i < len(body):
        ch = body[i]
        if ch == "{":
            if depth == 0:
                m = VARIANT_RE.search(body[max(0, i - 80):i + 1])
                end = matching_brace(body, i)
                variant = m.group(1) if m else "?"
                for name, type_text in named_fields(body[i + 1:end]):
                    out.append((variant, name, type_text))
                i = end + 1
                continue
            depth += 1
        elif ch == "}":
            depth -= 1
        i += 1
    return out


def scan_source(src: str, rel: str) -> list[str]:
    clean = strip_comments_and_strings(src)
    findings = []
    for m in DERIVE_RE.finditer(clean):
        if "Debug" not in [t.strip() for t in m.group(1).split(",")]:
            continue
        # The item the derive decorates: next struct/enum after any
        # intervening attributes. Bail if something else comes first.
        rest = clean[m.end():m.end() + 4000]
        sm = ITEM_RE.search(rest)
        if not sm:
            continue
        between = rest[:sm.start()]
        if re.search(r"\b(fn|impl|trait|type|const|static|mod)\b",
                     between):
            continue
        if sm.group(3) != "{":
            continue  # tuple/unit items: no field names to judge
        kind, item = sm.group(1), sm.group(2)
        brace = m.end() + sm.end() - 1
        body = clean[brace + 1:matching_brace(clean, brace)]
        if kind == "enum":
            judged = [(f"enum {item} variant {variant}", name, type_text)
                      for variant, name, type_text in variant_fields(body)]
        else:
            judged = [(f"struct {item}", name, type_text)
                      for name, type_text in named_fields(body)]
        for owner, name, type_text in judged:
            if not secret_field(name, type_text):
                continue
            if (rel, item, name) in ALLOWLIST:
                continue
            line = clean.count("\n", 0, brace) + 1
            findings.append(
                f"{rel}:{line}: {owner} derives Debug with "
                f"secret-named field `{name}` -- write a redacted Debug "
                f"impl instead (see 068d9674f)")
    return findings


def scan_tree(root: Path) -> list[str]:
    findings = []
    for base in ("crates", "apps", "modules", "platform"):
        if not (root / base).is_dir():
            continue
        for path in sorted((root / base).rglob("*.rs")):
            if "target" in path.parts:
                continue
            rel = str(path.relative_to(root))
            findings += scan_source(
                path.read_text(encoding="utf-8", errors="replace"), rel)
    return findings


SELF_TEST_CASES = [
    # (source, expect_findings)
    ("#[derive(Debug)]\nstruct Login { username: String, pin: String }", 1),
    ("#[derive(Clone, Debug, Serialize)]\npub struct Cfg {\n"
     "    pub api_key: String,\n    pub has_api_key: bool,\n}", 1),
    ("#[derive(Debug)]\nstruct Ok { has_password: bool, token_count: u32,"
     " signature_verified: bool }", 0),
    ("struct Manual { password: String }\n"
     "impl std::fmt::Debug for Manual { fn fmt(&self, f: &mut "
     "std::fmt::Formatter) -> std::fmt::Result { write!(f, \"Manual\") } }",
     0),
    ("#[derive(Clone)]\nstruct NoDebug { secret: String }", 0),
    ("#[cfg_attr(test, derive(Debug))]\nstruct T { session_token: String }",
     1),
    ("#[derive(Debug)]\nstruct Nested { inner: Inner, name: String }\n"
     "struct Inner { password: String }", 0),
    ("// #[derive(Debug)] struct Fake { pin: String }\n"
     "#[derive(Debug)]\nstruct Real { name: String }", 0),
    ("#[derive(Debug)]\npub(crate) struct Pair { private_key: Vec<u8>,"
     " public_key: Vec<u8> }", 1),
    ("#[derive(Debug)]\nstruct NumPin { pin: u32 }", 1),
    ("#[derive(Debug)]\nenum E { A, B }", 0),
    ("#[derive(Debug)]\nstruct Desc { token_label: String, token_id: String,"
     " master_key_posture: String, signature_type: String }", 0),
    # Enum named variants carry field names exactly like structs: a derived
    # Debug prints them, so each secret-named variant field is a finding.
    ("#[derive(Debug)]\nenum Login { Password { password: String },"
     " Pin { pin: u32 } }", 2),
    ("#[derive(Debug)]\nenum Ok { Has { has_password: bool,"
     " token_label: String }, Tuple(String), Unit }", 0),
    ("#[cfg_attr(test, derive(Debug))]\nenum T { K { api_key: String } }", 1),
    ("#[derive(Clone)]\nenum NoDebug { K { secret: String } }", 0),
    # The enum scan must not swallow a following struct's own derive.
    ("#[derive(Debug)]\nenum E { A { name: String } }\n"
     "#[derive(Debug)]\nstruct S { password: String }", 1),
]


def self_test() -> int:
    failures = 0
    for idx, (src, expected) in enumerate(SELF_TEST_CASES):
        got = scan_source(src, f"fixture{idx}.rs")
        if len(got) != expected:
            failures += 1
            print(f"self-test case {idx}: expected {expected} finding(s), "
                  f"got {len(got)}: {got}")
    if failures:
        print(f"check-secret-debug self-test: {failures} failure(s)")
        return 1
    print(f"check-secret-debug self-test: {len(SELF_TEST_CASES)} cases ok")
    return 0


def main(argv: list[str]) -> int:
    if "--self-test" in argv:
        return self_test()
    root = Path(__file__).resolve().parents[2]
    if "--root" in argv:
        root = Path(argv[argv.index("--root") + 1])
    findings = scan_tree(root)
    for f in findings:
        print(f)
    if findings:
        print(f"check-secret-debug: {len(findings)} derived-Debug "
              f"secret field(s) -- redact or allowlist with a reason")
        return 1
    print("check-secret-debug: no derived Debug on secret-named fields")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
