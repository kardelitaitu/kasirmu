//! Shell completion scripts and the roff man page.
//!
//! Both commands are pure renderers over the clap command tree: they open no
//! database and write to stdout, so `kasir completions bash > /etc/bash_completion.d/kasir`
//! works on a machine that has never run the store.
//!
//! `run_completions` accepts `bash`, `zsh`, `fish`, `powershell` and `elvish`;
//! an unknown shell is a field-named validation error (exit 4) rather than
//! clap's usage exit 2, because the value is ours, not the parser's.

use anyhow::{Context, Result};
use clap::CommandFactory;
use clap_complete::Shell;

use crate::error::CliError;

/// Print one shell's completion script to stdout.
pub(crate) fn run_completions(shell: &str) -> Result<()> {
    let shell = match shell {
        "bash" => Shell::Bash,
        "zsh" => Shell::Zsh,
        "fish" => Shell::Fish,
        "powershell" => Shell::PowerShell,
        "elvish" => Shell::Elvish,
        other => {
            return Err(CliError::Validation {
                field: "shell",
                message: format!(
                    "unknown shell '{other}'; expected bash, zsh, fish, powershell or elvish"
                ),
            }
            .into());
        }
    };

    let mut command = crate::Cli::command();
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut command, "kasir", &mut script);
    crate::output::write_bytes(&script);
    Ok(())
}

/// Print the roff man page to stdout.
pub(crate) fn run_man() -> Result<()> {
    let mut page = Vec::new();
    clap_mangen::Man::new(crate::Cli::command())
        .render(&mut page)
        .context("rendering the man page")?;
    crate::output::write_bytes(&page);
    Ok(())
}
