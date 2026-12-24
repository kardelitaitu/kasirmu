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
