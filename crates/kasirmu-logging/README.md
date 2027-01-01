# kasirmu-logging

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major) · The Public API table documented 4 of 11 public functions and omitted the one both Tauri shells call. See the dated section at the end. -->

Structured logging facade wrapping the `tracing` ecosystem.

## Public API

Twelve public functions: five `try_*` initialisers that return `Result`, four panicking
wrappers for the cases where a failure to log is a startup failure, and the shutdown/drop
accounting trio. **The shells use the `try_*` side** — see *Which initialiser to call* below.

| Function | Format | Output | On failure |
|----------|--------|--------|-----------|
| `try_init()` | Human-readable text | stdout | `Err(LoggingError)` |
| `try_init_json()` | Newline-delimited JSON | stdout | `Err(LoggingError)` |
| `try_init_with_file(dir, prefix, days)` | Human-readable text | rolling file | `Err(LoggingError)` |
| `try_init_json_with_file(dir, prefix, days)` | JSON | rolling file | `Err(LoggingError)` |
| `try_init_with_file_or_stdout(Option<dir>, prefix, days)` | Human-readable text | rolling file, **or stdout alone** when the directory is unusable | `Err` only if stdout itself cannot be set up |
| `init()` | Human-readable text | stdout | panics |
| `init_json()` | Newline-delimited JSON | stdout | panics |
| `init_with_file(dir, prefix, days)` | Human-readable text | rolling file | panics |
| `init_json_with_file(dir, prefix, days)` | JSON | rolling file | panics |
| `shutdown_file_logging()` | — | flushes/drains the file writer | returns `FileLogShutdown` |
| `dropped_log_lines()` | — | lossy-writer drop total | — |
| `retained_file_log_guards()` | — | retained guard count (ops/tests) | — |

The file initialisers write to the file **only** — there is no stdout tee, and neither shell
adds its own stdout layer; stdout is the fallback when no usable log directory resolves. File
output carries no ANSI colour codes. The panicking forms are thin wrappers that `.expect()` the corresponding `try_*` call; they
exist so a `main` can log without threading a `Result` through. Every initialiser reads
`RUST_LOG` and falls back to `info` — including when `RUST_LOG` is set but unparseable or non-UTF8, which
warns once on stderr rather than silencing the process.

### Which initialiser to call

`try_init_with_file_or_stdout` is the one a desktop or tablet shell wants, and it is what both
Tauri shells call — `try_init_with_file_or_stdout` at `apps/desktop-tauri/src/app_setup.rs:46`, and
`try_init_with_file_or_stdout` at `apps/mobile-tauri/src/app_setup.rs:55`.
It takes the platform log directory as an `Option` and
degrades to stdout when that directory is unusable, instead of refusing to start a till because
a log path is read-only. `apps/cloud-server/src/main.rs:244` uses `try_init_json` /
`try_init` for the same reason on the server side — it fails the boot explicitly rather than
panicking halfway through it.

```rust
// desktop / tablet shell: file sink when the platform gives us a directory
let _ = kasirmu_logging::try_init_with_file_or_stdout(log_dir.as_deref(), "kasirmu", 30);

// a short-lived tool that is happy with stdout only
kasirmu_logging::init();                                        // panics if stdout is unusable
```

### Credential redaction in `MessageVisitor`

`MessageVisitor` (public, but with no production caller today — the initialisers format through `tracing-subscriber`'s fmt layer) prints credential-shaped field names as `[REDACTED]`. Matching is by segment, never substring (`shipping` and `secretary` do not redact): the name is split on `_`/`-`/`.` and camelCase humps, acronym-led names split at the acronym's end (`APIToken` is `API` + `Token`, `PINCode` is `PIN` + `Code`), and trailing digits are ignored on any segment (`password1`, `api1_key`, `private1_key`, `api2Key` all redact). A segment of `password`, `passwd`, `passphrase`, `secret`, `token`, `apikey`, `authorization`, `credential`, `credentials`, `pin`, `auth`, `bearer`, `cookie`, `cookies`, `cvv`, `otp`, `privatekey`, `session`, `jwt`, `totp`, or `giftcard` redacts, as does a credential-owner segment (`api`, `private`, `server`, `access`, `client`, `master`, `encryption`, `signing`, `licence`, `license`) next to a `key` segment in either order wherever the pair sits (`apiKey`, `api_key_enc`, `midtrans.server_key`, `my_private_key`, `key_api`, `licence_key`), a `card` segment next to `number` (`card_number`, `cardNumber`), a `pass` segment next to `word` or `phrase` (camelCase segmentation splits `passWord`/`passPhrase`, so the one-word segments never appear), and a `gift` segment next to `card` (`gift_card`/`giftCard` carry the bearer number). Ordinary `*_key` names (`idempotency_key`, `primary_key`), `card_type`, `pass_count`, `gift_type`, and `licence_tier` stay visible. The rule deliberately over-redacts: `token_count` redacts too, because redacting a count is cosmetic and printing a token is a leak.

Values are escaped before printing: control characters, the Unicode line/paragraph separators (U+2028/U+2029), and bidi controls (U+202A–202E, U+2066–2069, U+200E/U+200F, U+061C) render as `\u{..}`, so a formatted-in name cannot forge a second log line or visually reorder the real one; other printable non-ASCII passes through.

### Retention

The rolling appender rotates **hourly**, and a background retainer deletes files past
`retention_days`. `retention_days == 0` keeps everything; values above `MAX_RETENTION_DAYS` (3650) are refused with `InvalidRetentionDays` before anything is created. The sweep is driven by
`RETENTION_SWEEP_INTERVAL` (one hour) and nudged by `RETENTION_HEARTBEAT` (thirty minutes), so a
pending sweep runs within half an interval even when nothing is being logged, and a laptop that
was suspended runs one catch-up sweep on wake rather than one per missed interval. A sweep
returns a `SweepReport` whose `failed` field names files it could not remove and why, so a
permissions problem is distinguishable from an empty backlog. The retained writer guards are
kept in a process-global registry (the L-1 fix); `retained_file_log_guards()` exposes the count
for tests and ops.

### Shutdown and dropped lines

The file writer is non-blocking and **lossy** by design: at queue capacity it drops lines
rather than blocking a till thread on disk I/O. Drops are counted — `dropped_log_lines()`
exposes the running total. Buffered lines flush when the writer guard drops, and the
process-global registry never drops it on its own, so a shell must call
`shutdown_file_logging()` after its last log line (e.g. from its exit/run-event handler) for
an orderly exit; it drains the guards, stops the retention heartbeat, and reports the drop
total. **Neither Tauri shell calls it yet** — that wiring belongs to the shell lanes; until it
lands, lines buffered in the final moments before exit can still be lost.

### Platform modules — removed

There are no platform-specific sinks. The `syslog` (Linux) and `eventlog`
(Windows) modules were deleted 2026-09-29 (C29 / decision D13): both were
unwired — zero callers tree-wide — and both were redundant with the stdout
initialisers above, which the container and the host already capture. The
crate is now pure safe Rust and denies `unsafe_code` crate-wide.

## Conventions

- Call the initialiser once, early in `main`/`run`, before any `tracing` macro. In a shell,
  that is `try_init_with_file_or_stdout`; in a tool, `init()`.
- `missing_docs` is warned via `[lints] workspace = true`, inherited from the
  root `[workspace.lints]`.

## Re-verified 2026-12-09

The body had drifted in the direction that misleads quietly: it described a real API, just not
the one production uses.

**Repaired (1 major).** The Public API table listed four functions — `init`, `init_json`,
`init_with_file`, `init_json_with_file` — and said "all four read `RUST_LOG`". The crate exposes
**eleven** public functions: five `try_*` initialisers returning `Result`, and the six panicking
wrappers (`init_with_file` and `init_json_with_file` have both forms). Every production caller
uses the `try_*` side and none uses the four the table named:

- `try_init_with_file_or_stdout` at `apps/desktop-tauri/src/app_setup.rs:46`, and
  `try_init_with_file_or_stdout` at `apps/mobile-tauri/src/app_setup.rs:55`. The shells pass the
  platform log directory as an `Option` and fall back to stdout when it is unusable, which is the
  whole reason a till does not refuse to start over a read-only log path.
- `try_init_json` / `try_init` at `apps/cloud-server/src/main.rs:244` — the server fails its boot
  explicitly rather than panicking halfway through it.

The table now covers both families and carries an *On failure* column, and a *Which initialiser to
call* section names the shells and the server by line. A reader who had followed the old table
would have written `init()` into a shell and taken a panic on the first unusable log directory.

**Also repaired: the retention paragraph was thinner than the mechanism.** The old text said
"files older than `retention_days` are cleaned up" and cited `cleanup_old_log_files`, a function
that no longer exists — retention now lives in `crates/kasirmu-logging/src/retention.rs` behind a
`Retainer`. The body now states the sweep cadence (`RETENTION_SWEEP_INTERVAL`, one hour),
the heartbeat that nudges it (`RETENTION_HEARTBEAT`, thirty minutes), why the deadline is measured
from the last actual sweep (a suspended laptop runs one catch-up sweep on wake instead of drifting
one interval per suspend), and that a `SweepReport` distinguishes "could not remove" from "nothing
to remove" — the O-M60 fix.

**Re-verified, unchanged:** `#![deny(unsafe_code)]` at `crates/kasirmu-logging/src/lib.rs:71`;
`missing_docs` inherited from `[workspace.lints]` (`crates/kasirmu-logging/Cargo.toml:10`, which
says so in a comment); the syslog/eventlog removal still holds — the only two occurrences
tree-wide are the `syslog` removal records themselves, at `crates/kasirmu-logging/src/lib.rs:4` and `:63`,
not any surviving module; `RUST_LOG` fallback to `info`, including the once-only stderr warning
when it is set but unparseable (`filter_for` at `crates/kasirmu-logging/src/lib.rs:226`, warning
emitted `:249`); and hourly rotation, still `tracing_appender::rolling::hourly` at
`crates/kasirmu-logging/src/lib.rs:629`, the single `file_appender` initialiser both file paths share.

**NOT re-measured:** a live log write, and a retention sweep against a real log directory. Those
need a running process; nothing on this page depends on their outcome.

> last audited 09-12-26 by docs-auditor
