# mobile-tauri

The tablet shell: a Tauri v2 mobile application that runs the same business
modules as the desktop, in a touch-optimised UI.

- **Package:** `kasirmu-mobile` · **Library:** `kasirmu_mobile_lib` · **Binary:** `kasirmu-mobile` · **Tier:** `apps/`
- **Source of truth:** `src/lib.rs` module doc

## Purpose

The tablet is the second front door. It registers the same modules, the same
kernel and the same startup path as the desktop, then adds what only the tablet
needs: touch input, a mobile Tauri configuration, an image cache and Android
packaging.

The heavy lifting lives in shared crates: `kasirmu-core`, `kasirmu-bridge`,
`platform-kernel`, `platform-startup`, `modules-*`. This directory wires them
into a mobile app.

## What is specific to this shell

| Area | Where |
|---|---|
| `#[tauri::command]` shims | `src/commands/` — thin adapters over `kasirmu-bridge` |
| App state (DB, kernel, sync daemon) | `src/state.rs` |
| Image download manager | `src/image_download.rs` — keeps `$APPCACHE/images/` in step with the catalog |
| Pending restore | `src/recovery.rs` — runs **before** `AppState::new` opens the database |
| Error type | `src/error.rs` |
| Android project | `gen/android/` |
| Tauri config and capabilities | `tauri.conf.json`, `capabilities/` |
| Front-end build helper | `build-android-frontend.bat` |

## Invariants

- **One module set.** The tablet registers the same modules as the desktop.
  `platform-startup` pins the set with a parity test.
- **The pending restore runs before the database opens.** That is the only moment
  a restore swap is safe, because nothing has cloned the connection yet.
- **Business logic is not added here.** A new command body goes in
  `kasirmu-bridge`; the shell keeps the attribution and error mapping
  (AGENTS.md §6.3).
- **The front-end is `ui/`.** No second UI tree in this directory.

## Build and test

```bash
cargo test -p kasirmu-mobile
cargo check -p kasirmu-mobile

# front-end dev server for the tablet
cd ui && npm run dev:mobile
```

An Android build needs the toolchain described in AGENTS.md §5 and a mounted
external SDK volume on the current host. Preflight: `bash scripts/android/android-preflight.sh`.

## Related

- [`apps/desktop-tauri/README.md`](../desktop-tauri/README.md) — the other shell.
- [`docs/guides/platform/android-install-test.md`](../../docs/guides/platform/android-install-test.md) — install and test on a device.
- [`docs/guides/platform/android-keystore-guide.md`](../../docs/guides/platform/android-keystore-guide.md) — signing keys.
