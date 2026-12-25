/*
last audited 25-07-26 by RSA-Agent (kasirmu-cli slice B: verified)
crate: kasirmu-cli | status: SAFE | lint: CLEAN
findings: clean — clap definitions / error taxonomy / deny(unsafe_code) crate root
next: none | perf: N/A
*/
//! `kasir` command-line binary entry point.
//!
//! Delegates to `kasirmu_cli::run`, which parses the clap command tree and
//! dispatches to the migration, backup, export, and store-maintenance subcommands.
//! Errors propagate as [`kasirmu_cli::CliError`], whose variant selects the
//! process exit code (1 runtime, 3 not found, 4 validation, 5 conflict).

#![deny(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    match kasirmu_cli::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            error.report();
            ExitCode::from(error.exit_code())
        }
    }
}
