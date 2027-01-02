# platform-instance-guard

The process-level single-instance guard shared by both application shells, plus
storage-capacity checks.

- **Package:** `platform-instance-guard` · **Tier:** `platform/` · **Source of truth:** `src/lib.rs` module doc

## Purpose

Both shells must claim their instance **before** the Tauri runtime, the WebView
and the store open. Two processes racing for the same EBWebView profile and the
same `kasir.db` produce the two failures this guard was written for.

It is a crate of its own for one reason: every crate under `platform/` carries
`deny(unsafe_code)`, and a named Win32 mutex is FFI by definition. A shared
startup crate that had to allow its own deny would misstate its stance, so the
`unsafe` stays in one small crate that says so.

## Public surface

| Item | What it does |
|---|---|
| `acquire()` | Claim the instance. Call it first in the shell entry point. |
| `Acquisition` / `AcquisitionError` | The result. `AlreadyRunning` means exit 0; `Failed(AcquisitionError::MutexCreationFailed(code))` means the OS could not create/open the named mutex — not contention — and both shells print `failed to acquire single-instance guard: …` to stderr (tracing is not yet initialised) and exit 1. |
| `InstanceGuard` | Holds the claim for the process lifetime. |
| `try_lock_exclusive`, `ExclusiveFileLock`, `FileLockError` | Cross-platform exclusive advisory file lock (`flock` / `LockFileEx`), released when the handle closes or the process dies. |
| `single_instance::PRIMARY_INSTANCE_MUTEX_NAME` | The stable Windows mutex identity (cross-version contract, below). |
| `get_disk_space`, `is_storage_low`, `LOW_STORAGE_THRESHOLD_BYTES`, `DiskSpace` | Volume capacity queries. A destination behind a dangling symlink (leaf or intermediate) measures the symlink target's volume — where the write will land — not the link's parent volume; resolution then walks to the nearest existing ancestor. |

## Invariants

- **Acquire before the runtime, not after.** Both shells do this; a new shell must
  too.
- **`AlreadyRunning` is an exit, not an error to retry.** A null `CreateMutexW` handle is never reported as contention: it answers `Failed` with the `GetLastError` code (pinned by `mutex_creation_failure_is_not_classified_as_contention`).
- **Dropping the Windows guard releases ownership, on the acquiring thread.** `InstanceGuard` owns the mutex (`CreateMutexW` `bInitialOwner=1`); drop calls `ReleaseMutex` then `CloseHandle`, so a later launch in the same session can acquire. The guard is neither `Send` nor `Sync` on Windows (raw handle) and must be dropped on the thread that acquired it, as `ReleaseMutex` requires. A handle from an already-exists result is not owned and is only closed. Pinned by `test_mutex_acquisition_and_release` (Windows-only).
- `#![deny(unsafe_op_in_unsafe_fn)]` at the crate root. This is the one crate
  under `platform/` that may carry `unsafe`, and the reason is documented in its
  module doc.
- The storage threshold is a constant here, so both shells agree on "low".
- **The Windows mutex name is a cross-version contract.**
  `Local\mu.kasir.app-primary-instance` must never be renamed casually: a
  renamed build would run beside an older build instead of standing down.
  It is pinned by test on every platform.
- **The Windows argument handoff is time-bounded.** The second launch sends
  `WM_COPYDATA` via `SendMessageTimeoutW` with `SMTO_ABORTIFHUNG` and only the
  remainder of the 2 s acquisition budget (a zero remainder stays zero, never rounded up to 1 ms; the contention retry sleep is likewise capped at the remaining budget, 50 ms at most, so acquisition cannot overshoot the deadline — pinned by `acquisition_retry_delay_never_exceeds_remaining_timeout`), so a hung
  primary cannot block the secondary launch indefinitely; the send result is not
  checked and the secondary still exits as `AlreadyRunning`, so a timed-out
  handoff loses the forwarded arguments rather than delaying exit.

## How to test

```bash
cargo test -p platform-instance-guard
```

## Related

- [`apps/desktop-tauri/README.md`](../../apps/desktop-tauri/README.md) — the desktop entry point that calls it.
- [`apps/mobile-tauri/README.md`](../../apps/mobile-tauri/README.md) — the tablet entry point that calls it.
- `docs/decisions/2026-08-28-adr41-app-lifecycle-device-onboarding-topology-home-gating.md` — app lifecycle rules.
