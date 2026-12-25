//! Broken-pipe-safe replacement for the standard printing macros.
//!
//! CLI-BROKEN-PIPE-PANIC-01: `println!`/`print!` panic on a failed stdout write
//! (Rust's `std::io::stdio::print_to` unwraps). Piping a large listing into
//! `head`, `less` or grep therefore killed `kasir` with exit 101 and a
//! `thread 'main' panicked ... failed printing to stdout: Broken pipe` message
//! instead of a clean exit — measured on `kasir sale list | head -1` over a
//! seeded store (1967 rows) and on `kasir sale list | true` for any store.
//! Every `println!`/`print!`/`eprintln!` in this crate resolves to
//! the macros below (they are brought into scope by `#[macro_use] mod output;`
//! at the top of `lib.rs`), which write to stdout/stderr and DROP a write
//! error: a consumer that closed the pipe early is a normal end to a listing,
//! not a crash, and the data the consumer read was already produced.

use std::fmt;
use std::io::Write as _;
use std::sync::OnceLock;

use clap::ValueEnum;

/// Output mode selected by the global `--format` flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Human-readable tables and lines (the default).
    #[default]
    Text,
    /// One JSON document on stdout; diagnostics stay on stderr.
    Json,
}

impl OutputFormat {
    /// The spelling clap accepts and the renderers compare against.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Json => "json",
        }
    }
}

/// Process-wide output settings, set once from the parsed `Cli`.
#[derive(Clone, Copy, Debug)]
struct Settings {
    format: OutputFormat,
    quiet: bool,
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();

/// Record the global output settings. Later calls are ignored: a process has
/// one output mode, fixed at startup.
pub(crate) fn set(format: OutputFormat, quiet: bool) {
    let _ = SETTINGS.set(Settings { format, quiet });
}

/// The active output format (text unless [`set`] recorded otherwise).
pub(crate) fn format() -> OutputFormat {
    SETTINGS.get().map_or(OutputFormat::Text, |s| s.format)
}

/// Whether the active output format is JSON.
pub(crate) fn is_json() -> bool {
    format() == OutputFormat::Json
}

/// Whether `--quiet` suppresses status/progress lines.
pub(crate) fn quiet() -> bool {
    SETTINGS.get().is_some_and(|s| s.quiet)
}

/// Print one value as a pretty JSON document on stdout.
///
/// # Errors
///
/// Returns the serializer error; a value that cannot be serialized is a bug,
/// not a user-facing condition.
pub(crate) fn json<T: serde::Serialize>(value: &T) -> Result<(), serde_json::Error> {
    let text = serde_json::to_string_pretty(value)?;
    write_stdout(format_args!("{text}"), true);
    Ok(())
}

/// Emit a mutation result object in JSON mode.
///
/// Returns `true` when the object was written, so a caller can keep its
/// human sentence for text mode without duplicating the `is_json` check.
pub(crate) fn mutation(value: serde_json::Value) -> Result<bool, serde_json::Error> {
    if !is_json() {
        return Ok(false);
    }
    json(&value)?;
    Ok(true)
}

/// Print a status/progress line on stderr unless `--quiet` is active.
pub(crate) fn status_line(args: fmt::Arguments<'_>) {
    if !quiet() {
        write_stderr(args, true);
    }
}

/// Write formatted output to stdout, optionally followed by a newline.
///
/// Write failures (including `ErrorKind::BrokenPipe`) are ignored: the
/// consumer closed its end and there is nobody left to report to. The lock is
/// held across the write and the newline so two threads' lines cannot
/// interleave.
pub(crate) fn write_stdout(args: fmt::Arguments<'_>, newline: bool) {
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    write_line(&mut handle, args, newline);
}

/// Write raw bytes to stdout, dropping a write error.
///
/// Renderers that build their output in memory (`completions`, `man`) go
/// through here: clap_complete's own `generate` panics when the writer returns
/// `BrokenPipe` (CLI-COMPLETIONS-EPIPE-01), so the bytes are produced into a
/// buffer first and flushed by a writer that treats a closed pipe as a normal
/// end of output.
pub(crate) fn write_bytes(bytes: &[u8]) {
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    let _ = handle.write_all(bytes);
    let _ = handle.flush();
}

/// Write formatted output to stderr, optionally followed by a newline.
///
/// Like [`write_stdout`], a closed stream is not a panic. Diagnostics must
/// never turn the command's exit status into a crash.
pub(crate) fn write_stderr(args: fmt::Arguments<'_>, newline: bool) {
    let stderr = std::io::stderr();
    let mut handle = stderr.lock();
    write_line(&mut handle, args, newline);
}

/// Write `args` (and a newline when requested) to `out`, ignoring failures.
///
/// Split out of [`write_stdout`]/[`write_stderr`] so the closed-stream
/// behaviour can be tested without closing the test process's own stdout.
pub(crate) fn write_line<W: std::io::Write>(out: &mut W, args: fmt::Arguments<'_>, newline: bool) {
    let _ = out.write_fmt(args);
    if newline {
        let _ = out.write_all(b"\n");
    }
}

// `$crate::output` is private, which is fine: the macros only ever expand
// inside this crate, and their expansion site inherits its privacy context.
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::output::write_stdout(format_args!($($arg)*), false)
    };
}

macro_rules! println {
    () => {
        $crate::output::write_stdout(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::output::write_stdout(format_args!($($arg)*), true)
    };
}

macro_rules! eprintln {
    () => {
        $crate::output::write_stderr(format_args!(""), true)
    };
    ($($arg:tt)*) => {
        $crate::output::write_stderr(format_args!($($arg)*), true)
    };
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
