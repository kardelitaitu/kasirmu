# todo-coverage-seams-kasirmu-app

Status: seam 1 landed 2026-12-29 (`media_cache_dir` on `AppState`, product-image
door driven); seam 2 landed 2026-12-29 in altered shape (`log_dir` and
`logo_picker` fields on `AppState` drive `export_diagnostics`,
`record_crash_report`, and `pick_logo_file_scoped`; `open_in_browser` still
awaits an opener seam); seam 3 partially landed 2026-12-30 (`setup_cloud::configure` is runtime-generic and mock-driven; `setup_local_api` gained the `boot_local_api_intents`/`autostart_local_api_surfaces`/`log_webhook_tick_outcome` seams, its `configure`/`spawn_webhook_daemon` wrappers are runtime-generic and mock-driven since 2026-12-30) and the remainder still awaits owner decision (`todo-` token retained
deliberately for the seam-2 opener remainder and the seam-3 remainder; the
>= 88% acceptance threshold was met 2026-12-30 — round 408 pair
10808/12008 = 90.01% and 10807/12008 = 90.00%, floor ratcheted to 88.0; since ratcheted to 89.3 in round 434 (via 88.5 in round 422, 88.7 in round 424, 88.9 in round 427, 89.2 in round 429)). Opened 2026-12-29 by
the testing department.

## Why this file exists

At opening (2026-12-29 snapshot), `kasirmu-app` lib coverage stood at **8349/10072 = 82.89%** (HEAD `410801ae7`, 857 tests,
one full-sweep snapshot run). Every remaining uncovered line is behind one of three walls,
and three consecutive rounds of new tests moved the percentage by zero:

| Wall | Representative lines | Why no test can reach it |
|---|---|---|
| Wry runtime | `setup_lan.rs` 291, `setup_daemons.rs` 209, `app_setup.rs` 130, `state.rs` internals, `app_builder.rs` | `configure(&mut tauri::App)`, `AppState::new` and `build_app` need a real `tauri::App`; `tauri::test::MockRuntime` cannot produce one |
| Concrete `AppHandle` | `open_in_browser` (the diagnostics and logo-picker doors left this wall 2026-12-29 via `log_dir`/`logo_picker` fields) | `AppHandle<MockRuntime>` does not satisfy `AppHandle` (Wry) in a signature (E0308) |
| Decorators | every `#[tauri::command]` line | produced by the macro; no test body enters it |

## The three seams, cheapest first

1. ~~**Expose `media_cache_dir` on `AppState`**~~ — **done 2026-12-29**: the field
   landed and the product-image set door is now driven in tests; `set_avatar` and
   `products_images` leave the AppHandle wall below.
2. ~~**Inject the opener/dialog**~~ — **landed in altered shape 2026-12-29**: injected
   `log_dir` + `logo_picker` fields on `AppState` (not a `BrowserOpener` trait) drive
   `export_diagnostics`, `record_crash_report`, and `pick_logo_file_scoped`. Remaining:
   `open_in_browser` still awaits an opener seam.
3. **Split `configure(app: &mut tauri::App)` into ordered stages** whose bodies take the
   values they need (`data_dir`, `plugin_dir`, `lan config`) rather than the app handle.
   Unlocks the 700+ `setup_lan`/`setup_daemons` lines. Blast radius: largest - it is
   startup ordering, so a mistake breaks every launch.

## Acceptance

`cargo llvm-cov -p kasirmu-app --lib` reports >= 88% after seam 1+2, from a snapshot
worktree, with the suite green.

## What I will NOT do without the owner saying so

- Change `configure`'s ordering or `AppState::new`'s signature.
- Re-pin `gate_audit.rs`'s census to make the canonical pair green (that census is the
  only place the shell/bridge gate split is visible; see campaign round 343).
- Count decorator lines as covered or exclude them from the denominator to flatter the
  number.
