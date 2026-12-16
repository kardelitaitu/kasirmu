# kasirmu-test-support

Test-only helpers shared across the workspace. One purpose, stated once:
**scratch directories that live under `target/` instead of the OS temp directory.**

- **Package:** `kasirmu-test-support` · **Tier:** `crates/` (dev-dependency only) · **Source of truth:** `src/lib.rs` module doc

## The problem this crate solves

`std::env::temp_dir()` and `tempfile::tempdir()` resolve through `TEMP`/`TMP`.
On the project's Windows machines the machine-level value is `C:\WINDOWS\TEMP`
while the user-level value is `%LOCALAPPDATA%\Temp`. An ordinary user can
**create** inside `C:\WINDOWS\TEMP` but cannot **delete** from it, so:

- a fixture there is never cleaned up, and
- once a stale directory exists, the create itself fails with
  `PermissionDenied` (os error 5), which reads as a broken test.

Measured across one session (2026-10-21): 19 sites broke a `kasirmu-core` test,
1 broke all twelve image tests in `kasirmu-api`, 4 broke five in `kasirmu-cloud`,
and 46 across 26 files in `mobile-tauri` broke **144 tests at once**.

## The remedy

Fixtures live under `<workspace>/target/test-scratch/`. `target/` is gitignored,
and each helper appends a per-call UUID so parallel tests cannot collide. The
workspace root is found by walking up from `CARGO_MANIFEST_DIR` for the directory
holding both `Cargo.lock` and `target/` — never from the process CWD.

## Which helper to use

| Need | Call |
|---|---|
| A directory that cleans itself up | `ScratchDir::new` — **the default** |
| A `tempfile::TempDir` with a working parent | `tempdir` |
| A bare path you will delete yourself | `scratch_dir` — see below |

## Invariants

- **Prefer `ScratchDir::new`.** `scratch_dir` returns an unguarded path: dropping
  it deletes nothing, and `target/` has no OS cleaner. Measured 2026-10-23:
  `target/test-scratch/` held 1,455 leaked directories.
- **Never use `std::env::temp_dir()` in a fixture.** That is the trap this crate
  exists to avoid.
- `#![deny(unsafe_code)]` at the crate root.

## How to test

```bash
cargo test -p kasirmu-test-support
```

There is no separate integration suite: the crate is exercised by every crate
that uses it.

## Related

- [`AGENTS.md`](../../AGENTS.md) §6.2 — sibling `*_tests.rs` layout.
- [`docs/architecture/codebase-map.md`](../../docs/architecture/codebase-map.md) — the dev-dependency edge.
