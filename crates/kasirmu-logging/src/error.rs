/*
last audited 25-07-26 by RSA-Agent (kasirmu-logging slice A: verified)
crate: kasirmu-logging | status: SAFE | lint: CLEAN
findings: clean — sibling tests per convention
next: none | perf: N/A
*/
//! Error type for `kasirmu-logging`.

use thiserror::Error;

/// Errors that can originate in the logging subsystem.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum LoggingError {
    /// The configured retention is outside the supported range.
    ///
    /// `retention_days` is `0` (off) or `1..=MAX_RETENTION_DAYS`. An
    /// absurd value (a caller passing `u32::MAX`, say) made the sweep
    /// cutoff unrepresentable, so every sweep reported failure and
    /// nothing was ever pruned -- retention silently off with hourly
    /// stderr noise. Refused before anything is created. (This
    /// replaced an `InvalidLevel` variant that no code path ever
    /// constructed: an unparseable `RUST_LOG` falls back to `info`
    /// with a warning by design, it is not an error.)
    #[error("invalid retention_days {0}: must be 0 (off) or 1..=3650")]
    InvalidRetentionDays(u32),

    /// The log directory could not be prepared for writing.
    ///
    /// LOG-1: this replaced an `OpenFile(#[from] io::Error)` variant that was
    /// never constructed — no init path opens a log file itself
    /// (`tracing_appender::rolling` does), so it advertised a guarantee the
    /// crate could not deliver. This variant is constructed by the
    /// directory pre-flight `try_init_with_file` now performs, which is the
    /// failure that IS reachable (LOG-2).
    #[error("could not prepare log directory: {0}")]
    LogDirUnusable(#[from] std::io::Error),

    /// The log file prefix cannot be used as a filename component.
    ///
    /// An empty prefix made the retention sweep match every file in the
    /// log directory, and a prefix containing a path separator or `..`
    /// made the rolling appender write outside that directory, where the
    /// sweep could never prune it. Refused before anything is installed.
    #[error("invalid log file prefix: {0}")]
    InvalidFilePrefix(String),

    /// The global tracing subscriber has already been set.
    #[error("logging already initialised: {0}")]
    InitFailed(String),
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
