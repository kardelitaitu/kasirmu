# kasirmu-bridge

Headless command middleware for the desktop and tablet IPC shells. Command
*bodies* live here so they can be compiled, tested and reused without a UI
toolkit.

- **Package:** `kasirmu-bridge` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Largest crate in the workspace by file count** (~150 source files, each with a `*_tests.rs` sibling)

## Purpose

Each `#[tauri::command]` shim in `apps/desktop-tauri` and `apps/mobile-tauri` is
a thin adapter. It builds a `BridgeCtx`, calls a function in this crate, and
maps the result back. The bridge itself depends on no Tauri, GTK or WebKit type,
so nothing in it can construct a window or reach an `AppHandle`.

This is why the crate exists: business logic can be tested without a running
shell, and the two shells share one implementation instead of two.

## Public surface

| Item | What it is |
|---|---|
| `ctx::BridgeCtx` | A per-call bundle of borrows from the shell's `AppState`: global DB, store manager, session map, cache, kernel, terminal id, resolved media root, plus the shared session/scope/authz helpers. |
| `error::BridgeError` | The Tauri-free mirror of the shell's `AppError`. Each shim converts it back variant-for-variant, so the wire shape stays identical. |
| `browser::pairing_qr_url_ok` | The single pairing-QR gate both shells delegate to (ADR #56): https on a `kasir.mu`/`ozpos.my.id` host, path `/pair`, the session code as sole query value; the platform opener itself stays in the shells. |
| One module per command domain | `products`, `categories`, `product_variants`, `products_images`, `avatars`, `tax`, `fiscal`, `regional`, `currency`, `pos`, `inventory`, `kds*`, `edc`, `gift_cards`, `hardware`, `payables`, `receivables`, `staff`, `auth`, `customers`, `loyalty`, `settings`, `sync`, `topology`, `license`, `subscription` and more. |

Wave A (catalog, fiscal, money modules) is landed. Later waves are being
extracted from the shells; a module's own doc comment says whether it is
extracted yet.

## Invariants

- **No UI dependency.** If a change needs `tauri`, `gtk` or `webkit2gtk`, it
  belongs in the shell, not here.
- **`BridgeError` stays a mirror.** A new `AppError` variant needs its
  `BridgeError` twin and the shim's conversion, or the wire shape drifts.
- **One function per command body.** The shells keep the attribution and error
  mapping; the bridge owns the logic.
- `#![deny(unsafe_code)]` at the crate root.
- Tests are sibling files (`categories.rs` → `categories_tests.rs`), never
  inline in the production file (AGENTS.md §6.2).

## How to test

```bash
cargo test -p kasirmu-bridge                  # the whole crate
cargo test -p kasirmu-bridge categories       # one module's tests
cargo check -p kasirmu-bridge                 # fast iteration
```

The bridge tests run without a shell, a window or a database server: fixtures
use `kasirmu-test-support` scratch directories and an in-memory or file-backed
SQLite store.

## Related

- [`apps/desktop-tauri/README.md`](../../apps/desktop-tauri/README.md) — the shims that call this crate.
- [`docs/decisions/2026-09-11-adr49-headless-command-bridge.md`](../../docs/decisions/2026-09-11-adr49-headless-command-bridge.md) — the decision behind the extraction.
- [`crates/kasirmu-api/README.md`](../kasirmu-api/README.md) — the other consumer-facing surface (REST).
