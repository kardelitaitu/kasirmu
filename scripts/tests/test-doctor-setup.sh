#!/usr/bin/env bash
# Fresh-clone hooks guard: doctor.sh / setup-mac.sh core.hooksPath behavior.
#
# A fresh clone has core.hooksPath unset (git config is not versioned), so no
# hooks run until something sets it. This test drives the REAL scripts copied
# into a hermetic throwaway git repo (HOME and git global config redirected
# into the sandbox, so nothing touches the real HOME/.cargo/.zprofile) and
# pins the designed behavior:
#
#   1. doctor (read-only) FAILs on unset hooksPath and writes nothing.
#   2. doctor --fix sets .githooks, prints old -> new, re-check PASSes.
#      --fix is explicit consent, so it also overwrites a foreign value.
#   3. setup-mac.sh --hooks-only sets .githooks when unset, is idempotent,
#      and REFUSES to clobber a foreign value (nonzero exit, value kept).
#   4. Unknown arguments exit 2 on both scripts; --help documents --fix.
#   5. Mutation: breaking the set-line in a copy of each script must make
#      the corresponding assertion go red (hooksPath stays not-.githooks).
#
# Doctor's other items (cargo, node, ...) depend on the host, so this test
# asserts the hooksPath line and the config value, not doctor's overall exit
# code -- except the fresh-clone case, where a FAIL item must make it nonzero.
set -u

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DOCTOR_SRC="${REPO_ROOT}/scripts/dev/doctor.sh"
SETUP_SRC="${REPO_ROOT}/scripts/dev/setup-mac.sh"
for src in "${DOCTOR_SRC}" "${SETUP_SRC}"; do
  [ -f "${src}" ] || { echo "FATAL: ${src} not found"; exit 1; }
done

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP}"' EXIT
export HOME="${TMP}/home"
export GIT_CONFIG_GLOBAL="${TMP}/home/.gitconfig"
export GIT_CONFIG_SYSTEM=/dev/null
mkdir -p "${HOME}"

FAIL=0
expect() { # what, condition (1 = pass)
  if [ "$2" = 1 ]; then echo "      ok   $1"; else echo "      FAIL $1"; FAIL=1; fi
}

# Scaffold a throwaway repo carrying copies of the real scripts plus the
# files doctor reads, so doctor can run end to end inside it.
scaffold() { # dir
  rm -rf "$1"
  mkdir -p "$1/scripts/dev" "$1/apps/desktop-tauri" "$1/apps/mobile-tauri" "$1/ui" "$1/.githooks"
  cp "${DOCTOR_SRC}" "$1/scripts/dev/doctor.sh"
  cp "${SETUP_SRC}" "$1/scripts/dev/setup-mac.sh"
  printf '[toolchain]\nchannel = "0.0.0-test"\n' > "$1/rust-toolchain.toml"
  printf '26\n' > "$1/.nvmrc"
  printf '{"build":{"beforeDevCommand":"npm run dev --prefix ../../ui"}}\n' \
    > "$1/apps/desktop-tauri/tauri.conf.json"
  cp "$1/apps/desktop-tauri/tauri.conf.json" "$1/apps/mobile-tauri/tauri.conf.json"
  ( cd "$1" && git init -q . \
    && git config user.email doctor@test && git config user.name doctor \
    && git config commit.gpgsign false )
}

hooks_path() { git -C "$1" config core.hooksPath 2>/dev/null || true; }
run() { # dir, script, args... -> stdout+stderr in $OUT, exit in $RC
  local dir="$1" script="$2"; shift 2
  OUT="$(cd "${dir}" && bash "scripts/dev/${script}" "$@" 2>&1)"; RC=$?
}
has() { case "${OUT}" in *"$1"*) echo 1 ;; *) echo 0 ;; esac; }

REPO="${TMP}/repo"
scaffold "${REPO}"

echo "fresh clone (hooksPath unset):"
expect "hooksPath starts unset" "$([ -z "$(hooks_path "${REPO}")" ] && echo 1 || echo 0)"
run "${REPO}" doctor.sh
expect "doctor FAILs the hooksPath item" "$(has 'FAIL  core.hooksPath')"
expect "doctor exits nonzero on FAIL" "$([ "${RC}" -ne 0 ] && echo 1 || echo 0)"
expect "doctor without --fix wrote nothing" "$([ -z "$(hooks_path "${REPO}")" ] && echo 1 || echo 0)"

echo "doctor --fix:"
run "${REPO}" doctor.sh --fix
expect "prints unset -> .githooks" "$(has "'unset' -> '.githooks'")"
expect "hooksPath is now .githooks" "$([ "$(hooks_path "${REPO}")" = ".githooks" ] && echo 1 || echo 0)"
expect "re-check PASSes the hooksPath item" "$(has 'PASS  core.hooksPath = .githooks')"
run "${REPO}" doctor.sh --fix
expect "--fix is idempotent (still .githooks, PASS)" \
  "$([ "$(hooks_path "${REPO}")" = ".githooks" ] && [ "$(has 'PASS  core.hooksPath')" = 1 ] && echo 1 || echo 0)"

echo "foreign hooksPath:"
git -C "${REPO}" config core.hooksPath /tmp/foreign-hooks
run "${REPO}" doctor.sh
expect "doctor (no --fix) FAILs and preserves foreign value" \
  "$([ "$(has 'FAIL  core.hooksPath')" = 1 ] && [ "$(hooks_path "${REPO}")" = "/tmp/foreign-hooks" ] && echo 1 || echo 0)"
run "${REPO}" setup-mac.sh --hooks-only
expect "setup refuses to clobber foreign value (nonzero)" "$([ "${RC}" -ne 0 ] && echo 1 || echo 0)"
expect "setup says it is refusing" "$(has 'refusing to overwrite')"
expect "foreign value untouched by setup" "$([ "$(hooks_path "${REPO}")" = "/tmp/foreign-hooks" ] && echo 1 || echo 0)"
run "${REPO}" doctor.sh --fix
expect "doctor --fix overwrites foreign, printing old -> new" \
  "$(has "'/tmp/foreign-hooks' -> '.githooks'")"
expect "hooksPath is .githooks after --fix" "$([ "$(hooks_path "${REPO}")" = ".githooks" ] && echo 1 || echo 0)"

echo "setup-mac.sh --hooks-only (fresh + idempotent + hermetic):"
git -C "${REPO}" config --unset core.hooksPath
run "${REPO}" setup-mac.sh --hooks-only
expect "setup exits 0 and sets .githooks from unset" \
  "$([ "${RC}" -eq 0 ] && [ "$(hooks_path "${REPO}")" = ".githooks" ] && echo 1 || echo 0)"
run "${REPO}" setup-mac.sh --hooks-only
expect "setup is idempotent when already .githooks" \
  "$([ "${RC}" -eq 0 ] && [ "$(has 'already .githooks')" = 1 ] && echo 1 || echo 0)"
expect "--hooks-only created no HOME/.cargo or .zprofile" \
  "$([ ! -e "${HOME}/.cargo" ] && [ ! -e "${HOME}/.zprofile" ] && echo 1 || echo 0)"

echo "argument handling:"
run "${REPO}" doctor.sh --bogus
expect "doctor unknown arg exits 2" "$([ "${RC}" -eq 2 ] && echo 1 || echo 0)"
run "${REPO}" setup-mac.sh --bogus
expect "setup unknown arg exits 2" "$([ "${RC}" -eq 2 ] && echo 1 || echo 0)"
run "${REPO}" doctor.sh --help
expect "doctor --help exits 0 and documents --fix" \
  "$([ "${RC}" -eq 0 ] && [ "$(has '--fix')" = 1 ] && echo 1 || echo 0)"

echo "mutation (breaking the set-line must turn the guard red):"
MUT="${TMP}/mutated"
scaffold "${MUT}"
sed -i.bak 's/config core\.hooksPath \.githooks/config core.hooksPath .mutated-hooks/' \
  "${MUT}/scripts/dev/setup-mac.sh" "${MUT}/scripts/dev/doctor.sh"
expect "mutation actually applied to both copies" \
  "$(grep -q 'mutated-hooks' "${MUT}/scripts/dev/setup-mac.sh" \
     && grep -q 'mutated-hooks' "${MUT}/scripts/dev/doctor.sh" && echo 1 || echo 0)"
run "${MUT}" setup-mac.sh --hooks-only
expect "mutated setup does NOT yield .githooks (assertion would go red)" \
  "$([ "$(hooks_path "${MUT}")" != ".githooks" ] && echo 1 || echo 0)"
git -C "${MUT}" config --unset core.hooksPath 2>/dev/null || true
run "${MUT}" doctor.sh --fix
expect "mutated doctor --fix does NOT yield .githooks (assertion would go red)" \
  "$([ "$(hooks_path "${MUT}")" != ".githooks" ] && echo 1 || echo 0)"

if [ "${FAIL}" -ne 0 ]; then
  echo "test-doctor-setup: FAIL"
  exit 1
fi
echo "test-doctor-setup: PASS"
