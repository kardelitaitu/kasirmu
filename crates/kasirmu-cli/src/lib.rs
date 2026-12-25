/*
findings: #![deny(unsafe_code)] at crate root — 0 unsafe blocks. Pure CLI orchestration (migrations, backup, export, store maintenance). 4 production .unwrap() in seed_demo.rs are a dev-only demo-data generator (infallible from_hms_opt with valid ranges; hours/quantity bounds). No defects found.
next: None | perf: CLI runs are ephemeral; no long-lived allocations.
*/
#![deny(unsafe_code)]

//! Command-line tools for kasir.mu — migrations, backup, export, maintenance.
//!
//! `kasirmu-cli` exposes the maintenance operations a merchant or operator runs
//! from a terminal: `kasir migrate`, `kasir backup`, `kasir export`, `kasir export-csv`.
//!
//! The library target holds all business logic so `cargo-llvm-cov` can
//! attribute coverage to the crate.

// CLI-BROKEN-PIPE-PANIC-01: these must be the FIRST module declared so the
// shadowing `print!`/`println!`/`eprint!`/`eprintln!` macros are in textual
// scope for every module that follows (`macro_rules!` scoping is positional).
// They write and drop a failed write instead of panicking on a closed pipe.
#[macro_use]
mod output;

pub mod cli;
pub mod commands;
pub mod error;
pub mod seed_demo;

pub use cli::*;
pub use commands::run;
pub use error::CliError;
