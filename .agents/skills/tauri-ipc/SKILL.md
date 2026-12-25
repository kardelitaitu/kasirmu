---
name: tauri-ipc
description: Tauri v2 command and front-end API conventions for kasir.mu — where Rust commands live, how they are registered, and how the React/TypeScript front-end calls them. Use when adding a new IPC surface or wiring a new feature end-to-end.
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: REPAIRED — 2 major, 2 minor, fixed in place · Audited against branch `0.0.41` at `ea89612c3`. · F1 (HIGH, fixed): the "Events from backend to front-end" section was entirely fictional. It defined a `subscribe_barcode_scans` command (no such command exists anywhere in either shell — the scanner is started with `start_scanner_scoped`, `apps/desktop-tauri/src/commands/hardware.rs:125`) and emitted/listened for the event name `barcode:scan`; the real name is `barcode:scanned`, alongside `barcode:error` (`ui/src/api/hardware.ts:159,163`, exported as `onBarcodeScanned`/`onBarcodeError`). The TS example's payload type was also wrong (`BarcodeScan`, which `ui/src/types/domain.ts` does not define; the real one is `BarcodeScannedPayload` in `ui/src/api/hardware.ts:152`), as was the claim that the emit lives in a command body (`apps/desktop-tauri/src/commands/hardware.rs` emits nothing — zero `AppHandle`/`Emitter` hits). Rewrote both snippets and the event-name list to name only events that exist, and labelled the Rust side illustrative rather than pretending to a command that is not there. · F2 (HIGH, fixed): the Layout diagram said "~64 modules total". Re-measured: `apps/desktop-tauri/src/commands/` holds **75** `.rs` files, **7** of them `*_tests.rs`, so **68** non-test modules. The 2026-09-22 stamp had measured 72/6/66; the tree has grown since. Corrected, and the cell now carries the re-derive command. · F3 (LOW, fixed): golden rule 1 named both shells but not their crate identities; added `kasirmu-app`/`kasirmu_app_lib` for the desktop and `kasirmu-mobile`/`kasirmu_mobile_lib` for the tablet (`apps/*/Cargo.toml`, `apps/mobile-tauri/src/main.rs`). · F4 (LOW, fixed): "Errors are `AppError`, defined once in `apps/desktop-tauri/src/error.rs`" — each shell defines its own (`apps/mobile-tauri/src/error.rs` exists). · Verified ACCURATE and left alone: golden rules 1-2 and 7 (both shells genuinely have `commands/`; the two `generate_handler!` lists genuinely differ — 544 entries in desktop vs 482 in mobile, measured); rule 3 (`ui/src/api/` per-domain files); rule 4 (`AppError` serde-tagged `tag = "kind", rename_all = "camelCase"` with a `subKind` on Core/Hardware, `apps/desktop-tauri/src/error.rs:9-15,103-118` — no TS class to `instanceof`); rule 5 (`State<'_, AppState>`); rule 6 (`*_scoped` + ADR #7); `state.resolve_session` (`apps/desktop-tauri/src/state.rs:564`); `require_permission_for_session` (`apps/desktop-tauri/src/commands/authz.rs:114`); the module-qualified `generate_handler!` registration example and real reports commands (`get_daily_revenue_scoped` `reports.rs:98`, `get_menu_engineering_scoped` `reports.rs:63`); `loggedInvoke` from `ui/src/utils/logged-invoke.ts` routed through `ui/src/api/tauri.ts`; `scripts/ipc-parity-allowlist.json`; `scripts/verify/verify-ipc-parity.py`. · NOT re-measured: the parity script's own verdict (not run this pass).

 Superseded audit stamp: 2026-09-22 · Budak-Korporat · status: ACCURATE — 0 findings · Audited against branch `0.0.39` at `e56bf8307`, working tree clean. Re-measured this pass: `apps/desktop-tauri/src/commands/` holds **72** `.rs` files, of which **6** are `*_tests.rs` — so **66** non-test modules against the "~64 modules total" in the layout diagram, which the tilde covers. `scripts/ipc-parity-allowlist.json` exists. All eight paths the file cites exist (`apps/desktop-tauri`, `apps/desktop-tauri/src/error.rs`, `apps/mobile-tauri`, `ui/src/{__tests__,api,api/tauri.ts,types/domain.ts,utils/logged-invoke.ts}`). The `oz_pos_lib::run()` drift the 18-09-26 audit found is confirmed repaired — the file now names both shells. No `oz-*` crate reference remains outside the superseded stamp below. · NOT re-measured: the `*_scoped` command-count claim (101 files) and the parity script's own verdict, which need a script run this audit did not perform. -->

<!-- Superseded audit stamp: 2026-09-19 · Budak-Korporat · status: ACCURATE at audit time (0 findings on 22-09-26) (rev 3 — golden rules 1 and 2 rewritten to name BOTH shells and new rule 7 added: a command only one shell registers is a parity gap that only scripts/verify/verify-ipc-parity.py can see; the checklist's registration item and pitfall 8 now say the same; Layout shows apps/mobile-tauri. Learned from f49170d3d, where the avatar feature shipped desktop-only while the shared PosScreen restaurant sidebar, which the tablet shell also mounts, invoked it) · prior: 2026-09-03 · DSH · status: ACCURATE (rev 2 — command example rewritten to the real add_line_scoped(session_token, args, state) pattern with resolve_session + permission check; registration example now uses the module-qualified commands::<mod>:: names and real reports commands (get_daily_revenue_scoped etc. — daily_summary/export_csv do not exist); api wrapper example corrected to the real sales.ts pattern: loggedInvoke from utils/logged-invoke (bare @tauri-apps imports inside api/ are allowed but unused there); TS error guidance corrected — AppError is serde-tagged with a camelCase kind discriminator, there is no AppError class to instanceof on the TS side; hook example shadowing bug fixed; test checklist item aligned with the sibling *_tests.rs convention (51 such files under commands/)) · prior: 2026-08-31 docs-auditor rev (F1 fictional payments.rs removed, ~47 modules, *_scoped ADR #7 documented, per-domain api files) · STAMPS MERGED INTO THIS ONE on 2026-09-08 (§13: replace, do not stack) — carrying forward the superseded audits’ evidence verbatim:  ·· [2026-08-31] · docs-auditor · status: ACCURATE (F1 repaired + scoped-IPC documented) · F1 FIXED: Layout/registration examples no longer reference the fictional payments.rs (payment commands are split, e.g. void.rs/gift_cards.rs); noted ~47 command modules, not 5 · NEW: golden rule 6 documents the *_scoped convention (ADR #7 Data Scope Guard) — the dominant pattern at HEAD (101 files) previously undocumented; registration example now shows pos::start_sale_scoped/complete_sale_scoped (verified at HEAD) · FIXED: 'pos.ts is the only entry point' corrected to per-domain ui/src/api/<feature>.ts (matches rule 3; real files currency.ts/edc.ts/hardware.ts/…); sales::→pos:: · verified accurate: commands/ dir, pos.rs/inventory.rs/hardware.rs/reports.rs present, AppError in error.rs, invoke_handler(generate_handler![…]) in lib.rs, State<AppState> + async Result<T,AppError> convention -->
# Tauri IPC & Front-end API

kasir.mu uses Tauri v2 to bridge Rust and a React/TypeScript front-end. The IPC boundary is the single most important architectural seam in the app: every command is a contract, and every contract must be in the right place.

---

## When to use

- Adding a new feature that needs to cross the Rust ↔ React boundary.
- Defining a new Tauri command on the backend.
- Calling a backend command from a React component or hook.
- Reviewing the IPC surface for errors or inconsistencies.
- Adding a new event the front-end should listen for.

---

## Golden rules

| # | Rule | Why |
|---|------|-----|
| 1 | **Rust commands live in `apps/<shell>-tauri/src/commands/<feature>.rs`** — `apps/desktop-tauri` (crate `kasirmu-app`, lib `kasirmu_app_lib`) and `apps/mobile-tauri` (crate `kasirmu-mobile`, lib `kasirmu_mobile_lib`, the tablet shell). | One folder per feature per shell, easy to find. |
| 2 | **A command is registered in BOTH shells' `app_builder.rs` legacy `generate_handler!` list** (Specta pilot commands additionally in each shell's `ipc_specta.rs` `PILOT_COMMANDS` + `collect_commands!`, dispatched there first), or the shell that lacks it is recorded in `scripts/ipc-parity-allowlist.json`. | Registration lives next to `Builder::default()` in each `invoke_handler!` list, and the two lists are not the same list (the lists moved from `lib.rs` to `app_builder.rs`; 2026-10-12 counts are dated). |
| 3 | **Front-end calls go through `ui/src/api/` (per-domain files).** Components never call `invoke()` directly. |
| 4 | **Every command is `async fn` and returns `Result<T, AppError>`.** | Errors are typed on both sides; no stringified blobs. |
| 5 | **Every command takes its dependencies via `tauri::State<...>`.** | No globals, no thread-locals. |
| 6 | **Multi-store commands ship a `*_scoped` variant** that resolves the store from the session token (ADR #7 Data Scope Guard). Register and call the scoped form; the unscoped form is deprecated and largely unregistered at HEAD. | Tenant isolation is enforced at the command boundary, not in the UI. |
| 7 | **A command only ONE shell registers is a parity gap, and only `python3.12 scripts/verify/verify-ipc-parity.py` can see it.** | `ui/` is shared by both shells, so a screen the tablet mounts can call a command only the desktop registered. The registration ratchet sweeps just the names a shell already registers, so a command that was never registered produces no row and no red. |

---

## Layout

├── apps/desktop-tauri/              # the desktop shell
├── apps/mobile-tauri/               # the tablet shell — the same commands/ layout
│                                    #   below, but its OWN app_builder.rs registration list;
│                                    #   neither list contains the other
└── src/
    ├── main.rs                      # thin entry point — calls kasirmu_app_lib::run()
    ├── lib.rs                       # the run() function: app setup (registration in app_builder.rs)
    └── commands/
        ├── mod.rs                   # pub use for each command module
        ├── pos.rs                   # start_sale_scoped, add_line_scoped, complete_sale_scoped
        ├── inventory.rs             # lookup_sku_scoped, adjust_stock_scoped
        ├── hardware.rs              # open_cash_drawer(_scoped), print_receipt(_scoped)
        ├── reports.rs               # get_daily_revenue_scoped, get_menu_engineering_scoped, …
        └── …                        # 73 non-test modules at HEAD, of 85 .rs files
                                     #   (currencies, exchange_rates, gift_cards, kds,
                                     #   license, audit, …). There is NO payments.rs —
                                     #   payment commands are split (e.g. void.rs,
                                     #   gift_cards.rs). Re-count with:
                                     #   ls apps/desktop-tauri/src/commands/*.rs
```

```
ui/
└── src/
    ├── api/
    │   └── (per-domain files)       # typed invoke() wrappers, one per feature
    ├── features/
    │   ├── sales/
    │   │   ├── CartScreen.tsx
    │   │   └── usePosState.ts       # uses pos.ts, not invoke()
    │   └── inventory/
    │       └── StockScreen.tsx
    └── components/                  # presentational, no invoke()
```

---

## Defining a Rust command

```rust
 // apps/desktop-tauri/src/commands/pos.rs

use serde::{Deserialize, Serialize};
use tauri::State;
use kasirmu_core::{Money, Sku};
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct AddLineArgs {
    pub cart_id: CartId,
    pub sku: Sku,
    pub qty: i64,
}

#[derive(Debug, Serialize)]
pub struct AddLineResult {
    pub line_id: LineId,
    pub line_total: Money,
}

#[tauri::command]
pub async fn add_line_scoped(
    session_token: String,
    args: AddLineArgs,
    state: State<'_, AppState>,
) -> Result<AddLineResult, AppError> {
    // Scoped commands resolve the store from the session first (ADR #7),
    // then verify the caller holds the required permission.
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, kasirmu_core::permissions::SALES_PROCESS).await?;
    let cart = /* resolve cart through state.db_manager … */;
    let line = cart.add_line(args.sku, args.qty)?;
    Ok(AddLineResult { line_id: line.id, line_total: line.total() })
}
```

**Rules:**
- Argument struct is `*Args`, return type is `*Result`. Keeps the call site readable.
- `State<'_, AppState>` is the only way to reach the database, services, or hardware. No module-level `static`s.
- Scoped commands take `session_token: String` **first**, call `state.resolve_session(&session_token)?`, and check the required permission before touching data.
- Errors are `AppError`, defined once per shell (`apps/desktop-tauri/src/error.rs`, `apps/mobile-tauri/src/error.rs`) and re-exported. Don't return `String` errors.
- Commands are pure: they take inputs, return outputs, and use `State` for the world. No hidden state.

---

## Registering in `app_builder.rs` (+ `ipc_specta.rs` for migrated domains)

```rust
 // apps/desktop-tauri/src/main.rs

mod commands;
mod error;
mod state;

fn main() {
    kasirmu_app_lib::run();
}
```

```rust
 // apps/desktop-tauri/src/lib.rs

use tauri::Builder;
use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    Builder::default()
        .manage(AppState::new()?)
        .invoke_handler(tauri::generate_handler![
            commands::pos::start_sale_scoped,
            commands::pos::add_line_scoped,
            commands::pos::complete_sale_scoped,
            commands::inventory::lookup_sku_scoped,
            commands::hardware::open_cash_drawer_scoped,
            commands::hardware::print_receipt_scoped,
            commands::reports::get_daily_revenue_scoped,
            commands::reports::get_menu_engineering_scoped,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
```

**Rules:**
- Commands are registered **module-qualified** (`commands::<feature>::<name>`) and grouped by feature module in the `generate_handler!` list.
- Mobile entry point is gated with `#[cfg_attr(mobile, ...)]` so the same code runs on desktop and mobile.
- `AppState::new()` must be fallible (DB open, migrations, etc.) — surface errors with `?` before `.manage(...)`.

---

## Calling from React — one wrapper per command, in the domain's `ui/src/api/<feature>.ts`

```ts
// ui/src/api/sales.ts

import { loggedInvoke } from '@/utils/logged-invoke';
import type { CartId, LineId, Money, Sku } from '@/types/domain';

export interface AddLineArgs {
  cartId: CartId;
  sku: Sku;
  qty: number;
}

export interface AddLineResult {
  lineId: LineId;
  lineTotal: Money;
}

export async function addLine(sessionToken: string, args: AddLineArgs): Promise<AddLineResult> {
  return loggedInvoke<AddLineResult>('add_line_scoped', { sessionToken, args });
}
```

**Rules:**
- One TypeScript function per Rust command. Names are camelCase; Rust is snake_case — `invoke()` does the conversion automatically.
- Route calls through `loggedInvoke` (`ui/src/utils/logged-invoke.ts`) so every IPC call gets timing/telemetry logging. Components and hooks never import `@tauri-apps/api/*` — that's the enforceable line; `ui/src/api/tauri.ts` is the sanctioned re-export surface.
- Every TypeScript wrapper has explicit `*Args` and `*Result` interfaces. Don't use `any` or `unknown` to skip the type. Exception: Specta migrated-domain DTOs (currency+exchange-rates/categories/audit/customers/products) are generated in `ui/src/api/generated/{desktop,tablet}.ts` — re-export them, never hand-mirror; regen via `scripts/dev/gen-ipc-bindings.sh` and keep `verify-ipc-bindings.py` green.
- All errors are `Result<T, AppError>`; Tauri serializes `AppError` with a camelCase `kind` discriminator (and a typed `subKind` on core/hardware failures) — branch on those fields, never on message strings.
- Domain types (`CartId`, `Sku`, `Money`, …) live in `ui/src/types/domain.ts` and are imported everywhere.

---

## React hooks consume the api layer, not `invoke()`

```tsx
// ui/src/features/sales/usePosState.ts

import { useState, useCallback } from 'react';
import { addLine as addLineApi } from '@/api/sales';
import type { Cart, CartId, Sku } from '@/types/domain';

export function usePosState(cartId: CartId) {
  const [cart, setCart] = useState<Cart | null>(null);
  const [error, setError] = useState<string | null>(null);

  const addLine = useCallback(async (sessionToken: string, sku: Sku, qty: number) => {
    try {
      await addLineApi(sessionToken, { cartId, sku, qty });
      // refetch cart, or trust the lineTotal and optimistically update
    } catch (e) {
      setError(e instanceof Error ? e.message : 'unknown');
    }
  }, [cartId]);

  return { cart, error, addLine };
}
```

**Rules:**
- Hooks are the only place that knows how to talk to the api layer. Components consume hooks.
- Components never import from `@tauri-apps/api/core` — that's the line we don't cross.
- Async errors are surfaced via local state, not thrown. Throw only in test code or top-level error boundaries.

---

## Events from backend to front-end

Use Tauri events for streaming or push-style updates (e.g., barcode scan, printer status, sync progress).

```rust
// apps/desktop-tauri/src/commands/hardware.rs — illustrative; the real emit lives
// behind the scanner runtime, not in a command body. No `subscribe_barcode_scans`
// command exists at HEAD (the scanner is started with `start_scanner_scoped`).

use tauri::{AppHandle, Emitter};  // <-- Emitter trait is required for .emit()

pub fn forward_scans(app: AppHandle, mut rx: /* barcode channel */ Receiver) {
    tokio::spawn(async move {
        while let Some(scan) = rx.recv().await {
            let _ = app.emit("barcode:scanned", &scan);
        }
    });
}
```

```ts
// ui/src/api/hardware.ts

import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { BarcodeScannedPayload } from '@/api/hardware';

export const onBarcodeScanned = (
  handler: (payload: BarcodeScannedPayload) => void,
): Promise<UnlistenFn> =>
  listen<BarcodeScannedPayload>('barcode:scanned', (e) => handler(e.payload));
```

**Rules:**
- Event names are `domain:verb` (kebab/snake allowed; be consistent). Real examples: `barcode:scanned`, `barcode:error` (`ui/src/api/hardware.ts`); the illustrative `sale:completed` / `sync:progress` are not emitted under those names.
- Always return the `UnlistenFn` from `listen()`. Components must call it in cleanup to avoid leaks.
- Payload types are defined in `ui/src/types/domain.ts` and shared with the backend via JSON.

---

## Adding a new command — checklist

- [ ] Rust: define `*Args` and `*Result` types in `commands/<feature>.rs`.
- [ ] Rust: write the `#[tauri::command] async fn` taking `State<'_, AppState>`.
- [ ] Rust: register the command in `app_builder.rs`'s legacy `generate_handler!` list (migrated domains: `ipc_specta.rs`) — in **both** `apps/desktop-tauri` and `apps/mobile-tauri`, or allowlist the shell that lacks it in `scripts/ipc-parity-allowlist.json` with its reason. Then run `python3.12 scripts/verify/verify-ipc-parity.py`.
- [ ] TS: define `*Args` and `*Result` interfaces in `ui/src/api/<feature>.ts`.
- [ ] TS: write the `invoke<>('cmd_name', { args })` wrapper. Migrated domains (currency+exchange-rates/categories/audit/customers/products): instead add the command to `ipc_specta.rs` in both shells, regen bindings, and call the generated `commands.<camelCase>()` (routes through `loggedInvoke`); do not hand-write the DTO or wrapper.
- [ ] TS: create a hook in `ui/src/features/<feature>/` that calls the wrapper.
- [ ] Tests: add unit tests in the sibling `commands/<feature>_tests.rs` (wired via `#[cfg(test)] #[path = ...] mod tests;` — see `rust-backend`), using a mock `AppState`.
- [ ] Tests: add a component test in `ui/src/__tests__/` for the hook.
- [ ] A11y: any UI changes pass `eslint-plugin-jsx-a11y`.
- [ ] I18n: any user-visible strings go through `@fluent/react`.

---

## Common pitfalls

1. **Calling `invoke()` from a component** to "save time." It works, but it makes the API surface un-mockable for tests and hides the call from code search.
2. **Returning `String` errors** from a command. Front-end has to string-match. Use `AppError` with variants.
3. **Putting a command in `mod.rs` of `commands/`** instead of a sub-module. Bloats `mod.rs` and breaks the feature-folder convention.
4. **Forgetting `tauri::generate_handler!`** — the command compiles but is not callable at runtime. Easy to miss; lint with a startup smoke test. Pilot commands must also be in `ipc_specta.rs` `PILOT_COMMANDS`/`collect_commands!` or they dispatch through the legacy path with stale generated bindings.
5. **Reusing a domain type from `kasirmu-core` directly in a command's `*Result`** without wrapping. Tauri serializes via JSON, and internal fields may include `i64` IDs that the JS side can't represent. Wrap with a serializable `Id(String)` or similar.
6. **`State<'_, T>` borrowing across an `await`** — fine on the outer `async fn`, but if you call helper functions, pass `&T` from the state, not the `State` guard.
7. **Returning raw `Money.minor_units` into the UI without a renderer.** The number is correct but `123456` cents reads as "123,456" in the UI. Render through the front-end's `formatMoney` helper (`ui/src/types/domain.ts`).
8. **Registering a command in one shell only.** `ui/` is shared, so a screen the tablet mounts can invoke a command only the desktop registered; the invoke then rejects at runtime, and if the caller swallows the rejection (`.catch()`) it fails *silently* — which is how the avatar read shipped broken on the tablet while every other gate stayed green. The registration ratchet cannot see it, because it sweeps only the names a shell already registers. `python3.12 scripts/verify/verify-ipc-parity.py` is the only instrument that walks the UI's invoke sites: run it after adding any command. Adding the missing shim is usually ledger-neutral — when the bridge module's own file names a permission, the sweep reads a shim that delegates to it as gated.

---

## See also

- **[`rust-backend`](../rust-backend/SKILL.md)** — defines the `kasirmu-core` types (`Money`, `CartId`, `Sku`, …) that cross this IPC boundary. Read it before adding a new command so you know how the types are meant to be constructed and serialized.
- **[`hal-drivers`](../hal-drivers/SKILL.md)** — the hardware drivers and `DriverRegistry` that hardware-touching commands (barcode scan, cash drawer, receipt print) reach into. The wiring pattern `State<'_, AppState>` -> `DriverRegistry::scanner(id)` lives in both skills; keep them in sync.
- **[`ui-components`](../ui-components/SKILL.md)** — the React/TypeScript side of this contract. Every command you add here needs a `ui/src/api/<feature>.ts` wrapper and a hook in `ui/src/features/<feature>/`.
- **[`project-scaffold`](../project-scaffold/SKILL.md)** — the CI matrix and branch policy that gate this code into release.

---

> last audited 16-12-26 by skill-drift-guard
