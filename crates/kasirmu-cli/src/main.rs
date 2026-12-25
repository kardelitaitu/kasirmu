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
//! Errors propagate as `anyhow::Result` so the process exit code reflects
//! failure without a manual `std::process::exit`.

#![deny(unsafe_code)]

use anyhow::Result;

fn main() -> Result<()> {
    kasirmu_cli::run()
}
