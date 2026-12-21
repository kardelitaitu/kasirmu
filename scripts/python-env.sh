#!/usr/bin/env bash
# python-env.sh -- resolve the interpreter the gate scripts must run under.
# SOURCED, not executed: `source scripts/python-env.sh` (scripts/check.sh does
# it at load time) before any python gate step. Sets and exports $PYTHON.
#
# WHY THIS EXISTS (measured 2026-12-09): `bash scripts/check.sh` died at step 02
# -- "root policy self-test" -- with
#   TypeError: __init__() got an unexpected keyword argument
#   'ignore_cleanup_errors'
# because scripts/verify/verify-root-policy.py passes
# tempfile.TemporaryDirectory(..., ignore_cleanup_errors=True), which needs
# Python 3.12, and a bare `python3` on this macOS host is 3.9.6. Every python step
# in the matrix inherited that spelling, so the whole matrix -- 218 steps, the
# only runner that executes all of them -- could never reach a verdict, and the
# gates it claims to cover were green by never running at all. AGENTS.md
# section 5 already states the rule (the gate scripts need >= 3.12; call
# python3.12 explicitly, the system python3 is 3.9.6 here), and
# .githooks/pre-commit already resolves exactly this ladder. check.sh did not.
#
# Newest-first, matching pre-commit: the versioned spellings exist only where
# they were installed (Homebrew on macOS, pyenv, CI images) and the unversioned
# names are the portable fallback -- Git Bash on Windows ships `python` and no
# `python3`, while Linux/WSL ship `python3` and no `python`, so naming either
# alone breaks the other environment. First one on PATH wins. A caller that
# already resolved an interpreter keeps it: $PYTHON is honoured when it names
# something runnable, so a parent runner's choice is never overridden.

if [ -n "${PYTHON:-}" ] && command -v "${PYTHON}" >/dev/null 2>&1; then
    export PYTHON
else
    PYTHON=""
    for candidate in python3.13 python3.12 python3.11 python3.10 python3 python; do
        if command -v "$candidate" >/dev/null 2>&1; then
            PYTHON="$candidate"
            break
        fi
    done
    if [ -z "$PYTHON" ]; then
        echo "python-env.sh: no python3/python on PATH -- the gate scripts need one. Refusing." >&2
        return 2 2>/dev/null || exit 2
    fi
    export PYTHON
fi
