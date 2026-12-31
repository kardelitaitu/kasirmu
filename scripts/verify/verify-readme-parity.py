#!/usr/bin/env python3
"""Do the two root READMEs still tell the truth, and agree with each other?

README.md and README-bahasa.md carry three classes of claim that rot silently:

1. Test-count floors ("13,000+ Rust test functions", "900+ frontend test
   files"). Exact counts were stale the day they landed -- the tree gains
   tests hourly -- so the READMEs state rounded floors and this checker
   recomputes the actuals with the same commands the numbers came from
   (`git grep` for #[test]/#[tokio::test] attributes, `git ls-files` for
   ui/src test files) and fails when a floor exceeds reality. A floor that
   reality has outgrown is fine; raising it is a deliberate edit.
2. The current-release version, which must match between the two READMEs
   and Cargo.toml, or one audience reads about a release that does not
   exist.
3. The pricing-table amounts (IDR and USD), which must match between the
   two READMEs. The authority is docs/guides/user/subscription-tiers.md;
   this checker grades the two READMEs against each other, not against the
   authority -- that parity has its own gates.

A claim that cannot be found in the expected rounded-floor format is a
failure, not a pass: reformatting the sentence must not silently retire
the check.

Usage:
    python3 scripts/verify/verify-readme-parity.py
    python3 scripts/verify/verify-readme-parity.py --self-test
"""
from __future__ import annotations

import contextlib
import io
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

# Three levels up: this file lives in scripts/verify/.
ROOT = pathlib.Path(__file__).resolve().parent.parent.parent

FLOOR_PATTERNS = {
    "README.md": (
        re.compile(r"([\d,]+)\+ Rust test functions"),
        re.compile(r"([\d,]+)\+ frontend test files"),
    ),
    "README-bahasa.md": (
        re.compile(r"([\d.]+)\+ fungsi tes Rust"),
        re.compile(r"([\d.]+)\+ berkas tes frontend"),
    ),
}
VERSION_PATTERNS = {
    "README.md": re.compile(r"\*\*Current release\*\* \| \*\*v([\d.]+)\*\*"),
    "README-bahasa.md": re.compile(r"\*\*Versi saat ini\*\* \| \*\*v([\d.]+)\*\*"),
}
PRICING_HEADINGS = {"README.md": "## Pricing", "README-bahasa.md": "## Harga"}
AMOUNT_RE = re.compile(r"Rp\s?[\d.]+|\$[\d.]+")


def parse_floor(raw: str) -> int:
    return int(raw.replace(",", "").replace(".", ""))


def pricing_amounts(text: str, heading: str, root: pathlib.Path) -> list[str] | None:
    start = text.find("\n" + heading + "\n")
    if start < 0:
        return None
    rest = text[start + len(heading) + 2:]
    end = rest.find("\n## ")
    section = rest if end < 0 else rest[:end]
    # The pricing table is an SVG; its amounts are part of the section.
    for ref in re.findall(r"assets/[\w-]+\.svg", section):
        svg = root / ref
        if svg.exists():
            section += svg.read_text(encoding="utf-8", errors="replace")
    return sorted(a.replace(" ", "") for a in AMOUNT_RE.findall(section))


def _floor_problems(texts: dict[str, str],
                    counts: tuple[int, int]) -> list[str]:
    rust_actual, ui_actual = counts
    problems: list[str] = []
    for name, (rust_re, ui_re) in FLOOR_PATTERNS.items():
        if name not in texts:
            continue
        for label, pattern, actual in (
            ("Rust test functions", rust_re, rust_actual),
            ("frontend test files", ui_re, ui_actual),
        ):
            m = pattern.search(texts[name])
            if not m:
                problems.append(
                    f"{name}: no rounded-floor claim for {label} found "
                    f"(expected e.g. '13,000+ ...'); reformatting must not retire this check"
                )
                continue
            floor = parse_floor(m.group(1))
            if floor > actual:
                problems.append(
                    f"{name}: claims {floor:,}+ {label} but the tree has {actual:,}"
                )
    return problems


def _version_problems(root: pathlib.Path,
                      texts: dict[str, str]) -> list[str]:
    versions: dict[str, str] = {}
    problems: list[str] = []
    for name, pattern in VERSION_PATTERNS.items():
        if name not in texts:
            continue
        m = pattern.search(texts[name])
        if not m:
            problems.append(f"{name}: current-release version row not found")
        else:
            versions[name] = m.group(1)
    cargo = root / "Cargo.toml"
    if cargo.exists():
        m = re.search(r'^version\s*=\s*"([\d.]+)"', cargo.read_text(encoding="utf-8"), re.M)
        if m:
            versions["Cargo.toml"] = m.group(1)
    if len(set(versions.values())) > 1:
        detail = ", ".join(f"{k}={v}" for k, v in sorted(versions.items()))
        problems.append(f"version disagreement: {detail}")
    return problems


def _pricing_problems(root: pathlib.Path,
                      texts: dict[str, str]) -> list[str]:
    problems: list[str] = []
    amounts = {
        name: pricing_amounts(texts[name], PRICING_HEADINGS[name], root)
        for name in texts
    }
    for name, found in amounts.items():
        if found is None:
            problems.append(f"{name}: pricing section heading not found")
        elif not found:
            problems.append(f"{name}: no pricing amounts found in section or its SVG")
    present = [v for v in amounts.values() if v is not None]
    if len(present) == 2 and present[0] != present[1]:
        problems.append(
            "pricing amounts differ between README.md and README-bahasa.md: "
            f"{present[0]} vs {present[1]}"
        )
    return problems


def check(root: pathlib.Path, counts: tuple[int, int]) -> list[str]:
    """Grade the READMEs under root against injected actual counts."""
    problems: list[str] = []
    texts: dict[str, str] = {}
    for name in FLOOR_PATTERNS:
        path = root / name
        if not path.exists():
            problems.append(f"{name}: not found")
            continue
        texts[name] = path.read_text(encoding="utf-8", errors="replace")
    problems.extend(_floor_problems(texts, counts))
    problems.extend(_version_problems(root, texts))
    problems.extend(_pricing_problems(root, texts))
    return problems


def actual_counts(root: pathlib.Path) -> tuple[int, int] | None:
    git = shutil.which("git")
    if git is None:
        return None

    def run(args: list[str]) -> str | None:
        # check=False: a nonzero git exit means "could not recompute",
        # which main() already refuses on via the None return.
        proc = subprocess.run(args, cwd=root, capture_output=True, text=True,
                              check=False)
        return proc.stdout if proc.returncode == 0 else None

    rust = run([git, "grep", "-hE", r"#\[(test|tokio::test)\]", "--", "*.rs"])
    ui = run([git, "ls-files", "ui/src/**"])
    if rust is None or ui is None:
        return None
    ui_files = sum(1 for line in ui.splitlines() if re.search(r"\.test\.(ts|tsx)$", line))
    return len(rust.splitlines()), ui_files


def self_test() -> tuple[int, int]:
    ok = bad = 0

    def case(label: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
            print(f"  ok    {label}")
        else:
            bad += 1
            print(f"  WRONG {label}")

    en = (
        "| **Current release** | **v0.0.43** |\n\n## Pricing\n\n"
        "| **Free** | Rp 0 | $0 |\n| **Plus** | Rp 49.000 | $4.99 |\n\n"
        "## Engineering\n\n- **13,000+ Rust test functions** and **900+ frontend test files**\n"
    )
    idn = (
        "| **Versi saat ini** | **v0.0.43** |\n\n## Harga\n\n"
        "| **Free** | Rp 0 | $0 |\n| **Plus** | Rp 49.000 | $4.99 |\n\n"
        "## Teknis\n\n- **13.000+ fungsi tes Rust** dan **900+ berkas tes frontend**\n"
    )
    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        (root / "Cargo.toml").write_text('version = "0.0.43"\n', encoding="utf-8")
        (root / "README.md").write_text(en, encoding="utf-8")
        (root / "README-bahasa.md").write_text(idn, encoding="utf-8")

        case("floors below actuals, versions and pricing agree: green",
             check(root, (13_498, 909)) == [])
        case("floor above actual Rust count fails",
             any("13,000+" in p for p in check(root, (12_999, 909))))
        case("floor above actual frontend count fails",
             any("frontend" in p for p in check(root, (13_498, 899))))
        (root / "README-bahasa.md").write_text(
            idn.replace("v0.0.43", "v0.0.44"), encoding="utf-8")
        case("version disagreement between READMEs fails",
             any("version disagreement" in p for p in check(root, (13_498, 909))))
        (root / "README-bahasa.md").write_text(
            idn.replace("Rp 49.000", "Rp 59.000"), encoding="utf-8")
        case("pricing disagreement fails",
             any("pricing amounts differ" in p for p in check(root, (13_498, 909))))
        (root / "README-bahasa.md").write_text(idn, encoding="utf-8")
        # Both READMEs agree with each other but not with Cargo.toml: only
        # the Cargo arm can refuse this, so dropping that arm must turn
        # this case red (previously the self-test stayed green without it).
        (root / "Cargo.toml").write_text('version = "0.0.44"\n', encoding="utf-8")
        case("version disagreement with Cargo.toml fails",
             any("version disagreement" in p and "Cargo.toml=0.0.44" in p
                 for p in check(root, (13_498, 909))))
        (root / "Cargo.toml").write_text('version = "0.0.43"\n', encoding="utf-8")
        (root / "README.md").write_text(
            en.replace("13,000+ Rust test functions", "many Rust tests"), encoding="utf-8")
        case("missing floor claim fails rather than passing silently",
             any("no rounded-floor claim" in p for p in check(root, (13_498, 909))))
    # Strict argv: an unrecognised argument must REFUSE rc 2 naming it,
    # before grading or self-testing. The --self-test-plus-unknown case
    # pins the direction that used to leak: the valid flag let an unknown
    # companion ride along and the run exited 0, a silent green for a
    # check nobody ran. A repeated --self-test names the repeat.
    def refuses(bad_argv: list[str]) -> bool:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = main(bad_argv)
        text = out.getvalue() + err.getvalue()
        unknown = [a for a in bad_argv if a != "--self-test"]
        offender = unknown[0] if unknown else bad_argv[1]
        return (rc == 2 and "unrecognised argument" in text
                and offender in text
                and "assertions" not in text and "actual:" not in text)

    case("unrecognised argv refuses rc 2 naming it, before grading",
         all(refuses(argv) for argv in (
             ["--bogus-flag"], ["--self-tset"], ["some-positional"],
             ["--self-test", "--bogus-flag"],
             ["--self-test", "--self-test"])))
    return ok, bad


def main(argv: list[str] | None = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        ok, bad = self_test()
        print(f"\nverify-readme-parity self-test: {ok + bad} assertions, {bad} failed")
        return 1 if bad else 0
    if args:
        # Strict argv, never ignored: this gate implements exactly one flag.
        # Grading the tree under an unrecognised argument -- worst case a
        # mistyped --self-tset -- returns the ordinary verdict for a check
        # nobody ran, and on a clean tree that verdict is rc 0. Name the
        # first argument that is not the one flag (a repeated --self-test
        # names the repeat), so a valid flag with an unknown companion
        # points at the companion, not at itself.
        unknown = [a for a in args if a != "--self-test"]
        offender = unknown[0] if unknown else args[1]
        print(f"verify-readme-parity: REFUSED -- unrecognised argument "
              f"{offender!r}. This gate implements no such argument.",
              file=sys.stderr)
        print("  usage: python3 scripts/verify/verify-readme-parity.py "
              "[--self-test]", file=sys.stderr)
        return 2
    counts = actual_counts(ROOT)
    if counts is None:
        print("verify-readme-parity: could not recompute counts via git; refusing to pass blind")
        return 2
    problems = check(ROOT, counts)
    print(f"actual: {counts[0]:,} Rust test attributes, {counts[1]:,} frontend test files")
    if problems:
        for p in problems:
            print(f"  DRIFT  {p}")
        return 1
    print("README floors, version, and pricing parity: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
