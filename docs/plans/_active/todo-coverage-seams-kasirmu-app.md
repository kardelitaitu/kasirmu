# todo-coverage-seams-kasirmu-app

Status: seam 1 landed 2026-12-29 (`media_cache_dir` on `AppState`, product-image
door driven); seams 2–3 still await owner decision (`todo-` token retained
deliberately - the acceptance command below has not run, and coverage must be
re-measured before the >= 88% claim is read as current). Opened 2026-12-29 by
the testing department.

## Why this file exists

`kasirmu-app` lib coverage stands at **8349/10072 = 82.89%** (HEAD `410801ae7`, 857 tests,
one full-sweep snapshot run). Every remaining uncovered line is behind one of three walls,
and three consecutive rounds of new tests moved the percentage by zero:

| Wall | Representative lines | Why no test can reach it |
|---|---|---|
| Wry runtime | `setup_lan.rs` 291, `setup_daemons.rs` 209, `app_setup.rs` 130, `state.rs` internals, `setup_cloud.rs`, `setup_local_api.rs`, `app_builder.rs` | `configure(&mut tauri::App)`, `AppState::new` and `build_app` need a real `tauri::App`; `tauri::test::MockRuntime` cannot produce one |
| Concrete `AppHandle` | `export_diagnostics`, `record_crash_report`, `pick_logo_file`, `open_in_browser` | `AppHandle<MockRuntime>` does not satisfy `AppHandle` (Wry) in a signature (E0308) |
| Decorators | every `#[tauri::command]` line | produced by the macro; no test body enters it |

## The three seams, cheapest first

1. ~~**Expose `media_cache_dir` on `AppState`**~~ — **done 2026-12-29**: the field
   landed and the product-image set door is now driven in tests; `set_avatar` and
   `products_images` leave the AppHandle wall below.
2. **Inject the opener/dialog** behind a small trait (`BrowserOpener`), with the plugin
   implementation in the shell and a recording fake in tests. Unlocks `open_in_browser`,
   `pick_logo_file`, `export_diagnostics`. Blast radius: one trait, four call sites.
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
