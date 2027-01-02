# platform-startup

Shared application startup for the desktop and tablet shells.

- **Package:** `platform-startup` · **Tier:** `platform/` · **Source of truth:** `src/lib.rs` module doc
- **Depends on:** `foundation`, `kasirmu-core`, `kasirmu-hal`, `kasirmu-notification`, all 14 `modules-*`, `platform-core`, `platform-kernel`

## Purpose

Both shells must register the same modules and wire the same event handlers. That
work lives here once, so the two shells cannot drift.

The background sync daemon stays in each shell because it depends on that shell's
`AppState` type — the one part that is genuinely per-shell.

## Public surface

| Item | What it does |
|---|---|
| `init_module_system(&kernel, db_path)` | Registers the module set and loads it. Called from the shell's setup closure. |
| `spawn_daemon(name, future)` | Starts a background task, supervised, with a name for health reporting. |
| `DaemonHealth`, `DaemonRegistry`, `DaemonState` | Daemon supervision and status. |
| `event_handlers` | The event-bus wiring. |
| `rate_sync` | The exchange-rate auto-sync daemon (`init_rate_sync_at`). |
| `hardware` | Startup hardware registration: `register_bootstrap` registers the saved profile first, then configured card terminals, merging both into one `BootstrapReport` (terminals still register with no profile); both shells call this one composition so registration order cannot drift. |
| `console` | Console/diagnostics support. |

## Invariants

- **The module set is pinned by a parity test** against the `modules/` manifest set.
  Adding a module means updating this crate too, and the test fails until you do.
- **The settings emit callback is invoked outside its registration lock.** `SettingsUpdatedHandler` clones the registered callback and releases the mutex before calling it, so the callback may replace or clear the bridge (`set_settings_emit_fn`/`clear_settings_emit_fn`) without deadlocking. Pinned by `settings_updated_handler_reentrant_callback_does_not_deadlock`. The callback is snapshotted at publish time, so an event published before a reload is delivered to the callback registered when it was published, not one installed later. With no Tokio runtime (synchronous startup/tests) the handler invokes the callback inline instead of panicking in `tokio::spawn`, so a synchronous publisher blocks on the callback; pinned by `settings_handler_is_safe_without_tokio_runtime`.
- **`init_module_system` fails before it mutates.** The handler DB connection is
  opened and the wiring capabilities are parsed before any module is registered,
  loaded, or started, so a boot DB failure (corrupt, unwritable, locked) or a
  malformed capability leaves the kernel untouched and the call retryable on the
  same kernel — never a started kernel with zero handlers wired. Failures during
  load/start themselves are not covered by this guarantee.
- **`register_hardware` reconciles the two profile-owned printer ids.** After
  applying the profile, a main (`default`) or kitchen (`kitchen`) printer the
  profile no longer registers — switched to `disabled`/`none`/`auto`, an
  unparseable connection, or USB with nothing on the bus to bind — is
  unregistered live, companion drawer kick included, instead of staying bound
  until restart. `apply_config` itself stays additive (it is also called per
  EDC row), and ids the profile does not own (discovered scanners, EDC
  terminals, KDS routing printers) are never touched. Concurrent reloads serialize on the registry's terminal-reconciliation lock (`DriverRegistry::lock_terminal_reconciliation`), so one pass's snapshot/cleanup cannot delete another pass's registrations; pinned by `concurrent_reloads_never_leave_a_partial_terminal_configuration`.
- **Card-terminal rows are normalised before registration.** `connection_type`/`transport` match trimmed and ASCII-case-insensitively (`wired`+`serial|usb`, `wireless`+`bluetooth|tcp`); anything else rejects the row. The registered device address is the trimmed connection address, not the raw stored spelling. Vendor/model are trimmed the same way, blank/whitespace-only reading as `unknown`/`card`. Pinned by `padded_case_insensitive_wired_pair_maps_to_a_terminal`, `registered_terminal_info_uses_normalized_connection_address`, `card_terminal_metadata_trims_vendor_and_model_like_connection_metadata`.
- **`register_card_terminals` reconciles to the current rows.** Inactive rows (`is_active=false`) are skipped, not registered, and do not reject the report. Bindings from a previous pass absent from the current active, registrable rows — removed, deactivated, or now-invalid rows — are unregistered live, including the `default` alias when no row can claim it, so a disabled/removed terminal never stays usable across a config reload. Pinned by `inactive_terminal_rows_are_not_registered`, `reloading_terminal_rows_removes_terminals_no_longer_in_the_configuration`, `reloading_an_existing_terminal_with_an_invalid_row_removes_the_stale_driver`.
- **A daemon that panics is logged, not fatal.** `spawn_daemon` isolates panics.
- **A stale watchdog callback cannot kill a restarted daemon.** Re-registering a name bumps its generation in `DaemonRegistry`; the watchdog reports its exit against the generation it was spawned under (`record_generation`), and a callback from a superseded generation is ignored instead of overwriting the replacement's `Running` state. The legacy `record` door stays unconditional. Pinned by `stale_exit_from_previous_generation_must_not_kill_restarted_daemon`.
- **The pending-sale reaper runs on its own connection**, every 60 seconds, and a
  failure there is non-fatal.
- **`rate_sync` is inert until `rate_sync.enabled` is on** (default `0`), so an
  untouched install makes no network call. It is started by both shells
  through `init_rate_sync_at`, which discards the daemon handle: dropping
  the handle does not stop the worker (it holds its own shutdown sender),
  so rates keep refreshing and enabling `rate_sync.enabled` after boot
  takes effect without a restart. The cycle delay reads the persisted `rate_sync.interval` row raw and clamps it to 5–1440 minutes rather than using the typed getter's refusal — a stored `0` polls at the 5-minute floor and an absurd value at one day, an absent row means 360, and an unparsable row or failed read keeps the daemon's constructor interval; while disabled it polls every 5 minutes. A stored base currency the typed getter refuses falls back to `USD` for the fetch. Pinned by `zero_interval_is_clamped_to_the_five_minute_floor`, `absurd_interval_is_clamped_to_one_day`, `enabled_cycle_delay_defaults_to_six_hours`, `unparsable_interval_keeps_the_constructors_interval`, and `disabled_cycle_delay_is_the_short_poll`; `stop()` through a kept handle signals shutdown and waits up to 100 ms for the worker to actually exit; if the worker is still blocked past that bound, `stop()` returns with the handle still marked stopping and a restart stays gated until the worker exits and clears it (pinned by `stop_timeout_keeps_stopping_until_blocked_worker_exits`). `stop()` on a handle with no worker is a no-op that clears the stopping flag, so a later `start()` still spawns (pinned by `daemon_stop_when_not_running_allows_a_later_restart`). Concurrent `start()` calls on one handle are serialized
  (`start_gate`): exactly one worker spawns and the rest no-op as
  already-running, so a later `stop()` stops that sole worker (pinned by
  `concurrent_daemon_starts_leave_one_stoppable_worker`); `stop()` itself
  takes the start gate and marks the handle stopping, and a concurrent
  `start()` waits out the stop before spawning — a racing stop+start
  leaves a running worker instead of the start no-oping as
  already-running and then being killed (pinned by
  `stop_and_start_concurrently_leave_a_running_worker`).
- **`rate_sync` refuses a Frankfurter response that does not answer the
  request:** `amount` must be exactly 1 (no `amount` parameter is sent, so
  rates are per-unit) and `base` must match the configured base currency
  (trimmed, case-insensitive); otherwise the whole response is refused,
  nothing is stored, and the daemon status records the mismatch with
  `rates_updated` 0. The same refusal shape covers a non-2xx answer (body
  never parsed as rates), a response body over 1 MiB
  (`MAX_RATE_RESPONSE_BYTES`, read in chunks), and an effective date more
  than one day past the current UTC date (a future row would win latest-rate
  selection indefinitely). Target codes that collide after trim+uppercase normalization (`EUR`/`eur`, padded spellings included) likewise refuse the whole response — nothing stored, `last_error` names the duplicated code, `rates_updated` 0 — rather than letting map iteration pick a winner nondeterministically. A cycle that stores zero rates — empty map,
  every rate rejected, or every upsert refused — records `last_error`
  rather than reporting success; partial storage is success.
- **Optional features stay off by default.** The WhatsApp handlers are behind
  `whatsapp-notifications`, and no shell enables it.
- `#![deny(unsafe_code)]` at the crate root. An earlier crate-level lint allow was
  removed on 2026-09-12, when its premise turned out to be false.

## How to test

```bash
cargo test -p platform-startup
```

## Related

- [`modules/README.md`](../../modules/README.md) — the verticals this crate registers.
- [`platform/kernel/README.md`](../kernel/README.md) — the lifecycle being driven.
- [`crates/kasirmu-notification/README.md`](../../crates/kasirmu-notification/README.md) — the inert feature.
