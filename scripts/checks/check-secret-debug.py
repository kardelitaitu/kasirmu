#!/usr/bin/env python3
"""check-secret-debug.py -- no derived Debug on secret-bearing structs.

Wave 5 (2026-12-26) found 19 credential structs whose derived Debug would
print PINs, API keys and passwords into any future `{:?}` log or panic
(fixed in 068d9674f with hand-written redacted Debug). Nothing prevented
the next one. This gate scans Rust sources for `#[derive(... Debug ...)]`
(and `cfg_attr(..., derive(Debug))`) on structs with secret-named fields
and fails, naming the struct and field. Enum named variants are scanned
the same way: `enum Login { Password { password: String } }` with a
derived Debug prints the secret exactly like a struct would. Secret-named
tuple variants are judged like secret-named tuple structs (below):
`enum Login { Password(String) }` with a derived Debug prints the payload
just the same, and the named-variant scan alone never saw it. The remedy
is a hand-written redacted Debug impl, as in the Wave 5 fix.

Field-name matching is token-based (split on '_'): pin, password, passwd,
secret, token, signature, credential, otp, apikey, authorization,
bearer, sealed, plus the pairs api_key / private_key / session_key /
access_key. A bare `key` field of string/byte type also flags: the
sealed LAN identity row and the legacy CRL cleartext licence key both
hid behind that exact name (fixed 6a5518239 and the CRL twin), while
qualified names (type_key, idempotency_key, public_key) do not. A bare
`url` field of string type flags too: webhook/gateway URLs carry
tokenised paths and queries (the local-API webhook twins redact
theirs; the cloud twin lagged), while qualified names (base_url,
download_url) do not. Tuple structs have no field names, so the type
name is judged instead: a derived Debug on a secret-named tuple
struct (`MetricsAdminKey(Option<String>)`, `MasterKeyBytes([u8; 32])`)
with a string/byte inner type flags. Names that merely
*describe* a secret are exempt: has_/is_/needs_ prefixes and
_count/_present/_verified/_valid/_expired/_len/_length suffixes, and
bool-typed fields (a flag cannot hold the secret). A numeric pin still
flags: the name is the signal, not the type.

Usage:
  check-secret-debug.py [--root DIR]
  check-secret-debug.py --self-test
"""
from __future__ import annotations

import contextlib
import io
import re
import sys
import tempfile
from pathlib import Path

SECRET_TOKENS = {
    "pin", "password", "passwd", "secret", "token", "signature",
    "credential", "credentials", "otp", "apikey", "authorization",
    "bearer", "sealed",
}
SECRET_PAIRS = {("api", "key"), ("private", "key"), ("session", "key"),
                ("access", "key"), ("signing", "key"), ("master", "key"),
                # card_number is a bearer credential (gift-card balance
                # redeems by number alone); the audit redactor already
                # treats the pair as sensitive.
                ("card", "number")}
EXEMPT_PREFIXES = ("has_", "is_", "needs_", "requires_")
EXEMPT_SUFFIXES = ("_count", "_present", "_verified", "_valid",
                   "_expired", "_len", "_length", "_set", "_configured",
                   "_label", "_id", "_posture", "_type")

# (relative path, struct, field) -> reason. Keep empty unless a field is
# proven non-secret; every entry needs a reason a reviewer can check.
# The bare-`key` entries below were each read at their definition: a
# feature/workspace/settings/storage key NAME or a device PUBLIC key,
# never key material.
ALLOWLIST: dict[tuple[str, str, str], str] = {
    ("crates/kasirmu-bridge/src/features.rs", "FeatureDto", "key"):
        "feature-flag kebab key, e.g. simple-retail",
    ("crates/kasirmu-bridge/src/features.rs", "SetFeatureArgs", "key"):
        "feature-flag kebab key naming the toggle",
    ("crates/kasirmu-bridge/src/lan_peers.rs", "PendingLanPeerDto", "key"):
        "device static PUBLIC key, lowercase hex",
    ("crates/kasirmu-bridge/src/lan_peers.rs", "LanPeerKeyArgs", "key"):
        "device static PUBLIC key, hex",
    ("platform/core/src/settings_dto.rs", "UserPrefEntry", "key"):
        "user-preference name in a key-value pair",
    ("crates/kasirmu-bridge/src/workspaces.rs", "WorkspaceTypeDto", "key"):
        "workspace-type key name",
    ("crates/kasirmu-cli/src/cli.rs", "SettingsAction", "key"):
        "settings key name, e.g. store.name (value is the sibling field)",
    ("crates/kasirmu-cli/src/commands/rekey.rs", "SweepTarget", "key"):
        "stored settings key NAME; the type carries no value by design",
    ("crates/kasirmu-core/src/db/workspaces.rs", "WorkspaceRow", "key"):
        "workspace-type key name",
    ("crates/kasirmu-core/src/db/workspaces.rs", "WorkspaceTypeRow", "key"):
        "workspace-type key name, e.g. restaurant-pos",
    ("crates/kasirmu-lan/src/enrolment.rs", "PendingLanPeer", "key"):
        "device static PUBLIC key, lowercase hex",
    ("crates/kasirmu-media/src/pipeline.rs", "MediaVariant", "key"):
        "media storage path key",
    ("crates/kasirmu-media/src/storage.rs", "StoredMedia", "key"):
        "media storage path key",
    # Bare-`url` entries read at their definitions: a canonicalised
    # licence origin (normalize_origin refuses userinfo/query/fragment)
    # and a public APK download URL from the update manifest.
    ("crates/kasirmu-license/src/server_origin.rs",
     "ResolvedServerOrigin", "url"):
        "canonical origin, userinfo/query/fragment refused upstream",
    ("apps/mobile-tauri/src/commands/updater.rs",
     "AndroidPlatformAsset", "url"):
        "public APK download URL, sha256-pinned in same manifest",
    # Secret-named tuple-variant entries, read at their definitions and
    # producers: each String is a diagnostic message (or a permission
    # key NAME), never signature or key material.
    ("crates/kasirmu-core/src/error.rs", "CoreError",
     "(tuple:InvalidSubscriptionSignature)"):
        "diagnostic message about a bad subscription signature",
    ("crates/kasirmu-license/src/error.rs", "LicenseError",
     "(tuple:InvalidSubscriptionSignature)"):
        "diagnostic message about a bad subscription signature",
    ("crates/kasirmu-plugin/src/error.rs", "PluginError",
     "(tuple:Signature)"):
        "diagnostic message about plugin signature verification",
    ("platform/core/src/permission_registry.rs", "RegistryError",
     "(tuple:UnknownKey)"):
        "unregistered permission key name, e.g. sales.void",
}


def string_like(type_text: str) -> bool:
    """True when a type can hold runtime secret material as text/bytes.

    A handle type or a &'static str literal (already in the source
    tree) cannot leak a runtime secret.
    """
    t = type_text.strip()
    if "'static str" in t:
        return False
    return ("String" in t or "Vec<u8>" in t or "[u8" in t
            or re.search(r"(?<![A-Za-z])str(?![A-Za-z])", t) is not None)


def secret_field(name: str, type_text: str) -> bool:
    if name.startswith(EXEMPT_PREFIXES) or name.endswith(EXEMPT_SUFFIXES):
        return False
    if type_text.strip() == "bool":
        return False
    if name in ("key", "url"):
        # Bare `key` hid a sealed private-key row and a cleartext
        # licence key; bare `url` hid tokenised webhook URLs.
        return string_like(type_text)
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
            part, re.DOTALL)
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


def tuple_variants(body: str) -> list[tuple[str, list[str]]]:
    """(variant, inner types) for tuple variants at enum top level.

    Segment on top-level commas first: a regex hunt for `Name(` would
    also match a type named inside another variant payload
    (`Other(ApiToken)`) and judge a variant that does not exist.
    Angle brackets need no depth of their own -- commas inside a
    tuple payload sit within its parentheses, and named-variant
    commas within its braces.
    """
    out = []
    depth = 0
    start = 0
    parts = []
    for i, ch in enumerate(body):
        if ch in "{[(":
            depth += 1
        elif ch in "}])":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(body[start:i])
            start = i + 1
    parts.append(body[start:])
    for part in parts:
        part = re.sub(r"#\[[^\]]*\]", " ", part).strip()
        m = re.match(r"([A-Z][A-Za-z0-9_]*)\s*\((.*)\)$", part, re.S)
        if m:
            out.append((m.group(1), tuple_inner_types(m.group(2))))
    return out


def camel_tokens(name: str) -> list[str]:
    """`MetricsAdminKey` -> [metrics, admin, key]; `Hash16` -> [hash16]."""
    spaced = re.sub(r"(?<=[a-z0-9])(?=[A-Z])", " ", name)
    spaced = re.sub(r"(?<=[A-Z])(?=[A-Z][a-z])", " ", spaced)
    return [t.lower() for t in spaced.split()]


def secret_type_name(name: str) -> bool:
    """True when a tuple struct's own name says it wraps a secret."""
    tokens = camel_tokens(name)
    if any(t in SECRET_TOKENS for t in tokens):
        return True
    if tokens and tokens[-1] == "key":
        return True
    return any(tuple(tokens[i:i + 2]) in SECRET_PAIRS
               for i in range(len(tokens) - 1))


def tuple_inner_types(body: str) -> list[str]:
    """Top-level inner types of a tuple struct `(A, pub B)` body."""
    parts, depth, start = [], 0, 0
    for i, ch in enumerate(body):
        if ch in "{[(<":
            depth += 1
        elif ch in "}])>":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(body[start:i])
            start = i + 1
    parts.append(body[start:])
    out = []
    for part in parts:
        part = re.sub(r"#\[[^\]]*\]", " ", part).strip()
        part = re.sub(r"^pub(?:\([^)]*\))?\s+", "", part)
        if part:
            out.append(part)
    return out


def _is_debug_derive(derive) -> bool:
    return "Debug" in [t.strip() for t in derive.group(1).split(",")]


def _next_item(clean: str, derive):
    # The item the derive decorates: next struct/enum after any
    # intervening attributes. Bail if something else comes first.
    rest = clean[derive.end():derive.end() + 4000]
    sm = ITEM_RE.search(rest)
    if not sm:
        return None
    between = rest[:sm.start()]
    if re.search(r"\b(fn|impl|trait|type|const|static|mod)\b", between):
        return None
    return sm


def _judged_fields(clean: str, derive) -> tuple[str, int, list] | None:
    """(item, brace_offset, judged fields) for one derive match, or None.

    None covers every bail: not a Debug derive, no struct/enum after
    the derive, another item kind in between, or a tuple/unit item
    with no field names to judge.
    """
    if not _is_debug_derive(derive):
        return None
    sm = _next_item(clean, derive)
    if not sm:
        return None
    if sm.group(3) != "{":
        return None  # tuple/unit items: no field names to judge
    kind, item = sm.group(1), sm.group(2)
    brace = derive.end() + sm.end() - 1
    body = clean[brace + 1:matching_brace(clean, brace)]
    if kind == "enum":
        judged = [(f"enum {item} variant {variant}", name, type_text)
                  for variant, name, type_text in variant_fields(body)]
    else:
        judged = [(f"struct {item}", name, type_text)
                  for name, type_text in named_fields(body)]
    return item, brace, judged


def _matching_paren(clean: str, open_idx: int) -> int:
    depth = 0
    for i in range(open_idx, len(clean)):
        if clean[i] == "(":
            depth += 1
        elif clean[i] == ")":
            depth -= 1
            if depth == 0:
                return i
    return len(clean)


def _tuple_struct_finding(clean: str, derive, rel: str) -> str | None:
    # Tuple structs have no field names to judge, so
    # _judged_fields bails on them; judge the type name
    # and inner types here instead.
    if not _is_debug_derive(derive):
        return None
    sm = _next_item(clean, derive)
    if not sm:
        return None
    kind, item = sm.group(1), sm.group(2)
    if sm.group(3) != "(" or kind != "struct" \
            or not secret_type_name(item):
        return None
    open_idx = derive.end() + sm.end() - 1
    close_idx = _matching_paren(clean, open_idx)
    inners = tuple_inner_types(clean[open_idx + 1:close_idx])
    if not any(string_like(t) for t in inners):
        return None
    if (rel, item, "(tuple)") in ALLOWLIST:
        return None
    line = clean.count("\n", 0, open_idx) + 1
    return (f"{rel}:{line}: struct {item} derives Debug as a "
            f"secret-named tuple struct -- write a redacted Debug "
            f"impl instead (see 068d9674f)")


def _named_field_findings(clean: str, rel: str, item: str, brace: int,
                          judged: list) -> list[str]:
    findings = []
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



def _tuple_variant_findings(clean: str, derive, rel: str) -> list[str]:
    # Secret-named tuple variants print their payload exactly like a
    # secret-named tuple struct; the named-variant scan in
    # _judged_fields never saw them.
    if not _is_debug_derive(derive):
        return []
    sm = _next_item(clean, derive)
    if not sm:
        return []
    kind, item = sm.group(1), sm.group(2)
    if kind != "enum" or sm.group(3) != "{":
        return []
    brace = derive.end() + sm.end() - 1
    body = clean[brace + 1:matching_brace(clean, brace)]
    findings = []
    for variant, inners in tuple_variants(body):
        if not secret_type_name(variant):
            continue
        if not any(string_like(t) for t in inners):
            continue
        if (rel, item, f"(tuple:{variant})") in ALLOWLIST:
            continue
        line = clean.count("\n", 0, brace) + 1
        findings.append(
            f"{rel}:{line}: enum {item} variant {variant} derives "
            f"Debug as a secret-named tuple variant -- write a "
            f"redacted Debug impl instead (see 068d9674f)")
    return findings

def scan_source(src: str, rel: str) -> list[str]:
    clean = strip_comments_and_strings(src)
    findings = []
    for m in DERIVE_RE.finditer(clean):
        resolved = _judged_fields(clean, m)
        if resolved is None:
            finding = _tuple_struct_finding(clean, m, rel)
            if finding is not None:
                findings.append(finding)
            continue
        item, brace, judged = resolved
        findings += _named_field_findings(clean, rel, item, brace, judged)
        findings += _tuple_variant_findings(clean, m, rel)
    return findings


SCAN_BASES = ("crates", "apps", "modules", "platform")


def scan_tree(root: Path) -> tuple[list[str], int, list[str]]:
    """(findings, files_read, scan_errors).

    A missing scan root or an unreadable file is a scan error, never a
    silent skip: "no findings" over a tree nobody read is exactly how a
    renamed directory turns this gate into a green no-op (the census-floor
    failure check-scratch-leaks.py already refuses). main() fails closed
    (exit 2) on any scan error or on zero files read.
    """
    findings: list[str] = []
    errors: list[str] = []
    files_read = 0
    for base in SCAN_BASES:
        if not (root / base).is_dir():
            errors.append(f"missing scan root: {root / base}")
            continue
        for path in sorted((root / base).rglob("*.rs")):
            if "target" in path.parts:
                continue
            rel = str(path.relative_to(root))
            try:
                src = path.read_text(encoding="utf-8", errors="replace")
            except OSError as exc:
                errors.append(f"unreadable source: {path}: {exc}")
                continue
            files_read += 1
            findings += scan_source(src, rel)
    return findings, files_read, errors


SELF_TEST_CASES = [
    # (source, expect_findings)
    ("#[derive(Debug)]\nstruct Login { username: String, pin: String }", 1),
    (("#[derive(Clone, Debug, Serialize)]\npub struct Cfg {\n"
     "    pub api_key: String,\n    pub has_api_key: bool,\n}"), 1),
    (("#[derive(Debug)]\nstruct Ok { has_password: bool, token_count: u32,"
     " signature_verified: bool }"), 0),
    (("struct Manual { password: String }\n"
     "impl std::fmt::Debug for Manual { fn fmt(&self, f: &mut "
     "std::fmt::Formatter) -> std::fmt::Result { write!(f, \"Manual\") } }"),
     0),
    ("#[derive(Clone)]\nstruct NoDebug { secret: String }", 0),
    ("#[cfg_attr(test, derive(Debug))]\nstruct T { session_token: String }",
     1),
    (("#[derive(Debug)]\nstruct Nested { inner: Inner, name: String }\n"
     "struct Inner { password: String }"), 0),
    (("// #[derive(Debug)] struct Fake { pin: String }\n"
     "#[derive(Debug)]\nstruct Real { name: String }"), 0),
    (("#[derive(Debug)]\npub(crate) struct Pair { private_key: Vec<u8>,"
     " public_key: Vec<u8> }"), 1),
    ("#[derive(Debug)]\nstruct NumPin { pin: u32 }", 1),
    ("#[derive(Debug)]\nstruct Card { card_number: String }", 1),
    ("#[derive(Debug)]\nstruct CardRef { card_number_id: String }", 0),
    ("#[derive(Debug)]\nenum E { A, B }", 0),
    (("#[derive(Debug)]\nstruct Desc { token_label: String, token_id: String,"
     " master_key_posture: String, signature_type: String }"), 0),
    # Enum named variants carry field names exactly like structs: a derived
    # Debug prints them, so each secret-named variant field is a finding.
    (("#[derive(Debug)]\nenum Login { Password { password: String },"
     " Pin { pin: u32 } }"), 2),
    (("#[derive(Debug)]\nenum Ok { Has { has_password: bool,"
     " token_label: String }, Tuple(String), Unit }"), 0),
    ("#[cfg_attr(test, derive(Debug))]\nenum T { K { api_key: String } }", 1),
    ("#[derive(Clone)]\nenum NoDebug { K { secret: String } }", 0),
    # Bare `key` of string/byte type flags (sealed identity row, legacy
    # CRL cleartext key); qualified names and non-string handles do not.
    ("#[derive(Debug)]\nstruct IdentityRows { cert: Option<String>,"
     " key: Option<String> }", 1),
    ("#[derive(Debug)]\nstruct CrlEntry { key: String, key_hash: String }", 1),
    ("#[derive(Debug)]\nenum Act { Get { key: String } }", 1),
    ("#[derive(Debug)]\nstruct Qualified { type_key: String,"
     " idempotency_key: String, public_key: Vec<u8> }", 0),
    ("#[derive(Debug)]\nstruct Handle { key: RegistryKey }", 0),
    ("#[derive(Debug)]\nstruct Literal { key: &'static str }", 0),
    ("#[derive(Debug)]\nstruct Hdr { authorization: String,"
     " sealed: String }", 2),
    # Bare `url` flags (tokenised webhook URL); qualified names and
    # non-string handles do not.
    ("#[derive(Debug)]\nstruct Endpoint { url: String }", 1),
    ("#[derive(Debug)]\nstruct Hook { url: Option<String> }", 1),
    ("#[derive(Debug)]\nstruct Qualified { base_url: String,"
     " download_url: String }", 0),
    ("#[derive(Debug)]\nstruct Handle { url: Url }", 0),
    ("#[derive(Debug)]\nenum Act { Go { url: String } }", 1),
    # Secret-named tuple structs flag on type name + string/byte inner;
    # plain id/handle tuples and manual Debug do not.
    ("#[derive(Clone, Debug)]\nstruct MetricsAdminKey(Option<String>);", 1),
    ("#[derive(Debug)]\nstruct MasterKeyBytes([u8; 32]);", 1),
    ("#[derive(Debug)]\nstruct ApiToken(String);", 1),
    ("#[derive(Debug)]\nstruct UserId(String);", 0),
    ("#[derive(Debug)]\nstruct Capability(String);", 0),
    ("#[derive(Debug)]\nstruct SigningKeyHandle(u64);", 0),
    ("#[derive(Clone)]\nstruct AdminKey(Option<String>);", 0),
    # The enum scan must not swallow a following struct's own derive.
    ("#[derive(Debug)]\nenum E { A { name: String } }\n"
     "#[derive(Debug)]\nstruct S { password: String }", 1),
    # Secret-named tuple variants print their payload exactly like a
    # secret-named tuple struct; the named-variant scan never saw them
    # (measured: Password(String) scanned clean before this pin).
    ("#[derive(Debug)]\nenum Login { Password(String) }", 1),
    ("#[derive(Debug)]\nenum Login { ApiKey(String),"
     " SessionToken(Option<String>) }", 2),
    ("#[derive(Debug)]\nenum Wrap { MasterKeyBytes([u8; 32]),"
     " CardNumber(String) }", 2),
    ("#[cfg_attr(test, derive(Debug))]\nenum T { Secret(String) }", 1),
    ("#[derive(Debug)]\nenum E { #[error(\"bad\")] Password(String) }", 1),
    ("#[derive(Debug)]\nenum E {\n    Password(\n        String,\n    ),\n}", 1),
    # Plain tuple variants, unit variants and non-string inners stay
    # clean; a secret-named TYPE inside a plain variant is no variant.
    ("#[derive(Debug)]\nenum Ok { Tuple(String), UserId(String),"
     " SigningKeyHandle(u64), Password, Other(ApiToken) }", 0),
    ("#[derive(Clone)]\nenum NoDebug { Password(String) }", 0),
    # Named and tuple secret variants in one enum both count.
    ("#[derive(Debug)]\nenum Mix { A { password: String },"
     " ApiKey(String) }", 2),
]


def _make_tree(root: Path, bases: tuple[str, ...],
               files: dict[str, str]) -> Path:
    for base in bases:
        (root / base).mkdir(parents=True, exist_ok=True)
    for rel, src in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(src, encoding="utf-8")
    return root


def self_test_tree() -> list[str]:
    """Fail-closed cases: a gate that cannot scan must not report clean."""
    clean = "#[derive(Debug)]\nstruct Ok { name: String }\n"
    dirty = "#[derive(Debug)]\nstruct Login { password: String }\n"
    failures: list[str] = []
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        unreadable = _make_tree(base / "unreadable", SCAN_BASES,
                                {"crates/ok.rs": clean})
        (unreadable / "crates" / "x.rs").mkdir()
        cases = [
            ("missing root", ["--root", str(base / "does-not-exist")], 2),
            ("empty root", ["--root", str(_make_tree(
                base / "empty", (), {}))], 2),
            ("zero .rs files", ["--root", str(_make_tree(
                base / "zero", SCAN_BASES, {}))], 2),
            ("partial roots", ["--root", str(_make_tree(
                base / "partial", ("crates",),
                {"crates/x.rs": clean}))], 2),
            ("unreadable source", ["--root", str(unreadable)], 2),
            ("clean tree", ["--root", str(_make_tree(
                base / "clean", SCAN_BASES, {"crates/x.rs": clean}))], 0),
            ("dirty tree", ["--root", str(_make_tree(
                base / "dirty", SCAN_BASES, {"crates/x.rs": dirty}))], 1),
            ("--root without value", ["--root"], 2),
            ("unknown flag", ["--bogus-flag"], 2),
            ("--self-test with extra arg", ["--self-test", "extra"], 2),
        ]
        for label, argv, expected in cases:
            with contextlib.redirect_stdout(io.StringIO()), \
                    contextlib.redirect_stderr(io.StringIO()):
                got = main(argv)
            if got != expected:
                failures.append(
                    f"tree case {label!r}: expected exit {expected}, "
                    f"got {got}")
    return failures


def self_test() -> int:
    failures = 0
    for idx, (src, expected) in enumerate(SELF_TEST_CASES):
        got = scan_source(src, f"fixture{idx}.rs")
        if len(got) != expected:
            failures += 1
            print(f"self-test case {idx}: expected {expected} finding(s), "
                  f"got {len(got)}: {got}")
    # An allowlisted bare-`key` site scans clean under its real path.
    allowed = scan_source(
        "#[derive(Debug)]\nstruct PendingLanPeer { key: String }",
        "crates/kasirmu-lan/src/enrolment.rs")
    if allowed:
        failures += 1
        print(f"self-test allowlist case: expected 0 findings, "
              f"got {allowed}")
    allowed_variant = scan_source(
        "#[derive(Debug)]\nenum PluginError { Signature(String) }",
        "crates/kasirmu-plugin/src/error.rs")
    if allowed_variant:
        failures += 1
        print(f"self-test allowlist variant case: expected 0 findings, "
              f"got {allowed_variant}")
    tree_failures = self_test_tree()
    for failure in tree_failures:
        print(f"self-test {failure}")
    failures += len(tree_failures)
    if failures:
        print(f"check-secret-debug self-test: {failures} failure(s)")
        return 1
    print(f"check-secret-debug self-test: {len(SELF_TEST_CASES)} source "
          f"cases + 10 tree/arg cases ok")
    return 0


def main(argv: list[str]) -> int:
    if argv == ["--self-test"]:
        return self_test()
    if not argv:
        root = Path(__file__).resolve().parents[2]
    elif len(argv) == 2 and argv[0] == "--root":
        root = Path(argv[1])
    else:
        print("usage: check-secret-debug.py [--root DIR | --self-test]",
              file=sys.stderr)
        return 2
    findings, files_read, errors = scan_tree(root)
    if errors or files_read == 0:
        print("check-secret-debug: SCAN READ NOTHING OR BROKE -- refusing "
              "to report a clean tree nobody fully read", file=sys.stderr)
        for error in errors:
            print(f"  {error}", file=sys.stderr)
        if files_read == 0:
            print(f"  0 .rs file(s) read under {root} "
                  f"({', '.join(SCAN_BASES)})", file=sys.stderr)
        return 2
    for f in findings:
        print(f)
    if findings:
        print(f"check-secret-debug: {len(findings)} derived-Debug "
              f"secret field(s) -- redact or allowlist with a reason")
        return 1
    print("check-secret-debug: no derived Debug on secret-named fields "
          f"({files_read} .rs files scanned)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
