#!/usr/bin/env python3
"""verify-redirect-policy.py -- outbound clients refuse redirects/proxies.

WHY
===
A credential- or body-bearing outbound client that follows redirects can
be re-aimed by a 3xx answer: reqwest follows up to 10 hops by default and
strips only its known sensitive headers cross-host, so a 307 can carry a
custom credential header and the preserved body to a second origin; Go
copies custom headers to the redirect target and re-sends the body on
307/308; fetch follows by default too. An honoured environment/system
proxy is the same re-aiming without a 3xx, and receives credentials in
cleartext on an http base. The redirect census (2026-12-28) hardened
every production client door by door; this gate is the census that keeps
the next door from quietly reopening the hole, mirroring
verify-identity-helpers.py.

WHAT IT GRADES
==============
Production code only; test files and #[cfg(test)] code are exempt.

  Rust (crates/, apps/, modules/, platform/, foundation/):
    every reqwest Client::builder() chain -- qualified, blocking, a
    bare Client imported from reqwest, or a name bound to either by a
    type alias -- must set
    .no_proxy() and .redirect(Policy::none()) in the initial builder
    chain. Hardening added by later statements is not credited: the
    chain is the census-readable shape every current site uses, and a
    split chain is indistinguishable from a forgotten one at a glance.
    A custom redirect policy is a finding even when it is the validated
    updater exception, so the exception stays visible in the baseline.
    Client::new(), Client::default(), ClientBuilder::new() and
    reqwest::get() are findings outright: none can carry the policy.
    A .proxy(...) call after .no_proxy() re-enables the proxy and is
    graded as such; the last .redirect(...) in the chain wins, as it
    does in reqwest.
  Go (apps/license-server/, the only Go tree):
    http.Client{ literals may exist only inside outboundClient
    (outbound_client.go) and the standalone healthcheck pin
    (healthcheck.go). Both pins must keep CheckRedirect returning
    http.ErrUseLastResponse and a transport with Proxy = nil; a pin
    that loses either half is a finding. http.Get/Post/Head/PostForm,
    http.DefaultClient and http.DefaultTransport outside the pins are
    findings: each is a redirect-following, proxy-honouring client
    with no literal for the census to grade. new(http.Client) and a
    var-declared http.Client are findings anywhere, pins included: a
    zero-value client follows redirects and honours the environment
    proxy, and no literal exists for the pin grading to see.
  Website worker (website/worker.ts):
    every global fetch(...) -- bare, globalThis.fetch or self.fetch,
    which are the same global -- must carry an inline redirect: 'manual'.
    An options object built elsewhere is not credited, for the same
    census-readability reason as the Rust split chain. Member calls
    (env.ASSETS.fetch, the same-origin static-asset binding) and the
    handler's own fetch method definition are not outbound fetches.

BASELINE
========
scripts/redirect-policy-baseline.json records today's exceptions, each
with a reason. It is SHRINK-ONLY: when an exception is hardened away,
its entry must be deleted in the same change -- a stale entry (no
matching finding) FAILS, so the list cannot silently keep covering a
site that later grows back. Adding an entry is a reviewed decision
recorded in its reason, not a way to silence the gate. Entries are
keyed by path + kind + enclosing fn + detail (never line numbers,
which drift), with an optional count when one key matches more than
once. The detail names the exact policy shape (for the updater:
redirect=custom:update_redirect_policy,no_proxy=present), so dropping
no_proxy from a baselined exception changes its key and fails instead
of hiding inside the old entry. `--list` prints the current census of
findings as JSON to seed or audit the baseline.

Exit 0 clean, 1 finding(s), 2 usage / unreadable baseline / empty corpus.

Usage:
  verify-redirect-policy.py [--root DIR] [--baseline PATH] [--list]
  verify-redirect-policy.py --self-test
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

RUST_BASES = ("crates", "apps", "modules", "platform", "foundation")
GO_BASE = "apps/license-server"
WORKER_REL = "website/worker.ts"
BASELINE_REL = "scripts/redirect-policy-baseline.json"
GO_PINS = {
    "apps/license-server/outbound_client.go": "outboundClient",
    "apps/license-server/healthcheck.go": "main",
}

RAW_STRING_RE = re.compile(r"b?r(#+)\"|b?r\"")
CHAR_RE = re.compile(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^'\\])'")
CFG_TEST_RE = re.compile(
    r"#\[cfg\(([^)]*)\)\]\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?"
    r"(mod\s+[a-z_]+\s*\{|fn\s+[a-z_][a-z0-9_]*\s*(?:<[^>{]*>)?\s*\()")
FN_RE = re.compile(r"\bfn\s+([a-z_][a-z0-9_]*)\s*(?:<[^>{]*>)?\s*\(")
GO_FUNC_RE = re.compile(r"^func\s+(?:\([^)]*\)\s*)?([A-Za-z_][A-Za-z0-9_]*)\s*\(",
                        re.MULTILINE)
TS_FUNC_RE = re.compile(
    r"(?:async\s+)?function\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*\("
    r"|(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*"
    r"(?:async\s*)?\([^)]*\)\s*(?::[^=]+)?=>")


def _repo_root() -> Path:
    here = Path(__file__).resolve().parent
    try:
        proc = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"], cwd=here,
            capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.SubprocessError):
        return here.parents[1]
    if proc.returncode != 0 or not (proc.stdout or "").strip():
        return here.parents[1]
    return Path(proc.stdout.strip()).resolve()


def _blank(out: list[str], a: int, b: int) -> None:
    for k in range(a, min(b, len(out))):
        if out[k] != "\n":
            out[k] = " "


def _at_word_boundary(src: str, i: int) -> bool:
    return i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")


def _rust_block_comment_end(src: str, i: int) -> int:
    depth, j, n = 1, i + 2, len(src)
    while j < n and depth:
        if src[j:j + 2] == "/*":
            depth += 1
            j += 2
        elif src[j:j + 2] == "*/":
            depth -= 1
            j += 2
        else:
            j += 1
    return j


def _rust_raw_string_end(src: str, i: int) -> int | None:
    m = RAW_STRING_RE.match(src, i)
    if not m or not _at_word_boundary(src, i):
        return None
    close = '"' + (m.group(1) or "")
    j = src.find(close, m.end())
    return len(src) if j < 0 else j + len(close)


def _rust_string_end(src: str, i: int) -> int | None:
    n = len(src)
    if src[i] == '"':
        j = i + 1
    elif src[i] == "b" and i + 1 < n and src[i + 1] == '"' and _at_word_boundary(src, i):
        j = i + 2
    else:
        return None
    while j < n:
        if src[j] == "\\":
            j += 2
            continue
        if src[j] == '"':
            return j + 1
        j += 1
    return j


def _rust_literal_end(src: str, i: int) -> int | None:
    """End offset of the comment/literal starting at i, or None."""
    two = src[i:i + 2]
    if two == "//":
        j = src.find("\n", i)
        return len(src) if j < 0 else j
    if two == "/*":
        return _rust_block_comment_end(src, i)
    end = _rust_raw_string_end(src, i)
    if end is not None:
        return end
    end = _rust_string_end(src, i)
    if end is not None:
        return end
    if src[i] == "'":
        m2 = CHAR_RE.match(src, i)
        if m2:
            return m2.end()
    return None


def strip_rust(src: str) -> str:
    """Blank comments and string/char/raw-string literals, preserving
    offsets and newlines. A pin test asserting on the text
    "reqwest::Client::builder()" must not census as a builder."""
    out = list(src)
    i, n = 0, len(src)
    while i < n:
        end = _rust_literal_end(src, i)
        if end is None:
            i += 1
            continue
        _blank(out, i, end)
        i = end
    return "".join(out)


def strip_go(src: str) -> str:
    """Blank Go comments, interpreted/raw strings and rune literals."""
    out = list(src)
    i, n = 0, len(src)
    while i < n:
        two = src[i:i + 2]
        if two == "//":
            j = src.find("\n", i)
            j = n if j < 0 else j
            _blank(out, i, j)
            i = j
            continue
        if two == "/*":
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            _blank(out, i, j)
            i = j
            continue
        if src[i] == "`":
            j = src.find("`", i + 1)
            j = n if j < 0 else j + 1
            _blank(out, i, j)
            i = j
            continue
        if src[i] in "\"'":
            quote, j = src[i], i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == quote or src[j] == "\n":
                    j += 1
                    break
                j += 1
            _blank(out, i, j)
            i = j
            continue
        i += 1
    return "".join(out)


def strip_ts(src: str) -> str:
    """Blank TS comments and string/template contents, preserving
    offsets. The redirect mode literals survive as bare tokens
    (manual/follow/error) so the fetch grading can read them; every
    other string is blanked so a fetch( inside a string or a comment
    cannot census. Template ${...} expressions are blanked with the
    template: no production fetch hides inside one, and the census
    grades the call that contains the template, not its contents."""
    out = list(src)
    i, n = 0, len(src)
    while i < n:
        two = src[i:i + 2]
        if two == "//":
            j = src.find("\n", i)
            j = n if j < 0 else j
            _blank(out, i, j)
            i = j
            continue
        if two == "/*":
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            _blank(out, i, j)
            i = j
            continue
        if src[i] in "\"'`":
            quote, j = src[i], i + 1
            while j < n:
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == quote:
                    j += 1
                    break
                if quote != "`" and src[j] == "\n":
                    break
                j += 1
            inner = src[i + 1:max(i + 1, j - 1)]
            if inner not in ("manual", "follow", "error"):
                _blank(out, i, j)
            else:
                _blank(out, i, i + 1)
                _blank(out, j - 1, j)
            i = j
            continue
        i += 1
    return "".join(out)


def matching(src: str, open_idx: int, pair: str = "()") -> int:
    """Index of the close matching src[open_idx], or len(src)."""
    open_c, close_c = pair
    depth = 0
    for i in range(open_idx, len(src)):
        if src[i] == open_c:
            depth += 1
        elif src[i] == close_c:
            depth -= 1
            if depth == 0:
                return i
    return len(src)


def line_of(src: str, idx: int) -> int:
    return src.count("\n", 0, idx) + 1


def fn_spans(clean: str, pattern: re.Pattern) -> list[dict]:
    """Named function definitions with body spans, for site naming."""
    spans = []
    for m in pattern.finditer(clean):
        name = next((g for g in m.groups() if g), None)
        if not name:
            continue
        paren = clean.find("(", m.start(), m.end() + 1)
        if paren < 0:
            continue
        close = matching(clean, paren)
        brace, j = None, close + 1
        while j < len(clean) and j < close + 1200:
            if clean[j] == "{":
                brace = j
                break
            if clean[j] == ";":
                break
            j += 1
        if brace is None:
            continue
        spans.append({"name": name, "start": m.start(),
                      "end": matching(clean, brace, "{}")})
    return spans


def enclosing(spans: list[dict], idx: int) -> str:
    """Innermost named fn containing idx, or '-' at module level."""
    best = None
    for s in spans:
        if s["start"] <= idx <= s["end"]:
            if best is None or s["start"] > best["start"]:
                best = s
    return best["name"] if best else "-"


def is_test_path(rel: str) -> bool:
    return (rel.endswith("_tests.rs") or rel.endswith("_proptests.rs")
            or rel.endswith("_test.go")
            or "/tests/" in rel or rel.startswith("tests/")
            or "/__tests__/" in rel or ".test." in rel)


def finding(rel: str, kind: str, site: str, detail: str,
            line: int, why: str) -> dict:
    return {"path": rel, "kind": kind, "site": site, "detail": detail,
            "line": line, "why": why}


# ---------------------------------------------------------------- Rust

def rust_test_spans(clean: str) -> list[tuple[int, int]]:
    spans = []
    for m in CFG_TEST_RE.finditer(clean):
        cfg = m.group(1)
        if not re.search(r"\btest\b", cfg) or "not(test" in cfg.replace(" ", ""):
            continue
        if m.group(2).startswith("mod"):
            brace = m.end() - 1
            spans.append((m.start(), matching(clean, brace, "{}")))
        else:
            paren = clean.rfind("(", m.start(), m.end())
            close = matching(clean, paren)
            brace = clean.find("{", close, close + 800)
            if brace >= 0:
                spans.append((m.start(), matching(clean, brace, "{}")))
    return spans


def reqwest_client_names(clean: str) -> dict[str, str]:
    """Local names bound to reqwest's Client / ClientBuilder, mapped to
    which of the two each name is, so a bare `Client::builder()` is
    graded only when it really is reqwest's and a domain Client::new()
    is left alone. Two binding forms: a use declaration, and a type
    alias (`type Http = reqwest::Client;`) -- the alias compiles to
    the same constructors, so grading only the use form left
    `Http::new()` invisible to the census (measured 2026-12-29)."""
    names: dict[str, str] = {}
    for m in re.finditer(r"\buse\s+reqwest(?:::blocking)?::([^;]+);", clean):
        body = m.group(1).strip()
        items = []
        if body.startswith("{"):
            items = [p.strip() for p in body.strip("{}").split(",")]
        else:
            items = [body]
        for item in items:
            mm = re.match(r"(Client|ClientBuilder)(?:\s+as\s+([A-Za-z_][A-Za-z0-9_]*))?$",
                          item)
            if mm:
                names[mm.group(2) or mm.group(1)] = mm.group(1)
    for m in re.finditer(
            r"\btype\s+([A-Za-z_][A-Za-z0-9_]*)\s*=\s*"
            r"reqwest::(?:blocking::)?(Client|ClientBuilder)\s*;",
            clean):
        names[m.group(1)] = m.group(2)
    # An alias of an already-bound name binds the same type.
    for m in re.finditer(
            r"\btype\s+([A-Za-z_][A-Za-z0-9_]*)\s*=\s*"
            r"([A-Za-z_][A-Za-z0-9_]*)\s*;",
            clean):
        if m.group(2) in names:
            names.setdefault(m.group(1), names[m.group(2)])
    return names


def builder_chain(clean: str, start: int) -> str:
    """The initial builder chain from just after `builder()` (or
    `ClientBuilder::new()`) to its .build(), statement end, or the
    close of the enclosing expression -- whichever comes first."""
    i, depth = start, 0
    while i < len(clean):
        ch = clean[i]
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            if depth == 0:
                break
            depth -= 1
        elif ch == ";" and depth == 0:
            break
        elif depth == 0 and clean.startswith(".build()", i):
            return clean[start:i + len(".build()")]
        i += 1
    return clean[start:i]


def call_args(chain: str, method: str) -> list[str]:
    """Argument text of every .method(...) call at chain level."""
    args = []
    for m in re.finditer(r"\." + method + r"\s*\(", chain):
        paren = chain.find("(", m.start())
        args.append(chain[paren + 1:matching(chain, paren)])
    return args


def grade_rust_builder(rel: str, site: str, line: int, chain: str) -> dict | None:
    # Proxy: the last of .no_proxy() / .proxy(...) in the chain wins.
    proxy_calls = [(m.start(), m.group(1)) for m in
                   re.finditer(r"\.(no_proxy|proxy)\s*\(", chain)]
    if not proxy_calls:
        proxy = "no_proxy=missing"
    elif proxy_calls[-1][1] == "no_proxy":
        proxy = "no_proxy=present"
    else:
        proxy = "no_proxy=overridden-by-proxy"
    redirects = call_args(chain, "redirect")
    if not redirects:
        redirect = "redirect=missing"
    else:
        arg = re.sub(r"\s+", "", redirects[-1])
        if re.fullmatch(r"(?:[A-Za-z_][A-Za-z0-9_]*::)*Policy::none\(\)", arg):
            redirect = "redirect=none"
        else:
            callee = re.match(r"((?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Za-z_][A-Za-z0-9_]*)",
                              arg)
            redirect = "redirect=custom:" + (callee.group(1) if callee else "closure")
    if proxy == "no_proxy=present" and redirect == "redirect=none":
        return None
    kind = ("rust-custom-redirect"
            if redirect.startswith("redirect=custom")
            and proxy == "no_proxy=present"
            else "rust-builder-unhardened")
    return finding(
        rel, kind, site, f"{redirect},{proxy}", line,
        "reqwest builder must set .no_proxy() and "
        ".redirect(Policy::none()) in its initial chain, or be recorded "
        "in the baseline with a reviewed reason")


def _rust_ctor_verdict(rel: str, site: str, line: int, label: str,
                       is_builder: bool, chain: str) -> tuple[dict | None, int]:
    """(finding or None, compliant count) for one reqwest constructor."""
    if is_builder:
        got = grade_rust_builder(rel, site, line, chain)
        return got, 0 if got else 1
    return finding(
        rel, "rust-plain-client", site, label, line,
        "a plain reqwest client follows redirects and honours "
        "proxies; build through Client::builder() with "
        ".no_proxy() and .redirect(Policy::none())"), 0


def scan_rust_source(src: str, rel: str) -> tuple[list[dict], int]:
    """(findings, compliant builder count) for one Rust file."""
    if is_test_path(rel):
        return [], 0
    clean = strip_rust(src)
    test_spans = rust_test_spans(clean)
    spans = fn_spans(clean, FN_RE)
    local_names = reqwest_client_names(clean)
    findings, compliant = [], 0

    def graded(idx: int) -> bool:
        return not any(a <= idx <= b for a, b in test_spans)

    def record(verdict: tuple[dict | None, int]) -> None:
        nonlocal compliant
        got, ok = verdict
        if got:
            findings.append(got)
        compliant += ok

    # Qualified constructors.
    ctor_re = re.compile(
        r"\breqwest::(?:blocking::)?(Client|ClientBuilder)::"
        r"(builder|new|default)\s*\(\s*\)"
        r"|\breqwest::(?:blocking::)?get\s*\(")
    seen: set[int] = set()
    for m in ctor_re.finditer(clean):
        if not graded(m.start()):
            continue
        seen.add(m.start())
        site = enclosing(spans, m.start())
        line = line_of(clean, m.start())
        if m.group(1) is None:
            findings.append(finding(
                rel, "rust-reqwest-get", site, "reqwest::get", line,
                "reqwest::get builds a redirect-following, proxy-honouring "
                "client; build a hardened Client instead"))
            continue
        record(_rust_ctor_verdict(
            rel, site, line, f"{m.group(1)}::{m.group(2)}",
            (m.group(1), m.group(2)) in (("Client", "builder"),
                                         ("ClientBuilder", "new")),
            builder_chain(clean, m.end())))
    # Bare constructors through a use declaration or a type alias.
    for name in sorted(local_names):
        kind = local_names[name]
        bare_re = re.compile(
            r"(?<![A-Za-z0-9_:])" + re.escape(name) +
            r"::(builder|new|default)\s*\(\s*\)")
        for m in bare_re.finditer(clean):
            if m.start() in seen or not graded(m.start()):
                continue
            record(_rust_ctor_verdict(
                rel, enclosing(spans, m.start()), line_of(clean, m.start()),
                f"{name}::{m.group(1)}",
                (kind == "Client" and m.group(1) == "builder")
                or (kind == "ClientBuilder" and m.group(1) == "new"),
                builder_chain(clean, m.end())))
    findings.sort(key=lambda f: f["line"])
    return findings, compliant


# ------------------------------------------------------------------ Go

def scan_go_source(src: str, rel: str) -> tuple[list[dict], int, int]:
    """(findings, pin literals graded, outboundClient call sites)."""
    if is_test_path(rel):
        return [], 0, 0
    clean = strip_go(src)
    spans = fn_spans(clean, GO_FUNC_RE)
    pin_fn = GO_PINS.get(rel)
    findings, pins = [], 0
    proxy_nil = bool(re.search(r"\.Proxy\s*=\s*nil\b|Proxy\s*:\s*nil\b", clean))
    # A composite literal attaches its brace (gofmt); the spaced form is
    # a return type (`*http.Client {` opens the fn body, not a client).
    for m in re.finditer(r"(?<!\*)\bhttp\.Client\{", clean):
        site = enclosing(spans, m.start())
        line = line_of(clean, m.start())
        brace = clean.find("{", m.start())
        literal = clean[brace:matching(clean, brace, "{}") + 1]
        if pin_fn is None or site != pin_fn:
            findings.append(finding(
                rel, "go-client-outside-helper", site, "http.Client{", line,
                "production http.Client literals belong only in "
                "outboundClient (outbound_client.go) or the healthcheck "
                "pin; call outboundClient instead"))
            continue
        pins += 1
        missing = []
        if not (re.search(r"\bCheckRedirect\s*:", literal)
                and "http.ErrUseLastResponse" in literal):
            missing.append("checkredirect-erruselastresponse")
        if not proxy_nil:
            missing.append("proxy-nil")
        if missing:
            findings.append(finding(
                rel, "go-pin-broken", site, "missing=" + "+".join(missing),
                line,
                "the pinned client must keep CheckRedirect returning "
                "http.ErrUseLastResponse and a transport with Proxy = nil"))
    # A zero-value client carries no literal for the grading above:
    # CheckRedirect nil follows redirects, Transport nil is the
    # proxy-honouring DefaultTransport. Flagged even inside the pins,
    # whose contract is the graded literal (measured 2026-12-29:
    # new(http.Client) and var c http.Client both passed unseen).
    for m in re.finditer(
            r"\bnew\s*\(\s*http\.Client\s*\)"
            r"|\bvar\s+[A-Za-z_][A-Za-z0-9_]*"
            r"(?:\s*,\s*[A-Za-z_][A-Za-z0-9_]*)*\s+http\.Client\b",
            clean):
        detail = ("new(http.Client)" if m.group(0).startswith("new")
                  else "var http.Client")
        findings.append(finding(
            rel, "go-zero-value-client", enclosing(spans, m.start()),
            detail, line_of(clean, m.start()),
            "a zero-value http.Client follows redirects and honours "
            "the environment proxy; call outboundClient instead"))
    for m in re.finditer(
            r"\bhttp\.(Get|Post|Head|PostForm|DefaultClient|DefaultTransport)\b",
            clean):
        if pin_fn is not None and m.group(1) == "DefaultTransport":
            continue  # the pins clone it and nil the Proxy; graded above
        findings.append(finding(
            rel, "go-default-client", enclosing(spans, m.start()),
            "http." + m.group(1), line_of(clean, m.start()),
            "the package-level http helpers use a redirect-following, "
            "proxy-honouring default client; call outboundClient instead"))
    callers = len(re.findall(r"(?<![A-Za-z0-9_.])outboundClient\s*\(", clean))
    if pin_fn == "outboundClient":
        callers = max(0, callers - 1)  # the definition itself
    findings.sort(key=lambda f: f["line"])
    return findings, pins, callers


# -------------------------------------------------------------- Worker

def scan_worker_source(src: str, rel: str = WORKER_REL) -> tuple[list[dict], int]:
    """(findings, compliant fetch count) for website/worker.ts."""
    clean = strip_ts(src)
    spans = fn_spans(clean, TS_FUNC_RE)
    findings, compliant = [], 0
    # globalThis.fetch / self.fetch are the same global fetch, not a
    # binding member call; the lookbehind still exempts env.ASSETS.fetch
    # and any x.self.fetch (measured 2026-12-29: both global spellings
    # passed unseen under the member-call exemption).
    for m in re.finditer(
            r"(?<![A-Za-z0-9_$.])(?:(?:globalThis|self)\s*\.\s*)?fetch\s*\(",
            clean):
        paren = clean.find("(", m.start())
        close = matching(clean, paren)
        args = clean[paren + 1:close]
        before = clean[max(0, m.start() - 40):m.start()]
        after = clean[close + 1:close + 60]
        # The handler's own method definition and interface signatures
        # are declarations, not outbound fetches.
        if re.search(r"\b(async|function)\s*$", before):
            continue
        if re.match(r"\s*:\s*Promise\s*<", after) and ":" in args:
            continue
        site = enclosing(spans, m.start())
        line = line_of(clean, m.start())
        mode = re.search(r"\bredirect\s*:\s*(manual|follow|error)\b", args)
        if mode and mode.group(1) == "manual":
            compliant += 1
        else:
            detail = "redirect=" + (mode.group(1) if mode else "missing")
            findings.append(finding(
                rel, "worker-fetch-redirect", site, detail, line,
                "worker fetch must carry an inline redirect: 'manual' so "
                "a 3xx cannot re-aim credentials or a body at another "
                "origin"))
    return findings, compliant


# -------------------------------------------------------------- Census

def scan_tree(root: Path) -> tuple[list[dict], dict]:
    findings: list[dict] = []
    counts = {"rust_files": 0, "rust_compliant": 0, "go_files": 0,
              "go_pins": 0, "go_callers": 0, "worker_fetches": 0}
    for base in RUST_BASES:
        if not (root / base).is_dir():
            continue
        for path in sorted((root / base).rglob("*.rs")):
            if "target" in path.parts:
                continue
            counts["rust_files"] += 1
            rel = path.relative_to(root).as_posix()
            got, ok = scan_rust_source(
                path.read_text(encoding="utf-8", errors="replace"), rel)
            findings += got
            counts["rust_compliant"] += ok
    go_dir = root / GO_BASE
    if go_dir.is_dir():
        for path in sorted(go_dir.rglob("*.go")):
            if "target" in path.parts or "vendor" in path.parts:
                continue
            counts["go_files"] += 1
            rel = path.relative_to(root).as_posix()
            got, pins, callers = scan_go_source(
                path.read_text(encoding="utf-8", errors="replace"), rel)
            findings += got
            counts["go_pins"] += pins
            counts["go_callers"] += callers
    worker = root / WORKER_REL
    if worker.is_file():
        got, ok = scan_worker_source(
            worker.read_text(encoding="utf-8", errors="replace"))
        findings += got
        counts["worker_fetches"] = ok + len(got)
    return findings, counts


def key_of(entry: dict) -> tuple[str, str, str, str]:
    return (entry["path"], entry["kind"], entry["site"], entry["detail"])


def load_baseline(path: Path) -> tuple[list[dict] | None, str | None]:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        return None, f"baseline {path} unreadable: {exc}"
    entries = data.get("entries") if isinstance(data, dict) else None
    if not isinstance(entries, list):
        return None, f"baseline {path} has no entries list"
    seen = set()
    for e in entries:
        if not isinstance(e, dict) or not all(
                e.get(k) for k in ("path", "kind", "site", "detail")):
            return None, f"baseline entry missing path/kind/site/detail: {e!r}"
        if len(str(e.get("reason", "")).strip()) < 20:
            return None, (f"baseline entry {e['path']} {e['site']} needs a "
                          "checkable reason (20+ chars)")
        # Count must be a positive integer when present (absent = 1).
        # grade() used to int()-coerce it: true, 1.0, 1.9 and "1" all
        # read as 1 and passed, and null/list died as a bare TypeError
        # instead of this exit-2 refusal.
        # type(...) is int, not isinstance: bool is an int subclass.
        if "count" in e and (type(e["count"]) is not int
                             or e["count"] < 1):
            return None, (f"baseline entry {e['path']} {e['site']} count "
                          f"must be a positive integer (got "
                          f"{e['count']!r})")
        if key_of(e) in seen:
            return None, f"duplicate baseline entry {key_of(e)}"
        seen.add(key_of(e))
    if [key_of(e) for e in entries] != sorted(key_of(e) for e in entries):
        return None, "baseline entries must be sorted by path, kind, site, detail"
    return entries, None


def grade(findings: list[dict], entries: list[dict]) -> list[str]:
    problems = []
    found: dict[tuple, list[dict]] = {}
    for f in findings:
        found.setdefault(key_of(f), []).append(f)
    baselined = {key_of(e): e for e in entries}
    for key, hits in sorted(found.items()):
        entry = baselined.get(key)
        # load_baseline has already refused a non-positive-integer
        # count; no coercion here, so a malformed value can never be
        # silently read as a wider (or narrower) allowance.
        want = entry.get("count", 1) if entry else 0
        if len(hits) > want:
            for h in hits[want:]:
                problems.append(
                    f"{h['path']}:{h['line']}: {h['kind']} in {h['site']} "
                    f"({h['detail']}) -- {h['why']}")
        elif len(hits) < want:
            problems.append(
                f"stale baseline entry {key[0]} {key[1]} {key[2]} "
                f"({key[3]}): baseline count {want}, found {len(hits)} -- "
                "delete or correct the entry (shrink-only)")
    for key in sorted(baselined):
        if key not in found:
            problems.append(
                f"stale baseline entry {key[0]} {key[1]} {key[2]} "
                f"({key[3]}): no such finding -- delete the entry "
                "(shrink-only)")
    return problems


# ------------------------------------------------------------ Self-test

def self_test() -> int:
    import contextlib
    import io
    import tempfile

    cases: list[tuple[str, bool]] = []

    def check(name: str, ok: bool) -> None:
        cases.append((name, ok))
        if not ok:
            print(f"  FAIL  {name}")

    def rust(src: str, rel: str = "crates/x/src/lib.rs"):
        return scan_rust_source(src, rel)

    hardened = ("fn c() { reqwest::Client::builder().no_proxy()"
                ".redirect(reqwest::redirect::Policy::none())"
                ".timeout(d).build(); }")
    check("hardened builder passes", rust(hardened) == ([], 1))
    check("returned builder passes",
          rust("fn b() -> reqwest::ClientBuilder { reqwest::Client::builder()"
               ".no_proxy().redirect(reqwest::redirect::Policy::none()) }")
          == ([], 1))
    check("mut builder with later resolve passes",
          rust("fn c() { let mut b = reqwest::Client::builder()"
               ".redirect(reqwest::redirect::Policy::none()).no_proxy();"
               " b = b.resolve_to_addrs(h, a); b.build(); }") == ([], 1))
    got, _ = rust("fn c() { reqwest::Client::builder().timeout(d).build(); }")
    check("bare builder caught", len(got) == 1
          and got[0]["detail"] == "redirect=missing,no_proxy=missing")
    got, _ = rust("fn c() { reqwest::Client::builder().no_proxy().build(); }")
    check("missing redirect caught", len(got) == 1
          and got[0]["detail"] == "redirect=missing,no_proxy=present")
    got, _ = rust("fn c() { reqwest::Client::builder()"
                  ".redirect(reqwest::redirect::Policy::none()).build(); }")
    check("missing no_proxy caught", len(got) == 1
          and got[0]["detail"] == "redirect=none,no_proxy=missing")
    got, _ = rust("fn c() { reqwest::Client::builder().no_proxy()"
                  ".redirect(update_redirect_policy()).build(); }")
    check("updater custom policy is a baselinable finding", len(got) == 1
          and got[0]["kind"] == "rust-custom-redirect"
          and got[0]["detail"]
          == "redirect=custom:update_redirect_policy,no_proxy=present")
    got, _ = rust("fn c() { reqwest::Client::builder()"
                  ".redirect(update_redirect_policy()).build(); }")
    check("custom policy without no_proxy changes kind", len(got) == 1
          and got[0]["kind"] == "rust-builder-unhardened")
    got, _ = rust("fn c() { reqwest::Client::builder().no_proxy()"
                  ".redirect(reqwest::redirect::Policy::limited(3)).build(); }")
    check("limited policy caught", len(got) == 1
          and "Policy::limited" in got[0]["detail"])
    got, _ = rust("fn c() { reqwest::Client::builder().no_proxy()"
                  ".proxy(p).redirect(reqwest::redirect::Policy::none())"
                  ".build(); }")
    check("proxy override caught", len(got) == 1
          and "overridden" in got[0]["detail"])
    check("last redirect wins (none last passes)",
          rust("fn c() { reqwest::Client::builder().no_proxy()"
               ".redirect(update_redirect_policy())"
               ".redirect(reqwest::redirect::Policy::none()).build(); }")
          == ([], 1))
    got, _ = rust("fn c() { let b = reqwest::Client::builder();"
                  " b.no_proxy().redirect(reqwest::redirect::Policy::none())"
                  ".build(); }")
    check("split chain not credited", len(got) == 1)
    got, _ = rust("fn c() { reqwest::Client::new(); }")
    check("Client::new caught", len(got) == 1
          and got[0]["kind"] == "rust-plain-client")
    got, _ = rust("async fn c() { reqwest::get(url).await; }")
    check("reqwest::get caught", len(got) == 1
          and got[0]["kind"] == "rust-reqwest-get")
    got, _ = rust("use reqwest::Client;\nfn c() { Client::builder().build(); }")
    check("bare imported Client builder caught", len(got) == 1)
    check("bare imported Client hardened passes",
          rust("use reqwest::{Client, header};\nfn c() { Client::builder()"
               ".no_proxy().redirect(reqwest::redirect::Policy::none())"
               ".build(); }") == ([], 1))
    check("domain Client::new not graded",
          rust("fn c() { WhatsAppClient::new(a, b); Client::new(); }")
          == ([], 0))
    got, _ = rust("type Http = reqwest::Client;\nfn c() { Http::new(); }")
    check("type-aliased Client::new caught", len(got) == 1
          and got[0]["kind"] == "rust-plain-client")
    got, _ = rust("type Http = reqwest::blocking::Client;\n"
                  "fn c() { Http::builder().build(); }")
    check("type-aliased builder caught", len(got) == 1
          and got[0]["kind"] == "rust-builder-unhardened")
    check("type-aliased hardened builder passes",
          rust("type Http = reqwest::Client;\nfn c() { Http::builder()"
               ".no_proxy().redirect(reqwest::redirect::Policy::none())"
               ".build(); }") == ([], 1))
    check("aliased ClientBuilder::new hardened passes",
          rust("type B = reqwest::ClientBuilder;\nfn c() { B::new()"
               ".no_proxy().redirect(reqwest::redirect::Policy::none())"
               ".build(); }") == ([], 1))
    check("imported ClientBuilder alias hardened passes",
          rust("use reqwest::ClientBuilder as B;\nfn c() { B::new()"
               ".no_proxy().redirect(reqwest::redirect::Policy::none())"
               ".build(); }") == ([], 1))
    check("domain type alias not graded",
          rust("type Http = WhatsAppClient;\nfn c() { Http::new(); }")
          == ([], 0))
    check("comment/string fakes ignored",
          rust("// reqwest::Client::builder().build()\n"
               "const S: &str = \"reqwest::Client::new()\";\n"
               "fn c() {}") == ([], 0))
    check("test file exempt",
          rust("fn c() { reqwest::Client::new(); }",
               "crates/x/src/lib_tests.rs") == ([], 0))
    check("cfg(test) module exempt",
          rust("#[cfg(test)]\nmod tests {\n"
               " fn c() { reqwest::Client::new(); }\n}") == ([], 0))
    check("cfg(test) fn exempt",
          rust("#[cfg(test)]\nfn c() { reqwest::Client::new(); }") == ([], 0))

    pin = ("package main\nfunc outboundClient(t time.Duration) *http.Client {\n"
           " transport := http.DefaultTransport.(*http.Transport).Clone()\n"
           " transport.Proxy = nil\n"
           " return &http.Client{Timeout: t, Transport: transport,\n"
           "  CheckRedirect: func(req *http.Request, via []*http.Request) error {\n"
           "   return http.ErrUseLastResponse }}}\n")
    got, pins, _ = scan_go_source(pin, "apps/license-server/outbound_client.go")
    check("outboundClient pin passes", got == [] and pins == 1)
    health = ("package main\nfunc main() {\n"
              " transport := http.DefaultTransport.(*http.Transport).Clone()\n"
              " transport.Proxy = nil\n"
              " client := &http.Client{Timeout: 5, Transport: transport,\n"
              "  CheckRedirect: func(req *http.Request, via []*http.Request) error {\n"
              "   return http.ErrUseLastResponse }}\n _ = client }\n")
    got, pins, _ = scan_go_source(health, "apps/license-server/healthcheck.go")
    check("healthcheck pin passes", got == [] and pins == 1)
    got, _, _ = scan_go_source(
        "package main\nfunc f() { c := &http.Client{Timeout: 5}; _ = c }\n",
        "apps/license-server/contact.go")
    check("client outside helper caught", len(got) == 1
          and got[0]["kind"] == "go-client-outside-helper")
    got, _, _ = scan_go_source(
        pin.replace("CheckRedirect:", "CheckRedirectX:"),
        "apps/license-server/outbound_client.go")
    check("pin without CheckRedirect caught", len(got) == 1
          and got[0]["kind"] == "go-pin-broken")
    got, _, _ = scan_go_source(
        pin.replace("transport.Proxy = nil", ""),
        "apps/license-server/outbound_client.go")
    check("pin without Proxy=nil caught", len(got) == 1
          and "proxy-nil" in got[0]["detail"])
    got, _, _ = scan_go_source(
        "package main\nfunc f() { http.Get(url) }\n",
        "apps/license-server/contact.go")
    check("http.Get caught", len(got) == 1
          and got[0]["kind"] == "go-default-client")
    got, _, _ = scan_go_source(
        "package main\nfunc f() { c := &http.Client{}; _ = c }\n",
        "apps/license-server/contact_test.go")
    check("go test file exempt", got == [])
    got, _, callers = scan_go_source(
        "package main\nfunc f() { c := outboundClient(5); _ = c }\n",
        "apps/license-server/contact.go")
    check("outboundClient caller counted, not graded",
          got == [] and callers == 1)
    got, _, _ = scan_go_source(
        "package main\nfunc f() { c := new(http.Client); _ = c }\n",
        "apps/license-server/contact.go")
    check("new(http.Client) caught", len(got) == 1
          and got[0]["kind"] == "go-zero-value-client")
    got, _, _ = scan_go_source(
        "package main\nfunc f() { var c http.Client; _ = c }\n",
        "apps/license-server/contact.go")
    check("var http.Client caught", len(got) == 1
          and got[0]["detail"] == "var http.Client")
    got, _, _ = scan_go_source(
        "package main\nfunc outboundClient() { c := new(http.Client);"
        " _ = c }\n",
        "apps/license-server/outbound_client.go")
    check("zero-value client inside pin caught", len(got) == 1
          and got[0]["kind"] == "go-zero-value-client")
    got, _, _ = scan_go_source(
        "package main\nfunc f() { var c *http.Client; _ = c }\n",
        "apps/license-server/contact.go")
    check("pointer declaration not graded", got == [])

    got, ok = scan_worker_source(
        "async function f() { await fetch(url, { method: 'POST',"
        " redirect: 'manual' }); }")
    check("worker manual fetch passes", got == [] and ok == 1)
    got, _ = scan_worker_source(
        "async function f() { await fetch(url, { method: 'POST' }); }")
    check("worker fetch without manual caught", len(got) == 1
          and got[0]["detail"] == "redirect=missing" and got[0]["site"] == "f")
    got, _ = scan_worker_source(
        "async function f() { await fetch(url, { redirect: 'follow' }); }")
    check("worker follow caught", len(got) == 1
          and got[0]["detail"] == "redirect=follow")
    got, ok = scan_worker_source(
        "async function f(env, request) {"
        " return env.ASSETS.fetch(request); }")
    check("ASSETS binding fetch exempt", got == [] and ok == 0)
    got, _ = scan_worker_source(
        "async function f() { await globalThis.fetch(url); }")
    check("globalThis.fetch without manual caught", len(got) == 1
          and got[0]["detail"] == "redirect=missing")
    got, _ = scan_worker_source(
        "async function f() { await self.fetch(url, { method: 'POST' }); }")
    check("self.fetch without manual caught", len(got) == 1)
    got, ok = scan_worker_source(
        "async function f() { await globalThis.fetch(url,"
        " { redirect: 'manual' }); }")
    check("globalThis.fetch manual passes", got == [] and ok == 1)
    got, ok = scan_worker_source(
        "export default { async fetch(request: Request, env: Env):"
        " Promise<Response> { return fetch(url, { redirect: \"manual\" }); } }")
    check("handler definition exempt, inner fetch graded",
          got == [] and ok == 1)
    got, ok = scan_worker_source(
        "// fetch(url) follows\nconst s = 'fetch(url)';\n"
        "async function f() { await fetch(`https://x/${id}`,"
        " { redirect: 'manual' }); }")
    check("worker comment/string fakes ignored, template url passes",
          got == [] and ok == 1)

    found, _ = rust("fn check_app_update() { reqwest::Client::builder()"
                    ".no_proxy().redirect(update_redirect_policy()).build(); }",
                    "apps/mobile-tauri/src/commands/updater.rs")
    entry = {"path": "apps/mobile-tauri/src/commands/updater.rs",
             "kind": "rust-custom-redirect", "site": "check_app_update",
             "detail": "redirect=custom:update_redirect_policy,no_proxy=present",
             "reason": "validated https-only updater redirect policy"}
    check("baselined exception passes", grade(found, [entry]) == [])
    check("unbaselined exception fails", len(grade(found, [])) == 1)
    check("stale baseline entry fails", len(grade([], [entry])) == 1)
    check("short reason refused",
          load_baseline(_write_tmp({**entry, "reason": "legacy"}))[0] is None)
    # Malformed count: grade() used to int()-coerce it, so true, 1.0,
    # 1.9 and "1" all read as count 1 and PASSed a baselined exception,
    # and null/list crashed with a bare TypeError instead of the
    # documented exit-2 refusal. The count, when present, must be a
    # positive integer; absent means 1. (Twin of the identity-helpers
    # baseline fix, 41552f677.)
    for bad_count in (True, 1.0, 1.9, "1", "999", 0, -1, None, [1]):
        check(f"malformed count refused: {bad_count!r}",
              load_baseline(_write_tmp({**entry, "count": bad_count}))[0]
              is None)
    check("valid count 1 loads",
          load_baseline(_write_tmp({**entry, "count": 1}))[0] is not None)
    check("count 2 covers duplicate key",
          grade(found + found, [{**entry, "count": 2}]) == [])
    check("count 1 refuses duplicate key",
          len(grade(found + found, [{**entry, "count": 1}])) == 1)

    def run_main(argv):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            return main(argv)

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        check("empty corpus refused with exit 2", run_main(["--root", tmp]) == 2)
        (root / "crates/x/src").mkdir(parents=True)
        (root / "crates/x/src/lib.rs").write_text(
            "fn c() { reqwest::Client::builder().timeout(d).build(); }\n",
            encoding="utf-8")
        (root / GO_BASE).mkdir(parents=True)
        (root / GO_BASE / "outbound_client.go").write_text(pin, encoding="utf-8")
        (root / "website").mkdir()
        (root / WORKER_REL).write_text(
            "async function f() { await fetch(url, { redirect: 'manual' }); }\n",
            encoding="utf-8")
        (root / "scripts").mkdir()
        (root / BASELINE_REL).write_text(
            json.dumps({"entries": []}), encoding="utf-8")
        check("fixture unhardened client exits 1",
              run_main(["--root", tmp]) == 1)
        (root / BASELINE_REL).write_text(json.dumps({"entries": [{
            "path": "crates/x/src/lib.rs", "kind": "rust-builder-unhardened",
            "site": "c", "detail": "redirect=missing,no_proxy=missing",
            "reason": "fixture exception with a checkable reason"}]}),
            encoding="utf-8")
        check("fixture baselined client exits 0",
              run_main(["--root", tmp]) == 0)
        (root / BASELINE_REL).write_text(json.dumps({"entries": [{
            "path": "crates/x/src/lib.rs", "kind": "rust-builder-unhardened",
            "site": "c", "detail": "redirect=missing,no_proxy=missing",
            "count": True,
            "reason": "fixture exception with a checkable reason"}]}),
            encoding="utf-8")
        check("fixture boolean count exits 2, not a coerced pass",
              run_main(["--root", tmp]) == 2)

    failed = [n for n, ok in cases if not ok]
    print(f"verify-redirect-policy self-test: "
          f"{len(cases) - len(failed)}/{len(cases)} passed")
    return 1 if failed else 0


def _write_tmp(entry: dict) -> Path:
    import tempfile
    fd, name = tempfile.mkstemp(suffix=".json")
    with open(fd, "w", encoding="utf-8") as fh:
        json.dump({"entries": [entry]}, fh)
    return Path(name)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(
        description="outbound clients refuse redirects and proxies")
    ap.add_argument("--self-test", action="store_true",
                    help="prove the rule can still fail")
    ap.add_argument("--root", default=None, metavar="PATH",
                    help="sweep PATH instead of the repository root")
    ap.add_argument("--baseline", default=None, metavar="PATH",
                    help="baseline JSON (default <root>/" + BASELINE_REL + ")")
    ap.add_argument("--list", action="store_true",
                    help="print the current census as JSON and exit 0")
    args = ap.parse_args(argv)
    if args.self_test:
        return self_test()
    root = Path(args.root).resolve() if args.root else _repo_root()
    findings, counts = scan_tree(root)
    empty = [name for name, key in (("Rust", "rust_files"),
                                    ("Go", "go_files"),
                                    ("worker fetch", "worker_fetches"))
             if counts[key] == 0]
    if empty:
        print(f"error: swept {root} and found no {'/'.join(empty)} source, "
              "so this run graded nothing on that leg. Pass --root PATH "
              "to name the tree you meant.", file=sys.stderr)
        return 2
    if args.list:
        census: dict[tuple, dict] = {}
        for f in findings:
            slot = census.setdefault(key_of(f), {
                "path": f["path"], "kind": f["kind"], "site": f["site"],
                "detail": f["detail"], "count": 0})
            slot["count"] += 1
        print(json.dumps([census[k] for k in sorted(census)], indent=2))
        return 0
    baseline = Path(args.baseline) if args.baseline else root / BASELINE_REL
    entries, error = load_baseline(baseline)
    if error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    problems = grade(findings, entries)
    for p in problems:
        print(p)
    if problems:
        print(f"verify-redirect-policy: {len(problems)} problem(s); "
              f"{len(findings)} finding(s) censused, "
              f"{len(entries)} baselined")
        return 1
    print(f"verify-redirect-policy: OK -- {counts['rust_compliant']} "
          f"hardened Rust builder(s) across {counts['rust_files']} file(s), "
          f"{counts['go_pins']} pinned Go client(s) with "
          f"{counts['go_callers']} outboundClient caller(s) across "
          f"{counts['go_files']} file(s), {counts['worker_fetches']} "
          f"manual worker fetch(es); {len(findings)} exception(s), all "
          f"{len(entries)} baseline entries current")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
